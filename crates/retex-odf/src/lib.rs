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
//! share a model of the slides (`slides`); the text document is a
//! [`retex_flow::Flow`] (`build`), which the ODT (`odt`), HTML, Markdown
//! and DOCX writers read. DOCX and PPTX are Office
//! Open XML packages (`opc`).

mod boxes;
mod build;
mod collect;
mod docx;
mod formulas;
mod groups;
mod headings;
mod html;
mod inlines;
mod master;
mod md;
mod odp;
mod odt;
mod odtstyles;
#[allow(dead_code)] // what the DOCX writer does not use
mod opc;
mod package;
mod para;
mod picture;
mod pptx;
mod roles;
mod running;
mod slides;
mod store;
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
pub const SUPPORT: &str = concat!(
    include_str!("retex-odf.lua"),
    include_str!("retex-math.lua")
);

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
    let mut f = build::build(pdf, opts);
    let warnings = std::mem::take(&mut f.warnings);
    Converted {
        data: odt::write(f),
        warnings,
    }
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
    let mut f = build::build(pdf, opts).with_shown_labels();
    if f.metadata.title.is_none() {
        f.metadata.title = info_title(pdf);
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
    let Object::String(s) = &*title else {
        return None;
    };
    let s = retex_pdf_reader::string::text(s);
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}

/// Converts the pages of `pdf` to the flowing text of a DOCX document
/// (Office Open XML, as Word reads it).
pub fn docx(pdf: &PdfFile, opts: &Options) -> Converted {
    let mut f = build::build(pdf, opts)
        .with_shown_labels()
        .with_shown_formulas();
    let warnings = std::mem::take(&mut f.warnings);
    Converted {
        data: docx::write(f),
        warnings,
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
    let f = build::build(pdf, opts)
        .with_shown_labels()
        .with_shown_formulas();
    let m = md::write(&f, media);
    Markdown {
        text: m.text,
        files: m.files,
        warnings: f.warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PDF file of one empty page, whose title is written `title`.
    fn pdf(title: &str) -> PdfFile {
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]>>".to_owned(),
            format!("<</Title{title}>>"),
        ];
        let mut d = "%PDF-1.7\n".to_owned();
        let mut xref = "xref\n0 5\n0000000000 65535 f \n".to_owned();
        for (i, o) in objects.iter().enumerate() {
            xref += &format!("{:010} 00000 n \n", d.len());
            d += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
        }
        let at = d.len();
        d += &format!("{xref}trailer\n<</Size 5/Root 1 0 R/Info 4 0 R>>\nstartxref\n{at}\n%%EOF\n");
        PdfFile::from_vec(d.into_bytes()).unwrap()
    }

    #[test]
    fn titles_as_literal_and_hexadecimal_strings() {
        let title = |t| info_title(&pdf(t));
        assert_eq!(title("(A \\(b\\))").as_deref(), Some("A (b)"));
        assert_eq!(title("(\\376\\377\\000\\351)").as_deref(), Some("é"));
        assert_eq!(title("<FEFF00E9>").as_deref(), Some("é"));
        assert_eq!(title("( )"), None);
    }
}
