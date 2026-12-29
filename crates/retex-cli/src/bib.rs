//! Running BibTeX or biber from the pass driver.
//!
//! After a pass (and before the first pass of a build, from the files the
//! last build kept; see `Driver::bibliography_first`):
//!
//! * if biblatex wrote a control file (`<job>.bcf`), biber is run when the
//!   control file or a `.bib` file it names changed;
//! * otherwise, if the job's `.aux` file names a bibliography database
//!   (`\bibdata`), BibTeX is run when its inputs changed: the `\citation`,
//!   `\bibdata` and `\bibstyle` lines of the `.aux` files (following
//!   `\@input`), and the `.bib` and `.bst` files they name.
//!
//! Both run in process (retex-bib), reading their inputs through
//! kpathsea; `RETEX_BIB=external` runs the installed programs instead.
//! What retex-bib does not support (other data source types than
//! BibTeX files) goes to the installed program.
//!
//! A hash of the inputs is kept next to the `.bbl` file (`<job>.retex-bib`),
//! so unchanged documents do not rerun either tool, even when the last run
//! failed. The tool's messages (its `.blg` transcript) become diagnostics,
//! read again while the inputs stay the same, so that each build reports
//! them once. A `.bbl` file is never remade while a database it needs is
//! missing (a shipped bibliography).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;

use retex_engine::diag::{Diagnostic, Severity};
use retex_kpath::{FileFormat, Kpathsea};

/// What BibTeX reads, from the `.aux` files.
#[derive(Debug, Default, PartialEq, Eq)]
struct AuxBib {
    /// The relevant lines, in order.
    lines: Vec<String>,
    /// Database names from `\bibdata`.
    databases: Vec<String>,
    /// Style name from `\bibstyle`.
    style: Option<String>,
}

/// Collects the BibTeX lines of `aux` and of the `.aux` files it inputs.
/// Each file is read once: an `.aux` file that inputs itself (several
/// times) made the reading exponential.
fn read_aux(aux: &Path, out: &mut AuxBib, seen: &mut Vec<PathBuf>) {
    read_aux_but(aux, out, seen, &[]);
}

/// [`read_aux`], leaving out the files `skip`.
fn read_aux_but(aux: &Path, out: &mut AuxBib, seen: &mut Vec<PathBuf>, skip: &[PathBuf]) {
    if seen.iter().any(|p| p == aux) || seen.len() >= 64 || skip.iter().any(|p| p == aux) {
        return;
    }
    seen.push(aux.to_path_buf());
    let Ok(text) = std::fs::read(aux) else {
        return;
    };
    let text = String::from_utf8_lossy(&text);
    for line in text.lines() {
        let arg = |prefix: &str| {
            line.strip_prefix(prefix)
                .and_then(|r| r.strip_prefix('{'))
                .and_then(|r| r.rfind('}').map(|i| r[..i].to_owned()))
        };
        if let Some(a) = arg("\\citation") {
            out.lines.push(format!("citation:{a}"));
        } else if let Some(a) = arg("\\bibdata") {
            out.lines.push(format!("bibdata:{a}"));
            out.databases.extend(
                a.split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty()),
            );
        } else if let Some(a) = arg("\\bibstyle") {
            out.lines.push(format!("bibstyle:{a}"));
            out.style = Some(a.trim().to_owned());
        } else if let Some(a) = arg("\\@input") {
            let p = aux.parent().unwrap_or(Path::new(".")).join(a);
            read_aux_but(&p, out, seen, skip);
        }
    }
}

/// FNV-1a over a sequence of byte strings.
fn hash(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for &b in p.iter().chain(b"\0") {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// The outcome of [`update`].
#[derive(Default)]
pub struct Outcome {
    /// The tool ran and wrote the `.bbl` file at this path.
    pub ran: Option<PathBuf>,
    /// Its errors and warnings, from this run or from the last one if
    /// the inputs did not change.
    pub diagnostics: Vec<Diagnostic>,
}

/// The commands a project's `latexmkrc` gives for BibTeX and biber
/// (`$bibtex`, `$biber`), as templates with latexmk's placeholders.
#[derive(Default)]
pub struct Commands {
    pub bibtex: Option<String>,
    pub biber: Option<String>,
}

/// Runs biber or BibTeX for job `job` in `dir` if their inputs changed.
/// BibTeX leaves out the `.aux` files of `units`, bibliographies of
/// their own ([`units`]). `commands` replace the programs.
pub fn update(
    dir: &Path,
    job: &str,
    kpse: &mut Kpathsea,
    units: &[String],
    commands: &Commands,
) -> Outcome {
    let bcf = dir.join(format!("{job}.bcf"));
    match std::fs::read(&bcf) {
        Ok(control) => update_biber(dir, job, &control, kpse, commands.biber.as_deref()),
        Err(_) => update_bibtex(dir, job, kpse, units, commands.bibtex.as_deref()),
    }
}

/// The bibliographies of their own besides the job's, by the names of
/// their `.aux` files without `.aux` (relative to `dir`): among the
/// `.aux` files a pass wrote (`written`, relative to `dir`), those with a
/// `\bibdata` line of their own. multibib (`<name>.aux` for each
/// `\newcites`), bibunits (`bu1.aux`, ...) and bibtopic (`<job>1.aux`,
/// ...) write such files apart from the job's `.aux` file; BibTeX runs
/// on each, as one runs it by hand. The `.aux` files of `\include` are
/// read through the job's `.aux` file (`\@input`), and are bibliographies
/// of their own only with chapterbib (`chapterbib`), one per included
/// file.
pub fn units(dir: &Path, job: &str, written: &[PathBuf], chapterbib: bool) -> Vec<String> {
    let main = dir.join(format!("{job}.aux"));
    let mut included = Vec::new();
    read_aux(&main, &mut AuxBib::default(), &mut included);
    let mut out = Vec::new();
    for name in written {
        let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".aux")) else {
            continue;
        };
        let path = dir.join(name);
        // bibtopic's working files, not bibliographies.
        let scratch = matches!(stem, "btaux" | "btbbl");
        if path == main || scratch || out.iter().any(|u| u == stem) {
            continue;
        }
        if included.contains(&path) && !chapterbib {
            continue;
        }
        let own = std::fs::read(&path).is_ok_and(|t| {
            String::from_utf8_lossy(&t)
                .lines()
                .any(|l| l.starts_with("\\bibdata{"))
        });
        if own {
            out.push(stem.to_owned());
        }
    }
    out.sort();
    out
}

/// The bibliographies of their own that the last build ran BibTeX on
/// besides job `job` (see [`units`]), from the state files it left in
/// `dir` (`<unit>.retex-bib`, `chapters/one.retex-bib`) whose `.aux`
/// file is still there.
pub fn kept_units(dir: &Path, job: &str) -> Vec<String> {
    fn walk(dir: &Path, rel: &Path, depth: u32, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir.join(rel)) else {
            return;
        };
        for e in entries.flatten() {
            let name = rel.join(e.file_name());
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < 3 {
                    walk(dir, &name, depth + 1, out);
                }
            } else if let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".retex-bib"))
                && dir.join(format!("{stem}.aux")).is_file()
            {
                out.push(stem.replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, Path::new(""), 0, &mut out);
    out.retain(|u| u != job);
    out.sort();
    out
}

/// The files biber or BibTeX reads for job `job` in `dir`, as found: the
/// data sources of the `.bcf` file, else the databases and the style of
/// the `.aux` files. `--watch` watches them, as the pass did not read them.
pub fn inputs(dir: &Path, job: &str, kpse: &mut Kpathsea) -> Vec<PathBuf> {
    let mut find = |name: &str, fmt: FileFormat| {
        let local = dir.join(name);
        kpse.find_file(&local.to_string_lossy(), fmt)
            .or_else(|| kpse.find_file(name, fmt))
    };
    if let Ok(control) = std::fs::read(dir.join(format!("{job}.bcf"))) {
        return bcf_datasources(&control)
            .iter()
            .filter_map(|n| find(n, FileFormat::Bib))
            .collect();
    }
    let mut aux = AuxBib::default();
    read_aux(&dir.join(format!("{job}.aux")), &mut aux, &mut Vec::new());
    let mut out: Vec<PathBuf> = aux
        .databases
        .iter()
        .filter_map(|n| find(n, FileFormat::Bib))
        .collect();
    out.extend(aux.style.as_deref().and_then(|s| find(s, FileFormat::Bst)));
    out
}

/// The `.bib` files named by the data sources of a biber control file.
fn bcf_datasources(control: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(control);
    let mut out = Vec::new();
    let mut rest = &text[..];
    while let Some(i) = rest.find("<bcf:datasource") {
        rest = &rest[i..];
        let Some(close) = rest.find('>') else { break };
        let attrs = &rest[..close];
        let body = &rest[close + 1..];
        let Some(end) = body.find("</bcf:datasource>") else {
            break;
        };
        if attrs.contains("type=\"file\"") {
            out.push(body[..end].trim().to_owned());
        }
        rest = &body[end..];
    }
    out
}

/// Runs biber if the control file or its data sources changed.
fn update_biber(
    dir: &Path,
    job: &str,
    control: &[u8],
    kpse: &mut Kpathsea,
    command: Option<&str>,
) -> Outcome {
    let mut contents: Vec<Vec<u8>> = vec![b"biber".to_vec(), control.to_vec()];
    // The .bbl format follows the installed biblatex: another biblatex,
    // another run.
    contents.extend(read_input(dir, "biblatex.sty", FileFormat::Tex, kpse));
    let mut missing = false;
    for name in bcf_datasources(control) {
        match read_input(dir, &name, FileFormat::Bib, kpse) {
            Some(data) => contents.push(data),
            None => missing = true,
        }
    }
    if missing && keep_bbl(dir, job) {
        return Outcome::default();
    }
    let sources = bcf_datasources(control);
    let mut out = run_if_changed(dir, job, &contents, "biber", kpse, command);
    if let Ok(blg) = std::fs::read(dir.join(format!("{job}.blg"))) {
        out.diagnostics.extend(biber_diagnostics(
            &String::from_utf8_lossy(&blg),
            &sources,
            dir,
        ));
    }
    out
}

/// Runs `tool` on `job` unless the hash of `contents` (and retex's
/// version) matches the one recorded at its last run (which may have
/// failed). `command`, a `latexmkrc`'s template, replaces the program
/// unless it is the tool itself without options; a program it names
/// that is not installed leaves the work to retex's own, with a warning.
fn run_if_changed(
    dir: &Path,
    job: &str,
    contents: &[Vec<u8>],
    tool: &str,
    kpse: &mut Kpathsea,
    command: Option<&str>,
) -> Outcome {
    // A program found missing is not tried again in this build's passes.
    static MISSING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let words = command.and_then(|t| crate::latexmkrc::bib_command(t, job));
    if let Some(w) = &words
        && MISSING.lock().is_ok_and(|m| m.contains(&w[0]))
    {
        let mut out = run_if_changed(dir, job, contents, tool, kpse, None);
        out.diagnostics.push(missing_program(&w[0], tool, w));
        return out;
    }
    let own = words
        .as_ref()
        .is_none_or(|w| w.len() == 2 && w[0] == tool && w[1] == job);
    // With retex's version: a new retex makes the file again, as what it
    // writes may have changed; with the command, a new one makes it too.
    let mut parts: Vec<&[u8]> = vec![env!("CARGO_PKG_VERSION").as_bytes()];
    let joined = words.as_ref().map(|w| w.join(" ")).unwrap_or_default();
    parts.push(joined.as_bytes());
    parts.extend(contents.iter().map(Vec::as_slice));
    let key = format!("{:016x}", hash(&parts));
    let bbl = dir.join(format!("{job}.bbl"));
    let state = dir.join(format!("{job}.retex-bib"));
    let recorded = std::fs::read_to_string(&state).unwrap_or_default();
    let mut recorded = recorded.split_whitespace();
    if recorded.next() == Some(key.as_str()) && (bbl.is_file() || recorded.next() == Some("failed"))
    {
        return Outcome::default();
    }
    let (program, args) = match &words {
        Some(w) if !own => (w[0].clone(), w[1..].to_vec()),
        _ => (tool.to_owned(), vec![job.to_owned()]),
    };
    crate::progress::note(&format!("running {program}"));
    if crate::report::name_tools() {
        let _hold = crate::progress::hold(false);
        eprintln!("retex: running {program} {job}");
    }
    if !external() && own {
        match run_internal(dir, job, tool, kpse) {
            Ok(failed) => {
                let mark = if failed { " failed" } else { "" };
                let _ = std::fs::write(&state, format!("{key}{mark}\n"));
                return Outcome {
                    ran: bbl.is_file().then_some(bbl),
                    diagnostics: Vec::new(),
                };
            }
            // What retex-bib does not do yet goes to the installed
            // program.
            Err(retex_bib::Error::Unsupported(_)) => {}
            Err(e) => {
                return Outcome {
                    ran: None,
                    diagnostics: vec![tool_error(tool, format!("{tool}: {e}"))],
                };
            }
        }
    }
    let mut cmd = Command::new(&program);
    cmd.args(&args).current_dir(dir);
    for var in ["BIBINPUTS", "BSTINPUTS"] {
        let job = retex_kpath::job_var(var);
        if dir != Path::new(".")
            && let Ok(cwd) = std::env::current_dir()
        {
            // The tool runs in the output directory; the document's own
            // databases and styles are in the current one.
            let old = job.or_else(|| std::env::var(var).ok());
            cmd.env(var, path_from(&cwd, &old.unwrap_or_default()));
        } else if let Some(value) = job {
            cmd.env(var, value);
        }
    }
    match cmd.output() {
        Ok(o) => {
            // BibTeX exits with 1 for warnings and 2 for errors, biber
            // with 2 for errors; the `.bbl` file is written all the same,
            // and the errors are in the transcript.
            let failed = o.status.code().is_none_or(|c| c > 1);
            let mark = if failed { " failed" } else { "" };
            let _ = std::fs::write(&state, format!("{key}{mark}\n"));
            Outcome {
                ran: bbl.is_file().then_some(bbl),
                diagnostics: Vec::new(),
            }
        }
        // A latexmkrc's program that is not installed: retex's own tool.
        Err(_) if !own && !external() => {
            if let Ok(mut m) = MISSING.lock() {
                m.push(program.clone());
            }
            let mut out = run_if_changed(dir, job, contents, tool, kpse, None);
            out.diagnostics
                .push(missing_program(&program, tool, &words.unwrap_or_default()));
            out
        }
        Err(e) => Outcome {
            ran: None,
            diagnostics: vec![tool_error(&program, format!("cannot run {program}: {e}"))],
        },
    }
}

/// The search path `path` of a program that runs in another directory
/// than `cwd`: `cwd` first, and each relative folder also from there.
fn path_from(cwd: &Path, path: &str) -> String {
    let sep = if cfg!(windows) { ';' } else { ':' };
    let mut out = cwd.display().to_string();
    for entry in path.split(sep) {
        // Not kpathsea's `$VAR`, `~` and `!!`.
        if !entry.is_empty()
            && !entry.starts_with(['$', '~', '!', '{'])
            && !Path::new(entry).is_absolute()
        {
            out.push(sep);
            out.push_str(&format!("{}/{entry}", cwd.display()));
        }
        out.push(sep);
        out.push_str(entry);
    }
    out
}

/// Whether the installed programs run instead of retex-bib
/// (`RETEX_BIB=external`).
fn external() -> bool {
    std::env::var("RETEX_BIB").is_ok_and(|v| v == "external")
}

/// The inputs of retex-bib: the output directory first (the `.aux` and
/// `.bcf` files are there), then kpathsea's search (the current
/// directory, then the installation).
struct KpseFiles<'a> {
    dir: &'a Path,
    kpse: RefCell<&'a mut Kpathsea>,
}

impl retex_bib::FileAccess for KpseFiles<'_> {
    fn read(&self, name: &str, kind: retex_bib::FileKind) -> Option<(String, Vec<u8>)> {
        use retex_bib::FileKind;
        let local = self.dir.join(name);
        if matches!(kind, FileKind::Aux | FileKind::Bcf) {
            let data = std::fs::read(&local).ok()?;
            return Some((name.to_owned(), data));
        }
        let fmt = match kind {
            FileKind::Bst => FileFormat::Bst,
            FileKind::Bib => FileFormat::Bib,
            _ => FileFormat::Tex,
        };
        let mut kpse = self.kpse.borrow_mut();
        let path = kpse
            .find_file(&local.to_string_lossy(), fmt)
            .or_else(|| kpse.find_file(name, fmt))?;
        let data = std::fs::read(&path).ok()?;
        Some((path.to_string_lossy().into_owned(), data))
    }
}

/// Runs `tool` in process and writes its `.bbl` and `.blg` files; true
/// if it reported errors.
fn run_internal(
    dir: &Path,
    job: &str,
    tool: &str,
    kpse: &mut Kpathsea,
) -> Result<bool, retex_bib::Error> {
    let files = KpseFiles {
        dir,
        kpse: RefCell::new(kpse),
    };
    let output = if tool == "biber" {
        retex_bib::biber::run(job, &files, &retex_bib::biber::Options::default())?
    } else {
        retex_bib::bibtex::run(job, &files, &retex_bib::bibtex::Options::default())?
    };
    if let Some(bbl) = &output.bbl {
        let _ = std::fs::write(dir.join(format!("{job}.bbl")), bbl);
    }
    let _ = std::fs::write(dir.join(format!("{job}.blg")), &output.blg);
    Ok(output.status >= retex_bib::Status::Errors)
}

/// The warning for a `latexmkrc`'s program that is not installed, whose
/// work retex's own `tool` did; `words` the command.
fn missing_program(program: &str, tool: &str, words: &[String]) -> Diagnostic {
    let mut d = Diagnostic::new(
        Severity::Warning,
        format!(
            "the bibliography needs {program}, which is not installed: retex's {tool} made it instead"
        ),
    );
    d.origin = Some("latexmkrc".to_owned());
    d.notes
        .push(format!("the latexmkrc asks for `{}`", words.join(" ")));
    d.help.push(format!(
        "install {program} to make the bibliography with it"
    ));
    d
}

/// An error reported by `tool`, without location.
fn tool_error(tool: &str, message: String) -> Diagnostic {
    let mut d = Diagnostic::new(Severity::Error, message);
    d.origin = Some(tool.to_owned());
    d
}

/// Line `n` (1-based) of `file`, looked for as given, then in `dir`.
fn source_line(file: &str, dir: &Path, n: u32) -> Option<String> {
    let text = std::fs::read(file)
        .or_else(|_| std::fs::read(dir.join(file)))
        .ok()?;
    let text = String::from_utf8_lossy(&text);
    text.lines()
        .nth(n.checked_sub(1)? as usize)
        .map(str::to_owned)
}

/// The line where the text outside the entries starts that biber reports
/// at line `at` (the line of the `@` after it, or the last line): the
/// first line after the previous entry with something else than white
/// space or a `%` comment.
fn junk_start(text: &str, at: u32) -> Option<u32> {
    let c: Vec<char> = text.chars().collect();
    let mut line = 1u32;
    let mut i = 0;
    // The start of the current run of text outside the entries.
    let mut run: Option<u32> = None;
    while i < c.len() {
        match c[i] {
            '@' => {
                if let Some(start) = run.take()
                    && line == at
                {
                    return Some(start);
                }
                // The entry: up to its delimiter, then to the matching
                // close.
                i += 1;
                while i < c.len() && c[i] != '{' && c[i] != '(' {
                    if c[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
                let close = if c.get(i) == Some(&'(') { ')' } else { '}' };
                let mut depth = 0;
                while i < c.len() {
                    match c[i] {
                        '{' | '(' if c[i] == '{' || close == ')' => depth += 1,
                        '}' | ')' if c[i] == '}' || close == ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        '\n' => line += 1,
                        _ => {}
                    }
                    i += 1;
                }
            }
            '%' => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '\n' => line += 1,
            ch if !ch.is_whitespace() => {
                run.get_or_insert(line);
            }
            _ => {}
        }
        i += 1;
    }
    run
}

/// Where entry `key` begins in `files`: the file and the line.
fn find_entry(files: &[String], dir: &Path, key: &str) -> Option<(String, u32, String)> {
    for f in files {
        let Ok(text) = std::fs::read(f).or_else(|_| std::fs::read(dir.join(f))) else {
            continue;
        };
        let text = String::from_utf8_lossy(&text);
        for (i, line) in text.lines().enumerate() {
            if let Some(at) = line.find('@')
                && let Some(open) = line[at..].find(['{', '('])
                && line[at + open + 1..].trim_start().starts_with(key)
                && line[at + open + 1..]
                    .trim_start()
                    .get(key.len()..)
                    .is_some_and(|r| r.trim_start().is_empty() || r.trim_start().starts_with(','))
            {
                return Some((f.clone(), i as u32 + 1, line.to_owned()));
            }
        }
    }
    None
}

/// `msg` with TeX's quotes (`` `x' ``) as Markdown's (`` `x` ``).
fn requote(msg: &str) -> String {
    let mut out = String::new();
    let mut open = false;
    for c in msg.chars() {
        match c {
            '`' => {
                open = true;
                out.push('`');
            }
            '\'' if open => {
                open = false;
                out.push('`');
            }
            _ => out.push(c),
        }
    }
    out
}

/// The diagnostics of BibTeX's transcript `blg`. `databases` are the
/// `.bib` files (to locate entries), looked for as named or in `dir`.
/// Missing entries are left out: LaTeX reports the undefined citations.
fn bibtex_diagnostics(blg: &str, databases: &[String], dir: &Path, log: &Path) -> Vec<Diagnostic> {
    let lines: Vec<&str> = blg.lines().collect();
    let mut out: Vec<Diagnostic> = Vec::new();
    let transcript = format!("BibTeX's transcript is {}", log.display());
    let at_line = |s: &str| -> Option<(u32, String)> {
        let (n, f) = s.split_once(" of file ")?;
        Some((n.trim().parse().ok()?, f.trim().to_owned()))
    };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let next = lines.get(i + 1).copied().unwrap_or("");
        i += 1;
        if let Some(w) = line.strip_prefix("Warning--") {
            if w.starts_with("I didn't find a database entry") {
                continue;
            }
            // `empty journal in knuth84`.
            let text = match w.strip_prefix("empty ").and_then(|r| r.split_once(" in ")) {
                Some((field, key)) => format!("entry `{key}` has no {field}"),
                None => requote(w),
            };
            let mut d = Diagnostic::new(Severity::Warning, text);
            d.origin = Some("BibTeX".to_owned());
            // Often many (empty fields): shown on one line each.
            d.facts.push(("minor".to_owned(), String::new()));
            if let Some((n, f)) = next.strip_prefix("--line ").and_then(at_line) {
                d.source = source_line(&f, dir, n);
                d.file = Some(f);
                d.line = Some(n);
                i += 1;
            } else if let Some((_, key)) = w.rsplit_once(" in ")
                && let Some((f, n, src)) = find_entry(databases, dir, key.trim())
            {
                d.file = Some(f);
                d.line = Some(n);
                d.source = Some(src);
            }
            if d.source.is_some() {
                d.column = Some(0);
            }
            out.push(d);
            continue;
        }
        // `message---line N of file F`, `message---while reading file F`,
        // or the message alone with `---line N of file F` on the next line.
        let (message, place) = if let Some((m, rest)) = line.split_once("---line ") {
            (m, at_line(rest).map(|(n, f)| (Some(n), f)))
        } else if let Some((m, f)) = line.split_once("---while reading file ") {
            (m, Some((None, f.trim().to_owned())))
        } else if let Some(rest) = next.strip_prefix("---line ") {
            i += 1;
            (line, at_line(rest).map(|(n, f)| (Some(n), f)))
        } else if line.starts_with("I couldn't open") || line.starts_with("I found no") {
            (line, None)
        } else {
            continue;
        };
        // The excerpt BibTeX shows (` : ` lines).
        let mut excerpt = Vec::new();
        while let Some(l) = lines.get(i).and_then(|l| l.strip_prefix(" : ")) {
            excerpt.push(l);
            i += 1;
        }
        let mut d = Diagnostic::new(Severity::Error, requote(message));
        d.origin = Some("BibTeX".to_owned());
        // Places in the `.aux` file mean nothing to the author.
        if let Some((n, f)) = place.filter(|(_, f)| !f.ends_with(".aux")) {
            if let Some(n) = n {
                d.source = source_line(&f, dir, n);
                d.column = d.source.as_ref().map(|_| 0);
            }
            d.file = Some(f);
            d.line = n;
        }
        explain_bibtex(&mut d, &excerpt);
        d.notes.push(transcript.clone());
        out.push(d);
    }
    out
}

/// Rewrites BibTeX's own messages.
fn explain_bibtex(d: &mut Diagnostic, excerpt: &[&str]) {
    let m = d.message.clone();
    if m.starts_with("I was expecting a `,` or a `}`") {
        d.message = "expected `,` or `}` in a bibliography entry".to_owned();
        d.notes
            .push("the entry before this line may not be closed: its `}` is missing".to_owned());
        d.help
            .push("close each entry with `}`, and separate its fields with `,`".to_owned());
    } else if let Some(f) = m.strip_prefix("I couldn't open database file ") {
        d.message = format!("bibliography database `{f}` not found");
        d.help.push(
            "check the name in \\bibliography{…} (or \\addbibresource); the file goes next to \
             the document"
                .to_owned(),
        );
    } else if let Some(f) = m.strip_prefix("I couldn't open style file ") {
        d.message = format!("bibliography style `{f}` not found");
        d.help.push(
            "check the name in \\bibliographystyle{…}: plain, alpha, abbrv, unsrt are standard"
                .to_owned(),
        );
    } else if m == "Repeated entry" {
        let key = excerpt
            .first()
            .and_then(|l| l.split_once(['{', '(']))
            .map(|(_, k)| k.trim().to_owned())
            .unwrap_or_default();
        d.message = format!("bibliography entry `{key}` defined twice");
        d.notes
            .push("BibTeX keeps the first one and skips this one".to_owned());
    } else if m.starts_with("I found no \\citation commands") {
        d.severity = Severity::Warning;
        d.message = "the bibliography is empty: nothing is cited".to_owned();
        d.help
            .push("cite with \\cite{key}, or list every entry with \\nocite{*}".to_owned());
        d.file = None;
    } else if m.starts_with("I found no style file") || m.starts_with("I found no \\bibstyle") {
        d.message = "no bibliography style".to_owned();
        d.help.push(
            "add \\bibliographystyle{plain} (or another style) before \\bibliography".to_owned(),
        );
        d.file = None;
    } else if m.starts_with("I found no \\bibdata") || m.starts_with("I found no database files") {
        d.message = "no bibliography database".to_owned();
        d.help
            .push("name the .bib file with \\bibliography{refs}".to_owned());
        d.file = None;
    }
}

/// The diagnostics of biber's transcript `blg` (its `ERROR -` and
/// `WARN -` lines). `sources` are the data sources of the control file:
/// with one, biber's temporary copies of it are named after it.
fn biber_diagnostics(blg: &str, sources: &[String], dir: &Path) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in blg.lines() {
        let (severity, msg) = if let Some((_, m)) = line.split_once("> ERROR - ") {
            (Severity::Error, m)
        } else if let Some((_, m)) = line.split_once("> WARN - ") {
            (Severity::Warning, m)
        } else {
            continue;
        };
        if msg.starts_with("I didn't find a database entry") {
            continue;
        }
        // biber may write the same warning more than once (an invalid
        // ISBN, once per reading of the entry): it is shown once.
        if !seen.insert((severity == Severity::Error, msg)) {
            continue;
        }
        let mut d = match msg.strip_prefix("BibTeX subsystem: ") {
            Some(rest) => bib_syntax(severity, rest, sources, dir),
            None => {
                let mut d = Diagnostic::new(severity, msg);
                // `Entry k does not parse correctly`: at the entry.
                let unparsed = msg
                    .strip_prefix("Entry ")
                    .and_then(|r| r.strip_suffix(" does not parse correctly"));
                if let Some(key) = unparsed {
                    d.message = format!("entry `{key}` is left out: it does not parse");
                }
                // Other messages about one entry (`... in entry 'k' ...`,
                // the data model's `Entry 'k' (refs.bib): ...`): at the
                // entry too.
                if let Some(key) = unparsed.or_else(|| quoted_entry(msg))
                    && let Some((f, n, src)) = find_entry(sources, dir, key)
                {
                    // An invalid ISBN that retex's hint about the field
                    // explains, at the field, with a fix.
                    if let Some(isbn) = invalid_isbn(msg)
                        && hints_shown()
                        && Path::new(&f).is_relative()
                        && retex_lsp::bibhints::isbn_problem(isbn).is_some()
                    {
                        continue;
                    }
                    d.file = Some(f);
                    d.line = Some(n);
                    d.source = Some(src);
                    d.column = Some(0);
                }
                d
            }
        };
        d.origin = Some("biber".to_owned());
        out.push(d);
    }
    out
}

/// The key of the entry that a message of biber names, as `in entry
/// 'key'` or `Entry 'key'`.
fn quoted_entry(msg: &str) -> Option<&str> {
    let (_, rest) = msg
        .split_once("in entry '")
        .or_else(|| msg.split_once("Entry '"))?;
    let key = rest.split_once('\'')?.0;
    (!key.is_empty() && !key.contains(char::is_whitespace)).then_some(key)
}

/// The value of biber's `ISBN '...' in entry 'k' is invalid`.
fn invalid_isbn(msg: &str) -> Option<&str> {
    let rest = msg.strip_prefix("ISBN '")?;
    let (isbn, tail) = rest.split_once("' in entry '")?;
    tail.contains("' is invalid").then_some(isbn)
}

/// Whether the build shows the hints about the source (`RETEX_HINTS=0`
/// turns them off).
fn hints_shown() -> bool {
    std::env::var("RETEX_HINTS").as_deref() != Ok("0")
}

/// biber's report of a syntax error in a data source, `<temporary copy>,
/// line N, <what>` (the copy is biber's UTF-8 one: `/tmp/biber_tmp_…`),
/// at its place in the `.bib` file, in words.
fn bib_syntax(severity: Severity, rest: &str, sources: &[String], dir: &Path) -> Diagnostic {
    let mut parts = rest.splitn(3, ", ");
    let (_, line, what) = (parts.next(), parts.next(), parts.next());
    let line: Option<u32> = line
        .and_then(|l| l.strip_prefix("line "))
        .and_then(|n| n.parse().ok());
    let what = what.unwrap_or(rest);
    // `found "@article", expected end of entry ("}" or ")") (skipping to
    // next "@")`.
    let found = what
        .split_once("found \"")
        .and_then(|(_, r)| r.split_once('"'))
        .map(|(f, _)| f.to_owned());
    let skipping = what.contains("(skipping to next \"@\")");
    let mut d = if let Some(name) = what
        .strip_prefix("warning: undefined macro \"")
        .and_then(|r| r.strip_suffix('"'))
    {
        let mut d = Diagnostic::new(severity, format!("undefined @string `{name}`"));
        d.help.push(format!(
            "define it with @string{{{name} = {{…}}}} before it is used, or put the value in braces"
        ));
        d
    } else if let Some(f) = found
        .as_deref()
        .filter(|_| what.contains("expected end of entry"))
    {
        let mut d = Diagnostic::new(severity, format!("entry not closed before `{f}`"));
        d.help.push(
            "close the entry before this line with `}`, or add what its last field misses \
             (a closing brace or quote, a comma between fields)"
                .to_owned(),
        );
        d
    } else if let Some(n) = what
        .strip_prefix("warning: ")
        .and_then(|r| r.strip_suffix(" characters of junk seen at toplevel"))
    {
        let mut d = Diagnostic::new(
            severity,
            format!("text outside the entries ({n} characters)"),
        );
        d.notes.push(
            "biber reads only entries (`@type{key, …}`) and skips what is between them".to_owned(),
        );
        d.help.push(
            "remove the text, put it in a field of an entry, or make it a comment line \
             starting with %"
                .to_owned(),
        );
        // biber names the line of the next `@`: the text starts before.
        if let ([file], Some(n)) = (sources, line)
            && let Ok(data) = std::fs::read(file).or_else(|_| std::fs::read(dir.join(file)))
            && let Some(start) = junk_start(&String::from_utf8_lossy(&data), n)
        {
            d.file = Some(file.clone());
            d.line = Some(start);
            d.source = source_line(file, dir, start);
            d.column = d
                .source
                .as_deref()
                .map(|l| l.chars().take_while(|c| c.is_whitespace()).count() + 1);
            // A character that shows as nothing (a zero-width joiner
            // pasted with a title).
            let invisible = |c: char| matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}');
            if let Some(src) = &d.source {
                let shown: Vec<char> = src.chars().filter(|c| !c.is_whitespace()).collect();
                if !shown.is_empty() && shown.iter().all(|&c| invisible(c)) {
                    let codes: Vec<String> = shown
                        .iter()
                        .map(|c| format!("U+{:04X}", u32::from(*c)))
                        .collect();
                    d.message = format!(
                        "an invisible character ({}) outside the entries",
                        codes.join(", ")
                    );
                }
            }
            return d;
        }
        d
    } else {
        let text = what
            .trim_start_matches("syntax error: ")
            .trim_end_matches(" (skipping to next \"@\")");
        Diagnostic::new(severity, format!("syntax error in the .bib file: {text}"))
    };
    if severity == Severity::Error {
        d.notes.push(
            "biber stops at a syntax error: the bibliography is empty until it is fixed".to_owned(),
        );
    } else if skipping {
        d.notes.push(
            "biber skipped from here to the next `@`: the entry it was reading is left out"
                .to_owned(),
        );
    }
    // Which source: the only one (with several, biber's copy does not say).
    if let ([file], Some(n)) = (sources, line) {
        d.file = Some(file.clone());
        d.line = Some(n);
        d.source = source_line(file, dir, n);
        let mark = found
            .as_deref()
            .or_else(|| what.split('"').nth(1))
            .filter(|m| !m.is_empty());
        if let Some(src) = &d.source {
            // The text found, or the start of the line.
            d.column = Some(
                mark.and_then(|m| src.find(m))
                    .map_or(0, |i| src[..i].chars().count() + 1),
            );
        }
    }
    d
}

/// Runs BibTeX if its inputs changed.
fn update_bibtex(
    dir: &Path,
    job: &str,
    kpse: &mut Kpathsea,
    units: &[String],
    command: Option<&str>,
) -> Outcome {
    let aux = dir.join(format!("{job}.aux"));
    let mut bib = AuxBib::default();
    let skip: Vec<PathBuf> = units.iter().map(|u| dir.join(format!("{u}.aux"))).collect();
    read_aux_but(&aux, &mut bib, &mut Vec::new(), &skip);
    if bib.databases.is_empty() {
        return Outcome::default();
    }
    // Hash the aux lines and the content of every database and the style.
    let mut contents: Vec<Vec<u8>> = vec![bib.lines.join("\n").into_bytes()];
    let mut missing = false;
    for name in &bib.databases {
        // BibTeX opens `<name>.bib` (`refs.bbl` is `refs.bbl.bib`).
        let file = match name.strip_suffix(".bib") {
            Some(_) => name.clone(),
            None => format!("{name}.bib"),
        };
        match read_input(dir, &file, FileFormat::Bib, kpse) {
            Some(data) => contents.push(data),
            None => missing = true,
        }
    }
    if let Some(style) = &bib.style {
        let bst = read_input(dir, style, FileFormat::Bst, kpse).unwrap_or_default();
        // biblatex's own style (`backend=bibtex`) is not about titles.
        if !bst.is_empty() && style != "biblatex" {
            crate::explain::set_bst_title_case(retex_lsp::bibhints::bst_title_case(
                &String::from_utf8_lossy(&bst),
            ));
        }
        contents.push(bst);
    }
    if missing && keep_bbl(dir, job) {
        return Outcome::default();
    }
    let mut out = run_if_changed(dir, job, &contents, "bibtex", kpse, command);
    let log = dir.join(format!("{job}.blg"));
    if let Ok(blg) = std::fs::read(&log) {
        let files: Vec<String> = bib
            .databases
            .iter()
            .map(|d| {
                if d.ends_with(".bib") {
                    d.clone()
                } else {
                    format!("{d}.bib")
                }
            })
            .collect();
        out.diagnostics.extend(bibtex_diagnostics(
            &String::from_utf8_lossy(&blg),
            &files,
            dir,
            &log,
        ));
    }
    out
}

/// The contents of the database or style `name`, looked up in `dir` and
/// then along the search path.
fn read_input(dir: &Path, name: &str, fmt: FileFormat, kpse: &mut Kpathsea) -> Option<Vec<u8>> {
    let local = dir.join(name);
    kpse.find_file(&local.to_string_lossy(), fmt)
        .or_else(|| kpse.find_file(name, fmt))
        .and_then(|p| std::fs::read(p).ok())
}

/// Whether to keep the `.bbl` file of a bibliography whose database is
/// missing: when there is one. arXiv papers ship the `.bbl` file without
/// the databases it was made from, and running the tool would replace the bibliography by an
/// empty one.
fn keep_bbl(dir: &Path, job: &str) -> bool {
    dir.join(format!("{job}.bbl")).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_between_entries() {
        let bib = "% a comment\n@book{a, title={T {x}}}\n\nACL Anthology\nfooter\n\n@book{b,\n  title={U}}\nstray\n";
        // biber names the line of the next `@` (7), or the last line.
        assert_eq!(junk_start(bib, 7), Some(4));
        assert_eq!(junk_start(bib, 9), Some(9));
        assert_eq!(junk_start("@book{a, title={T}}\n", 1), None);
    }

    #[test]
    fn bcf_file_datasources() {
        let bcf = br#"<bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
    <bcf:datasource type="file" datatype="bibtex" glob="false">more.bib</bcf:datasource>
    <bcf:datasource type="url">http://x/y.bib</bcf:datasource>
  </bcf:bibdata>"#;
        assert_eq!(bcf_datasources(bcf), ["refs.bib", "more.bib"]);
    }

    #[test]
    fn aux_lines_follow_input() {
        let dir = std::env::temp_dir().join(format!("retex-bibaux-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.aux"),
            "\\relax\n\\citation{x,y}\n\\@input{b.aux}\n\\bibstyle{plain}\n\\bibdata{refs, more}\n",
        )
        .unwrap();
        std::fs::write(dir.join("b.aux"), "\\citation{z}\n\\bibcite{x}{1}\n").unwrap();
        let mut bib = AuxBib::default();
        read_aux(&dir.join("a.aux"), &mut bib, &mut Vec::new());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            bib.lines,
            [
                "citation:x,y",
                "citation:z",
                "bibstyle:plain",
                "bibdata:refs, more"
            ]
        );
        assert_eq!(bib.databases, ["refs", "more"]);
        assert_eq!(bib.style.as_deref(), Some("plain"));
    }

    #[test]
    fn bibtex_transcript() {
        let dir = std::env::temp_dir().join(format!("retex-blg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("refs.bib"),
            "@book{a, title={T}\n@article{b, title={Y}}\n@article{a, title={Z}}\n\
             @article{c, title={B}}\n",
        )
        .unwrap();
        let blg = "This is BibTeX, Version 0.99d\n\
            I couldn't open database file nothere.bib\n\
            ---line 6 of file a.aux\n : \\bibdata{refs,nothere\n :                      }\n\
            I'm skipping whatever remains of this command\n\
            Database file #1: refs.bib\n\
            I was expecting a `,' or a `}'---line 2 of file refs.bib\n : \n \
            : @article{b, title={Y}}\n(Error may have been on previous line)\n\
            Repeated entry---line 3 of file refs.bib\n : @article{a\n :           , title={Z}}\n\
            Warning--I didn't find a database entry for \"nokey\"\n\
            Warning--empty journal in c\n\
            (There were 3 error messages)\n";
        let ds = bibtex_diagnostics(blg, &["refs.bib".to_owned()], &dir, Path::new("x.blg"));
        let _ = std::fs::remove_dir_all(&dir);
        let shown: Vec<(Severity, &str, Option<u32>)> = ds
            .iter()
            .map(|d| (d.severity, d.message.as_str(), d.line))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    Severity::Error,
                    "bibliography database `nothere.bib` not found",
                    None
                ),
                (
                    Severity::Error,
                    "expected `,` or `}` in a bibliography entry",
                    Some(2)
                ),
                (
                    Severity::Error,
                    "bibliography entry `a` defined twice",
                    Some(3)
                ),
                (Severity::Warning, "entry `c` has no journal", Some(4)),
            ]
        );
        assert_eq!(ds[1].source.as_deref(), Some("@article{b, title={Y}}"));
    }

    #[test]
    fn biber_transcript() {
        let dir = std::env::temp_dir().join(format!("retex-biberblg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("refs.bib"),
            "@book{a, title={X}\n  @article{b, title={Y}}\n",
        )
        .unwrap();
        let blg = "[207] Utils.pm:468> ERROR - BibTeX subsystem: \
            /tmp/biber_tmp_uX4X/8fe4c98_3909149.utf8, line 2, syntax error: found \"@article\", \
            expected end of entry (\"}\" or \")\") (skipping to next \"@\")\n\
            [208] Biber.pm:132> WARN - Duplicate entry key: 'k' in file 'refs.bib', skipping ...\n\
            [208] Biber.pm:134> INFO - WARNINGS: 1\n";
        let ds = biber_diagnostics(blg, &["refs.bib".to_owned()], &dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(ds.len(), 2);
        assert_eq!(ds[0].message, "entry not closed before `@article`");
        assert_eq!(ds[0].file.as_deref(), Some("refs.bib"));
        assert_eq!(ds[0].line, Some(2));
        // The `@` marked.
        assert_eq!(ds[0].column, Some(3));
        assert_eq!(ds[1].severity, Severity::Warning);
    }

    #[test]
    fn biber_isbn_warnings() {
        let dir = std::env::temp_dir().join(format!("retex-biberisbn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("refs.bib"),
            "@book{two,\n  isbn = {978-3-319-11972-4 978-3-319-11973-1}}\n\
             @book{range,\n  isbn = {979-0-2600-0043-8}}\n",
        )
        .unwrap();
        let warn = |m: &str| format!("[1] Biber.pm:1> WARN - {m}\n");
        let two = "ISBN '978-3-319-11972-4 978-3-319-11973-1' in entry 'two' is invalid - run \
                   biber with '--validate_datamodel' for details.";
        let other = "ISBN '979-0-2600-0043-8' in entry 'other' is invalid - run biber with \
                     '--validate_datamodel' for details.";
        let model = "Datamodel: Entry 'range' (refs.bib): Invalid field 'x' for entrytype 'book'";
        let blg = [two, two, other, other, model]
            .iter()
            .map(|m| warn(m))
            .collect::<String>();
        let ds = biber_diagnostics(&blg, &["refs.bib".to_owned()], &dir);
        let _ = std::fs::remove_dir_all(&dir);
        // The ISBNs of `two`: retex's hint says it at the field; the
        // entry that is not in the file: once; the data model's: at the
        // entry.
        let got: Vec<(&str, Option<u32>)> =
            ds.iter().map(|d| (d.message.as_str(), d.line)).collect();
        assert_eq!(got, [(other, None), (model, Some(3))]);
        assert_eq!(quoted_entry(two), Some("two"));
        assert_eq!(
            invalid_isbn(two),
            Some("978-3-319-11972-4 978-3-319-11973-1")
        );
    }

    /// Found by fuzzing: an `.aux` file inputting itself many times.
    #[test]
    fn aux_inputting_itself() {
        let dir = std::env::temp_dir().join(format!("retex-bibaux2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.aux"),
            format!("\\citation{{x}}\n{}", "\\@input{a.aux}\n".repeat(15)),
        )
        .unwrap();
        let mut bib = AuxBib::default();
        read_aux(&dir.join("a.aux"), &mut bib, &mut Vec::new());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(bib.lines, ["citation:x"]);
    }
}
