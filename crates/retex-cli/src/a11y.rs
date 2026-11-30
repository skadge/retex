//! `--accessible`: a tagged PDF (PDF/UA-2) made with LaTeX's own tagging
//! (`\DocumentMetadata{tagging=on}`) for a document that does not ask for
//! it, and checks of the PDF for what screen readers need and LaTeX does
//! not report: a title, a language, a structure. Tagging is not the
//! default: it changes the layout (as with lualatex), takes longer, and
//! some classes do not support it yet.
//!
//! The checks also run for documents that turn tagging on themselves.

use std::path::Path;

use retex_engine::diag::{Diagnostic, Severity};
use retex_image::pdf::{Object, PdfFile};

use crate::cmdline::Args;

/// What `--accessible` puts before the document.
const METADATA: &str = "\\DocumentMetadata{tagging=on,pdfstandard=ua-2,pdfversion=2.0}";

/// Classes whose tagging LaTeX does not support yet: `--accessible`
/// leaves their documents untagged (beamer stops with an error).
const UNSUPPORTED_CLASSES: &[&str] = &["beamer"];

/// The main file's text, if the command line names one.
fn main_text(args: &Args) -> Option<(String, String)> {
    let first = args.rest.first().filter(|f| !f.starts_with(['\\', '&']))?;
    let path = [first.clone(), format!("{first}.tex")]
        .into_iter()
        .find(|p| Path::new(p).is_file())?;
    let text = std::fs::read(&path).ok()?;
    Some((path, String::from_utf8_lossy(&text).into_owned()))
}

/// The document's class, from `\documentclass[…]{class}`.
fn class(text: &str) -> Option<&str> {
    let rest = &text[text.find("\\documentclass")? + "\\documentclass".len()..];
    let rest = rest.trim_start();
    let rest = match rest.strip_prefix('[') {
        Some(r) => &r[r.find(']')? + 1..],
        None => rest,
    };
    let rest = rest.trim_start().strip_prefix('{')?;
    Some(rest[..rest.find('}')?].trim())
}

/// The class of the main file `main`.
fn main_class(main: &str) -> Option<String> {
    let text = std::fs::read(main)
        .or_else(|_| std::fs::read(format!("{main}.tex")))
        .ok()?;
    class(&String::from_utf8_lossy(&text)).map(str::to_owned)
}

/// Whether the text turns LaTeX's tagging on itself.
fn tags_itself(text: &str) -> bool {
    text.contains("\\DocumentMetadata")
        && (text.contains("tagging")
            || text.contains("pdfstandard=ua")
            || text.contains("testphase"))
}

/// With `--accessible`: the code to put before the document, or `None`
/// when it is left as it is (its own `\DocumentMetadata`, or a class
/// tagging does not support: the checks then say the PDF is untagged).
pub fn prelude(args: &Args) -> Option<&'static str> {
    if !args.accessible || args.ini {
        return None;
    }
    let (_, text) = main_text(args)?;
    // The document's own metadata: LaTeX allows one.
    if text.contains("\\DocumentMetadata")
        || class(&text).is_some_and(|c| UNSUPPORTED_CLASSES.contains(&c))
    {
        return None;
    }
    Some(METADATA)
}

/// Whether the PDF should be checked: `--accessible`, or a document that
/// turns tagging on.
pub fn wanted(args: &Args) -> bool {
    args.accessible || main_text(args).is_some_and(|(_, t)| tags_itself(&t))
}

/// How far the checks of a PDF could go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// The PDF could not be read.
    Unreadable,
    /// The PDF is not tagged: the checks of its structure did not run.
    Untagged,
    /// Every check ran.
    Tagged,
}

/// The checks of an accessible PDF: id and title, in the order of the
/// list. `tagging` collects what LaTeX's tagging reports besides the
/// others.
const CHECKS: [(&str, &str); 7] = [
    ("tagged", "the PDF is tagged"),
    ("language", "the PDF has a language"),
    ("title", "the PDF has a title"),
    ("image-alt-text", "images have alternative text"),
    ("tikz-alt-text", "TikZ pictures have alternative text"),
    ("mathml", "formulas are tagged with MathML"),
    ("tagging", "LaTeX's tagging reports no other problem"),
];

/// Every accessibility check and its result, with `all` the build's
/// diagnostics as reported (each finding marked with its check), and
/// `read` how far the checks of the PDF went.
pub fn checks(read: Read, all: &[Diagnostic]) -> Vec<crate::checks::Check> {
    CHECKS
        .iter()
        .map(|&(id, title)| {
            let not_run = match read {
                Read::Unreadable => Some("the PDF could not be read"),
                Read::Untagged if id != "tagged" => Some("the PDF is not tagged"),
                _ => None,
            };
            crate::checks::collect(
                crate::checks::Section::Accessibility,
                id,
                title,
                all,
                not_run,
            )
        })
        .collect()
}

/// The accessibility problems of the PDF at `pdf` and of the document's
/// source, its main file `main`; `accessible`: built with `--accessible`.
pub fn check(pdf: &Path, main: &str, accessible: bool) -> (Vec<Diagnostic>, Read) {
    let (mut out, read) = check_pdf(pdf, main, accessible);
    if read == Read::Tagged {
        out.extend(pictures(Path::new("."), main));
    }
    (out, read)
}

/// The PDF's problems, and how far the checks went.
fn check_pdf(pdf: &Path, main: &str, accessible: bool) -> (Vec<Diagnostic>, Read) {
    let Ok(file) = PdfFile::open(pdf) else {
        return (Vec::new(), Read::Unreadable);
    };
    let problem = |severity, check: &str, message: &str, help: &str| -> Diagnostic {
        let mut d = Diagnostic::new(severity, message.to_owned());
        d.origin = Some("accessibility".to_owned());
        d.file = Some(main.to_owned());
        d.help.push(help.to_owned());
        crate::checks::mark(&mut d, check);
        d
    };
    let Some(root) = file.trailer().get(b"Root").and_then(|r| file.resolve(r)) else {
        return (Vec::new(), Read::Unreadable);
    };
    let Some(catalog) = root.as_dict() else {
        return (Vec::new(), Read::Unreadable);
    };
    let mut out = Vec::new();
    if catalog.get(b"StructTreeRoot").is_none() {
        out.push(problem(
            Severity::Warning,
            "tagged",
            "the PDF is not tagged: screen readers cannot follow its structure",
            &match main_class(main) {
                Some(c) if accessible && UNSUPPORTED_CLASSES.contains(&c.as_str()) => {
                    format!("the {c} class does not support LaTeX's tagging yet")
                }
                _ if accessible => "LaTeX's tagging was not turned on".to_owned(),
                _ => "put \\DocumentMetadata{tagging=on} before \\documentclass".to_owned(),
            },
        ));
        return (out, Read::Untagged);
    }
    let lang = catalog
        .get(b"Lang")
        .and_then(|l| file.resolve(l))
        .and_then(|l| string(&l))
        .filter(|l| !l.is_empty());
    if lang.is_none() {
        out.push(problem(
            Severity::Error,
            "language",
            "the PDF has no language: screen readers cannot choose a voice",
            "set it with \\DocumentMetadata{lang=en,…}, or load babel or polyglossia",
        ));
    }
    if !has_title(&file, catalog) {
        out.push(problem(
            Severity::Error,
            "title",
            "the PDF has no title (PDF/UA requires one): readers show the file name",
            "give the document a \\title{…}, or set \\hypersetup{pdftitle={…}}",
        ));
    }
    (out, Read::Tagged)
}

/// TikZ pictures without alternative text in the document's files: LaTeX
/// tags their drawing as an artifact, which screen readers skip (they read
/// only the text of its nodes).
fn pictures(root: &Path, main: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut files = vec![main.to_owned()];
    let mut seen = Vec::new();
    while let Some(f) = files.pop() {
        if seen.contains(&f) || seen.len() > 50 {
            continue;
        }
        seen.push(f.clone());
        let path = root.join(&f);
        let path = if path.is_file() {
            path
        } else {
            path.with_extension("tex")
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        files.extend(retex_lsp::lint::included_files(&text));
        out.extend(pictures_in(&f, &text));
    }
    out
}

/// The TikZ pictures of one file without alternative text.
fn pictures_in(file: &str, text: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    // Each line without its comment, and where the lines start.
    let mut code = String::with_capacity(text.len());
    let mut starts = Vec::new();
    for line in text.lines() {
        starts.push(code.len());
        let mut cut = line.len();
        let b = line.as_bytes();
        for (i, &c) in b.iter().enumerate() {
            if c == b'%' && (i == 0 || b[i - 1] != b'\\') {
                cut = i;
                break;
            }
        }
        code.push_str(&line[..cut]);
        code.push('\n');
    }
    for start in ["\\begin{tikzpicture}", "\\tikz["] {
        let mut from = 0;
        while let Some(i) = code[from..].find(start).map(|i| i + from) {
            from = i + start.len();
            // The options: `[…]` right after (for `\tikz[`, its own).
            let after = &code[if start.ends_with('[') { from - 1 } else { from }..];
            let after_trim = after.trim_start();
            let options = after_trim
                .strip_prefix('[')
                .and_then(|r| r.find(']').map(|e| &r[..e]))
                .unwrap_or("");
            let described = ["alt", "actualtext", "artifact"].iter().any(|k| {
                options
                    .split(',')
                    .any(|o| o.trim().split('=').next().is_some_and(|n| n.trim() == *k))
            });
            if described {
                continue;
            }
            let line = starts.partition_point(|&s| s <= i);
            let column = code[starts[line - 1]..i].chars().count() + 1;
            let mut d = Diagnostic::new(
                Severity::Warning,
                "this TikZ picture has no alternative text".to_owned(),
            );
            d.origin = Some("accessibility".to_owned());
            crate::checks::mark(&mut d, "tikz-alt-text");
            d.file = Some(file.to_owned());
            d.line = Some(line as u32);
            d.column = Some(column);
            d.notes.push(
                "screen readers skip its drawing and read only the text of its nodes".to_owned(),
            );
            d.help.push(if start.ends_with('[') {
                "describe it: \\tikz[alt={…}]".to_owned()
            } else {
                "describe it: \\begin{tikzpicture}[alt={…}]".to_owned()
            });
            out.push(d);
        }
    }
    out
}

/// A PDF string's text (UTF-16 with its byte order mark, or bytes).
fn string(o: &Object) -> Option<String> {
    let Object::String(raw) = o else {
        return None;
    };
    let s = string_bytes(raw);
    Some(match s.strip_prefix(&[0xfe, 0xff][..]) {
        Some(u) => String::from_utf16_lossy(
            &u.chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect::<Vec<_>>(),
        ),
        None => String::from_utf8_lossy(&s).into_owned(),
    })
}

/// The bytes of a string object as written: `(…)` with its escapes, or
/// `<…>` in hexadecimal.
fn string_bytes(raw: &[u8]) -> Vec<u8> {
    if let Some(hex) = raw.strip_prefix(b"<") {
        let digits: Vec<u8> = hex
            .iter()
            .filter_map(|&b| (b as char).to_digit(16).map(|d| d as u8))
            .collect();
        return digits
            .chunks(2)
            .map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0))
            .collect();
    }
    let body = raw.strip_prefix(b"(").unwrap_or(raw);
    let body = body.strip_suffix(b")").unwrap_or(body);
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        let b = body[i];
        i += 1;
        if b != b'\\' || i == body.len() {
            out.push(b);
            continue;
        }
        let e = body[i];
        i += 1;
        match e {
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'0'..=b'7' => {
                let mut v = u32::from(e - b'0');
                for _ in 0..2 {
                    match body.get(i) {
                        Some(&d @ b'0'..=b'7') => {
                            v = v * 8 + u32::from(d - b'0');
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(v as u8);
            }
            // A line break after the backslash continues the string.
            b'\n' => {}
            b'\r' => {
                if body.get(i) == Some(&b'\n') {
                    i += 1;
                }
            }
            e => out.push(e),
        }
    }
    out
}

/// Whether the document's XMP metadata has a `dc:title` with text, as
/// PDF/UA asks.
fn has_title(file: &PdfFile, catalog: &retex_image::pdf::Dict) -> bool {
    let Some(meta) = catalog.get(b"Metadata").and_then(|m| file.resolve(m)) else {
        return false;
    };
    let Object::Stream(s) = &*meta else {
        return false;
    };
    let Ok(xml) = file.decode_stream(s) else {
        return false;
    };
    let xml = String::from_utf8_lossy(&xml);
    let Some(start) = xml.find("<dc:title") else {
        return false;
    };
    let rest = &xml[start..];
    let end = rest.find("</dc:title>").unwrap_or(rest.len());
    // The text of its `rdf:li`, without the tags.
    let mut text = String::new();
    let mut in_tag = false;
    for c in rest[..end].chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => text.push(c),
            _ => {}
        }
    }
    !text.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings() {
        assert_eq!(string_bytes(b"(en)"), b"en");
        assert_eq!(string_bytes(b"(a\\(b\\)\\101)"), b"a(b)A");
        assert_eq!(string_bytes(b"<FEFF0066>"), [0xfe, 0xff, 0, 0x66]);
    }

    #[test]
    fn tikz_pictures() {
        let text = "\\begin{tikzpicture}\\draw (0,0);\\end{tikzpicture}\n\
                    % \\begin{tikzpicture}\n\
                    \\begin{tikzpicture}[scale=2,\n  alt={A circle}]\n\
                    x \\tikz[baseline] \\draw (0,0);\n\
                    \\tikz[artifact]\\draw (0,0);\n";
        let found: Vec<_> = pictures_in("a.tex", text)
            .iter()
            .map(|d| (d.line.unwrap(), d.column.unwrap()))
            .collect();
        assert_eq!(found, [(1, 1), (5, 3)]);
    }

    #[test]
    fn classes() {
        assert_eq!(class("\\documentclass[11pt]{article}"), Some("article"));
        assert_eq!(class("% x\n\\documentclass{ beamer }\n"), Some("beamer"));
        assert_eq!(class("\\begin{document}"), None);
    }

    #[test]
    fn documents_that_tag_themselves() {
        assert!(tags_itself("\\DocumentMetadata{lang=en, tagging=on}"));
        assert!(tags_itself("\\DocumentMetadata{pdfstandard=ua-2}"));
        assert!(!tags_itself("\\DocumentMetadata{pdfversion=2.0}"));
        assert!(!tags_itself("\\documentclass{article}"));
    }
}
