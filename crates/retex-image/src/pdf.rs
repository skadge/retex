//! Pages of PDF files as images, and of SVG files, which are converted to
//! PDF first (the files are read by `retex-pdf-reader`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use retex_pdf_reader::PdfFile;

use crate::{Error, Info, Kind, PageBox, svg};

/// An included file whose pages are images.
#[derive(Clone, Debug)]
pub struct IncludedPdf {
    /// The PDF file, or the one that an SVG file was converted to.
    pub file: Rc<PdfFile>,
    /// For a file converted from SVG, what could not be converted.
    pub notes: Rc<[String]>,
}

/// Reads the file at `path`; an SVG file is converted first.
fn open(path: &Path) -> Result<IncludedPdf, Error> {
    let data =
        std::fs::read(path).map_err(|e| Error::Malformed(format!("{}: {e}", path.display())))?;
    let (pdf, notes) = if svg::is_svg(&data) {
        let c = svg::to_pdf_cached(&data, path.parent())?;
        (c.pdf, c.warnings)
    } else {
        (data, Vec::new())
    };
    Ok(IncludedPdf {
        file: Rc::new(PdfFile::from_vec(pdf)?),
        notes: notes.into(),
    })
}

/// The parsed file at `path`, shared: a file is read and parsed once per
/// thread as long as its size and modification time do not change.
/// `\saveimageresource` of every page of a file, and the backend writing
/// them, then cost one read and one cross-reference parse in all.
pub fn open_cached(path: &Path) -> Result<IncludedPdf, Error> {
    type Key = (u64, Option<std::time::SystemTime>);
    thread_local! {
        static CACHE: RefCell<HashMap<std::path::PathBuf, (Key, IncludedPdf)>> =
            RefCell::new(HashMap::new());
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| Error::Malformed(format!("{}: {e}", path.display())))?;
    let key = (meta.len(), meta.modified().ok());
    if let Some(f) = CACHE.with_borrow(|c| {
        c.get(path)
            .filter(|(k, _)| *k == key)
            .map(|(_, f)| f.clone())
    }) {
        return Ok(f);
    }
    let f = open(path)?;
    CACHE.with_borrow_mut(|c| c.insert(path.to_path_buf(), (key, f.clone())));
    Ok(f)
}

/// What `\saveimageresource` learns from page `page` of a parsed PDF file.
/// The errors carry LuaTeX's messages ("required page '5' does not
/// exist"). `notes` are those of a conversion from SVG.
pub(crate) fn info(
    doc: &PdfFile,
    notes: &[String],
    page: u32,
    page_box: PageBox,
) -> Result<Info, Error> {
    let p = doc.page(page)?;
    let mut warnings = Vec::new();
    if p.bad_rotate {
        warnings.push(("pdf inclusion".to_owned(), BAD_ROTATE.to_owned()));
    }
    for n in notes {
        warnings.push(("svg inclusion".to_owned(), n.clone()));
    }
    Ok(Info {
        kind: Kind::Pdf,
        width_px: 0,
        height_px: 0,
        x_dpi: 0,
        y_dpi: 0,
        pages: doc.page_count(),
        bbox: Some(p.bbox(page_box)),
        warnings,
        rotate: p.rotate,
        pdf_version: Some(doc.version()),
    })
}

/// LuaTeX's message when the file's version `found` is newer than the
/// output's (`\pdfvariable majorversion`/`minorversion`). With
/// `\pdfvariable inclusionerrorlevel` > 0 it is a fatal error, otherwise a
/// warning (category `pdf inclusion`).
pub fn version_message(found: (u32, u32), allowed: (u32, u32)) -> Option<String> {
    (found > allowed).then(|| {
        format!(
            "PDF inclusion: found PDF version '{}.{}', but at most version '{}.{}' allowed",
            found.0, found.1, allowed.0, allowed.1
        )
    })
}

/// LuaTeX's warning for a `/Rotate` that is not a multiple of 90.
pub const BAD_ROTATE: &str = "/Rotate parameter in PDF file not multiple of 90 degrees";

#[cfg(test)]
mod tests {
    //! Against LuaTeX 1.22, with the files of `retex-pdf-reader`.

    use super::*;
    use crate::natural_size;

    fn data(name: &str) -> Vec<u8> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../retex-pdf-reader/tests/data");
        std::fs::read(dir.join(name)).unwrap()
    }

    /// (file, page, box, `\wd`, `\ht`) of `\useimageresource`, from LuaTeX.
    const SIZES: &[(&str, u32, PageBox, i32, i32)] = &[
        ("boxes.pdf", 1, PageBox::Media, 13156352, 19734528),
        ("boxes.pdf", 1, PageBox::Crop, 13156352, 19734528),
        ("boxes.pdf", 1, PageBox::Bleed, 13156352, 19734528),
        ("boxes.pdf", 1, PageBox::Trim, 13156352, 19734528),
        ("boxes.pdf", 1, PageBox::Art, 13156352, 19734528),
        ("boxes.pdf", 2, PageBox::Media, 13156352, 20392346),
        ("boxes.pdf", 2, PageBox::Crop, 10853990, 18089984),
        ("boxes.pdf", 2, PageBox::Bleed, 12366971, 19602964),
        ("boxes.pdf", 2, PageBox::Trim, 9867264, 17103258),
        ("boxes.pdf", 2, PageBox::Art, 8551629, 15787622),
        ("boxes.pdf", 3, PageBox::Media, 19734528, 13156352),
        ("boxes.pdf", 3, PageBox::Crop, 19734528, 13156352),
        ("boxes.pdf", 3, PageBox::Bleed, 19734528, 13156352),
        ("boxes.pdf", 3, PageBox::Trim, 19734528, 13156352),
        ("boxes.pdf", 3, PageBox::Art, 19734528, 13156352),
        ("boxes.pdf", 4, PageBox::Media, 13156352, 19734528),
        ("boxes.pdf", 4, PageBox::Crop, 17103258, 23681434),
        ("boxes.pdf", 4, PageBox::Bleed, 17103258, 23681434),
        ("boxes.pdf", 4, PageBox::Trim, 17103258, 23681434),
        ("boxes.pdf", 4, PageBox::Art, 17103258, 23681434),
        ("boxes.pdf", 5, PageBox::Media, 13156352, 19734528),
        ("boxes.pdf", 5, PageBox::Crop, 13156352, 19734528),
        ("boxes.pdf", 5, PageBox::Bleed, 13156352, 19734528),
        ("boxes.pdf", 5, PageBox::Trim, 9867264, 17103258),
        ("boxes.pdf", 5, PageBox::Art, 13156352, 19734528),
        ("boxes.pdf", 6, PageBox::Media, 13156352, 19734528),
        ("boxes.pdf", 6, PageBox::Crop, 10525082, 17103258),
        ("boxes.pdf", 6, PageBox::Bleed, 10525082, 17103258),
        ("boxes.pdf", 6, PageBox::Trim, 10525082, 17103258),
        ("boxes.pdf", 6, PageBox::Art, 10525082, 17103258),
        ("boxes.pdf", 7, PageBox::Media, 19734528, 13156352),
        ("boxes.pdf", 7, PageBox::Crop, 18089984, 10853990),
        ("boxes.pdf", 7, PageBox::Bleed, 18089984, 10853990),
        ("boxes.pdf", 7, PageBox::Trim, 18089984, 10853990),
        ("boxes.pdf", 7, PageBox::Art, 18089984, 10853990),
        ("boxes.pdf", 8, PageBox::Media, 19750973, 13189243),
        ("boxes.pdf", 8, PageBox::Crop, 19750973, 13189243),
        ("boxes.pdf", 8, PageBox::Bleed, 19750973, 13189243),
        ("boxes.pdf", 8, PageBox::Trim, 19750973, 13189243),
        ("boxes.pdf", 8, PageBox::Art, 19750973, 13189243),
        ("boxes.pdf", 9, PageBox::Media, 13156352, 19734528),
        ("boxes.pdf", 9, PageBox::Crop, 13156352, 19734528),
        ("boxes.pdf", 9, PageBox::Bleed, 13156352, 19734528),
        ("boxes.pdf", 9, PageBox::Trim, 13156352, 19734528),
        ("boxes.pdf", 9, PageBox::Art, 13156352, 19734528),
        ("boxes.pdf", 10, PageBox::Media, 13156352, 19734528),
        ("boxes.pdf", 10, PageBox::Crop, 11840717, 18418893),
        ("boxes.pdf", 10, PageBox::Bleed, 12169626, 20063437),
        ("boxes.pdf", 10, PageBox::Trim, 11840717, 18418893),
        ("boxes.pdf", 10, PageBox::Art, 11840717, 18418893),
        ("boxes.pdf", 11, PageBox::Media, 13156352, 19734528),
        ("boxes.pdf", 11, PageBox::Crop, 13156352, 13156352),
        ("boxes.pdf", 11, PageBox::Bleed, 13156352, 13156352),
        ("boxes.pdf", 11, PageBox::Trim, 13156352, 13156352),
        ("boxes.pdf", 11, PageBox::Art, 13156352, 13156352),
        ("boxes.pdf", 12, PageBox::Media, 13156352, 19734528),
        ("boxes.pdf", 12, PageBox::Crop, 10853990, 18089984),
        ("boxes.pdf", 12, PageBox::Bleed, 10853990, 18089984),
        ("boxes.pdf", 12, PageBox::Trim, 10853990, 18089984),
        ("boxes.pdf", 12, PageBox::Art, 10853990, 18089984),
        ("boxes.pdf", 13, PageBox::Media, 26312705, 19742649),
        ("boxes.pdf", 13, PageBox::Crop, 26312705, 19742649),
        ("boxes.pdf", 13, PageBox::Bleed, 26312705, 19742649),
        ("boxes.pdf", 13, PageBox::Trim, 26312705, 19742649),
        ("boxes.pdf", 13, PageBox::Art, 26312705, 19742649),
        ("inherit.pdf", 1, PageBox::Media, 6578176, 6578176),
        ("inherit.pdf", 1, PageBox::Crop, 5262541, 5920358),
        ("inherit.pdf", 1, PageBox::Bleed, 3617997, 3617997),
        ("inherit.pdf", 1, PageBox::Trim, 2631270, 2631270),
        ("inherit.pdf", 1, PageBox::Art, 1315635, 1315635),
        ("inherit.pdf", 2, PageBox::Media, 5098086, 6578176),
        ("inherit.pdf", 2, PageBox::Crop, 5262541, 5920358),
        ("inherit.pdf", 2, PageBox::Bleed, 3617997, 3617997),
        ("inherit.pdf", 2, PageBox::Trim, 2631270, 2631270),
        ("inherit.pdf", 2, PageBox::Art, 1315635, 1315635),
        ("inherit.pdf", 3, PageBox::Media, 6578176, 6578176),
        ("inherit.pdf", 3, PageBox::Crop, 6578176, 6578176),
        ("inherit.pdf", 3, PageBox::Bleed, 3617997, 3617997),
        ("inherit.pdf", 3, PageBox::Trim, 2631270, 2631270),
        ("inherit.pdf", 3, PageBox::Art, 1315635, 1315635),
        ("objstm.pdf", 1, PageBox::Media, 7893811, 9209446),
        ("objstm.pdf", 1, PageBox::Crop, 7893811, 9209446),
        ("objstm.pdf", 1, PageBox::Bleed, 7893811, 9209446),
        ("objstm.pdf", 1, PageBox::Trim, 7893811, 9209446),
        ("objstm.pdf", 1, PageBox::Art, 7893811, 9209446),
        ("objstm.pdf", 2, PageBox::Media, 5065196, 5788795),
        ("objstm.pdf", 2, PageBox::Crop, 5065196, 5788795),
        ("objstm.pdf", 2, PageBox::Bleed, 5065196, 5788795),
        ("objstm.pdf", 2, PageBox::Trim, 5065196, 5788795),
        ("objstm.pdf", 2, PageBox::Art, 5065196, 5788795),
    ];

    #[test]
    fn natural_sizes_match_luatex() {
        let mut files: HashMap<&str, PdfFile> = HashMap::new();
        for &(name, page, which, w, h) in SIZES {
            let f = files
                .entry(name)
                .or_insert_with(|| PdfFile::from_vec(data(name)).unwrap());
            let got = info(f, &[], page, which).unwrap();
            assert_eq!(natural_size(&got), (w, h), "{name} page {page} {which:?}");
        }
    }

    #[test]
    fn rotation_warning() {
        let f = PdfFile::from_vec(data("boxes.pdf")).unwrap();
        let got = info(&f, &[], 9, PageBox::Crop).unwrap();
        assert_eq!(
            got.warnings,
            [("pdf inclusion".to_owned(), BAD_ROTATE.to_owned())]
        );
        assert!(info(&f, &[], 8, PageBox::Crop).unwrap().warnings.is_empty());
    }

    #[test]
    fn version_messages() {
        assert_eq!(
            version_message((1, 6), (1, 4)).as_deref(),
            Some("PDF inclusion: found PDF version '1.6', but at most version '1.4' allowed")
        );
        assert_eq!(version_message((1, 7), (1, 7)), None);
        assert!(version_message((2, 0), (1, 7)).is_some());
    }
}
