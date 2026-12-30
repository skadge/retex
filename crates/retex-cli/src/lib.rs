#![doc = include_str!("../doc/lib.md")]

use std::process::ExitCode;

mod a11y;
#[doc(hidden)]
pub mod alloc;
mod bib;
mod buildprogress;
#[cfg(feature = "download")]
mod bundle;
mod bundles;
mod category;
mod checks;
mod cmdline;
mod codec;
mod config;
mod console;
mod convert;
mod describe;
mod driver;
mod embed;
mod explain;
mod fontlist;
mod formats;
pub mod guide;
mod identity;
mod index;
mod jobfiles;
mod json;
mod latexmkrc;
mod lazypdf;
mod lsp;
mod mainfile;
mod minted;
mod minted2;
mod options;
mod packages;
#[cfg(unix)]
mod pages;
mod pass;
mod patched_texts;
mod pdfout;
mod pdfx;
mod preflight;
mod prepare;
mod profile;
mod progress;
mod report;
mod sandbox;
mod serve;
mod setup;
#[cfg(any(unix, target_os = "wasi"))]
mod snapinputs;
#[cfg(unix)]
mod snapshot;
#[cfg(not(any(unix, target_os = "wasi")))]
#[path = "snapshot_none.rs"]
mod snapshot;
#[cfg(target_os = "wasi")]
#[path = "snapshot_wasm.rs"]
mod snapshot;
mod symbols;
mod texlive;
mod tools;
mod uptodate;
mod usage;
mod watch;
mod weboptions;
mod worker;
mod worker_client;

/// Reading SyncTeX data ([`Document::synctex`]): the `retex-synctex`
/// crate.
pub use retex_synctex as synctex;

/// The document of a batch of fragments and the reading of its results
/// ([`Worker::fragments`]): the `retex-fragments` crate, for hosts that
/// build the document themselves (with the WebAssembly module, say).
pub use retex_fragments as fragments;

pub use embed::{
    CancelToken, Category, Check, CheckSection, CheckStatus, Diagnostic, Document, Error, Fix,
    Identity, Image, Markdown, Outcome, Outputs, PdfX, PdfxRule, PrintCheck, Progress,
    RenderOptions, Retex, Severity, ShellEscape, SvgOptions, clean, render_pdf,
};
pub use weboptions::{Layout, PageReferences, WebOptions};
pub use worker_client::{
    BuildCanceller, BuildHandle, BuildRequest, Confinement, DEFAULT_FRAGMENTS_TIMEOUT, Downloads,
    Fragment, FragmentMode, Sandbox, Typeset, Worker, WorkerConfig,
};

use cmdline::{Args, Mode, parse_args};
use driver::Driver;
use jobfiles::{aux_dir, first_line, remembered_identity};
use pass::run_pass;
use retex_engine::Engine;
use retex_engine::error::Interaction;
use retex_engine::init::Options;
use setup::{JOB_SETTINGS, JobSettings, configured_shell_escape, max_expansions, start_int_params};
use usage::{CREDITS, USAGE, install_man_page, kernel_name, version_text};

/// The directory where retex keeps its own format files.
pub(crate) fn cache_dir() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("RETEX_CACHE") {
        return d.into();
    }
    // The platform's cache directory: `%LOCALAPPDATA%` on Windows,
    // `~/Library/Caches` on macOS, `$XDG_CACHE_HOME` or `~/.cache` elsewhere.
    let var = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
    let platform = if cfg!(windows) {
        var("LOCALAPPDATA").map(std::path::PathBuf::from)
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| std::path::Path::new(&h).join("Library/Caches"))
    } else {
        var("HOME").map(|h| std::path::Path::new(&h).join(".cache"))
    };
    let base = var("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .or(platform)
        .unwrap_or_else(std::env::temp_dir);
    base.join("retex").join(env!("CARGO_PKG_VERSION"))
}

/// The directory of the TeX Live package databases (and, later, trees)
/// retex keeps, shared by its versions: `texlive` beside the version
/// directories of the cache, or inside `RETEX_CACHE` when it is set.
pub(crate) fn texlive_cache() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("RETEX_CACHE") {
        return std::path::Path::new(&d).join("texlive");
    }
    let dir = cache_dir();
    dir.parent().unwrap_or(&dir).join("texlive")
}

/// `--luaonly`: runs the Lua script given as the first remaining argument,
/// with the others in its `arg` table, as `texlua` does.
fn run_lua_only(args: &Args) -> ExitCode {
    let Some(script) = args.rest.first() else {
        eprintln!("retex: no script file given");
        return ExitCode::from(1);
    };
    let code = match std::fs::read(script) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("retex: cannot open {script}: {e}");
            return ExitCode::from(1);
        }
    };
    let opts = Options::default();
    let mut engine = Engine::new(&opts, Box::new(std::io::stdout()));
    engine.set_luatex_version(texlive::luatex_version());
    if let Some(k) = texlive::kpathsea() {
        engine.kpse = Some(retex_kpath::shared(k));
    }
    let host = match retex_lua::LuaTexHost::attach(&mut engine) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("retex: cannot initialize Lua: {e}");
            return ExitCode::from(1);
        }
    };
    if args.socket != Some(false)
        && let Err(e) = host.enable_socket()
    {
        eprintln!("retex: socket: {e}");
    }
    if args.safer {
        let _ = host.make_safer();
    }
    let _ = host.set_script_args(script, &args.rest[1..]);
    // A shebang line is skipped, as Lua's standalone interpreter does.
    let code = if code.starts_with(b"#") {
        let nl = code.iter().position(|&b| b == b'\n').unwrap_or(code.len());
        let mut c = b"--".to_vec();
        c.extend_from_slice(&code[nl..]);
        c
    } else {
        code
    };
    let Some(lua) = engine.lua.clone() else {
        return ExitCode::from(1);
    };
    match lua.run(&mut engine, format!("=[{script}]").as_bytes(), &code) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("retex: {e}");
            ExitCode::from(1)
        }
    }
}

/// The stack size of the thread that runs the engine. TeX's procedures
/// recurse over nested boxes (shipping out, copying, freeing), and boxes
/// can nest deeper than the main thread's stack allows: LuaTeX ships out
/// 20000 nested boxes. The memory is only reserved; pages are used as
/// the stack grows.
const ENGINE_STACK: usize = 256 << 20;

/// Where bugs are reported.
pub(crate) const ISSUES: &str = "https://gitlab.com/severin-lemaignan/retex/-/issues";

/// Reports a panic as what it is, a bug in retex, and how to report it;
/// the program then ends with status 101.
fn panic_hook(info: &std::panic::PanicHookInfo) {
    // A panic in a library on a damaged file, reported as an error in it.
    if retex_image::panic_is_contained() {
        return;
    }
    if console::interactive() {
        eprint!("\r\x1b[2K");
    }
    let payload = info.payload();
    let msg = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic".to_owned());
    let place = info
        .location()
        .map(|l| format!(" ({}:{})", l.file(), l.line()))
        .unwrap_or_default();
    eprintln!("retex: internal error: {msg}{place}");
    eprintln!(
        "retex: this is a bug in retex {VERSION}; please report it at {ISSUES}, with the document \
         (or the smallest part of it that shows the bug) and the command line"
    );
    let trace = std::backtrace::Backtrace::capture();
    if trace.status() == std::backtrace::BacktraceStatus::Captured {
        eprintln!("{trace}");
    } else {
        eprintln!("retex: RUST_BACKTRACE=1 shows where it happened");
    }
}

/// For a program that embeds retex and runs [`Worker`]s from its own
/// executable ([`WorkerConfig::program`]): whether this process was
/// started as one of the worker's processes, and then what retex's
/// command line returns. Call it first in `main`:
///
/// ```no_run
/// fn main() -> std::process::ExitCode {
///     if let Some(code) = retex::worker_entry() {
///         return code;
///     }
///     // ... the program itself
/// #   std::process::ExitCode::SUCCESS
/// }
/// ```
pub fn worker_entry() -> Option<ExitCode> {
    std::env::var_os(worker::CHILD_VAR).map(|_| cli_main())
}

/// The `retex` program: runs the command line of this process and
/// returns its exit status.
pub fn cli_main() -> ExitCode {
    std::panic::set_hook(Box::new(panic_hook));
    alloc::watch_huge_pages();
    let engine = std::thread::Builder::new()
        .name("main".to_owned())
        .stack_size(ENGINE_STACK)
        .spawn(|| {
            snapshot::ENGINE_THREAD_PROCESS.store(
                retex_kpath::process_id(),
                std::sync::atomic::Ordering::Relaxed,
            );
            run_main()
        });
    match engine.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        Ok(Err(panic)) => std::panic::resume_unwind(panic),
        // No thread: run here.
        Err(_) => run_main(),
    }
}

/// The WebAssembly module's current directory: `PWD`, when the host sets
/// it. A WASI program starts in `/` and its host has no call to change
/// that; wasi-libc keeps the current directory of `chdir` for Rust's and
/// Lua's file functions alike, so relative names (the main file, `\input`,
/// the outputs, `.retex/`) are taken from `PWD` from here on. A `PWD` that
/// is no directory leaves the build in `/`, with a warning.
#[cfg(target_os = "wasi")]
fn enter_pwd() {
    let Some(dir) = std::env::var_os("PWD").filter(|d| !d.is_empty()) else {
        return;
    };
    if let Err(e) = std::env::set_current_dir(&dir) {
        eprintln!(
            "retex: PWD: cannot change to {}: {e}",
            std::path::Path::new(&dir).display()
        );
    }
}

fn run_main() -> ExitCode {
    #[cfg(target_os = "wasi")]
    enter_pwd();
    install_man_page();
    let invoked_as = std::env::args()
        .next()
        .map(|a| {
            std::path::Path::new(&a)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    // `retex lsp`, with the options clients add (`--stdio`).
    if raw.first().is_some_and(|a| a == "lsp") && raw[1..].iter().all(|a| a.starts_with("--")) {
        return lsp::run();
    }
    if !cmdline::tex_program(&invoked_as) {
        match raw.first().map(String::as_str) {
            Some("config") => return config::run(&raw[1..]),
            Some("packages") => return packages::run(&raw[1..]),
            Some("prepare") => return prepare::run(&raw[1..]),
            #[cfg(feature = "download")]
            Some("bundle") => return bundle::run(&raw[1..]),
            #[cfg(not(feature = "download"))]
            Some("bundle") => {
                eprintln!(
                    "retex bundle: this retex is built without package downloads (the cargo \
                     feature `download`), which making a bundle needs"
                );
                return ExitCode::from(2);
            }
            Some("worker") if raw.len() == 1 => return worker::run(),
            Some("check") if raw.len() > 1 => return preflight::run(&raw[1..]),
            _ => {}
        }
    }
    let command = cmdline::subcommand(&mut raw, &invoked_as);
    let mut args = match parse_args(raw.into_iter()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("retex: {e}");
            return ExitCode::from(2);
        }
    };
    // Run as `pdflatex` or `pdftex` (a link), the pdfTeX identity, with
    // the format of that name.
    if let Some(fmt) = cmdline::pdftex_program(&invoked_as) {
        args.pdftex = true;
        if args.fmt.is_none() && !args.ini {
            args.fmt = Some(fmt.to_owned());
        }
    }
    // The default mode runs a document written for pdflatex in the pdfTeX
    // identity (docs/design/pdftex-compat.md, phase 8).
    if !cmdline::tex_program(&invoked_as)
        && !args.ini
        && !args.compat
        && args.fmt.is_none()
        && command.is_none()
        && args.mode == Mode::Typeset
        && let Some(first) = args.rest.first().filter(|f| !f.starts_with(['\\', '&']))
    {
        let main = std::path::Path::new(first);
        if let Some(signal) = identity::choose(main) {
            args.pdftex = true;
            args.chosen_identity = Some(signal.located());
        } else if let Some(why) = remembered_identity(&args)
            && identity::may_rerun(main)
        {
            // An earlier build ran again as pdflatex.
            args.pdftex = true;
            args.chosen_identity = Some(why);
        }
    }
    if let Some(c) = command
        && args.mode == Mode::Typeset
    {
        args.mode = c;
    }
    if let Some(first) = args.rest.first().filter(|f| !f.starts_with(['\\', '&'])) {
        explain::set_main_file(first);
    }
    if let Some(dir) = args.output_dir.as_deref().filter(|d| *d != ".") {
        explain::set_output_dir(Some(dir));
    }
    console::set_color_choice(args.color);
    console::set_links(args.hyperlinks, args.hyperlink_format.clone());

    for w in &args.warnings {
        eprintln!("retex: {w}");
    }
    match args.mode {
        Mode::Typeset | Mode::Profile | Mode::Explain => {}
        Mode::Credits => {
            print!("{CREDITS}");
            return ExitCode::SUCCESS;
        }
        Mode::LuaHashChars => {
            // Lua 5.3's LUAI_HASHLIMIT.
            let luatex = texlive::luatex_version();
            println!(
                "This is retex, Version {} (LuaTeX {}.{}.0 compatible)",
                env!("CARGO_PKG_VERSION"),
                luatex / 100,
                luatex % 100
            );
            println!(" Number of bits used by the hash function (retex): 5");
            return ExitCode::SUCCESS;
        }
        Mode::LuaCOnly => {
            return match retex_lua::luac(&args.rest) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("retex: {e}");
                    ExitCode::from(1)
                }
            };
        }
        Mode::LuaOnly => return run_lua_only(&args),
    }
    if args.shell_escape.is_none() {
        args.shell_escape = configured_shell_escape(&args);
    }
    let _ = JOB_SETTINGS.set(JobSettings {
        progname: args.progname.clone(),
        cnf_lines: args.cnf_lines.clone(),
        safer: args.safer,
        socket: args.socket.unwrap_or(args.shell_escape == Some(1)),
    });
    // As with LuaTeX, TEXMF_OUTPUT_DIRECTORY stands for -output-directory
    // when the option is not given (only from the environment, not
    // texmf.cnf).
    if args.output_dir.is_none() {
        args.output_dir = std::env::var("TEXMF_OUTPUT_DIRECTORY")
            .ok()
            .filter(|d| !d.is_empty());
    }
    let request = texlive::request(&args);
    if args.version {
        println!("{}", version_text(request));
        return ExitCode::SUCCESS;
    }
    if args.help {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.list_formats {
        print!("{}", cmdline::list_formats_text());
        return ExitCode::SUCCESS;
    }
    // Invoked as luatex/lualatex or pdflatex (e.g. by l3build or latexmk), or with
    // --passes=1: classic single-pass behaviour.
    let classic = cmdline::tex_program(&invoked_as) || args.ini;
    // Default mode: a quiet terminal and readable diagnostics. Classic
    // invocations and --compat=lualatex show LuaTeX's exact output; a
    // worker's child keeps the default mode with an engine named, as
    // builds in process do (#85), and so does a program that asks for
    // records, which LuaTeX's output has none of (#120).
    let records = args.message_format == Some(report::Format::Json);
    let friendly = !classic && (!args.compat || args.serve || records);
    report::configure(report::Config {
        // `-file-line-error`, which editors' build recipes pass, asks
        // for `file:line:` messages.
        format: args.message_format.unwrap_or(if args.file_line_error {
            report::Format::Short
        } else {
            report::Format::Human
        }),
        quiet: args.quiet,
        verbose: args.verbose,
        no_clear: args.no_clear,
        notify: args.notify,
    });
    if let Some(file) = &args.log_file {
        if !friendly {
            eprintln!("retex: --log-file needs the default output mode (not --compat or -ini)");
            return ExitCode::from(2);
        }
        if let Err(e) = report::set_log_file(file) {
            eprintln!("retex: cannot write {file}: {e}");
            return ExitCode::from(2);
        }
    }
    let profiling = args.mode == Mode::Profile;
    if profiling && !friendly {
        eprintln!(
            "retex: `retex profile` runs in the default output mode (not with --compat or -ini)"
        );
        return ExitCode::from(2);
    }
    if args.interactive && args.watch {
        eprintln!("retex: --watch never stops at errors; --interactive is ignored");
    }
    if args.stacks.is_some() && !profiling {
        eprintln!("retex: --stacks needs `retex profile`");
    }
    if args.mode == Mode::Explain {
        if !friendly {
            eprintln!(
                "retex: `retex explain` runs in the default output mode (not with --compat or -ini)"
            );
            return ExitCode::from(2);
        }
        return run_explain(args);
    }
    // Without a document, LuaTeX asks for one at a `**` prompt; the default
    // mode says how to call retex instead.
    if friendly && args.rest.is_empty() {
        eprintln!("Usage: retex [options] file.tex\nTry `retex --help` for the options.");
        return ExitCode::from(2);
    }
    // The default mode checks the document first: LuaTeX's messages for a
    // missing file or one that is no TeX at all do not say so.
    if friendly
        && let Some(first) = args.rest.first().filter(|f| !f.starts_with(['\\', '&']))
        && let Some(d) = mainfile::check(first, |name| {
            texlive::kpathsea()?.find_file(name, retex_kpath::FileFormat::Tex)
        })
    {
        report::early(&d);
        return ExitCode::from(1);
    }
    // The TeX Live of the run, in both modes (downloaded packages are
    // found in both); only the default mode reports it.
    let request = match request {
        Ok(r) => r,
        Err(e) => {
            eprintln!("retex: {e}");
            return ExitCode::from(2);
        }
    };
    {
        match texlive::select(request) {
            Ok(s) => {
                if friendly {
                    for w in texlive::warnings(&s) {
                        report::early(&retex_engine::diag::Diagnostic::new(
                            retex_engine::diag::Severity::Warning,
                            w,
                        ));
                    }
                    if args.verbose {
                        eprintln!("retex: {s}");
                    }
                }
                texlive::set(s);
                let policy = texlive::decide_policy(args.offline);
                {
                    use std::io::IsTerminal;
                    texlive::allow_prompt(texlive::may_prompt(
                        friendly,
                        report::config().format == report::Format::Json,
                        args.interaction,
                        std::io::stdin().is_terminal() && std::io::stderr().is_terminal(),
                    ));
                }
                texlive::enable_top_up();
                // The progress line from here: making retex's own tree
                // downloads packages, shown under it.
                if friendly {
                    if let Some(f) = args.rest.first().filter(|f| !f.starts_with(['\\', '&'])) {
                        progress::set_document(f);
                    }
                    progress::enable();
                }
                // No TeX Live installed, or another year asked for:
                // retex's own tree, made on first use. When it cannot
                // be made, one readable error, before the progress line
                // and kpathsea's own messages.
                if let Err(d) = texlive::prepare_own_tree() {
                    progress::suspend();
                    report::early(&d);
                    return ExitCode::from(1);
                }
                if args.verbose
                    && friendly
                    && let Some(f) = args.rest.first().filter(|f| !f.starts_with(['\\', '&']))
                    && let Some(line) = identity::describe(std::path::Path::new(f))
                {
                    eprintln!("retex: {line}");
                }
                if args.verbose {
                    eprintln!("retex: package downloads: {}", policy.describe());
                    if let Some(l) = texlive::tree().as_ref().and_then(texlive::downloaded_line) {
                        eprintln!("retex: {l}");
                    }
                }
            }
            Err(e) => {
                eprintln!("retex: {e}");
                return ExitCode::from(2);
            }
        }
    }
    // The default mode builds only what is not up to date.
    let recorded = friendly && uptodate::applies(&args);
    if recorded {
        uptodate::note_environment();
        if !args.force && uptodate::reuse(&args) {
            return ExitCode::SUCCESS;
        }
        uptodate::forget(&args);
    }
    // Snapshots need the default output mode: a resumed pass does not
    // repeat the preamble's terminal output.
    let snapshots = friendly && !profiling && std::env::var_os("RETEX_NO_SNAPSHOT").is_none();
    if args.serve {
        serve::enable();
    }
    let mut driver = Driver::new(args, friendly, classic, profiling);
    driver.recorded = recorded;
    driver.watch = driver.args.watch && friendly && !profiling;
    // A program restarted by `--watch` (the preamble changed).
    if driver.watch
        && let Some(c) = std::env::var_os(watch::CHANGED_VAR)
    {
        driver.restarted = true;
        console::title_saved();
        driver.changed = Some(c.into()).filter(|c: &std::path::PathBuf| !c.as_os_str().is_empty());
    }
    if friendly {
        if let Some(f) = driver
            .args
            .rest
            .first()
            .filter(|f| !f.starts_with(['\\', '&']))
        {
            progress::set_document(f);
        }
        progress::enable();
        progress::start_pass(1, "");
    }
    // The worker's child process has its own cancel (`serve.rs`).
    if !serve::enabled() {
        console::handle_interrupts();
    }
    console::building(true);
    let code = driver.run(snapshots);
    console::building(false);
    console::end_if_interrupted();
    if let Some(summary) = driver.profile.take() {
        print_profile(&driver.args, &summary);
    }
    if !driver.watch {
        return ExitCode::from(code);
    }
    // Without a snapshot (it was not taken), each build runs completely.
    loop {
        match watch::wait(&watch::Stamps::of(&driver.inputs)) {
            watch::Event::Changed(p) => driver.changed = Some(p),
            #[cfg(unix)]
            watch::Event::Enter => watch::restart(None),
            #[cfg(not(unix))]
            watch::Event::Enter => {
                driver.changed = None;
                driver.restarted = true;
            }
        }
        driver.new_build();
        console::building(true);
        driver.run(snapshots);
        console::building(false);
        console::end_if_interrupted();
    }
}

/// retex's version as `--version` shows it: the crate's version, and for
/// a development build (a Git checkout not at the version's tag) the
/// commit, as `2.3.0+154be04` (see `build.rs`).
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), env!("RETEX_BUILD"));

/// `retex explain NAME… [doc.tex]`: runs the preamble of the document
/// (or of a minimal `article` document) and describes the names at
/// `\begin{document}`, or at the end of a document without one.
fn run_explain(mut args: Args) -> ExitCode {
    let (names, doc) = describe::split_args(&args.rest);
    let mut scratch = None;
    match doc {
        Some(d) => {
            if let Some(diag) = mainfile::check(&d, |_| None) {
                report::early(&diag);
                return ExitCode::from(1);
            }
            args.rest = vec![d];
        }
        None => {
            let dir =
                std::env::temp_dir().join(format!("retex-explain-{}", retex_kpath::process_id()));
            let _ = std::fs::create_dir_all(&dir);
            args.rest = vec!["\\documentclass{article}\\begin{document}\\end{document}".to_owned()];
            args.job_name = Some("retex-explain".to_owned());
            args.output_dir = Some(dir.to_string_lossy().into_owned());
            scratch = Some(dir);
        }
    }
    args.explain = names;
    let opts = Options {
        ini: false,
        pdftex: false,
        eight_bit: false,
        interaction: Interaction::NonStop,
        job_name: args.job_name.clone(),
        output_dir: match &args.output_dir {
            Some(d) => Some(d.into()),
            None if !args.no_aux_dir => aux_dir(&args),
            None => None,
        },
        first_line: first_line(&args.rest),
        file_line_error: args.file_line_error,
        epoch: Some(
            retex_engine::clock::source_date_epoch().unwrap_or_else(retex_engine::clock::now),
        ),
        utc: args.utc,
        shell_escape: args.shell_escape.unwrap_or(2),
        shell_in_process: args.shell_in_process && args.shell_escape == Some(2),
        line_lengths: (79, 79, 50),
        halt_on_error: false,
        output_comment: None,
        int_params: start_int_params(&args, false),
        cancel: None,
        max_expansions: max_expansions(&args),
    };
    // The descriptions are printed, and the process ends, at
    // `\begin{document}` (see `run_pass`).
    let r = run_pass(&args, &opts, Box::new(std::io::sink()), true, None);
    if let Some(dir) = scratch {
        let _ = std::fs::remove_dir_all(dir);
    }
    ExitCode::from(r.map_or_else(|c| c, |r| r.code))
}

/// Prints the descriptions of `retex explain` and ends the process: 0
/// if every name is defined, else 1.
pub(crate) fn print_descriptions(engine: &mut Engine, args: &Args) -> ! {
    let ds: Vec<_> = args
        .explain
        .iter()
        .map(|n| engine.describe(n.as_bytes()))
        .collect();
    let color = console::color_stdout();
    if report::config().format == report::Format::Json {
        for d in &ds {
            json::explain(d).emit();
        }
    } else {
        print!(
            "{}",
            console::ascii_if_needed(&describe::render(&ds, color, &kernel_name(args)))
        );
    }
    use std::io::Write;
    let _ = std::io::stdout().flush();
    if let Some(dir) = args
        .output_dir
        .as_deref()
        .filter(|_| args.job_name.as_deref() == Some("retex-explain"))
    {
        let _ = std::fs::remove_dir_all(dir);
    }
    let undefined = ds
        .iter()
        .any(|d| d.kind == retex_engine::describe::Kind::Undefined);
    std::process::exit(i32::from(undefined))
}

/// Prints the report of `retex profile` and writes `--stacks`.
fn print_profile(args: &Args, summary: &retex_engine::profile::Summary) {
    let kernel = kernel_name(args);
    let cx = profile::Context {
        document: args.rest.first().map_or("", String::as_str),
        kernel: &kernel,
    };
    let color = console::color_stdout();
    if report::config().format == report::Format::Json {
        json::profile(&profile::tables(summary, &kernel)).emit();
    } else {
        print!(
            "{}",
            console::ascii_if_needed(&profile::report(summary, &cx, color))
        );
    }
    if let Some(path) = &args.stacks
        && let Err(e) = std::fs::write(path, profile::collapsed_stacks(summary))
    {
        eprintln!("retex: {path}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::setup::InstalledTreeEnv;
    use super::setup::interaction;
    use super::*;

    /// The environment of the format build gives a variable set for the
    /// job (`TEXMFCNF` from an embedding program, #107). The name is the
    /// test's own: the job's variables are shared by the tests.
    #[test]
    fn job_variables_for_the_format_build() {
        use retex_kpath::Env;
        let name = "RETEX_TEST_INSTALLED_TREE_JOB_VAR";
        assert_eq!(InstalledTreeEnv.var(name), None);
        retex_kpath::set_job_var(name, Some("/job/cnf".to_owned()));
        assert_eq!(InstalledTreeEnv.var(name).as_deref(), Some("/job/cnf"));
        retex_kpath::set_job_var(name, None);
        assert_eq!(InstalledTreeEnv.var(name), None);
    }

    #[test]
    fn interaction_defaults() {
        let args = |a: &[&str]| cmdline::parse_args(a.iter().map(|s| (*s).to_owned())).unwrap();
        // Default mode: never waits, except with --interactive (not with
        // --watch); -interaction wins.
        assert_eq!(interaction(&args(&[]), true), Interaction::NonStop);
        assert_eq!(
            interaction(&args(&["--interactive"]), true),
            Interaction::ErrorStop
        );
        assert_eq!(
            interaction(&args(&["--interactive", "--watch"]), true),
            Interaction::NonStop
        );
        assert_eq!(
            interaction(&args(&["--watch", "-interaction=scrollmode"]), true),
            Interaction::Scroll
        );
        // Compatibility mode: as LuaTeX.
        assert_eq!(interaction(&args(&[]), false), Interaction::ErrorStop);
        assert_eq!(
            interaction(&args(&["-interaction=batchmode"]), false),
            Interaction::Batch
        );
        // A worker's child, whose stdin is the worker's requests (#85).
        assert_eq!(
            interaction(&args(&["--serve", "-interaction=errorstopmode"]), false),
            Interaction::NonStop
        );
    }
}
