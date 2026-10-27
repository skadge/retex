//! The `symbols` record of a build (`retex --symbols`), read for the
//! server's answers: commands, environments, labels, bibliography entries
//! and the places in the document's files.

use std::collections::HashMap;

use serde_json::Value;

use crate::scan::{Kind, Place};
use crate::uri;

/// A command or an environment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Command {
    /// The name, without the backslash.
    pub name: String,
    /// `macro`, `primitive` or `other`.
    pub kind: String,
    /// The arguments (`m`, `o`, `s`), if known.
    pub arguments: Option<String>,
    /// The meaning, shortened.
    pub meaning: String,
    /// The file of the definition (a URI) and its line (from 1).
    pub defined: Option<(String, u32)>,
    /// The package of that file.
    pub package: Option<String>,
}

/// A label.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Label {
    /// What `\ref` prints.
    pub number: String,
    /// What `\pageref` prints.
    pub page: String,
    /// The title, if known.
    pub title: String,
}

/// An entry of a bibliography file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The entry type.
    pub kind: String,
    /// Title, author, year.
    pub title: Option<String>,
    /// See `title`.
    pub author: Option<String>,
    /// See `title`.
    pub year: Option<String>,
    /// The `.bib` file (a URI) and line.
    pub at: (String, u32),
    /// What `\cite` prints, if the document cites it.
    pub label: Option<String>,
}

/// What a build's `symbols` record says.
#[derive(Clone, Debug, Default)]
pub struct Index {
    /// Commands, by name.
    pub commands: HashMap<String, Command>,
    /// Environments, by name.
    pub environments: HashMap<String, Command>,
    /// Labels, by key.
    pub labels: HashMap<String, Label>,
    /// Bibliography entries, by key.
    pub entries: HashMap<String, Entry>,
    /// The places in the document's files: file URI and place.
    pub places: Vec<(String, Place)>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_owned)
}

fn n(v: &Value, k: &str) -> Option<u64> {
    v.get(k).and_then(Value::as_u64)
}

fn items<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v.get(k).and_then(Value::as_array).into_iter().flatten()
}

impl Index {
    /// Reads a record; `dir` is the URI of the build's directory (with
    /// a final `/`), which relative file names are relative to.
    pub fn from_record(r: &Value, dir: &str) -> Index {
        let files: Vec<(String, Option<String>)> = items(r, "files")
            .map(|f| {
                let name = s(f, "name").unwrap_or_default();
                (uri::resolve(dir, &name), s(f, "package"))
            })
            .collect();
        let command = |c: &Value| -> Command {
            let file = n(c, "file").and_then(|i| files.get(i as usize));
            Command {
                name: s(c, "name").unwrap_or_default(),
                kind: s(c, "kind").unwrap_or_default(),
                arguments: s(c, "arguments"),
                meaning: s(c, "meaning").unwrap_or_default(),
                defined: file
                    .zip(n(c, "line"))
                    .map(|((f, _), l)| (f.clone(), l as u32)),
                package: file.and_then(|(_, p)| p.clone()),
            }
        };
        let mut x = Index::default();
        for c in items(r, "commands") {
            let c = command(c);
            x.commands.insert(c.name.clone(), c);
        }
        for e in items(r, "environments") {
            let e = command(e);
            x.environments.insert(e.name.clone(), e);
        }
        for l in items(r, "labels") {
            x.labels.insert(
                s(l, "name").unwrap_or_default(),
                Label {
                    number: s(l, "number").unwrap_or_default(),
                    page: s(l, "page").unwrap_or_default(),
                    title: s(l, "title").unwrap_or_default(),
                },
            );
        }
        let cited: HashMap<String, String> = items(r, "citations")
            .filter_map(|c| Some((s(c, "key")?, s(c, "label")?)))
            .collect();
        for e in items(r, "bibliography") {
            let key = s(e, "key").unwrap_or_default();
            x.entries.insert(
                key.clone(),
                Entry {
                    kind: s(e, "type").unwrap_or_default(),
                    title: s(e, "title"),
                    author: s(e, "author"),
                    year: s(e, "year"),
                    at: (
                        uri::resolve(dir, &s(e, "file").unwrap_or_default()),
                        n(e, "line").unwrap_or(1) as u32,
                    ),
                    label: cited.get(&key).cloned(),
                },
            );
        }
        for p in items(r, "places") {
            let (Some(kind), Some(file)) =
                (s(p, "kind").and_then(|k| Kind::from_name(&k)), s(p, "file"))
            else {
                continue;
            };
            let col = |k| n(p, k).unwrap_or(1).saturating_sub(1) as usize;
            x.places.push((
                uri::resolve(dir, &file),
                Place {
                    kind,
                    name: s(p, "name").unwrap_or_default(),
                    line: n(p, "line").unwrap_or(1).saturating_sub(1) as u32,
                    start: col("column"),
                    end: col("end_column"),
                    level: n(p, "level").unwrap_or(0) as u8,
                    command: s(p, "command").unwrap_or_default(),
                },
            ));
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_record() {
        let r = json!({
            "type": "symbols",
            "files": [{ "name": "main.tex", "package": null },
                      { "name": "/tex/latex.ltx", "package": "LaTeX kernel" }],
            "commands": [{ "name": "textbf", "kind": "macro", "arguments": "m",
                           "meaning": "…", "file": 1, "line": 14217 },
                         { "name": "hbox", "kind": "primitive", "arguments": null,
                           "meaning": "", "file": null, "line": null }],
            "environments": [{ "name": "itemize", "arguments": "", "file": 1, "line": 9 }],
            "labels": [{ "name": "sec:a", "number": "1", "page": "2", "title": "A" }],
            "citations": [{ "key": "k", "label": "3" }],
            "bibliography": [{ "key": "k", "type": "book", "title": "T", "author": "A",
                               "year": "1984", "file": "refs.bib", "line": 4 }],
            "places": [{ "kind": "label", "name": "sec:a", "command": "label",
                         "file": "ch/a.tex", "line": 3, "column": 8, "end_column": 13 }],
        });
        let x = Index::from_record(&r, "file:///p/");
        let b = &x.commands["textbf"];
        assert_eq!(b.defined, Some(("file:///tex/latex.ltx".into(), 14217)));
        assert_eq!(b.package.as_deref(), Some("LaTeX kernel"));
        assert_eq!(x.commands["hbox"].defined, None);
        assert_eq!(x.labels["sec:a"].page, "2");
        assert_eq!(x.entries["k"].at, ("file:///p/refs.bib".into(), 4));
        assert_eq!(x.entries["k"].label.as_deref(), Some("3"));
        let (file, p) = &x.places[0];
        assert_eq!(
            (file.as_str(), p.line, p.start, p.end),
            ("file:///p/ch/a.tex", 2, 7, 12)
        );
    }
}
