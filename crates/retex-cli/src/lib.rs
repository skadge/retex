#![doc = include_str!("../doc/lib.md")]

use std::process::ExitCode;

mod a11y;
#[doc(hidden)]
pub mod alloc;
mod bib;
#[cfg(feature = "download")]
mod bundle;
mod bundles;
mod checks;
mod cmdline;
mod config;
mod console;
mod describe;
mod embed;
mod explain;
pub mod guide;
mod identity;
mod index;
mod json;
mod latexmkrc;
mod lsp;
mod mainfile;
mod minted;
mod minted2;
mod packages;
#[cfg(unix)]
mod pages;
mod pdfout;
mod pdfx;
mod preflight;
mod prepare;
mod profile;
mod progress;
mod report;
mod sandbox;
mod serve;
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
mod watch;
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
    CancelToken, Check, CheckSection, CheckStatus, Diagnostic, Document, Error, Fix, Identity,
    Image, Markdown, Outcome, Outputs, PdfX, PdfxRule, PrintCheck, Progress, RenderOptions, Retex,
    Severity, ShellEscape, SvgOptions, clean, render_pdf,
};
pub use worker_client::{
    BuildCanceller, BuildHandle, BuildRequest, Confinement, DEFAULT_FRAGMENTS_TIMEOUT, Downloads,
    Fragment, FragmentMode, Sandbox, Typeset, Worker, WorkerConfig,
};

use cmdline::{Args, Mode, parse_args};
use retex_engine::Engine;
use retex_engine::error::Interaction;
use retex_engine::init::{Options, Outcome as RunOutcome};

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
fn texlive_cache() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("RETEX_CACHE") {
        return std::path::Path::new(&d).join("texlive");
    }
    let dir = cache_dir();
    dir.parent().unwrap_or(&dir).join("texlive")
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

/// The answer `E` at an error, as web2c's TeX does it after the run: the
/// command `TEXEDIT` (by default `vi +%d '%s'`) runs through the shell
/// with `%d` replaced by the line number and `%s` by the file name (each
/// at most once; a second one is fatal, observed).
fn call_edit(editor: Option<&str>, file: &str, line: i32) {
    let editor = editor.unwrap_or("vi +%d '%s'");
    let mut cmd = String::new();
    let (mut line_done, mut file_done) = (false, false);
    let mut rest = editor;
    while let Some(i) = rest.find('%') {
        cmd.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let (done, value) = match after.as_bytes().first() {
            Some(b'd') => (&mut line_done, line.to_string()),
            Some(b's') => (&mut file_done, file.to_owned()),
            _ => {
                cmd.push('%');
                rest = after;
                continue;
            }
        };
        if *done {
            let program = std::env::args().next().unwrap_or_else(|| "retex".into());
            eprintln!(
                "{program}: fatal: call_edit: `%{}' appears twice in editor command: `{}'.",
                &after[..1],
                &after[1..]
            );
            std::process::exit(1);
        }
        *done = true;
        cmd.push_str(&value);
        rest = &after[1..];
    }
    cmd.push_str(rest);
    let (shell, flag) = if cfg!(windows) {
        ("cmd", "/C")
    } else {
        ("sh", "-c")
    };
    let _ = std::process::Command::new(shell)
        .arg(flag)
        .arg(&cmd)
        .status();
}

/// The shell escape mode set by the `shell_escape` variable of texmf.cnf
/// or the environment, used without a command-line option: `t`, `y` or
/// `1` (or any value starting so) enable it, `p` restricts it, anything
/// else disables it (observed with LuaTeX; `P` disables it).
fn configured_shell_escape(args: &Args) -> Option<u8> {
    let mut kopts = kpath_options(args.pdftex);
    kopts.cache_dir = Some(cache_dir().join("kpse"));
    if let Some(p) = &args.progname {
        kopts.progname = p.clone();
    }
    kopts.cnf_lines = args.cnf_lines.clone();
    let value = retex_kpath::Kpathsea::new(kopts)
        .ok()?
        .var_value("shell_escape")?;
    Some(match value.bytes().next() {
        Some(b't' | b'y' | b'1') => 1,
        Some(b'p') => 2,
        _ => 0,
    })
}

/// kpathsea's options for the program of the identity: `pdflatex` (the
/// `pdftex` engine) or `lualatex` (`luahbtex`), whose `TEXINPUTS.progname`
/// and other variables texmf.cnf sets differently.
fn kpath_options(pdftex: bool) -> retex_kpath::Options {
    if pdftex {
        retex_kpath::Options::pdflatex()
    } else {
        retex_kpath::Options::lualatex()
    }
}

/// The process environment without the search paths a job may set
/// (`TEXINPUTS`, `LUAINPUTS`, ...): the formats in retex's cache are built
/// from the installed TeX tree, whatever the job that needed them. l3build,
/// for example, restricts `TEXINPUTS` to its sandbox. Other variables set
/// for the job ([`retex_kpath::set_job_var`]: `TEXMFCNF` from a program
/// embedding retex) come first, as with [`retex_kpath::ProcessEnv`].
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
        retex_kpath::job_var(name).or_else(|| std::env::var(name).ok())
    }
}

/// Creates an engine with kpathsea and Lua attached. With
/// `installed_tree`, kpathsea ignores the search paths of the environment
/// (see [`InstalledTreeEnv`]).
fn make_engine(opts: &Options, term: Box<dyn std::io::Write>, installed_tree: bool) -> Engine {
    let mut engine = Engine::new(opts, term);
    engine.set_luatex_version(texlive::luatex_version());
    retex_engine::timing::mark("create: engine");
    let mut kopts = kpath_options(opts.pdftex);
    kopts.cache_dir = Some(cache_dir().join("kpse"));
    // The job's own settings; formats in the cache are built without them.
    let job = JOB_SETTINGS.get().filter(|_| !installed_tree);
    if let Some(s) = job {
        if let Some(p) = &s.progname {
            kopts.progname = p.clone();
        }
        kopts.cnf_lines = s.cnf_lines.clone();
    }
    let kpse = if installed_tree {
        retex_kpath::Kpathsea::with_env(kopts, Box::new(InstalledTreeEnv))
    } else {
        retex_kpath::Kpathsea::new(kopts)
    };
    match kpse {
        Ok(mut k) => {
            set_line_lengths(&mut engine, &k);
            // LuaTeX sets TEXMF_OUTPUT_DIRECTORY from -output-directory,
            // which matters to the checks of openout_any.
            if let Some(d) = &opts.output_dir {
                k.set_output_directory(Some(d.to_string_lossy().into_owned()));
            }
            // The format of an own tree is made from it, with its
            // downloads; in top-up mode, from the system's files only.
            if !installed_tree || texlive::own_tree().is_some() || texlive::bundle_is_root() {
                texlive::install_hook(&mut k);
            }
            engine.kpse = Some(retex_kpath::shared(k));
        }
        Err(retex_kpath::Error::NoConfig(_)) => {
            eprintln!(
                "retex: no TeX Live found (no texmf.cnf): files are looked for in the current directory only"
            );
        }
        Err(e) => eprintln!("retex: kpathsea: {e}"),
    }
    retex_engine::timing::mark("create: kpathsea");
    match retex_lua::LuaTexHost::attach(&mut engine) {
        Ok(host) => {
            if let Err(e) = host.check_io_names() {
                eprintln!("retex: {e}");
            }
            if job.is_some_and(|s| s.safer)
                && let Err(e) = host.make_safer()
            {
                eprintln!("retex: -safer: {e}");
            }
            if job.is_some_and(|s| s.socket)
                && let Err(e) = host.enable_socket()
            {
                eprintln!("retex: socket: {e}");
            }
        }
        Err(e) => eprintln!("retex: cannot initialize Lua: {e}"),
    }
    engine
}

/// `-recorder`: writes `<job>.fls` (in the output directory), listing the
/// working directory and the files the job read and wrote, in LuaTeX's
/// format (`PWD`, `INPUT`, `OUTPUT` lines). Files that did not exist are
/// left out.
fn write_recorder(opts: &Options, r: &PassResult) {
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

/// Settings of the job from the command line that apply to every engine
/// it creates (not to the formats built for the cache).
struct JobSettings {
    /// `-progname`.
    progname: Option<String>,
    /// `-cnf-line`.
    cnf_lines: Vec<String>,
    /// `-safer`.
    safer: bool,
    /// luasocket's `socket` (`--socket`, or full shell escape without
    /// `--nosocket`).
    socket: bool,
}

static JOB_SETTINGS: std::sync::OnceLock<JobSettings> = std::sync::OnceLock::new();

/// Integer parameters set from the command line when the job starts (in
/// the default output mode if `friendly`).
fn start_int_params(args: &Args, friendly: bool) -> Vec<(u32, i32)> {
    use retex_engine::primitives_gen::assign_int as ip;
    let mut v = Vec::new();
    if let Some(f) = args.output_format {
        v.push((ip::OUTPUTMODE, i32::from(f != cmdline::OutputFormat::Dvi)));
    }
    if args.draftmode {
        v.push((ip::DRAFTMODE, 1));
    }
    if let Some(n) = args.synctex {
        v.push((
            ip::SYNCTEX,
            n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        ));
    } else if friendly && pdfx::sources_wanted(args) {
        // Kept in memory (see `prepare_pass`).
        v.push((ip::SYNCTEX, 1));
    }
    v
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
    let mut kopts = retex_kpath::Options::lualatex();
    kopts.cache_dir = Some(cache_dir().join("kpse"));
    if let Ok(k) = retex_kpath::Kpathsea::new(kopts) {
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
    match lua.run(&mut engine, script, &code) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("retex: {e}");
            ExitCode::from(1)
        }
    }
}

const CREDITS: &str = "\
retex: a TeX engine in Rust, compatible with LuaTeX 1.22 and 1.24 (lualatex),
written from tex.web, etex.ch, mf.web, LuaTeX's documentation and the
observed behaviour of LuaTeX. Released under CC0.

LuaTeX, whose behaviour retex reproduces, is a ConTeXt community project
by Hans Hagen, Hartmut Henkel, Taco Hoekwater, Luigi Scarso and others.
TeX was written by Donald E. Knuth; e-TeX by Peter Breitenlohner and the
NTS team. Lua is by Roberto Ierusalimschy, Waldemar Celes and Luiz Henrique
de Figueiredo.
";

/// Builds format `name` from `name.ini` into the cache directory.
/// `base` supplies the job's date.
/// What a format of retex's cache is made from: the path, size and time
/// of the TeX installation's files that go into it. Another TeX Live, or
/// an update of the LaTeX kernel, makes the format again.
fn format_key(name: &str, pdftex: bool) -> String {
    // A change of how retex makes formats (not only of the files) makes
    // them again: bump with such a change.
    const REVISION: u32 = 1;
    // As the format is built: in the installed tree, whatever the job's
    // search paths.
    let mut kopts = kpath_options(pdftex);
    kopts.cache_dir = Some(cache_dir().join("kpse"));
    let Ok(mut kpse) = retex_kpath::Kpathsea::with_env(kopts, Box::new(InstalledTreeEnv)) else {
        return String::new();
    };
    let mut key = format!("retex format revision {REVISION}\n");
    for file in [
        "latex.ltx".to_owned(),
        "expl3.ltx".to_owned(),
        "language.dat".to_owned(),
        ini_file(name),
    ] {
        let Some(path) = kpse.find_file(&file, retex_kpath::FileFormat::Tex) else {
            continue;
        };
        let (size, time) = std::fs::metadata(&path)
            .map(|m| {
                let time = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                (m.len(), time)
            })
            .unwrap_or_default();
        key.push_str(&format!("{} {size} {time}\n", path.display()));
    }
    // The languages of pdflatex's format, which grow with the packages
    // of patterns downloaded.
    if pdftex && let Some((dat, _)) = pdftex_languages(&mut kpse) {
        key.push_str(&format!(
            "languages {:016x}\n",
            retex_engine::files::content_hash(dat.as_bytes())
        ));
    }
    key
}

/// The `language.dat` of a format of the pdfTeX identity in a tree that
/// is a bundle or retex's own (`texlive::tree_is_generated`), and the
/// languages it leaves out: pdfTeX loads patterns only when it builds a
/// format, and the tree's `language.dat` lists every language of TeX
/// Live, also those of packages not installed. The format is built with
/// the installed ones; a document that asks for another has its package
/// downloaded and the format built again ([`Driver::missing_languages`]).
/// `None` for an installed TeX Live, whose `language.dat` lists its own
/// languages.
fn pdftex_languages(
    kpse: &mut retex_kpath::Kpathsea,
) -> Option<(String, Vec<retex_texlive::generated::LeftOut>)> {
    if !texlive::tree_is_generated() {
        return None;
    }
    let path = kpse.find_file("language.dat", retex_kpath::FileFormat::Tex)?;
    let dat = std::fs::read_to_string(path).ok()?;
    let installed = texlive::installed_packages();
    Some(retex_texlive::generated::installed_languages(&dat, |p| {
        installed.contains(p)
    }))
}

/// The languages pdflatex's format was built without, by the names of
/// their `\l@<name>`, for the pass about to run in `engine`.
static LEFT_OUT: std::sync::Mutex<Vec<retex_texlive::generated::LeftOut>> =
    std::sync::Mutex::new(Vec::new());

/// Looks for the TeX file `name` in the installed tree with the download
/// hook: when the run downloads packages, the package that has it is
/// installed. Whether it is found.
fn fetch_tex_file(name: &str, pdftex: bool) -> bool {
    fetch_file(name, retex_kpath::FileFormat::Tex, pdftex)
}

/// As [`fetch_tex_file`], for a file of `format`.
fn fetch_file(name: &str, format: retex_kpath::FileFormat, pdftex: bool) -> bool {
    let mut kopts = kpath_options(pdftex);
    kopts.cache_dir = Some(cache_dir().join("kpse"));
    let Ok(mut k) = retex_kpath::Kpathsea::with_env(kopts, Box::new(InstalledTreeEnv)) else {
        return false;
    };
    texlive::install_hook(&mut k);
    k.find_file(name, format).is_some()
}

/// Makes `engine` (of the pdfTeX identity, its format loaded) watch for
/// the languages its format was built without ([`pdftex_languages`]).
fn watch_languages(engine: &mut Engine) {
    let left = engine
        .kpse
        .as_ref()
        .and_then(|k| pdftex_languages(&mut k.borrow_mut()))
        .map(|(_, l)| l)
        .unwrap_or_default();
    engine
        .hash
        .watch(left.iter().map(|l| format!("l@{}", l.name).into_bytes()));
    *LEFT_OUT.lock().unwrap_or_else(|e| e.into_inner()) = left;
}

/// The languages left out of the format that the pass in `engine` asked
/// for (see [`watch_languages`]).
fn languages_asked(engine: &Engine) -> Vec<retex_texlive::generated::LeftOut> {
    let left = LEFT_OUT.lock().unwrap_or_else(|e| e.into_inner());
    engine
        .hash
        .watched()
        .iter()
        .filter_map(|n| {
            let name = n.strip_prefix(b"l@")?;
            left.iter().find(|l| l.name.as_bytes() == name).cloned()
        })
        .collect()
}

/// The file a format is made from: `<name>.ini`, except for the plain
/// `pdftex` format, which TeX Live makes from `pdfetex.ini`.
fn ini_file(name: &str) -> String {
    match name {
        "pdftex" => "pdfetex.ini".to_owned(),
        _ => format!("{name}.ini"),
    }
}

fn build_format(name: &str, dir: &std::path::Path, base: &Options) -> Result<Vec<u8>, String> {
    let dir = &std::path::absolute(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Built in a directory of its own, then moved into place: another
    // retex that builds the same format at the same time (the first runs
    // after an update) never reads a format being written.
    let build = dir.join(format!(".build-{name}-{}", retex_kpath::process_id()));
    std::fs::create_dir_all(&build).map_err(|e| format!("{}: {e}", build.display()))?;
    let result = build_format_in(name, dir, &build, base);
    for ext in ["log", "fmt"] {
        let file = format!("{name}.{ext}");
        let _ = std::fs::rename(build.join(&file), dir.join(&file));
    }
    let _ = std::fs::remove_dir_all(&build);
    result
}

/// The macro expansions without progress after which a pass stops
/// (`--max-expansions`, else `RETEX_MAX_EXPANSIONS`; 0: no limit).
fn max_expansions(args: &Args) -> u64 {
    args.max_expansions
        .or_else(|| {
            std::env::var("RETEX_MAX_EXPANSIONS")
                .ok()
                .and_then(|v| v.trim().parse().ok())
        })
        .unwrap_or(retex_engine::loops::DEFAULT_MAX_EXPANSIONS)
}

/// Builds the format `name` in the directory `dir`, writing it and its
/// log to the directory `out`.
fn build_format_in(
    name: &str,
    dir: &std::path::Path,
    out: &std::path::Path,
    base: &Options,
) -> Result<Vec<u8>, String> {
    let opts = Options {
        ini: true,
        pdftex: base.pdftex,
        eight_bit: base.eight_bit,
        interaction: Interaction::Batch,
        job_name: Some(name.to_owned()),
        output_dir: Some(out.to_path_buf()),
        first_line: ini_file(name),
        file_line_error: false,
        epoch: base.epoch,
        utc: base.utc,
        shell_escape: base.shell_escape,
        shell_in_process: base.shell_in_process,
        line_lengths: (79, 79, 50),
        halt_on_error: false,
        output_comment: None,
        int_params: Vec::new(),
        // A format build that does not end can be cancelled, as the
        // job's pass can.
        cancel: base.cancel.clone(),
        max_expansions: base.max_expansions,
    };
    let mut engine = make_engine(&opts, Box::new(std::io::sink()), true);
    // Where the format's macros are defined, for `retex profile` and
    // `retex explain`.
    engine.record_origins();
    // The current directory is first on the search path: build where the
    // job's own files (an unpacked latex.ltx, say) cannot be picked up.
    // pdfTeX's format in a bundle or an own tree: with the languages of
    // the installed packages, from a `language.dat` in the directory of
    // the build, found first.
    let mut cwd_build = dir;
    if opts.pdftex
        && let Some((dat, left)) = engine
            .kpse
            .as_ref()
            .and_then(|k| pdftex_languages(&mut k.borrow_mut()))
        && !left.is_empty()
    {
        std::fs::write(out.join("language.dat"), dat)
            .map_err(|e| format!("{}: {e}", out.display()))?;
        cwd_build = out;
    }
    let cwd = std::env::current_dir().ok();
    let _ = std::env::set_current_dir(cwd_build);
    let outcome = engine.run();
    if let Some(cwd) = cwd {
        let _ = std::env::set_current_dir(cwd);
    }
    if outcome != RunOutcome::Dumped {
        return Err(format!(
            "building the {name} format failed; see {}",
            dir.join(format!("{name}.log")).display()
        ));
    }
    for d in format_findings(name, &mut engine) {
        report::early(&d);
    }
    std::fs::read(out.join(format!("{name}.fmt"))).map_err(|e| e.to_string())
}

/// The warnings about a format just built: a token list a job starts
/// with that holds a macro whose expansion never ends (LaTeX's
/// `\everyjob` with `\q_no_value` from a file not found), with the files
/// the build looked for and did not find.
fn format_findings(name: &str, engine: &mut Engine) -> Vec<retex_engine::diag::Diagnostic> {
    let found = engine.job_start_loops();
    let missing = &engine.missing_files;
    found
        .into_iter()
        .map(|f| {
            let mut d = retex_engine::diag::Diagnostic::new(
                retex_engine::diag::Severity::Warning,
                format!("the {name} format is broken: {f}"),
            );
            d.notes.push(
                "every document then begins with the error \"Macro ... expands to itself\""
                    .to_owned(),
            );
            if !missing.is_empty() {
                d.notes.push(format!(
                    "files the format build looked for and did not find: {}",
                    missing.join(", ")
                ));
            }
            d.help.push(
                "install the TeX Live packages of those files (a bundle must have them), \
                 then build the format again (remove it from retex's cache)"
                    .to_owned(),
            );
            d
        })
        .collect()
}

/// The file of a document's auxiliary directory that keeps the identity
/// an earlier build chose after a failure in LuaTeX's (`pdflatex`, then
/// the reason on the next line).
const IDENTITY_FILE: &str = "identity";

/// The reason an earlier build of the document ran in the pdfTeX identity
/// ([`IDENTITY_FILE`]). Only a build that keeps its auxiliary files in
/// `.retex/` remembers it: with `--no-aux-dir` or `-output-directory`
/// the directory is neither read nor created (#95).
fn remembered_identity(args: &Args) -> Option<String> {
    if !remembers_identity(args) {
        return None;
    }
    let text = std::fs::read_to_string(aux_dir_path(args)?.join(IDENTITY_FILE)).ok()?;
    let mut lines = text.lines();
    (lines.next()? == "pdflatex").then(|| lines.next().unwrap_or("").to_owned())
}

/// The directory for the auxiliary files of the job in the default mode:
/// `.retex/<job>-<hash>`, where the hash identifies the main file by its
/// absolute path (one directory per document, kept from build to build).
/// `None` if the main file cannot be determined from the command line.
/// The directory is created, with a `.gitignore` in `.retex/`.
fn aux_dir(args: &Args) -> Option<std::path::PathBuf> {
    let dir = aux_dir_path(args)?;
    std::fs::create_dir_all(&dir).ok()?;
    // Keep the directory out of version control.
    let ignore = std::path::Path::new(".retex").join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "*\n");
    }
    Some(dir)
}

/// Whether a build reads and writes [`IDENTITY_FILE`]: only one whose
/// auxiliary files go to `.retex/`.
fn remembers_identity(args: &Args) -> bool {
    !args.no_aux_dir && args.output_dir.is_none()
}

/// The path of [`aux_dir`], which is not created.
fn aux_dir_path(args: &Args) -> Option<std::path::PathBuf> {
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
    Some(Path::new(".retex").join(aux_dir_name(&abs, &job)))
}

/// The name of the directory under `.retex/` of job `job` of the main
/// file `abs` (an absolute, canonical path): `<job>-<hash>`.
pub(crate) fn aux_dir_name(abs: &std::path::Path, job: &str) -> String {
    let hash = retex_engine::files::content_hash(abs.to_string_lossy().as_bytes());
    format!("{job}-{:08x}", hash as u32)
}

/// The `--help` text.
const USAGE: &str = "\
retex: compiles LaTeX documents to PDF, a drop-in for lualatex

Usage: retex [options] file.tex
       retex profile [options] file.tex     where the time goes
       retex explain '\\name'... [file.tex]   what commands are, where defined
       retex packages list|which|install|update|prune   downloaded packages
       retex bundle LIST [--locked]         an archive of TeX Live packages
       retex prepare                        the formats, before the first build
       retex config [--global] KEY [VALUE]  settings (packages.download)
       retex check --pdfx=x-4 FILE.pdf     PDF/X conformance and print checks

Examples:
  retex paper.tex                compile, with as many passes as needed
  retex --watch paper.tex        rebuild on every change
  retex -file-line-error paper.tex   one line per message, for editors
  retex explain '\\section'       what \\section is, and where it comes from

Build:
  --watch                rebuild whenever a file the document uses changes
  --no-clear             with --watch: do not clear the screen for a rebuild
  --notify               with --watch: notify when errors appear or are fixed
  --open                 open the PDF in the viewer after the first good build
  --accessible           a tagged, accessible PDF (PDF/UA-2) with LaTeX's
                         tagging, and checks of what screen readers need
  --output-intent=NAME   a PDF/X's printing condition: a registered name
                         (FOGRA39, the default; FOGRA51, GRACoL, SWOP, ...)
                         or a CMYK ICC profile (FILE.icc)
  --bleed=LENGTH         a PDF/X's bleed (3mm): the page becomes the
                         TrimBox, the BleedBox is larger by LENGTH
  --crop-marks           crop marks on a PDF/X's pages, outside the bleed
  --no-black-overprint   a PDF/X's black text under 12 pt and black lines
                         under 2 pt knock out (default: they overprint)
  --passes=N             at most N passes (1: a single run, as lualatex)
  --max-expansions=N     stop a pass after N macro expansions without a
                         command or a line of input, an endless loop
                         (default: 100000000; 0: no limit)
  --interactive          stop at errors and ask, as TeX does on a terminal
                         (default: report every error and go on)
  -halt-on-error         stop at the first error
  -shell-escape          allow \\write18 and os.execute (default: restricted;
                         -no-shell-escape: never)
  --socket               luasocket's socket module for the document's Lua
                         (default: with -shell-escape only; --nosocket:
                         never)
  -synctex=1             write <job>.synctex.gz for editors and viewers
  -output-format=FMT     pdf (default), dvi, svg (one SVG file), odp (an
                         OpenDocument presentation), odt (an OpenDocument
                         text document), html, md (Markdown and a
                         directory of pictures), docx (a Word document)
                         or pptx (a PowerPoint presentation; these six
                         experimental);
                         pdf-x4, pdf-x1a (a PDF/X for the press), pdf-ua
                         (an accessible PDF, as --accessible); pdf,pdf-x4:
                         the PDF and the PDF/X (<job>.pdf-x4.pdf) at once
  --html-assets=files    HTML: fonts, images and pictures as files in
                         <job>_files/ (default: inline, in the page)
  --html-split=chapter   HTML: a page per chapter (section: per section
                         too; default: none, one page)
  --html-raster-above=SIZE  HTML: SVG pictures larger than SIZE as PNG
                         or JPEG images (default: 500k; none: never)
  --overlays=slides      odp, pptx: a slide per page of a beamer frame
                         (default: animations, one slide per frame)
  --list-formats         list the output formats and exit
  -draftmode             typeset without writing the PDF
  --draft-images         images as framed boxes with their names (graphicx's
                         draft option): faster builds, a smaller PDF
  --tl=YEAR              the TeX Live year (default: the installed TeX
                         Live's; another year, or none installed: retex's
                         own tree of the year, downloaded as needed)
  --offline              never download missing TeX Live packages
                         (default: ask on a terminal, download without
                         one; `retex config packages.download` sets it)
Files:
  -output-directory=DIR  write all output files to DIR
  -jobname=NAME          name of the output files
  --no-aux-dir           auxiliary files next to the document
                         (default: .retex/<job>-<hash>/)
  --no-latexmkrc         leave out the latexmkrc next to the document
                         (its $makeindex, $bibtex, $biber and ensure_path)
  --texinputs=PATH       TeX's search path for this build, as TEXINPUTS
                         (./style//: searches style/, then the default)
  -recorder              list the files read and written in <job>.fls
Messages:
  -q, --quiet            only errors (and the summary of a failed build)
  --verbose              every warning in full, the passes and tools run
  --message-format=FMT   human (default); short: one line per message,
                         file:line:col: error: ... (also -file-line-error);
                         json: JSON Lines on stdout, for tools
  --symbols              with json: the document's commands, labels,
                         citations and sections, for editors
  --color=WHEN           auto (default: on a terminal), always, never
  --hyperlinks=WHEN      clickable locations and files: auto (on terminals
                         known to support them), always, never
  --hyperlink-format=F   where a location opens: file (default), vscode,
                         vscodium, cursor, textmate, macvim, kitty, or a
                         template with {path}, {line}, {column}
Commands:
  --stacks=FILE          with `profile`: also write the samples as
                         collapsed stacks, for flame graph tools
Compatibility:
  --compat=lualatex      behave as lualatex: LuaTeX's output, aux files next
                         to the document (also under the name lualatex or
                         luatex, then with one pass)
  --compat=pdflatex      behave as pdflatex: pdfTeX's primitives, 8-bit
                         input and pdflatex's format; its PDF and output
                         (also under the name pdflatex or pdftex)
  -interaction=MODE      batchmode, nonstopmode, scrollmode, errorstopmode
  -ini, -fmt=NAME        build or use a format
  -lua=FILE, -safer      a Lua initialization script; no Lua that runs
                         programs or opens files
  --luaonly FILE ARGS    run a Lua script (like texlua)
  -v, --version, -h, --help

Every luatex option is accepted (see `man retex`); those with no meaning
for retex (-kpathsea-debug, -mktex, ...) are ignored. Options may be
abbreviated, and a value may follow as the next argument.

Environment: NO_COLOR, CLICOLOR_FORCE, RETEX_HINTS=0|all, RETEX_CACHE,
RETEX_TL=YEAR, RETEX_OFFLINE=1, RETEX_REPOSITORY, RETEX_MAX_EXPANSIONS=N,
SOURCE_DATE_EPOCH, and TeX Live's variables (TEXINPUTS, ...). Debugging:
RETEX_TIMING=1, RETEX_DEBUG_PASSES=1, RETEX_DEBUG_EXPANSIONS=1, RETEX_NO_SNAPSHOT=1,
RETEX_CHECKPOINT_MS=N (the least time between page checkpoints of --watch).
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
#[derive(Default)]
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
    /// The errors shown while the job ran (at terminal prompts, as they
    /// happened), this pass and earlier ones.
    shown_errors: Vec<report::ErrorKey>,
    /// Whether the pass read from the terminal.
    prompted: bool,
    /// The output file: name, pages, bytes.
    output: Option<(String, u32, u64)>,
    /// The log file name.
    log: String,
    /// Further files the job depends on (images), for `--watch`.
    watched: Vec<std::path::PathBuf>,
    /// The format file loaded, for `-recorder`.
    format: Option<std::path::PathBuf>,
    /// What the profiler found (`retex profile`).
    profile: Option<retex_engine::profile::Summary>,
    /// The errors and warnings of the tools run after the pass (BibTeX,
    /// makeindex).
    tools: Vec<retex_engine::diag::Diagnostic>,
    /// The `symbols` record (`--symbols`).
    symbols: Option<String>,
    /// The SyncTeX records kept in memory, for the places of the PDF/X's
    /// print checks.
    synctex: Option<Vec<u8>>,
    /// The further indexes of the index package: the extensions of their
    /// entries and of the index makeindex makes.
    indexes: Vec<(String, String)>,
    /// The images the job saved: object number, file, source line.
    images: Vec<preflight::ImageSource>,
    /// The languages the job asked for that its format (pdflatex's, in a
    /// tree of retex's own or a bundle) was built without.
    languages: Vec<retex_texlive::generated::LeftOut>,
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
static PDFTEX_PROBE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether that pass has met such an error.
static PDFTEX_PROBE_FAILED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The diagnostics of the pass that [`on_progress`] has looked at.
static PDFTEX_PROBE_SEEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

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

/// `os.execute` that writes the command's output to the log (default
/// output mode). Without shell escape, `os.execute` and `io.popen` are not
/// there, and nothing changes.
/// The commands of the shell escape retex runs in process: makeindex
/// ([`index::command_hook`]), latexminted ([`minted::command`]) and
/// minted 2's ([`minted2::command`]).
fn command_hook() -> retex_lua::CommandHook {
    let index = index::command_hook();
    std::rc::Rc::new(move |c: &retex_lua::Command| {
        minted::command(c)
            .or_else(|| minted2::command(c))
            .or_else(|| index(c))
    })
}

const QUIET_EXECUTE: &str = "
local execute, popen = os.execute, os.retex_popen_all
os.retex_popen_all = nil
if execute and popen then
  os.execute = function(cmd)
    if cmd == nil then return execute() end
    local f = popen(cmd)
    if not f then return execute(cmd) end
    local out = f:read('a')
    if out and #out > 0 then texio.write_nl('log', out) end
    return f:close()
  end
  os.retex_tool_output = function(out)
    if #out > 0 then texio.write_nl('log', out) end
  end
end
";

/// Runs one pass of the job.
fn run_pass(
    args: &Args,
    opts: &Options,
    term: Box<dyn std::io::Write>,
    friendly: bool,
    hook: Option<retex_engine::snapshot::Hook>,
) -> Result<PassResult, u8> {
    let (mut engine, format_path) = prepare_pass(args, opts, term, friendly, hook)?;
    // The browser's snapshot continues from here (`snapshot_wasm.rs`).
    #[cfg(target_os = "wasi")]
    snapshot::pass_started(&mut engine, &format_path);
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
                if friendly {
                    {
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
                        if friendly {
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
        && let Err(e) = lua.run(&mut engine, "=[retex]", QUIET_EXECUTE.as_bytes())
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
            && let Err(e) = lua.run(&mut engine, file, &code)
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
fn finish_pass(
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
    /// What the profiler found (`retex profile`).
    profile: Option<retex_engine::profile::Summary>,
    /// `--watch`: the file whose change started this build.
    changed: Option<std::path::PathBuf>,
    /// `--watch`: whether the program restarted for this build.
    restarted: bool,
    /// `--watch`: the page after which this build resumed (0: at
    /// `\begin{document}`), if it did.
    resumed: Option<u32>,
    /// `--watch`: the errors of the last build.
    previous_errors: Option<usize>,
    /// `--open`: whether the viewer was started.
    opened: bool,
    /// Whether the checks of the written PDF found errors that fail the
    /// build: those of `--accessible`, and a PDF/X that could not be made.
    output_errors: bool,
    /// The packages of hyphenation patterns downloaded for the languages
    /// of this run, or tried ([`Driver::missing_languages`]).
    languages_tried: Vec<String>,
    /// The font packages downloaded for fonts asked for by name in this
    /// build ([`Driver::missing_fonts`]), or tried.
    fonts_tried: Vec<String>,
}

impl Driver {
    /// Whether the build was cancelled: by the library's token, or by
    /// the process's interrupt flag (a worker's signal).
    fn cancel_requested(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        retex_engine::INTERRUPT.load(Relaxed)
            || self.args.cancel.as_ref().is_some_and(|c| c.load(Relaxed))
    }

    /// A driver for the job of `args`, in the default output mode if
    /// `friendly`, a single pass if `classic` and not asked otherwise.
    fn new(args: Args, friendly: bool, classic: bool, profiling: bool) -> Driver {
        // The build's own search path, for the lookups of this job only
        // (an embedding program runs one build at a time).
        retex_kpath::set_job_var("TEXINPUTS", job_texinputs(&args));
        let mut preludes: Vec<String> = odf_prelude(&args).into_iter().collect();
        preludes.extend(a11y::prelude(&args).map(str::to_owned));
        preludes.extend(args.preludes.iter().cloned());
        let wrapped = prelude_first_line(&args, &preludes);
        let opts = Options {
            ini: args.ini,
            pdftex: args.pdftex,
            eight_bit: args.eight_bit,
            interaction: interaction(&args, friendly),
            job_name: wrapped
                .as_ref()
                .map_or_else(|| args.job_name.clone(), |o| o.1.clone()),
            output_dir: match &args.output_dir {
                Some(d) => Some(d.into()),
                // External programs (-shell-escape) expect LuaTeX's file
                // layout: auxiliary files stay next to the document.
                None if friendly && !args.no_aux_dir && args.shell_escape != Some(1) => {
                    aux_dir(&args)
                }
                None => None,
            },
            first_line: wrapped.map_or_else(|| first_line(&args.rest), |o| o.0),
            file_line_error: args.file_line_error,
            // One date for all passes.
            epoch: Some(
                retex_engine::clock::source_date_epoch().unwrap_or_else(retex_engine::clock::now),
            ),
            utc: args.utc,
            shell_escape: args.shell_escape.unwrap_or(2),
            shell_in_process: args.shell_in_process && args.shell_escape == Some(2),
            line_lengths: (79, 79, 50),
            halt_on_error: args.halt_on_error,
            output_comment: args.output_comment.clone(),
            int_params: start_int_params(&args, friendly),
            cancel: args.cancel.clone(),
            max_expansions: max_expansions(&args),
        };
        // A profile is of one pass, with the auxiliary files of the last
        // build.
        let max_passes = if profiling {
            1
        } else {
            args.passes
                .unwrap_or(if classic { 1 } else { DEFAULT_MAX_PASSES })
                .max(1)
        };
        Driver {
            args,
            opts,
            friendly,
            started: std::time::Instant::now(),
            max_passes,
            pass: 1,
            seen: Vec::new(),
            watch: false,
            inputs: Vec::new(),
            profile: None,
            changed: None,
            restarted: false,
            resumed: None,
            previous_errors: None,
            // A program restarted by `--watch` opened the viewer already.
            opened: std::env::var_os(watch::CHANGED_VAR).is_some(),
            output_errors: false,
            languages_tried: Vec::new(),
            fonts_tried: Vec::new(),
        }
    }
}

/// What the driver does after a pass.
enum Next {
    /// The job is over, with this exit code.
    Done(u8),
    /// Another pass is needed.
    Rerun,
    /// The build starts again from its first pass, in the pdfTeX
    /// identity ([`Driver::pdftex_rerun`]).
    Restart,
}

impl Driver {
    /// Runs the passes; returns the exit code. With `snapshots`, later
    /// passes resume from a snapshot taken at `\begin{document}` (see
    /// [`snapshot`]).
    fn run(&mut self, snapshots: bool) -> u8 {
        self.run_from(snapshots, None)
    }

    /// Runs the passes, the first already run if `first` is its result (a
    /// pass resumed from the browser's snapshot); returns the exit code.
    fn run_from(&mut self, mut snapshots: bool, mut first: Option<PassResult>) -> u8 {
        use std::sync::atomic::Ordering::Relaxed;
        if self.pass == 1 && first.is_none() {
            self.bibliography_first();
        }
        loop {
            let last_allowed = self.pass == self.max_passes;
            let buffer = Buffer::default();
            let result = if let Some(r) = first.take() {
                r
            } else {
                let term: Box<dyn std::io::Write> = if self.args.embedded {
                    // Embedded: the terminal output is the log's.
                    Box::new(std::io::sink())
                } else if last_allowed || !self.friendly {
                    // In compatibility mode every pass shows its output
                    // as it runs, as lualatex runs one after the other.
                    Box::new(std::io::BufWriter::new(std::io::stdout()))
                } else {
                    Box::new(buffer.clone())
                };
                let hook = (snapshots && self.pass == 1 && !last_allowed)
                    .then(|| snapshot::hook(self.clone()));
                PDFTEX_PROBE.store(self.may_rerun_as_pdftex(), Relaxed);
                PDFTEX_PROBE_FAILED.store(false, Relaxed);
                PDFTEX_PROBE_SEEN.store(0, Relaxed);
                let result = run_pass(&self.args, &self.opts, term, self.friendly, hook);
                PDFTEX_PROBE.store(false, Relaxed);
                let result = match result {
                    Ok(r) => r,
                    Err(code) => {
                        // No pass ran: the end of the build is still
                        // reported (#107).
                        report::ended_before_pass(code == CANCELLED);
                        return code;
                    }
                };
                if snapshot::is_resumed() {
                    // A pass resumed from a snapshot: the process holding
                    // the snapshot decides what comes next.
                    snapshot::send_result(&result);
                }
                result
            };
            match self.after_pass(result, &buffer.0.borrow()) {
                Next::Done(code) => return code,
                Next::Rerun => {}
                Next::Restart => snapshots = false,
            }
        }
    }

    /// Before the first pass of a build: runs BibTeX or biber if their
    /// inputs changed since the last build, from the `.bcf` or `.aux`
    /// files it kept (a `.bib` file was edited), so that the first pass
    /// reads the new `.bbl` file instead of a pass being spent on the old
    /// one. Not for a single pass, nor without the files of a last build.
    /// The check after each pass stays: when the pass changes the tool's
    /// inputs (a new citation), the tool runs again. The diagnostics are
    /// reported after the pass, which reads the tool's transcript again.
    pub(crate) fn bibliography_first(&self) {
        if self.max_passes < 2 || self.opts.ini || self.cancel_requested() {
            return;
        }
        let job = self.opts.job_name.clone().or_else(|| {
            let main = self
                .args
                .rest
                .iter()
                .find(|a| !a.starts_with(['\\', '&']))?;
            let stem = std::path::Path::new(main).file_stem()?;
            Some(stem.to_string_lossy().into_owned())
        });
        let Some(job) = job else {
            return;
        };
        let dir = self
            .opts
            .output_dir
            .clone()
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        if !dir.join(format!("{job}.bcf")).is_file() && !dir.join(format!("{job}.aux")).is_file() {
            return;
        }
        let Some(mut kpse) = bib_kpathsea() else {
            return;
        };
        let commands = bib_commands(&self.args, &dir, &job, None);
        let units = bib::kept_units(&dir, &job);
        let _ = bib::update(&dir, &job, &mut kpse, &units, &commands);
        for unit in &units {
            let _ = bib::update(&dir, unit, &mut kpse, &[], &commands);
        }
    }

    /// The languages the pass asked for that pdflatex's format was built
    /// without (`pdftex_languages`): with downloads on, their packages
    /// are downloaded and the build starts again, the format built again
    /// with them; else a warning for each package.
    /// After a pass in which fontspec found no font of a family it was
    /// asked for by name (`\setmainfont{TeX Gyre Pagella}`): when
    /// downloads are on and the package database has a file of that
    /// family ([`texlive::font_file`]), its package is downloaded and the
    /// build starts again. Without downloads, the diagnostic names the
    /// package (`explain`).
    fn missing_fonts(&mut self, result: &PassResult) -> Option<Next> {
        if self.opts.pdftex || !texlive::downloads_enabled() || self.cancel_requested() {
            return None;
        }
        let mut names: Vec<String> = Vec::new();
        for name in result
            .diagnostics
            .iter()
            .filter_map(explain::fontspec_missing)
        {
            if !name.contains('.') && !names.contains(&name) {
                names.push(name);
            }
        }
        let mut fetched: Vec<(String, String)> = Vec::new();
        for name in names {
            let Some((file, package)) = texlive::font_file(&name) else {
                continue;
            };
            if self.fonts_tried.contains(&package) {
                continue;
            }
            self.fonts_tried.push(package.clone());
            let format = if file.to_ascii_lowercase().ends_with(".otf") {
                retex_kpath::FileFormat::OpenType
            } else {
                retex_kpath::FileFormat::TrueType
            };
            if fetch_file(&file, format, false) {
                fetched.push((name, package));
            }
        }
        if fetched.is_empty() {
            return None;
        }
        // The fonts' names are read again, with the new files.
        retex_font::names::NameDatabase::forget_shared();
        report::abandon_pass();
        if report::config().format == report::Format::Human {
            let _hold = progress::hold(false);
            let list: Vec<String> = fetched
                .iter()
                .map(|(name, package)| format!("{name} (`{package}`)"))
                .collect();
            eprintln!("retex: building again with the fonts {}", list.join(", "));
        }
        self.pass = 1;
        self.seen.clear();
        if self.friendly {
            progress::start_pass(1, "again with new fonts");
        }
        Some(Next::Restart)
    }

    fn missing_languages(&mut self, result: &mut PassResult) -> Option<Next> {
        if result.languages.is_empty() {
            return None;
        }
        // By package: its languages asked for, and a file it has.
        let mut packages: Vec<(String, Vec<String>, String)> = Vec::new();
        for l in &result.languages {
            match packages.iter_mut().find(|p| p.0 == l.package) {
                Some(p) => p.1.push(l.name.clone()),
                None => packages.push((l.package.clone(), vec![l.name.clone()], l.file.clone())),
            }
        }
        let new: Vec<&(String, Vec<String>, String)> = packages
            .iter()
            .filter(|p| !self.languages_tried.contains(&p.0))
            .collect();
        if !new.is_empty() && texlive::downloads_enabled() && !self.cancel_requested() {
            let mut fetched = Vec::new();
            for (package, names, file) in &new {
                self.languages_tried.push(package.clone());
                if fetch_tex_file(file, self.opts.pdftex) {
                    fetched.extend(names.iter().cloned());
                }
            }
            if !fetched.is_empty() {
                report::abandon_pass();
                if report::config().format == report::Format::Human {
                    let _hold = progress::hold(false);
                    eprintln!(
                        "retex: building the pdflatex format again, with the hyphenation \
                         patterns of {}",
                        fetched.join(", ")
                    );
                }
                self.pass = 1;
                self.seen.clear();
                if self.friendly {
                    progress::start_pass(1, "again with new hyphenation patterns");
                }
                return Some(Next::Restart);
            }
        }
        for (package, names, _) in &packages {
            let mut d = retex_engine::diag::Diagnostic::new(
                retex_engine::diag::Severity::Warning,
                format!(
                    "the pdflatex format has no hyphenation patterns for {}",
                    names.join(", ")
                ),
            );
            d.notes.push(format!(
                "pdfTeX loads hyphenation patterns only when it builds its format, and \
                 these are in the TeX Live package `{package}`, which is not installed"
            ));
            d.help.push(format!(
                "a build with package downloads allowed downloads `{package}` and builds \
                 the format again with it"
            ));
            result.diagnostics.push(d);
        }
        None
    }

    /// Prepares the driver for a new build (`--watch`).
    /// Why the build runs again in the pdfTeX identity, after its first
    /// pass in LuaTeX's stopped at an error that shows a document written
    /// for pdfTeX (docs/design/pdftex-compat.md, phase 8): in the default
    /// mode, for a document whose sources do not point to LuaTeX
    /// ([`identity::may_rerun`]). The reason names the error and where it
    /// is (`\pdfstrcmp undefined in LuaTeX, doc.tex:4`).
    fn pdftex_rerun(&self, result: &PassResult) -> Option<String> {
        if !self.may_rerun_as_pdftex() {
            return None;
        }
        let (why, d) = result
            .diagnostics
            .iter()
            .filter(|d| d.severity == retex_engine::diag::Severity::Error)
            .find_map(|d| identity::pdftex_failure(&d.message).map(|w| (w, d)))?;
        let file = d.file.as_deref().map(|f| f.strip_prefix("./").unwrap_or(f));
        Some(match (file, d.line) {
            (Some(f), Some(l)) => format!("{why}, {f}:{l}"),
            (Some(f), None) => format!("{why}, {f}"),
            _ => why,
        })
    }

    /// Whether an error of the coming pass that shows a document written
    /// for pdfTeX makes the build run again as pdflatex
    /// ([`Driver::pdftex_rerun`]).
    fn may_rerun_as_pdftex(&self) -> bool {
        // An engine named (`--compat`, a host's identity) is kept: its
        // errors are the document's under that engine (#86).
        if !self.friendly
            || self.args.compat
            || self.args.pdftex
            || self.args.ini
            || self.args.fmt.is_some()
            || self.pass != 1
            || self.watch
            || cfg!(target_family = "wasm")
        {
            return false;
        }
        self.args
            .rest
            .first()
            .filter(|f| !f.starts_with(['\\', '&']))
            .is_some_and(|main| identity::may_rerun(std::path::Path::new(main)))
    }

    fn new_build(&mut self) {
        self.pass = 1;
        self.seen.clear();
        self.started = std::time::Instant::now();
        self.restarted = false;
        self.resumed = None;
        if self.friendly {
            if report::config().verbose
                && let Some(s) = texlive::get()
            {
                eprintln!("retex: {s}");
            }
            progress::enable();
            let why = self
                .changed
                .as_ref()
                .map(|c| format!("{} changed", c.display()))
                .unwrap_or_default();
            progress::start_pass(1, &why);
            if report::config().format == report::Format::Json {
                let changed: Vec<String> = self
                    .changed
                    .iter()
                    .map(|c| c.display().to_string())
                    .collect();
                json::Object::new("build-started")
                    .strs("changed", &changed)
                    .emit();
            }
        }
    }

    /// What `--watch` says about this build.
    fn watch_build(&self) -> Option<report::WatchBuild> {
        self.watch.then(|| report::WatchBuild {
            document: self.args.rest.first().cloned().unwrap_or_default(),
            changed: self.changed.as_ref().map(|c| c.display().to_string()),
            resumed: self.resumed.map(|p| {
                if p == 0 {
                    "from \\begin{document}".to_owned()
                } else {
                    format!("from page {}", p + 1)
                }
            }),
            restarted: self.restarted,
            previous_errors: self.previous_errors,
        })
    }

    /// Decides what follows a pass; `buffered` is the terminal output of a
    /// pass that was not known to be the last.
    fn after_pass(&mut self, mut result: PassResult, buffered: &[u8]) -> Next {
        // A cancel's grace period ends with the pass (`--serve`).
        serve::pass_ended();
        if let Some(why) = self.pdftex_rerun(&result) {
            // Later builds start in the pdfTeX identity.
            if remembers_identity(&self.args)
                && let Some(dir) = aux_dir(&self.args)
            {
                let _ = std::fs::write(dir.join(IDENTITY_FILE), format!("pdflatex\n{why}\n"));
            }
            // Only the build as pdflatex is reported: what this pass
            // reported is forgotten, and errors it showed already are
            // said to be its own.
            let shown = report::abandon_pass();
            if self.friendly && shown > 0 && report::config().format == report::Format::Human {
                let _hold = progress::hold(false);
                let errors = if shown == 1 {
                    "the error above comes from LuaTeX's mode and is".to_owned()
                } else {
                    format!("the {shown} errors above come from LuaTeX's mode and are")
                };
                eprintln!("retex: building again as pdflatex ({why}); {errors} not counted");
            }
            self.args.pdftex = true;
            self.opts.pdftex = true;
            self.args.chosen_identity = Some(why);
            self.pass = 1;
            self.seen.clear();
            if self.friendly {
                progress::start_pass(1, "again as pdflatex");
            }
            return Next::Restart;
        }
        if let Some(next) = self.missing_languages(&mut result) {
            return next;
        }
        if let Some(next) = self.missing_fonts(&result) {
            return next;
        }
        // A cancelled build ends with this pass: no tools, no more passes.
        let cancelled = result.code == CANCELLED || self.cancel_requested();
        if cancelled {
            result.code = CANCELLED;
        }
        // An endless expansion (`retex_engine::loops`) would only repeat
        // in the next pass.
        let looped = result
            .diagnostics
            .iter()
            .any(|d| d.message.starts_with("Expansion loop"));
        let last_allowed = self.pass == self.max_passes || cancelled || looped;
        report::add_shown(&result.shown_errors);
        if result.profile.is_some() {
            self.profile = result.profile.take();
        }
        if let Some(s) = result.symbols.take() {
            json::set_symbols(s);
        }
        // Bibliography: run BibTeX when its inputs changed; a new .bbl
        // that differs from what the pass read calls for another pass.
        if self.max_passes > 1 && !cancelled {
            run_bibtex(&self.args, &self.opts, self.friendly, &mut result);
            run_makeindex(&self.args, &self.opts, self.friendly, &mut result);
        }
        let present = |d: &mut Driver, r: &PassResult, pass: u32| {
            explain::set_loaded(r.read.iter().map(|(p, _)| p.as_path()));
            if d.friendly {
                // The accessibility of a tagged PDF (`--accessible`, or a
                // document that turns tagging on).
                let mut tools = r.tools.clone();
                let mut accessibility = None;
                d.output_errors = false;
                if let Some((name, _, _)) = &r.output
                    && name.ends_with(".pdf")
                    && a11y::wanted(&d.args)
                {
                    let dir = std::path::Path::new(d.args.output_dir.as_deref().unwrap_or("."));
                    let main = d.args.rest.first().cloned().unwrap_or_default();
                    let (found, read) = a11y::check(&dir.join(name), &main, d.args.accessible);
                    accessibility = Some((name.clone(), read));
                    // Asked for with `--accessible`, a PDF screen readers
                    // cannot use fails the build; for a document that
                    // turns tagging on itself, the errors are reported.
                    d.output_errors = d.args.accessible
                        && found
                            .iter()
                            .any(|t| t.severity == retex_engine::diag::Severity::Error);
                    tools.extend(found);
                }
                // A PDF/X for the press (`-output-format=pdf-x4`, or a
                // document that claims to be one), from the finished PDF:
                // the summary gives the size of the file as rewritten.
                // With `-output-format=pdf,pdf-x4`, the PDF/X is a second
                // file and the PDF stays as it is.
                let mut output = r.output.clone();
                let mut also = None;
                let mut checks = None;
                let dir = std::path::Path::new(d.args.output_dir.as_deref().unwrap_or("."));
                if let Some((name, _, size)) = &mut output
                    && name.ends_with(".pdf")
                    && let Some(variant) = pdfx::wanted(&d.args, &dir.join(&*name))
                {
                    let main = d.args.rest.first().cloned().unwrap_or_default();
                    let path = dir.join(&*name);
                    let (found, made) = pdfx::make(&path, &variant, &d.args, &main);
                    d.output_errors |= found
                        .iter()
                        .any(|t| t.severity == retex_engine::diag::Severity::Error);
                    tools.extend(found);
                    if let Some(m) = made {
                        // What printers' preflight flags, in the source.
                        let sources = preflight::Sources {
                            synctex: r.synctex.clone(),
                            images: r.images.clone(),
                            pages: m.pages.clone(),
                        };
                        let checked = preflight::checked(&m.data, &sources, &main);
                        if let Some(v) = retex_pdfx::Variant::parse(&variant) {
                            let file = m
                                .path
                                .file_name()
                                .map(|f| f.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let summary = preflight::Summary::new(&file, &m.data, v, &checked);
                            if report::config().format == report::Format::Json {
                                json::print_checks(&summary, &checked.findings);
                            }
                            checks = Some(summary);
                        }
                        tools.extend(checked.diagnostics);
                        if m.path == path {
                            *size = m.data.len() as u64;
                        } else {
                            let file = m
                                .path
                                .file_name()
                                .map(|f| f.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            also = Some((file, m.data.len() as u64));
                        }
                    }
                }
                let (errors, _) = report::present(
                    &r.diagnostics,
                    &tools,
                    &report::Outcome {
                        output: output.as_ref(),
                        also,
                        kept: kept_output(&d.args, r),
                        dir: d.args.output_dir.clone().unwrap_or_else(|| ".".to_owned()),
                        log: &r.log,
                        seconds: d.started.elapsed().as_secs_f64(),
                        passes: pass,
                        watch: d.watch_build(),
                        checks,
                        accessibility,
                        identity: d.args.chosen_identity.as_deref(),
                        cancelled: r.code == CANCELLED,
                    },
                );
                d.previous_errors = Some(errors);
                if d.args.open && errors == 0 && !d.opened {
                    d.opened = true;
                    if let Some((name, _, _)) = &r.output {
                        open_viewer(
                            &std::path::Path::new(d.args.output_dir.as_deref().unwrap_or("."))
                                .join(name),
                        );
                    }
                }
                progress::expect_pages(r.output.as_ref().map_or(0, |o| o.1));
            }
        };
        let done = |d: &mut Driver, r: &PassResult| {
            // Files the build writes (.aux, .toc, ...) are not watched:
            // the passes rerun until they settle, and their last writes
            // could land after the build ends (a needless rebuild).
            d.inputs = r
                .read
                .iter()
                .map(|(p, _)| p)
                .filter(|p| !r.written.iter().any(|(w, _)| w == *p))
                .cloned()
                .collect();
            d.inputs.extend(r.watched.iter().cloned());
            if d.args.recorder {
                write_recorder(&d.opts, r);
            }
            // The tools' errors fail the build too, in the default mode
            // (lualatex's exit status is its own, whatever BibTeX or
            // makeindex report).
            let tool_errors = d.friendly
                && (d.output_errors
                    || r.tools
                        .iter()
                        .any(|t| t.severity == retex_engine::diag::Severity::Error));
            if !d.friendly {
                for t in &r.tools {
                    report::plain(t);
                }
            }
            Next::Done(if tool_errors { r.code.max(1) } else { r.code })
        };
        if last_allowed {
            svg_output(&self.args, &mut result);
            present(self, &result, self.pass);
            return done(self, &result);
        }
        let oscillating = !result.changed.is_empty() && self.seen.contains(&result.written);
        if result.changed.is_empty() || oscillating {
            // This pass is final: show its output.
            svg_output(&self.args, &mut result);
            if !self.args.embedded {
                use std::io::Write;
                let _ = std::io::stdout().write_all(buffered);
                let _ = std::io::stdout().flush();
            }
            if oscillating {
                let msg = format!(
                    "auxiliary files do not converge ({}); stopping after pass {}",
                    result
                        .changed
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    self.pass
                );
                if self.friendly {
                    report::build_note(msg);
                } else {
                    eprintln!("retex: {msg}");
                }
            }
            present(self, &result, self.pass);
            return done(self, &result);
        }
        if result.prompted {
            // The pass asked questions on the terminal: another pass
            // would ask them again. Fix the errors, then run again.
            svg_output(&self.args, &mut result);
            present(self, &result, self.pass);
            progress::clear();
            eprintln!(
                "retex: pass {} stopped for questions, so no further pass ran; the references \
                 may be undefined until the next run",
                self.pass
            );
            return done(self, &result);
        }
        // The PDF of this pass, complete, while the next pass runs (an
        // editor shows it as a draft).
        if report::config().format == report::Format::Json
            && let Some((name, pages, _)) = &result.output
        {
            json::Object::new("draft")
                .num("pass", Some(f64::from(self.pass)))
                .str("output", name)
                .num("pages", Some(f64::from(*pages)))
                .emit();
        }
        self.seen.push(result.written);
        self.pass += 1;
        let changed = result
            .changed
            .iter()
            .map(|p| {
                p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>()
            .join(", ");
        progress::expect_pages(result.output.as_ref().map_or(0, |o| o.1));
        let why = rerun_reason(&result.changed);
        if report::config().format == report::Format::Json {
            json::Object::new("pass")
                .num("pass", Some(f64::from(self.pass)))
                .strs(
                    "reason",
                    &result
                        .changed
                        .iter()
                        .map(|p| {
                            let cwd = std::env::current_dir().unwrap_or_default();
                            p.strip_prefix(&cwd).unwrap_or(p).display().to_string()
                        })
                        .collect::<Vec<_>>(),
                )
                .emit();
        }
        if self.friendly && report::config().verbose {
            let _hold = progress::hold(false);
            eprintln!("retex: pass {}: {changed} changed ({why})", self.pass);
        }
        // Also for the `progress` records, without a progress line.
        progress::start_pass(self.pass, &why);
        if !self.friendly && report::config().verbose {
            eprintln!(
                "retex: rerunning (pass {}) because {changed} changed",
                self.pass
            );
        }
        Next::Rerun
    }
}

/// `--open`: opens `pdf` with the system's viewer (`xdg-open`, `open`,
/// `start`), in the background.
fn open_viewer(pdf: &std::path::Path) {
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    let started = cmd
        .arg(pdf)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = started {
        let _hold = progress::hold(false);
        eprintln!("retex: cannot open {}: {e}", pdf.display());
    }
}

/// What a pass that changed auxiliary files reruns for, in words:
/// `cross-references, table of contents`.
fn rerun_reason(changed: &[std::path::PathBuf]) -> String {
    let mut words: Vec<String> = Vec::new();
    for p in changed {
        let ext = p.extension().map(|e| e.to_string_lossy().into_owned());
        let w = match ext.as_deref() {
            Some("aux") => "cross-references".to_owned(),
            Some("toc") => "table of contents".to_owned(),
            Some("lof") => "list of figures".to_owned(),
            Some("lot") => "list of tables".to_owned(),
            Some("bbl" | "bcf") => "bibliography".to_owned(),
            Some("ind" | "idx") => "index".to_owned(),
            Some("out") => "PDF bookmarks".to_owned(),
            Some("nav" | "snm") => "slide navigation".to_owned(),
            _ => p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        };
        if !words.contains(&w) {
            words.push(w);
        }
    }
    words.join(", ")
}

/// With no output written by `r`, the output file of an earlier build,
/// still there.
fn kept_output(args: &Args, r: &PassResult) -> Option<String> {
    if r.output.is_some() || args.draftmode {
        return None;
    }
    let ext = args.output_format.map_or("pdf", cmdline::OutputFormat::ext);
    let name = format!("{}.{ext}", r.job);
    let dir = std::path::Path::new(args.output_dir.as_deref().unwrap_or("."));
    dir.join(&name).is_file().then_some(name)
}

/// Whether the PDF is converted after the final pass (`--output-format`
/// `svg`, `odp`, `odt`, `html`, `md`, `docx`, `pptx`), outside the
/// library (which converts on demand).
fn converted(args: &Args) -> bool {
    !args.embedded
        && args
            .output_format
            .is_some_and(|f| f == cmdline::OutputFormat::Svg || cmdline::OutputFormat::is_odf(f))
}

/// The scratch file a converted PDF is written to: `job.pdf.convert`
/// beside where `job.pdf` would go.
fn intermediate_pdf(pdf: &std::path::Path) -> std::path::PathBuf {
    pdf.with_extension("pdf.convert")
}

/// `--output-format=svg`: after the final pass, the PDF file becomes one
/// SVG document of all pages (see `retex-svg`), written in its place
/// (`--output-format=odp` or `odt`: an OpenDocument file, see
/// `retex-odf`).
fn svg_output(args: &Args, r: &mut PassResult) {
    // Embedded, the PDF stays: the library converts it on demand.
    if args.embedded {
        return;
    }
    if args
        .output_format
        .is_some_and(cmdline::OutputFormat::is_odf)
    {
        return odf_output(args, r);
    }
    if args.output_format != Some(cmdline::OutputFormat::Svg) {
        return;
    }
    let Some((name, pages, _)) = r.output.clone() else {
        return;
    };
    let dir = std::path::PathBuf::from(args.output_dir.as_deref().unwrap_or("."));
    let pdf_path = intermediate_pdf(&dir.join(&name));
    let pdf = match retex_image::pdf::PdfFile::open(&pdf_path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("retex: {}: {e}", pdf_path.display());
            return;
        }
    };
    let c = retex_svg::convert(&pdf);
    for w in &c.warnings {
        eprintln!("retex: SVG output: {w}");
    }
    let svg_name = std::path::Path::new(&name)
        .with_extension("svg")
        .to_string_lossy()
        .into_owned();
    let svg_path = dir.join(&svg_name);
    if let Err(e) = std::fs::write(&svg_path, &c.svg) {
        eprintln!("retex: {}: {e}", svg_path.display());
        return;
    }
    let _ = std::fs::remove_file(&pdf_path);
    r.output = Some((svg_name, pages, c.svg.len() as u64));
}

/// `--output-format=odp` or `odt`: the code that loads retex-odf's
/// support code (it marks the document's structure for the conversion).
fn odf_prelude(args: &Args) -> Option<String> {
    if !args
        .output_format
        .is_some_and(cmdline::OutputFormat::is_odf)
        || args.ini
    {
        return None;
    }
    let dir = cache_dir().join("odf");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("retex-odf-{}.lua", env!("CARGO_PKG_VERSION")));
    if std::fs::read_to_string(&path).ok().as_deref() != Some(retex_odf::SUPPORT) {
        std::fs::write(&path, retex_odf::SUPPORT).ok()?;
    }
    let p = path.to_string_lossy().replace('\\', "/");
    if p.contains(['"', '%', '#', '{', '}', '\\']) {
        return None;
    }
    // The text documents' formats mark what presentations keep drawn
    // (tcolorbox's boxes of text, verbatim lines).
    let text = !matches!(
        args.output_format,
        Some(cmdline::OutputFormat::Odp | cmdline::OutputFormat::Pptx)
    );
    let set = if text {
        "retexodf = {text = true} "
    } else {
        ""
    };
    Some(format!("\\directlua{{{set}dofile(\"{p}\")}}"))
}

/// TeX's first line from the command line's words, joined with spaces as
/// web2c does, a word with a space in it (a file name such as
/// `Robots with personality.tex`) in double quotes, so that TeX reads it
/// as one file name and not as `Robots` followed by text. On Windows, a
/// file's path written with backslashes (`C:\docs\paper.tex`) is given
/// to TeX with forward slashes, which TeX does not read as commands (#94).
fn first_line(words: &[String]) -> String {
    first_line_with(words, cfg!(windows))
}

/// [`first_line`], with the backslashes of file paths turned into slashes
/// if `windows`.
fn first_line_with(words: &[String], windows: bool) -> String {
    words
        .iter()
        .map(|w| {
            let w = if windows && w.contains('\\') && !w.starts_with(['\\', '&']) && names_a_file(w)
            {
                w.replace('\\', "/")
            } else {
                w.clone()
            };
            if w.contains(char::is_whitespace) && !w.starts_with(['\\', '&', '"']) {
                format!("\"{w}\"")
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether the command-line word `w` names a file, as is or with `.tex`
/// added.
fn names_a_file(w: &str) -> bool {
    let w = w.trim_matches('"');
    std::path::Path::new(w).is_file() || std::path::Path::new(&format!("{w}.tex")).is_file()
}

#[cfg(test)]
mod first_line_tests {
    use super::first_line;

    #[test]
    fn a_file_name_with_spaces_is_one_name_on_tex_s_first_line() {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            first_line(&words(&["Robots with personality.tex"])),
            "\"Robots with personality.tex\""
        );
        // Commands, a format and names already quoted are left as they are.
        assert_eq!(
            first_line(&words(&["&lualatex", "\\input", "a.tex"])),
            "&lualatex \\input a.tex"
        );
        assert_eq!(first_line(&words(&["\"a b.tex\""])), "\"a b.tex\"");
    }

    #[test]
    fn a_windows_path_with_backslashes_is_given_with_slashes() {
        let dir = std::env::temp_dir().join(format!("retex-first-line-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // On Windows `sub\hello.tex` is a file in a folder; elsewhere a
        // file name with a backslash in it, which the conversion finds
        // as well.
        let file = if cfg!(windows) {
            dir.join("sub").join("hello.tex")
        } else {
            dir.join("sub\\hello.tex")
        };
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        let word = format!("{}{}sub\\hello", dir.display(), std::path::MAIN_SEPARATOR);
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            super::first_line_with(&words(&[&word]), true),
            word.replace('\\', "/")
        );
        assert_eq!(super::first_line_with(&words(&[&word]), false), word);
        // Commands keep their backslashes; a word that names no file too.
        assert_eq!(
            super::first_line_with(&words(&["\\input", "a\\b"]), true),
            "\\input a\\b"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The first line and job name that run `preludes` (retex-odf's support
/// code, `--accessible`'s `\DocumentMetadata`) before the document, whose
/// name stays the job's; `None` without preludes.
fn prelude_first_line(args: &Args, preludes: &[String]) -> Option<(String, Option<String>)> {
    if preludes.is_empty() {
        return None;
    }
    let mut parts = args.rest.clone();
    let fmt = if parts.first()?.starts_with('&') {
        Some(parts.remove(0))
    } else {
        None
    };
    let doc = first_line(&parts);
    let job = args.job_name.clone().or_else(|| {
        let first = parts.first().filter(|f| !f.starts_with('\\'))?;
        let stem = std::path::Path::new(first).file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    });
    let doc = if doc.starts_with('\\') {
        doc
    } else {
        format!("\\input {doc}")
    };
    let line = format!("{}{doc}", preludes.concat());
    Some((
        match fmt {
            Some(f) => format!("{f} {line}"),
            None => line,
        },
        job,
    ))
}

/// `--output-format=odp`, `odt`, `html`, `md`, `docx` or `pptx`: after
/// the final pass, the PDF file becomes an ODP presentation, an ODT text
/// document, an HTML document, a Markdown document and its pictures, a
/// DOCX text document or a PPTX presentation (see `retex-odf`), written
/// in its place.
fn odf_output(args: &Args, r: &mut PassResult) {
    let Some((name, pages, _)) = r.output.clone() else {
        return;
    };
    let dir = std::path::PathBuf::from(args.output_dir.as_deref().unwrap_or("."));
    let pdf_path = intermediate_pdf(&dir.join(&name));
    let pdf = match retex_image::pdf::PdfFile::open(&pdf_path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("retex: {}: {e}", pdf_path.display());
            return;
        }
    };
    // Files the document refers to (movies): from its directory.
    let doc_dir = args
        .rest
        .iter()
        .find(|a| !a.starts_with(['\\', '&']))
        .and_then(|a| {
            std::path::Path::new(a)
                .parent()
                .map(std::path::Path::to_path_buf)
        })
        .unwrap_or_default();
    let format = args.output_format.unwrap_or(cmdline::OutputFormat::Odt);
    let ext = format.ext();
    let out_name = std::path::Path::new(&name)
        .with_extension(ext)
        .to_string_lossy()
        .into_owned();
    // Markdown's pictures, and HTML's files: in `<job>_files/` beside it.
    let stem = std::path::Path::new(&name)
        .file_stem()
        .map_or_else(|| r.job.clone(), |s| s.to_string_lossy().into_owned());
    let media = format!("{stem}_files");
    let (data, mut files, warnings) = convert_odf(
        &pdf,
        format,
        &doc_dir,
        &media,
        &args.html,
        &stem,
        args.overlay_slides,
    );
    // Markdown's pictures are named in their directory.
    if format == cmdline::OutputFormat::Markdown {
        for f in &mut files {
            f.0 = format!("{media}/{}", f.0);
        }
    }
    let label = match format {
        cmdline::OutputFormat::Markdown => "Markdown".to_owned(),
        _ => ext.to_ascii_uppercase(),
    };
    for w in &warnings {
        eprintln!("retex: {label} output: {w}");
    }
    let out_path = dir.join(&out_name);
    if let Err(e) = std::fs::write(&out_path, &data) {
        eprintln!("retex: {}: {e}", out_path.display());
        return;
    }
    // The files of an earlier build go: the pictures, the HTML pages
    // after the first. Only a format that writes `<job>_files/` empties
    // it, so that an ODT or DOCX built beside a split HTML leaves the
    // HTML's files alone.
    let writes_media = match format {
        cmdline::OutputFormat::Markdown => true,
        cmdline::OutputFormat::Html => {
            args.html.files || args.html.split != retex_odf::HtmlSplit::None
        }
        _ => false,
    };
    let media_dir = dir.join(&media);
    if writes_media && media_dir.is_dir() {
        let _ = std::fs::remove_dir_all(&media_dir);
    }
    if format == cmdline::OutputFormat::Html {
        remove_html_pages(&dir, &stem);
    }
    for (file, bytes) in &files {
        let p = dir.join(file);
        if let Some(parent) = p.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            eprintln!("retex: {}: {e}", parent.display());
            return;
        }
        if let Err(e) = std::fs::write(&p, bytes) {
            eprintln!("retex: {}: {e}", p.display());
        }
    }
    let _ = std::fs::remove_file(&pdf_path);
    r.output = Some((out_name, pages, data.len() as u64));
}

/// Removes the HTML pages `<stem>-N.html` in `dir` that retex wrote (an
/// earlier build's, split into more pages).
fn remove_html_pages(dir: &std::path::Path, stem: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        let page = name
            .strip_prefix(stem)
            .and_then(|r| r.strip_prefix('-'))
            .and_then(|r| r.strip_suffix(".html"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !page {
            continue;
        }
        // Only a page of retex's.
        let ours = std::fs::read(e.path()).is_ok_and(|d| {
            let head = &d[..d.len().min(400)];
            String::from_utf8_lossy(head).contains("<meta name=\"generator\" content=\"retex ")
        });
        if ours {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// A converted document: the file, the files that go with it (paths
/// relative to the output directory: Markdown's pictures, HTML's pages
/// and files) and the warnings.
type Converted = (Vec<u8>, Vec<(String, Vec<u8>)>, Vec<String>);

/// `pdf`, typeset with retex-odf's support code, converted to `format`
/// (Markdown's pictures in directory `media`, HTML as `html` says, its
/// files named after `stem`); the files it refers to are read from
/// `doc_dir`; presentations with a slide per page with
/// `slide_per_page` (`--overlays=slides`).
fn convert_odf(
    pdf: &retex_image::pdf::PdfFile,
    format: cmdline::OutputFormat,
    doc_dir: &std::path::Path,
    media: &str,
    html: &retex_odf::HtmlOptions,
    stem: &str,
    slide_per_page: bool,
) -> Converted {
    // The fonts' files, to embed, by PostScript name.
    let names = std::cell::OnceCell::new();
    let find_font = |ps: &str| -> Option<Vec<u8>> {
        let db = names.get_or_init(|| {
            let mut kopts = retex_kpath::Options::lualatex();
            kopts.cache_dir = Some(cache_dir().join("kpse"));
            let Ok(mut k) = retex_kpath::Kpathsea::new(kopts) else {
                return std::sync::Arc::default();
            };
            let dirs = retex_font::loader::name_dirs(&mut k);
            retex_font::names::NameDatabase::shared(dirs, k.cache_dir())
        });
        let want = retex_font::names::normalize(ps);
        // A file of one font (not the whole of a collection).
        let e = db
            .entries
            .iter()
            .find(|e| e.psname == want && !e.in_collection())?;
        std::fs::read(&e.path).ok()
    };
    let read_file = |name: &str| -> Option<Vec<u8>> {
        let p = std::path::Path::new(name);
        std::fs::read(if p.is_absolute() {
            p.to_path_buf()
        } else {
            doc_dir.join(p)
        })
        .ok()
    };
    let opts = retex_odf::Options {
        find_font: &find_font,
        read_file: &read_file,
        slide_per_page,
    };
    match format {
        cmdline::OutputFormat::Markdown => {
            let m = retex_odf::markdown(pdf, &opts, media);
            (m.text.into_bytes(), m.files, m.warnings)
        }
        cmdline::OutputFormat::Html => {
            let mut h = retex_odf::html_files(pdf, &opts, html, stem);
            let page = h.files.remove(0).1;
            (page, h.files, h.warnings)
        }
        f => {
            let c = match f {
                cmdline::OutputFormat::Odp => retex_odf::odp(pdf, &opts),
                cmdline::OutputFormat::Docx => retex_odf::docx(pdf, &opts),
                cmdline::OutputFormat::Pptx => retex_odf::pptx(pdf, &opts),
                _ => retex_odf::odt(pdf, &opts),
            };
            (c.data, Vec::new(), c.warnings)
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

/// The manual page, `retex.1`.
const MAN_PAGE: &str = include_str!("../retex.1");

/// For a `cargo install`ed retex (in `<cargo home>/bin`): puts the manual
/// page in `<cargo home>/share/man/man1`, where `man` looks for the
/// programs of `<cargo home>/bin` (cargo installs nothing but programs).
/// Done when the page is missing or changed; failures are ignored.
fn install_man_page() {
    if cfg!(windows) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(home) = exe
        .parent()
        .filter(|b| b.ends_with("bin"))
        .and_then(|b| b.parent())
    else {
        return;
    };
    let cargo_home = std::env::var_os("CARGO_HOME").map(std::path::PathBuf::from);
    let is_cargo_home = match &cargo_home {
        Some(h) => h == home,
        None => home.ends_with(".cargo"),
    };
    if !is_cargo_home {
        return;
    }
    let dir = home.join("share/man/man1");
    let page = dir.join("retex.1");
    if std::fs::read(&page).is_ok_and(|p| p == MAN_PAGE.as_bytes()) {
        return;
    }
    let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&page, MAN_PAGE));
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
        explain::set_output_dir(dir);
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
    // builds in process do (#85).
    let friendly = !(classic || (args.compat && !args.serve));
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
            let mut kopts = retex_kpath::Options::lualatex();
            kopts.cache_dir = Some(cache_dir().join("kpse"));
            let mut k = retex_kpath::Kpathsea::new(kopts).ok()?;
            k.find_file(name, retex_kpath::FileFormat::Tex)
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
    // Snapshots need the default output mode: a resumed pass does not
    // repeat the preamble's terminal output.
    let snapshots = friendly && !profiling && std::env::var_os("RETEX_NO_SNAPSHOT").is_none();
    if args.serve {
        serve::enable();
    }
    let mut driver = Driver::new(args, friendly, classic, profiling);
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

/// `--version`: retex's version and what a bug report needs to know of
/// the TeX installation it uses: on the first line `retex 1.2.0 (TeX
/// Live 2025, LaTeX 2025-11-01; LuaTeX 1.22 compatible)`, on the second
/// the TeX Live year, its tree and why (`retex_texlive::Selection`), or
/// why `--tl` or `RETEX_TL` cannot be followed.
fn version_text(
    request: Result<Option<retex_texlive::Request>, retex_texlive::year::Error>,
) -> String {
    let mut k = texlive::kpathsea();
    let installed = k.as_mut().and_then(retex_texlive::year::installed);
    // The bundles found, none extracted: `--version` changes nothing.
    let found = bundles::candidates();
    let years: Vec<(u16, String)> = found.iter().map(|c| (c.year, c.label())).collect();
    let selection = request
        .and_then(|r| retex_texlive::Selection::choose_with_bundles(r, installed, &years))
        .map(|(mut s, used)| {
            // The bundle's tree, or its archive until it is extracted.
            if let Some(i) = used {
                s.bundle = match (bundles::extracted(&found[i]), &found[i].kind) {
                    (Some(b), _) => Some(b.root),
                    (None, bundles::Kind::Archive(p) | bundles::Kind::Tree(p)) => Some(p.clone()),
                    (None, bundles::Kind::Compiled) => {
                        Some(std::path::PathBuf::from("(compiled in)"))
                    }
                };
            }
            texlive::with_own_tree(s)
        });
    let mut parts = Vec::new();
    match &selection {
        // A bundle of TeX Live packages; its kernel once extracted.
        Ok(s) if s.tree.is_none() && s.bundle.is_some() => {
            k = None;
            if s.bundle
                .as_ref()
                .is_some_and(|b| b.join("MANIFEST.toml").is_file())
            {
                retex_kpath::set_tree(s.bundle.clone());
                k = texlive::kpathsea();
            }
            parts.push(format!("TeX Live {}", s.year));
        }
        // retex's own tree, once made: its year and kernel.
        Ok(s) if s.own.is_some() => {
            k = None;
            if let Some(own) = s
                .own
                .as_ref()
                .filter(|o| retex_texlive::Tree::new(o.parent().unwrap_or(o), s.year).is_complete())
            {
                retex_kpath::set_tree(Some(own.clone()));
                k = texlive::kpathsea();
                parts.push(format!("TeX Live {}", s.year));
            }
        }
        Ok(s) if s.tree.is_some() => parts.push(format!("TeX Live {}", s.year)),
        _ => {}
    }
    if let Some(date) = k
        .as_mut()
        .and_then(|k| k.find_file("latex.ltx", retex_kpath::FileFormat::Tex))
        .and_then(|ltx| std::fs::read(ltx).ok())
        .and_then(|text| retex_texlive::year::kernel_date(&String::from_utf8_lossy(&text)))
    {
        parts.push(format!("LaTeX {date}"));
    }
    let tex = if parts.is_empty() {
        String::new()
    } else {
        format!("{}; ", parts.join(", "))
    };
    let bundle_lines = bundles::version_lines(selection.as_ref().ok());
    let mut texlive = match selection {
        Ok(s) => {
            let line = s.to_string();
            texlive::set(s);
            line
        }
        Err(e) => format!("TeX Live: {e}"),
    };
    for l in bundle_lines {
        texlive.push('\n');
        texlive.push_str(&l);
    }
    texlive.push_str(&format!(
        "\npackage downloads: {}",
        texlive::decide_policy(false).describe()
    ));
    if let Some(line) = texlive::tree().as_ref().and_then(texlive::downloaded_line) {
        texlive.push('\n');
        texlive.push_str(&line);
    }
    let luatex = texlive::luatex_version();
    format!(
        "retex {VERSION} ({tex}LuaTeX {}.{} compatible)\n{texlive}",
        luatex / 100,
        luatex % 100
    )
}

/// The owner of the format's macros, for reports.
fn kernel_name(args: &Args) -> String {
    let fmt = args.fmt.as_deref().unwrap_or("lualatex");
    if fmt.contains("latex") {
        "LaTeX kernel".to_owned()
    } else {
        format!("format {fmt}")
    }
}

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
fn print_descriptions(engine: &mut Engine, args: &Args) -> ! {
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

/// The interaction mode: `-interaction`'s; else, in the default mode,
/// never waiting for input, unless `--interactive` asks for TeX's error
/// dialog. Answering at the dialog patches the run in memory and fixes
/// nothing in the file, while a run that goes on reports every error at
/// once and runs the passes that settle the references. `--watch` never
/// waits: a rebuild stopped at the dialog would ignore the edits that
/// follow until someone answers in the terminal, usually hidden behind
/// the editor. Compatibility mode stops at errors, as LuaTeX.
fn interaction(args: &Args, friendly: bool) -> Interaction {
    // A worker's child reads its requests on stdin: TeX never waits there.
    if args.serve {
        return Interaction::NonStop;
    }
    if let Some(i) = args.interaction {
        return i;
    }
    if !friendly || (args.interactive && !args.watch) {
        Interaction::ErrorStop
    } else {
        Interaction::NonStop
    }
}

/// Files LaTeX packages write for external tools only, whose changes do
/// not call for another pass: biblatex's `.run.xml` (logreq) file, which
/// records whether a rerun is requested.
fn is_tool_request_file(p: &std::path::Path) -> bool {
    p.to_string_lossy().ends_with(".run.xml")
}

/// The directory whose `latexmkrc` gives commands (`$makeindex`,
/// `$bibtex`, `$biber`): the document's, unless `--no-latexmkrc` or the
/// setting `latexmkrc.read = "no"` leaves it out.
fn latexmkrc_dir(args: &Args) -> Option<std::path::PathBuf> {
    if args.no_latexmkrc || crate::config::get("latexmkrc.read").as_deref() == Some("no") {
        return None;
    }
    Some(
        args.rest
            .iter()
            .find(|a| !a.starts_with(['\\', '&']))
            .and_then(|a| {
                std::path::Path::new(a)
                    .parent()
                    .map(std::path::Path::to_path_buf)
            })
            .unwrap_or_default(),
    )
}

/// TeX's search path for the build of `args`, if it is not the
/// environment's `TEXINPUTS`: `--texinputs` in its place, after the
/// folders of the `latexmkrc`'s `ensure_path('TEXINPUTS', ...)`, after
/// the overlaid files of a worker's build.
fn job_texinputs(args: &Args) -> Option<String> {
    let mut value = args
        .texinputs
        .clone()
        .or_else(|| std::env::var("TEXINPUTS").ok());
    let mut changed = args.texinputs.is_some();
    if let Some(dir) = latexmkrc_dir(args) {
        for dirs in latexmkrc::ensure_paths(&dir, "TEXINPUTS") {
            value = Some(latexmkrc::ensure_path(value, &dirs));
            changed = true;
        }
    }
    if let Some(overlay) = std::env::var_os(crate::worker::OVERLAY_VAR) {
        let sep = if cfg!(windows) { ';' } else { ':' };
        value = Some(format!(
            "{}{sep}{}",
            overlay.to_string_lossy(),
            value.unwrap_or_default()
        ));
        changed = true;
    }
    value.filter(|_| changed)
}

/// The file lookup of BibTeX and biber: styles and databases of TeX Live
/// (`plain.bst`) are downloaded as the files TeX opens are.
fn bib_kpathsea() -> Option<retex_kpath::Kpathsea> {
    let mut kopts = retex_kpath::Options::lualatex();
    kopts.cache_dir = Some(cache_dir().join("kpse"));
    let mut kpse = retex_kpath::Kpathsea::new(kopts).ok()?;
    texlive::install_hook(&mut kpse);
    Some(kpse)
}

/// The commands of a project set up for latexmk (its `$bibtex` and
/// `$biber`) for job `job` in `dir`. With `log`, the log of a pass in the
/// default output mode, a command other than retex's own is announced.
fn bib_commands(
    args: &Args,
    dir: &std::path::Path,
    job: &str,
    log: Option<&std::path::Path>,
) -> bib::Commands {
    let mut commands = bib::Commands::default();
    let Some(rc_dir) = latexmkrc_dir(args) else {
        return commands;
    };
    let biblatex = dir.join(format!("{job}.bcf")).is_file();
    for (tool, used) in [("bibtex", !biblatex), ("biber", biblatex)] {
        let Some(s) = latexmkrc::setting(&rc_dir, tool) else {
            continue;
        };
        // Said once the document uses that tool (outside the
        // compatibility mode, whose log is lualatex's).
        // A plain `bibtex %O %S` changes nothing: retex's own runs.
        if let Some(log) = log
            && used
            && let Some(words) = latexmkrc::bib_command(&s.template, job)
            && words != [tool, job]
        {
            latexmkrc::announce(
                &format!(
                    "the bibliography is made by `{}`, as {}:{} asks",
                    words.join(" "),
                    s.file.display(),
                    s.line
                ),
                log,
            );
        }
        if tool == "bibtex" {
            commands.bibtex = Some(s.template);
        } else {
            commands.biber = Some(s.template);
        }
    }
    commands
}

/// Runs BibTeX if needed after a pass and records a changed `.bbl` file.
fn run_bibtex(args: &Args, opts: &Options, friendly: bool, result: &mut PassResult) {
    let dir = opts
        .output_dir
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let Some(mut kpse) = bib_kpathsea() else {
        return;
    };
    // Bibliographies of their own: multibib, bibunits, bibtopic, and
    // chapterbib's included files.
    let base = normalize(&dir);
    let written: Vec<std::path::PathBuf> = result
        .written
        .iter()
        .filter(|(p, _)| p.extension().is_some_and(|e| e == "aux"))
        .filter_map(|(p, _)| p.strip_prefix(&base).ok().map(std::path::Path::to_path_buf))
        .collect();
    let chapterbib = result
        .read
        .iter()
        .any(|(p, _)| p.file_name().is_some_and(|n| n == "chapterbib.sty"));
    let units = bib::units(&dir, &result.job, &written, chapterbib);
    // A project set up for latexmk: its `$bibtex` and `$biber`.
    let log = std::path::PathBuf::from(&result.log);
    let commands = bib_commands(args, &dir, &result.job, friendly.then_some(log.as_path()));
    let mut outs = vec![bib::update(&dir, &result.job, &mut kpse, &units, &commands)];
    for unit in &units {
        outs.push(bib::update(&dir, unit, &mut kpse, &[], &commands));
    }
    // The databases are the tools' inputs, not the pass's: watched too.
    for job in std::iter::once(&result.job).chain(&units) {
        for p in bib::inputs(&dir, job, &mut kpse) {
            if !result.watched.contains(&p) {
                result.watched.push(p);
            }
        }
    }
    for out in outs {
        if let Some(bbl) = out.ran {
            record_tool_output(result, &bbl);
        }
        result.tools.extend(out.diagnostics);
    }
}

/// Runs makeindex if needed after a pass and records a changed `.ind`
/// file, glossary (`.gls`, …) or doc's change history.
fn run_makeindex(args: &Args, opts: &Options, friendly: bool, result: &mut PassResult) {
    let dir = opts
        .output_dir
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    // Documentation made with the doc package: doc's index style.
    let doc = result
        .read
        .iter()
        .any(|(p, _)| p.file_name().is_some_and(|n| n == "doc.sty"));
    let loaded = |name: &str| {
        result
            .read
            .iter()
            .any(|(p, _)| p.file_name().is_some_and(|n| n == name))
    };
    // The index program the document asks for: xindex (`xindex.sty`), or
    // the command imakeidx names when the shell escape did not run it
    // ("Remember to run ... after calling `texindy y.idx'").
    let main_idx = format!("{}.idx", result.job);
    let asked = result.diagnostics.iter().find_map(|d| {
        let cmd = d
            .message
            .split_once("after calling `")?
            .1
            .rsplit_once('\'')?
            .0;
        let words = index::shell_words(cmd)?;
        (matches!(words.first().map(String::as_str), Some("texindy" | "xindy"))
            && words.last() == Some(&main_idx))
        .then_some(words)
    });
    // A project set up for latexmk: its `$makeindex` (`latexmkrc` next to
    // the document) makes the main index.
    let rc = latexmkrc_dir(args)
        .and_then(|d| latexmkrc::makeindex(&d))
        .and_then(|s| {
            let words = latexmkrc::index_command(&s.template, &result.job)?;
            Some((s, words))
        });
    let main = if let Some((s, words)) = &rc {
        let at = format!("{}:{}", s.file.display(), s.line);
        // Said with the summary and in the log, once per build: the index
        // is not retex's choice (outside the compatibility mode, whose log
        // is lualatex's).
        // latexmk's default (`makeindex %O -o %D %S`) changes nothing.
        let default = [
            "makeindex".to_owned(),
            "-o".to_owned(),
            format!("{}.ind", result.job),
            format!("{}.idx", result.job),
        ];
        if friendly && words[..] != default[..] {
            latexmkrc::announce(
                &format!("the index is made by `{}`, as {at} asks", words.join(" ")),
                std::path::Path::new(&result.log),
            );
        }
        index::update_command(
            &dir,
            &result.job,
            words,
            "latexmkrc",
            &format!("{at} asks for"),
        )
    } else if loaded("xindex.sty") {
        index::update_xindex(&dir, &result.job)
    } else if let Some(words) = &asked {
        index::update_command(
            &dir,
            &result.job,
            words,
            "imakeidx",
            "the document asks for",
        )
    } else {
        index::update(
            &dir,
            &result.job,
            (doc && index::doc_entries(&dir, &result.job)).then_some("gind.ist"),
        )
    };
    // retex has made the index imakeidx asks to make by hand.
    if asked.is_some() {
        result
            .diagnostics
            .retain(|d| !(d.message.contains("after calling `") && d.message.contains(&main_idx)));
    }
    let mut outs = vec![main];
    // nomencl's list of symbols.
    if loaded("nomencl.sty") {
        let style = if loaded("nomentbl.sty") {
            "nomentbl.ist"
        } else {
            "nomencl.ist"
        };
        outs.push(index::update_nomenclature(&dir, &result.job, style));
    }
    // The further indexes of the index package.
    for (input, output) in &result.indexes {
        outs.push(index::update_named_index(&dir, &result.job, input, output));
    }
    // The glossaries of the glossaries package, as makeglossaries makes
    // them; or else doc's change history, which uses the same `.glo`.
    match index::update_glossaries(&dir, &result.job) {
        Some(g) => outs.extend(g),
        None if doc => outs.push(index::update_changes(&dir, &result.job)),
        None => {}
    }
    for out in outs {
        if let Some(ind) = out.ran {
            record_tool_output(result, &ind);
        }
        result.tools.extend(out.diagnostics);
    }
}

/// Records that a tool wrote `path` (a `.bbl` or `.ind` file): another
/// pass follows if it differs from what the pass read.
fn record_tool_output(result: &mut PassResult, path: &std::path::Path) {
    let new = std::fs::read(path)
        .ok()
        .map(|d| retex_engine::files::content_hash(&d));
    let path = normalize(path);
    let old = result
        .read
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(_, h)| *h)
        .unwrap_or(None);
    if old != new && !result.changed.contains(&path) {
        result.changed.push(path);
    }
}

/// Creates the PDF backend at the first page, when the job name is known.
#[derive(Default)]
struct LazyPdf {
    inner: Option<pdfout::PdfBackend>,
    /// The directory of the PDF file if not the output directory (the
    /// current one when auxiliary files go under `.retex/`).
    pdf_dir: Option<std::path::PathBuf>,
    /// Small corrections to the PDF, outside the compatibility mode.
    tidy: bool,
    /// The PDF is converted (SVG, OpenDocument, HTML, Markdown): written
    /// to a scratch file ([`intermediate_pdf`]), so that a PDF of an
    /// earlier build stays as it is.
    converted: bool,
}

impl LazyPdf {
    fn get(&mut self, engine: &Engine) -> &mut pdfout::PdfBackend {
        self.inner.get_or_insert_with(|| {
            let job = String::from_utf8_lossy(engine.job_name.as_deref().unwrap_or(b"texput"))
                .into_owned();
            let name = format!("{job}.pdf");
            let mut path = match (&self.pdf_dir, &engine.files.output_dir) {
                (Some(d), _) | (None, Some(d)) => d.join(&name),
                (None, None) => std::path::PathBuf::from(&name),
            };
            // The one that the `find_output_file` callback gave.
            if let Some(p) = &engine.files.output_file {
                path.clone_from(p);
            }
            // `-draftmode`: write to a scratch file, removed at the end, so
            // that an existing PDF stays as it is.
            if engine
                .eqtb
                .int(retex_engine::primitives_gen::assign_int::DRAFTMODE)
                > 0
            {
                path.set_extension("pdf.draft");
            } else if self.converted {
                path = intermediate_pdf(&path);
            }
            let mut b = pdfout::PdfBackend::new(path, name);
            b.tidy = self.tidy;
            b.colour_glyphs = self.tidy;
            b
        })
    }
}

impl retex_engine::shipout::Backend for LazyPdf {
    fn fingerprint(&mut self) -> u64 {
        self.inner.as_mut().map_or(0, |b| b.fingerprint())
    }
    fn take_log_notes(&mut self) -> Vec<String> {
        self.inner
            .as_mut()
            .map_or_else(Vec::new, |b| b.take_log_notes())
    }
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
    fn written_images(&mut self) -> Option<Vec<u32>> {
        match self.inner.as_mut() {
            Some(b) => b.written_images(),
            None => Some(Vec::new()),
        }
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
    fn print(&mut self, mode: u8, data: &[u8], x: i32, y: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.print(mode, data, x, y);
        }
    }
    fn page_order_index(&mut self, index: i64) {
        if let Some(b) = self.inner.as_mut() {
            b.page_order_index(index);
        }
    }
    fn end_page(&mut self, engine: &Engine) {
        self.get(engine).end_page(engine);
    }
    fn current_page_object(&self) -> Option<i32> {
        self.inner.as_ref()?.current_page_object()
    }
    fn suspend(&mut self) -> std::io::Result<()> {
        self.inner.as_mut().map_or(Ok(()), |b| b.suspend())
    }
    fn prefix(&mut self) -> Option<Vec<u8>> {
        self.inner.as_mut().and_then(|b| b.prefix())
    }
    fn output_file(&self) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        self.inner.as_ref().and_then(|b| b.output_file())
    }
    fn divert(&mut self, to: &std::path::Path) -> std::io::Result<()> {
        match self.inner.as_mut() {
            Some(b) => b.divert(to),
            None => Err(std::io::Error::other("no output")),
        }
    }
    fn splice(
        &mut self,
        prefix: &[u8],
        from: &std::path::Path,
        saved: &[u8],
        cut: u64,
        to: &std::path::Path,
    ) -> std::io::Result<()> {
        match self.inner.as_mut() {
            Some(b) => b.splice(prefix, from, saved, cut, to),
            None => Err(std::io::Error::other("no output")),
        }
    }
    fn resumable(&self) -> bool {
        self.inner.as_ref().is_none_or(|b| b.resumable())
    }
    fn resume(&mut self) -> std::io::Result<()> {
        self.inner.as_mut().map_or(Ok(()), |b| b.resume())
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
