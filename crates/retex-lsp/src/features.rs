//! Hover, definitions, references, completion, the outline and the links
//! of a document, from the last build's index (`index.rs`) and the open
//! documents' text, scanned as it changes (`scan.rs`).

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::index::{Command, Index};
use crate::scan::{self, Kind, Place};
use crate::server::Server;
use crate::uri;

/// The references a `\ref`-like command takes, and the citations.
const REF_COMMANDS: &[&str] = &[
    "ref",
    "eqref",
    "pageref",
    "autoref",
    "Autoref",
    "nameref",
    "cref",
    "Cref",
    "cpageref",
    "Cpageref",
    "vref",
    "Vref",
    "labelcref",
];

/// The most completion items sent at once.
const MAX_ITEMS: usize = 300;

/// `\name` with its arguments: `\section*[…]{…}`.
fn signature(name: &str, arguments: Option<&str>) -> String {
    let mut s = format!("\\{name}");
    for a in arguments.unwrap_or("").chars() {
        s.push_str(match a {
            's' => "*",
            'o' => "[…]",
            _ => "{…}",
        });
    }
    s
}

fn code(text: &str) -> String {
    let fence = if text.contains("```") { "~~~" } else { "```" };
    format!("{fence}latex\n{text}\n{fence}")
}

impl Server {
    /// The index of `uri`'s document: the last build of its main file,
    /// else any build's.
    fn index(&self, uri: &str) -> Option<&Index> {
        self.main_of(uri)
            .and_then(|m| self.builds.get(&m))
            .and_then(|b| b.index.as_ref())
            .or_else(|| self.builds.values().find_map(|b| b.index.as_ref()))
    }

    /// The places of the project: the open documents' as they are now,
    /// the others' as the last build saw them.
    fn places(&self, uri: &str) -> Vec<(String, Place)> {
        let mut out: Vec<(String, Place)> = Vec::new();
        if let Some(x) = self.index(uri) {
            out.extend(
                x.places
                    .iter()
                    .filter(|(f, _)| !self.docs.contains_key(f))
                    .cloned(),
            );
        }
        for (u, d) in &self.docs {
            out.extend(scan::places(&d.text).into_iter().map(|p| (u.clone(), p)));
        }
        out
    }

    /// The position of a request: the document, its line and the
    /// character offset in it.
    fn at(&self, params: &Value) -> Option<(String, String, usize, u32)> {
        let u = uri::canonical(params.pointer("/textDocument/uri")?.as_str()?);
        let line = params.pointer("/position/line")?.as_u64()? as u32;
        let units = params.pointer("/position/character")?.as_u64()? as u32;
        let text = self.docs.get(&u)?.line(line as usize).to_owned();
        let ch = self.encoding.chars(&text, units);
        Some((u, text, ch, line))
    }

    fn range(&self, uri: &str, line: u32, start: usize, end: usize) -> Value {
        let enc = self.encoding;
        let (a, b) = match self.docs.get(uri) {
            Some(d) => {
                let l = d.line(line as usize);
                (enc.units(l, start), enc.units(l, end))
            }
            // A file not open: counted as characters (exact for ASCII).
            None => (start as u32, end as u32),
        };
        json!({ "start": { "line": line, "character": a }, "end": { "line": line, "character": b } })
    }

    fn location(&self, uri: &str, line: u32, start: usize, end: usize) -> Value {
        json!({ "uri": self.client(uri), "range": self.range(uri, line, start, end) })
    }

    /// The command name around character `ch` of `line`, if any.
    fn command_at(line: &str, ch: usize) -> Option<String> {
        let chars: Vec<char> = line.chars().collect();
        let mut a = ch.min(chars.len());
        while a > 0 && chars[a - 1].is_ascii_alphabetic() {
            a -= 1;
        }
        if a == chars.len() || (a > 0 && chars[a - 1] != '\\') {
            // On the backslash itself.
            if chars.get(a) == Some(&'\\') {
                a += 1;
            } else {
                return None;
            }
        } else if a == 0 {
            return None;
        }
        let mut b = a;
        while b < chars.len() && chars[b].is_ascii_alphabetic() {
            b += 1;
        }
        (b > a).then(|| chars[a..b].iter().collect())
    }

    /// The place of the open document `uri` under character `ch` of
    /// line `line`.
    fn place_at(&self, uri: &str, line: u32, ch: usize) -> Option<Place> {
        let d = self.docs.get(uri)?;
        scan::places(&d.text)
            .into_iter()
            .find(|p| p.line == line && p.start <= ch && ch <= p.end)
    }

    pub(crate) fn hover(&self, params: &Value) -> Value {
        let Some((u, line, ch, n)) = self.at(params) else {
            return Value::Null;
        };
        let x = self.index(&u);
        let markdown = |text: String| json!({ "contents": { "kind": "markdown", "value": text } });
        if let Some(p) = self.place_at(&u, n, ch) {
            match p.kind {
                Kind::Label | Kind::Ref => {
                    let Some(l) = x.and_then(|x| x.labels.get(&p.name)) else {
                        return markdown(format!("`{}`: not in the last build", p.name));
                    };
                    let mut s = format!("`{}`: {}, page {}", p.name, l.number, l.page);
                    if !l.title.is_empty() {
                        s.push_str(&format!(": {}", l.title));
                    }
                    return markdown(s);
                }
                Kind::Cite => {
                    let Some(e) = x.and_then(|x| x.entries.get(&p.name)) else {
                        return markdown(format!(
                            "`{}`: no such entry in the bibliography",
                            p.name
                        ));
                    };
                    let mut s = String::new();
                    if let Some(a) = &e.author {
                        s.push_str(&format!("{a}. "));
                    }
                    if let Some(t) = &e.title {
                        s.push_str(&format!("*{t}*. "));
                    }
                    if let Some(y) = &e.year {
                        s.push_str(&format!("{y}. "));
                    }
                    s.push_str(&format!("(`@{}`", e.kind));
                    if let Some(l) = &e.label {
                        s.push_str(&format!(", cited as [{l}]"));
                    }
                    s.push(')');
                    return markdown(s);
                }
                _ => {}
            }
        }
        let Some(name) = Self::command_at(&line, ch) else {
            return Value::Null;
        };
        let Some(c) = x.and_then(|x| x.commands.get(&name)) else {
            return Value::Null;
        };
        markdown(self.describe(c))
    }

    fn describe(&self, c: &Command) -> String {
        let mut s = code(&signature(&c.name, c.arguments.as_deref()));
        let file = |f: &str| {
            uri::to_path(f)
                .map(|p| p.rsplit('/').next().unwrap_or(&p).to_owned())
                .unwrap_or_default()
        };
        match (&c.defined, &c.package) {
            (Some((f, l)), Some(p)) => s.push_str(&format!("\n\n{p}, `{}:{l}`", file(f))),
            (Some((f, l)), None) => s.push_str(&format!("\n\nDefined in `{}:{l}`", file(f))),
            _ if c.kind == "primitive" && !c.meaning.is_empty() => {
                // Made equal to a primitive (`\let`), by the end of the
                // document at least.
                s.push_str(&format!("\n\nAt the end of the document: `{}`", c.meaning));
                return s;
            }
            _ if c.kind == "primitive" => s.push_str("\n\nA TeX primitive"),
            _ => {}
        }
        if !c.meaning.is_empty() {
            s.push_str(&format!("\n\n{}", code(&c.meaning)));
        }
        s
    }

    pub(crate) fn definition(&self, params: &Value) -> Value {
        let Some((u, line, ch, n)) = self.at(params) else {
            return Value::Null;
        };
        let x = self.index(&u);
        if let Some(p) = self.place_at(&u, n, ch) {
            return match p.kind {
                Kind::Ref | Kind::Label => {
                    let found: Vec<Value> = self
                        .places(&u)
                        .iter()
                        .filter(|(_, q)| q.kind == Kind::Label && q.name == p.name)
                        .map(|(f, q)| self.location(f, q.line, q.start, q.end))
                        .collect();
                    Value::Array(found)
                }
                Kind::Cite => match x.and_then(|x| x.entries.get(&p.name)) {
                    Some(e) => self.location(&e.at.0, e.at.1.saturating_sub(1), 0, 0),
                    None => Value::Null,
                },
                Kind::Input | Kind::Bibliography => match self.target(&u, &p) {
                    Some(t) => self.location(&t, 0, 0, 0),
                    None => Value::Null,
                },
                Kind::Section => Value::Null,
            };
        }
        let Some(name) = Self::command_at(&line, ch) else {
            return Value::Null;
        };
        match x
            .and_then(|x| x.commands.get(&name))
            .and_then(|c| c.defined.clone())
        {
            Some((f, l)) => self.location(&f, l.saturating_sub(1), 0, 0),
            None => Value::Null,
        }
    }

    /// The file an input or bibliography place names, as a URI.
    fn target(&self, uri: &str, p: &Place) -> Option<String> {
        let dir = uri::dir(&self.main_of(uri).unwrap_or_else(|| uri.to_owned()));
        let name = &p.name;
        let has_ext = name.rsplit('/').next().is_some_and(|f| f.contains('.'));
        let name = match (p.kind, has_ext) {
            (Kind::Bibliography, false) => format!("{name}.bib"),
            (Kind::Input, false) if p.command != "includegraphics" => format!("{name}.tex"),
            _ => name.clone(),
        };
        Some(uri::resolve(&dir, &name))
    }

    pub(crate) fn references(&self, params: &Value) -> Value {
        let Some((u, _, ch, n)) = self.at(params) else {
            return Value::Null;
        };
        let Some(p) = self.place_at(&u, n, ch) else {
            return Value::Null;
        };
        let with_declaration = params
            .pointer("/context/includeDeclaration")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let kinds: &[Kind] = match p.kind {
            Kind::Label | Kind::Ref if with_declaration => &[Kind::Label, Kind::Ref],
            Kind::Label | Kind::Ref => &[Kind::Ref],
            Kind::Cite => &[Kind::Cite],
            _ => return Value::Null,
        };
        Value::Array(
            self.places(&u)
                .iter()
                .filter(|(_, q)| kinds.contains(&q.kind) && q.name == p.name)
                .map(|(f, q)| self.location(f, q.line, q.start, q.end))
                .collect(),
        )
    }

    pub(crate) fn document_symbols(&self, params: &Value) -> Value {
        let Some(u) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
            return Value::Null;
        };
        let u = uri::canonical(u);
        let Some(d) = self.docs.get(&u) else {
            return Value::Null;
        };
        // Sections nested by level, as a flat list of (level, symbol)
        // folded at the end.
        let lines = d.text.split('\n').count() as u32;
        let sections: Vec<Place> = scan::places(&d.text)
            .into_iter()
            .filter(|p| p.kind == Kind::Section)
            .collect();
        fn build(server: &Server, uri: &str, s: &[Place], lines: u32) -> Vec<Value> {
            let mut out = Vec::new();
            let mut i = 0;
            while i < s.len() {
                let mut j = i + 1;
                while j < s.len() && s[j].level > s[i].level {
                    j += 1;
                }
                let end = s
                    .get(j)
                    .map_or(lines.saturating_sub(1), |n| n.line.saturating_sub(1));
                let p = &s[i];
                out.push(json!({
                    "name": p.name,
                    "detail": format!("\\{}", p.command),
                    "kind": 2,
                    "range": { "start": { "line": p.line, "character": 0 },
                               "end": { "line": end.max(p.line), "character": 0 } },
                    "selectionRange": server.range(uri, p.line, p.start, p.end),
                    "children": build(server, uri, &s[i + 1..j], lines),
                }));
                i = j;
            }
            out
        }
        Value::Array(build(self, &u, &sections, lines))
    }

    pub(crate) fn document_links(&self, params: &Value) -> Value {
        let Some(u) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
            return Value::Null;
        };
        let u = uri::canonical(u);
        let Some(d) = self.docs.get(&u) else {
            return Value::Null;
        };
        Value::Array(
            scan::places(&d.text)
                .iter()
                .filter(|p| matches!(p.kind, Kind::Input | Kind::Bibliography))
                .filter_map(|p| {
                    let t = self.target(&u, p)?;
                    Some(json!({ "range": self.range(&u, p.line, p.start, p.end), "target": self.client(&t) }))
                })
                .collect(),
        )
    }

    pub(crate) fn completion(&self, params: &Value) -> Value {
        let Some((u, line, ch, n)) = self.at(params) else {
            return Value::Null;
        };
        let chars: Vec<char> = line.chars().collect();
        let before: String = chars[..ch.min(chars.len())].iter().collect();
        let x = self.index(&u);
        let edit_range = |start: usize| self.range(&u, n, start, ch);
        let mut items: Vec<Value> = Vec::new();
        // Inside the braces of a command: `\cmd[…]{partial`, the partial
        // after the last `,` of a list.
        if let Some(open) = before.rfind('{')
            && !before[open..].contains('}')
        {
            // Optional arguments and a star between the command and `{`.
            let mut h = before[..open].trim_end().to_owned();
            while h.ends_with(']')
                && let Some(i) = h.rfind('[')
            {
                h.truncate(i);
                h = h.trim_end().to_owned();
            }
            let h = h.trim_end_matches('*');
            let command = h
                .rfind('\\')
                .map(|i| h[i + 1..].to_owned())
                .filter(|c| !c.is_empty() && c.chars().all(|c| c.is_ascii_alphabetic()));
            let arg = &before[open + 1..];
            let partial_start = arg.rfind(',').map_or(0, |i| i + 1);
            let partial = arg[partial_start..].trim_start();
            let start = ch - partial.chars().count();
            let mut push = |label: &str, detail: String, kind: u32| {
                if label.starts_with(partial) {
                    items.push(json!({
                        "label": label, "kind": kind, "detail": detail,
                        "textEdit": { "range": edit_range(start), "newText": label },
                    }));
                }
            };
            match command.as_deref() {
                Some("begin" | "end") => {
                    if let Some(x) = x {
                        let mut names: Vec<&Command> = x.environments.values().collect();
                        names.sort_by(|a, b| a.name.cmp(&b.name));
                        for e in names {
                            push(&e.name, e.package.clone().unwrap_or_default(), 7);
                        }
                    }
                }
                Some(c) if REF_COMMANDS.contains(&c) => {
                    let mut seen = HashSet::new();
                    if let Some(x) = x {
                        let mut labels: Vec<_> = x.labels.iter().collect();
                        labels.sort_by(|a, b| a.0.cmp(b.0));
                        for (k, l) in labels {
                            seen.insert(k.clone());
                            let mut d = l.number.clone();
                            if !l.title.is_empty() {
                                d.push_str(&format!(" {}", l.title));
                            }
                            push(k, d, 18);
                        }
                    }
                    // Labels written since the build.
                    for (_, p) in self.places(&u) {
                        if p.kind == Kind::Label && seen.insert(p.name.clone()) {
                            push(&p.name, "new".to_owned(), 18);
                        }
                    }
                }
                Some(c) if c.to_ascii_lowercase().contains("cite") => {
                    if let Some(x) = x {
                        let mut keys: Vec<_> = x.entries.iter().collect();
                        keys.sort_by(|a, b| a.0.cmp(b.0));
                        for (k, e) in keys {
                            let d = [e.author.as_deref(), e.year.as_deref(), e.title.as_deref()]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(", ");
                            push(k, d, 18);
                        }
                    }
                }
                _ => {}
            }
            return json!({ "isIncomplete": false, "items": items });
        }
        // A command name: `\partial`.
        let mut a = ch.min(chars.len());
        while a > 0 && chars[a - 1].is_ascii_alphabetic() {
            a -= 1;
        }
        if a == 0 || chars[a - 1] != '\\' {
            return Value::Null;
        }
        let partial: String = chars[a..ch].iter().collect();
        let Some(x) = x else {
            return Value::Null;
        };
        let mut names: Vec<&Command> = x
            .commands
            .values()
            .filter(|c| c.name.starts_with(&partial))
            .collect();
        // The document's own commands first, then the shorter names.
        names.sort_by_key(|c| {
            (
                c.package.is_some() || c.defined.is_none(),
                c.name.len(),
                c.name.clone(),
            )
        });
        let incomplete = names.len() > MAX_ITEMS;
        for c in names.into_iter().take(MAX_ITEMS) {
            let (text, format) = match c.arguments.as_deref() {
                Some(a) if self.snippets && a.contains('m') => {
                    let mut s = c.name.clone();
                    let mut k = 0;
                    for arg in a.chars() {
                        if arg == 'm' {
                            k += 1;
                            s.push_str(&format!("{{${k}}}"));
                        }
                    }
                    (s, 2)
                }
                _ => (c.name.clone(), 1),
            };
            items.push(json!({
                "label": format!("\\{}", c.name),
                "filterText": c.name,
                "kind": if c.kind == "macro" { 3 } else { 14 },
                "detail": signature(&c.name, c.arguments.as_deref()),
                "documentation": { "kind": "markdown", "value": self.describe(c) },
                "insertTextFormat": format,
                "textEdit": { "range": edit_range(a), "newText": text },
            }));
        }
        json!({ "isIncomplete": incomplete, "items": items })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{Input, Output};

    const MAIN: &str = "file:///p/main.tex";
    const TEXT: &str = "\\documentclass{article}\n\\begin{document}\n\\section{Intro}\\label{sec:a}\n\
                        \\subsection{More}\nSee \\ref{sec:a}, \\textbf{x} \\cite{knuth84}.\n\
                        \\section{End}\\label{sec:new}\n\\input{chapter}\n\\end{document}\n";

    fn server() -> Server {
        let mut s = Server::new();
        let msg = |id: Option<u64>, method: &str, params: Value| {
            let mut m = json!({ "jsonrpc": "2.0", "method": method, "params": params });
            if let Some(id) = id {
                m["id"] = json!(id);
            }
            Input::Message(m)
        };
        s.handle(msg(
            Some(1),
            "initialize",
            json!({ "capabilities": { "textDocument": {
            "completion": { "completionItem": { "snippetSupport": true } } } } }),
        ));
        let out = s.handle(msg(
            None,
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": MAIN, "version": 1, "text": TEXT } }),
        ));
        let Some(Output::Build { id, .. }) = out.last().cloned() else {
            panic!("{out:?}");
        };
        s.handle(Input::Started {
            id,
            main: MAIN.into(),
            dir: None,
        });
        s.handle(Input::Records(id, vec![json!({
            "type": "symbols",
            "files": [{ "name": "/tex/latex.ltx", "package": "LaTeX kernel" }],
            "commands": [
                { "name": "textbf", "kind": "macro", "arguments": "m", "meaning": "\\bfseries #1", "file": 0, "line": 14217 },
                { "name": "textit", "kind": "macro", "arguments": "m", "meaning": "", "file": 0, "line": 14218 },
                { "name": "section", "kind": "macro", "arguments": "som", "meaning": "", "file": 0, "line": 1 },
                { "name": "hbox", "kind": "primitive", "arguments": null, "meaning": "", "file": null, "line": null },
            ],
            "environments": [{ "name": "itemize", "arguments": "", "file": 0, "line": 9 }],
            "labels": [{ "name": "sec:a", "number": "1", "page": "1", "title": "Intro" }],
            "citations": [{ "key": "knuth84", "label": "1" }],
            "bibliography": [{ "key": "knuth84", "type": "book", "title": "The TeXbook",
                               "author": "Knuth, Donald", "year": "1984", "file": "refs.bib", "line": 3 }],
            "places": [],
        })]));
        s.handle(Input::Finished(id));
        s
    }

    fn at(line: u32, character: u32) -> Value {
        json!({ "textDocument": { "uri": MAIN }, "position": { "line": line, "character": character } })
    }

    #[test]
    fn hover_and_definitions() {
        let s = server();
        let h = s.hover(&at(4, 20));
        let text = h["contents"]["value"].as_str().unwrap();
        assert!(
            text.contains("\\textbf{…}") && text.contains("LaTeX kernel, `latex.ltx:14217`"),
            "{text}"
        );
        let h = s.hover(&at(4, 11));
        assert_eq!(h["contents"]["value"], "`sec:a`: 1, page 1: Intro");
        let h = s.hover(&at(4, 34));
        assert_eq!(
            h["contents"]["value"],
            "Knuth, Donald. *The TeXbook*. 1984. (`@book`, cited as [1])"
        );
        // \ref → \label in the open document.
        let d = s.definition(&at(4, 11));
        assert_eq!(
            d[0]["range"]["start"],
            json!({ "line": 2, "character": 22 })
        );
        // \cite → the .bib entry; \textbf → the kernel; \input → the file.
        assert_eq!(s.definition(&at(4, 34))["uri"], "file:///p/refs.bib");
        assert_eq!(s.definition(&at(4, 34))["range"]["start"]["line"], 2);
        assert_eq!(s.definition(&at(4, 20))["uri"], "file:///tex/latex.ltx");
        assert_eq!(s.definition(&at(6, 9))["uri"], "file:///p/chapter.tex");
        // References of the label, with it.
        let mut p = at(2, 24);
        p["context"] = json!({ "includeDeclaration": true });
        assert_eq!(s.references(&p).as_array().unwrap().len(), 2);
    }

    #[test]
    fn commands_made_primitives() {
        let c = Command {
            name: "maketitle".into(),
            kind: "primitive".into(),
            meaning: "\\relax".into(),
            ..Command::default()
        };
        let s = Server::new().describe(&c);
        assert!(s.ends_with("At the end of the document: `\\relax`"), "{s}");
    }

    #[test]
    fn completions() {
        let mut s = server();
        let labels = |c: &Value| -> Vec<String> {
            c["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["label"].as_str().unwrap().to_owned())
                .collect()
        };
        // Line 6 as typed: `\tex`, `\ref{se`, `\cite{x,kn`, `\begin{it`.
        let doc = s.docs.get_mut(MAIN).unwrap();
        doc.text = doc.text.replace(
            "\\input{chapter}",
            "\\tex \\ref{se} \\cite{x,kn} \\begin{it}",
        );
        let c = s.completion(&at(6, 4));
        assert_eq!(labels(&c), ["\\textbf", "\\textit"]);
        assert_eq!(c["items"][0]["textEdit"]["newText"], "textbf{$1}");
        assert_eq!(c["items"][0]["textEdit"]["range"]["start"]["character"], 1);
        assert_eq!(labels(&s.completion(&at(6, 12))), ["sec:a", "sec:new"]);
        let c = s.completion(&at(6, 24));
        assert_eq!(labels(&c), ["knuth84"]);
        assert_eq!(c["items"][0]["textEdit"]["range"]["start"]["character"], 22);
        assert_eq!(labels(&s.completion(&at(6, 35))), ["itemize"]);
    }

    #[test]
    fn outline_and_links() {
        let s = server();
        let o = s.document_symbols(&json!({ "textDocument": { "uri": MAIN } }));
        let o = o.as_array().unwrap();
        assert_eq!(o.len(), 2);
        assert_eq!(o[0]["name"], "Intro");
        assert_eq!(o[0]["children"][0]["name"], "More");
        assert_eq!(o[0]["range"]["end"]["line"], 4);
        let l = s.document_links(&json!({ "textDocument": { "uri": MAIN } }));
        assert_eq!(l[0]["target"], "file:///p/chapter.tex");
    }
}
