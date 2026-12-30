//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! OpenDocument output: the pages of a PDF file typeset with the support
//! code ([`SUPPORT`]) as an ODP presentation ([`odp`]) or an ODT text
//! document ([`odt`]); the presentation also as PPTX ([`pptx`]), the text
//! document as HTML ([`html`]), EPUB ([`epub`]), Markdown ([`markdown`])
//! or DOCX ([`docx`]).
//!
//! The PDF content streams are interpreted by `retex-svg`; the marks of
//! the support code give their structure (`collect`). What the two front
//! ends share: the paragraphs, their lines, lists and spans (`para`), the
//! fonts and automatic styles (`styles`), the pictures cut out of a page
//! (`picture`) and the package (`package`). The ODP and PPTX writers
//! share a model of the slides (`slides`); the text document is a
//! [`retex_flow::Flow`] (`build`), which the ODT (`odt`), HTML, EPUB,
//! Markdown and DOCX writers read. HTML and EPUB have their markup and
//! styles in common (`markup`, `webstyle`). DOCX and PPTX are Office
//! Open XML packages (`opc`).

mod bidi;
mod boxes;
mod build;
mod collect;
mod docx;
mod epub;
mod formulas;
mod groups;
mod headings;
mod html;
mod inlines;
mod markup;
mod master;
mod md;
mod metadata;
mod odp;
mod odt;
mod odtstyles;
#[allow(dead_code)] // what the DOCX writer does not use
mod opc;
mod package;
mod pagewords;
mod para;
mod picture;
mod pptx;
mod references;
mod roles;
mod running;
mod slides;
mod store;
mod styles;
mod svgpng;
mod tree;
mod webfont;
mod webreferences;
mod webstyle;
mod webtable;
mod webtext;
mod wordnumbering;
mod wordstyles;
mod zip;

use retex_flow::{Flow, Formula};
use retex_pdf_reader::PdfFile;

pub use epub::EpubOptions;
pub use html::HtmlOptions;
pub use markup::{Layout, Split as HtmlSplit};
pub use styles::FontFile;
pub use webreferences::PageReferences;
pub use zip::unzip;

/// The Lua code that marks a document's structure for the conversion,
/// to run before the document (see the file's comments).
pub const SUPPORT: &str = concat!(
    include_str!("retex-odf.lua"),
    include_str!("retex-math.lua")
);

/// How to convert.
pub struct Options<'a> {
    /// A font's file, by the font's PostScript name.
    pub find_font: &'a dyn Fn(&str) -> Option<FontFile>,
    /// The data of a file the document refers to (a movie), by its name.
    pub read_file: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// Presentations: a slide per page, where a beamer frame's pages (its
    /// overlays) are otherwise one slide and its animations.
    pub slide_per_page: bool,
    /// ODT and DOCX: the formulas whose structure is known are formulas of
    /// the word processor, which its editor opens (otherwise pictures).
    pub editable_formulas: bool,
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
    let mut f = editable(build::build(pdf, opts), opts, &formulas::one_picture).without_pages();
    let warnings = std::mem::take(&mut f.warnings);
    Converted {
        data: odt::write(f),
        warnings,
    }
}

/// `f` with the formulas that `can` chooses as formulas, if `opts` asks
/// for them, and a warning about those that stay pictures.
fn editable(f: Flow, opts: &Options, can: &dyn Fn(&Formula) -> bool) -> Flow {
    if !opts.editable_formulas {
        return f.with_shown_formulas();
    }
    let mut f = f.with_formulas(can);
    f.warnings.extend(formulas::pictures_note(&f.blocks));
    f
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
    let mut f = build::build(pdf, opts).without_pages().with_shown_labels();
    let end_notes = inlines::one_kind_of_notes(&mut f.blocks);
    let pages = html.page_references.unwrap_or(match html.layout {
        Layout::Simple => PageReferences::Replace,
        Layout::Accurate => PageReferences::Keep,
    });
    if pages == PageReferences::Replace {
        webreferences::replace_pages(&mut f);
    }
    HtmlFiles {
        files: html::write_files(&f, html, end_notes, stem),
        warnings: f.warnings,
    }
}

/// Converts the pages of `pdf` to the flowing text of a DOCX document
/// (Office Open XML, as Word reads it).
pub fn docx(pdf: &PdfFile, opts: &Options) -> Converted {
    let mut f = editable(build::build(pdf, opts), opts, &formulas::has_picture)
        .without_pages()
        .with_shown_labels();
    let warnings = std::mem::take(&mut f.warnings);
    Converted {
        data: docx::write(f),
        warnings,
    }
}

/// Converts the pages of `pdf` to the flowing text of an EPUB
/// publication, as `epub` says; `job`: the name of a document without a
/// title.
pub fn epub(pdf: &PdfFile, opts: &Options, epub: &EpubOptions, job: &str) -> Converted {
    let mut f = build::build(pdf, opts).with_shown_labels();
    let end_notes = inlines::one_kind_of_notes(&mut f.blocks);
    if epub.page_references == PageReferences::Replace {
        webreferences::replace_pages(&mut f);
    }
    let mut warnings = std::mem::take(&mut f.warnings);
    let (data, more) = epub::write(&f, epub, end_notes, job, &metadata::modified(pdf));
    warnings.extend(more);
    Converted { data, warnings }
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
/// document, whose pictures are files in directory `media`; `pages`: what
/// becomes of references to pages.
pub fn markdown(pdf: &PdfFile, opts: &Options, media: &str, pages: PageReferences) -> Markdown {
    let mut f = build::build(pdf, opts)
        .without_pages()
        .with_shown_labels()
        .with_shown_formulas();
    inlines::one_kind_of_notes(&mut f.blocks);
    if pages == PageReferences::Replace {
        webreferences::replace_pages(&mut f);
    }
    let m = md::write(&f, media);
    Markdown {
        text: m.text,
        files: m.files,
        warnings: f.warnings,
    }
}
