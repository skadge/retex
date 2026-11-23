//! Hover, definitions, references, completion, the outline and the links
//! of a document, from the last build's index (`index.rs`) and the open
//! documents' text, scanned as it changes (`scan.rs`).

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::index::{Command, Index};
use crate::scan::{self, Kind, Place};
use crate::server::Server;
use crate::types::{
    CompletionItem, CompletionKind, DocumentSymbol, Hover, Location, Position, Range, SymbolKind,
};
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

fn kind_number(k: CompletionKind) -> u32 {
    match k {
        CompletionKind::Macro => 3,
        CompletionKind::Command => 14,
        CompletionKind::Environment => 7,
        CompletionKind::Label | CompletionKind::Citation => 18,
    }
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

    /// The position of a request (`textDocument` and `position`, in the
    /// negotiated encoding): its document, as the client spelt it, and
    /// the position in characters. `None` if the document is not open.
    fn request_at(&self, params: &Value) -> Option<(String, Position)> {
        let raw = params.pointer("/textDocument/uri")?.as_str()?;
        let line = params.pointer("/position/line")?.as_u64()? as u32;
        let units = params.pointer("/position/character")?.as_u64()? as u32;
        let text = self.docs.get(&uri::canonical(raw))?.line(line as usize);
        let ch = self.encoding.chars(text, units) as u32;
        Some((raw.to_owned(), Position::new(line, ch)))
    }

    /// The open document `uri` at `pos`: its canonical URI, the line's
    /// text, the character offset and the line number.
    fn at(&self, uri: &str, pos: Position) -> Option<(String, String, usize, u32)> {
        let u = uri::canonical(uri);
        let text = self.docs.get(&u)?.line(pos.line as usize).to_owned();
        Some((u, text, pos.character as usize, pos.line))
    }

    fn location(&self, uri: &str, line: u32, start: usize, end: usize) -> Location {
        Location::new(self.client(uri), Range::on_line(line, start, end))
    }

    /// The command name around character `ch` of `line`, if any, and the
    /// offset of its backslash.
    fn command_at(line: &str, ch: usize) -> Option<(String, usize)> {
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
        (b > a).then(|| (chars[a..b].iter().collect(), a - 1))
    }

    /// The place of the open document `uri` under character `ch` of
    /// line `line`.
    fn place_at(&self, uri: &str, line: u32, ch: usize) -> Option<Place> {
        let d = self.docs.get(uri)?;
        scan::places(&d.text)
            .into_iter()
            .find(|p| p.line == line && p.start <= ch && ch <= p.end)
    }

    /// What is at `pos` in the open document `uri`: a command's
    /// signature, where it is defined and its definition; a label's
    /// number, page and title; a bibliography entry. Positions count
    /// characters ([`crate::types`]).
    pub fn hover(&self, uri: &str, pos: Position) -> Option<Hover> {
        let (u, line, ch, n) = self.at(uri, pos)?;
        let x = self.index(&u);
        if let Some(p) = self.place_at(&u, n, ch) {
            let markdown = |text: String| {
                Some(Hover {
                    markdown: text,
                    range: Some(Range::on_line(n, p.start, p.end)),
                })
            };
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
        let (name, start) = Self::command_at(&line, ch)?;
        let c = x.and_then(|x| x.commands.get(&name))?;
        Some(Hover {
            markdown: self.describe(c),
            range: Some(Range::on_line(n, start, start + 1 + name.chars().count())),
        })
    }

    pub(crate) fn hover_json(&self, params: &Value) -> Value {
        let Some((u, pos)) = self.request_at(params) else {
            return Value::Null;
        };
        match self.hover(&u, pos) {
            Some(h) => {
                let mut v = json!({ "contents": { "kind": "markdown", "value": h.markdown } });
                if let Some(r) = h.range {
                    v["range"] = self.lsp_range(&uri::canonical(&u), r);
                }
                v
            }
            None => Value::Null,
        }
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

    /// Where what is at `pos` in the open document `uri` is defined: a
    /// reference's `\label`, a citation's bibliography entry, the file of
    /// an `\input` or a bibliography, a command's definition (from the
    /// last build). Positions count characters ([`crate::types`]).
    pub fn definition(&self, uri: &str, pos: Position) -> Vec<Location> {
        let Some((u, line, ch, n)) = self.at(uri, pos) else {
            return Vec::new();
        };
        let x = self.index(&u);
        if let Some(p) = self.place_at(&u, n, ch) {
            return match p.kind {
                Kind::Ref | Kind::Label => self
                    .places(&u)
                    .iter()
                    .filter(|(_, q)| q.kind == Kind::Label && q.name == p.name)
                    .map(|(f, q)| self.location(f, q.line, q.start, q.end))
                    .collect(),
                Kind::Cite => x
                    .and_then(|x| x.entries.get(&p.name))
                    .map(|e| self.location(&e.at.0, e.at.1.saturating_sub(1), 0, 0))
                    .into_iter()
                    .collect(),
                Kind::Input | Kind::Bibliography => self
                    .target(&u, &p)
                    .map(|t| self.location(&t, 0, 0, 0))
                    .into_iter()
                    .collect(),
                Kind::Section => Vec::new(),
            };
        }
        let Some((name, _)) = Self::command_at(&line, ch) else {
            return Vec::new();
        };
        x.and_then(|x| x.commands.get(&name))
            .and_then(|c| c.defined.clone())
            .map(|(f, l)| self.location(&f, l.saturating_sub(1), 0, 0))
            .into_iter()
            .collect()
    }

    fn locations_json(&self, locations: &[Location]) -> Value {
        Value::Array(
            locations
                .iter()
                .map(|l| {
                    json!({ "uri": l.uri, "range": self.lsp_range(&uri::canonical(&l.uri), l.range) })
                })
                .collect(),
        )
    }

    pub(crate) fn definition_json(&self, params: &Value) -> Value {
        match self.request_at(params) {
            Some((u, pos)) => self.locations_json(&self.definition(&u, pos)),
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

    /// The references in the project to the label or bibliography key at
    /// `pos` in the open document `uri`, with the `\label` itself if
    /// `with_declaration`. Positions count characters ([`crate::types`]).
    pub fn references(&self, uri: &str, pos: Position, with_declaration: bool) -> Vec<Location> {
        let Some((u, _, ch, n)) = self.at(uri, pos) else {
            return Vec::new();
        };
        let Some(p) = self.place_at(&u, n, ch) else {
            return Vec::new();
        };
        let kinds: &[Kind] = match p.kind {
            Kind::Label | Kind::Ref if with_declaration => &[Kind::Label, Kind::Ref],
            Kind::Label | Kind::Ref => &[Kind::Ref],
            Kind::Cite => &[Kind::Cite],
            _ => return Vec::new(),
        };
        self.places(&u)
            .iter()
            .filter(|(_, q)| kinds.contains(&q.kind) && q.name == p.name)
            .map(|(f, q)| self.location(f, q.line, q.start, q.end))
            .collect()
    }

    pub(crate) fn references_json(&self, params: &Value) -> Value {
        let Some((u, pos)) = self.request_at(params) else {
            return Value::Null;
        };
        let with_declaration = params
            .pointer("/context/includeDeclaration")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        self.locations_json(&self.references(&u, pos, with_declaration))
    }

    /// The outline of the open document `uri`: its sectioning commands,
    /// nested by level.
    pub fn symbols(&self, uri: &str) -> Vec<DocumentSymbol> {
        let Some(d) = self.docs.get(&uri::canonical(uri)) else {
            return Vec::new();
        };
        // Sections nested by level, as a flat list of (level, symbol)
        // folded at the end.
        let lines = d.text.split('\n').count() as u32;
        let sections: Vec<Place> = scan::places(&d.text)
            .into_iter()
            .filter(|p| p.kind == Kind::Section)
            .collect();
        fn build(s: &[Place], lines: u32) -> Vec<DocumentSymbol> {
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
                out.push(DocumentSymbol {
                    name: p.name.clone(),
                    detail: format!("\\{}", p.command),
                    kind: SymbolKind::Section,
                    range: Range::new(Position::new(p.line, 0), Position::new(end.max(p.line), 0)),
                    selection_range: Range::on_line(p.line, p.start, p.end),
                    children: build(&s[i + 1..j], lines),
                });
                i = j;
            }
            out
        }
        build(&sections, lines)
    }

    pub(crate) fn document_symbols_json(&self, params: &Value) -> Value {
        let Some(u) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
            return Value::Null;
        };
        let canonical = uri::canonical(u);
        if !self.docs.contains_key(&canonical) {
            return Value::Null;
        }
        fn to_json(server: &Server, uri: &str, s: &[DocumentSymbol]) -> Vec<Value> {
            s.iter()
                .map(|s| {
                    json!({
                        "name": s.name,
                        "detail": s.detail,
                        "kind": match s.kind { SymbolKind::Section => 2 },
                        "range": server.lsp_range(uri, s.range),
                        "selectionRange": server.lsp_range(uri, s.selection_range),
                        "children": to_json(server, uri, &s.children),
                    })
                })
                .collect()
        }
        Value::Array(to_json(self, &canonical, &self.symbols(u)))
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
                    let range = self.lsp_range(&u, Range::on_line(p.line, p.start, p.end));
                    Some(json!({ "range": range, "target": self.client(&t) }))
                })
                .collect(),
        )
    }

    /// The completions at `pos` in the open document `uri`: of a command
    /// name after a backslash, of an environment after `\begin{`, of a
    /// label in a reference, of a key in a citation. At most 300; the
    /// document's own commands first. Positions count characters
    /// ([`crate::types`]).
    pub fn completion(&self, uri: &str, pos: Position) -> Vec<CompletionItem> {
        self.completions(uri, pos)
            .map(|(items, _)| items)
            .unwrap_or_default()
    }

    /// The completions at `pos`, and whether there are more than those;
    /// `None` where there is nothing to complete.
    fn completions(&self, uri: &str, pos: Position) -> Option<(Vec<CompletionItem>, bool)> {
        let (u, line, ch, n) = self.at(uri, pos)?;
        let chars: Vec<char> = line.chars().collect();
        let ch = ch.min(chars.len());
        let before: String = chars[..ch].iter().collect();
        let x = self.index(&u);
        let mut items: Vec<CompletionItem> = Vec::new();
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
            let mut push = |label: &str, detail: String, kind: CompletionKind| {
                if label.starts_with(partial) {
                    items.push(CompletionItem {
                        label: label.to_owned(),
                        kind,
                        detail,
                        documentation: None,
                        filter_text: None,
                        insert_text: label.to_owned(),
                        snippet: false,
                        range: Range::on_line(n, start, ch),
                    });
                }
            };
            match command.as_deref() {
                Some("begin" | "end") => {
                    if let Some(x) = x {
                        let mut names: Vec<&Command> = x.environments.values().collect();
                        names.sort_by(|a, b| a.name.cmp(&b.name));
                        for e in names {
                            push(
                                &e.name,
                                e.package.clone().unwrap_or_default(),
                                CompletionKind::Environment,
                            );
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
                            push(k, d, CompletionKind::Label);
                        }
                    }
                    // Labels written since the build.
                    for (_, p) in self.places(&u) {
                        if p.kind == Kind::Label && seen.insert(p.name.clone()) {
                            push(&p.name, "new".to_owned(), CompletionKind::Label);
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
                            push(k, d, CompletionKind::Citation);
                        }
                    }
                }
                _ => {}
            }
            return Some((items, false));
        }
        // A command name: `\partial`.
        let mut a = ch;
        while a > 0 && chars[a - 1].is_ascii_alphabetic() {
            a -= 1;
        }
        if a == 0 || chars[a - 1] != '\\' {
            return None;
        }
        let partial: String = chars[a..ch].iter().collect();
        let x = x?;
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
            let (text, snippet) = match c.arguments.as_deref() {
                Some(a) if self.snippets && a.contains('m') => {
                    let mut s = c.name.clone();
                    let mut k = 0;
                    for arg in a.chars() {
                        if arg == 'm' {
                            k += 1;
                            s.push_str(&format!("{{${k}}}"));
                        }
                    }
                    (s, true)
                }
                _ => (c.name.clone(), false),
            };
            items.push(CompletionItem {
                label: format!("\\{}", c.name),
                kind: if c.kind == "macro" {
                    CompletionKind::Macro
                } else {
                    CompletionKind::Command
                },
                detail: signature(&c.name, c.arguments.as_deref()),
                documentation: Some(self.describe(c)),
                filter_text: Some(c.name.clone()),
                insert_text: text,
                snippet,
                range: Range::on_line(n, a, ch),
            });
        }
        Some((items, incomplete))
    }

    pub(crate) fn completion_json(&self, params: &Value) -> Value {
        let Some((u, pos)) = self.request_at(params) else {
            return Value::Null;
        };
        let Some((items, incomplete)) = self.completions(&u, pos) else {
            return Value::Null;
        };
        let canonical = uri::canonical(&u);
        let items: Vec<Value> = items
            .iter()
            .map(|i| {
                let mut v = json!({
                    "label": i.label,
                    "kind": kind_number(i.kind),
                    "detail": i.detail,
                    "insertTextFormat": if i.snippet { 2 } else { 1 },
                    "textEdit": { "range": self.lsp_range(&canonical, i.range), "newText": i.insert_text },
                });
                if let Some(f) = &i.filter_text {
                    v["filterText"] = json!(f);
                }
                if let Some(d) = &i.documentation {
                    v["documentation"] = json!({ "kind": "markdown", "value": d });
                }
                v
            })
            .collect();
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
        let h = s.hover_json(&at(4, 20));
        let text = h["contents"]["value"].as_str().unwrap();
        assert!(
            text.contains("\\textbf{…}") && text.contains("LaTeX kernel, `latex.ltx:14217`"),
            "{text}"
        );
        let h = s.hover_json(&at(4, 11));
        assert_eq!(h["contents"]["value"], "`sec:a`: 1, page 1: Intro");
        let h = s.hover_json(&at(4, 34));
        assert_eq!(
            h["contents"]["value"],
            "Knuth, Donald. *The TeXbook*. 1984. (`@book`, cited as [1])"
        );
        // \ref → \label in the open document.
        let d = s.definition_json(&at(4, 11));
        assert_eq!(
            d[0]["range"]["start"],
            json!({ "line": 2, "character": 22 })
        );
        // \cite → the .bib entry; \textbf → the kernel; \input → the file.
        assert_eq!(
            s.definition_json(&at(4, 34))[0]["uri"],
            "file:///p/refs.bib"
        );
        assert_eq!(
            s.definition_json(&at(4, 34))[0]["range"]["start"]["line"],
            2
        );
        assert_eq!(
            s.definition_json(&at(4, 20))[0]["uri"],
            "file:///tex/latex.ltx"
        );
        assert_eq!(
            s.definition_json(&at(6, 9))[0]["uri"],
            "file:///p/chapter.tex"
        );
        // References of the label, with it.
        let mut p = at(2, 24);
        p["context"] = json!({ "includeDeclaration": true });
        assert_eq!(s.references_json(&p).as_array().unwrap().len(), 2);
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
        let c = s.completion_json(&at(6, 4));
        assert_eq!(labels(&c), ["\\textbf", "\\textit"]);
        assert_eq!(c["items"][0]["textEdit"]["newText"], "textbf{$1}");
        assert_eq!(c["items"][0]["textEdit"]["range"]["start"]["character"], 1);
        assert_eq!(labels(&s.completion_json(&at(6, 12))), ["sec:a", "sec:new"]);
        let c = s.completion_json(&at(6, 24));
        assert_eq!(labels(&c), ["knuth84"]);
        assert_eq!(c["items"][0]["textEdit"]["range"]["start"]["character"], 22);
        assert_eq!(labels(&s.completion_json(&at(6, 35))), ["itemize"]);
    }

    #[test]
    fn outline_and_links() {
        let s = server();
        let o = s.document_symbols_json(&json!({ "textDocument": { "uri": MAIN } }));
        let o = o.as_array().unwrap();
        assert_eq!(o.len(), 2);
        assert_eq!(o[0]["name"], "Intro");
        assert_eq!(o[0]["children"][0]["name"], "More");
        assert_eq!(o[0]["range"]["end"]["line"], 4);
        let l = s.document_links(&json!({ "textDocument": { "uri": MAIN } }));
        assert_eq!(l[0]["target"], "file:///p/chapter.tex");
    }
}
