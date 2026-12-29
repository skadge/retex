//! Office Open XML packages (ECMA-376 Part 2, Open Packaging
//! Conventions): the ZIP file of a DOCX or PPTX document, its parts, their
//! content types (`[Content_Types].xml`) and the relationships between
//! them (`_rels/*.rels`), and the units of WordprocessingML,
//! PresentationML and DrawingML.
//!
//! Part names are given without their leading `/` (`word/document.xml`);
//! a relationship's target is written relative to its source's folder, as
//! the specification has it.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use retex_flow::Metadata;

use crate::styles::escape;
use crate::zip::Zip;

/// The XML declaration of every part.
pub const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// Relationship types (ECMA-376 Part 1, the transitional namespace that
/// Word and PowerPoint write).
pub mod rel {
    /// The main part of the package.
    pub const OFFICE_DOCUMENT: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
    /// `docProps/core.xml` (a type of Part 2's namespace).
    pub const CORE_PROPERTIES: &str =
        "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
    pub const EXTENDED_PROPERTIES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
    pub const STYLES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
    pub const NUMBERING: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
    pub const FOOTNOTES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes";
    pub const ENDNOTES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes";
    pub const SETTINGS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";
    pub const FONT_TABLE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable";
    pub const FONT: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/font";
    pub const HEADER: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
    pub const FOOTER: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";
    pub const IMAGE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
    pub const HYPERLINK: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
    pub const THEME: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
    pub const SLIDE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";
    pub const SLIDE_LAYOUT: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
    pub const SLIDE_MASTER: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster";
    pub const NOTES_SLIDE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide";
    pub const NOTES_MASTER: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster";
    pub const PRES_PROPS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps";
    pub const VIEW_PROPS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/viewProps";
    pub const TABLE_STYLES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles";
    /// A movie or a sound of a slide (`a:videoFile`, `a:audioFile`).
    pub const VIDEO: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/video";
    pub const AUDIO: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/audio";
    /// The same file, for Office 2010's media extension (`p14:media`,
    /// [MS-PPTX] 2.3.1.18).
    pub const MEDIA: &str = "http://schemas.microsoft.com/office/2007/relationships/media";
}

/// Content types of the parts.
pub mod ctype {
    pub const RELS: &str = "application/vnd.openxmlformats-package.relationships+xml";
    pub const XML: &str = "application/xml";
    pub const CORE: &str = "application/vnd.openxmlformats-package.core-properties+xml";
    pub const EXTENDED: &str =
        "application/vnd.openxmlformats-officedocument.extended-properties+xml";
    pub const DOCUMENT: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
    pub const STYLES: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";
    pub const NUMBERING: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
    pub const FOOTNOTES: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml";
    pub const ENDNOTES: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml";
    pub const SETTINGS: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml";
    pub const FONT_TABLE: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml";
    pub const HEADER: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml";
    pub const FOOTER: &str =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml";
    /// A font part of a presentation (an Embedded OpenType file).
    pub const FONT_DATA: &str = "application/x-fontdata";
    pub const OBFUSCATED_FONT: &str =
        "application/vnd.openxmlformats-officedocument.obfuscatedFont";
    pub const THEME: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
    pub const PRESENTATION: &str =
        "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";
    pub const SLIDE: &str =
        "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
    pub const SLIDE_LAYOUT: &str =
        "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml";
    pub const SLIDE_MASTER: &str =
        "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml";
    pub const NOTES_SLIDE: &str =
        "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml";
    pub const NOTES_MASTER: &str =
        "application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml";
    pub const PRES_PROPS: &str =
        "application/vnd.openxmlformats-officedocument.presentationml.presProps+xml";
    pub const VIEW_PROPS: &str =
        "application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml";
    pub const TABLE_STYLES: &str =
        "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml";
}

/// A relationship of a part (or of the package).
#[derive(Clone, Debug)]
struct Rel {
    id: String,
    kind: String,
    /// A part name, or an external URL.
    target: String,
    external: bool,
}

/// An OOXML package being built.
#[derive(Default)]
pub struct Package {
    /// The parts in the order they are added: name and data.
    parts: Vec<(String, Vec<u8>)>,
    /// Content types by extension (`png`), and by part.
    defaults: BTreeMap<String, String>,
    overrides: BTreeMap<String, String>,
    /// The relationships of each source part (`""`: the package).
    rels: BTreeMap<String, Vec<Rel>>,
}

impl Package {
    /// An empty package (with the content types of relationships and
    /// plain XML parts).
    pub fn new() -> Package {
        let mut p = Package::default();
        p.defaults.insert("rels".to_owned(), ctype::RELS.to_owned());
        p.defaults.insert("xml".to_owned(), ctype::XML.to_owned());
        p
    }

    /// Adds part `name` of content type `content_type`.
    pub fn add_part(&mut self, name: &str, content_type: &str, data: impl Into<Vec<u8>>) {
        let ext = extension(name);
        if self.defaults.get(&ext).map(String::as_str) != Some(content_type) {
            self.overrides
                .insert(name.to_owned(), content_type.to_owned());
        }
        self.parts.push((name.to_owned(), data.into()));
    }

    /// Adds a media part (an image, a font): its type is the default of
    /// its extension.
    pub fn add_media(&mut self, name: &str, content_type: &str, data: impl Into<Vec<u8>>) {
        let ext = extension(name);
        self.defaults
            .entry(ext)
            .or_insert_with(|| content_type.to_owned());
        self.add_part(name, content_type, data);
    }

    /// Replaces the data of part `name`, added before (a part written
    /// once the ids of its relationships are known).
    pub fn replace_part(&mut self, name: &str, data: impl Into<Vec<u8>>) {
        if let Some(p) = self.parts.iter_mut().find(|(n, _)| n == name) {
            p.1 = data.into();
        }
    }

    /// Whether the package has part `name`.
    pub fn has_part(&self, name: &str) -> bool {
        self.parts.iter().any(|(n, _)| n == name)
    }

    /// A relationship of type `kind` from `source` (a part name, `""` for
    /// the package) to part `target`: its id, the same for the same
    /// relationship asked for again.
    pub fn relate(&mut self, source: &str, kind: &str, target: &str) -> String {
        self.add_rel(source, kind, target, false)
    }

    /// A relationship of type `kind` from `source` to the external
    /// resource `url` (a hyperlink).
    pub fn relate_external(&mut self, source: &str, kind: &str, url: &str) -> String {
        self.add_rel(source, kind, url, true)
    }

    fn add_rel(&mut self, source: &str, kind: &str, target: &str, external: bool) -> String {
        let list = self.rels.entry(source.to_owned()).or_default();
        if let Some(r) = list
            .iter()
            .find(|r| r.kind == kind && r.target == target && r.external == external)
        {
            return r.id.clone();
        }
        let id = format!("rId{}", list.len() + 1);
        list.push(Rel {
            id: id.clone(),
            kind: kind.to_owned(),
            target: target.to_owned(),
            external,
        });
        id
    }

    /// Adds the core properties (`docProps/core.xml`: the metadata
    /// `about`) and the extended ones (`docProps/app.xml`: the program),
    /// with their relationships from the package.
    pub fn properties(&mut self, about: &Metadata) {
        let mut core = format!(
            "{XML_HEAD}<cp:coreProperties \
             xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
             xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
             xmlns:dcterms=\"http://purl.org/dc/terms/\" \
             xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">"
        );
        let mut add = |name: &str, value: &str| {
            if !value.is_empty() {
                let _ = write!(core, "<{name}>{}</{name}>", escape(value));
            }
        };
        add("dc:title", about.title.as_deref().unwrap_or_default());
        add("dc:subject", about.subject.as_deref().unwrap_or_default());
        add("dc:creator", &about.authors.join("; "));
        add("cp:keywords", &about.keywords.join(", "));
        add("dc:language", about.language.as_deref().unwrap_or_default());
        core.push_str("</cp:coreProperties>\n");
        self.add_part("docProps/core.xml", ctype::CORE, core);
        self.relate("", rel::CORE_PROPERTIES, "docProps/core.xml");
        let app = format!(
            "{XML_HEAD}<Properties \
             xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\">\
             <Application>retex {}</Application></Properties>\n",
            env!("CARGO_PKG_VERSION")
        );
        self.add_part("docProps/app.xml", ctype::EXTENDED, app);
        self.relate("", rel::EXTENDED_PROPERTIES, "docProps/app.xml");
    }

    /// The ZIP file: `[Content_Types].xml` first, then the package's
    /// relationships, the parts, and each part's relationships.
    pub fn finish(self) -> Vec<u8> {
        let mut types = format!(
            "{XML_HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">"
        );
        for (ext, t) in &self.defaults {
            let _ = write!(
                types,
                "<Default Extension=\"{}\" ContentType=\"{}\"/>",
                escape(ext),
                escape(t)
            );
        }
        for (name, t) in &self.overrides {
            let _ = write!(
                types,
                "<Override PartName=\"/{}\" ContentType=\"{}\"/>",
                escape(name),
                escape(t)
            );
        }
        types.push_str("</Types>\n");
        let mut zip = Zip::default();
        zip.add("[Content_Types].xml", types.as_bytes(), true);
        for (source, list) in &self.rels {
            zip.add(&rels_name(source), rels_xml(source, list).as_bytes(), true);
        }
        for (name, data) in &self.parts {
            // Pictures and fonts are compressed already, or nearly so.
            let compress = !matches!(
                extension(name).as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp"
            );
            zip.add(name, data, compress);
        }
        zip.finish()
    }
}

/// The extension of part `name`, in lower case.
fn extension(name: &str) -> String {
    let file = name.rsplit('/').next().unwrap_or(name);
    file.rsplit_once('.')
        .map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// The name of the relationships part of `source`: `_rels/.rels` for the
/// package, `word/_rels/document.xml.rels` for `word/document.xml`.
fn rels_name(source: &str) -> String {
    match source.rsplit_once('/') {
        None if source.is_empty() => "_rels/.rels".to_owned(),
        None => format!("_rels/{source}.rels"),
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
    }
}

/// `target` relative to the folder of `source` (both part names).
fn relative(source: &str, target: &str) -> String {
    let dir: Vec<&str> = match source.rsplit_once('/') {
        Some((d, _)) => d.split('/').collect(),
        None => Vec::new(),
    };
    let to: Vec<&str> = target.split('/').collect();
    let common = dir.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out: Vec<&str> = vec![".."; dir.len() - common];
    out.extend(&to[common..]);
    out.join("/")
}

fn rels_xml(source: &str, list: &[Rel]) -> String {
    let mut s = format!(
        "{XML_HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">"
    );
    for r in list {
        let target = if r.external {
            r.target.clone()
        } else {
            relative(source, &r.target)
        };
        let _ = write!(
            s,
            "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{}/>",
            r.id,
            escape(&r.kind),
            escape(&target),
            if r.external {
                " TargetMode=\"External\""
            } else {
                ""
            }
        );
    }
    s.push_str("</Relationships>\n");
    s
}

/// The units of OOXML, from TeX points (1/72.27 inch) or PDF points
/// (1/72 inch): retex's conversions measure in PDF points.
pub mod units {
    /// English Metric Units (DrawingML positions and sizes): 914400 to the
    /// inch, 12700 to the point.
    pub fn emu(pt: f64) -> i64 {
        (pt * 12700.0).round() as i64
    }

    /// Twentieths of a point (WordprocessingML lengths: margins, indents,
    /// spacing, tab stops, page size).
    pub fn twips(pt: f64) -> i64 {
        (pt * 20.0).round() as i64
    }

    /// Half points (WordprocessingML font sizes, `w:sz`, and raised text,
    /// `w:position`).
    pub fn half_points(pt: f64) -> i64 {
        (pt * 2.0).round() as i64
    }

    /// Eighths of a point (WordprocessingML border widths, `w:sz` of a
    /// border), at least 2 (the smallest width Word draws).
    pub fn eighths(pt: f64) -> i64 {
        ((pt * 8.0).round() as i64).max(2)
    }

    /// Hundredths of a point (DrawingML font sizes, `a:rPr sz`, and
    /// spacing, `a:spcPts`).
    pub fn centipoints(pt: f64) -> i64 {
        (pt * 100.0).round() as i64
    }

    /// A colour `#rrggbb` as OOXML writes it (`RRGGBB`), black if it is not
    /// one.
    pub fn color(css: &str) -> String {
        let hex = css.trim_start_matches('#');
        if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            hex.to_ascii_uppercase()
        } else {
            "000000".to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_targets() {
        assert_eq!(
            relative("word/document.xml", "word/styles.xml"),
            "styles.xml"
        );
        assert_eq!(
            relative("word/document.xml", "word/media/a.png"),
            "media/a.png"
        );
        assert_eq!(
            relative("ppt/slides/slide1.xml", "ppt/slideLayouts/slideLayout1.xml"),
            "../slideLayouts/slideLayout1.xml"
        );
        assert_eq!(relative("", "word/document.xml"), "word/document.xml");
        assert_eq!(rels_name(""), "_rels/.rels");
        assert_eq!(
            rels_name("word/document.xml"),
            "word/_rels/document.xml.rels"
        );
        assert_eq!(
            rels_name("ppt/slides/slide1.xml"),
            "ppt/slides/_rels/slide1.xml.rels"
        );
    }

    #[test]
    fn relationship_types() {
        assert_eq!(
            rel::STYLES,
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles"
        );
        for t in [
            rel::OFFICE_DOCUMENT,
            rel::EXTENDED_PROPERTIES,
            rel::STYLES,
            rel::NUMBERING,
            rel::FOOTNOTES,
            rel::ENDNOTES,
            rel::SETTINGS,
            rel::FONT_TABLE,
            rel::FONT,
            rel::HEADER,
            rel::FOOTER,
            rel::IMAGE,
            rel::HYPERLINK,
            rel::THEME,
            rel::SLIDE,
            rel::SLIDE_LAYOUT,
            rel::SLIDE_MASTER,
            rel::NOTES_SLIDE,
            rel::NOTES_MASTER,
            rel::PRES_PROPS,
            rel::VIEW_PROPS,
            rel::TABLE_STYLES,
            rel::VIDEO,
            rel::AUDIO,
        ] {
            assert!(
                t.starts_with(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
                ),
                "{t:?}"
            );
        }
    }

    #[test]
    fn units() {
        assert_eq!(units::emu(1.0), 12700);
        assert_eq!(units::emu(72.0), 914_400);
        assert_eq!(units::twips(612.0), 12240);
        assert_eq!(units::half_points(10.95), 22);
        assert_eq!(units::eighths(0.4), 3);
        assert_eq!(units::eighths(0.1), 2);
        assert_eq!(units::centipoints(12.0), 1200);
        assert_eq!(units::color("#1a2B3c"), "1A2B3C");
        assert_eq!(units::color("red"), "000000");
    }

    /// A package's content types cover every part, and every relationship
    /// leads to a part (or outside).
    #[test]
    fn a_package_is_consistent() {
        let mut p = Package::new();
        p.add_part(
            "word/document.xml",
            ctype::DOCUMENT,
            format!("{XML_HEAD}<w:document xmlns:w=\"w\"/>"),
        );
        p.relate("", rel::OFFICE_DOCUMENT, "word/document.xml");
        p.add_part(
            "word/styles.xml",
            ctype::STYLES,
            format!("{XML_HEAD}<w:styles xmlns:w=\"w\"/>"),
        );
        let a = p.relate("word/document.xml", rel::STYLES, "word/styles.xml");
        assert_eq!(
            a,
            p.relate("word/document.xml", rel::STYLES, "word/styles.xml")
        );
        p.add_media("word/media/image1.png", "image/png", vec![1, 2, 3]);
        let b = p.relate("word/document.xml", rel::IMAGE, "word/media/image1.png");
        assert_ne!(a, b);
        p.relate_external(
            "word/document.xml",
            rel::HYPERLINK,
            "https://example.org/?a=1&b=2",
        );
        p.properties(&Metadata {
            title: Some("A <title>".to_owned()),
            language: Some("en-US".to_owned()),
            ..Metadata::default()
        });
        let zip = p.finish();
        let files = crate::zip::unzip(&zip).expect("a ZIP file");
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names[0], "[Content_Types].xml");
        let get = |n: &str| {
            let d = &files
                .iter()
                .find(|(f, _)| f == n)
                .unwrap_or_else(|| panic!("{n}"))
                .1;
            String::from_utf8(d.clone()).unwrap()
        };
        // Every part is well-formed XML (except media) and has a type.
        let types = get("[Content_Types].xml");
        let types = roxmltree::Document::parse(&types).unwrap();
        let defaults: Vec<&str> = types
            .descendants()
            .filter(|n| n.has_tag_name("Default"))
            .filter_map(|n| n.attribute("Extension"))
            .collect();
        let overrides: Vec<&str> = types
            .descendants()
            .filter(|n| n.has_tag_name("Override"))
            .filter_map(|n| n.attribute("PartName"))
            .collect();
        for n in &names[1..] {
            let ext = extension(n);
            assert!(
                defaults.contains(&ext.as_str()) || overrides.contains(&format!("/{n}").as_str()),
                "{n} has no content type"
            );
            if ext == "xml" || ext == "rels" {
                roxmltree::Document::parse(&get(n)).unwrap_or_else(|e| panic!("{n}: {e}"));
            }
        }
        // Every internal relationship's target is a part.
        let rels = get("word/_rels/document.xml.rels");
        let rels = roxmltree::Document::parse(&rels).unwrap();
        for r in rels
            .descendants()
            .filter(|n| n.has_tag_name("Relationship"))
        {
            let target = r.attribute("Target").unwrap();
            if r.attribute("TargetMode") == Some("External") {
                assert_eq!(target, "https://example.org/?a=1&b=2");
                continue;
            }
            assert!(
                names.contains(&format!("word/{target}").as_str()),
                "{target}"
            );
        }
        assert!(get("_rels/.rels").contains("Target=\"word/document.xml\""));
        assert!(get("docProps/core.xml").contains("<dc:title>A &lt;title&gt;</dc:title>"));
    }
}
