//! The package of a document: a ZIP file with its content, styles,
//! metadata, settings, the files they use and their manifest.

use std::fmt::Write as _;

use retex_flow::Metadata;

use crate::styles::escape;
use crate::zip;

/// The package of a document of media type `mime`, with `content.xml`
/// and `styles.xml`, `files` (name, media type and data) and the metadata
/// `about`.
pub fn package(
    mime: &str,
    content: &str,
    styles: &str,
    files: &[(String, &'static str, Vec<u8>)],
    about: &Metadata,
) -> Vec<u8> {
    let mut meta = String::new();
    let mut add = |name: &str, value: &str| {
        let _ = write!(meta, "<{name}>{}</{name}>", escape(value));
    };
    if let Some(t) = &about.title {
        add("dc:title", t);
    }
    if let Some(s) = &about.subject {
        add("dc:subject", s);
    }
    about.keywords.iter().for_each(|k| add("meta:keyword", k));
    if !about.authors.is_empty() {
        add("meta:initial-creator", &about.authors.join(", "));
    }
    let meta = format!(
        "{XML_HEAD}<office:document-meta {NS} office:version=\"1.3\"><office:meta><meta:generator>retex/{}</meta:generator>{meta}</office:meta></office:document-meta>\n",
        env!("CARGO_PKG_VERSION")
    );
    let settings = format!(
        "{XML_HEAD}<office:document-settings {NS} office:version=\"1.3\"><office:settings><config:config-item-set config:name=\"ooo:configuration-settings\"><config:config-item config:name=\"EmbedFonts\" config:type=\"boolean\">true</config:config-item></config:config-item-set></office:settings></office:document-settings>\n"
    );
    let mut manifest = format!(
        "{XML_HEAD}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">\n\
         <manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.3\" manifest:media-type=\"{mime}\"/>\n"
    );
    for name in ["content.xml", "styles.xml", "meta.xml", "settings.xml"] {
        let _ = writeln!(
            manifest,
            "<manifest:file-entry manifest:full-path=\"{name}\" manifest:media-type=\"text/xml\"/>"
        );
    }
    for (name, ty, _) in files {
        let _ = writeln!(
            manifest,
            "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{ty}\"/>",
            escape(name)
        );
    }
    manifest.push_str("</manifest:manifest>\n");
    let mut z = zip::Zip::default();
    // The media type first, stored: what identifies the package.
    z.add("mimetype", mime.as_bytes(), false);
    z.add("META-INF/manifest.xml", manifest.as_bytes(), true);
    z.add("content.xml", content.as_bytes(), true);
    z.add("styles.xml", styles.as_bytes(), true);
    z.add("meta.xml", meta.as_bytes(), true);
    z.add("settings.xml", settings.as_bytes(), true);
    // (A directory, an object's, is in the manifest only.)
    for (name, _, data) in files.iter().filter(|f| !f.0.ends_with('/')) {
        z.add(
            name,
            data,
            !name.starts_with("Pictures/") || name.ends_with(".svg"),
        );
    }
    z.finish()
}

pub const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

pub const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
     xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
     xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
     xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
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
     xmlns:xhtml=\"http://www.w3.org/1999/xhtml\" \
     xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\"";
