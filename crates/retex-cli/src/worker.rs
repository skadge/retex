//! `retex worker`: a long-lived process that builds documents on request,
//! for editors and other hosts (`docs/design/embedding.md`, phase 2; the
//! Rust client is [`crate::Worker`]).
//!
//! Requests come on stdin, one JSON object per line; records go to
//! stdout, one per line, each with the `id` of its request:
//!
//! * `{"type":"build","id":7,"dir":"/abs/project","main":"paper.tex",
//!   "options":{...},"files":{"ch1.tex":"text"}}` builds `main` in `dir`.
//!   `options` are those of [`crate::Retex`]: `identity` (`auto`,
//!   `lualatex`, `pdflatex`), `synctex`, `symbols`, `halt_on_error`,
//!   `draft_images`, `passes`, `shell_escape`, `texinputs` (TeX's search
//!   path, as `TEXINPUTS` in kpathsea's syntax). `files` overlays files of
//!   the project with text held by the host (unsaved buffers), by name
//!   relative to `dir`. The records of the build are those of
//!   `--message-format=json` (`progress`, `diagnostic`, `symbols`,
//!   `finished`), then `outputs` (`dir`, the build directory; `pdf`,
//!   `synctex` and `log`, paths or `null`; `written`, the other files the
//!   build wrote, by name relative to the build directory) and `done`
//!   (`status`: `ok`, `errors`, `failed`, `cancelled`).
//! * `{"type":"cancel","id":7}` cancels build 7.
//! * `{"type":"shutdown"}` ends the worker at once. At the end of
//!   stdin, it ends after the build that runs and the one waiting.
//!
//! A build request while a build runs cancels that build first: the
//! editor's case, where each change starts a new build.
//!
//! The worker runs one child process per project, main file and options
//! (the last three used): `retex --serve` (see `serve.rs`), which keeps the preamble snapshot and the
//! page checkpoints of `--watch` between builds, so that a build after a
//! change in the body runs only what changed. A cancel is a signal to the
//! child; a child that does not stop within its grace period is ended,
//! and the next build starts a new one. The build files of a project go
//! to `.retex/worker-<job>/` in its directory, the overlaid files to
//! `.retex/overlay/<job>/`, which is searched before the project's own
//! files (`TEXINPUTS`, `BIBINPUTS`).

use std::collections::BTreeSet;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

/// The variable that tells a program started by the worker to run as
/// retex's command line (a host embedding the worker in its own
/// executable, see [`crate::worker_entry`]).
pub const CHILD_VAR: &str = "RETEX_WORKER_PROCESS";

/// The child processes kept (with their snapshots): a project and its
/// fragments, say.
const MAX_SESSIONS: usize = 3;

/// The variable that names a child's overlay directory (relative to its
/// current directory), for its snapshots' checks (`snapinputs.rs`).
pub(crate) const OVERLAY_VAR: &str = "RETEX_OVERLAY";

/// How long a cancelled build has to stop before its process is ended.
const CANCEL_GRACE: Duration = Duration::from_secs(4);

/// What the main loop waits for.
enum Msg {
    /// A request line.
    Request(String),
    /// Stdin ended.
    Eof,
    /// A record of the child of generation `gen`.
    Child(u64, String),
    /// The child of generation `gen` ended.
    ChildExit(u64),
}

/// A build request.
#[derive(Clone, Debug)]
struct Build {
    id: serde_json::Value,
    dir: PathBuf,
    main: String,
    options: serde_json::Value,
    files: Vec<(String, String)>,
    /// The wall-clock limit of the build (`timeout_ms`), which is not an
    /// option of the child process.
    timeout: Option<Duration>,
}

/// The child process of the current project and options.
struct Session {
    child: crate::sandbox::Proc,
    stdin: Box<dyn Write + Send>,
    /// Its generation, to tell its records from those of a child ended.
    generation: u64,
    /// The project directory, main file and options it builds.
    key: (PathBuf, String, String),
    /// Whether its main file is overlaid: the child keeps the file it
    /// opened first, so a change of this needs a new child.
    main_overlaid: bool,
}

/// The build that runs.
struct Running {
    build: Build,
    /// The generation of the child that runs it.
    generation: u64,
    started: SystemTime,
    /// When a cancel was asked for.
    cancelled: Option<Instant>,
    /// When the build is cancelled for its time limit.
    deadline: Option<Instant>,
}

/// `retex worker`.
pub fn run() -> ExitCode {
    // Confined before any other thread starts: Landlock restricts the
    // calling thread and what it creates.
    let sandbox = match crate::sandbox::Rules::from_env() {
        None => {
            emit(&serde_json::json!({"type": "ready", "sandbox": null}));
            None
        }
        Some(r) => match r.and_then(crate::sandbox::confine) {
            Ok(c) => {
                let level = match c.enforced {
                    crate::sandbox::Enforced::Full => "full",
                    crate::sandbox::Enforced::Partial => "partial",
                };
                emit(&serde_json::json!({"type": "ready", "sandbox": level}));
                Some(c)
            }
            Err(e) => {
                emit(&serde_json::json!({"type": "ready", "error": e}));
                return ExitCode::FAILURE;
            }
        },
    };
    let (tx, rx) = mpsc::channel();
    let input = tx.clone();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            if input.send(Msg::Request(line)).is_err() {
                return;
            }
        }
        let _ = input.send(Msg::Eof);
    });
    let mut w = Worker {
        sandbox,
        tx,
        sessions: Vec::new(),
        generation: 0,
        running: None,
        pending: None,
    };
    w.serve(&rx);
    w.stop_all();
    ExitCode::SUCCESS
}

struct Worker {
    /// The sandbox of a confined worker.
    sandbox: Option<crate::sandbox::Confined>,
    tx: Sender<Msg>,
    /// The child processes, the most recently used first.
    sessions: Vec<Session>,
    generation: u64,
    running: Option<Running>,
    pending: Option<Build>,
}

impl Worker {
    fn serve(&mut self, rx: &Receiver<Msg>) {
        // At the end of stdin, the builds asked for still run.
        let mut closing = false;
        loop {
            if closing && self.running.is_none() && self.pending.is_none() {
                return;
            }
            let msg = match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => {
                    self.check_timeout();
                    self.check_grace();
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            match msg {
                Msg::Request(line) => {
                    if !self.request(&line) {
                        return;
                    }
                }
                Msg::Eof => closing = true,
                Msg::Child(generation, line) => {
                    if self
                        .running
                        .as_ref()
                        .is_some_and(|r| r.generation == generation)
                    {
                        self.child_record(&line);
                    }
                }
                Msg::ChildExit(generation) => {
                    self.sessions.retain(|s| s.generation != generation);
                    if self
                        .running
                        .as_ref()
                        .is_some_and(|r| r.generation == generation)
                    {
                        self.end_running("failed", Some("the build process ended"));
                    }
                }
            }
            self.check_timeout();
            self.check_grace();
        }
    }

    /// Handles request `line`; `false` to end the worker.
    fn request(&mut self, line: &str) -> bool {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            emit(&serde_json::json!({"type": "error", "message": format!("not JSON: {line}")}));
            return true;
        };
        match v["type"].as_str() {
            Some("build") => match parse_build(&v).and_then(|b| self.allowed(b)) {
                Ok(b) => {
                    if self.running.is_some() {
                        self.cancel_running();
                    }
                    // A cancel without signals (Windows) ends the build at
                    // once; otherwise the build waits for its end.
                    if self.running.is_some() {
                        if let Some(old) = self.pending.replace(b) {
                            done(&old.id, "cancelled");
                        }
                    } else {
                        self.start(b);
                    }
                }
                Err(e) => {
                    emit(&serde_json::json!({"type": "error", "id": v["id"], "message": e}));
                    done(&v["id"], "failed");
                }
            },
            Some("cancel") => {
                if self.running.as_ref().is_some_and(|r| r.build.id == v["id"]) {
                    self.cancel_running();
                } else if self.pending.as_ref().is_some_and(|p| p.id == v["id"])
                    && let Some(p) = self.pending.take()
                {
                    done(&p.id, "cancelled");
                }
            }
            Some("shutdown") => return false,
            _ => emit(
                &serde_json::json!({"type": "error", "id": v["id"], "message": "unknown request"}),
            ),
        }
        true
    }

    /// Build `b` if a confined worker may run it: in one of its projects,
    /// and without the shell escape.
    fn allowed(&self, mut b: Build) -> Result<Build, String> {
        if let Some(r) = self.sandbox.as_ref().map(|s| &s.rules) {
            if !r.writable(&b.dir) {
                return Err(format!(
                    "{} is not one of the confined worker's projects",
                    b.dir.display()
                ));
            }
            // At most the commands retex answers itself: no program.
            if let Some(o) = b.options.as_object_mut() {
                let asked = shell_of(&serde_json::Value::Object(o.clone()));
                let mode = if asked == crate::ShellEscape::Off {
                    crate::ShellEscape::Off
                } else {
                    crate::ShellEscape::InProcess
                };
                o.insert("shell".to_owned(), mode.name().into());
                o.insert("shell_escape".to_owned(), false.into());
            }
        }
        Ok(b)
    }

    /// Starts build `b`: overlays its files, then asks the child of its
    /// project and options for a build (starting one if needed).
    fn start(&mut self, b: Build) {
        let job = job_of(&b.main);
        let build_dir = b.dir.join(format!(".retex/worker-{job}"));
        if let Err(e) = std::fs::create_dir_all(&build_dir) {
            emit(&serde_json::json!({"type": "error", "id": b.id,
                "message": format!("{}: {e}", build_dir.display())}));
            done(&b.id, "failed");
            return;
        }
        if let Err(e) = overlay(&b.dir, &job, &b.files) {
            emit(&serde_json::json!({"type": "error", "id": b.id, "message": e}));
            done(&b.id, "failed");
            return;
        }
        // A change of the latexmkrc's search path starts a new child: the
        // snapshot was made with the files found through the old one.
        let rc_dir = b
            .dir
            .join(&b.main)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let key = (
            b.dir.clone(),
            b.main.clone(),
            format!(
                "{}{:?}",
                b.options,
                crate::latexmkrc::ensure_paths(&rc_dir, "TEXINPUTS")
            ),
        );
        let started = SystemTime::now();
        let mut generation = None;
        let main_overlaid = b
            .files
            .iter()
            .any(|(n, _)| Path::new(n) == Path::new(&b.main));
        if let Some(i) = self
            .sessions
            .iter()
            .position(|s| s.key == key && s.main_overlaid != main_overlaid)
        {
            stop(self.sessions.remove(i));
        }
        if let Some(i) = self.sessions.iter().position(|s| s.key == key) {
            let mut s = self.sessions.remove(i);
            let changed = b.files.first().map_or("", |(n, _)| n.as_str());
            let ok = writeln!(s.stdin, "build {changed}")
                .and_then(|()| s.stdin.flush())
                .is_ok();
            if ok {
                generation = Some(s.generation);
                self.sessions.insert(0, s);
            } else {
                stop(s);
            }
        }
        let generation = match generation {
            Some(g) => g,
            None => match self.spawn(&b, key, main_overlaid) {
                Ok(s) => {
                    let g = s.generation;
                    self.sessions.insert(0, s);
                    while self.sessions.len() > MAX_SESSIONS {
                        if let Some(old) = self.sessions.pop() {
                            stop(old);
                        }
                    }
                    g
                }
                Err(e) => {
                    emit(&serde_json::json!({"type": "error", "id": b.id, "message": e}));
                    done(&b.id, "failed");
                    return;
                }
            },
        };
        self.running = Some(Running {
            deadline: b.timeout.and_then(|t| Instant::now().checked_add(t)),
            build: b,
            generation,
            started,
            cancelled: None,
        });
    }

    /// Starts the child process for build `b`; its first build starts
    /// with it.
    fn spawn(
        &mut self,
        b: &Build,
        key: (PathBuf, String, String),
        main_overlaid: bool,
    ) -> Result<Session, String> {
        let exe = std::env::current_exe().map_err(|e| format!("retex's own program: {e}"))?;
        let job = job_of(&b.main);
        let overlay = format!(".retex/overlay/{job}");
        let mut cmd = Command::new(exe);
        cmd.env(CHILD_VAR, "1")
            .current_dir(&b.dir)
            .arg("--serve")
            .arg("--message-format=json")
            .arg(format!("--output-directory=.retex/worker-{job}"))
            .args(child_options(&b.options))
            .arg(&b.main)
            // Overlaid files first, then the usual search path (the
            // child puts them before TeX's, see `job_texinputs`).
            .env(OVERLAY_VAR, &overlay)
            .env("BIBINPUTS", search_path(&overlay, "BIBINPUTS"));
        // The page checkpoints of the build's process: `false` (none), or
        // their most (#106).
        match &b.options["checkpoints"] {
            serde_json::Value::Bool(false) => {
                cmd.env("RETEX_CHECKPOINTS", "0");
            }
            serde_json::Value::Number(n) => {
                if let Some(n) = n.as_u64() {
                    cmd.env("RETEX_CHECKPOINTS", n.to_string());
                }
            }
            _ => {}
        }
        if self.sandbox.is_some() {
            let tmp = crate::sandbox::temp_dir();
            cmd.env("TMPDIR", &tmp);
            if cfg!(windows) {
                cmd.env("TMP", &tmp).env("TEMP", &tmp);
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let crate::sandbox::Spawned {
            proc: child,
            stdin,
            stdout,
        } = crate::sandbox::spawn(self.sandbox.as_ref(), &mut cmd)
            .map_err(|e| format!("cannot start retex: {e}"))?;
        self.generation += 1;
        let generation = self.generation;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(Msg::Child(generation, line)).is_err() {
                    return;
                }
            }
            let _ = tx.send(Msg::ChildExit(generation));
        });
        Ok(Session {
            child,
            stdin,
            generation,
            key,
            main_overlaid,
        })
    }

    /// A record of the child: passed on with the build's id; at the end
    /// of a build, its outputs follow.
    fn child_record(&mut self, line: &str) {
        let Some(running) = &self.running else {
            return;
        };
        let Ok(mut v) = serde_json::from_str::<serde_json::Value>(line) else {
            return;
        };
        if let Some(o) = v.as_object_mut() {
            o.insert("id".to_owned(), running.build.id.clone());
        }
        emit(&v);
        if v["type"] == "finished" {
            let status = v["status"].as_str().unwrap_or("failed").to_owned();
            let output = v["output"].as_str().map(str::to_owned);
            self.finish_running(&status, output.as_deref());
        }
    }

    /// Ends the running build after its `finished` record: its outputs,
    /// `done`, then the pending build, if any.
    fn finish_running(&mut self, status: &str, output: Option<&str>) {
        let Some(r) = self.running.take() else {
            return;
        };
        let job = job_of(&r.build.main);
        let build_dir = r.build.dir.join(format!(".retex/worker-{job}"));
        let existing = |name: &str| {
            let p = build_dir.join(name);
            p.is_file().then(|| p.to_string_lossy().into_owned())
        };
        let pdf = output.and_then(&existing);
        let synctex = existing(&format!("{job}.synctex"));
        let log = existing(&format!("{job}.log"));
        let skip: BTreeSet<String> = [
            output.unwrap_or(""),
            &format!("{job}.synctex"),
            &format!("{job}.log"),
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let written = written_since(&build_dir, r.started, &skip);
        emit(&serde_json::json!({
            "type": "outputs",
            "id": r.build.id,
            "dir": build_dir.to_string_lossy(),
            "pdf": pdf,
            "synctex": synctex,
            "log": log,
            "written": written,
        }));
        done(&r.build.id, status);
        if let Some(next) = self.pending.take() {
            self.start(next);
        }
    }

    /// Ends the running build without the child's `finished` record (the
    /// child ended).
    fn end_running(&mut self, status: &str, message: Option<&str>) {
        let Some(r) = &self.running else {
            return;
        };
        let mut f = serde_json::json!({"type": "finished", "id": r.build.id, "status": status,
            "output": null, "pages": null, "passes": 0, "errors": 0, "warnings": 0});
        if let Some(m) = message {
            f["message"] = m.into();
        }
        emit(&f);
        self.finish_running(status, None);
    }

    /// Asks the child to cancel the running build.
    fn cancel_running(&mut self) {
        let Some(r) = self.running.as_mut() else {
            return;
        };
        if r.cancelled.is_some() {
            return;
        }
        r.cancelled = Some(Instant::now());
        let generation = r.generation;
        let signalled = self
            .sessions
            .iter()
            .find(|s| s.generation == generation)
            .is_some_and(|s| crate::serve::cancel(s.child.id()));
        if !signalled {
            self.stop_generation(generation);
            self.end_running("cancelled", None);
        }
    }

    /// Cancels the running build when its time limit is over, and says
    /// so (a `timeout` record).
    fn check_timeout(&mut self) {
        let Some(r) = self.running.as_ref() else {
            return;
        };
        if r.cancelled.is_some() || r.deadline.is_none_or(|d| Instant::now() < d) {
            return;
        }
        let seconds = r.build.timeout.map_or(0.0, |t| t.as_secs_f64());
        emit(&serde_json::json!({"type": "timeout", "id": r.build.id, "seconds": seconds}));
        self.cancel_running();
    }

    /// Ends the child of a cancelled build that did not stop in time.
    fn check_grace(&mut self) {
        let late = self
            .running
            .as_ref()
            .filter(|r| r.cancelled.is_some_and(|t| t.elapsed() > CANCEL_GRACE))
            .map(|r| r.generation);
        if let Some(g) = late {
            self.stop_generation(g);
            self.end_running("cancelled", None);
        }
    }

    /// Ends the child process of generation `generation`.
    fn stop_generation(&mut self, generation: u64) {
        if let Some(i) = self
            .sessions
            .iter()
            .position(|s| s.generation == generation)
        {
            stop(self.sessions.remove(i));
        }
    }

    /// Ends every child process.
    fn stop_all(&mut self) {
        for s in std::mem::take(&mut self.sessions) {
            stop(s);
        }
    }
}

/// Ends child process `s`.
fn stop(mut s: Session) {
    let _ = writeln!(s.stdin, "quit");
    drop(s.stdin);
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match s.child.ended() {
            Ok(true) => break,
            Ok(false) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                s.child.kill();
                break;
            }
        }
    }
}

/// Writes record `v` on stdout.
fn emit(v: &serde_json::Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

/// The `done` record of build `id`.
fn done(id: &serde_json::Value, status: &str) {
    emit(&serde_json::json!({"type": "done", "id": id, "status": status}));
}

fn parse_build(v: &serde_json::Value) -> Result<Build, String> {
    let dir = v["dir"].as_str().ok_or("`dir` is missing")?;
    let dir = PathBuf::from(dir);
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(format!(
            "`dir` must be an existing absolute directory: {}",
            dir.display()
        ));
    }
    let main = v["main"].as_str().ok_or("`main` is missing")?.to_owned();
    let files: Vec<(String, String)> = v["files"]
        .as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(k, t)| Some((k.clone(), t.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    for (name, _) in &files {
        if !safe_relative(name) {
            return Err(format!(
                "overlaid file names are relative to `dir`, without `..`: {name}"
            ));
        }
    }
    Ok(Build {
        id: v["id"].clone(),
        dir,
        main,
        options: v["options"].clone(),
        files,
        timeout: v["timeout_ms"].as_u64().map(Duration::from_millis),
    })
}

/// Whether `name` is a relative name that stays below its directory.
fn safe_relative(name: &str) -> bool {
    let p = Path::new(name);
    !name.is_empty()
        && p.is_relative()
        && p.components().all(|c| {
            matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
}

/// The job name of main file `main`.
pub(crate) fn job_of(main: &str) -> String {
    Path::new(main).file_stem().map_or_else(
        || "document".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    )
}

/// The command-line options of the child for `options`.
fn child_options(options: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    match options["identity"].as_str() {
        Some("lualatex") => out.push("--compat=lualatex".to_owned()),
        Some("pdflatex") => out.push("--compat=pdflatex".to_owned()),
        _ => {}
    }
    if options["synctex"].as_bool() == Some(true) {
        out.push("-synctex=-1".to_owned());
    }
    if options["symbols"].as_bool() == Some(true) {
        out.push("--symbols".to_owned());
    }
    if options["halt_on_error"].as_bool() == Some(true) {
        out.push("-halt-on-error".to_owned());
    }
    if options["draft_images"].as_bool() == Some(true) {
        out.push("--draft-images".to_owned());
    }
    if let Some(v) = options["pdfx"]
        .as_str()
        .filter(|v| matches!(*v, "pdf-x4" | "pdf-x1a"))
    {
        out.push(format!("-output-format=pdf,{v}"));
        if let Some(b) = options["bleed_mm"].as_f64() {
            out.push(format!("--bleed={b}mm"));
        }
        if options["crop_marks"].as_bool() == Some(true) {
            out.push("--crop-marks".to_owned());
        }
        if let Some(i) = options["output_intent"].as_str() {
            out.push(format!("--output-intent={i}"));
        }
    }
    if let Some(n) = options["passes"].as_u64() {
        out.push(format!("--passes={}", n.max(1)));
    }
    out.push(shell_of(options).option().to_owned());
    if let Some(p) = options["texinputs"].as_str() {
        out.push(format!("--texinputs={p}"));
    }
    out
}

/// The shell escape of a build request: `shell` (`off`, `in-process`,
/// `restricted`, `on`), else a client's `shell_escape` of an earlier
/// version (`true`: on, `false`: off), else the default, in process.
fn shell_of(options: &serde_json::Value) -> crate::ShellEscape {
    if let Some(m) = options["shell"]
        .as_str()
        .and_then(crate::ShellEscape::from_name)
    {
        return m;
    }
    match options["shell_escape"].as_bool() {
        Some(true) => crate::ShellEscape::On,
        Some(false) => crate::ShellEscape::Off,
        None => crate::ShellEscape::InProcess,
    }
}

/// `dir` first, then the search path of variable `var` (or the default
/// path, with an empty element).
fn search_path(dir: &str, var: &str) -> String {
    let sep = if cfg!(windows) { ';' } else { ':' };
    match std::env::var(var) {
        Ok(v) if !v.is_empty() => format!("{dir}{sep}{v}"),
        _ => format!("{dir}{sep}"),
    }
}

/// Writes the overlaid `files` of job `job` under `dir/.retex/overlay/
/// <job>/`, and removes the files there that are no longer overlaid.
fn overlay(dir: &Path, job: &str, files: &[(String, String)]) -> Result<(), String> {
    let root = dir.join(".retex").join("overlay").join(job);
    let keep: BTreeSet<PathBuf> = files.iter().map(|(n, _)| root.join(n)).collect();
    for old in walk(&root) {
        if !keep.contains(&old) {
            let _ = std::fs::remove_file(&old);
        }
    }
    for (name, text) in files {
        let p = root.join(name);
        if std::fs::read(&p).is_ok_and(|d| d == text.as_bytes()) {
            continue;
        }
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    // Keep the directory out of version control, as `.retex/` is.
    let ignore = dir.join(".retex").join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "*\n");
    }
    Ok(())
}

/// The files under `dir`, recursively.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}

/// The files under `dir` modified since `since`, by name relative to
/// `dir`, except those in `skip`.
fn written_since(dir: &Path, since: SystemTime, skip: &BTreeSet<String>) -> Vec<String> {
    let since = since - Duration::from_millis(5);
    let mut out: Vec<String> = walk(dir)
        .into_iter()
        .filter(|p| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= since)
        })
        .filter_map(|p| {
            let rel = p
                .strip_prefix(dir)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            (!skip.contains(&rel)).then_some(rel)
        })
        .collect();
    out.sort();
    out
}
