//! `--symbols`: the `symbols` record, the document's index for the
//! language server (`docs/design/lsp.md`). It holds:
//!
//! * `commands`: the defined commands with names of letters only: `name`,
//!   `kind` (`macro`, `primitive`, `other`), `arguments` (`m` mandatory,
//!   `o` optional, `s` a star, as `\NewDocumentCommand` writes them; `null`
//!   if unknown), `meaning` (shortened), and where it was defined:
//!   `file` (an index in `files`) and `line` (`null` if unknown);
//! * `environments`: `name`, `arguments`, `file`, `line`;
//! * `files`: the files where commands and environments were defined,
//!   `name` and `package` (`null` for the document's own files);
//! * `labels`: `name`, `number`, `page`, `title` (from the `.aux` file);
//! * `citations`: `key`, `label` (what `\cite` prints, from the `.aux`
//!   file);
//! * `bibliography`: the entries of the `.bib` files the document names:
//!   `key`, `type`, `title`, `author`, `year`, `file`, `line`;
//! * `places`: in the document's own files, the `\label`s, references,
//!   citations, sectioning commands and files read: `kind` (`label`,
//!   `ref`, `cite`, `section`, `input`, `bibliography`), `name`,
//!   `command`, `file`, `line`, `column` and `end_column` (from 1), and
//!   `level` for sections (0 for `\part` to 6 for `\subparagraph`).
//!
//! File names are relative to the directory of the build, as in
//! diagnostics.

use std::path::{Path, PathBuf};

use retex_engine::Engine;
use retex_engine::describe::Place;
use retex_lsp::scan::{self, Kind};

use crate::json::Object;

fn list(items: Vec<String>) -> String {
    format!("[{}]", items.join(","))
}

/// A file name as diagnostics give it: relative to the build's directory
/// without `./`, else as it is.
fn shown(file: &str) -> String {
    let f = file.strip_prefix("./").unwrap_or(file);
    let cwd = std::env::current_dir().unwrap_or_default();
    match Path::new(f).strip_prefix(&cwd) {
        Ok(rel) => rel.to_string_lossy().into_owned(),
        Err(_) => f.to_owned(),
    }
}

/// The files of definitions, each once.
#[derive(Default)]
struct Files(Vec<(String, Option<String>)>);

impl Files {
    fn place(&mut self, o: Object, p: Option<&Place>) -> Object {
        let index = p.map(|p| {
            let name = shown(&p.file);
            match self.0.iter().position(|(n, _)| *n == name) {
                Some(i) => i,
                None => {
                    self.0.push((name, p.package.clone()));
                    self.0.len() - 1
                }
            }
        });
        o.num("file", index.map(|i| i as f64))
            .num("line", p.map(|p| f64::from(p.line)))
    }
}

/// The document's own `.tex` files the run read, in the order read.
fn own_files(engine: &Engine) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for r in &engine.files.read_log {
        let p = &r.path;
        // Under the build's directory, unless that is `/` (in the
        // browser, which has the TeX tree there too).
        let inside = p.is_relative() || (cwd.parent().is_some() && p.starts_with(&cwd));
        let tex = p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("tex") || e.eq_ignore_ascii_case("ltx"));
        if inside && tex && r.hash.is_some() && !out.contains(p) {
            out.push(p.clone());
        }
    }
    out
}

/// The `symbols` record of the engine's state at the end of a pass.
pub fn record(engine: &mut Engine) -> String {
    let s = engine.symbols();
    let mut files = Files::default();
    let commands = s
        .commands
        .iter()
        .map(|c| {
            files
                .place(
                    Object::fields()
                        .str("name", &c.name)
                        .str("kind", c.kind)
                        .opt_str("arguments", c.arguments.as_deref())
                        .str("meaning", &c.meaning),
                    c.defined.as_ref(),
                )
                .finish()
        })
        .collect();
    let environments = s
        .environments
        .iter()
        .map(|e| {
            files
                .place(
                    Object::fields()
                        .str("name", &e.name)
                        .opt_str("arguments", e.arguments.as_deref()),
                    e.defined.as_ref(),
                )
                .finish()
        })
        .collect();
    let labels = s
        .labels
        .iter()
        .map(|l| {
            Object::fields()
                .str("name", &l.name)
                .str("number", &l.number)
                .str("page", &l.page)
                .str("title", &l.title)
                .finish()
        })
        .collect();
    let citations = s
        .citations
        .iter()
        .map(|c| {
            Object::fields()
                .str("key", &c.key)
                .str("label", &c.label)
                .finish()
        })
        .collect();
    let mut places = Vec::new();
    let mut bibs: Vec<(String, PathBuf)> = Vec::new();
    for path in own_files(engine) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let file = shown(&path.to_string_lossy());
        for p in scan::places(&text) {
            if p.kind == Kind::Bibliography {
                let mut b = PathBuf::from(&p.name);
                if b.extension().is_none() {
                    b.set_extension("bib");
                }
                let dir = path.parent().unwrap_or(Path::new("."));
                let found = [dir.join(&b), b.clone()].into_iter().find(|c| c.exists());
                if let Some(f) = found
                    && !bibs.iter().any(|(_, x)| *x == f)
                {
                    bibs.push((shown(&f.to_string_lossy()), f));
                }
            }
            let mut o = Object::fields()
                .str("kind", p.kind.name())
                .str("name", &p.name)
                .str("command", &p.command)
                .str("file", &file)
                .num("line", Some(f64::from(p.line + 1)))
                .num("column", Some((p.start + 1) as f64))
                .num("end_column", Some((p.end + 1) as f64));
            if p.kind == Kind::Section {
                o = o.num("level", Some(f64::from(p.level)));
            }
            places.push(o.finish());
        }
    }
    let mut bibliography = Vec::new();
    for (file, path) in bibs {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        for e in retex_bib::entries(&String::from_utf8_lossy(&bytes)) {
            bibliography.push(
                Object::fields()
                    .str("key", &e.key)
                    .str("type", &e.kind)
                    .opt_str("title", e.title.as_deref())
                    .opt_str("author", e.author.as_deref())
                    .opt_str("year", e.year.as_deref())
                    .str("file", &file)
                    .num("line", Some(f64::from(e.line)))
                    .finish(),
            );
        }
    }
    let files = files
        .0
        .iter()
        .map(|(name, package)| {
            Object::fields()
                .str("name", name)
                .opt_str("package", package.as_deref())
                .finish()
        })
        .collect();
    Object::new("symbols")
        .raw("files", &list(files))
        .raw("commands", &list(commands))
        .raw("environments", &list(environments))
        .raw("labels", &list(labels))
        .raw("citations", &list(citations))
        .raw("bibliography", &list(bibliography))
        .raw("places", &list(places))
        .finish()
}
