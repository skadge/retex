//! One pass of a job: the engine is prepared, runs, and leaves what the
//! driver ([`crate::driver`]) needs to decide on another pass.

use crate::cmdline::{Args, Mode};
use crate::convert::converted;
use crate::formats::{build_format, find_own_format, format_key, languages_asked, watch_languages};
use crate::jobfiles::normalize;
use crate::lazypdf::LazyPdf;
use crate::setup::{QUIET_EXECUTE, call_edit, command_hook, make_engine};
use crate::tools::is_tool_request_file;
use crate::{
    cache_dir, identity, minted2, pdfx, preflight, print_descriptions, progress, report, symbols,
    texlive,
};
use retex_engine::Engine;
use retex_engine::error::Interaction;
use retex_engine::init::{Options, Outcome as RunOutcome};

/// `-recorder`: writes `<job>.fls` (in the output directory), listing the
/// working directory and the files the job read and wrote, in LuaTeX's
/// format (`PWD`, `INPUT`, `OUTPUT` lines). Files that did not exist are
/// left out.
pub(crate) fn write_recorder(opts: &Options, r: &PassResult) {
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut out = format!("PWD {}\n", cwd.display());
    let show = |p: &std::path::Path| -> String {
        p.strip_prefix(&cwd)
            .map(|rel| rel.display().to_string())
            .unwrap_or_else(|_| p.display().to_string())
    };
    if let Some(f) = &r.format {
        out += &format!("INPUT {}\n", show(f));
    }
    for (p, hash) in &r.read {
        if hash.is_some() {
            out += &format!("INPUT {}\n", show(p));
        }
    }
    for p in &r.watched {
        out += &format!("INPUT {}\n", show(p));
    }
    out += &format!("OUTPUT {}\n", r.log);
    for (p, _) in &r.written {
        out += &format!("OUTPUT {}\n", show(p));
    }
    if let Some((name, _, _)) = &r.output {
        out += &format!("OUTPUT {name}\n");
    }
    let dir = opts.output_dir.clone().unwrap_or_default();
    let path = dir.join(format!("{}.fls", r.job));
    if let Err(e) = std::fs::write(&path, out) {
        eprintln!("retex: cannot write {}: {e}", path.display());
    }
}

/// A `Write` that collects bytes in memory (terminal output of passes
/// that may be discarded).
#[derive(Clone, Default)]
pub(crate) struct Buffer(pub(crate) std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

impl std::io::Write for Buffer {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What a finished pass tells the driver.
#[derive(Default)]
pub(crate) struct PassResult {
    /// The exit code.
    pub(crate) code: u8,
    /// Files read whose content changed during the pass (by path).
    pub(crate) changed: Vec<std::path::PathBuf>,
    /// Hashes of everything written, for oscillation detection.
    pub(crate) written: Vec<(std::path::PathBuf, u64)>,
    /// The job name.
    pub(crate) job: String,
    /// What the pass read: (normalized path, content hash or `None` if the
    /// file did not exist).
    pub(crate) read: Vec<(std::path::PathBuf, Option<u64>)>,
    /// Errors and warnings (default output mode).
    pub(crate) diagnostics: Vec<retex_engine::diag::Diagnostic>,
    /// The errors shown while the job ran (at terminal prompts, as they
    /// happened), this pass and earlier ones.
    pub(crate) shown_errors: Vec<report::ErrorKey>,
    /// Whether the pass read from the terminal.
    pub(crate) prompted: bool,
    /// The output file: name, pages, bytes.
    pub(crate) output: Option<(String, u32, u64)>,
    /// The log file name.
    pub(crate) log: String,
    /// Further files the job depends on (images), for `--watch`.
    pub(crate) watched: Vec<std::path::PathBuf>,
    /// Files Lua code opened itself, for reading and for writing.
    pub(crate) lua_read: Vec<std::path::PathBuf>,
    pub(crate) lua_written: Vec<std::path::PathBuf>,
    /// The format file loaded, for `-recorder`.
    pub(crate) format: Option<std::path::PathBuf>,
    /// What the profiler found (`retex profile`).
    pub(crate) profile: Option<retex_engine::profile::Summary>,
    /// The errors and warnings of the tools run after the pass (BibTeX,
    /// makeindex).
    pub(crate) tools: Vec<retex_engine::diag::Diagnostic>,
    /// The `symbols` record (`--symbols`).
    pub(crate) symbols: Option<String>,
    /// The SyncTeX records kept in memory, for the places of the PDF/X's
    /// print checks.
    pub(crate) synctex: Option<Vec<u8>>,
    /// The further indexes of the index package: the extensions of their
    /// entries and of the index makeindex makes.
    pub(crate) indexes: Vec<(String, String)>,
    /// The images the job saved: object number, file, source line.
    pub(crate) images: Vec<preflight::ImageSource>,
    /// The languages the job asked for that its format (pdflatex's, in a
    /// tree of retex's own or a bundle) was built without.
    pub(crate) languages: Vec<retex_texlive::generated::LeftOut>,
}

/// The exit status of a cancelled pass or build (as for an interrupt).
pub(crate) const CANCELLED: u8 = 130;

/// The engine's progress hook (default output mode): the pages shipped,
/// the errors so far.
fn on_progress(engine: &mut Engine) {
    progress::set_pages(engine.total_pages);
    if let Some(file) = engine.files.read_log.last() {
        progress::reading(&file.path);
    }
    if let Some(d) = &engine.diagnostics {
        use std::sync::atomic::Ordering::Relaxed;
        let from = PDFTEX_PROBE_SEEN.swap(d.len(), Relaxed).min(d.len());
        if pdftex_probe_failed(&d[from..]) {
            // The pass is abandoned for a build as pdflatex: it stops
            // here, and its errors are not shown.
            engine.cancel = Some(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                true,
            )));
            return;
        }
        report::live(d);
    }
}

/// Whether the pass running is one whose error characteristic of pdfTeX
/// makes the build run again as pdflatex ([`Driver::pdftex_rerun`]).
pub(crate) static PDFTEX_PROBE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Whether that pass has met such an error.
pub(crate) static PDFTEX_PROBE_FAILED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The diagnostics of the pass that [`on_progress`] has looked at.
pub(crate) static PDFTEX_PROBE_SEEN: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Whether the pass is a [`PDFTEX_PROBE`] that has met its error, among
/// the diagnostics `new` or earlier ones: the build runs again as
/// pdflatex, and the pass stops at its next progress report.
fn pdftex_probe_failed(new: &[retex_engine::diag::Diagnostic]) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    if !PDFTEX_PROBE.load(Relaxed) {
        return false;
    }
    if !PDFTEX_PROBE_FAILED.load(Relaxed)
        && new.iter().any(|d| {
            d.severity == retex_engine::diag::Severity::Error
                && identity::pdftex_failure(&d.message).is_some()
        })
    {
        PDFTEX_PROBE_FAILED.store(true, Relaxed);
    }
    PDFTEX_PROBE_FAILED.load(Relaxed)
}

/// Runs one pass of the job.
pub(crate) fn run_pass(
    args: &Args,
    opts: &Options,
    term: Box<dyn std::io::Write>,
    friendly: bool,
    hook: Option<retex_engine::snapshot::Hook>,
) -> Result<PassResult, u8> {
    let (mut engine, format_path) = prepare_pass(args, opts, term, friendly, hook)?;
    // The browser's snapshot continues from here (`snapshot_wasm.rs`).
    #[cfg(target_os = "wasi")]
    crate::snapshot::pass_started(&mut engine, &format_path);
    let run = engine.run();
    finish_pass(args, engine, format_path, run)
}

/// The figure cache's records (`<cache>/figures`) are kept within this
/// size: the ones used least recently go first.
const FIGURE_CACHE_LIMIT: u64 = 128 << 20;

/// Trims the figure cache in `dir` to [`FIGURE_CACHE_LIMIT`], once per
/// process.
fn trim_figure_cache(dir: &std::path::Path) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= FIGURE_CACHE_LIMIT {
        return;
    }
    files.sort();
    for (_, len, path) in files {
        if total <= FIGURE_CACHE_LIMIT / 4 * 3 {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

/// Makes the engine of a pass, with its format and hooks; returns it and
/// the format's path.
#[allow(clippy::type_complexity)]
fn prepare_pass(
    args: &Args,
    opts: &Options,
    term: Box<dyn std::io::Write>,
    friendly: bool,
    hook: Option<retex_engine::snapshot::Hook>,
) -> Result<(Box<Engine>, Option<std::path::PathBuf>), u8> {
    retex_engine::timing::mark("pass: start");
    // In the default mode nothing goes to the terminal, not even the
    // banner, except TeX's error dialog when it is interactive.
    let interactive = friendly && opts.interaction == Interaction::ErrorStop;
    let term: Box<dyn std::io::Write> = if interactive {
        Box::new(std::io::stdout())
    } else if friendly {
        Box::new(std::io::sink())
    } else {
        term
    };
    let mut engine = Box::new(make_engine(opts, term, false));
    if args.mode == Mode::Profile {
        engine.start_profile();
    }
    // Origins are recorded before the format loads, to load its own.
    if args.mode == Mode::Explain || args.symbols {
        engine.record_origins();
    }
    let mut format_path = None;
    if friendly {
        engine.printer.term_quiet = true;
        engine.diagnostics = Some(Vec::new());
        engine.log_header = texlive::log_line();
    }
    if interactive {
        engine.prompt_hook = Some(Box::new(|d, prompt| {
            // A pass abandoned for a build as pdflatex asks nothing.
            !pdftex_probe_failed(d) && report::before_prompt(d, prompt)
        }));
    }
    if friendly {
        report::new_pass();
        engine.progress_hook = Some(on_progress);
    }
    retex_engine::timing::mark("pass: engine and Lua created");
    // The first OpenType font needs the index of the installed fonts: it
    // is read while the format loads.
    if !args.ini
        && !args.pdftex
        && let Some(k) = &engine.kpse
    {
        let mut k = k.borrow_mut();
        let dirs = retex_font::loader::name_dirs(&mut k);
        retex_font::names::NameDatabase::prepare_shared(dirs, k.cache_dir());
    }
    if !args.ini {
        // The pdfTeX identity's format is pdflatex's (`pdflatex.ini`).
        let name = args
            .fmt
            .clone()
            .unwrap_or_else(|| if args.pdftex { "pdflatex" } else { "lualatex" }.to_owned());
        let dir = texlive::format_dir().unwrap_or_else(cache_dir);
        let mut path = dir.join(format!("{name}.fmt"));
        let found = engine
            .kpse
            .as_ref()
            .and_then(|k| find_own_format(&mut k.borrow_mut(), &name));
        // retex's own format, in its cache, made from the files of the
        // TeX installation that `key` names.
        let key_path = dir.join(format!("{name}.fmt.key"));
        let key = format_key(&name, args.pdftex);
        let cached = match found {
            Some((p, d)) => {
                path = p;
                Ok(d)
            }
            None if std::fs::read_to_string(&key_path).is_ok_and(|k| k == key) => {
                std::fs::read(&path)
            }
            None => Err(std::io::ErrorKind::NotFound.into()),
        };
        let data = match cached {
            Ok(d) if retex_engine::format::disassemble(&d).is_ok() => d,
            _ => {
                // A one-time cost worth explaining: it makes the first run
                // seconds slower than the next ones.
                let started = std::time::Instant::now();
                let say = friendly && !report::config().quiet;
                if friendly {
                    if say {
                        let _hold = progress::hold(false);
                        eprintln!(
                            "retex: building the {name} format for retex {} (once per version of retex and of TeX Live, a few seconds)",
                            env!("CARGO_PKG_VERSION")
                        );
                    }
                    progress::note(&format!("building the {name} format"));
                }
                let built = build_format(&name, &dir, opts);
                if friendly {
                    progress::note("");
                }
                match built {
                    Ok(d) => {
                        // The files as they are now: the build may have
                        // downloaded some (own-tree mode).
                        let key = format_key(&name, args.pdftex);
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::fs::write(&key_path, &key);
                        if say {
                            let _hold = progress::hold(false);
                            eprintln!(
                                "retex: format built in {:.1} s",
                                started.elapsed().as_secs_f64()
                            );
                        }
                        d
                    }
                    Err(e) => {
                        // A build cancelled (or interrupted) while it
                        // builds the format is a cancelled build, not a
                        // broken format.
                        let cancelled = opts
                            .cancel
                            .as_ref()
                            .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
                            || retex_engine::INTERRUPT.load(std::sync::atomic::Ordering::Relaxed);
                        if cancelled {
                            eprintln!(
                                "retex: the build was cancelled while it built the {name} format"
                            );
                            return Err(CANCELLED);
                        }
                        report::fatal(&e);
                        return Err(1);
                    }
                }
            }
        };
        if let Err(e) = engine.load_format(&data) {
            report::fatal(&format!("cannot load format {}: {e}", path.display()));
            return Err(1);
        }
        // The interaction mode is the option's, or the default: retex's
        // formats are built in batch mode, while TeX Live's store
        // errorstopmode (observed: `luatex -fmt=luatex` stops at an error).
        engine.err.interaction = opts.interaction;
        format_path = Some(path);
        if opts.pdftex {
            watch_languages(&mut engine);
        }
    }
    // Default mode: what shell commands print (minted's `which pygmentize`)
    // goes to the log, not to the terminal.
    if friendly
        && let Some(lua) = engine.lua.clone()
        && let Err(e) = lua.run(&mut engine, b"=[retex]", QUIET_EXECUTE.as_bytes())
    {
        eprintln!("retex: {e}");
    }
    // makeindex (imakeidx), latexminted (minted) and pygmentize (minted 2)
    // commands of the shell escape run in process in the default mode; in
    // the compatibility mode the installed programs run, as with lualatex,
    // but where no program can be started.
    retex_lua::set_command_hook((friendly || cfg!(target_os = "wasi")).then(command_hook));
    // `-lua=FILE`: an initialization script, run before the job starts.
    if let Some(file) = &args.lua_init {
        // Not found as given, the script is looked for in LUATEXDIR
        // (LuaTeX manual, "Using LuaTeX").
        let read = std::fs::read(file).or_else(|e| match std::env::var_os("LUATEXDIR") {
            Some(dir) if !dir.is_empty() => std::fs::read(std::path::Path::new(&dir).join(file)),
            _ => Err(e),
        });
        let code = match read {
            Ok(c) => c,
            Err(e) => {
                report::fatal(&format!(
                    "cannot open the Lua initialization script {file}: {e}"
                ));
                return Err(1);
            }
        };
        if let Some(lua) = engine.lua.clone()
            && let Err(e) = lua.run(&mut engine, format!("=[{file}]").as_bytes(), &code)
        {
            report::fatal(&format!("{file}: {e}"));
            return Err(1);
        }
    }
    // PDF output to <jobname>.pdf (the job name is known once the first
    // file is read, so the backend resolves its path lazily).
    // With auxiliary files under `.retex/`, the PDF still goes to the
    // current directory.
    let pdf_dir = (args.output_dir.is_none() && opts.output_dir.is_some())
        .then(|| std::path::PathBuf::from("."));
    // The SyncTeX file goes next to the PDF.
    engine.synctex.dir = pdf_dir.clone();
    // A PDF/X's print checks place their findings through SyncTeX: its
    // records are kept in memory when the document did not ask for them.
    let sources = friendly && pdfx::sources_wanted(args);
    engine.synctex.in_memory = sources && args.synctex.is_none();
    engine.synctex.keep_copy = sources;
    // An embedded build's output directory is its temporary one, retex's
    // own too (`\include{chapters/one}` then works there), and so is the
    // worker's folder for the job, `.retex/worker-<job>` (#74).
    engine.files.private_output_dir = pdf_dir.is_some() || args.embedded || args.serve;
    // The job may write anywhere in it, although `.retex` starts with a
    // dot (markdown makes its cache there).
    if engine.files.private_output_dir
        && let Some(k) = &engine.kpse
    {
        k.borrow_mut()
            .set_private_directory(opts.output_dir.as_deref());
    }
    // minted 2's commands are answered in process (`minted2.rs`), and its
    // test of the shell escape passes (retex-engine's `PACKAGE_ADDITIONS`).
    engine.minted2_in_process = (friendly || cfg!(target_os = "wasi")) && !minted2::external();
    // Variable TrueType fonts' outlines are lualatex's, in both modes:
    // with every point rounded on its own, the strokes came out a little
    // lighter than lualatex's (#60).
    engine.spec_font_outlines = false;
    engine.embedded = args.embedded;
    engine.backend = Some(Box::new(LazyPdf {
        inner: None,
        pdf_dir,
        tidy: friendly,
        converted: converted(args),
        font_list: args
            .output_format
            .is_some_and(crate::cmdline::OutputFormat::is_odf),
    }));
    if let Some(hook) = hook {
        // LaTeX's \document: the preamble is over.
        engine.snapshot_cs = engine.hash.lookup(b"document");
        engine.snapshot_hook = Some(hook);
    }
    // The figure cache (`docs/design/figure-cache.md`): on in the default
    // mode (a replayed picture writes nothing to the log, which the
    // compatibility mode keeps as LuaTeX's).
    let figures = match std::env::var("RETEX_FIGURES").as_deref() {
        Ok("off") => retex_engine::figures::FigureMode::Off,
        Ok("stats") => retex_engine::figures::FigureMode::Stats,
        Ok("verify") => retex_engine::figures::FigureMode::Verify,
        Ok("on") => retex_engine::figures::FigureMode::On,
        _ if friendly && !args.ini => retex_engine::figures::FigureMode::On,
        _ => retex_engine::figures::FigureMode::Off,
    };
    if figures != retex_engine::figures::FigureMode::Off {
        engine.figures.mode = figures;
        engine.figures.report = std::env::var_os("RETEX_FIGURES").is_some();
        engine.figures.cs = Some(engine.hash.lookup_or_insert(b"tikzpicture"));
        engine.figures.end_cs = Some(engine.hash.lookup_or_insert(b"endtikzpicture"));
        let dir = cache_dir().join("figures");
        trim_figure_cache(&dir);
        engine.figures.dir = Some(dir);
    }
    if args.mode == Mode::Explain {
        let names: Vec<Vec<u8>> = args.explain.iter().map(|n| n.as_bytes().to_vec()).collect();
        engine.watch_definitions(&names);
        let args = args.clone();
        engine.snapshot_cs = engine.hash.lookup(b"document");
        engine.snapshot_hook = Some(Box::new(move |e| print_descriptions(e, &args)));
    }
    retex_engine::timing::mark("pass: format loaded");
    Ok((engine, format_path))
}

/// What a pass leaves once its engine has run (`run`).
pub(crate) fn finish_pass(
    args: &Args,
    mut engine: Box<Engine>,
    format_path: Option<std::path::PathBuf>,
    run: RunOutcome,
) -> Result<PassResult, u8> {
    // `retex explain` on a document without `\begin{document}`.
    if args.mode == Mode::Explain {
        print_descriptions(&mut engine, args);
    }
    let profile = engine.finish_profile();
    let symbols = args.symbols.then(|| symbols::record(&mut engine));
    retex_engine::timing::mark("pass: run finished");
    if let Some((file, line)) = engine.edit_request.take() {
        let editor = engine
            .kpse
            .as_ref()
            .and_then(|k| k.borrow().var_value("TEXEDIT"))
            .filter(|e| !e.is_empty());
        call_edit(editor.as_deref(), &String::from_utf8_lossy(&file), line);
    }
    retex_engine::timing::LUA.with(|a| a.report("Lua (\\directlua and \\luafunction)"));
    retex_engine::timing::FONTS.with(|a| a.report("font loading (define_font)"));
    let code = match run {
        _ if engine.cancelled => CANCELLED,
        RunOutcome::Ended | RunOutcome::Dumped => {
            if engine.err.history <= retex_engine::error::History::WarningIssued {
                0
            } else {
                1
            }
        }
        RunOutcome::Aborted => 1,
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
    let indexes = named_indexes(&mut engine, &job);
    let log = engine
        .files
        .log_name
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| format!("{job}.log"));
    let watched = engine.files.watched.iter().map(|p| normalize(p)).collect();
    let lua_read = engine.files.lua_read.iter().map(|p| normalize(p)).collect();
    let lua_written = engine
        .files
        .lua_written
        .iter()
        .map(|p| normalize(p))
        .collect();
    let images = engine
        .images
        .iter()
        .map(|i| preflight::ImageSource {
            obj: i.obj.max(0) as u32,
            path: i.name.clone(),
            file: i.source.as_ref().map(|s| s.0.clone()),
            line: i.source.as_ref().map(|s| s.1),
        })
        .collect();
    let languages = languages_asked(&engine);
    Ok(PassResult {
        languages,
        synctex: engine.synctex.kept.take(),
        images,
        format: format_path,
        watched,
        lua_read,
        lua_written,
        code,
        changed,
        written,
        job,
        read,
        diagnostics: engine.diagnostics.take().unwrap_or_default(),
        shown_errors: report::shown_errors(),
        prompted: engine.prompted,
        output: engine.output_written.take(),
        log,
        profile,
        tools: Vec::new(),
        symbols,
        indexes,
    })
}

/// The indexes of the index package that the pass wrote entries to,
/// besides the main one: their extensions, from `\newindex{tag}{in}{out}`.
/// The package writes the entries through the `.aux` file
/// (`\@writefile{tag}{\indexentry...}`) and keeps the extensions of
/// index `tag` in the macro `\idx@tag` (`in:out:counter`).
fn named_indexes(engine: &mut Engine, job: &str) -> Vec<(String, String)> {
    let aux = format!("{job}.aux");
    let tags: Vec<String> = {
        let sink = engine.written_sink.borrow();
        let Some((_, data)) = sink
            .iter()
            .find(|(p, _)| p.file_name().is_some_and(|n| n.to_string_lossy() == aux))
        else {
            return Vec::new();
        };
        let mut tags: Vec<String> = Vec::new();
        for line in String::from_utf8_lossy(data).lines() {
            if let Some((tag, rest)) = line
                .strip_prefix("\\@writefile{")
                .and_then(|r| r.split_once('}'))
                && rest.starts_with("{\\indexentry")
                && !tags.iter().any(|t| t == tag)
            {
                tags.push(tag.to_owned());
            }
        }
        tags
    };
    let mut out = Vec::new();
    for tag in tags {
        let name = format!("idx@{tag}");
        let Some(cs) = engine.hash.lookup(name.as_bytes()) else {
            continue;
        };
        let Some(m) = engine.eqtb.meaning(cs).mac.clone() else {
            continue;
        };
        let text =
            engine.print_to_string(|e| e.show_token_list(&m.tokens, 0, m.tokens.len(), i64::MAX));
        let text = String::from_utf8_lossy(&text);
        // The parameter text, then `->` and the replacement text.
        let Some((_, body)) = text.split_once("->") else {
            continue;
        };
        let mut parts = body.split(':');
        let (Some(input), Some(output)) = (parts.next(), parts.next()) else {
            continue;
        };
        let ok = |e: &str| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric());
        // The main index is makeindex's usual run.
        if ok(input) && ok(output) && (input, output) != ("idx", "ind") {
            out.push((input.to_owned(), output.to_owned()));
        }
    }
    out
}
