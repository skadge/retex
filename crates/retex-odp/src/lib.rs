//! OpenDocument output: the pages of a PDF file as an ODP presentation.
//!
//! Each page becomes a slide (`draw:page`) of the page's size. The PDF
//! content streams are interpreted by `retex-svg`:
//!
//! * the text becomes text boxes (`draw:frame` with `draw:text-box`), one
//!   per line, in the document's fonts (embedded in the package when their
//!   files are found), so that it can be edited;
//! * everything else (rules, backgrounds, pictures, mathematics drawn by
//!   glyphs that are not text) is drawn by one SVG picture per slide,
//!   under the text.

mod collect;
mod layout;
mod styles;
mod zip;

use std::fmt::Write as _;

use retex_image::pdf::PdfFile;

use collect::{Collector, PageData, Probe};
use layout::Styles;
use styles::{Fonts, StyleSet, escape, pt};

pub use zip::unzip;

/// The Lua code that marks a document's structure for the conversion,
/// to run before the document (see the file's comments).
pub const SUPPORT: &str = include_str!("retex-odp.lua");

/// How to convert.
pub struct Options<'a> {
    /// The data of a font file, by the font's PostScript name.
    pub find_font: &'a dyn Fn(&str) -> Option<Vec<u8>>,
}

/// The converted document.
pub struct Converted {
    /// The ODP package.
    pub odp: Vec<u8>,
    /// What could not be converted, one note each.
    pub warnings: Vec<String>,
}

/// Converts every page of `pdf`.
pub fn convert(pdf: &PdfFile, opts: &Options) -> Converted {
    // Two passes: which formulas are pictures, then the pages.
    let mut probe = Probe::new(Fonts::new(opts.find_font));
    let _ = retex_svg::convert_pages(pdf, &mut probe);
    let mut c = Collector::new(probe.pictures);
    let (pages, warnings) = retex_svg::convert_pages(pdf, &mut c);
    c.finish_page();
    let mut files: Vec<(String, &'static str, Vec<u8>)> = Vec::new();
    let mut styles = Styles {
        fonts: probe.fonts,
        text: StyleSet::new("text", "T"),
        para: StyleSet::new("paragraph", "P"),
        lists: StyleSet::new_list("L"),
        images: Default::default(),
        files: Vec::new(),
    };
    let mut body = String::new();
    for (k, page) in pages.iter().enumerate() {
        let num = k + 1;
        let _ = writeln!(
            body,
            "<draw:page draw:name=\"page{num}\" draw:style-name=\"dp1\" draw:master-page-name=\"Default\">"
        );
        let empty = PageData::default();
        let data = c.pages.get(k).unwrap_or(&empty);
        if std::env::var_os("RETEX_ODP_DEBUG").is_some() {
            let mut d = String::new();
            data.root.dump(0, &mut d);
            eprintln!("--- page {num} {:?}\n{d}", data.frame);
        }
        let s = layout::slide(num, data, page, &mut styles);
        body.push_str(&s.xml);
        for (name, data) in s.pictures {
            files.push((name, "image/svg+xml", data));
        }
        body.push_str("</draw:page>\n");
    }
    files.append(&mut styles.files);
    let decls = styles.fonts.decls();
    for f in styles.fonts.faces.values() {
        if let Some((path, data)) = &f.file {
            files.push((path.clone(), "application/x-font-otf", data.clone()));
        }
    }
    let auto_styles = format!("{}{}{}", styles.text.xml, styles.para.xml, styles.lists.xml);
    let content = format!(
        "{XML_HEAD}<office:document-content {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:automatic-styles>\n\
         <style:style style:name=\"dp1\" style:family=\"drawing-page\"/>\n\
         <style:style style:name=\"grPic\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:style>\n\
         <style:style style:name=\"grText\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:auto-grow-height=\"false\" draw:auto-grow-width=\"false\" fo:wrap-option=\"no-wrap\" draw:textarea-vertical-align=\"top\" fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"0pt\" fo:padding-right=\"0pt\"/></style:style>\n\
         <style:style style:name=\"prText\" style:family=\"presentation\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:auto-grow-height=\"false\" draw:auto-grow-width=\"false\" fo:wrap-option=\"no-wrap\" draw:textarea-vertical-align=\"top\" draw:fit-to-size=\"false\" style:shrink-to-fit=\"false\" fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"0pt\" fo:padding-right=\"0pt\"/></style:style>\n\
         {}</office:automatic-styles>\n\
         <office:body><office:presentation>\n{body}</office:presentation></office:body>\n\
         </office:document-content>\n",
        auto_styles
    );
    let (w, h) = pages
        .first()
        .map_or((364.19, 273.14), |p| (p.width, p.height));
    let styles_xml = format!(
        "{XML_HEAD}<office:document-styles {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:styles>\n\
         <style:default-style style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:default-style>\n\
         </office:styles>\n\
         <office:automatic-styles>\n\
         <style:page-layout style:name=\"PM1\"><style:page-layout-properties fo:margin-top=\"0pt\" fo:margin-bottom=\"0pt\" fo:margin-left=\"0pt\" fo:margin-right=\"0pt\" fo:page-width=\"{}\" fo:page-height=\"{}\" style:print-orientation=\"landscape\"/></style:page-layout>\n\
         <style:style style:name=\"Mdp1\" style:family=\"drawing-page\"><style:drawing-page-properties draw:fill=\"solid\" draw:fill-color=\"#ffffff\" draw:background-size=\"full\"/></style:style>\n\
         </office:automatic-styles>\n\
         <office:master-styles>\n\
         <style:master-page style:name=\"Default\" style:page-layout-name=\"PM1\" draw:style-name=\"Mdp1\"/>\n\
         </office:master-styles>\n\
         </office:document-styles>\n",
        pt(w),
        pt(h)
    );
    let meta = format!(
        "{XML_HEAD}<office:document-meta {NS} office:version=\"1.3\"><office:meta><meta:generator>retex/{}</meta:generator></office:meta></office:document-meta>\n",
        env!("CARGO_PKG_VERSION")
    );
    let settings = format!(
        "{XML_HEAD}<office:document-settings {NS} office:version=\"1.3\"><office:settings><config:config-item-set config:name=\"ooo:configuration-settings\"><config:config-item config:name=\"EmbedFonts\" config:type=\"boolean\">true</config:config-item></config:config-item-set></office:settings></office:document-settings>\n"
    );
    let mut manifest = format!(
        "{XML_HEAD}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">\n\
         <manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.3\" manifest:media-type=\"{MIME}\"/>\n"
    );
    for (name, _) in [
        ("content.xml", ()),
        ("styles.xml", ()),
        ("meta.xml", ()),
        ("settings.xml", ()),
    ] {
        let _ = writeln!(
            manifest,
            "<manifest:file-entry manifest:full-path=\"{name}\" manifest:media-type=\"text/xml\"/>"
        );
    }
    for (name, mime, _) in &files {
        let _ = writeln!(
            manifest,
            "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{mime}\"/>",
            escape(name)
        );
    }
    manifest.push_str("</manifest:manifest>\n");
    let mut z = zip::Zip::default();
    // The media type first, stored: what identifies the package.
    z.add("mimetype", MIME.as_bytes(), false);
    z.add("META-INF/manifest.xml", manifest.as_bytes(), true);
    z.add("content.xml", content.as_bytes(), true);
    z.add("styles.xml", styles_xml.as_bytes(), true);
    z.add("meta.xml", meta.as_bytes(), true);
    z.add("settings.xml", settings.as_bytes(), true);
    for (name, _, data) in &files {
        z.add(
            name,
            data,
            !name.starts_with("Pictures/") || name.ends_with(".svg"),
        );
    }
    Converted {
        odp: z.finish(),
        warnings,
    }
}

const MIME: &str = "application/vnd.oasis.opendocument.presentation";

const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
     xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
     xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
     xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
     xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
     xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
     xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
     xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" \
     xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
     xmlns:presentation=\"urn:oasis:names:tc:opendocument:xmlns:presentation:1.0\" \
     xmlns:smil=\"urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0\" \
     xmlns:anim=\"urn:oasis:names:tc:opendocument:xmlns:animation:1.0\" \
     xmlns:config=\"urn:oasis:names:tc:opendocument:xmlns:config:1.0\" \
     xmlns:xhtml=\"http://www.w3.org/1999/xhtml\"";
