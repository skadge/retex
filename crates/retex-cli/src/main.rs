//! The `retex` command-line program.
//!
//! The command line follows `luatex`'s conventions: options start with one
//! or two dashes (`-ini`, `--interaction=nonstopmode`, `-jobname=x`), and
//! the remaining arguments form the first input line.

use std::process::ExitCode;

/// The memory allocator (see [`alloc`]).
#[global_allocator]
static GLOBAL: alloc::MiMalloc = alloc::MiMalloc;

mod alloc;
mod bib;
mod pdfout;
mod report;
mod snapshot;
mod watch;

use retex_engine::Engine;
use retex_engine::error::Interaction;
use retex_engine::init::{Options, Outcome};

/// Parsed command-line arguments.
#[derive(Clone, Debug, Default)]
struct Args {
    ini: bool,
    interaction: Option<Interaction>,
    job_name: Option<String>,
    output_dir: Option<String>,
    fmt: Option<String>,
    file_line_error: bool,
    /// `-utc`: date the job in UTC instead of local time.
    utc: bool,
    /// `-shell-escape` (1), `-no-shell-escape` (0), `-shell-restricted` (2).
    shell_escape: Option<u8>,
    /// `--passes=N`: maximum number of passes (1 = classic behaviour).
    passes: Option<u32>,
    /// `--compat=lualatex`: terminal output exactly as LuaTeX's.
    compat: bool,
    /// `--watch`: rebuild whenever an input file changes.
    watch: bool,
    /// `--version`: print the version and exit.
    version: bool,
    /// `--help`: print the usage and exit.
    help: bool,
    /// `--no-aux-dir`: write auxiliary files next to the document, as
    /// LuaTeX does, instead of under `.retex/`.
    no_aux_dir: bool,
    rest: Vec<String>,
}

fn parse_args(raw: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args::default();
    let mut rest_started = false;
    for arg in raw {
        if rest_started || !arg.starts_with('-') || arg == "-" {
            rest_started = true;
            a.rest.push(arg);
            continue;
        }
        let opt = arg.trim_start_matches('-');
        let (key, value) = match opt.split_once('=') {
            Some((k, v)) => (k, Some(v.to_owned())),
            None => (opt, None),
        };
        match key {
            "ini" => a.ini = true,
            "version" => a.version = true,
            "help" => a.help = true,
            "watch" => a.watch = true,
            "no-aux-dir" => a.no_aux_dir = true,
            "compat" => match value.as_deref() {
                Some("lualatex" | "luatex") => a.compat = true,
                other => {
                    return Err(format!(
                        "unknown compatibility mode {other:?} (known: lualatex)"
                    ));
                }
            },
            "interaction" => {
                a.interaction = Some(match value.as_deref() {
                    Some("batchmode") => Interaction::Batch,
                    Some("nonstopmode") => Interaction::NonStop,
                    Some("scrollmode") => Interaction::Scroll,
                    Some("errorstopmode") => Interaction::ErrorStop,
                    other => return Err(format!("bad interaction mode {other:?}")),
                })
            }
            "jobname" => a.job_name = value,
            "output-directory" => a.output_dir = value,
            "fmt" => a.fmt = value,
            "file-line-error" => a.file_line_error = true,
            "passes" => {
                a.passes = Some(
                    value
                        .as_deref()
                        .and_then(|v| v.parse().ok())
                        .ok_or("--passes needs a number")?,
                )
            }
            "no-file-line-error" => a.file_line_error = false,
            // Accepted for compatibility; no effect yet.
            "utc" => a.utc = true,
            "shell-escape" => a.shell_escape = Some(1),
            "no-shell-escape" => a.shell_escape = Some(0),
            "shell-restricted" => a.shell_escape = Some(2),
            "recorder" | "halt-on-error" | "synctex" | "lua" | "progname" | "output-format"
            | "draftmode" | "nosocket" | "socket" | "8bit" | "etex" => {}
            _ => return Err(format!("unknown option -{key}")),
        }
    }
    Ok(a)
}

/// The directory where retex keeps its own format files.
fn cache_dir() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("RETEX_CACHE") {
        return d.into();
    }
    let base = std::env::var("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| std::path::Path::new(&h).join(".cache")))
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("retex").join(env!("CARGO_PKG_VERSION"))
}

/// Takes `max_print_line`, `error_line` and `half_error_line` from
/// kpathsea (texmf.cnf or the environment), as luatex does; l3build sets
/// `max_print_line=9999`. Values outside TeX's limits (tex.web §14: error
/// lines of at most 255 characters, a half error line between 30 and the
/// error line minus 15, print lines of at least 60) are ignored.
fn set_line_lengths(engine: &mut Engine, kpse: &retex_kpath::Kpathsea) {
    let var = |name| {
        kpse.var_value(name)
            .and_then(|v| v.trim().parse::<usize>().ok())
    };
    let p = &mut engine.printer;
    if let Some(n) = var("max_print_line").filter(|&n| n >= 60) {
        p.max_print_line = n;
    }
    if let Some(n) = var("error_line").filter(|&n| (45..=255).contains(&n)) {
        p.error_line = n;
    }
    if let Some(n) = var("half_error_line").filter(|&n| n >= 30) {
        p.half_error_line = n.min(p.error_line - 15);
    }
}

/// The process environment without the search paths a job may set
/// (`TEXINPUTS`, `LUAINPUTS`, ...): the formats in retex's cache are built
/// from the installed TeX tree, whatever the job that needed them. l3build,
/// for example, restricts `TEXINPUTS` to its sandbox.
struct InstalledTreeEnv;

impl retex_kpath::Env for InstalledTreeEnv {
    fn var(&self, name: &str) -> Option<String> {
        // Also `TEXINPUTS_lualatex` and `TEXINPUTS.lualatex`.
        let base = name.split(['.', '_']).next().unwrap_or(name);
        if matches!(
            base,
            "TEXINPUTS" | "LUAINPUTS" | "CLUAINPUTS" | "TEXFORMATS" | "TEXMFDOTDIR"
        ) {
            return None;
        }
        std::env::var(name).ok()
    }
}

/// Creates an engine with kpathsea and Lua attached. With
/// `installed_tree`, kpathsea ignores the search paths of the environment
/// (see [`InstalledTreeEnv`]).
fn make_engine(opts: &Options, term: Box<dyn std::io::Write>, installed_tree: bool) -> Engine {
    let mut engine = Engine::new(opts, term);
    retex_engine::timing::mark("create: engine");
    let mut kopts = retex_kpath::Options::lualatex();
    kopts.cache_dir = Some(cache_dir().join("kpse"));
    let kpse = if installed_tree {
        retex_kpath::Kpathsea::with_env(kopts, Box::new(InstalledTreeEnv))
    } else {
        retex_kpath::Kpathsea::new(kopts)
    };
    match kpse {
        Ok(k) => {
            set_line_lengths(&mut engine, &k);
            engine.kpse = Some(retex_kpath::shared(k));
        }
        Err(e) => eprintln!("retex: kpathsea: {e}"),
    }
    retex_engine::timing::mark("create: kpathsea");
    if let Err(e) = retex_lua::LuaTexHost::attach(&mut engine) {
        eprintln!("retex: cannot initialize Lua: {e}");
    }
    engine
}

/// Builds format `name` from `name.ini` into the cache directory.
/// `base` supplies the job's date.
fn build_format(name: &str, dir: &std::path::Path, base: &Options) -> Result<Vec<u8>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dir = &std::path::absolute(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let opts = Options {
        ini: true,
        interaction: Interaction::Batch,
        job_name: Some(name.to_owned()),
        output_dir: Some(dir.to_path_buf()),
        first_line: format!("{name}.ini"),
        file_line_error: false,
        epoch: base.epoch,
        utc: base.utc,
        shell_escape: base.shell_escape,
        line_lengths: (79, 79, 50),
    };
    let mut engine = make_engine(&opts, Box::new(std::io::sink()), true);
    // The current directory is first on the search path: build where the
    // job's own files (an unpacked latex.ltx, say) cannot be picked up.
    let cwd = std::env::current_dir().ok();
    let _ = std::env::set_current_dir(dir);
    let outcome = engine.run();
    if let Some(cwd) = cwd {
        let _ = std::env::set_current_dir(cwd);
    }
    if outcome != Outcome::Dumped {
        return Err(format!(
            "building the {name} format failed; see {}",
            dir.join(format!("{name}.log")).display()
        ));
    }
    std::fs::read(dir.join(format!("{name}.fmt"))).map_err(|e| e.to_string())
}

/// The directory for the auxiliary files of the job in the default mode:
/// `.retex/<job>-<hash>`, where the hash identifies the main file by its
/// absolute path (one directory per document, kept from build to build).
/// `None` if the main file cannot be determined from the command line.
fn aux_dir(args: &Args) -> Option<std::path::PathBuf> {
    use std::path::{Path, PathBuf};
    let first = args.rest.first()?;
    if first.starts_with(['\\', '&']) {
        return None;
    }
    let file = [PathBuf::from(first), PathBuf::from(format!("{first}.tex"))]
        .into_iter()
        .find(|p| p.is_file())?;
    let abs = std::fs::canonicalize(&file).ok()?;
    let job = match &args.job_name {
        Some(j) => j.clone(),
        None => file.file_stem()?.to_string_lossy().into_owned(),
    };
    let hash = retex_engine::files::content_hash(abs.to_string_lossy().as_bytes());
    let root = Path::new(".retex");
    let dir = root.join(format!("{job}-{:08x}", hash as u32));
    std::fs::create_dir_all(&dir).ok()?;
    // Keep the directory out of version control.
    let ignore = root.join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "*\n");
    }
    Some(dir)
}

/// The `--help` text.
const USAGE: &str = "\
Usage: retex [options] file.tex

Compiles a LaTeX (or plain TeX) document to PDF, running as many passes as
needed (and BibTeX or biber) to settle cross-references.

Options:
  --watch                rebuild whenever an input file changes
  --passes=N             at most N passes (1: classic single run)
  --compat=lualatex      LuaTeX's exact terminal output
  --no-aux-dir           write auxiliary files next to the document
                         (default: .retex/<job>-<hash>/)
  -output-directory=DIR  write all output files to DIR
  -jobname=NAME          name of the output files
  -interaction=MODE      batchmode, nonstopmode, scrollmode, errorstopmode
  -shell-escape          allow \\write18 and os.execute
  -no-shell-escape       disable them (default: restricted)
  -ini, -fmt=NAME        build or use a format
  --version, --help

Debugging: RETEX_TIMING=1, RETEX_DEBUG_PASSES=1, RETEX_NO_SNAPSHOT=1.
";

/// A format of this retex version named `name.fmt` on the format search
/// path (`TEXFORMATS`, which starts with the current directory), as
/// `retex -ini` writes it: test suites such as the LaTeX team's build
/// their own formats with `luahbtex -ini` and then run
/// `luahbtex --fmt=lualatex` in the directory of the new format. Formats
/// of other engines (LuaTeX's own `lualatex.fmt`) are skipped, and the
/// format cache is used instead.
fn find_own_format(
    kpse: &mut retex_kpath::Kpathsea,
    name: &str,
) -> Option<(std::path::PathBuf, Vec<u8>)> {
    use std::io::Read;
    let file = format!("{name}.fmt");
    let path = kpse.find_file(&file, retex_kpath::FileFormat::Fmt)?;
    let mut f = std::fs::File::open(&path).ok()?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic).ok()?;
    if &magic != retex_engine::format::MAGIC {
        return None;
    }
    let data = std::fs::read(&path).ok()?;
    retex_engine::format::disassemble(&data)
        .is_ok()
        .then_some((path, data))
}

/// The maximum number of passes the driver runs by default.
const DEFAULT_MAX_PASSES: u32 = 5;

/// A `Write` that collects bytes in memory (terminal output of passes
/// that may be discarded).
#[derive(Clone, Default)]
struct Buffer(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

impl std::io::Write for Buffer {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Lexically normalizes a path relative to the current directory, so that
/// `./x.aux` and `x.aux` compare equal.
fn normalize(p: &std::path::Path) -> std::path::PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let mut out = std::path::PathBuf::new();
    for c in abs.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// What a finished pass tells the driver.
struct PassResult {
    /// The exit code.
    code: u8,
    /// Files read whose content changed during the pass (by path).
    changed: Vec<std::path::PathBuf>,
    /// Hashes of everything written, for oscillation detection.
    written: Vec<(std::path::PathBuf, u64)>,
    /// The job name.
    job: String,
    /// What the pass read: (normalized path, content hash or `None` if the
    /// file did not exist).
    read: Vec<(std::path::PathBuf, Option<u64>)>,
    /// Errors and warnings (default output mode).
    diagnostics: Vec<retex_engine::diag::Diagnostic>,
    /// The output file: name, pages, bytes.
    output: Option<(String, u32, u64)>,
    /// The log file name.
    log: String,
    /// Further files the job depends on (images), for `--watch`.
    watched: Vec<std::path::PathBuf>,
}

/// Runs one pass of the job.
fn run_pass(
    args: &Args,
    opts: &Options,
    term: Box<dyn std::io::Write>,
    friendly: bool,
    hook: Option<retex_engine::snapshot::Hook>,
) -> Result<PassResult, u8> {
    retex_engine::timing::mark("pass: start");
    // In the default mode nothing goes to the terminal, not even the banner.
    let term: Box<dyn std::io::Write> = if friendly {
        Box::new(std::io::sink())
    } else {
        term
    };
    let mut engine = make_engine(opts, term, false);
    if friendly {
        engine.printer.term_quiet = true;
        engine.diagnostics = Some(Vec::new());
    }
    retex_engine::timing::mark("pass: engine and Lua created");
    if !args.ini {
        let name = args.fmt.clone().unwrap_or_else(|| "lualatex".to_owned());
        let dir = cache_dir();
        let mut path = dir.join(format!("{name}.fmt"));
        let found = engine
            .kpse
            .as_ref()
            .and_then(|k| find_own_format(&mut k.borrow_mut(), &name));
        let cached = match found {
            Some((p, d)) => {
                path = p;
                Ok(d)
            }
            None => std::fs::read(&path),
        };
        let data = match cached {
            Ok(d) if retex_engine::format::disassemble(&d).is_ok() => d,
            _ => match build_format(&name, &dir, opts) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("retex: {e}");
                    return Err(1);
                }
            },
        };
        if let Err(e) = engine.load_format(&data) {
            eprintln!("retex: cannot load format {}: {e}", path.display());
            return Err(1);
        }
        // An -interaction option (or the default mode's nonstop default)
        // overrides the mode stored in the format.
        if args.interaction.is_some() || friendly {
            engine.err.interaction = opts.interaction;
        }
    }
    // PDF output to <jobname>.pdf (the job name is known once the first
    // file is read, so the backend resolves its path lazily).
    // With auxiliary files under `.retex/`, the PDF still goes to the
    // current directory.
    let pdf_dir = (args.output_dir.is_none() && opts.output_dir.is_some())
        .then(|| std::path::PathBuf::from("."));
    engine.backend = Some(Box::new(LazyPdf {
        inner: None,
        pdf_dir,
    }));
    if let Some(hook) = hook {
        // LaTeX's \document: the preamble is over.
        engine.snapshot_cs = engine.hash.lookup(b"document");
        engine.snapshot_hook = Some(hook);
    }
    retex_engine::timing::mark("pass: format loaded");
    let run = engine.run();
    retex_engine::timing::mark("pass: run finished");
    retex_engine::timing::LUA.with(|a| a.report("Lua (\\directlua and \\luafunction)"));
    retex_engine::timing::FONTS.with(|a| a.report("font loading (define_font)"));
    let code = match run {
        Outcome::Ended | Outcome::Dumped => {
            if engine.err.history <= retex_engine::error::History::WarningIssued {
                0
            } else {
                1
            }
        }
        Outcome::Aborted => 1,
    };
    // Compare what was read with what was written.
    let written: std::collections::HashMap<std::path::PathBuf, u64> = engine
        .written_sink
        .borrow()
        .iter()
        .map(|(p, data)| (normalize(p), retex_engine::files::content_hash(data)))
        .collect();
    if std::env::var_os("RETEX_DEBUG_PASSES").is_some() {
        for r in &engine.files.read_log {
            eprintln!("[passes] read {} {:?}", r.path.display(), r.hash);
        }
        for (p, h) in &written {
            eprintln!("[passes] wrote {} {h}", p.display());
        }
    }
    let mut changed = Vec::new();
    for r in &engine.files.read_log {
        let p = normalize(&r.path);
        if let Some(h) = written.get(&p)
            && r.hash != Some(*h)
            && !is_tool_request_file(&p)
        {
            changed.push(p);
        }
    }
    let mut written: Vec<(std::path::PathBuf, u64)> = written.into_iter().collect();
    written.sort();
    let read = engine
        .files
        .read_log
        .iter()
        .map(|r| (normalize(&r.path), r.hash))
        .collect();
    let job = String::from_utf8_lossy(engine.job_name.as_deref().unwrap_or(b"texput")).into_owned();
    let log = engine
        .files
        .log_name
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| format!("{job}.log"));
    let watched = engine.files.watched.iter().map(|p| normalize(p)).collect();
    Ok(PassResult {
        watched,
        code,
        changed,
        written,
        job,
        read,
        diagnostics: engine.diagnostics.take().unwrap_or_default(),
        output: engine.output_written.take(),
        log,
    })
}

/// The pass driver: runs passes until the auxiliary files settle.
#[derive(Clone)]
struct Driver {
    args: Args,
    opts: Options,
    /// The default output mode (not `--compat`).
    friendly: bool,
    started: std::time::Instant,
    max_passes: u32,
    /// The number of the current pass, from 1.
    pass: u32,
    /// What earlier passes wrote, for oscillation detection.
    seen: Vec<Vec<(std::path::PathBuf, u64)>>,
    /// `--watch`.
    watch: bool,
    /// The files the last pass of the last build depended on.
    inputs: Vec<std::path::PathBuf>,
}

/// What the driver does after a pass.
enum Next {
    /// The job is over, with this exit code.
    Done(u8),
    /// Another pass is needed.
    Rerun,
}

impl Driver {
    /// Runs the passes; returns the exit code. With `snapshots`, later
    /// passes resume from a snapshot taken at `\begin{document}` (see
    /// [`snapshot`]).
    fn run(&mut self, snapshots: bool) -> u8 {
        loop {
            let last_allowed = self.pass == self.max_passes;
            let buffer = Buffer::default();
            let term: Box<dyn std::io::Write> = if last_allowed {
                Box::new(std::io::BufWriter::new(std::io::stdout()))
            } else {
                Box::new(buffer.clone())
            };
            let hook = (snapshots && self.pass == 1 && !last_allowed)
                .then(|| snapshot::hook(self.clone()));
            let result = match run_pass(&self.args, &self.opts, term, self.friendly, hook) {
                Ok(r) => r,
                Err(code) => return code,
            };
            if snapshot::is_resumed() {
                // A pass resumed from a snapshot: the process holding the
                // snapshot decides what comes next.
                snapshot::send_result(&result);
            }
            match self.after_pass(result, &buffer.0.borrow()) {
                Next::Done(code) => return code,
                Next::Rerun => {}
            }
        }
    }

    /// Prepares the driver for a new build (`--watch`).
    fn new_build(&mut self) {
        self.pass = 1;
        self.seen.clear();
        self.started = std::time::Instant::now();
    }

    /// Decides what follows a pass; `buffered` is the terminal output of a
    /// pass that was not known to be the last.
    fn after_pass(&mut self, mut result: PassResult, buffered: &[u8]) -> Next {
        let last_allowed = self.pass == self.max_passes;
        // Bibliography: run BibTeX when its inputs changed; a new .bbl
        // that differs from what the pass read calls for another pass.
        if self.max_passes > 1 {
            run_bibtex(&self.opts, &mut result);
        }
        let present = |r: &PassResult, pass: u32| {
            if self.friendly {
                report::present(
                    &r.diagnostics,
                    r.output.as_ref(),
                    &r.log,
                    self.started.elapsed().as_secs_f64(),
                    pass,
                );
            }
        };
        let done = |d: &mut Driver, r: &PassResult| {
            d.inputs = r.read.iter().map(|(p, _)| p.clone()).collect();
            d.inputs.extend(r.watched.iter().cloned());
            Next::Done(r.code)
        };
        if last_allowed {
            present(&result, self.pass);
            return done(self, &result);
        }
        let oscillating = !result.changed.is_empty() && self.seen.contains(&result.written);
        if result.changed.is_empty() || oscillating {
            // This pass is final: show its output.
            use std::io::Write;
            let _ = std::io::stdout().write_all(buffered);
            let _ = std::io::stdout().flush();
            present(&result, self.pass);
            if oscillating {
                eprintln!(
                    "retex: auxiliary files do not converge ({}); stopping after pass {}",
                    result
                        .changed
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    self.pass
                );
            }
            return done(self, &result);
        }
        self.seen.push(result.written);
        self.pass += 1;
        eprintln!(
            "retex: rerunning (pass {}) because {} changed",
            self.pass,
            result
                .changed
                .iter()
                .map(|p| p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned())
                .collect::<Vec<_>>()
                .join(", ")
        );
        Next::Rerun
    }
}

/// The stack size of the thread that runs the engine. TeX's procedures
/// recurse over nested boxes (shipping out, copying, freeing), and boxes
/// can nest deeper than the main thread's stack allows: LuaTeX ships out
/// 20000 nested boxes. The memory is only reserved; pages are used as
/// the stack grows.
const ENGINE_STACK: usize = 256 << 20;

fn main() -> ExitCode {
    let engine = std::thread::Builder::new()
        .name("main".to_owned())
        .stack_size(ENGINE_STACK)
        .spawn(|| {
            snapshot::ON_ENGINE_THREAD.store(true, std::sync::atomic::Ordering::Relaxed);
            run_main()
        });
    match engine.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        Ok(Err(panic)) => std::panic::resume_unwind(panic),
        // No thread: run here.
        Err(_) => run_main(),
    }
}

fn run_main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("retex: {e}");
            return ExitCode::from(2);
        }
    };
    if args.version {
        println!("retex {}", env!("CARGO_PKG_VERSION"));
        println!("A TeX engine compatible with LuaTeX 1.22 (lualatex).");
        return ExitCode::SUCCESS;
    }
    if args.help {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    // Invoked as luatex/lualatex (e.g. by l3build or latexmk), or with
    // --passes=1: classic single-pass behaviour.
    let invoked_as = std::env::args()
        .next()
        .map(|a| {
            std::path::Path::new(&a)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let classic = invoked_as.starts_with("lua") || args.ini;
    // Default mode: a quiet terminal and readable diagnostics. Classic
    // invocations and --compat=lualatex show LuaTeX's exact output.
    let friendly = !(classic || args.compat);
    let opts = Options {
        ini: args.ini,
        interaction: args.interaction.unwrap_or(if friendly {
            Interaction::NonStop
        } else {
            Interaction::ErrorStop
        }),
        job_name: args.job_name.clone(),
        output_dir: match &args.output_dir {
            Some(d) => Some(d.into()),
            // External programs (-shell-escape) expect LuaTeX's file
            // layout: auxiliary files stay next to the document.
            None if friendly && !args.no_aux_dir && args.shell_escape != Some(1) => aux_dir(&args),
            None => None,
        },
        first_line: args.rest.join(" "),
        file_line_error: args.file_line_error,
        // One date for all passes.
        epoch: Some(
            retex_engine::clock::source_date_epoch().unwrap_or_else(retex_engine::clock::now),
        ),
        utc: args.utc,
        shell_escape: args.shell_escape.unwrap_or(2),
        line_lengths: (79, 79, 50),
    };
    let max_passes = args
        .passes
        .unwrap_or(if classic { 1 } else { DEFAULT_MAX_PASSES })
        .max(1);
    // Snapshots need the default output mode: a resumed pass does not
    // repeat the preamble's terminal output.
    let snapshots = friendly && std::env::var_os("RETEX_NO_SNAPSHOT").is_none();
    let mut driver = Driver {
        args,
        opts,
        friendly,
        started: std::time::Instant::now(),
        max_passes,
        pass: 1,
        seen: Vec::new(),
        watch: false,
        inputs: Vec::new(),
    };
    driver.watch = driver.args.watch && friendly;
    let code = driver.run(snapshots);
    if !driver.watch {
        return ExitCode::from(code);
    }
    // Without a snapshot (it was not taken), each build runs completely.
    loop {
        watch::wait(&watch::Stamps::of(&driver.inputs));
        driver.new_build();
        driver.run(snapshots);
    }
}

/// Files LaTeX packages write for external tools only, whose changes do
/// not call for another pass: biblatex's `.run.xml` (logreq) file, which
/// records whether a rerun is requested.
fn is_tool_request_file(p: &std::path::Path) -> bool {
    p.to_string_lossy().ends_with(".run.xml")
}

/// Runs BibTeX if needed after a pass and records a changed `.bbl` file.
fn run_bibtex(opts: &Options, result: &mut PassResult) {
    let dir = opts
        .output_dir
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let mut kopts = retex_kpath::Options::lualatex();
    kopts.cache_dir = Some(cache_dir().join("kpse"));
    let Ok(mut kpse) = retex_kpath::Kpathsea::new(kopts) else {
        return;
    };
    match bib::update(&dir, &result.job, &mut kpse) {
        bib::Outcome::Unchanged => {}
        bib::Outcome::Ran(bbl) => {
            let new = std::fs::read(&bbl)
                .ok()
                .map(|d| retex_engine::files::content_hash(&d));
            let bbl = normalize(&bbl);
            let old = result
                .read
                .iter()
                .find(|(p, _)| *p == bbl)
                .map(|(_, h)| *h)
                .unwrap_or(None);
            if old != new && !result.changed.contains(&bbl) {
                result.changed.push(bbl);
            }
        }
        bib::Outcome::Failed(msg) => eprintln!("retex: bibliography tool failed:\n{msg}"),
    }
}

/// Creates the PDF backend at the first page, when the job name is known.
#[derive(Default)]
struct LazyPdf {
    inner: Option<pdfout::PdfBackend>,
    /// The directory of the PDF file if not the output directory (the
    /// current one when auxiliary files go under `.retex/`).
    pdf_dir: Option<std::path::PathBuf>,
}

impl LazyPdf {
    fn get(&mut self, engine: &Engine) -> &mut pdfout::PdfBackend {
        self.inner.get_or_insert_with(|| {
            let job = String::from_utf8_lossy(engine.job_name.as_deref().unwrap_or(b"texput"))
                .into_owned();
            let name = format!("{job}.pdf");
            let path = match (&self.pdf_dir, &engine.files.output_dir) {
                (Some(d), _) | (None, Some(d)) => d.join(&name),
                (None, None) => std::path::PathBuf::from(&name),
            };
            pdfout::PdfBackend::new(path, name)
        })
    }
}

impl retex_engine::shipout::Backend for LazyPdf {
    fn begin_page(&mut self, engine: &Engine, width: i32, height: i32) {
        self.get(engine).begin_page(engine, width, height);
    }
    fn write_image(&mut self, engine: &Engine, index: u32) {
        self.get(engine).write_image(engine, index);
    }
    fn begin_box_form(
        &mut self,
        engine: &Engine,
        index: u32,
        size: (i32, i32, i32),
        attr: &[u8],
        resources: &[u8],
    ) {
        self.get(engine)
            .begin_box_form(engine, index, size, attr, resources);
    }
    fn end_box_form(&mut self, engine: &Engine) {
        self.get(engine).end_box_form(engine);
    }
    fn close_box_form_resources(&mut self, engine: &Engine) {
        self.get(engine).close_box_form_resources(engine);
    }
    fn close_page_resources(&mut self, engine: &Engine) {
        self.get(engine).close_page_resources(engine);
    }
    fn box_form(&mut self, engine: &Engine, index: u32, x: i32, y: i32, width: i32, height: i32) {
        self.get(engine)
            .box_form(engine, index, x, y, width, height);
    }
    fn image(&mut self, engine: &Engine, index: u32, x: i32, y: i32, width: i32, height: i32) {
        self.get(engine).image(engine, index, x, y, width, height);
    }
    fn glyph(&mut self, engine: &Engine, font: u32, chr: u32, x: i32, y: i32) {
        self.get(engine).glyph(engine, font, chr, x, y);
    }
    fn glyph_expanded(&mut self, engine: &Engine, font: u32, chr: u32, x: i32, y: i32, ef: i32) {
        self.get(engine).glyph_expanded(engine, font, chr, x, y, ef);
    }
    fn rule(&mut self, x: i32, y: i32, width: i32, height: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.rule(x, y, width, height);
        }
    }
    fn literal(&mut self, mode: u8, data: &[u8], x: i32, y: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.literal(mode, data, x, y);
        }
    }
    fn end_page(&mut self, engine: &Engine) {
        self.get(engine).end_page(engine);
    }
    fn current_page_object(&self) -> Option<i32> {
        self.inner.as_ref()?.current_page_object()
    }
    fn abandon(&mut self, remove: bool) {
        if let Some(b) = self.inner.as_mut() {
            b.abandon(remove);
        }
    }
    fn begin_object(&mut self, engine: &Engine) {
        self.get(engine).begin_object(engine);
    }
    fn close_page_contents(&mut self, engine: &Engine, items: &retex_engine::pdfext::PageItems) {
        self.get(engine).close_page_contents(engine, items);
    }
    fn page_items(&mut self, engine: &Engine, items: &retex_engine::pdfext::PageItems) {
        self.get(engine).page_items(engine, items);
    }
    fn write_object(&mut self, engine: &Engine, obj: &retex_engine::pdfext::PdfObject) {
        self.get(engine).write_object(engine, obj);
    }
    fn save(&mut self, x: i32, y: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.save(x, y);
        }
    }
    fn restore(&mut self, x: i32, y: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.restore(x, y);
        }
    }
    fn set_matrix(&mut self, x: i32, y: i32, matrix: &[u8]) {
        if let Some(b) = self.inner.as_mut() {
            b.set_matrix(x, y, matrix);
        }
    }
    fn finish(&mut self, engine: &mut Engine) -> Option<retex_engine::shipout::Finished> {
        self.inner.as_mut()?.finish(engine)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luatex_style_options() {
        let a = parse_args(
            [
                "-ini",
                "-utc",
                "--interaction=nonstopmode",
                "-jobname=x",
                "\\input",
                "f",
            ]
            .into_iter()
            .map(String::from),
        )
        .unwrap();
        assert!(a.ini);
        assert!(a.utc);
        assert_eq!(a.interaction, Some(Interaction::NonStop));
        assert_eq!(a.job_name.as_deref(), Some("x"));
        assert_eq!(a.rest, vec!["\\input", "f"]);
    }
}
