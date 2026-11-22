//! The Rust side of the worker process (`retex worker`, `worker.rs`):
//! [`Worker`] starts it and sends it builds; each [`BuildHandle`] gives
//! the build's progress, cancels it, and waits for its [`Outcome`].

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::embed::{Error, Identity, Outcome, Outputs, Progress, Retex};

/// Whether a worker downloads the TeX Live packages its documents lack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Downloads {
    /// As retex's settings say (`packages.download`); without a terminal
    /// to ask on, a setting of `ask` does not download.
    #[default]
    Settings,
    /// Downloads what is missing.
    Always,
    /// Never downloads (`--offline`).
    Never,
}

/// How to start a [`Worker`].
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct WorkerConfig {
    /// The program to run: `retex` on the `PATH` by default. A program
    /// that embeds retex can run itself, if it calls
    /// [`worker_entry`](crate::worker_entry) first in `main`.
    pub program: Option<PathBuf>,
    /// retex's cache folder (`RETEX_CACHE`), instead of the user's.
    pub cache_dir: Option<PathBuf>,
    /// The TeX Live year (`RETEX_TL`), instead of retex's choice.
    pub texlive_year: Option<u16>,
    /// Package downloads.
    pub downloads: Downloads,
    /// Confines the worker's processes to the projects, the TeX trees and
    /// the system's directories (Linux only: [`Worker::spawn`] fails
    /// elsewhere, and on kernels without Landlock).
    pub sandbox: Option<Sandbox>,
}

/// The confinement of a [`Worker`]: the directories its builds may read
/// and write. Builds of projects outside them are refused, and the
/// shell escape is off.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct Sandbox {
    /// The projects: read and written (their build files are in them).
    pub projects: Vec<PathBuf>,
    /// Further directories read only (fonts or TeX trees in unusual
    /// places).
    pub read: Vec<PathBuf>,
}

impl Sandbox {
    /// A sandbox for the projects `projects`.
    pub fn new(projects: impl IntoIterator<Item = impl Into<PathBuf>>) -> Sandbox {
        Sandbox {
            projects: projects.into_iter().map(Into::into).collect(),
            read: Vec::new(),
        }
    }
}

/// How a [`Worker`] is confined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Confinement {
    /// Not confined.
    None,
    /// Every rule of its [`Sandbox`] is enforced.
    Full,
    /// The rules on files are; those on the network need a newer kernel
    /// (Linux 6.7).
    FilesOnly,
}

impl WorkerConfig {
    /// The default configuration.
    pub fn new() -> WorkerConfig {
        WorkerConfig::default()
    }
}

/// A build for a [`Worker`].
#[derive(Clone, Debug)]
pub struct BuildRequest {
    /// The project's directory (absolute).
    pub dir: PathBuf,
    /// The main file, relative to `dir`.
    pub main: String,
    /// The options: those of [`Retex`] that a worker uses (`synctex`,
    /// `symbols`, `identity`, `halt_on_error`, `draft_images`, `passes`,
    /// `shell_escape`).
    pub options: Retex,
    /// Files of the project replaced by text the host holds (unsaved
    /// buffers), by name relative to `dir`.
    pub overlay: Vec<(String, String)>,
}

impl BuildRequest {
    /// A build of `main` (relative to `dir`) with the default options.
    pub fn new(dir: impl Into<PathBuf>, main: impl Into<String>) -> BuildRequest {
        BuildRequest {
            dir: dir.into(),
            main: main.into(),
            options: Retex::new(),
            overlay: Vec::new(),
        }
    }
}

/// The records of one build, sent by the reader thread.
type Records = Sender<serde_json::Value>;

/// What the worker and the reader thread share.
struct Shared {
    stdin: Mutex<ChildStdin>,
    builds: Mutex<HashMap<u64, Records>>,
    next: Mutex<u64>,
}

/// A worker process: builds documents on request, keeping the preamble
/// snapshot of each project between builds (see `docs/design/
/// embedding.md`, phase 2). Its builds run one at a time; a new build
/// cancels the one that runs. Dropping it ends the process.
pub struct Worker {
    child: Child,
    shared: Arc<Shared>,
    confinement: Confinement,
}

impl Worker {
    /// Starts a worker process.
    pub fn spawn(config: WorkerConfig) -> Result<Worker, Error> {
        let program = config
            .program
            .clone()
            .unwrap_or_else(|| PathBuf::from("retex"));
        let mut cmd = Command::new(&program);
        cmd.arg("worker")
            .env(crate::worker::CHILD_VAR, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(d) = &config.cache_dir {
            cmd.env("RETEX_CACHE", d);
        }
        if let Some(y) = config.texlive_year {
            cmd.env("RETEX_TL", y.to_string());
        }
        if let Some(sb) = &config.sandbox {
            let abs = |v: &[PathBuf]| -> Result<Vec<String>, Error> {
                v.iter()
                    .map(|d| {
                        std::path::absolute(d)
                            .map(|d| d.to_string_lossy().into_owned())
                            .map_err(|e| Error::Io(e.to_string()))
                    })
                    .collect()
            };
            let rules = serde_json::json!({
                "write": abs(&sb.projects)?,
                "read": abs(&sb.read)?,
                "network": config.downloads != Downloads::Never,
            });
            cmd.env(crate::sandbox::VAR, rules.to_string());
        }
        match config.downloads {
            Downloads::Settings => {}
            Downloads::Always => {
                cmd.env("RETEX_DOWNLOAD_ANSWER", "yes");
            }
            Downloads::Never => {
                cmd.env("RETEX_OFFLINE", "1");
            }
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| Error::Io(format!("{}: {e}", program.display())))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Error::Internal("no stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::Internal("no stdout".into()))?;
        let shared = Arc::new(Shared {
            stdin: Mutex::new(stdin),
            builds: Mutex::new(HashMap::new()),
            next: Mutex::new(1),
        });
        let s = shared.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("retex-worker".into())
            .spawn(move || {
                for line in std::io::BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                        continue;
                    };
                    if v["type"] == "ready" {
                        let _ = ready_tx.send(v);
                        continue;
                    }
                    let Some(id) = v["id"].as_u64() else {
                        continue;
                    };
                    let last = v["type"] == "done";
                    if let Ok(mut builds) = s.builds.lock() {
                        if let Some(tx) = builds.get(&id) {
                            let _ = tx.send(v);
                        }
                        if last {
                            builds.remove(&id);
                        }
                    }
                }
                // The process ended: the builds waiting end too.
                if let Ok(mut builds) = s.builds.lock() {
                    builds.clear();
                }
            })
            .map_err(|e| Error::Internal(e.to_string()))?;
        let mut worker = Worker {
            child,
            shared,
            confinement: Confinement::None,
        };
        let ready = ready_rx
            .recv_timeout(std::time::Duration::from_secs(30))
            .map_err(|_| Error::Internal("the worker process did not start".into()))?;
        if let Some(e) = ready["error"].as_str() {
            return Err(Error::Internal(format!("the worker's sandbox: {e}")));
        }
        worker.confinement = match ready["sandbox"].as_str() {
            Some("full") => Confinement::Full,
            Some(_) => Confinement::FilesOnly,
            None => Confinement::None,
        };
        Ok(worker)
    }

    /// How the worker is confined (see [`WorkerConfig::sandbox`]).
    pub fn confinement(&self) -> Confinement {
        self.confinement
    }

    /// Starts build `request` and returns at once. A build that runs is
    /// cancelled first.
    pub fn build(&self, request: BuildRequest) -> Result<BuildHandle, Error> {
        let dir = std::path::absolute(&request.dir).map_err(|e| Error::Io(e.to_string()))?;
        let id = {
            let mut n = self.shared.next.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            *n
        };
        let (tx, rx) = mpsc::channel();
        self.shared
            .builds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, tx);
        let files: serde_json::Map<String, serde_json::Value> = request
            .overlay
            .iter()
            .map(|(n, t)| (n.clone(), serde_json::Value::String(t.clone())))
            .collect();
        let line = serde_json::json!({
            "type": "build",
            "id": id,
            "dir": dir.to_string_lossy(),
            "main": request.main,
            "options": options_json(&request.options),
            "files": files,
        });
        self.send(&line)?;
        Ok(BuildHandle {
            inner: Inner::Worker(Box::new(WorkerBuild {
                id,
                rx,
                shared: self.shared.clone(),
                progress: crate::embed::ProgressState::new(
                    dir.join(".retex")
                        .join(format!("worker-{}", crate::worker::job_of(&request.main))),
                ),
                records: Vec::new(),
                request: BuildRequest { dir, ..request },
            })),
        })
    }

    fn send(&self, v: &serde_json::Value) -> Result<(), Error> {
        send(&self.shared, v)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.send(&serde_json::json!({"type": "shutdown"}));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn send(shared: &Shared, v: &serde_json::Value) -> Result<(), Error> {
    let mut stdin = shared.stdin.lock().unwrap_or_else(|e| e.into_inner());
    writeln!(stdin, "{v}")
        .and_then(|()| stdin.flush())
        .map_err(|e| Error::Internal(format!("the worker process: {e}")))
}

/// The options of a worker build, from those of `r`.
fn options_json(r: &Retex) -> serde_json::Value {
    let (synctex, symbols, identity, halt, draft, passes, shell) = r.worker_options();
    let mut v = options_core(synctex, symbols, identity, halt, draft, passes, shell);
    if let (Some(o), serde_json::Value::Object(p)) = (v.as_object_mut(), r.pdfx_options()) {
        o.extend(p);
    }
    v
}

fn options_core(
    synctex: bool,
    symbols: bool,
    identity: Identity,
    halt: bool,
    draft: bool,
    passes: Option<u32>,
    shell: bool,
) -> serde_json::Value {
    serde_json::json!({
        "identity": match identity {
            Identity::LuaLatex => "lualatex",
            Identity::PdfLatex => "pdflatex",
            Identity::Auto => "auto",
        },
        "synctex": synctex,
        "symbols": symbols,
        "halt_on_error": halt,
        "draft_images": draft,
        "passes": passes,
        "shell_escape": shell,
    })
}

/// A build of a [`Worker`].
pub struct BuildHandle {
    inner: Inner,
}

/// Where a build runs.
enum Inner {
    Worker(Box<WorkerBuild>),
    Local(LocalBuild),
}

/// A build in process ([`Retex::spawn`]): its thread, its progress and
/// its cancel token.
struct LocalBuild {
    events: Receiver<Event>,
    cancel: crate::embed::CancelToken,
}

/// What a build in process sends to its handle.
enum Event {
    Progress(Progress),
    /// The end: the build's outcome (the progress callback may outlive
    /// the build, so the channel's end is not the build's).
    Done(Box<Outcome>),
}

/// A build of a worker process.
struct WorkerBuild {
    id: u64,
    rx: Receiver<serde_json::Value>,
    shared: Arc<Shared>,
    progress: crate::embed::ProgressState,
    /// The records received so far.
    records: Vec<serde_json::Value>,
    request: BuildRequest,
}

impl BuildHandle {
    /// A build of `options` in process, on a thread of its own:
    /// `run` builds with the options it is given.
    pub(crate) fn local(
        options: Retex,
        run: impl FnOnce(Retex) -> Outcome + Send + 'static,
    ) -> BuildHandle {
        let (tx, rx) = mpsc::channel();
        let cancel = crate::embed::CancelToken::new();
        let progress = tx.clone();
        let options = options.cancel_token(cancel.clone()).on_progress(move |p| {
            let _ = progress.send(Event::Progress(p));
        });
        std::thread::spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(options)))
                .unwrap_or_else(|_| failed("the build's thread panicked"));
            let _ = tx.send(Event::Done(Box::new(outcome)));
        });
        BuildHandle {
            inner: Inner::Local(LocalBuild { events: rx, cancel }),
        }
    }

    /// Cancels the build: it stops at once (or within a few seconds for a
    /// long computation in Lua), and its outcome is cancelled.
    pub fn cancel(&self) {
        self.canceller().cancel();
    }

    /// A handle that cancels the build from another thread, while this one
    /// waits for it ([`BuildHandle::wait_with_progress`] takes the build
    /// handle): an interface's Stop. It can be cloned and sent; cancelling
    /// a build that has ended does nothing.
    pub fn canceller(&self) -> BuildCanceller {
        BuildCanceller {
            inner: match &self.inner {
                Inner::Worker(w) => CancelInner::Worker(w.shared.clone(), w.id),
                Inner::Local(l) => CancelInner::Local(l.cancel.clone()),
            },
        }
    }

    /// Waits for the build's end, calling `progress` as it goes on (on
    /// the thread that waits).
    pub fn wait_with_progress(self, mut progress: impl FnMut(Progress)) -> Outcome {
        match self.inner {
            Inner::Worker(w) => w.wait_with_progress(progress),
            Inner::Local(l) => loop {
                match l.events.recv() {
                    Ok(Event::Progress(p)) => progress(p),
                    Ok(Event::Done(outcome)) => return *outcome,
                    Err(_) => return failed("the build's thread ended"),
                }
            },
        }
    }

    /// Waits for the build's end.
    pub fn wait(self) -> Outcome {
        self.wait_with_progress(|_| {})
    }
}

/// Cancels a build from any thread ([`BuildHandle::canceller`]).
#[derive(Clone)]
pub struct BuildCanceller {
    inner: CancelInner,
}

#[derive(Clone)]
enum CancelInner {
    Worker(Arc<Shared>, u64),
    Local(crate::embed::CancelToken),
}

impl BuildCanceller {
    /// Cancels the build, as [`BuildHandle::cancel`] does.
    pub fn cancel(&self) {
        match &self.inner {
            CancelInner::Worker(shared, id) => {
                let _ = send(shared, &serde_json::json!({"type": "cancel", "id": id}));
            }
            CancelInner::Local(token) => token.cancel(),
        }
    }
}

impl std::fmt::Debug for BuildCanceller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BuildCanceller")
    }
}

impl WorkerBuild {
    fn wait_with_progress(mut self, mut progress: impl FnMut(Progress)) -> Outcome {
        loop {
            let Ok(v) = self.rx.recv() else {
                return failed("the worker process ended");
            };
            if v["type"] == "progress" || v["type"] == "draft" {
                for p in self.progress.progress(&v.to_string()) {
                    progress(p);
                }
            }
            let last = v["type"] == "done";
            self.records.push(v);
            if last {
                return self.outcome();
            }
        }
    }

    /// The outcome, from the records of the build.
    fn outcome(&self) -> Outcome {
        let mut diagnostics = Vec::new();
        let mut finished = serde_json::Value::Null;
        let mut outputs_rec = serde_json::Value::Null;
        let mut symbols = None;
        let mut refused = None;
        for v in &self.records {
            match v["type"].as_str() {
                Some("diagnostic") => {
                    let mut d = crate::embed::diagnostic(v);
                    if let Some(f) = &d.file
                        && let Ok(rel) = Path::new(f).strip_prefix(&self.request.dir)
                    {
                        d.file = Some(rel.to_string_lossy().into_owned());
                    }
                    if let Some(f) = &d.file {
                        d.file = Some(overlay_name(f));
                    }
                    diagnostics.push(d);
                }
                Some("finished") => finished = v.clone(),
                Some("outputs") => outputs_rec = v.clone(),
                Some("symbols") => symbols = Some(v.clone()),
                Some("error") => refused = v["message"].as_str().map(str::to_owned),
                _ => {}
            }
        }
        let path = |k: &str| outputs_rec[k].as_str().map(PathBuf::from);
        let dir = path("dir").unwrap_or_default();
        let outputs = Arc::new(Outputs {
            synctex: path("synctex").and_then(|p| std::fs::read(p).ok()),
            symbols,
            written: outputs_rec["written"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|n| {
                            let n = n.as_str()?;
                            Some((n.to_owned(), std::fs::read(dir.join(n)).ok()?))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            pdfx: finished["also_output"]
                .as_str()
                .and_then(|n| std::fs::read(dir.join(n)).ok()),
            print_checks: self
                .records
                .iter()
                .filter(|v| v["type"] == "print_check")
                .filter_map(crate::embed::PrintCheck::from_record)
                .collect(),
            pdfx_rules: self
                .records
                .iter()
                .find(|v| v["type"] == "pdfx")
                .map(crate::embed::PdfxRule::from_record)
                .unwrap_or_default(),
        });
        let log = path("log")
            .and_then(|p| std::fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let cancelled = finished["status"] == "cancelled";
        let pdf = path("pdf").and_then(|p| std::fs::read(p).ok());
        let result = match pdf {
            Some(pdf) => Ok(crate::embed::Document::from_worker(
                pdf,
                &finished,
                log,
                diagnostics,
                outputs.clone(),
                self.request.options.clone(),
                self.request.dir.join(&self.request.main),
            )),
            // A request the worker did not run (a project outside its
            // sandbox, a `dir` that does not exist).
            None if finished.is_null() && refused.is_some() => {
                Err(Error::InvalidArgument(refused.unwrap_or_default()))
            }
            None => Err(Error::Failed { diagnostics, log }),
        };
        Outcome {
            result,
            outputs,
            cancelled,
        }
    }
}

/// An outcome without a document.
fn failed(message: &str) -> Outcome {
    Outcome {
        result: Err(Error::Internal(message.to_owned())),
        outputs: Arc::default(),
        cancelled: false,
    }
}

/// The name of a file of the worker's overlay as the document names it:
/// `.retex/overlay/<job>/ch1.tex` is `ch1.tex`.
pub(crate) fn overlay_name(name: &str) -> String {
    let n = name.strip_prefix("./").unwrap_or(name);
    let rest = n.strip_prefix(".retex/overlay/").or_else(|| {
        n.find("/.retex/overlay/")
            .map(|i| &n[i + "/.retex/overlay/".len()..])
    });
    if let Some((_, file)) = rest.and_then(|r| r.split_once('/')) {
        return file.to_owned();
    }
    n.to_owned()
}

/// How a [`Fragment`] is typeset.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum FragmentMode {
    /// Math in text style (`$...$`).
    InlineMath,
    /// Math in display style (`$\displaystyle ...$`): one formula, or
    /// several lines with amsmath's `aligned` or `gathered`.
    DisplayMath,
    /// Text in a paragraph `width_pt` wide (a `minipage`).
    Text {
        /// The width of the paragraph, in TeX points.
        width_pt: f32,
    },
}

/// A piece of TeX source typeset on a page of its own by
/// [`Worker::fragments`].
#[derive(Clone, Debug)]
pub struct Fragment {
    /// The host's number for the fragment, returned in [`Typeset::id`].
    pub id: u64,
    /// The source: the math without its delimiters, or the text.
    pub source: String,
    /// How it is typeset.
    pub mode: FragmentMode,
}

/// The result of one [`Fragment`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Typeset {
    /// The fragment's [`Fragment::id`].
    pub id: u64,
    /// The fragment's page in the document, from 0; `None` when it has
    /// errors (a page may still be there) or was not typeset.
    pub page: Option<u32>,
    /// The width of its box, in TeX points (the page's width).
    pub width_pt: f32,
    /// The height of its box above the baseline.
    pub height_pt: f32,
    /// The depth of its box below the baseline (the page's height is
    /// height plus depth).
    pub depth_pt: f32,
    /// Its diagnostics, with lines counted from the fragment's first line
    /// and no file name.
    pub diagnostics: Vec<crate::embed::Diagnostic>,
}

/// The marker of the metrics lines in the log.
const METRICS: &str = "retex-fragment:";

impl Worker {
    /// Typesets `fragments` after `preamble` (the part of a document
    /// before `\begin{document}`; `\documentclass{article}` when it has
    /// none), each on a page of its own as tight as its box, with the
    /// `preview` package. The generated document and its build files are
    /// in `dir/.retex/fragments/`; `dir` is the current directory of the
    /// build, where the preamble's own files are found. The worker keeps
    /// the snapshot of the preamble, so that a later call with the same
    /// preamble runs only the fragments. A build that runs is cancelled
    /// first, as by [`Worker::build`].
    ///
    /// An error in a fragment is in its [`Typeset::diagnostics`] and does
    /// not change the other fragments, except an error that ends the
    /// build (`\end{document}` in a fragment, say): the fragments after it
    /// have no page.
    pub fn fragments(
        &self,
        dir: impl AsRef<Path>,
        preamble: &str,
        fragments: &[Fragment],
    ) -> Result<(crate::embed::Document, Vec<Typeset>), Error> {
        let dir = std::path::absolute(dir.as_ref()).map_err(|e| Error::Io(e.to_string()))?;
        let (source, ranges, refused) = fragments_source(preamble, fragments);
        let name = format!("{:016x}", fnv(preamble.as_bytes()));
        let rel = format!(".retex/fragments/{name}.tex");
        let path = dir.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::Io(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(&path, &source)
            .map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
        let outcome = self
            .build(BuildRequest {
                options: Retex::new().passes(1),
                ..BuildRequest::new(&dir, rel.clone())
            })?
            .wait();
        let doc = outcome.result?;
        let metrics = fragment_metrics(doc.log());
        let mut out = Vec::new();
        for (i, f) in fragments.iter().enumerate() {
            let (first, last) = ranges[i];
            let mut diagnostics: Vec<crate::embed::Diagnostic> = doc
                .diagnostics()
                .iter()
                .filter(|d| {
                    d.file
                        .as_deref()
                        .is_some_and(|n| n.ends_with(&format!("{name}.tex")))
                        && d.line.is_some_and(|l| l >= first && l <= last)
                })
                .cloned()
                .map(|mut d| {
                    d.file = None;
                    d.line = d.line.map(|l| l - first + 1);
                    d
                })
                .collect();
            if let Some(message) = &refused[i] {
                diagnostics.insert(0, crate::embed::Diagnostic::error(message));
            }
            let m = metrics.get(i).copied();
            let failed = diagnostics
                .iter()
                .any(|d| d.severity == crate::embed::Severity::Error);
            let pt = |sp: i64| sp as f32 / 65536.0;
            let (h, d, w) = m.unwrap_or((0, 0, 0));
            out.push(Typeset {
                id: f.id,
                page: (m.is_some() && !failed && (i as u32) < doc.pages()).then_some(i as u32),
                width_pt: pt(w),
                height_pt: pt(h),
                depth_pt: pt(d),
                diagnostics,
            });
        }
        Ok((doc, out))
    }
}

/// The generated document of `fragments` after `preamble`: its text, the
/// lines of each fragment's source (from 1), and the message of each
/// fragment left out (unbalanced braces).
fn fragments_source(
    preamble: &str,
    fragments: &[Fragment],
) -> (String, Vec<(u32, u32)>, Vec<Option<String>>) {
    let mut s = String::new();
    if !preamble.contains("\\documentclass") {
        s.push_str("\\documentclass{article}\n");
    }
    s.push_str(preamble.trim_end());
    s.push_str(
        "\n\\usepackage[active,tightpage]{preview}\n\\setlength\\PreviewBorder{0pt}\n\
         \\begin{document}\n",
    );
    let mut ranges = Vec::new();
    let mut refused = Vec::new();
    for (i, f) in fragments.iter().enumerate() {
        let (open, close) = match f.mode {
            FragmentMode::InlineMath => ("\\setbox0=\\hbox{$".to_owned(), "$}".to_owned()),
            FragmentMode::DisplayMath => (
                "\\setbox0=\\hbox{$\\displaystyle".to_owned(),
                "$}".to_owned(),
            ),
            FragmentMode::Text { width_pt } => (
                format!("\\setbox0=\\hbox{{\\begin{{minipage}}{{{width_pt}pt}}"),
                "\\end{minipage}}".to_owned(),
            ),
        };
        let balanced = braces_balanced(&f.source);
        refused
            .push((!balanced).then(|| "unbalanced braces in the fragment: not typeset".to_owned()));
        let source = if balanced { f.source.as_str() } else { "" };
        s.push_str(&open);
        s.push('\n');
        let first = s.lines().count() as u32 + 1;
        s.push_str(source.trim_end_matches('\n'));
        s.push('\n');
        let last = (s.lines().count() as u32).max(first);
        ranges.push((first, last));
        s.push_str(&close);
        s.push_str(&format!(
            "\n\\immediate\\write-1{{{METRICS}{i}:\\number\\ht0:\\number\\dp0:\\number\\wd0}}%\n\
             \\begin{{preview}}\\box0\\end{{preview}}\n"
        ));
    }
    s.push_str("\\end{document}\n");
    (s, ranges, refused)
}

/// Whether the braces of `source` are balanced, outside comments and
/// without `\{` and `\}`.
fn braces_balanced(source: &str) -> bool {
    let mut depth: i64 = 0;
    for line in source.lines() {
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '%' => break,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    depth == 0
}

/// The height, depth and width (in sp) of each fragment, by index, from
/// the metrics lines of `log`.
fn fragment_metrics(log: &str) -> Vec<(i64, i64, i64)> {
    let mut out: Vec<(usize, (i64, i64, i64))> = log
        .lines()
        .filter_map(|l| {
            let rest = l.strip_prefix(METRICS)?;
            let mut it = rest.split(':').map(|v| v.trim().parse::<i64>().ok());
            let i = it.next()?? as usize;
            Some((i, (it.next()??, it.next()??, it.next()??)))
        })
        .collect();
    out.sort_by_key(|(i, _)| *i);
    let mut v = Vec::new();
    for (i, m) in out {
        if i == v.len() {
            v.push(m);
        }
    }
    v
}

/// FNV-1a, for the name of a preamble's document.
fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braces() {
        assert!(braces_balanced("\\frac{a}{b} \\{ % }"));
        assert!(!braces_balanced("\\frac{a}{b"));
        assert!(!braces_balanced("}{"));
    }

    #[test]
    fn metrics_and_lines() {
        let log = "x\nretex-fragment:0:10:2:30\nretex-fragment:1:5:0:7\n";
        assert_eq!(fragment_metrics(log), [(10, 2, 30), (5, 0, 7)]);
        let f = |s: &str| Fragment {
            id: 1,
            source: s.to_owned(),
            mode: FragmentMode::InlineMath,
        };
        let (src, ranges, refused) =
            fragments_source("\\usepackage{amsmath}", &[f("a\nb"), f("{")]);
        let lines: Vec<&str> = src.lines().collect();
        assert_eq!(lines[ranges[0].0 as usize - 1], "a");
        assert_eq!(lines[ranges[0].1 as usize - 1], "b");
        assert!(refused[1].is_some());
        assert!(src.starts_with("\\documentclass{article}\n"));
    }
}
