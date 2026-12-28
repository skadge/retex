//! The list of the font files a document was typeset with, in the PDF
//! file that a conversion (`--output-format=odt`, `html`, `epub`, ...)
//! reads: `/RetexFonts` in the catalog, an array
//! `<name> <path> [<axis> value ...]` of each OpenType font. The converter
//! reads the fonts' features (the small capitals of `smcp`, say) and
//! embeds the fonts. A font's PostScript name alone is not enough: the
//! font may be in the document's directory (fontspec's `Path=`), and the
//! instances of a variable font have numbers for names (`Name:1`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use retex_font::loader::LoadedFont;
use retex_pdf::object::write_hex_string;
use retex_pdf_reader::{Object, PdfFile};

/// A font file, and the location of an instance of a variable font (each
/// axis's tag and value).
struct Entry {
    path: PathBuf,
    axes: Vec<(String, f64)>,
}

/// The fonts of a PDF file's list, by PostScript name.
pub(crate) struct FontList(HashMap<String, Entry>);

/// The catalog entry that lists `fonts`.
pub(crate) fn catalog_entry<'a>(fonts: impl Iterator<Item = &'a Arc<LoadedFont>>) -> Vec<u8> {
    let mut list: Vec<_> = fonts
        .filter(|f| !is_collection(&f.tex.path))
        .map(|f| (f.pdf_name(), f))
        .collect();
    list.sort_by(|a, b| a.0.cmp(&b.0));
    list.dedup_by(|a, b| a.0 == b.0);
    let mut out = b" /RetexFonts [".to_vec();
    for (name, f) in list {
        // (Absolute: the converter may run from another directory.)
        let path = std::path::absolute(&f.tex.path).unwrap_or_else(|_| f.tex.path.clone());
        let Some(path) = path.to_str() else {
            continue;
        };
        write_hex_string(&mut out, name.as_bytes());
        write_hex_string(&mut out, path.as_bytes());
        out.push(b'[');
        for (tag, value) in f.instance.iter().flat_map(|i| &i.variations) {
            write_hex_string(&mut out, tag.as_bytes());
            out.extend_from_slice(format!(" {value} ").as_bytes());
        }
        out.push(b']');
    }
    out.push(b']');
    out
}

impl FontList {
    /// The list of `pdf`; empty if it has none.
    pub(crate) fn read(pdf: &PdfFile) -> FontList {
        let text = |o: &Object| match o {
            Object::String(s) => String::from_utf8(hex_bytes(s)?).ok(),
            _ => None,
        };
        let root = pdf.trailer().get(b"Root").and_then(|r| pdf.resolve(r));
        let list = root
            .as_ref()
            .and_then(|r| r.as_dict()?.get(b"RetexFonts"))
            .and_then(|l| pdf.resolve(l));
        let Some(Object::Array(items)) = list.as_deref() else {
            return FontList(HashMap::new());
        };
        let entry = |c: &[Object]| {
            let [name, path, Object::Array(axes)] = c else {
                return None;
            };
            let axes = axes
                .as_chunks::<2>()
                .0
                .iter()
                .filter_map(|[tag, value]| Some((text(tag)?, value.as_f64()?)))
                .collect();
            let path = PathBuf::from(text(path)?);
            Some((text(name)?, Entry { path, axes }))
        };
        FontList(
            items
                .as_chunks::<3>()
                .0
                .iter()
                .filter_map(|c| entry(c))
                .collect(),
        )
    }

    /// The font file of `name`: an instance's is made again from the
    /// variable font.
    pub(crate) fn find(&self, name: &str) -> Option<retex_odf::FontFile> {
        let e = self.0.get(name)?;
        let data = std::fs::read(&e.path).ok()?;
        if e.axes.is_empty() {
            return Some(data.into());
        }
        let at: Vec<f64> = e.axes.iter().map(|a| a.1).collect();
        let instance = retex_font::variations::instance(&data, 0, &at, false, false).ok()?;
        Some(retex_odf::FontFile {
            data: instance.bytes,
            weight: e.axes.iter().find(|a| a.0 == "wght").map(|a| a.1),
        })
    }
}

/// The bytes of a hexadecimal string `<...>`, as [`catalog_entry`] writes
/// it.
fn hex_bytes(s: &[u8]) -> Option<Vec<u8>> {
    let digits = s.strip_prefix(b"<")?.strip_suffix(b">")?;
    let digit = |b: u8| char::from(b).to_digit(16);
    let pairs = digits.as_chunks::<2>().0.iter();
    pairs
        .map(|&[a, b]| u8::try_from(digit(a)? << 4 | digit(b)?).ok())
        .collect()
}

/// Whether the font file at `path` is a collection (`ttcf`).
pub(crate) fn is_collection(path: &Path) -> bool {
    use std::io::Read;
    let mut magic = [0; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && &magic == b"ttcf"
}
