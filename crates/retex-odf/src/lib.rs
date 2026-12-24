//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! OpenDocument output: the pages of a PDF file typeset with the support
//! code ([`SUPPORT`]) as an ODP presentation ([`odp`]) or an ODT text
//! document ([`odt`]); the presentation also as PPTX ([`pptx`]), the text
//! document as HTML ([`html`]), Markdown ([`markdown`]) or DOCX
//! ([`docx`]).
//!
//! The PDF content streams are interpreted by `retex-svg`; the marks of
//! the support code give their structure (`collect`). What the two front
//! ends share: the paragraphs, their lines, lists and spans (`para`), the
//! fonts and automatic styles (`styles`), the pictures cut out of a page
//! (`picture`) and the package (`package`). The ODP and PPTX writers
//! share a model of the slides (`slides`); the HTML, Markdown and DOCX
//! writers read the text document back (`flow`). DOCX and PPTX are Office
//! Open XML packages (`opc`).

mod collect;
mod docx;
mod flow;
mod html;
mod master;
mod md;
mod odp;
mod odt;
#[allow(dead_code)] // what the DOCX writer does not use
mod opc;
mod package;
mod para;
mod picture;
mod pptx;
mod restyle;
mod running;
mod slides;
mod styles;
mod svgpng;
mod webfont;
mod wordstyles;
mod zip;

use retex_pdf_reader::PdfFile;

pub use html::{HtmlOptions, Split as HtmlSplit};
pub use zip::unzip;

/// The Lua code that marks a document's structure for the conversion,
/// to run before the document (see the file's comments).
pub const SUPPORT: &str = include_str!("retex-odf.lua");

/// How to convert.
pub struct Options<'a> {
    /// The data of a font file, by the font's PostScript name.
    pub find_font: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// The data of a file the document refers to (a movie), by its name.
    pub read_file: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// Presentations: a slide per page, where a beamer frame's pages (its
    /// overlays) are otherwise one slide and its animations.
    pub slide_per_page: bool,
}

/// The converted document.
pub struct Converted {
    /// The package.
    pub data: Vec<u8>,
    /// What could not be converted, one note each.
    pub warnings: Vec<String>,
}

/// Converts every page of `pdf` to a slide of an ODP presentation.
pub fn odp(pdf: &PdfFile, opts: &Options) -> Converted {
    odp::convert(pdf, opts)
}

/// Converts every page of `pdf` to a slide of a PPTX presentation
/// (Office Open XML, as PowerPoint reads it): a slide per beamer frame,
/// its overlays as animations.
pub fn pptx(pdf: &PdfFile, opts: &Options) -> Converted {
    pptx::convert(pdf, opts)
}

/// Converts the pages of `pdf` to the flowing text of an ODT document.
pub fn odt(pdf: &PdfFile, opts: &Options) -> Converted {
    odt::convert(pdf, opts)
}

/// Converts the pages of `pdf` to the flowing text of an HTML document
/// (one file: fonts, pictures and images in it).
pub fn html(pdf: &PdfFile, opts: &Options) -> Converted {
    let mut f = html_files(pdf, opts, &HtmlOptions::default(), "document");
    Converted {
        data: f.files.swap_remove(0).1,
        warnings: f.warnings,
    }
}

/// An HTML document as files.
pub struct HtmlFiles {
    /// The files (path relative to the output directory, data): the
    /// first page, `<stem>.html`, first.
    pub files: Vec<(String, Vec<u8>)>,
    /// What could not be converted, one note each.
    pub warnings: Vec<String>,
}

/// Converts the pages of `pdf` to the flowing text of an HTML document,
/// as `html` says: one file, or pages `<stem>.html`, `<stem>-1.html`, ...
/// and the files beside them in `<stem>_files/`.
pub fn html_files(pdf: &PdfFile, opts: &Options, html: &HtmlOptions, stem: &str) -> HtmlFiles {
    let mut f = flow::read(odt::build(pdf, opts));
    if f.title.is_none() {
        f.title = info_title(pdf);
    }
    HtmlFiles {
        files: html::write_files(&f, html, stem),
        warnings: f.warnings,
    }
}

/// The title in the information dictionary of `pdf` (hyperref's
/// `pdftitle`), for a document without `\maketitle`.
fn info_title(pdf: &PdfFile) -> Option<String> {
    use retex_pdf_reader::Object;
    let info = pdf.resolve(pdf.trailer().get(b"Info")?)?;
    let title = pdf.resolve(info.as_dict()?.get(b"Title")?)?;
    let Object::String(b) = &*title else {
        return None;
    };
    // A literal string as written (with its escapes).
    let unescaped;
    let b = match b.strip_prefix(b"(").and_then(|r| r.strip_suffix(b")")) {
        Some(inner) => {
            unescaped = unescape(inner);
            &unescaped
        }
        None => b,
    };
    let s = if let Some(u) = b.strip_prefix(&[0xfe, 0xff]) {
        let units: Vec<u16> = u
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if let Some(u) = b.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        String::from_utf8_lossy(u).into_owned()
    } else {
        b.iter().map(|&c| char::from(c)).collect()
    };
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}

/// The bytes of a PDF literal string's text (`\376`, `\(`, `\n`...).
fn unescape(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] != b'\\' || i + 1 == s.len() {
            out.push(s[i]);
            i += 1;
            continue;
        }
        let c = s[i + 1];
        i += 2;
        match c {
            b'0'..=b'7' => {
                let mut n = u32::from(c - b'0');
                for _ in 0..2 {
                    match s.get(i) {
                        Some(&d @ b'0'..=b'7') => {
                            n = n * 8 + u32::from(d - b'0');
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(n as u8);
            }
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'\n' | b'\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// Converts the pages of `pdf` to the flowing text of a DOCX document
/// (Office Open XML, as Word reads it).
pub fn docx(pdf: &PdfFile, opts: &Options) -> Converted {
    let f = flow::read(odt::build(pdf, opts));
    Converted {
        data: docx::write(&f),
        warnings: f.warnings,
    }
}

/// A Markdown document and its pictures.
pub struct Markdown {
    /// The document.
    pub text: String,
    /// The pictures: name in the media directory, data.
    pub files: Vec<(String, Vec<u8>)>,
    /// What could not be converted, one note each.
    pub warnings: Vec<String>,
}

/// Converts the pages of `pdf` to the flowing text of a Markdown
/// document, whose pictures are files in directory `media`.
pub fn markdown(pdf: &PdfFile, opts: &Options, media: &str) -> Markdown {
    let f = flow::read(odt::build(pdf, opts));
    let m = md::write(&f, media);
    Markdown {
        text: m.text,
        files: m.files,
        warnings: f.warnings,
    }
}
