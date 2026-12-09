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
    /// As retex's settings say (`packages.download`, `RETEX_OFFLINE` in
    /// the host's environment). The worker has no terminal to ask on, so
    /// the default setting, `ask`, downloads without asking, as the
    /// program does without a terminal.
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
    /// A bundle of TeX Live packages (`RETEX_BUNDLE`): an archive
    /// `retex-NAME-YEAR.tar.xz` or its extracted tree, as
    /// [`Retex::bundle`](crate::Retex::bundle) takes it.
    pub bundle: Option<PathBuf>,
    /// Package downloads.
    pub downloads: Downloads,
    /// Confines the worker's processes to the projects, the TeX trees and
    /// the system's directories: Landlock on Linux, a Seatbelt profile on
    /// macOS, an AppContainer on Windows. [`Worker::spawn`] fails where
    /// it cannot be set up (Linux kernels without Landlock, other
    /// systems).
    pub sandbox: Option<Sandbox>,
    /// The time limit of a batch of fragments ([`Worker::fragments`]),
    /// [`DEFAULT_FRAGMENTS_TIMEOUT`] when not given; `Duration::MAX` for
    /// none.
    pub fragments_timeout: Option<std::time::Duration>,
}

/// The time limit of a batch of fragments when
/// [`WorkerConfig::fragments_timeout`] is not given: an interface that
/// shows fragments gets an error instead of waiting for a document that
/// does not end. The first batch of a preamble builds its snapshot (and
/// may build the format and download packages) within it too.
pub const DEFAULT_FRAGMENTS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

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
    /// The rules on files are; the network is restricted less than the
    /// rules say: not at all on Linux before 6.7, and on Windows, with
    /// downloads allowed, to the internet on any port.
    FilesOnly,
}

impl WorkerConfig {
    /// The default configuration.
    pub fn new() -> WorkerConfig {
        WorkerConfig::default()
    }
}

/// A build for a [`Worker`].
///
/// ```
/// use retex::{BuildRequest, Retex};
///
/// let request = BuildRequest {
///     options: Retex::new().synctex(true),
///     overlay: vec![("chapter1.tex".into(), "The text of the unsaved buffer.".into())],
///     ..BuildRequest::new("/home/me/thesis", "thesis.tex")
/// };
/// # let _ = request;
/// ```
#[derive(Clone, Debug)]
pub struct BuildRequest {
    /// The project's directory (absolute).
    pub dir: PathBuf,
    /// The main file, relative to `dir`.
    pub main: String,
    /// The options: those of [`Retex`] that a worker uses
    /// ([`synctex`](Retex::synctex), [`symbols`](Retex::symbols),
    /// [`identity`](Retex::identity),
    /// [`halt_on_error`](Retex::halt_on_error),
    /// [`draft_images`](Retex::draft_images), [`passes`](Retex::passes),
    /// [`shell_escape`](Retex::shell_escape), and the PDF/X options
    /// [`pdfx`](Retex::pdfx), [`bleed_mm`](Retex::bleed_mm),
    /// [`crop_marks`](Retex::crop_marks) and
    /// [`output_intent`](Retex::output_intent), and the search path
    /// [`texinputs`](Retex::texinputs), after the overlaid files), and its time limit
    /// [`timeout`](Retex::timeout), after which the worker cancels the
    /// build (and ends its process if it has not stopped 4 seconds
    /// later). The others
    /// (`accessible`, `working_dir`, `job_name`, `file`, `keep_files`,
    /// `on_progress`, `cancel_token`) are not passed on.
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
/// snapshot of each project between builds. Its builds run one at a
/// time; a new build cancels the one that runs. Dropping it ends the
/// process (it is killed if it has not ended 2 seconds after the
/// request). The guide's chapter [`worker`](crate::guide::worker)
/// describes it.
///
/// ```no_run
/// use retex::{BuildRequest, Worker, WorkerConfig};
///
/// let worker = Worker::spawn(WorkerConfig::new())?;
/// let outcome = worker.build(BuildRequest::new("/home/me/thesis", "thesis.tex"))?.wait();
/// let doc = outcome.result?;
/// println!("{} pages, {} errors", doc.pages(), doc.errors().count());
/// # Ok::<(), retex::Error>(())
/// ```
pub struct Worker {
    child: Child,
    shared: Arc<Shared>,
    confinement: Confinement,
    fragments_timeout: std::time::Duration,
}

impl Worker {
    /// Starts a worker process and waits until it is ready.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the program cannot be started (no `retex` on
    /// the `PATH`, say); [`Error::Internal`] when it does not answer
    /// within 30 seconds, or when its sandbox cannot be set up (the
    /// message says why).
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
        if let Some(b) = &config.bundle {
            cmd.env("RETEX_BUNDLE", b);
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
            fragments_timeout: config
                .fragments_timeout
                .unwrap_or(DEFAULT_FRAGMENTS_TIMEOUT),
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
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when `request.dir` cannot be made absolute,
    /// [`Error::Internal`] when the worker's process has ended. A request
    /// the worker refuses (a directory outside its sandbox, or one that
    /// does not exist) gives a handle whose outcome is
    /// [`Error::InvalidArgument`].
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
            "timeout_ms": request.options.time_limit().map(|t| t.as_millis() as u64),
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
    if let (Some(o), Some(p)) = (v.as_object_mut(), r.texinputs_option()) {
        o.insert("texinputs".to_owned(), p.into());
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
    shell: crate::ShellEscape,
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
        "shell": shell.name(),
        // For a worker of an earlier version, which reads only this.
        "shell_escape": shell == crate::ShellEscape::On,
    })
}

/// A build of a [`Worker`] ([`Worker::build`]) or in process
/// ([`Retex::spawn`]). It is `Send` and not `Sync`: waiting takes it,
/// and [`BuildHandle::canceller`] gives what other threads keep.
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
        let print_checks: Vec<crate::embed::PrintCheck> = self
            .records
            .iter()
            .filter(|v| v["type"] == "print_check")
            .filter_map(crate::embed::PrintCheck::from_record)
            .collect();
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
            pdfx_rules: self
                .records
                .iter()
                .find(|v| v["type"] == "pdfx")
                .map(crate::embed::PdfxRule::from_record)
                .unwrap_or_default(),
            checks: crate::embed::Check::from_records(
                self.records.iter(),
                &print_checks,
                &self.request.dir,
            ),
            print_checks,
        });
        let log = path("log")
            .and_then(|p| std::fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let timed_out = self.records.iter().any(|v| v["type"] == "timeout");
        if timed_out {
            diagnostics.push(crate::embed::Diagnostic::error(
                &crate::embed::timeout_message(self.request.options.time_limit()),
            ));
        }
        let cancelled = finished["status"] == "cancelled" || timed_out;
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
            timed_out,
        }
    }
}

/// An outcome without a document.
fn failed(message: &str) -> Outcome {
    Outcome {
        result: Err(Error::Internal(message.to_owned())),
        outputs: Arc::default(),
        cancelled: false,
        timed_out: false,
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

pub use retex_fragments::{Fragment, FragmentMode};

/// The result of one [`Fragment`]. Its dimensions are in TeX points
/// (1/72.27 inch); its page is the box, in PDF points (1/72 inch)
/// `width_pt * 72 / 72.27` wide, with the baseline `depth_pt` above the
/// bottom edge.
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
    /// have no page. A batch that runs longer than
    /// [`WorkerConfig::fragments_timeout`] (60 seconds by default) is
    /// cancelled and gives [`Error::Failed`], whose diagnostics end with
    /// an error that says so. The guide's chapter
    /// [`fragments`](crate::guide::fragments) shows how to place the
    /// pages on a baseline.
    ///
    /// ```no_run
    /// use retex::{Fragment, FragmentMode, Worker, WorkerConfig};
    ///
    /// let worker = Worker::spawn(WorkerConfig::new())?;
    /// let f = Fragment { id: 1, source: "e^{i\\pi}+1=0".into(), mode: FragmentMode::InlineMath };
    /// let (doc, typeset) = worker.fragments("/home/me/notes", "\\usepackage{amsmath}", &[f])?;
    /// if let Some(page) = typeset[0].page {
    ///     let svg = doc.page_to_svg(page)?;
    ///     println!("depth {} pt, {} bytes of SVG", typeset[0].depth_pt, svg.len());
    /// }
    /// # Ok::<(), retex::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the document cannot be written in `dir`, and
    /// the errors of [`Worker::build`] and of the build itself (a
    /// preamble that stops the build gives [`Error::Failed`]).
    pub fn fragments(
        &self,
        dir: impl AsRef<Path>,
        preamble: &str,
        fragments: &[Fragment],
    ) -> Result<(crate::embed::Document, Vec<Typeset>), Error> {
        let dir = std::path::absolute(dir.as_ref()).map_err(|e| Error::Io(e.to_string()))?;
        let batch = retex_fragments::Batch::new(preamble, fragments);
        let rel = format!(".retex/fragments/{}", batch.file_name());
        let path = dir.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::Io(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(&path, batch.text())
            .map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
        let outcome = self
            .build(BuildRequest {
                options: Retex::new().passes(1).timeout(self.fragments_timeout),
                ..BuildRequest::new(&dir, rel.clone())
            })?
            .wait();
        let doc = outcome.result?;
        let all = doc.diagnostics();
        let places: Vec<retex_fragments::DiagnosticRef<'_>> = all
            .iter()
            .map(|d| {
                retex_fragments::DiagnosticRef::new(
                    d.file.as_deref(),
                    d.line,
                    d.severity == crate::embed::Severity::Error,
                )
            })
            .collect();
        let out = batch
            .results(doc.log(), doc.pages(), &places)
            .into_iter()
            .map(|r| {
                let mut diagnostics: Vec<crate::embed::Diagnostic> = r
                    .refused
                    .map(crate::embed::Diagnostic::error)
                    .into_iter()
                    .collect();
                diagnostics.extend(r.diagnostics.iter().map(|f| {
                    let mut d = all[f.index].clone();
                    d.file = None;
                    d.line = Some(f.line);
                    d
                }));
                Typeset {
                    id: r.id,
                    page: r.page,
                    width_pt: r.width_pt,
                    height_pt: r.height_pt,
                    depth_pt: r.depth_pt,
                    diagnostics,
                }
            })
            .collect();
        Ok((doc, out))
    }
}
