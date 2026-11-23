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
mod md;
mod odp;
mod odt;
#[allow(dead_code)] // what the DOCX writer does not use
mod opc;
mod package;
mod para;
mod picture;
mod pptx;
mod running;
mod slides;
mod styles;
mod zip;

use retex_image::pdf::PdfFile;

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
    let f = flow::read(odt::build(pdf, opts));
    Converted {
        data: html::write(&f).into_bytes(),
        warnings: f.warnings,
    }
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
