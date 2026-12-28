//! The options of the HTML and EPUB outputs of the library.

use crate::cmdline::OutputFormat;
use crate::embed::{Document, Error};

/// How much of a document's look HTML and EPUB keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The structure, with a short style sheet: the reader's fonts and
    /// sizes, no drop capitals, few classes, named after their purpose.
    Simple,
    /// The document's fonts, sizes, spaces and colours.
    Accurate,
}

/// What HTML and EPUB make of references to pages (`\pageref`); Markdown
/// replaces them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageReferences {
    /// The number of the page in the PDF, a link.
    Keep,
    /// A link without the number ("see here") where the words around it
    /// allow it, in English, French, German, Spanish and Italian.
    Replace,
}

/// How [`Document::to_html_with`](crate::Document::to_html_with) and [`Document::to_epub_with`](crate::Document::to_epub_with) write a
/// document.
///
/// ```
/// let options = retex::WebOptions::new()
///     .layout(retex::Layout::Simple)
///     .css("p { line-height: 1.5 }");
/// # let _ = options;
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebOptions {
    layout: Option<Layout>,
    css: Option<String>,
    page_references: Option<PageReferences>,
}

impl WebOptions {
    /// The default options: [`Layout::Accurate`] for HTML,
    /// [`Layout::Simple`] for EPUB, no other style sheet.
    pub fn new() -> WebOptions {
        WebOptions::default()
    }

    /// How much of the document's look is kept.
    pub fn layout(mut self, layout: Layout) -> WebOptions {
        self.layout = Some(layout);
        self
    }

    /// The text of a style sheet to add after retex's own.
    pub fn css(mut self, css: impl Into<String>) -> WebOptions {
        self.css = Some(css.into());
        self
    }

    /// What becomes of references to pages: by default, they are replaced
    /// in EPUB and in HTML of the simple layout.
    pub fn page_references(mut self, pages: PageReferences) -> WebOptions {
        self.page_references = Some(pages);
        self
    }

    /// The options of the two writers.
    pub(crate) fn writers(&self) -> (retex_odf::HtmlOptions, retex_odf::EpubOptions) {
        let mut html = retex_odf::HtmlOptions::default();
        let mut epub = retex_odf::EpubOptions::default();
        if let Some(layout) = self.layout {
            let layout = match layout {
                Layout::Simple => retex_odf::Layout::Simple,
                Layout::Accurate => retex_odf::Layout::Accurate,
            };
            (html.layout, epub.layout) = (layout, layout);
        }
        if let Some(pages) = self.page_references {
            let pages = match pages {
                PageReferences::Keep => retex_odf::PageReferences::Keep,
                PageReferences::Replace => retex_odf::PageReferences::Replace,
            };
            (html.page_references, epub.page_references) = (Some(pages), pages);
        }
        (html.css, epub.css) = (self.css.clone(), self.css.clone());
        (html, epub)
    }
}

impl Document {
    /// The document as one HTML file (fonts, pictures and images in it).
    pub fn to_html(&self) -> Result<String, Error> {
        self.to_html_with(&WebOptions::new())
    }

    /// The same as `options` say.
    pub fn to_html_with(&self, options: &WebOptions) -> Result<String, Error> {
        let data = self.convert_web(OutputFormat::Html, "", options)?.0;
        Ok(String::from_utf8_lossy(&data).into_owned())
    }

    /// The document as an EPUB publication (`.epub`), its text flowing, a
    /// file per chapter or section and formulas in MathML (experimental).
    pub fn to_epub(&self) -> Result<Vec<u8>, Error> {
        self.to_epub_with(&WebOptions::new())
    }

    /// The same as `options` say.
    pub fn to_epub_with(&self, options: &WebOptions) -> Result<Vec<u8>, Error> {
        Ok(self.convert_web(OutputFormat::Epub, "", options)?.0)
    }
}
