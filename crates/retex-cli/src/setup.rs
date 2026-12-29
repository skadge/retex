//! The engine of a job: its search paths, its settings from the command line
//! and the hooks that the command line's features need.

use crate::cmdline::Args;
use crate::{cache_dir, cmdline, index, latexmkrc, minted, minted2, pdfx, texlive};
use retex_engine::Engine;
use retex_engine::error::Interaction;
use retex_engine::init::Options;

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
pub(crate) fn call_edit(editor: Option<&str>, file: &str, line: i32) {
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
pub(crate) fn configured_shell_escape(args: &Args) -> Option<u8> {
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
pub(crate) fn kpath_options(pdftex: bool) -> retex_kpath::Options {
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
pub(crate) struct InstalledTreeEnv;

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
        // The fonts of the project's latexmkrc; the user's environment
        // counts, as for the other font paths.
        if base == "TEXFONTS" {
            return std::env::var(name).ok();
        }
        retex_kpath::job_var(name).or_else(|| std::env::var(name).ok())
    }
}

/// Creates an engine with kpathsea and Lua attached. With
/// `installed_tree`, kpathsea ignores the search paths of the environment
/// (see [`InstalledTreeEnv`]).
pub(crate) fn make_engine(
    opts: &Options,
    term: Box<dyn std::io::Write>,
    installed_tree: bool,
) -> Engine {
    let mut engine = Engine::new(opts, term);
    engine.set_luatex_version(texlive::luatex_version());
    engine.memory_hook = crate::alloc::memory_hook();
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

/// Settings of the job from the command line that apply to every engine
/// it creates (not to the formats built for the cache).
pub(crate) struct JobSettings {
    /// `-progname`.
    pub(crate) progname: Option<String>,
    /// `-cnf-line`.
    pub(crate) cnf_lines: Vec<String>,
    /// `-safer`.
    pub(crate) safer: bool,
    /// luasocket's `socket` (`--socket`, or full shell escape without
    /// `--nosocket`).
    pub(crate) socket: bool,
}

pub(crate) static JOB_SETTINGS: std::sync::OnceLock<JobSettings> = std::sync::OnceLock::new();

/// Integer parameters set from the command line when the job starts (in
/// the default output mode if `friendly`).
pub(crate) fn start_int_params(args: &Args, friendly: bool) -> Vec<(u32, i32)> {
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

/// The macro expansions without progress after which a pass stops
/// (`--max-expansions`, else `RETEX_MAX_EXPANSIONS`; 0: no limit).
pub(crate) fn max_expansions(args: &Args) -> u64 {
    args.max_expansions
        .or_else(|| {
            std::env::var("RETEX_MAX_EXPANSIONS")
                .ok()
                .and_then(|v| v.trim().parse().ok())
        })
        .unwrap_or(retex_engine::loops::DEFAULT_MAX_EXPANSIONS)
}

/// `os.execute` that writes the command's output to the log (default
/// output mode). Without shell escape, `os.execute` and `io.popen` are not
/// there, and nothing changes.
/// The commands of the shell escape retex runs in process: makeindex
/// ([`index::command_hook`]), latexminted ([`minted::command`]) and
/// minted 2's ([`minted2::command`]).
pub(crate) fn command_hook() -> retex_lua::CommandHook {
    let index = index::command_hook();
    std::rc::Rc::new(move |c: &retex_lua::Command| {
        minted::command(c)
            .or_else(|| minted2::command(c))
            .or_else(|| index(c))
    })
}

pub(crate) const QUIET_EXECUTE: &str = "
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

/// The interaction mode: `-interaction`'s; else, in the default mode,
/// never waiting for input, unless `--interactive` asks for TeX's error
/// dialog. Answering at the dialog patches the run in memory and fixes
/// nothing in the file, while a run that goes on reports every error at
/// once and runs the passes that settle the references. `--watch` never
/// waits: a rebuild stopped at the dialog would ignore the edits that
/// follow until someone answers in the terminal, usually hidden behind
/// the editor. Compatibility mode stops at errors, as LuaTeX.
pub(crate) fn interaction(args: &Args, friendly: bool) -> Interaction {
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

/// The directory whose `latexmkrc` gives commands (`$makeindex`,
/// `$bibtex`, `$biber`) and search paths: the document's, unless `--no-latexmkrc` or the
/// setting `latexmkrc.read = "no"` leaves it out.
pub(crate) fn latexmkrc_dir(args: &Args) -> Option<std::path::PathBuf> {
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

/// The search path `var` (one of [`latexmkrc::SEARCH_PATHS`]) for the
/// build of `args`, if it is not the environment's: for TeX,
/// `--texinputs` in its place; as the `latexmkrc` sets it from there;
/// after the overlaid files of a worker's build.
pub(crate) fn job_search_path(args: &Args, var: &str) -> Option<String> {
    let given = args.texinputs.clone().filter(|_| var == "TEXINPUTS");
    let mut changed = given.is_some();
    let mut value = given.or_else(|| std::env::var(var).ok());
    if let Some(dir) = latexmkrc_dir(args) {
        let path = latexmkrc::search_path(&dir, var, value);
        value = path.value;
        changed |= path.changed;
    }
    // The overlaid files are the document's texts, no fonts.
    if var != "TEXFONTS"
        && let Some(overlay) = std::env::var_os(crate::worker::OVERLAY_VAR)
    {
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
