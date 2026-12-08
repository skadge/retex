//! The server's state machine: LSP messages and build records in, LSP
//! messages and build requests out.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Value, json};

use crate::text::{Document, Encoding};
use crate::types::{
    CodeAction, CodeActionKind, Diagnostic, Fix, Position, Range, Severity, TextEdit,
};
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
    /// its records are relative to `dir`, by default that file's
    /// directory.
    Started {
        /// The build.
        id: BuildId,
        /// Its main file.
        main: String,
        /// The directory of the build, a URI ending with `/`, if not the
        /// main file's.
        dir: Option<String>,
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
    fixes: Vec<DiagFix>,
    hint: bool,
    /// Whether the build gave its line (else it is the file's first).
    placed: bool,
}

/// A fix of a [`Diag`].
#[derive(Clone, Debug)]
struct DiagFix {
    /// The characters replaced, offsets in the line.
    start: usize,
    end: usize,
    replacement: String,
    title: Option<String>,
    /// The line it changes when not the diagnostic's: the file (as the
    /// record names it, then its URI), the line (0-based) and its text
    /// when the fix was made.
    place: Option<(String, u32, String)>,
    /// The line (0-based) where the text replaced ends, when it is not
    /// the one where it starts (`end` is then an offset in it).
    end_line: Option<u32>,
}

/// An edit of a document's lines: lines `first` to `last` replaced by
/// `delta` lines more (fewer when negative).
type Move = (u32, u32, i64);

/// Line `line` after move `m`: the lines after those replaced shift,
/// the lines replaced go to the first.
fn moved(line: u32, (first, last, delta): Move) -> u32 {
    if line > last {
        (i64::from(line) + delta).max(0) as u32
    } else if line > first {
        first
    } else {
        line
    }
}

/// The lines of `build`'s diagnostics of `uri`, and of their fixes in
/// `uri`, after move `m` of its lines.
fn move_lines(build: &mut Build, uri: &str, m: Move) {
    for (file, diags) in &mut build.diags {
        for d in diags {
            if file == uri {
                d.line = moved(d.line, m);
            }
            for f in &mut d.fixes {
                if let Some((target, line, _)) = &mut f.place
                    && target == uri
                {
                    *line = moved(*line, m);
                }
            }
        }
    }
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
        let (severity, hint) = match s("severity")?.as_str() {
            "error" => (ERROR, false),
            "warning" => (WARNING, false),
            "hint" => (INFORMATION, true),
            // What the document wrote (`\typeout`, `\show`).
            "note" => (HINT, false),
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
                        let title = f.get("title").and_then(Value::as_str).map(str::to_owned);
                        // A fix of another line (a `\usepackage` added to
                        // the preamble).
                        let place = match (f.get("file"), f.get("line")) {
                            (Some(file), Some(line)) => Some((
                                file.as_str()?.to_owned(),
                                line.as_u64()?.checked_sub(1)? as u32,
                                f.get("source")?.as_str()?.to_owned(),
                            )),
                            _ => None,
                        };
                        Some(DiagFix {
                            start: c,
                            end: e.max(c),
                            replacement: text,
                            title,
                            place,
                            end_line: None,
                        })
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
            hint,
            placed: n("line").is_some(),
        };
        Some((s("file"), d))
    }

    fn from_hint(h: &crate::lint::Hint) -> Diag {
        let span = h.span.unwrap_or((h.column.saturating_sub(1), h.column));
        Diag {
            severity: INFORMATION,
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
                .map(|f| DiagFix {
                    start: f.start,
                    end: f.end,
                    replacement: f.replacement.clone(),
                    title: f.title.clone(),
                    place: None,
                    end_line: h.fix_end_line.map(|l| l.saturating_sub(1)),
                })
                .collect(),
            hint: true,
            placed: true,
        }
    }

    /// What it is: `error`, `warning`, `hint` (from the lint) or `note`.
    fn kind(&self) -> &'static str {
        match (self.hint, self.severity) {
            (true, _) => "hint",
            (_, ERROR) => "error",
            (_, WARNING) => "warning",
            _ => "note",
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

/// A build running.
#[derive(Debug, Default)]
struct Running {
    /// Its main file, once it has started (or if the request knew it).
    main: Option<String>,
    /// The directory its records' paths are relative to.
    dir: String,
    /// What it said so far.
    build: Build,
    /// The edits of each document since it started, which move the
    /// lines of its records (the build reads the files as they were).
    moves: HashMap<String, Vec<Move>>,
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
    /// Builds running.
    running: BTreeMap<BuildId, Running>,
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
            Input::Started { id, main, dir } => {
                if let Some(r) = self.running.get_mut(&id) {
                    let main = uri::canonical(&main);
                    r.dir = dir.map_or_else(|| uri::dir(&main), |d| uri::canonical(&d));
                    r.main = Some(main);
                    r.moves.clear();
                }
                Vec::new()
            }
            Input::Records(id, records) => {
                let Some(r) = self.running.get_mut(&id) else {
                    return Vec::new();
                };
                let Some(main) = &r.main else {
                    return Vec::new();
                };
                for record in records {
                    if record.get("type").and_then(Value::as_str) == Some("symbols") {
                        r.build.index = Some(crate::index::Index::from_record(&record, &r.dir));
                        continue;
                    }
                    if record.get("type").and_then(Value::as_str) != Some("diagnostic") {
                        continue;
                    }
                    if let Some((file, mut d)) = Diag::from_record(&record) {
                        let file = file.map_or_else(|| main.clone(), |f| uri::resolve(&r.dir, &f));
                        for m in r.moves.get(&file).into_iter().flatten() {
                            d.line = moved(d.line, *m);
                        }
                        for f in &mut d.fixes {
                            if let Some((file, line, _)) = &mut f.place {
                                *file = uri::resolve(&r.dir, file);
                                for m in r.moves.get(file.as_str()).into_iter().flatten() {
                                    *line = moved(*line, *m);
                                }
                            }
                        }
                        r.build.diags.entry(file).or_default().push(d);
                    }
                }
                Vec::new()
            }
            Input::Finished(id) => {
                let Some(Running {
                    main: Some(main),
                    mut build,
                    ..
                }) = self.running.remove(&id)
                else {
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
            "textDocument/codeAction" => vec![response(&id, self.code_actions_json(&params))],
            "textDocument/hover" => vec![response(&id, self.hover_json(&params))],
            "textDocument/definition" => vec![response(&id, self.definition_json(&params))],
            "textDocument/references" => vec![response(&id, self.references_json(&params))],
            "textDocument/completion" => vec![response(&id, self.completion_json(&params))],
            "textDocument/documentSymbol" => {
                vec![response(&id, self.document_symbols_json(&params))]
            }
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

    /// A build the host started on its own (an editor that builds when
    /// typing pauses, or on a command) of main file `main` (a URI), whose
    /// records' paths are relative to `dir` (a URI ending with `/`; by
    /// default the main file's directory): its id, for the
    /// [`Input::Records`] and [`Input::Finished`] that follow, and the
    /// builds of the same document it replaces, to cancel
    /// ([`Output::Cancel`]). A build the server asked for is announced
    /// with [`Input::Started`] instead.
    pub fn start_build(&mut self, main: &str, dir: Option<&str>) -> (BuildId, Vec<Output>) {
        let main = uri::canonical(main);
        let mut out = Vec::new();
        let stale: Vec<BuildId> = self
            .running
            .iter()
            .filter(|(_, r)| r.main.is_none() || r.main.as_deref() == Some(main.as_str()))
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            self.running.remove(&id);
            out.push(Output::Cancel(id));
        }
        self.next_build += 1;
        let id = self.next_build;
        self.running.insert(
            id,
            Running {
                dir: dir.map_or_else(|| uri::dir(&main), uri::canonical),
                main: Some(main),
                ..Running::default()
            },
        );
        (id, out)
    }

    fn request_build(&mut self, uri: &str) -> Vec<Output> {
        let main = self.main_of(uri);
        let mut out = Vec::new();
        // A newer build of the same document replaces an older one.
        let stale: Vec<BuildId> = self
            .running
            .iter()
            .filter(|(_, r)| r.main.is_none() || r.main == main)
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            self.running.remove(&id);
            out.push(Output::Cancel(id));
        }
        self.next_build += 1;
        let id = self.next_build;
        self.running.insert(
            id,
            Running {
                main: main.clone(),
                ..Running::default()
            },
        );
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
                    let m = doc.edit(a, b, text, enc);
                    let running = self.running.values_mut().filter(|r| r.main.is_some());
                    let builds = self.builds.values_mut();
                    for r in running {
                        r.moves.entry(uri.to_owned()).or_default().push(m);
                        move_lines(&mut r.build, uri, m);
                    }
                    for build in builds {
                        move_lines(build, uri, m);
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
            // The verbatim environments the project's open files define.
            let verbatim: Vec<String> = self
                .docs
                .values()
                .filter(|d| {
                    d.text.contains("Verbatim")
                        || d.text.contains("listing")
                        || d.text.contains("lstnewenvironment")
                })
                .flat_map(|d| crate::lint::verbatim_environments(&d.text))
                .collect();
            // Whether the bibliography style changes the case of titles,
            // from the open files (a `.bib` file alone does not say).
            let case = if crate::lint::is_bib(name) {
                let texts: Vec<&str> = self
                    .docs
                    .iter()
                    .filter(|(u, _)| !crate::lint::is_bib(u))
                    .map(|(_, d)| d.text.as_str())
                    .collect();
                crate::lint::title_case(&texts)
            } else {
                crate::lint::TitleCase::Unknown
            };
            for h in crate::lint::project_hints(name, &doc.text, is_main, &verbatim, case) {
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

    /// The text of line `line` of `uri` (canonical), if the server has
    /// it: from the open document, else as a build's diagnostic of that
    /// line quoted it.
    fn line_text(&self, uri: &str, line: u32) -> Option<&str> {
        if let Some(doc) = self.docs.get(uri) {
            return Some(doc.line(line as usize));
        }
        self.builds
            .values()
            .flat_map(|b| b.diags.get(uri).into_iter().flatten())
            .find(|d| d.line == line && d.source.is_some())
            .and_then(|d| d.source.as_deref())
    }

    /// A position of `uri` (canonical) in characters, as an LSP position
    /// in the negotiated encoding. Without the line's text, characters
    /// (exact for ASCII).
    fn lsp_position(&self, uri: &str, p: Position) -> Value {
        let character = match self.line_text(uri, p.line) {
            Some(l) => self.encoding.units(l, p.character as usize),
            None => p.character,
        };
        json!({ "line": p.line, "character": character })
    }

    /// A range of `uri` (canonical) in characters, as an LSP range.
    pub(crate) fn lsp_range(&self, uri: &str, r: Range) -> Value {
        json!({ "start": self.lsp_position(uri, r.start), "end": self.lsp_position(uri, r.end) })
    }

    fn lsp_edit(&self, uri: &str, e: &TextEdit) -> Value {
        json!({ "range": self.lsp_range(uri, e.range), "newText": e.new_text })
    }

    /// `d` as a host sees it, in characters of its line now.
    fn diagnostic(&self, uri: &str, d: &Diag) -> Diagnostic {
        let line = self.current_line(uri, d).unwrap_or("");
        let n = line.chars().count();
        let (a, b) = match d.span {
            Some((a, b)) => (a.min(n), b.min(n)),
            // The whole line.
            None => (0, n),
        };
        let severity = match d.kind() {
            "hint" => Severity::Hint,
            "error" => Severity::Error,
            "warning" => Severity::Warning,
            _ => Severity::Note,
        };
        Diagnostic {
            range: Range::on_line(d.line, a, b),
            severity,
            origin: d.origin.clone(),
            message: d.message.clone(),
            notes: d.notes.clone(),
            help: d.help.clone(),
            fixes: self.fixes(uri, d),
            placed: d.placed,
            spanned: d.span.is_some(),
        }
    }

    /// A diagnostic's fixes, as changes of its line, if the line is still
    /// what the build saw; a fix of another line (in this document or
    /// another) applies while that line is what the build saw.
    fn fixes(&self, uri: &str, d: &Diag) -> Vec<Fix> {
        let here = self.current_line(uri, d).filter(|now| {
            d.source
                .as_deref()
                .is_none_or(|s| s.trim_end() == now.trim_end())
        });
        d.fixes
            .iter()
            .filter_map(|f| {
                let (target, line, now) = match &f.place {
                    Some((file, line, source)) => {
                        let now = self.line_text(file, *line).unwrap_or(source.as_str());
                        if now.trim_end() != source.trim_end() {
                            return None;
                        }
                        (Some(file.as_str()), *line, now)
                    }
                    None => (None, d.line, here?),
                };
                let n = now.chars().count();
                let title = match &f.title {
                    Some(t) => t.clone(),
                    None if f.replacement.is_empty() => "Remove it".to_owned(),
                    None => format!("Change to “{}”", f.replacement),
                };
                let range = match f.end_line {
                    // Several lines, from the start in this one.
                    Some(last) if f.place.is_none() => {
                        let m = self.line_text(uri, last)?.chars().count();
                        Range::new(
                            Position::new(line, f.start.min(n) as u32),
                            Position::new(last, f.end.min(m) as u32),
                        )
                    }
                    _ => Range::on_line(line, f.start.min(n), f.end.min(n)),
                };
                Some(Fix {
                    title,
                    edit: TextEdit::new(range, f.replacement.clone()),
                    uri: target.filter(|t| *t != uri).map(|t| self.client(t)),
                })
            })
            .collect()
    }

    /// What the server publishes for the document `uri`: the diagnostics
    /// of the last builds that read it, and for an open document the
    /// hints about its current text (instead of the build's). The lines
    /// follow the edits since the build. Positions count characters
    /// ([`crate::types`]).
    pub fn diagnostics(&self, uri: &str) -> Vec<Diagnostic> {
        self.diagnostics_of(&uri::canonical(uri))
    }

    fn diagnostics_of(&self, uri: &str) -> Vec<Diagnostic> {
        self.diags(uri)
            .iter()
            .map(|d| self.diagnostic(uri, d))
            .collect()
    }

    fn lsp_diagnostic(&self, uri: &str, d: &Diagnostic) -> Value {
        let mut message = d.message.clone();
        for n in &d.notes {
            message.push('\n');
            message.push_str(n);
        }
        for h in &d.help {
            message.push_str("\nhelp: ");
            message.push_str(h);
        }
        // The editor applies these in the document (fixes of another one
        // are in the code actions only).
        let fixes: Vec<Value> = d
            .fixes
            .iter()
            .filter(|f| f.uri.is_none())
            .map(|f| self.lsp_edit(uri, &f.edit))
            .collect();
        let (severity, kind) = match d.severity {
            Severity::Error => (ERROR, "error"),
            Severity::Warning => (WARNING, "warning"),
            Severity::Hint => (INFORMATION, "hint"),
            Severity::Note => (HINT, "note"),
        };
        let mut v = json!({
            "range": self.lsp_range(uri, d.range),
            "severity": severity,
            "source": "retex",
            "message": message,
            // The parts, for clients that show them apart (the browser
            // editor): the fixes are those of the quick fixes.
            "data": {
                "kind": kind,
                "message": d.message,
                "help": d.help,
                "notes": d.notes,
                "fixes": fixes,
                "placed": d.placed,
                // Whether the range is the text it is about, not its line.
                "spanned": d.spanned,
            },
        });
        if d.severity == Severity::Hint {
            v["code"] = json!("hint");
        }
        if let Some(o) = &d.origin {
            v["source"] = json!(format!("retex: {o}"));
        }
        v
    }

    fn publish(&mut self, uri: &str) -> Vec<Output> {
        let diags: Vec<Value> = self
            .diagnostics_of(uri)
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

    /// The fixes for the lines of `range` in the document `uri` (only the
    /// lines count): each fix of each diagnostic there, as a quick fix,
    /// then, if the document has hints with fixes, one action that
    /// applies the first fix of each hint (one per line).
    pub fn code_actions(&self, uri: &str, range: Range) -> Vec<CodeAction> {
        let uri = &uri::canonical(uri);
        let (from, to) = (range.start.line, range.end.line);
        let diags = self.diagnostics_of(uri);
        let mut actions = Vec::new();
        for d in diags
            .iter()
            .filter(|d| d.range.start.line >= from && d.range.start.line <= to)
        {
            for (k, f) in d.fixes.iter().enumerate() {
                let (edits, elsewhere) = match &f.uri {
                    None => (vec![f.edit.clone()], Vec::new()),
                    Some(other) => (Vec::new(), vec![(other.clone(), f.edit.clone())]),
                };
                actions.push(CodeAction {
                    title: f.title.clone(),
                    kind: CodeActionKind::QuickFix,
                    edits,
                    elsewhere,
                    diagnostic: Some(d.clone()),
                    preferred: k == 0,
                });
            }
        }
        // The first fix of each hint, one per line.
        let mut lines = BTreeSet::new();
        let mut edits = Vec::new();
        for d in diags.iter().filter(|d| d.severity == Severity::Hint) {
            // Not a fix of several lines (moving a package), which
            // could overlap others.
            if let Some(f) = d.fixes.first()
                && f.uri.is_none()
                && f.edit.range.start.line == f.edit.range.end.line
                && lines.insert(d.range.start.line)
            {
                edits.push(f.edit.clone());
            }
        }
        edits.sort_by_key(|e| e.range.start);
        if !edits.is_empty() {
            actions.push(CodeAction {
                title: "Fix all hints".to_owned(),
                kind: CodeActionKind::FixAll,
                edits,
                elsewhere: Vec::new(),
                diagnostic: None,
                preferred: false,
            });
        }
        actions
    }

    fn code_actions_json(&self, params: &Value) -> Value {
        let Some(raw) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
            return json!([]);
        };
        let uri = &uri::canonical(raw);
        let client = self.client(uri);
        let line = |p: &str| params.pointer(p).and_then(Value::as_u64).unwrap_or(0) as u32;
        let range = Range::new(
            Position::new(line("/range/start/line"), 0),
            Position::new(line("/range/end/line"), 0),
        );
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
        let actions = self
            .code_actions(raw, range)
            .into_iter()
            .filter_map(|a| {
                let edits: Vec<Value> = a.edits.iter().map(|e| self.lsp_edit(uri, e)).collect();
                let mut changes = serde_json::Map::new();
                if !edits.is_empty() {
                    changes.insert(client.clone(), Value::Array(edits));
                }
                for (other, e) in &a.elsewhere {
                    let canonical = uri::canonical(other);
                    let edit = self.lsp_edit(&canonical, e);
                    match changes.get_mut(other).and_then(Value::as_array_mut) {
                        Some(list) => list.push(edit),
                        None => {
                            changes.insert(other.clone(), Value::Array(vec![edit]));
                        }
                    }
                }
                let edit = json!({ "changes": changes });
                match a.kind {
                    CodeActionKind::QuickFix if wants("quickfix") => {
                        let diagnostics: Vec<Value> = a
                            .diagnostic
                            .iter()
                            .map(|d| self.lsp_diagnostic(uri, d))
                            .collect();
                        Some(json!({
                            "title": a.title,
                            "kind": "quickfix",
                            "diagnostics": diagnostics,
                            "isPreferred": a.preferred,
                            "edit": edit,
                        }))
                    }
                    CodeActionKind::FixAll if wants("source.fixAll") => Some(json!({
                        "title": a.title,
                        "kind": "source.fixAll",
                        "edit": edit,
                    })),
                    _ => None,
                }
            })
            .collect();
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
        built_with(TEXT, records)
    }

    /// A server with `main.tex` open with `text`, and its build's
    /// records given.
    fn built_with(text: &str, records: Vec<Value>) -> (Server, Vec<Output>) {
        let mut s = Server::new();
        let out = s.handle(msg(Some(1), "initialize", json!({ "capabilities": {} })));
        assert_eq!(
            messages(&out)[0]["result"]["capabilities"]["positionEncoding"],
            "utf-16"
        );
        let out = s.handle(msg(
            None,
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": MAIN, "version": 1, "text": text } }),
        ));
        let Some(Output::Build { id, main, .. }) = out.last().cloned() else {
            panic!("no build: {out:?}");
        };
        assert_eq!(main.as_deref(), Some(MAIN));
        s.handle(Input::Started {
            id,
            main: MAIN.into(),
            dir: None,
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
            "fixes": [{ "column": 1, "end_column": 9, "replacement": "\\textbf", "title": "Use \\textbf" }],
        })
    }

    #[test]
    fn a_build_the_host_started() {
        let mut s = Server::new();
        s.handle(Input::Message(
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {}}}),
        ));
        let (id, cancel) = s.start_build(MAIN, None);
        assert!(cancel.is_empty());
        s.handle(Input::Records(id, vec![undefined()]));
        let out = s.handle(Input::Finished(id));
        let published = out
            .iter()
            .filter_map(|o| match o {
                Output::Message(m) if m["method"] == "textDocument/publishDiagnostics" => Some(m),
                _ => None,
            })
            .find(|m| m["params"]["uri"] == MAIN)
            .expect("the build's diagnostics");
        let message = published["params"]["diagnostics"][0]["message"]
            .as_str()
            .unwrap();
        assert!(
            message.starts_with("undefined command \\textbff"),
            "{message}"
        );
        // A second build of the same document replaces the first.
        let (first, _) = s.start_build(MAIN, None);
        let (second, cancel) = s.start_build(MAIN, None);
        assert_ne!(first, second);
        assert_eq!(cancel, [Output::Cancel(first)]);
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
        // The title retex gave the fix.
        assert_eq!(actions[0]["title"], "Use \\textbf");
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
    fn edits_during_a_build() {
        let mut s = Server::new();
        s.handle(msg(Some(1), "initialize", json!({ "capabilities": {} })));
        let out = s.handle(msg(
            None,
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": MAIN, "version": 1, "text": TEXT } }),
        ));
        let Some(Output::Build { id, .. }) = out.last().cloned() else {
            panic!("no build: {out:?}");
        };
        s.handle(Input::Started {
            id,
            main: MAIN.into(),
            dir: None,
        });
        // Two lines inserted while the build runs, from the text it read.
        s.handle(msg(
            None,
            "textDocument/didChange",
            json!({ "textDocument": { "uri": MAIN, "version": 2 },
                    "contentChanges": [{ "range": { "start": { "line": 1, "character": 0 },
                                                   "end": { "line": 1, "character": 0 } },
                                         "text": "a\nb\n" }] }),
        ));
        s.handle(Input::Records(id, vec![undefined()]));
        let out = s.handle(Input::Finished(id));
        let d = published(&out, MAIN).unwrap();
        assert_eq!(d[0]["range"]["start"]["line"], 4);
        assert_eq!(d[0]["data"]["fixes"][0]["range"]["start"]["line"], 4);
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
    fn moving_hyperref_is_one_edit_of_several_lines() {
        let (mut s, _) = built(Vec::new());
        s.handle(msg(
            None,
            "textDocument/didChange",
            json!({ "textDocument": { "uri": MAIN, "version": 2 },
                    "contentChanges": [{ "text": "\\documentclass{article}\n\\usepackage{hyperref}\n\
                        \\usepackage{é}\n\\usepackage{b}\n\\begin{document}\n$$x$$\n\\end{document}\n" }] }),
        ));
        let a = s.code_actions(MAIN, Range::on_line(1, 0, 0));
        assert_eq!(a.len(), 2, "{a:?}");
        assert_eq!(a[0].title, "Load hyperref last");
        assert_eq!(
            a[0].edits,
            [TextEdit::new(
                Range::new(Position::new(1, 0), Position::new(3, 14)),
                "\\usepackage{é}\n\\usepackage{b}\n\\usepackage{hyperref}"
            )]
        );
        // Fixing all hints leaves it out (it may overlap the others).
        assert_eq!(a[1].title, "Fix all hints");
        assert_eq!(a[1].edits.len(), 1);
        assert_eq!(a[1].edits[0].range.start.line, 5);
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

    // The typed queries against the JSON handlers, on a document whose
    // lines have characters outside the BMP (two UTF-16 code units each)
    // before the places asked about, so that the characters of the typed
    // positions differ from the UTF-16 units of the JSON ones.

    /// Line 3: `𝔸` at character 0, `\textbff` at 2, `\textbf` at 14,
    /// `sec:a` at 30, `knuth84` at 43, `tex` (of `\tex`) at 53 to 56.
    const WIDE: &str = "\\documentclass{article}\n\\begin{document}\n\
                        \\section{Ünï 𝔸}\\label{sec:a}\n\
                        𝔸 \\textbff{x} \\textbf{y} \\ref{sec:a} \\cite{knuth84} \\tex\n\
                        $$x$$ 𝔸\n\\end{document}\n";

    fn symbols_record() -> Value {
        json!({
            "type": "symbols",
            "files": [{ "name": "/tex/latex.ltx", "package": "LaTeX kernel" }],
            "commands": [
                { "name": "textbf", "kind": "macro", "arguments": "m", "meaning": "\\bfseries #1", "file": 0, "line": 14217 },
                { "name": "textit", "kind": "macro", "arguments": "m", "meaning": "", "file": 0, "line": 14218 },
                { "name": "hbox", "kind": "primitive", "arguments": null, "meaning": "", "file": null, "line": null },
            ],
            "environments": [],
            "labels": [{ "name": "sec:a", "number": "1", "page": "1", "title": "Ünï" }],
            "citations": [{ "key": "knuth84", "label": "1" }],
            "bibliography": [{ "key": "knuth84", "type": "book", "title": "The TeXbook",
                               "author": "Knuth, Donald", "year": "1984", "file": "refs.bib", "line": 3 }],
            "places": [],
        })
    }

    /// The server of [`WIDE`], built, and what the build's end published.
    fn wide() -> (Server, Vec<Output>) {
        let line = WIDE.split('\n').nth(3).unwrap();
        built_with(
            WIDE,
            vec![
                symbols_record(),
                json!({
                    "type": "diagnostic", "severity": "error", "message": "undefined command \\textbff",
                    "file": "main.tex", "line": 4, "column": 3, "end_column": 11,
                    "source": line, "notes": [], "help": ["did you mean \\textbf?"],
                    "fixes": [{ "column": 3, "end_column": 11, "replacement": "\\textbf", "title": "Use \\textbf" }],
                }),
            ],
        )
    }

    /// The result of request `method` at `params`.
    fn request(s: &mut Server, method: &str, params: Value) -> Value {
        let out = s.handle(msg(Some(99), method, params));
        messages(&out)[0]["result"].clone()
    }

    /// The JSON request's position for the typed `pos` (UTF-16).
    fn at16(s: &Server, pos: Position) -> Value {
        let line = s.docs[MAIN].line(pos.line as usize);
        json!({ "textDocument": { "uri": MAIN },
                "position": { "line": pos.line,
                              "character": Encoding::Utf16.units(line, pos.character as usize) } })
    }

    /// A typed range of `main.tex` in UTF-16 units, as the JSON gives it.
    fn range16(s: &Server, r: Range) -> Value {
        let p = |p: Position| {
            let line = s.docs[MAIN].line(p.line as usize);
            json!({ "line": p.line, "character": Encoding::Utf16.units(line, p.character as usize) })
        };
        json!({ "start": p(r.start), "end": p(r.end) })
    }

    #[test]
    fn typed_completion() {
        let (mut s, _) = wide();
        // `\tex`, and `\ref{se` (the `c:a}` after the cursor).
        for pos in [Position::new(3, 56), Position::new(3, 32)] {
            let typed = s.completion(MAIN, pos);
            let params = at16(&s, pos);
            let json = request(&mut s, "textDocument/completion", params);
            let items = json["items"].as_array().unwrap();
            assert!(!typed.is_empty());
            assert_eq!(typed.len(), items.len());
            for (t, j) in typed.iter().zip(items) {
                assert_eq!(j["label"], t.label.as_str());
                assert_eq!(j["detail"], t.detail.as_str());
                assert_eq!(j["textEdit"]["newText"], t.insert_text.as_str());
                assert_eq!(j["textEdit"]["range"], range16(&s, t.range));
                assert_eq!(j["insertTextFormat"], if t.snippet { 2 } else { 1 });
                assert_eq!(
                    j["documentation"]["value"].as_str(),
                    t.documentation.as_deref()
                );
            }
        }
        let c = s.completion(MAIN, Position::new(3, 56));
        assert_eq!(c[0].label, "\\textbf");
        assert_eq!(c[0].kind, crate::types::CompletionKind::Macro);
        assert_eq!(c[0].range, Range::on_line(3, 53, 56));
        let c = s.completion(MAIN, Position::new(3, 32));
        assert_eq!(c[0].label, "sec:a");
        assert_eq!(c[0].range, Range::on_line(3, 30, 32));
    }

    #[test]
    fn typed_hover() {
        let (mut s, _) = wide();
        for pos in [
            Position::new(3, 16),
            Position::new(3, 31),
            Position::new(3, 45),
        ] {
            let typed = s.hover(MAIN, pos).expect("a hover");
            let params = at16(&s, pos);
            let json = request(&mut s, "textDocument/hover", params);
            assert_eq!(json["contents"]["value"], typed.markdown.as_str());
            assert_eq!(json["range"], range16(&s, typed.range.unwrap()));
        }
        let h = s.hover(MAIN, Position::new(3, 16)).unwrap();
        assert_eq!(h.range, Some(Range::on_line(3, 14, 21)));
        assert!(h.markdown.contains("LaTeX kernel"), "{}", h.markdown);
        // Nothing there.
        assert_eq!(s.hover(MAIN, Position::new(3, 0)), None);
        let params = at16(&s, Position::new(3, 0));
        assert_eq!(request(&mut s, "textDocument/hover", params), Value::Null);
    }

    #[test]
    fn typed_definition_and_references() {
        let (mut s, _) = wide();
        let locations = |s: &Server, l: &[crate::types::Location]| -> Value {
            l.iter()
                .map(|l| {
                    let range = if l.uri == MAIN {
                        range16(s, l.range)
                    } else {
                        json!({ "start": { "line": l.range.start.line, "character": l.range.start.character },
                                "end": { "line": l.range.end.line, "character": l.range.end.character } })
                    };
                    json!({ "uri": l.uri, "range": range })
                })
                .collect()
        };
        // \ref → \label, \textbf → the kernel, \cite → the .bib entry.
        for pos in [
            Position::new(3, 31),
            Position::new(3, 16),
            Position::new(3, 45),
        ] {
            let typed = s.definition(MAIN, pos);
            assert_eq!(typed.len(), 1);
            let params = at16(&s, pos);
            let json = request(&mut s, "textDocument/definition", params);
            assert_eq!(json, locations(&s, &typed));
        }
        let d = s.definition(MAIN, Position::new(3, 31));
        assert_eq!(d[0].range, Range::on_line(2, 22, 27));
        // The label's references, with it.
        let pos = Position::new(2, 23);
        let typed = s.references(MAIN, pos, true);
        assert_eq!(typed.len(), 2);
        let mut params = at16(&s, pos);
        params["context"] = json!({ "includeDeclaration": true });
        let json = request(&mut s, "textDocument/references", params);
        assert_eq!(json, locations(&s, &typed));
        assert_eq!(s.references(MAIN, pos, false).len(), 1);
    }

    #[test]
    fn typed_symbols() {
        let (mut s, _) = wide();
        let typed = s.symbols(MAIN);
        assert_eq!(typed.len(), 1);
        assert_eq!(typed[0].name, "Ünï 𝔸");
        assert_eq!(typed[0].selection_range, Range::on_line(2, 9, 14));
        let json = request(
            &mut s,
            "textDocument/documentSymbol",
            json!({ "textDocument": { "uri": MAIN } }),
        );
        assert_eq!(json[0]["name"], "Ünï 𝔸");
        assert_eq!(json[0]["detail"], typed[0].detail.as_str());
        assert_eq!(json[0]["range"], range16(&s, typed[0].range));
        assert_eq!(
            json[0]["selectionRange"],
            range16(&s, typed[0].selection_range)
        );
        assert_eq!(json[0]["selectionRange"]["end"]["character"], 15);
    }

    #[test]
    fn typed_diagnostics() {
        let (s, out) = wide();
        let typed = s.diagnostics(MAIN);
        let json = published(&out, MAIN).expect("main's diagnostics");
        assert_eq!(typed.len(), json.len());
        assert_eq!(typed.len(), 2, "{typed:?}");
        for (t, j) in typed.iter().zip(json) {
            assert_eq!(j["range"], range16(&s, t.range));
            assert_eq!(j["data"]["message"], t.message.as_str());
            assert_eq!(j["data"]["help"], json!(t.help));
            let fixes: Vec<Value> = t
                .fixes
                .iter()
                .map(|f| json!({ "range": range16(&s, f.edit.range), "newText": f.edit.new_text }))
                .collect();
            assert_eq!(j["data"]["fixes"], json!(fixes));
            let severity = match t.severity {
                Severity::Error => 1,
                Severity::Warning => 2,
                Severity::Hint => 3,
                Severity::Note => 4,
            };
            assert_eq!(j["severity"], severity);
        }
        let d = &typed[0];
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.range, Range::on_line(3, 2, 10));
        assert_eq!(d.fixes[0].title, "Use \\textbf");
        assert_eq!(typed[1].severity, Severity::Hint);
    }

    #[test]
    fn typed_code_actions() {
        let (mut s, _) = wide();
        let typed = s.code_actions(MAIN, Range::on_line(3, 0, 0));
        let json = request(
            &mut s,
            "textDocument/codeAction",
            json!({ "textDocument": { "uri": MAIN },
                    "range": { "start": { "line": 3, "character": 0 }, "end": { "line": 3, "character": 0 } },
                    "context": { "diagnostics": [] } }),
        );
        let json = json.as_array().unwrap();
        assert_eq!(typed.len(), json.len());
        assert_eq!(
            typed.iter().map(|a| a.kind).collect::<Vec<_>>(),
            [CodeActionKind::QuickFix, CodeActionKind::FixAll]
        );
        for (t, j) in typed.iter().zip(json) {
            assert_eq!(j["title"], t.title.as_str());
            let edits: Vec<Value> = t
                .edits
                .iter()
                .map(|e| json!({ "range": range16(&s, e.range), "newText": e.new_text }))
                .collect();
            assert_eq!(j["edit"]["changes"][MAIN], json!(edits));
        }
        assert_eq!(typed[0].title, "Use \\textbf");
        assert!(typed[0].preferred);
        assert_eq!(typed[1].title, "Fix all hints");
        // The fix of `$$`, on line 4 only.
        let a = s.code_actions(MAIN, Range::on_line(4, 0, 0));
        assert_eq!(a[0].kind, CodeActionKind::QuickFix);
        assert_eq!(
            a[0].diagnostic.as_ref().map(|d| d.severity),
            Some(Severity::Hint)
        );
    }

    /// The record of an undefined command in `file` whose package the
    /// build would add to the preamble of `main.tex` (after its line 1).
    fn missing_package(file: &str, line: u32, source: &str) -> Value {
        json!({
            "type": "diagnostic", "severity": "error", "message": "undefined command \\textcolor",
            "file": file, "line": line, "column": 1, "end_column": 11, "source": source,
            "notes": ["\\textcolor is defined by the xcolor package, which is not loaded"],
            "help": ["add \\usepackage{xcolor} to the preamble"],
            "fixes": [{ "column": 24, "end_column": 24, "replacement": "\n\\usepackage{xcolor}",
                        "title": "Add \\usepackage{xcolor}", "file": "main.tex", "line": 1,
                        "source": "\\documentclass{article}" }],
        })
    }

    #[test]
    fn a_package_added_to_the_preamble() {
        let text =
            "\\documentclass{article}\n\\begin{document}\n\\textcolor{red}{x}\n\\end{document}\n";
        let (mut s, out) = built_with(
            text,
            vec![
                missing_package("main.tex", 3, "\\textcolor{red}{x}"),
                missing_package("chapter.tex", 1, "\\textcolor{red}{y}"),
            ],
        );
        // In the same document: also in the data the browser editor
        // applies.
        let d = published(&out, MAIN).unwrap();
        assert_eq!(
            d[0]["data"]["fixes"],
            json!([{ "range": { "start": { "line": 0, "character": 23 },
                                "end": { "line": 0, "character": 23 } },
                     "newText": "\n\\usepackage{xcolor}" }])
        );
        let a = s.code_actions(MAIN, Range::on_line(2, 0, 0));
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].title, "Add \\usepackage{xcolor}");
        assert_eq!(a[0].edits[0].range, Range::on_line(0, 23, 23));
        // From a chapter: the edit is in the main file.
        let chapter = "file:///p/chapter.tex";
        let d = published(&out, chapter).unwrap();
        assert_eq!(d[0]["data"]["fixes"], json!([]));
        let a = s.code_actions(chapter, Range::on_line(0, 0, 0));
        assert!(a[0].edits.is_empty());
        assert_eq!(a[0].elsewhere[0].0, MAIN);
        let json = request(
            &mut s,
            "textDocument/codeAction",
            json!({ "textDocument": { "uri": chapter },
                    "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                    "context": { "diagnostics": [] } }),
        );
        assert_eq!(
            json[0]["edit"]["changes"][MAIN][0]["newText"],
            "\n\\usepackage{xcolor}"
        );
        assert!(json[0]["edit"]["changes"].get(chapter).is_none());
        // The preamble's line edited: no fix.
        s.handle(msg(
            None,
            "textDocument/didChange",
            json!({ "textDocument": { "uri": MAIN, "version": 2 },
                    "contentChanges": [{ "range": { "start": { "line": 0, "character": 15 },
                                                   "end": { "line": 0, "character": 22 } },
                                         "text": "report" }] }),
        ));
        assert!(s.code_actions(chapter, Range::on_line(0, 0, 0)).is_empty());
    }

    #[test]
    fn capitals_in_titles_follow_the_style() {
        let mut s = Server::new();
        s.handle(msg(Some(1), "initialize", json!({ "capabilities": {} })));
        let bib = "file:///p/refs.bib";
        let open = |s: &mut Server, uri: &str, text: &str| {
            s.handle(msg(
                None,
                "textDocument/didOpen",
                json!({ "textDocument": { "uri": uri, "version": 1, "text": text } }),
            ));
        };
        open(&mut s, bib, "@misc{a, title = {On DNA}, month = {May}}\n");
        let messages = |s: &Server| {
            s.diagnostics(bib)
                .into_iter()
                .map(|d| d.message)
                .collect::<Vec<_>>()
        };
        // The `.bib` file alone: the style is not known.
        assert_eq!(messages(&s), ["the month `{May}` as text"]);
        open(
            &mut s,
            MAIN,
            "\\documentclass{article}\n\\usepackage[\n  style=numeric\n]{biblatex}\n",
        );
        assert_eq!(messages(&s), ["the month `{May}` as text"]);
        open(
            &mut s,
            MAIN,
            "\\documentclass{article}\n\\bibliographystyle{plain}\n",
        );
        assert_eq!(
            messages(&s),
            [
                "the month `{May}` as text",
                "`DNA` in a title may be lowercased"
            ]
        );
        // The fix of the capitals: braces.
        let a = s.code_actions(bib, Range::on_line(0, 0, 0));
        assert!(
            a.iter().any(|a| a.edits[0].new_text == "{On {DNA}}"),
            "{a:?}"
        );
    }
}
