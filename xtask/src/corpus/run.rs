//! `cargo xtask corpus run`: every entry with lualatex and the candidate.
//!
//! # Reference
//!
//! `lualatex` is run to the fixed point of the auxiliary files, like the
//! oracle does, with the tools a build driver (latexmk) runs between
//! passes: biber when biblatex's control file changed, BibTeX when the
//! bibliography lines of an `.aux` file changed (the job's, and those of
//! multibib, bibunits, bibtopic and chapterbib), makeindex when the
//! entries of an index changed (also nomencl's and the index package's),
//! doc's change history, and makeglossaries when the entries of the
//! glossaries package changed (see [`drive_tools`]). A
//! `.bbl` file shipped with the source (arXiv asks for one) is kept,
//! unless every database it was made from is present too. The result
//! (PDF, log, exit status, time) is cached in `<cache>/reference/<name>/`,
//! keyed by the archive's hash, the main file, and lualatex's version, so
//! later runs only compile the candidate.
//!
//! # Candidate
//!
//! The candidate compiles a copy of the source tree once (retex reaches the
//! fixed point by itself), with `--compat=lualatex` (so that the log is
//! LuaTeX's) unless its program name starts with `lua`. Such a candidate is
//! driven like the reference, which makes `--engine lualatex` a self-test.
//!
//! # Comparison
//!
//! Exit status, normalized log (as the oracle compares it), page count and
//! rasters at `--dpi` (default 150). The status of an entry is one of
//! [`STATUSES`]; results go to `target/corpus/results.json`, and are
//! compared with a baseline (`bench/corpus-baseline.json` by default): an
//! entry whose status gets worse is a regression.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};

use super::manifest::Entry;
use crate::lognorm::Normalizer;
use crate::oracle::{self, Compile};
use crate::util::{self, EngineCmd, Result};

/// Entry statuses, best first.
pub const STATUSES: &[&str] = &[
    "identical", // same exit status, same rasters
    "exit",      // same rasters, different exit status
    "differs",   // same page count, some pages differ
    "pages",     // different page count
    "no-pdf",    // the candidate wrote no PDF
    "crash",     // the candidate died (signal, panic exit code 101)
    "timeout",   // the candidate was killed after the time limit
];

/// Version of the reference driver; changing it invalidates cached
/// reference results.
const DRIVER_VERSION: u32 = 2;

/// The lualatex reference.
pub fn lualatex() -> EngineCmd {
    EngineCmd {
        program: "lualatex".into(),
        args: vec![],
    }
}

/// Whether an entry's reference is pdflatex (`engine = "pdflatex"`).
pub fn is_pdflatex(entry: &Entry) -> bool {
    entry.engine.as_deref() == Some("pdflatex")
}

/// The reference engine of an entry.
fn reference_engine(entry: &Entry) -> EngineCmd {
    EngineCmd {
        program: if is_pdflatex(entry) {
            "pdflatex"
        } else {
            "lualatex"
        }
        .into(),
        args: vec![],
    }
}

/// The version part of an entry's reference key: `version` (lualatex's,
/// given by the caller) or pdflatex's, computed once.
fn reference_version(entry: &Entry, version: &str) -> String {
    static PDFLATEX: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if is_pdflatex(entry) {
        PDFLATEX
            .get_or_init(|| engine_version(&reference_engine(entry)))
            .clone()
    } else {
        version.to_owned()
    }
}

/// The candidate's arguments for an entry: `--compat=pdflatex` instead of
/// `--compat=lualatex` for a pdflatex entry.
pub fn candidate_args(entry: &Entry, args: &[String]) -> Vec<String> {
    args.iter()
        .map(|a| {
            if is_pdflatex(entry) && a == "--compat=lualatex" {
                "--compat=pdflatex".to_owned()
            } else {
                a.clone()
            }
        })
        .collect()
}

/// The cached result of the reference run.
#[derive(Clone, Debug)]
pub struct Reference {
    /// Exit status of the last run (`None`: killed after the time limit).
    pub exit: Option<i32>,
    /// Number of lualatex runs.
    pub passes: u32,
    /// Wall time of all runs and tools.
    pub seconds: f64,
    /// Page count of the PDF.
    pub pages: Option<u32>,
    /// The cached PDF.
    pub pdf: Option<PathBuf>,
    /// The log.
    pub log: Option<String>,
    /// The temporary directory the log was written in (for normalization).
    pub dir: String,
    /// The first error in the log.
    pub first_error: Option<String>,
}

/// The job name (stem of the main file).
fn job_of(main: &str) -> String {
    Path::new(main)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The first TeX error (`! ...` and the following line) of a log, or the
/// first line of a program's terminal output that looks like a crash.
pub fn first_error(log: Option<&str>, terminal: Option<&str>) -> Option<String> {
    if let Some(log) = log {
        let lines: Vec<&str> = log.lines().collect();
        if let Some(i) = lines.iter().position(|l| l.starts_with("! ")) {
            let mut s = lines[i].to_string();
            if let Some(next) = lines.get(i + 1).filter(|l| !l.trim().is_empty()) {
                s.push(' ');
                s.push_str(next.trim());
            }
            return Some(truncate(&s, 200));
        }
    }
    let terminal = terminal?;
    terminal
        .lines()
        .find(|l| {
            l.contains("panicked at")
                || l.starts_with("error")
                || l.starts_with("! ")
                || l.contains("Fatal")
        })
        .map(|l| truncate(l.trim(), 200))
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}

/// The bibliography lines of an `.aux` file and the `.aux` files it inputs
/// (`\citation`, `\bibdata`, `\bibstyle`), and the databases named.
fn aux_bib(
    aux: &Path,
    lines: &mut Vec<String>,
    dbs: &mut Vec<String>,
    depth: u32,
    skip: &[PathBuf],
) {
    if depth > 16 || skip.iter().any(|s| s == aux) {
        return;
    }
    let Ok(text) = fs::read(aux) else {
        return;
    };
    for line in String::from_utf8_lossy(&text).lines() {
        let arg = |p: &str| {
            line.strip_prefix(p)
                .and_then(|r| r.strip_prefix('{'))
                .and_then(|r| r.rfind('}').map(|i| r[..i].to_string()))
        };
        if let Some(a) = arg("\\bibdata") {
            dbs.extend(a.split(',').map(|s| s.trim().to_string()));
            lines.push(line.to_string());
        } else if line.starts_with("\\citation") || line.starts_with("\\bibstyle") {
            lines.push(line.to_string());
        } else if let Some(a) = arg("\\@input") {
            let p = aux.parent().unwrap_or(Path::new(".")).join(a);
            aux_bib(&p, lines, dbs, depth + 1, skip);
        }
    }
}

/// Whether a bibliography database can be found (in the work directory or
/// with `kpsewhich`).
fn bib_found(work: &Path, name: &str) -> bool {
    let file = if name.ends_with(".bib") {
        name.to_string()
    } else {
        format!("{name}.bib")
    };
    work.join(&file).is_file()
        || Command::new("kpsewhich")
            .arg(&file)
            .current_dir(work)
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.is_empty())
}

/// Runs `tool job` in `work` unless `inputs` are those of its last run.
fn run_if_changed(work: &Path, job: &str, tool: &str, args: &[&str], inputs: &[u8]) {
    let mut args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    args.push(job.to_owned());
    run_command_if_changed(work, tool, tool, &args, inputs);
}

/// Runs `program args` in `work` unless `inputs` are those of its last
/// run, which `name` (a file name) keeps apart from other runs.
fn run_command_if_changed(work: &Path, name: &str, program: &str, args: &[String], inputs: &[u8]) {
    let state = work.join(format!(".xtask-{name}-state"));
    let key = format!("{:016x}", fnv(inputs));
    if fs::read_to_string(&state).is_ok_and(|s| s == key) {
        return;
    }
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(work);
    util::deterministic_env(&mut cmd);
    let out = work.join(format!(".xtask-{name}.txt"));
    if util::run_logged(&mut cmd, &out, Duration::from_secs(300)).is_ok() {
        let _ = fs::write(&state, key);
    }
}

/// The `.aux` files `\@input` by `aux`, and theirs.
fn aux_inputs(aux: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 16 {
        return;
    }
    let Ok(text) = fs::read(aux) else {
        return;
    };
    for line in String::from_utf8_lossy(&text).lines() {
        if let Some(a) = line
            .strip_prefix("\\@input{")
            .and_then(|r| r.rfind('}').map(|i| &r[..i]))
        {
            let p = aux.parent().unwrap_or(Path::new(".")).join(a);
            if !out.contains(&p) {
                out.push(p.clone());
                aux_inputs(&p, out, depth + 1);
            }
        }
    }
}

/// The bibliographies of their own besides the job's, as retex finds
/// them: the `.aux` files with a `\bibdata` line of their own, apart from
/// the job's (multibib, bibunits, bibtopic), or included by it with
/// chapterbib. By their names relative to `work`, without `.aux`.
fn bib_units(work: &Path, job: &str, chapterbib: bool) -> Vec<String> {
    let mut included = Vec::new();
    aux_inputs(&work.join(format!("{job}.aux")), &mut included, 0);
    let mut candidates: Vec<PathBuf> = fs::read_dir(work)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    if chapterbib {
        candidates.extend(included.iter().cloned());
    }
    let mut units = Vec::new();
    for p in candidates {
        let Some(stem) = p
            .strip_prefix(work)
            .ok()
            .and_then(|r| r.to_str())
            .and_then(|r| r.strip_suffix(".aux"))
        else {
            continue;
        };
        if stem == job
            || matches!(stem, "btaux" | "btbbl")
            || (included.contains(&p) && !chapterbib)
            || units.iter().any(|u| u == stem)
        {
            continue;
        }
        let own = fs::read(&p).is_ok_and(|t| {
            String::from_utf8_lossy(&t)
                .lines()
                .any(|l| l.starts_with("\\bibdata{"))
        });
        if own {
            units.push(stem.to_owned());
        }
    }
    units.sort();
    units
}

/// `$makeindex` of a `latexmkrc` (or `.latexmkrc`) in `work`, as retex
/// reads it: the last single- or double-quoted assignment, with latexmk's
/// `%S`, `%D`, `%B`, `%O` and `%%`, and `%S` at the end when neither `%S`
/// nor `%B` is there. The words of the command.
fn latexmkrc_makeindex(work: &Path, job: &str) -> Option<Vec<String>> {
    latexmkrc_command(
        work,
        "makeindex",
        &format!("{job}.idx"),
        &format!("{job}.ind"),
        job,
    )
}

/// `$name` of a `latexmkrc` in `work` (see [`latexmkrc_makeindex`]), with
/// `%S` the input `input`, `%D` the output `output` and `%B` the job.
fn latexmkrc_command(
    work: &Path,
    name: &str,
    input: &str,
    output: &str,
    job: &str,
) -> Option<Vec<String>> {
    let var = format!("${name}");
    let mut template = None;
    for name in ["latexmkrc", ".latexmkrc"] {
        let Ok(text) = fs::read_to_string(work.join(name)) else {
            continue;
        };
        for line in text.lines() {
            let Some(rest) = line
                .trim_start()
                .strip_prefix(var.as_str())
                .map(str::trim_start)
                .and_then(|r| r.strip_prefix('='))
                .map(str::trim_start)
            else {
                continue;
            };
            let Some(q) = rest.chars().next().filter(|c| *c == '\'' || *c == '"') else {
                continue;
            };
            if let Some((v, _)) = rest[1..].split_once(q) {
                template = Some(v.to_owned());
            }
        }
    }
    let mut t = template.filter(|t| !t.trim_start().starts_with("internal "))?;
    if !t.contains("%S") && !t.contains("%B") {
        t.push_str(" %S");
    }
    let t = t
        .replace("%%", "\u{0}")
        .replace("%S", input)
        .replace("%D", output)
        .replace("%B", job)
        .replace("%O", "")
        .replace('\u{0}', "%");
    let words: Vec<String> = t.split_whitespace().map(str::to_owned).collect();
    (!words.is_empty()).then_some(words)
}

/// The index package's `\newindex{tag}{in}{out}{title}` in the `.tex`
/// files of `work`: (tag, in, out).
fn newindexes(work: &Path) -> Vec<(String, String, String)> {
    let re = Regex::new(r"\\newindex\{([^}]*)\}\{([^}]*)\}\{([^}]*)\}").expect("valid regex");
    let mut out = Vec::new();
    let mut stack = vec![work.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "tex" || x == "sty")
                && let Ok(t) = fs::read(&p)
            {
                for c in re.captures_iter(&String::from_utf8_lossy(&t)) {
                    out.push((c[1].to_owned(), c[2].to_owned(), c[3].to_owned()));
                }
            }
        }
    }
    out
}

fn fnv(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// Whether the job loaded the doc package, by its log. The log's lines
/// are cut at 79 characters, which may split the file's path (TeX Live
/// installed in a long directory: `…/base/` then `doc.sty`).
fn loaded_doc(work: &Path, job: &str) -> bool {
    loaded(work, job, "doc.sty")
}

/// Whether the index entries of an `.idx` file are doc's (`=` before the
/// shown text, `>` between levels), which `gind.ist` reads: retex's rule
/// (`retex_cli::index::doc_entries`).
fn doc_entries(idx: &[u8]) -> bool {
    let text = String::from_utf8_lossy(idx);
    let entries: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("\\indexentry{"))
        .collect();
    entries.iter().any(|e| e.contains('=') || e.contains('>'))
        || !entries.iter().any(|e| e.contains('@'))
}

/// Whether the job loaded `file`, by its log (see [`loaded_doc`]).
fn loaded(work: &Path, job: &str, file: &str) -> bool {
    let needle = format!("/{file}").into_bytes();
    fs::read(work.join(format!("{job}.log"))).is_ok_and(|log| {
        let joined: Vec<u8> = log.into_iter().filter(|&b| b != b'\n').collect();
        joined.windows(needle.len()).any(|w| w == needle)
    })
}

/// The tools run between two reference passes: biber, BibTeX (on each
/// bibliography of its own), makeindex (also for nomencl and the index
/// package's further indexes) or the index program the document asks for
/// (xindex, imakeidx's texindy), makeglossaries.
/// With `shipped_bbl`, the bibliography tools only run when every database
/// is present (otherwise they would destroy the shipped `.bbl`).
pub fn drive_tools(work: &Path, job: &str, shipped_bbl: bool) {
    if let Ok(control) = fs::read(work.join(format!("{job}.bcf"))) {
        let re = Regex::new(r"<bcf:datasource[^>]*>([^<]+)</bcf:datasource>").expect("valid regex");
        let text = String::from_utf8_lossy(&control);
        let all_found = re
            .captures_iter(&text)
            .all(|c| bib_found(work, c[1].trim()));
        if !shipped_bbl || all_found {
            match latexmkrc_command(work, "biber", job, &format!("{job}.bbl"), job) {
                Some(w) => run_command_if_changed(work, "biber", &w[0], &w[1..], &control),
                None => run_if_changed(work, job, "biber", &[], &control),
            }
        }
    } else {
        // Bibliographies of their own: BibTeX on each, as one runs it by
        // hand; with chapterbib, the job's own leaves out its included
        // files.
        let units = bib_units(work, job, loaded(work, job, "chapterbib.sty"));
        let skip: Vec<PathBuf> = units
            .iter()
            .map(|u| work.join(format!("{u}.aux")))
            .collect();
        for (stem, name) in std::iter::once((job.to_owned(), "bibtex".to_owned())).chain(
            units
                .iter()
                .map(|u| (u.clone(), format!("bibtex-{}", u.replace('/', "_")))),
        ) {
            let (mut lines, mut dbs) = (Vec::new(), Vec::new());
            let skip: &[PathBuf] = if stem == job { &skip } else { &[] };
            aux_bib(
                &work.join(format!("{stem}.aux")),
                &mut lines,
                &mut dbs,
                0,
                skip,
            );
            dbs.retain(|d| !d.is_empty());
            if !dbs.is_empty() && (!shipped_bbl || dbs.iter().all(|d| bib_found(work, d))) {
                let words = latexmkrc_command(work, "bibtex", &stem, &format!("{stem}.bbl"), &stem)
                    .unwrap_or_else(|| vec!["bibtex".to_owned(), stem.clone()]);
                run_command_if_changed(
                    work,
                    &name,
                    &words[0],
                    &words[1..],
                    lines.join("\n").as_bytes(),
                );
            }
        }
    }
    let idx = work.join(format!("{job}.idx"));
    let ind = work.join(format!("{job}.ind"));
    let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    if let Ok(entries) = fs::read(&idx) {
        // An .ind file newer than the .idx file comes from the document
        // itself (imakeidx runs makeindex through the shell escape).
        let made_by_document =
            matches!((modified(&idx), modified(&ind)), (Some(i), Some(o)) if o > i);
        // Documentation made with the doc package: doc's index style, as
        // retex chooses it (only for doc's entries; entries with
        // makeindex's own `@` keep the default style, as in tikz-cd's
        // manual).
        let doc = loaded_doc(work, job) && doc_entries(&entries);
        let args: &[&str] = if doc { &["-s", "gind.ist"] } else { &[] };
        // The index program the document asks for: xindex
        // (`xindex.sty`), or the texindy command imakeidx names when the
        // shell escape did not run it.
        let log = fs::read(work.join(format!("{job}.log")))
            .map(|l| String::from_utf8_lossy(&l).replace('\n', " "))
            .unwrap_or_default();
        let main_idx = format!("{job}.idx");
        let asked: Option<Vec<String>> = log.split("after calling `").skip(1).find_map(|r| {
            let cmd = r.split('\'').next()?;
            let words: Vec<String> = cmd.split_whitespace().map(str::to_owned).collect();
            (matches!(words.first().map(String::as_str), Some("texindy" | "xindy"))
                && words.last() == Some(&main_idx))
            .then_some(words)
        });
        if made_by_document {
        } else if let Some(words) = latexmkrc_makeindex(work, job) {
            run_command_if_changed(
                work,
                "latexmkrc-makeindex",
                &words[0],
                &words[1..],
                &entries,
            );
        } else if loaded(work, job, "xindex.sty") {
            run_if_changed(work, job, "xindex", &[], &entries);
        } else if let Some(words) = asked {
            run_command_if_changed(work, &words[0].clone(), &words[0], &words[1..], &entries);
        } else {
            run_if_changed(work, job, "makeindex", args, &entries);
        }
    }
    // nomencl's list of symbols, as nomencl's manual says to make it.
    let nlo = work.join(format!("{job}.nlo"));
    if loaded(work, job, "nomencl.sty")
        && let Ok(entries) = fs::read(&nlo)
    {
        let args = [
            format!("{job}.nlo"),
            "-s".to_owned(),
            "nomencl.ist".to_owned(),
            "-o".to_owned(),
            format!("{job}.nls"),
            "-t".to_owned(),
            format!("{job}.nlg"),
        ];
        run_command_if_changed(work, "makeindex-nlo", "makeindex", &args, &entries);
    }
    // The further indexes of the index package: `makeindex -o
    // <job>.<out> <job>.<in>` for each index the `.aux` file has entries
    // for, with the extensions of its `\newindex`.
    let aux_text = fs::read_to_string(work.join(format!("{job}.aux"))).unwrap_or_default();
    if aux_text.contains("{\\indexentry") {
        for (tag, input, output) in newindexes(work) {
            let entries = format!("\\@writefile{{{tag}}}{{\\indexentry");
            if (input.as_str(), output.as_str()) == ("idx", "ind") || !aux_text.contains(&entries) {
                continue;
            }
            let Ok(data) = fs::read(work.join(format!("{job}.{input}"))) else {
                continue;
            };
            let args = [
                "-o".to_owned(),
                format!("{job}.{output}"),
                "-t".to_owned(),
                format!("{job}-{input}.ilg"),
                format!("{job}.{input}"),
            ];
            run_command_if_changed(
                work,
                &format!("makeindex-{input}"),
                "makeindex",
                &args,
                &data,
            );
        }
    }
    // The glossaries of the glossaries package: makeglossaries, when the
    // package wrote its style's name to the `.aux` file
    // (`\makeglossaries`). Its inputs are the glossaries' entries and
    // the style.
    let aux = fs::read_to_string(work.join(format!("{job}.aux"))).unwrap_or_default();
    let glossaries = aux.contains("\\@istfilename{");
    if glossaries {
        let mut inputs = aux.clone().into_bytes();
        for line in aux.lines() {
            let Some(rest) = line.strip_prefix("\\@newglossary{") else {
                continue;
            };
            if let Some(ext) = rest
                .trim_end()
                .strip_suffix('}')
                .and_then(|r| r.rsplit('{').next())
            {
                inputs.extend(fs::read(work.join(format!("{job}.{ext}"))).unwrap_or_default());
            }
        }
        for ext in ["ist", "xdy"] {
            inputs.extend(fs::read(work.join(format!("{job}.{ext}"))).unwrap_or_default());
        }
        run_if_changed(work, job, "makeglossaries", &[], &inputs);
    }
    // doc's change history (`\RecordChanges`), as retex makes it and
    // l3build does for a package's documentation; the glossaries
    // package's `.glo` takes precedence.
    let glo = work.join(format!("{job}.glo"));
    let doc = loaded_doc(work, job);
    if doc
        && !glossaries
        && let Ok(entries) = fs::read(&glo)
    {
        let state = work.join(".xtask-makeindex-glo-state");
        let key = format!("{:016x}", fnv(&entries));
        if !fs::read_to_string(&state).is_ok_and(|s| s == key) {
            let mut cmd = Command::new("makeindex");
            cmd.args(["-s", "gglo.ist", "-o"])
                .arg(format!("{job}.gls"))
                .arg("-t")
                .arg(format!("{job}.glg"))
                .arg(format!("{job}.glo"))
                .current_dir(work);
            util::deterministic_env(&mut cmd);
            let out = work.join(".xtask-makeindex-glo.txt");
            if util::run_logged(&mut cmd, &out, Duration::from_secs(300)).is_ok() {
                let _ = fs::write(&state, key);
            }
        }
    }
}

/// Whether the source tree ships the job's `.bbl` file.
fn ships_bbl(src: &Path, main: &str) -> bool {
    let job = job_of(main);
    src.join(Path::new(main).with_file_name(format!("{job}.bbl")))
        .is_file()
}

/// The `lualatex --version` line, part of the reference cache key.
/// The reference engine's version and the state of the TeX installation
/// (the modification times of its `ls-R` databases): references made
/// before installing packages are stale.
pub fn lualatex_version() -> String {
    engine_version(&lualatex())
}

/// An engine's `--version` line and the state of the TeX installation.
fn engine_version(engine: &EngineCmd) -> String {
    let mut version = engine.version_line();
    let lsr = Command::new("kpsewhich")
        .args(["-all", "ls-R"])
        .stdin(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    for path in lsr.lines().filter(|l| !l.is_empty()) {
        let time = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        version.push_str(&format!(" {path}@{time}"));
    }
    version
}

fn reference_key(entry: &Entry, version: &str) -> String {
    format!(
        "{} {} {} {DRIVER_VERSION} {:?} {:?}{}",
        entry.sha256,
        entry.main,
        version,
        entry.prepare,
        entry.prelude,
        if entry.args.is_empty() {
            String::new()
        } else {
            format!(" {:?}", entry.args)
        }
    )
}

/// Where an entry's reference is cached: with a prelude, apart from the
/// plain one.
fn reference_dir(entry: &Entry, cache: &Path) -> PathBuf {
    let base = if is_pdflatex(entry) {
        "reference-pdflatex"
    } else {
        "reference"
    };
    let dir = match &entry.prelude {
        Some(p) => cache.join(format!("{base}-{:016x}", fnv(p.as_bytes()))),
        None => cache.join(base),
    };
    dir.join(&entry.name)
}

/// The cached reference result of an entry, if it is up to date.
pub fn cached_reference(entry: &Entry, cache: &Path, version: &str) -> Option<Reference> {
    let dir = reference_dir(entry, cache);
    let job = job_of(&entry.main);
    let meta = util::read_json(&dir.join("reference.json"))?;
    if meta["key"] != reference_key(entry, &reference_version(entry, version)) {
        return None;
    }
    let pdf = Some(dir.join(format!("{job}.pdf"))).filter(|p| p.is_file());
    Some(Reference {
        exit: meta["exit"].as_i64().map(|e| e as i32),
        passes: meta["passes"].as_u64().unwrap_or(0) as u32,
        seconds: meta["seconds"].as_f64().unwrap_or(0.0),
        pages: meta["pages"].as_u64().map(|p| p as u32),
        pdf,
        log: fs::read(dir.join(format!("{job}.log")))
            .ok()
            .map(|b| String::from_utf8_lossy(&b).into_owned()),
        dir: meta["dir"].as_str().unwrap_or("").to_string(),
        first_error: meta["first_error"].as_str().map(str::to_string),
    })
}

/// Compiles an entry with its reference engine (lualatex, or pdflatex),
/// or returns the cached result.
pub fn reference(
    entry: &Entry,
    src: &Path,
    cache: &Path,
    version: &str,
    timeout: Duration,
    fresh: bool,
) -> Result<Reference> {
    if !fresh && let Some(r) = cached_reference(entry, cache, version) {
        return Ok(r);
    }
    let dir = reference_dir(entry, cache);
    let key = reference_key(entry, &reference_version(entry, version));
    let job = job_of(&entry.main);
    let meta_path = dir.join("reference.json");
    let shipped = ships_bbl(src, &entry.main);
    let tools = move |work: &Path, job: &str| drive_tools(work, job, shipped);
    let engine = reference_engine(entry);
    let side = oracle::compile(&Compile {
        engine: &engine,
        src,
        main: Path::new(&entry.main),
        label: "corpus-ref",
        fixpoint: true,
        timeout,
        keep: false,
        copy_all: true,
        extra_args: &entry.args,
        between_passes: Some(&tools),
        prepare: &entry.prepare,
        prelude: entry.prelude.as_deref(),
    })?;
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let terminal = fs::read(
        side.work
            .join(format!(".xtask-terminal-{}.txt", side.passes)),
    )
    .ok()
    .map(|b| String::from_utf8_lossy(&b).into_owned());
    let pages = side.pdf.as_deref().and_then(|p| oracle::pdf_pages(p).ok());
    let mut pdf = None;
    if let Some(p) = &side.pdf {
        let dest = dir.join(format!("{job}.pdf"));
        fs::copy(p, &dest).map_err(|e| e.to_string())?;
        pdf = Some(dest);
    }
    if let Some(log) = &side.log {
        fs::write(dir.join(format!("{job}.log")), log).map_err(|e| e.to_string())?;
    }
    if let Some(t) = &terminal {
        let _ = fs::write(dir.join("terminal.txt"), t);
    }
    let r = Reference {
        exit: side.exit,
        passes: side.passes,
        seconds: side.elapsed.as_secs_f64(),
        pages,
        pdf,
        first_error: first_error(side.log.as_deref(), terminal.as_deref()),
        log: side.log.clone(),
        dir: side.dir.path().to_string_lossy().into_owned(),
    };
    util::write_json(
        &meta_path,
        &json!({
            "key": key,
            "exit": r.exit,
            "passes": r.passes,
            "seconds": r.seconds,
            "pages": r.pages,
            "dir": r.dir,
            "first_error": r.first_error,
        }),
    )?;
    Ok(r)
}

/// Options of `corpus run`.
pub struct RunOptions {
    /// The candidate.
    pub engine: EngineCmd,
    /// Arguments after the engine's own (`--compat=lualatex`).
    pub extra_args: Vec<String>,
    /// Drive the candidate to the fixed point (classic engines).
    pub candidate_fixpoint: bool,
    /// Parallel workers.
    pub jobs: usize,
    /// Default limit of each engine run.
    pub timeout: Duration,
    /// Raster resolution.
    pub dpi: u32,
    /// Recompile the reference even when cached.
    pub fresh_reference: bool,
    /// Keep the candidate's temporary directories.
    pub keep: bool,
    /// Results file.
    pub results: PathBuf,
    /// Baseline to compare with, if any.
    pub baseline: Option<PathBuf>,
    /// Write the results to `bench/corpus-baseline.json` too.
    pub save_baseline: bool,
}

/// The outcome of one entry.
struct Outcome {
    name: String,
    status: String,
    reference: Option<Reference>,
    cand_exit: Option<Option<i32>>,
    cand_passes: u32,
    cand_seconds: Option<f64>,
    differing: Vec<usize>,
    cand_pages: Option<usize>,
    log_identical: Option<bool>,
    first_error: Option<String>,
    tags: Vec<String>,
}

impl Outcome {
    fn speedup(&self) -> Option<f64> {
        let r = self.reference.as_ref()?;
        let c = self.cand_seconds?;
        (r.pdf.is_some() && self.has_pdf() && c > 0.0).then(|| r.seconds / c)
    }

    fn has_pdf(&self) -> bool {
        matches!(
            self.status.as_str(),
            "identical" | "exit" | "differs" | "pages"
        )
    }

    fn to_json(&self) -> Value {
        let r = self.reference.as_ref();
        json!({
            "status": self.status,
            "tags": self.tags,
            "reference": r.map(|r| json!({
                "exit": r.exit,
                "passes": r.passes,
                "seconds": round3(r.seconds),
                "pages": r.pages,
                "first_error": r.first_error,
            })),
            "candidate": self.cand_seconds.map(|s| json!({
                "exit": self.cand_exit.flatten(),
                "passes": self.cand_passes,
                "seconds": round3(s),
                "pages": self.cand_pages,
                "first_error": self.first_error,
            })),
            "speedup": self.speedup().map(|s| (s * 100.0).round() / 100.0),
            "pages_differing": self.differing.len(),
            "differing_pages": self.differing.iter().take(20).collect::<Vec<_>>(),
            "log_identical": self.log_identical,
        })
    }
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// The rank of a status (higher is better); unknown statuses rank lowest.
pub fn rank(status: &str) -> usize {
    STATUSES
        .iter()
        .position(|s| *s == status)
        .map_or(0, |i| STATUSES.len() - i)
}

/// Compiles and compares one entry.
fn run_entry(
    entry: &Entry,
    src: &Path,
    opts: &RunOptions,
    version: &str,
    normalizer: &Normalizer,
) -> Result<Outcome> {
    let cache = super::fetch::cache_dir();
    let timeout = entry
        .timeout
        .map(Duration::from_secs)
        .unwrap_or(opts.timeout);
    let reference = reference(entry, src, &cache, version, timeout, opts.fresh_reference)?;
    let mut out = Outcome {
        name: entry.name.clone(),
        status: "ref-fail".into(),
        reference: Some(reference.clone()),
        cand_exit: None,
        cand_passes: 0,
        cand_seconds: None,
        differing: Vec::new(),
        cand_pages: None,
        log_identical: None,
        first_error: None,
        tags: entry.tags.clone(),
    };
    let Some(ref_pdf) = reference.pdf.clone() else {
        return Ok(out);
    };
    let shipped = ships_bbl(src, &entry.main);
    let tools = move |work: &Path, job: &str| drive_tools(work, job, shipped);
    let extra_args: Vec<String> = candidate_args(entry, &opts.extra_args)
        .into_iter()
        .chain(entry.args.iter().cloned())
        .collect();
    let side = oracle::compile(&Compile {
        engine: &opts.engine,
        src,
        main: Path::new(&entry.main),
        label: "corpus-cand",
        fixpoint: opts.candidate_fixpoint,
        timeout,
        keep: opts.keep,
        copy_all: true,
        extra_args: &extra_args,
        between_passes: if opts.candidate_fixpoint {
            Some(&tools)
        } else {
            None
        },
        prepare: &entry.prepare,
        prelude: entry.prelude.as_deref(),
    })?;
    if opts.keep {
        println!("  {}: kept {}", entry.name, side.dir.path().display());
    }
    out.cand_exit = Some(side.exit);
    out.cand_passes = side.passes;
    out.cand_seconds = Some(side.elapsed.as_secs_f64());
    let terminal = fs::read(
        side.work
            .join(format!(".xtask-terminal-{}.txt", side.passes)),
    )
    .ok()
    .map(|b| String::from_utf8_lossy(&b).into_owned());
    out.first_error = first_error(side.log.as_deref(), terminal.as_deref());
    let job = job_of(&entry.main);
    let out_dir = util::workspace_root()
        .join("target/corpus/out")
        .join(&entry.name);
    let _ = fs::remove_dir_all(&out_dir);
    let log_check = oracle::compare_logs(
        (reference.log.as_deref(), Path::new(&reference.dir)),
        (side.log.as_deref(), side.dir.path()),
        &job,
        normalizer,
    );
    out.log_identical = Some(log_check.ok);
    out.status = match (side.exit, &side.pdf) {
        (None, _) => "timeout".into(),
        (Some(e), _) if !(0..100).contains(&e) => "crash".into(),
        (_, None) => "no-pdf".into(),
        (Some(e), Some(cand_pdf)) => {
            let diff = oracle::raster_diff(
                (&ref_pdf, &side.work.join(".xtask-raster-ref")),
                (cand_pdf, &side.work.join(".xtask-raster")),
                opts.dpi,
                Some((&out_dir, &job, 3)),
            )?;
            out.differing = diff.differing.iter().map(|&(p, _)| p).collect();
            out.cand_pages = Some(diff.cand_pages);
            if diff.ref_pages != diff.cand_pages {
                "pages".into()
            } else if !diff.identical() {
                "differs".into()
            } else if Some(e) != reference.exit {
                "exit".into()
            } else {
                "identical".into()
            }
        }
    };
    if out.status != "identical" || !log_check.ok {
        // Keep what is needed to investigate.
        fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
        if let Some(log) = &side.log {
            let _ = fs::write(out_dir.join(format!("{job}.log")), log);
        }
        if let Some(t) = &terminal {
            let _ = fs::write(out_dir.join("terminal.txt"), t);
        }
        if !log_check.ok {
            let _ = fs::write(out_dir.join("log.diff"), &log_check.detail);
        }
    }
    Ok(out)
}

/// Whether `gs` (as `repstopdf` runs it) can write a file in `dir`, where
/// the documents are compiled. Ubuntu's AppArmor profile for `gs` allows
/// writing in the home directory, `/tmp`, `/mnt` and `/media` only, and
/// epstopdf then leaves its figures out. True without `gs`.
fn ghostscript_writes_in(dir: &Path) -> bool {
    let probe = dir.join(format!("retex-xtask-gs-{}", std::process::id()));
    if fs::create_dir_all(&probe).is_err() {
        return true;
    }
    let ran = Command::new("gs")
        .args(["-q", "-dSAFER", "-dBATCH", "-dNOPAUSE", "-sDEVICE=pdfwrite"])
        .args(["-sOutputFile=probe.pdf", "-c", "quit"])
        .current_dir(&probe)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let ok = ran.is_err() || probe.join("probe.pdf").is_file();
    let _ = fs::remove_dir_all(&probe);
    ok
}

/// Runs the selected entries; returns whether no entry regressed against
/// the baseline.
pub fn run(entries: &[(Entry, PathBuf)], opts: &RunOptions) -> Result<bool> {
    let version = lualatex_version();
    let normalizer = Normalizer::from_environment();
    let pdflatex = entries.iter().filter(|(e, _)| is_pdflatex(e)).count();
    let references = match pdflatex {
        0 => format!("reference {version}"),
        n if n == entries.len() => {
            format!("reference {}", reference_version(&entries[0].0, &version))
        }
        n => format!(
            "references lualatex ({version}) for {}, pdflatex for {n}",
            entries.len() - n
        ),
    };
    println!(
        "corpus run: {} entries, {references}, candidate {}, {} worker(s), {} dpi",
        entries.len(),
        opts.engine.shell_string(),
        opts.jobs,
        opts.dpi
    );
    if !ghostscript_writes_in(&std::env::temp_dir()) {
        println!(
            "warning: Ghostscript cannot write in {} (an AppArmor profile?): EPS figures \
             converted by repstopdf will be missing; set TMPDIR to another directory",
            std::env::temp_dir().display()
        );
    }
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<Outcome>>> =
        Mutex::new((0..entries.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..opts.jobs.max(1) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((entry, src)) = entries.get(i) else {
                        break;
                    };
                    let outcome = run_entry(entry, src, opts, &version, &normalizer)
                        .unwrap_or_else(|e| Outcome {
                            name: entry.name.clone(),
                            status: "error".into(),
                            reference: None,
                            cand_exit: None,
                            cand_passes: 0,
                            cand_seconds: None,
                            differing: Vec::new(),
                            cand_pages: None,
                            log_identical: None,
                            first_error: Some(e),
                            tags: entry.tags.clone(),
                        });
                    println!("  [{}/{}] {}", i + 1, entries.len(), row(&outcome));
                    results.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(outcome);
                }
            });
        }
    });
    let outcomes: Vec<Outcome> = results
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .flatten()
        .collect();
    print_table(&outcomes);
    print_summary(&outcomes);

    // Results: merged into the existing file, so filtered runs update only
    // their entries.
    let mut doc = util::read_json(&opts.results).unwrap_or_else(|| json!({}));
    let mut map = doc
        .get("entries")
        .and_then(|e| e.as_object())
        .cloned()
        .unwrap_or_default();
    for o in &outcomes {
        map.insert(o.name.clone(), o.to_json());
    }
    let sorted: BTreeMap<String, Value> = map.into_iter().collect();
    doc = json!({
        "engine": opts.engine.shell_string(),
        "engine_version": opts.engine.version_line(),
        "reference": version,
        "dpi": opts.dpi,
        "date": util::unix_now(),
        "entries": sorted,
    });
    if let Some(parent) = opts.results.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    util::write_json(&opts.results, &doc)?;
    println!("results: {}", util::display_path(&opts.results));
    let ok = match &opts.baseline {
        Some(b) => compare_with(&outcomes, b),
        None => true,
    };
    if opts.save_baseline {
        let path = util::workspace_root().join("bench/corpus-baseline.json");
        let mut base = util::read_json(&path).unwrap_or_else(|| json!({}));
        let mut map = base
            .get("entries")
            .and_then(|e| e.as_object())
            .cloned()
            .unwrap_or_default();
        for o in &outcomes {
            let mut v = o.to_json();
            // Only what the gate needs; times vary from machine to machine.
            if let Some(obj) = v.as_object_mut() {
                obj.retain(|k, _| matches!(k.as_str(), "status" | "pages_differing"));
            }
            map.insert(o.name.clone(), v);
        }
        let sorted: BTreeMap<String, Value> = map.into_iter().collect();
        base = json!({
            "engine_version": opts.engine.version_line(),
            "reference": version,
            "dpi": opts.dpi,
            "entries": sorted,
        });
        util::write_json(&path, &base)?;
        println!("baseline: {}", util::display_path(&path));
    }
    Ok(ok)
}

fn fmt_exit(e: Option<i32>) -> String {
    e.map_or("killed".into(), |c| c.to_string())
}

/// The result column of an entry.
fn result_text(o: &Outcome) -> String {
    let r = o.reference.as_ref();
    match o.status.as_str() {
        "ref-fail" => format!(
            "skipped: reference {}",
            if r.is_some_and(|r| r.pdf.is_none()) {
                "wrote no PDF".to_string()
            } else {
                format!("exit {}", fmt_exit(r.and_then(|r| r.exit)))
            }
        ),
        "identical" => "identical".into(),
        "exit" => format!(
            "identical rasters, exit {} vs {}",
            fmt_exit(r.and_then(|r| r.exit)),
            fmt_exit(o.cand_exit.flatten())
        ),
        "differs" => format!(
            "{}/{} pages differ",
            o.differing.len(),
            o.cand_pages.unwrap_or(0)
        ),
        "pages" => format!(
            "{} pages vs {}",
            r.and_then(|r| r.pages).unwrap_or(0),
            o.cand_pages.unwrap_or(0)
        ),
        "no-pdf" => format!("no PDF (exit {})", fmt_exit(o.cand_exit.flatten())),
        "crash" => format!("CRASH (exit {})", fmt_exit(o.cand_exit.flatten())),
        "timeout" => "TIMEOUT".into(),
        other => format!("{other}: {}", o.first_error.as_deref().unwrap_or("")),
    }
}

fn row(o: &Outcome) -> String {
    let r = o.reference.as_ref();
    format!(
        "{}: {} (reference {}, candidate {}{})",
        o.name,
        result_text(o),
        r.map_or("-".into(), |r| format!("{:.1} s", r.seconds)),
        o.cand_seconds.map_or("-".into(), |s| format!("{s:.1} s")),
        o.speedup()
            .map(|s| format!(", {s:.1}x"))
            .unwrap_or_default()
    )
}

fn print_table(outcomes: &[Outcome]) {
    let mut sorted: Vec<&Outcome> = outcomes.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let width = sorted
        .iter()
        .map(|o| o.name.len())
        .max()
        .unwrap_or(4)
        .max(5);
    println!(
        "\n{:width$}  {:>5} {:>5} {:>8}  {:>5} {:>8} {:>8}  {:3}  result",
        "entry", "exit", "pages", "ref", "exit", "cand", "speedup", "log"
    );
    for o in sorted {
        let r = o.reference.as_ref();
        println!(
            "{:width$}  {:>5} {:>5} {:>8}  {:>5} {:>8} {:>8}  {:3}  {}",
            o.name,
            r.map_or("-".into(), |r| fmt_exit(r.exit)),
            r.and_then(|r| r.pages)
                .map_or("-".into(), |p| p.to_string()),
            r.map_or("-".into(), |r| format!("{:.2}", r.seconds)),
            o.cand_exit.map_or("-".into(), fmt_exit),
            o.cand_seconds.map_or("-".into(), |s| format!("{s:.2}")),
            o.speedup().map_or("-".into(), |s| format!("{s:.1}x")),
            match o.log_identical {
                Some(true) => "ok",
                Some(false) => "-",
                None => "",
            },
            result_text(o)
        );
    }
}

fn print_summary(outcomes: &[Outcome]) {
    let n = outcomes.len();
    let ref_ok: Vec<&Outcome> = outcomes
        .iter()
        .filter(|o| o.reference.as_ref().is_some_and(|r| r.pdf.is_some()))
        .collect();
    let count = |s: &str| ref_ok.iter().filter(|o| o.status == s).count();
    let with_pdf = ref_ok.iter().filter(|o| o.has_pdf()).count();
    let logs = ref_ok
        .iter()
        .filter(|o| o.log_identical == Some(true))
        .count();
    let speedups: Vec<f64> = ref_ok.iter().filter_map(|o| o.speedup()).collect();
    let (median, _) = util::median_min(&speedups);
    let (rt, ct) = ref_ok
        .iter()
        .filter(|o| o.speedup().is_some())
        .fold((0.0, 0.0), |(r, c), o| {
            (
                r + o.reference.as_ref().map_or(0.0, |r| r.seconds),
                c + o.cand_seconds.unwrap_or(0.0),
            )
        });
    println!(
        "\n{n} entries; the reference wrote a PDF for {}; of these, the candidate wrote a PDF for \
         {with_pdf}, {} identical rasters ({} with another exit status), {} differing pages, \
         {} page counts, {} without PDF, {} crashes, {} timeouts; {logs} identical logs",
        ref_ok.len(),
        count("identical") + count("exit"),
        count("exit"),
        count("differs"),
        count("pages"),
        count("no-pdf"),
        count("crash"),
        count("timeout"),
    );
    if !speedups.is_empty() {
        println!(
            "speedup: median {median:.2}x, total {:.2}x ({rt:.1} s reference vs {ct:.1} s candidate)",
            rt / ct
        );
    }
    let errors: Vec<&&Outcome> = ref_ok
        .iter()
        .filter(|o| !o.has_pdf() || o.status == "exit")
        .collect();
    if !errors.is_empty() {
        println!("\ncandidate errors:");
        for o in errors {
            println!(
                "  {}: {}",
                o.name,
                o.first_error.as_deref().unwrap_or("(no error message)")
            );
        }
    }
}

/// Compares with a baseline results file; returns whether nothing
/// regressed.
fn compare_with(outcomes: &[Outcome], baseline: &Path) -> bool {
    let Some(base) = util::read_json(baseline) else {
        println!("no baseline at {}", util::display_path(baseline));
        return true;
    };
    let (mut worse, mut better) = (Vec::new(), Vec::new());
    for o in outcomes {
        let Some(old) = base["entries"][&o.name]["status"].as_str() else {
            continue;
        };
        let old_pages = base["entries"][&o.name]["pages_differing"]
            .as_u64()
            .unwrap_or(0) as usize;
        if o.status == "ref-fail" || old == "ref-fail" {
            continue;
        }
        let (a, b) = (rank(old), rank(&o.status));
        if b < a || (b == a && o.status == "differs" && o.differing.len() > old_pages) {
            worse.push(format!(
                "{}: {old} -> {} ({} pages differ, {old_pages} before)",
                o.name,
                o.status,
                o.differing.len()
            ));
        } else if b > a || (b == a && o.status == "differs" && o.differing.len() < old_pages) {
            better.push(format!("{}: {old} -> {}", o.name, o.status));
        }
    }
    println!(
        "\ncompared with {}: {} regression(s), {} improvement(s)",
        util::display_path(baseline),
        worse.len(),
        better.len()
    );
    for w in &worse {
        println!("  REGRESSION {w}");
    }
    for b in &better {
        println!("  improved   {b}");
    }
    worse.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors() {
        let log = "a\n! Undefined control sequence.\nl.12 \\foo\n\nmore\n! Second.\n";
        assert_eq!(
            first_error(Some(log), None).unwrap(),
            "! Undefined control sequence. l.12 \\foo"
        );
        assert_eq!(
            first_error(None, Some("x\nthread 'main' panicked at src/a.rs:1:2:\n")).unwrap(),
            "thread 'main' panicked at src/a.rs:1:2:"
        );
        assert!(first_error(Some("fine\n"), Some("ok\n")).is_none());
    }

    #[test]
    fn ranks() {
        assert!(rank("identical") > rank("differs"));
        assert!(rank("differs") > rank("crash"));
        assert_eq!(rank("ref-fail"), 0);
    }

    #[test]
    fn ghostscript_probe() {
        // A directory that cannot be made: no warning. (Whether `gs` may
        // write in the temporary directory depends on the machine.)
        assert!(ghostscript_writes_in(Path::new("/dev/null/x")));
    }

    #[test]
    fn aux_lines() {
        let dir = std::env::temp_dir().join(format!("retex-xtask-aux-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("a.aux"),
            "\\citation{x}\n\\@input{b.aux}\n\\bibstyle{plain}\n",
        )
        .unwrap();
        fs::write(dir.join("b.aux"), "\\bibdata{refs, more}\n").unwrap();
        let (mut lines, mut dbs) = (Vec::new(), Vec::new());
        aux_bib(&dir.join("a.aux"), &mut lines, &mut dbs, 0, &[]);
        assert_eq!(dbs, vec!["refs", "more"]);
        assert_eq!(lines.len(), 3);
        fs::remove_dir_all(&dir).unwrap();
    }
}
