//! Reading PDF files for inclusion: page count and page boxes for
//! `\saveimageresource`, and (for the backend) the objects of a page.
//!
//! Not implemented yet: [`PdfFile::parse`] reports PDF files as unsupported.

use crate::{Error, PageBox};

/// A parsed PDF file.
#[derive(Debug)]
pub struct PdfFile {
    pages: u32,
}

impl PdfFile {
    /// Parses `data`.
    pub fn parse(_data: &[u8]) -> Result<PdfFile, Error> {
        Err(Error::Malformed(
            "PDF inclusion is not supported yet".into(),
        ))
    }

    /// The number of pages.
    pub fn page_count(&self) -> u32 {
        self.pages
    }

    /// The box `which` of page `page` (1-based), with LuaTeX's fallbacks,
    /// as `[llx, lly, urx, ury]` in PostScript points.
    pub fn page_box(&self, _page: u32, _which: PageBox) -> Option<[f64; 4]> {
        None
    }
}
