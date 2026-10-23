//! OpenDocument output: the pages of a PDF file typeset with the support
//! code ([`SUPPORT`]) as an ODP presentation ([`odp`]) or an ODT text
//! document ([`odt`]).
//!
//! The PDF content streams are interpreted by `retex-svg`; the marks of
//! the support code give their structure (`collect`). What the two front
//! ends share: the paragraphs, their lines, lists and spans (`para`), the
//! fonts and automatic styles (`styles`), the pictures cut out of a page
//! (`picture`) and the package (`package`).

mod collect;
mod odp;
mod odt;
mod package;
mod para;
mod picture;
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

/// Converts the pages of `pdf` to the flowing text of an ODT document.
pub fn odt(pdf: &PdfFile, opts: &Options) -> Converted {
    odt::convert(pdf, opts)
}
