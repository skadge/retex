//! The output formats converted from the PDF: OpenDocument, OOXML and HTML.

#[path = "../common/mod.rs"]
mod common;
#[path = "../../../retex-flow/tests/schema/mod.rs"]
mod schema;

mod docx_output;
mod epub_output;
mod flow_output;
mod html_output;
mod notes;
mod odp_output;
mod odt_output;
mod page_references;
mod pptx_output;
mod references;

use std::collections::HashMap;

/// The extension of part `name`.
fn extension(name: &str) -> String {
    name.rsplit('/')
        .next()
        .and_then(|f| f.rsplit_once('.'))
        .map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// Part `target` of a relationship of `source` (relative to the
/// source's folder).
fn resolve(source: &str, target: &str) -> String {
    let mut parts: Vec<&str> = match source.rsplit_once('/') {
        Some((d, _)) => d.split('/').collect(),
        None => Vec::new(),
    };
    for p in target.split('/') {
        match p {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// The text of part `name` of a package.
fn text(files: &HashMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(
        files
            .get(name)
            .unwrap_or_else(|| panic!("no {name}"))
            .clone(),
    )
    .unwrap()
}
