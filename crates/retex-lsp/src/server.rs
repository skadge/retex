//! The server's state machine: LSP messages and build records in, LSP
//! messages and build requests out.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Value, json};

use crate::text::{Document, Encoding};
use crate::uri;

/// A build, as the server numbers them.
pub type BuildId = u64;

/// What the host passes to the server.
#[derive(Clone, Debug)]
pub enum Input {
    /// An LSP message from the client.
    Message(Value),
    /// A build the server asked for has started, for main file `main`
    /// (a URI: the host chose it if the request left it open). Paths in
    /// its records are relative to that file's directory.
    Started {
        /// The build.
        id: BuildId,
        /// Its main file.
        main: String,
    },
    /// Records of a build (`--message-format=json`), one JSON object
    /// each.
    Records(BuildId, Vec<Value>),
    /// The build has ended (its process exited).
    Finished(BuildId),
}

/// What the server asks of the host.
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    /// An LSP message for the client.
    Message(Value),
    /// Build the document: `main`, the main file's URI, or `None` for the
    /// host to find the main file of `file` (the file saved).
    Build {
        /// The build.
        id: BuildId,
        /// The file that asked for it.
        file: String,
        /// Its main file, if the server knows it.
        main: Option<String>,
    },
    /// Stop a build (a newer one replaces it).
    Cancel(BuildId),
    /// The client asked the server to exit; `true` if it was shut down
    /// first.
    Exit(bool),
}

/// A diagnostic from a build or the lint, in characters.
#[derive(Clone, Debug)]
struct Diag {
    severity: u8,
    message: String,
    origin: Option<String>,
    /// 0-based.
    line: u32,
    /// Character offsets, end excluded.
    span: Option<(usize, usize)>,
    /// The line as the build saw it.
    source: Option<String>,
    help: Vec<String>,
    notes: Vec<String>,
    /// (start, end, replacement), character offsets in `source`.
    fixes: Vec<(usize, usize, String)>,
    hint: bool,
}

const ERROR: u8 = 1;
const WARNING: u8 = 2;
const INFORMATION: u8 = 3;
const HINT: u8 = 4;

impl Diag {
    fn from_record(r: &Value) -> Option<(Option<String>, Diag)> {
        let s = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_owned);
        let n = |k: &str| r.get(k).and_then(Value::as_u64);
        let list = |k: &str| -> Vec<String> {
            r.get(k)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        let severity = match s("severity")?.as_str() {
            "error" => ERROR,
            "warning" => WARNING,
            "hint" => HINT,
            _ => return None,
        };
        let span = match (n("column"), n("end_column")) {
            (Some(a), Some(b)) if a >= 1 => {
                Some((a as usize - 1, (b as usize).max(a as usize) - 1))
            }
            _ => None,
        };
        let fixes = r
            .get("fixes")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|f| {
                        let c = f.get("column")?.as_u64()?.checked_sub(1)? as usize;
                        let e = f.get("end_column")?.as_u64()?.checked_sub(1)? as usize;
                        let text = f.get("replacement")?.as_str()?.to_owned();
                        Some((c, e.max(c), text))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let d = Diag {
            severity,
            message: s("message")?,
            origin: s("origin"),
            line: n("line").unwrap_or(1).saturating_sub(1) as u32,
            span,
            source: s("source"),
            help: list("help"),
            notes: list("notes"),
            fixes,
            hint: severity == HINT,
        };
        Some((s("file"), d))
    }

    fn from_hint(h: &crate::lint::Hint) -> Diag {
        let span = h.span.unwrap_or((h.column.saturating_sub(1), h.column));
        Diag {
            severity: HINT,
            message: h.message.clone(),
            origin: None,
            line: h.line.saturating_sub(1),
            span: Some(span),
            source: Some(h.source.clone()),
            help: vec![h.help.clone()],
            notes: Vec::new(),
            fixes: h
                .fix
                .iter()
                .map(|f| (f.start, f.end, f.replacement.clone()))
                .collect(),
            hint: true,
        }
    }
}

/// What a finished build said, by file URI.
#[derive(Clone, Debug, Default)]
pub(crate) struct Build {
    diags: BTreeMap<String, Vec<Diag>>,
    /// The `symbols` record (`--symbols`).
    pub(crate) index: Option<crate::index::Index>,
}

/// The language server.
#[derive(Debug, Default)]
pub struct Server {
    pub(crate) encoding: Encoding,
    initialized: bool,
    shut_down: bool,
    pub(crate) docs: HashMap<String, Document>,
    /// The last build of each main file.
    pub(crate) builds: HashMap<String, Build>,
    /// Builds running: their main file, if known, and records so far.
    running: BTreeMap<BuildId, (Option<String>, Build)>,
    next_build: BuildId,
    /// The main file of each file, as builds found it.
    mains: HashMap<String, String>,
    /// Files with diagnostics published.
    published: BTreeSet<String>,
    /// The client's spelling of URIs, by their canonical form (the keys
    /// of the maps above).
    spelling: HashMap<String, String>,
    /// Whether the client takes snippets in completions.
    pub(crate) snippets: bool,
}

fn response(id: &Value, result: Value) -> Output {
    Output::Message(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn error(id: &Value, code: i64, message: &str) -> Output {
    Output::Message(json!({
        "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message }
    }))
}

/// The main file a document names with `%!TEX root = …` in its first
/// lines, as a URI.
fn magic_root(doc_uri: &str, text: &str) -> Option<String> {
    for l in text.lines().take(20) {
        let l = l.trim_start();
        let Some(rest) = l.strip_prefix('%') else {
            continue;
        };
        let rest = rest.trim_start().trim_start_matches('!').trim_start();
        let lower = rest.to_ascii_lowercase();
        if let Some(r) = lower.strip_prefix("tex root") {
            let value = rest[rest.len() - r.len()..]
                .trim_start()
                .trim_start_matches('=')
                .trim();
            if !value.is_empty() {
                return Some(uri::resolve(&uri::dir(doc_uri), value));
            }
        }
    }
    None
}

impl Server {
    /// A server, before `initialize`.
    pub fn new() -> Server {
        Server::default()
    }

    /// Handles one input.
    pub fn handle(&mut self, input: Input) -> Vec<Output> {
        match input {
            Input::Message(m) => self.message(m),
            Input::Started { id, main } => {
                if let Some(r) = self.running.get_mut(&id) {
                    r.0 = Some(uri::canonical(&main));
                }
                Vec::new()
            }
            Input::Records(id, records) => {
                let Some((Some(main), build)) = self.running.get_mut(&id) else {
                    return Vec::new();
                };
                let dir = uri::dir(main);
                for r in records {
                    if r.get("type").and_then(Value::as_str) == Some("symbols") {
                        build.index = Some(crate::index::Index::from_record(&r, &dir));
                        continue;
                    }
                    if r.get("type").and_then(Value::as_str) != Some("diagnostic") {
                        continue;
                    }
                    if let Some((file, d)) = Diag::from_record(&r) {
                        let file = file.map_or_else(|| main.clone(), |f| uri::resolve(&dir, &f));
                        build.diags.entry(file).or_default().push(d);
                    }
                }
                Vec::new()
            }
            Input::Finished(id) => {
                let Some((Some(main), mut build)) = self.running.remove(&id) else {
                    return Vec::new();
                };
                // A build that stopped before its end keeps the last index.
                if build.index.is_none() {
                    build.index = self.builds.get_mut(&main).and_then(|b| b.index.take());
                }
                for f in build.diags.keys() {
                    self.mains.insert(f.clone(), main.clone());
                }
                self.mains.insert(main.clone(), main.clone());
                self.builds.insert(main, build);
                self.publish_all()
            }
        }
    }

    fn message(&mut self, m: Value) -> Vec<Output> {
        let method = m.get("method").and_then(Value::as_str).unwrap_or("");
        let id = m.get("id").cloned();
        let params = m.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = id else {
            return self.notification(method, &params);
        };
        if method.is_empty() {
            // A response to a request of ours: none are sent.
            return Vec::new();
        }
        if self.shut_down {
            return vec![error(&id, -32600, "the server is shut down")];
        }
        if !self.initialized && method != "initialize" {
            return vec![error(&id, -32002, "the server is not initialized")];
        }
        match method {
            "initialize" => {
                self.initialized = true;
                vec![response(&id, self.initialize(&params))]
            }
            "shutdown" => {
                self.shut_down = true;
                vec![response(&id, Value::Null)]
            }
            "textDocument/codeAction" => vec![response(&id, self.code_actions(&params))],
            "textDocument/hover" => vec![response(&id, self.hover(&params))],
            "textDocument/definition" => vec![response(&id, self.definition(&params))],
            "textDocument/references" => vec![response(&id, self.references(&params))],
            "textDocument/completion" => vec![response(&id, self.completion(&params))],
            "textDocument/documentSymbol" => vec![response(&id, self.document_symbols(&params))],
            "textDocument/documentLink" => vec![response(&id, self.document_links(&params))],
            _ => vec![error(&id, -32601, &format!("unknown method {method}"))],
        }
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let offered = params
            .pointer("/capabilities/general/positionEncodings")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // The client's preference, among those offered, if not UTF-16.
        self.encoding = offered
            .iter()
            .filter_map(Value::as_str)
            .find_map(|e| match e {
                "utf-8" => Some(Encoding::Utf8),
                "utf-32" => Some(Encoding::Utf32),
                "utf-16" => Some(Encoding::Utf16),
                _ => None,
            })
            .unwrap_or_default();
        self.snippets = params
            .pointer("/capabilities/textDocument/completion/completionItem/snippetSupport")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        json!({
            "capabilities": {
                "positionEncoding": self.encoding.name(),
                "textDocumentSync": {
                    "openClose": true,
                    "change": 2,
                    "save": { "includeText": false },
                },
                "codeActionProvider": {
                    "codeActionKinds": ["quickfix", "source.fixAll"],
                },
                "hoverProvider": true,
                "definitionProvider": true,
                "referencesProvider": true,
                "documentSymbolProvider": true,
                "documentLinkProvider": { "resolveProvider": false },
                "completionProvider": { "triggerCharacters": ["\\", "{", ","] },
            },
            "serverInfo": { "name": "retex", "version": env!("CARGO_PKG_VERSION") },
        })
    }

    fn notification(&mut self, method: &str, params: &Value) -> Vec<Output> {
        let uri = params
            .pointer("/textDocument/uri")
            .and_then(Value::as_str)
            .map(|u| self.canonical(u));
        match (method, uri) {
            ("exit", _) => vec![Output::Exit(self.shut_down)],
            ("textDocument/didOpen", Some(uri)) => {
                let text = params
                    .pointer("/textDocument/text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let version = params
                    .pointer("/textDocument/version")
                    .and_then(Value::as_i64)
                    .unwrap_or(0) as i32;
                self.docs.insert(uri.clone(), Document { text, version });
                let mut out = self.publish(&uri);
                if !self.has_build(&uri) {
                    out.extend(self.request_build(&uri));
                }
                out
            }
            ("textDocument/didChange", Some(uri)) => {
                self.change(&uri, params);
                self.publish(&uri)
            }
            ("textDocument/didSave", Some(uri)) => self.request_build(&uri),
            ("textDocument/didClose", Some(uri)) => {
                self.docs.remove(&uri);
                self.publish(&uri)
            }
            _ => Vec::new(),
        }
    }

    /// The canonical form of a URI from the client, its spelling kept.
    fn canonical(&mut self, u: &str) -> String {
        let c = uri::canonical(u);
        if c != u {
            self.spelling.insert(c.clone(), u.to_owned());
        }
        c
    }

    /// The client's spelling of a canonical URI.
    pub(crate) fn client(&self, u: &str) -> String {
        self.spelling
            .get(u)
            .cloned()
            .unwrap_or_else(|| u.to_owned())
    }

    /// Whether a build covers `uri` (finished or running).
    fn has_build(&self, uri: &str) -> bool {
        self.mains.contains_key(uri) || !self.running.is_empty()
    }

    /// The main file of `uri`, if known: `%!TEX root`, a document class
    /// in the file, or what an earlier build found.
    pub(crate) fn main_of(&self, uri: &str) -> Option<String> {
        if let Some(doc) = self.docs.get(uri) {
            if let Some(root) = magic_root(uri, &doc.text) {
                return Some(root);
            }
            if doc.text.contains("\\documentclass") {
                return Some(uri.to_owned());
            }
        }
        self.mains.get(uri).cloned()
    }

    fn request_build(&mut self, uri: &str) -> Vec<Output> {
        let main = self.main_of(uri);
        let mut out = Vec::new();
        // A newer build of the same document replaces an older one.
        let stale: Vec<BuildId> = self
            .running
            .iter()
            .filter(|(_, (m, _))| m.is_none() || *m == main)
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            self.running.remove(&id);
            out.push(Output::Cancel(id));
        }
        self.next_build += 1;
        let id = self.next_build;
        self.running.insert(id, (main.clone(), Build::default()));
        out.push(Output::Build {
            id,
            file: uri.to_owned(),
            main,
        });
        out
    }

    /// Applies `didChange` to an open document, and moves the lines of
    /// the build's diagnostics in that file accordingly.
    fn change(&mut self, uri: &str, params: &Value) {
        let enc = self.encoding;
        let Some(doc) = self.docs.get_mut(uri) else {
            return;
        };
        if let Some(v) = params
            .pointer("/textDocument/version")
            .and_then(Value::as_i64)
        {
            doc.version = v as i32;
        }
        let changes = params
            .get("contentChanges")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for c in changes {
            let text = c.get("text").and_then(Value::as_str).unwrap_or("");
            let pos = |p: &str| -> Option<(u32, u32)> {
                let v = c.pointer(p)?;
                Some((
                    v.get("line")?.as_u64()? as u32,
                    v.get("character")?.as_u64()? as u32,
                ))
            };
            match (pos("/range/start"), pos("/range/end")) {
                (Some(a), Some(b)) => {
                    let (first, last, delta) = doc.edit(a, b, text, enc);
                    for build in self.builds.values_mut() {
                        for d in build.diags.get_mut(uri).into_iter().flatten() {
                            if d.line > last {
                                d.line = (i64::from(d.line) + delta).max(0) as u32;
                            } else if d.line > first {
                                // In the lines replaced.
                                d.line = first;
                            }
                        }
                    }
                }
                _ => doc.text = text.to_owned(),
            }
        }
    }

    /// The diagnostics of `uri`: the builds', and for an open document
    /// the hints of its current text instead of the build's.
    fn diags(&self, uri: &str) -> Vec<Diag> {
        let open = self.docs.get(uri);
        let mut out: Vec<Diag> = self
            .builds
            .values()
            .flat_map(|b| b.diags.get(uri).into_iter().flatten())
            .filter(|d| !(open.is_some() && d.hint))
            .cloned()
            .collect();
        if let Some(doc) = open {
            let is_main = self.main_of(uri).is_none_or(|m| m == uri);
            let name = uri.rsplit('/').next().unwrap_or(uri);
            for h in crate::lint::file_hints(name, &doc.text, is_main) {
                out.push(Diag::from_hint(&h));
            }
        }
        out
    }

    /// Line `n` of `uri` now: from the open document, or as the build saw
    /// it.
    fn current_line<'a>(&'a self, uri: &str, d: &'a Diag) -> Option<&'a str> {
        match self.docs.get(uri) {
            Some(doc) => Some(doc.line(d.line as usize)),
            None => d.source.as_deref(),
        }
    }

    fn lsp_range(&self, uri: &str, d: &Diag) -> Value {
        let line = self.current_line(uri, d).unwrap_or("");
        let enc = self.encoding;
        let (a, b) = match d.span {
            Some((a, b)) => (enc.units(line, a), enc.units(line, b)),
            // The whole line.
            None => (0, enc.units(line, usize::MAX)),
        };
        json!({
            "start": { "line": d.line, "character": a },
            "end": { "line": d.line, "character": b },
        })
    }

    fn lsp_diagnostic(&self, uri: &str, d: &Diag) -> Value {
        let mut message = d.message.clone();
        for n in &d.notes {
            message.push('\n');
            message.push_str(n);
        }
        for h in &d.help {
            message.push_str("\nhelp: ");
            message.push_str(h);
        }
        let mut v = json!({
            "range": self.lsp_range(uri, d),
            "severity": if d.hint { INFORMATION } else { d.severity },
            "source": "retex",
            "message": message,
        });
        if d.hint {
            v["code"] = json!("hint");
        }
        if let Some(o) = &d.origin {
            v["source"] = json!(format!("retex: {o}"));
        }
        v
    }

    fn publish(&mut self, uri: &str) -> Vec<Output> {
        let diags: Vec<Value> = self
            .diags(uri)
            .iter()
            .map(|d| self.lsp_diagnostic(uri, d))
            .collect();
        if diags.is_empty() && !self.published.contains(uri) {
            return Vec::new();
        }
        if diags.is_empty() {
            self.published.remove(uri);
        } else {
            self.published.insert(uri.to_owned());
        }
        let mut params = json!({ "uri": self.client(uri), "diagnostics": diags });
        if let Some(doc) = self.docs.get(uri) {
            params["version"] = json!(doc.version);
        }
        vec![Output::Message(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": params,
        }))]
    }

    fn publish_all(&mut self) -> Vec<Output> {
        let mut uris: BTreeSet<String> = self.published.clone();
        uris.extend(self.builds.values().flat_map(|b| b.diags.keys().cloned()));
        uris.extend(self.docs.keys().cloned());
        uris.into_iter().flat_map(|u| self.publish(&u)).collect()
    }

    /// A diagnostic's fixes, as text edits of its line, if the line is
    /// still what the build saw.
    fn edits(&self, uri: &str, d: &Diag) -> Vec<(Value, String)> {
        let Some(now) = self.current_line(uri, d) else {
            return Vec::new();
        };
        if d.source
            .as_deref()
            .is_some_and(|s| s.trim_end() != now.trim_end())
        {
            return Vec::new();
        }
        let enc = self.encoding;
        d.fixes
            .iter()
            .map(|(a, b, text)| {
                let range = json!({
                    "start": { "line": d.line, "character": enc.units(now, *a) },
                    "end": { "line": d.line, "character": enc.units(now, *b) },
                });
                (json!({ "range": range, "newText": text }), text.clone())
            })
            .collect()
    }

    fn code_actions(&self, params: &Value) -> Value {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
            return json!([]);
        };
        let uri = &uri::canonical(uri);
        let client = self.client(uri);
        let line = |p: &str| params.pointer(p).and_then(Value::as_u64).unwrap_or(0) as u32;
        let (from, to) = (line("/range/start/line"), line("/range/end/line"));
        let only: Vec<String> = params
            .pointer("/context/only")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let wants =
            |kind: &str| only.is_empty() || only.iter().any(|o| kind.starts_with(o.as_str()));
        let diags = self.diags(uri);
        let mut actions = Vec::new();
        if wants("quickfix") {
            for d in diags.iter().filter(|d| d.line >= from && d.line <= to) {
                for (k, (edit, text)) in self.edits(uri, d).into_iter().enumerate() {
                    let title = if text.is_empty() {
                        "Remove it".to_owned()
                    } else {
                        format!("Change to “{text}”")
                    };
                    actions.push(json!({
                        "title": title,
                        "kind": "quickfix",
                        "diagnostics": [self.lsp_diagnostic(uri, d)],
                        "isPreferred": k == 0,
                        "edit": { "changes": { client.clone(): [edit] } },
                    }));
                }
            }
        }
        if wants("source.fixAll") {
            // The first fix of each hint, one per line.
            let mut lines = BTreeSet::new();
            let mut edits = Vec::new();
            for d in diags.iter().filter(|d| d.hint) {
                if let Some((edit, _)) = self.edits(uri, d).into_iter().next()
                    && lines.insert(d.line)
                {
                    edits.push(edit);
                }
            }
            if !edits.is_empty() {
                actions.push(json!({
                    "title": "Fix all hints",
                    "kind": "source.fixAll",
                    "edit": { "changes": { client: edits } },
                }));
            }
        }
        Value::Array(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: Option<u64>, method: &str, params: Value) -> Input {
        let mut m = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        if let Some(id) = id {
            m["id"] = json!(id);
        }
        Input::Message(m)
    }

    fn messages(out: &[Output]) -> Vec<&Value> {
        out.iter()
            .filter_map(|o| match o {
                Output::Message(m) => Some(m),
                _ => None,
            })
            .collect()
    }

    /// The diagnostics published for `uri`, last.
    fn published<'a>(out: &'a [Output], uri: &str) -> Option<&'a Vec<Value>> {
        messages(out)
            .into_iter()
            .rfind(|m| {
                m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri
            })
            .and_then(|m| m["params"]["diagnostics"].as_array())
    }

    const MAIN: &str = "file:///p/main.tex";
    const TEXT: &str =
        "\\documentclass{article}\n\\begin{document}\n\\textbff{x}\n\\end{document}\n";

    /// A server with `main.tex` open and its build's records given.
    fn built(records: Vec<Value>) -> (Server, Vec<Output>) {
        let mut s = Server::new();
        let out = s.handle(msg(Some(1), "initialize", json!({ "capabilities": {} })));
        assert_eq!(
            messages(&out)[0]["result"]["capabilities"]["positionEncoding"],
            "utf-16"
        );
        let out = s.handle(msg(
            None,
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": MAIN, "version": 1, "text": TEXT } }),
        ));
        let Some(Output::Build { id, main, .. }) = out.last().cloned() else {
            panic!("no build: {out:?}");
        };
        assert_eq!(main.as_deref(), Some(MAIN));
        s.handle(Input::Started {
            id,
            main: MAIN.into(),
        });
        s.handle(Input::Records(id, records));
        let out = s.handle(Input::Finished(id));
        (s, out)
    }

    fn undefined() -> Value {
        json!({
            "type": "diagnostic", "severity": "error", "message": "undefined command \\textbff",
            "origin": null, "file": "main.tex", "line": 3, "column": 1, "end_column": 9,
            "source": "\\textbff{x}", "notes": [], "help": ["did you mean \\textbf?"],
            "fixes": [{ "column": 1, "end_column": 9, "replacement": "\\textbf" }],
        })
    }

    #[test]
    fn diagnostics_and_fixes_from_a_build() {
        let (mut s, out) = built(vec![
            undefined(),
            json!({ "type": "finished", "status": "errors" }),
            json!({ "type": "diagnostic", "severity": "warning", "message": "from a package",
                    "file": "/usr/share/x.sty", "line": 2 }),
        ]);
        let d = published(&out, MAIN).expect("main's diagnostics");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0]["severity"], 1);
        assert_eq!(d[0]["range"]["start"], json!({ "line": 2, "character": 0 }));
        assert_eq!(d[0]["range"]["end"], json!({ "line": 2, "character": 8 }));
        assert!(published(&out, "file:///usr/share/x.sty").is_some());
        // The fix as a quick fix.
        let out = s.handle(msg(
            Some(2),
            "textDocument/codeAction",
            json!({ "textDocument": { "uri": MAIN },
                    "range": { "start": { "line": 2, "character": 3 }, "end": { "line": 2, "character": 3 } },
                    "context": { "diagnostics": [] } }),
        ));
        let actions = messages(&out)[0]["result"].as_array().unwrap().clone();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["title"], "Change to “\\textbf”");
        assert_eq!(
            actions[0]["edit"]["changes"][MAIN][0]["newText"],
            "\\textbf"
        );
        // Two lines inserted above: the diagnostic moves with its line,
        // and its fix still applies.
        let out = s.handle(msg(
            None,
            "textDocument/didChange",
            json!({ "textDocument": { "uri": MAIN, "version": 2 },
                    "contentChanges": [{ "range": { "start": { "line": 1, "character": 0 },
                                                   "end": { "line": 1, "character": 0 } },
                                         "text": "a\nb\n" }] }),
        ));
        let d = published(&out, MAIN).unwrap();
        assert_eq!(d[0]["range"]["start"]["line"], 4);
        let action = |s: &mut Server, line: u32| {
            let out = s.handle(msg(
                Some(3),
                "textDocument/codeAction",
                json!({ "textDocument": { "uri": MAIN },
                        "range": { "start": { "line": line, "character": 0 }, "end": { "line": line, "character": 0 } },
                        "context": { "diagnostics": [], "only": ["quickfix"] } }),
            ));
            messages(&out)[0]["result"].as_array().unwrap().len()
        };
        assert_eq!(action(&mut s, 4), 1);
        // The line edited: the fix no longer applies.
        s.handle(msg(
            None,
            "textDocument/didChange",
            json!({ "textDocument": { "uri": MAIN, "version": 3 },
                    "contentChanges": [{ "range": { "start": { "line": 4, "character": 9 },
                                                   "end": { "line": 4, "character": 10 } },
                                         "text": "y" }] }),
        ));
        assert_eq!(action(&mut s, 4), 0);
    }

    #[test]
    fn hints_follow_the_text() {
        let (mut s, out) = built(Vec::new());
        assert!(published(&out, MAIN).is_none());
        // `$$` display math: a hint, with a fix, as one types.
        let out = s.handle(msg(
            None,
            "textDocument/didChange",
            json!({ "textDocument": { "uri": MAIN, "version": 2 },
                    "contentChanges": [{ "text": "\\documentclass{article}\n\\begin{document}\n$$x$$\n\\end{document}\n" }] }),
        ));
        let d = published(&out, MAIN).unwrap();
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(
            (d[0]["severity"].as_u64(), d[0]["code"].as_str()),
            (Some(3), Some("hint"))
        );
        let out = s.handle(msg(
            Some(2),
            "textDocument/codeAction",
            json!({ "textDocument": { "uri": MAIN },
                    "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                    "context": { "diagnostics": [], "only": ["source.fixAll"] } }),
        ));
        let actions = messages(&out)[0]["result"].as_array().unwrap().clone();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["title"], "Fix all hints");
    }

    #[test]
    fn builds_and_roots() {
        let mut s = Server::new();
        s.handle(msg(
            Some(1),
            "initialize",
            json!({ "capabilities": {
            "general": { "positionEncodings": ["utf-8", "utf-16"] } } }),
        ));
        assert_eq!(s.encoding, Encoding::Utf8);
        let chapter = "file:///p/ch/one.tex";
        let out = s.handle(msg(
            None,
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": chapter, "version": 1,
                                      "text": "% !TEX root = ../main.tex\nText.\n" } }),
        ));
        let Some(Output::Build {
            id: first, main, ..
        }) = out.last().cloned()
        else {
            panic!("{out:?}");
        };
        assert_eq!(main.as_deref(), Some(MAIN));
        // Saving again replaces the build.
        let out = s.handle(msg(
            None,
            "textDocument/didSave",
            json!({ "textDocument": { "uri": chapter } }),
        ));
        assert_eq!(out[0], Output::Cancel(first));
        assert!(matches!(out[1], Output::Build { .. }));
        // Requests before initialize, unknown methods, exit.
        let out = Server::new().handle(msg(Some(7), "textDocument/hover", json!({})));
        assert_eq!(messages(&out)[0]["error"]["code"], -32002);
        let out = s.handle(msg(Some(8), "workspace/unknown", json!({})));
        assert_eq!(messages(&out)[0]["error"]["code"], -32601);
        s.handle(msg(Some(9), "shutdown", Value::Null));
        assert_eq!(
            s.handle(msg(None, "exit", Value::Null)),
            vec![Output::Exit(true)]
        );
    }
}
