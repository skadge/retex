//! The formats retex builds and keeps in its cache: their keys, their
//! build and the languages left out of them.

use crate::setup::{InstalledTreeEnv, kpath_options, make_engine};
use crate::{cache_dir, report, texlive};
use retex_engine::Engine;
use retex_engine::error::Interaction;
use retex_engine::init::{Options, Outcome as RunOutcome};

/// Builds format `name` from `name.ini` into the cache directory.
/// `base` supplies the job's date.
/// What a format of retex's cache is made from: the path, size and time
/// of the TeX installation's files that go into it. Another TeX Live, or
/// an update of the LaTeX kernel, makes the format again.
pub(crate) fn format_key(name: &str, pdftex: bool) -> String {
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
pub(crate) fn fetch_tex_file(name: &str, pdftex: bool) -> bool {
    fetch_file(name, retex_kpath::FileFormat::Tex, pdftex)
}

/// As [`fetch_tex_file`], for a file of `format`.
pub(crate) fn fetch_file(name: &str, format: retex_kpath::FileFormat, pdftex: bool) -> bool {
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
pub(crate) fn watch_languages(engine: &mut Engine) {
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
pub(crate) fn languages_asked(engine: &Engine) -> Vec<retex_texlive::generated::LeftOut> {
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

pub(crate) fn build_format(
    name: &str,
    dir: &std::path::Path,
    base: &Options,
) -> Result<Vec<u8>, String> {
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

/// A format of this retex version named `name.fmt` on the format search
/// path (`TEXFORMATS`, which starts with the current directory), as
/// `retex -ini` writes it: test suites such as the LaTeX team's build
/// their own formats with `luahbtex -ini` and then run
/// `luahbtex --fmt=lualatex` in the directory of the new format. Formats
/// of other engines (LuaTeX's own `lualatex.fmt`) are skipped, and the
/// format cache is used instead.
pub(crate) fn find_own_format(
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
