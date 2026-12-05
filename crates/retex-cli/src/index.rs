//! Running makeindex from the pass driver.
//!
//! After a pass that wrote index entries (`<job>.idx`, from makeidx's
//! `\makeindex`), makeindex makes `<job>.ind` when the entries changed, as
//! one would run it by hand between two lualatex runs. A hash of the
//! entries is kept next to the `.ind` file (`<job>.retex-idx`), so an
//! unchanged index does not rerun it.
//!
//! makeindex runs in process (retex-index), reading its style through
//! kpathsea; `RETEX_MAKEINDEX=external` runs the installed program
//! instead. [`command_hook`] also runs in process the makeindex commands
//! documents start through the shell escape (imakeidx).
//!
//! Its messages (the `.ilg` transcript: entries it rejected, unmatched
//! ranges) become diagnostics, read again while the entries stay the same.
//!
//! The entries of documentation made with the doc package (`.dtx`
//! files, l3doc) use doc's characters (`=` for the sort key, `!` as the
//! quote, `>` for levels): makeindex runs with doc's style, `gind.ist`, as
//! the documentation of those packages says to run it, and makes the
//! change history (`<job>.glo`, from `\RecordChanges`) into `<job>.gls`
//! with `gglo.ist` (transcript `<job>.glg`, hash `<job>.retex-glo`).
//!
//! nomencl's list of symbols (`<job>.nlo`) is made into `<job>.nls`
//! with its style, `nomencl.ist`, as nomencl's manual says to run
//! makeindex. The index package's further indexes (`\newindex`) are made
//! with the extensions the document gave them.
//!
//! The glossaries of the glossaries package are made as makeglossaries
//! makes them ([`update_glossaries`]): the package lists them in the
//! `.aux` file (`\@newglossary{name}{log}{out}{in}`), with its style
//! (`\@istfilename`) and order (`\@glsorder`), and makeindex runs on
//! each. A xindy style (`.xdy`) runs the installed xindy; entries for
//! bib2gls (glossaries-extra's `record`) get a warning. The glossaries take
//! precedence over doc's change history, which uses the same `.glo`.
//!
//! An `.ind` file newer than the `.idx` file was made during the pass
//! itself: imakeidx runs makeindex through the shell escape, with the
//! options the document gave, and retex leaves its result alone.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;

use retex_engine::diag::{Diagnostic, Severity};
use retex_kpath::{FileFormat, Kpathsea};

/// The outcome of [`update`].
#[derive(Default)]
pub struct Outcome {
    /// makeindex ran and wrote the `.ind` file at this path.
    pub ran: Option<PathBuf>,
    /// Its errors and warnings, from this run or from the last one if
    /// the entries did not change.
    pub diagnostics: Vec<Diagnostic>,
}

/// FNV-1a.
fn hash(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn modified(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Runs makeindex for job `job` in `dir` if its entries changed.
pub fn update(dir: &Path, job: &str, style: Option<&str>) -> Outcome {
    let mut run = Run::new(job, ["idx", "ind", "ilg", "retex-idx"], Kind::Index);
    run.style = style.map(str::to_owned);
    update_file(dir, &run)
}

/// Makes the index with xindex (`xindex.sty` loaded): `<job>.idx` into
/// `<job>.ind`, as `xindex <job>` makes it, if the entries changed.
pub fn update_xindex(dir: &Path, job: &str) -> Outcome {
    let mut run = Run::new(job, ["idx", "ind", "ilg", "retex-idx"], Kind::Index);
    run.program = Program::Xindex;
    update_file(dir, &run)
}

/// Makes the index with the command imakeidx or a `latexmkrc` asks for
/// (`words`, such as `texindy y.idx`), the installed program, if the
/// entries changed. When the program is not installed, makeindex makes
/// the index, with a warning: `origin` names who asked, `asked` how.
pub fn update_command(
    dir: &Path,
    job: &str,
    words: &[String],
    origin: &str,
    asked: &str,
) -> Outcome {
    let Some((program, args)) = words.split_first() else {
        return update(dir, job, None);
    };
    // A program found missing is not tried again in this build's passes.
    static MISSING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let known_missing = MISSING.lock().is_ok_and(|m| m.contains(program));
    let out = if known_missing {
        Outcome::default()
    } else {
        let mut run = Run::new(job, ["idx", "ind", "ilg", "retex-idx"], Kind::Index);
        run.program = Program::Command {
            program: program.clone(),
            args: args.to_vec(),
        };
        update_file(dir, &run)
    };
    let missing = format!("cannot run {program}");
    let now_missing = out.ran.is_none()
        && out
            .diagnostics
            .iter()
            .any(|d| d.message.starts_with(&missing));
    if now_missing && let Ok(mut m) = MISSING.lock() {
        m.push(program.clone());
    }
    if known_missing || now_missing {
        let mut fallback = update(dir, job, None);
        let mut d = Diagnostic::new(
            Severity::Warning,
            format!("the index needs {program}, which is not installed: makeindex made it instead"),
        );
        d.origin = Some(origin.to_owned());
        d.notes.push(format!("{asked} `{}`", words.join(" ")));
        d.notes.push(format!(
            "the entries are sorted and grouped by makeindex's rules, not {program}'s"
        ));
        if matches!(program.as_str(), "texindy" | "xindy") {
            d.help.push(format!(
                "install {program} (TeX Live's xindy package) to make the index with it"
            ));
        } else {
            d.help
                .push(format!("install {program} to make the index with it"));
        }
        fallback.diagnostics.push(d);
        return fallback;
    }
    out
}

/// Runs xindex's script (`xindex.lua`, found through kpathsea) with
/// retex's own Lua, `retex --luaonly`, in `dir`.
fn run_xindex(dir: &Path, args: &[String]) -> Result<(i32, String), String> {
    let mut kopts = retex_kpath::Options::lualatex();
    kopts.cache_dir = Some(crate::cache_dir().join("kpse"));
    let script = Kpathsea::new(kopts)
        .ok()
        .and_then(|mut k| {
            crate::texlive::install_hook(&mut k);
            k.find_file("xindex.lua", FileFormat::Lua)
        })
        .ok_or("cannot run xindex: xindex.lua not found")?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot run xindex: {e}"))?;
    let o = Command::new(exe)
        .arg("--luaonly")
        .arg(&script)
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("cannot run xindex: {e}"))?;
    Ok((
        o.status.code().unwrap_or(1),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    ))
}

/// Makes doc's change history, `<job>.glo` into `<job>.gls`, if it
/// changed.
pub fn update_changes(dir: &Path, job: &str) -> Outcome {
    let mut run = Run::new(job, ["glo", "gls", "glg", "retex-glo"], Kind::Named);
    run.style = Some("gglo.ist".to_owned());
    update_file(dir, &run)
}

/// Makes nomencl's list of symbols, `<job>.nlo` into `<job>.nls` with
/// `style` (nomencl's `nomencl.ist`, nomentbl's `nomentbl.ist`, whose
/// entries are the rows of a table), if it changed (transcript
/// `<job>.nlg`).
pub fn update_nomenclature(dir: &Path, job: &str, style: &str) -> Outcome {
    let mut run = Run::new(job, ["nlo", "nls", "nlg", "retex-nlo"], Kind::Named);
    run.style = Some(style.to_owned());
    update_file(dir, &run)
}

/// Whether the index entries of `<job>.idx` are doc's (`=` before the
/// shown text, `>` between levels), which `gind.ist` reads. Entries that
/// have neither and use makeindex's own `@` (as tcolorbox's
/// documentation library writes them in keytheorems' manual) are not.
pub fn doc_entries(dir: &Path, job: &str) -> bool {
    let Ok(data) = std::fs::read(dir.join(format!("{job}.idx"))) else {
        return true;
    };
    let text = String::from_utf8_lossy(&data);
    let entries: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("\\indexentry{"))
        .collect();
    entries.iter().any(|e| e.contains('=') || e.contains('>'))
        || !entries.iter().any(|e| e.contains('@'))
}

/// Makes an index of the index package (`\newindex{tag}{in}{out}{title}`),
/// `<job>.<in>` into `<job>.<out>`, if it changed. Its transcript is
/// `<job>-<in>.ilg`, apart from the main index's `<job>.ilg`.
pub fn update_named_index(dir: &Path, job: &str, input: &str, output: &str) -> Outcome {
    let mut run = Run::new(job, [input, output, "", ""], Kind::Named);
    run.files[2] = format!("{job}-{input}.ilg");
    run.files[3] = format!("{job}.retex-{input}");
    update_file(dir, &run)
}

/// What a run makes.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// `.idx` into `.ind` (transcript `.ilg`).
    Index,
    /// An input with its own output and transcript (`-o`, `-t`): doc's
    /// change history, nomencl's list, an index of the index package.
    Named,
    /// A glossary of the glossaries package.
    Glossary,
}

/// The sorting program of a run.
#[derive(Clone, PartialEq)]
enum Program {
    Makeindex,
    /// xindy with a language and a codepage (only the installed program).
    Xindy {
        language: String,
        codepage: String,
    },
    /// xindex (`xindex.sty`), its Lua script run by retex's own Lua
    /// (`--luaonly`), or the installed program with
    /// `RETEX_MAKEINDEX=external`.
    Xindex,
    /// The command a package asks for (imakeidx's `texindy y.idx`): the
    /// installed program, with the package's arguments.
    Command {
        program: String,
        args: Vec<String>,
    },
}

/// One run of the index processor on a file of entries.
struct Run {
    kind: Kind,
    program: Program,
    /// The input, the output, the transcript and the hash file.
    files: [String; 4],
    /// The style file (`-s` of makeindex; the module given to `-M` of
    /// xindy without its `.xdy`).
    style: Option<String>,
    /// Letter order (`-l` of makeindex, `-M ord/letorder` of xindy).
    letter: bool,
    /// The glossary's name, for messages.
    name: String,
}

impl Run {
    fn new(job: &str, exts: [&str; 4], kind: Kind) -> Run {
        Run {
            kind,
            program: Program::Makeindex,
            files: exts.map(|e| format!("{job}.{e}")),
            style: None,
            letter: false,
            name: String::new(),
        }
    }

    fn program_name(&self) -> &str {
        match &self.program {
            Program::Makeindex => "makeindex",
            Program::Xindy { .. } => "xindy",
            Program::Xindex => "xindex",
            Program::Command { program, .. } => program,
        }
    }

    /// The command line, without the program.
    fn args(&self) -> Vec<String> {
        let [input, output, log, _] = &self.files;
        let mut args: Vec<String> = Vec::new();
        match &self.program {
            // `xindex job`, as its documentation runs it.
            Program::Xindex => {
                return vec![input.strip_suffix(".idx").unwrap_or(input).to_owned()];
            }
            Program::Command { args, .. } => return args.clone(),
            Program::Makeindex => {
                args.push("-q".into());
                if self.letter {
                    args.push("-l".into());
                }
                if let Some(s) = &self.style {
                    args.extend(["-s".into(), s.clone()]);
                }
                if self.kind == Kind::Index {
                    args.push(input.clone());
                    return args;
                }
            }
            Program::Xindy { language, codepage } => {
                if self.letter {
                    args.extend(["-M".into(), "ord/letorder".into()]);
                }
                args.extend([
                    "-L".into(),
                    language.clone(),
                    "-C".into(),
                    codepage.clone(),
                    "-I".into(),
                    "xindy".into(),
                ]);
                if let Some(s) = &self.style {
                    args.extend(["-M".into(), s.clone()]);
                }
            }
        }
        args.extend(["-t".into(), log.clone(), "-o".into(), output.clone()]);
        args.push(input.clone());
        args
    }
}

fn update_file(dir: &Path, run: &Run) -> Outcome {
    let [f_in, f_out, f_log, f_state] = &run.files;
    let idx = dir.join(f_in);
    let Ok(entries) = std::fs::read(&idx) else {
        return Outcome::default();
    };
    let ind = dir.join(f_out);
    if let (Some(i), Some(o)) = (modified(&idx), modified(&ind))
        && o > i
    {
        return Outcome::default();
    }
    let ilg = dir.join(f_log);
    let what = if run.kind == Kind::Glossary {
        "glossary"
    } else {
        "index"
    };
    let transcript = |out: &mut Outcome| {
        if run.program != Program::Makeindex {
            return;
        }
        if let Ok(t) = std::fs::read(&ilg) {
            out.diagnostics = diagnostics(&String::from_utf8_lossy(&t), &entries, &ilg, what);
        }
    };
    // A style of the document's own (the glossaries package writes one
    // at each pass) counts with the entries.
    let local_style = run.style.as_ref().map_or(0, |s| {
        let file = match run.program {
            Program::Xindy { .. } => format!("{s}.xdy"),
            _ => s.clone(),
        };
        std::fs::read(dir.join(file)).map_or(0, |d| hash(&d))
    });
    let key = format!(
        "{:016x}{:016x} {} {} {}",
        hash(&entries),
        local_style,
        run.program_name(),
        run.args().join(" "),
        env!("CARGO_PKG_VERSION")
    );
    let state = dir.join(f_state);
    if ind.is_file() && std::fs::read_to_string(&state).is_ok_and(|s| s.trim() == key) {
        let mut out = Outcome::default();
        transcript(&mut out);
        if run.kind == Kind::Glossary && entries.is_empty() {
            out.diagnostics.push(empty_glossary(run, &idx));
        }
        return out;
    }
    // A glossary without entries: makeglossaries leaves out the program
    // and writes `\null`, so that the glossary is printed empty, without
    // a heading.
    if run.kind == Kind::Glossary && entries.is_empty() {
        let mut out = Outcome::default();
        match std::fs::write(&ind, "\\null\n") {
            Ok(()) => {
                let _ = std::fs::write(&state, format!("{key}\n"));
                out.ran = Some(ind);
            }
            Err(e) => out
                .diagnostics
                .push(error(format!("{f_out}: {e}"), "makeindex")),
        }
        out.diagnostics.push(empty_glossary(run, &idx));
        return out;
    }
    let program = run.program_name();
    crate::progress::note(&format!("running {program}"));
    if crate::report::name_tools() {
        let _hold = crate::progress::hold(false);
        eprintln!("retex: running {program} {f_in}");
    }
    let args = run.args();
    let exec = || {
        match &run.program {
        Program::Xindy { .. } => run_external(dir, "xindy", &args).map_err(|e| {
            format!("{e} (retex has no xindy of its own; makeindex sorts the glossaries without the package option `xindy`)")
        }),
        Program::Makeindex if external() => run_external(dir, "makeindex", &args),
        Program::Makeindex => run_internal(dir, &args).map(|(code, _)| (code, String::new())),
        Program::Xindex if external() => run_external(dir, "xindex", &args),
        Program::Xindex => run_xindex(dir, &args),
        // makeindex itself, with the options a `latexmkrc` gives: retex's own.
        Program::Command { program, .. } if program == "makeindex" && !external() => {
            run_internal(dir, &args).map(|(code, _)| (code, String::new()))
        }
        Program::Command { program, .. } => run_external(dir, program, &args),
    }
    };
    let mut result = exec();
    // A location of a glossary entry with several formats (a `format=`
    // key on one use of the entry, the default on another): makeglossaries
    // rewrites the entries so that the location has one format, and runs
    // makeindex again.
    if run.kind == Kind::Glossary
        && run.program == Program::Makeindex
        && matches!(result, Ok((0, _)))
        && std::fs::read(&ilg).is_ok_and(|t| {
            String::from_utf8_lossy(&t).contains("multiple encaps for the same page")
        })
        && let Some(fixed) = merge_encaps(&String::from_utf8_lossy(&entries))
        && std::fs::write(&idx, fixed).is_ok()
    {
        result = exec();
    }
    match result {
        Ok((code, stderr)) => {
            let mut out = Outcome::default();
            let failure = if code == 0 {
                let _ = std::fs::write(&state, format!("{key}\n"));
                out.ran = Some(ind);
                None
            } else {
                let _ = std::fs::remove_file(&state);
                let msg = stderr.trim().to_owned();
                Some(error(
                    if msg.is_empty() {
                        format!("{program} failed (exit status {code})")
                    } else {
                        msg
                    },
                    program,
                ))
            };
            transcript(&mut out);
            out.diagnostics.extend(failure);
            out
        }
        Err(e) => Outcome {
            ran: None,
            diagnostics: vec![error(e, program)],
        },
    }
}

/// The glossary entries `entries` with one format for each location,
/// as makeglossaries rewrites them when makeindex reports several: in
/// each group of lines with the same entry, counter and location, a
/// later line with another format than the group's is dropped; unless
/// its format is the default (`\glsnumberformat`), it becomes the
/// group's format, also on the group's earlier lines. `None` if nothing
/// changes.
fn merge_encaps(entries: &str) -> Option<String> {
    /// The entry, counter and location of a line.
    type Group<'a> = (&'a str, &'a str, &'a str);
    /// The group of a line, its format, and where the format starts.
    fn split(line: &str) -> Option<(Group<'_>, &str, usize)> {
        let arg = line.strip_prefix("\\glossaryentry{")?;
        let (arg, location) = arg.rsplit_once("}{")?;
        let location = location.strip_suffix('}')?;
        // The last `|` that the quote character `"` does not quote.
        let bar = arg
            .char_indices()
            .filter(|&(i, c)| c == '|' && !arg[..i].ends_with('"'))
            .map(|(i, _)| i)
            .next_back()?;
        let (entry, encap) = (&arg[..bar], &arg[bar + 1..]);
        // Ranges are left alone.
        if encap.starts_with(['(', ')']) {
            return None;
        }
        let start = encap.rfind("\"\\").map_or(0, |i| i + 2);
        let (counter, format) = encap.split_at(start);
        let at = "\\glossaryentry{".len() + bar + 1 + start;
        Some(((entry, counter, location), format, at))
    }
    let lines: Vec<&str> = entries.lines().collect();
    // The new format of each line, `None` for a dropped line.
    let mut formats: Vec<Option<String>> = Vec::with_capacity(lines.len());
    // Each group's format and lines.
    let mut groups: Vec<(Group, String, Vec<usize>)> = Vec::new();
    let mut changed = false;
    for (n, line) in lines.iter().enumerate() {
        let Some((group, format, _)) = split(line) else {
            formats.push(None);
            continue;
        };
        formats.push(Some(format.to_owned()));
        let Some((_, current, members)) = groups.iter_mut().find(|(g, _, _)| *g == group) else {
            groups.push((group, format.to_owned(), vec![n]));
            continue;
        };
        if current == format {
            members.push(n);
            continue;
        }
        changed = true;
        formats[n] = Some(String::new());
        if format != "glsnumberformat" {
            *current = format.to_owned();
            for &m in members.iter() {
                formats[m] = Some(format.to_owned());
            }
        }
    }
    if !changed {
        return None;
    }
    let mut out = String::with_capacity(entries.len());
    for (line, format) in lines.iter().zip(formats) {
        match format {
            // A dropped line.
            Some(f) if f.is_empty() => continue,
            Some(f) => match split(line) {
                Some((_, old, at)) => {
                    out.push_str(&line[..at]);
                    out.push_str(&f);
                    out.push_str(&line[at + old.len()..]);
                }
                None => out.push_str(line),
            },
            None => out.push_str(line),
        }
        out.push('\n');
    }
    Some(out)
}

/// The warning for a glossary that has no entries.
fn empty_glossary(run: &Run, input: &Path) -> Diagnostic {
    let mut d = Diagnostic::new(
        Severity::Warning,
        format!("glossary `{}` has no entries", run.name),
    );
    d.origin = Some("makeglossaries".to_owned());
    d.notes.push(format!("{} is empty", input.display()));
    if run.name == "main" {
        d.notes
            .push("the package option `nomain` leaves out the main glossary".to_owned());
    }
    d
}

/// What the glossaries package writes to the `.aux` file for
/// makeglossaries.
#[derive(Default, Debug, PartialEq)]
struct Glossaries {
    /// Name, transcript, output and input extension of each glossary
    /// (`\@newglossary`).
    glossaries: Vec<[String; 4]>,
    /// `\@istfilename`: a makeindex style, or a xindy one (`.xdy`).
    style: Option<String>,
    /// `\@glsorder{letter}`.
    letter: bool,
    /// `\@xdylanguage` and `\@gls@codepage`, by glossary.
    languages: Vec<(String, String)>,
    codepages: Vec<(String, String)>,
    /// Entries for bib2gls (glossaries-extra's option `record`).
    bib2gls: bool,
}

/// The `{…}` arguments at the start of `s`, balanced.
fn arguments(mut s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    while let Some(rest) = s.strip_prefix('{') {
        let mut depth = 1;
        let Some(end) = rest.char_indices().find_map(|(i, c)| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(i)
        }) else {
            break;
        };
        out.push(&rest[..end]);
        s = &rest[end + 1..];
    }
    out
}

fn parse_aux(aux: &str) -> Glossaries {
    let mut g = Glossaries::default();
    for line in aux.lines() {
        let Some((cmd, rest)) = line
            .strip_prefix('\\')
            .and_then(|l| l.find('{').map(|i| (&l[..i], &l[i..])))
        else {
            continue;
        };
        let args = arguments(rest);
        match (cmd, args.as_slice()) {
            ("@newglossary", [n, l, o, i]) => {
                if !g.glossaries.iter().any(|x| x[0] == *n) {
                    g.glossaries.push([n, l, o, i].map(|s| (*s).to_owned()));
                }
            }
            ("@istfilename", [f]) => g.style = Some((*f).to_owned()),
            ("@glsorder", [o]) => g.letter = *o == "letter",
            ("@xdylanguage", [n, l]) => g.languages.push(((*n).into(), (*l).into())),
            ("@gls@codepage", [n, c]) => g.codepages.push(((*n).into(), (*c).into())),
            ("glsxtr@record" | "glsxtr@resource", _) => g.bib2gls = true,
            _ => {}
        }
    }
    g
}

/// The xindy codepage for a language and the codepage the document gave.
fn xindy_codepage(language: &str, codepage: &str) -> String {
    match (language, codepage) {
        // German sorts by DIN 5007.
        ("german", "utf8") => "din5007-utf8".to_owned(),
        _ => codepage.to_owned(),
    }
}

/// Makes the glossaries of the glossaries package, as makeglossaries
/// does, from what the package wrote to `<job>.aux`: `None` if the
/// document has none to make.
pub fn update_glossaries(dir: &Path, job: &str) -> Option<Vec<Outcome>> {
    let aux = std::fs::read(dir.join(format!("{job}.aux"))).ok()?;
    let g = parse_aux(&String::from_utf8_lossy(&aux));
    let mut outs = Vec::new();
    if g.bib2gls {
        let mut d = Diagnostic::new(
            Severity::Warning,
            "the glossaries of this document need bib2gls, which retex does not run".to_owned(),
        );
        d.origin = Some("makeglossaries".to_owned());
        d.notes.push(
            "glossaries-extra's option `record` makes the glossaries with bib2gls".to_owned(),
        );
        d.notes.push(
            "without `record`, \\makeglossaries makes them with makeindex, which retex runs"
                .to_owned(),
        );
        outs.push(Outcome {
            ran: None,
            diagnostics: vec![d],
        });
    }
    // Without `\makeglossaries` (bib2gls only), there is no style.
    let Some(style) = g.style.as_ref() else {
        return (!outs.is_empty()).then_some(outs);
    };
    let xindy = style.ends_with(".xdy");
    for [name, log, output, input] in &g.glossaries {
        let mut run = Run::new(
            job,
            [input, output, log, &format!("retex-{input}")].map(|s| s.as_str()),
            Kind::Glossary,
        );
        run.name = name.clone();
        run.letter = g.letter;
        if xindy {
            let find = |v: &[(String, String)], default: &str| {
                v.iter()
                    .find(|(n, _)| n == name)
                    .map_or(default.to_owned(), |(_, x)| x.clone())
            };
            let language = find(&g.languages, "english");
            let codepage = find(&g.codepages, "utf8");
            run.program = Program::Xindy {
                codepage: xindy_codepage(&language, &codepage),
                language,
            };
            run.style = Some(style.trim_end_matches(".xdy").to_owned());
        } else {
            run.style = Some(style.clone());
        }
        outs.push(update_file(dir, &run));
    }
    Some(outs)
}

/// Whether the installed makeindex runs instead of retex-index
/// (`RETEX_MAKEINDEX=external`).
pub fn external() -> bool {
    std::env::var("RETEX_MAKEINDEX").is_ok_and(|v| v == "external")
}

/// Runs the installed `program` in `dir`: its exit status and standard
/// error.
fn run_external(dir: &Path, program: &str, args: &[String]) -> Result<(i32, String), String> {
    let o = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    Ok((
        o.status.code().unwrap_or(1),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    ))
}

/// The inputs of retex-index: the run's directory, then kpathsea's search
/// for styles.
struct Files<'a> {
    dir: &'a Path,
    kpse: RefCell<Option<Kpathsea>>,
}

impl retex_index::FileAccess for Files<'_> {
    fn read(&self, name: &str, kind: retex_index::FileKind) -> Option<(String, Vec<u8>)> {
        let local = self.dir.join(name);
        if kind != retex_index::FileKind::Ist {
            return std::fs::read(&local).ok().map(|d| (name.to_owned(), d));
        }
        // kpathsea names a style of the current directory `./name`.
        if let Ok(d) = std::fs::read(&local) {
            let shown = if Path::new(name).is_absolute() || name.starts_with("./") {
                name.to_owned()
            } else {
                format!("./{name}")
            };
            return Some((shown, d));
        }
        let mut kpse = self.kpse.borrow_mut();
        if kpse.is_none() {
            let mut kopts = retex_kpath::Options::lualatex();
            kopts.cache_dir = Some(crate::cache_dir().join("kpse"));
            *kpse = Kpathsea::new(kopts).ok().map(|mut k| {
                crate::texlive::install_hook(&mut k);
                k
            });
        }
        let path = kpse.as_mut()?.find_file(name, FileFormat::Ist)?;
        let data = std::fs::read(&path).ok()?;
        Some((path.to_string_lossy().into_owned(), data))
    }
}

/// Runs retex-index with makeindex's arguments `args` in `dir`, writing
/// its files there: its exit status and terminal output.
fn run_internal(dir: &Path, args: &[String]) -> Result<(i32, Vec<u8>), String> {
    let usage = |m: String| (1, format!("{m}\n{}", retex_index::USAGE).into_bytes());
    let inv = match retex_index::Invocation::parse(args) {
        Ok(i) => i,
        Err(e) => return Ok(usage(e.to_string())),
    };
    if inv.stdin || inv.options.inputs.is_empty() {
        return Err("makeindex: reading the standard input is not supported in process".into());
    }
    let files = Files {
        dir,
        kpse: RefCell::new(None),
    };
    let out = match retex_index::run(&files, &inv.options) {
        Ok(o) => o,
        Err(e) => return Ok(usage(e.to_string())),
    };
    let write = |name: &str, data: &[u8]| {
        std::fs::write(dir.join(name), data).map_err(|e| format!("makeindex: {name}: {e}"))
    };
    if let Some((name, data)) = &out.ind {
        write(name, data)?;
    }
    write(&out.ilg.0, &out.ilg.1)?;
    Ok((out.status.code(), out.terminal))
}

/// The words of a command line, as a shell splits them (quotes; no
/// substitutions), or `None` if it uses what only a shell does (pipes,
/// redirections, several commands, variables).
pub(crate) fn shell_words(cmd: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut inword = false;
    let mut chars = cmd.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                inword = true;
                loop {
                    match chars.next() {
                        Some(q) if q == c => break,
                        Some('$' | '`') if c == '"' => return None,
                        Some(x) => cur.push(x),
                        None => return None,
                    }
                }
            }
            c if c.is_whitespace() => {
                if inword {
                    words.push(std::mem::take(&mut cur));
                    inword = false;
                }
            }
            '|' | '&' | ';' | '<' | '>' | '$' | '`' | '(' | ')' | '*' | '?' | '\\' => return None,
            c => {
                cur.push(c);
                inword = true;
            }
        }
    }
    if inword {
        words.push(cur);
    }
    Some(words)
}

/// The command hook of the shell escape: makeindex command lines run in
/// process (unless `RETEX_MAKEINDEX=external`).
pub fn command_hook() -> retex_lua::CommandHook {
    std::rc::Rc::new(|c: &retex_lua::Command| {
        if external() || !c.permitted {
            return None;
        }
        let (dir, dry) = (c.dir, c.dry);
        let words = shell_words(c.line)?;
        let (prog, args) = words.split_first()?;
        if Path::new(prog).file_name()? != "makeindex" {
            return None;
        }
        if dry {
            return Some((0, Vec::new()));
        }
        // glossaries' `automake` names its files with the output
        // directory, as for a command run in the current directory.
        let cwd = Path::new(".");
        let dir = match args.last() {
            Some(input) if !dir.join(input).is_file() && cwd.join(input).is_file() => cwd,
            _ => dir,
        };
        match run_internal(dir, args) {
            Ok(r) => Some(r),
            Err(e) => Some((1, format!("{e}\n").into_bytes())),
        }
    })
}

fn error(message: String, program: &str) -> Diagnostic {
    let mut d = Diagnostic::new(Severity::Error, message);
    d.origin = Some(program.to_owned());
    d
}

/// The diagnostics of makeindex's transcript `ilg`: `!! Input index
/// error (file = x.idx, line = 3):` and `## Warning (input = …):` with
/// the message on the next line (`   -- …`). The entry in question, line
/// `n` of `entries` (the `.idx` file), is shown in a note. `what` is
/// `index` or `glossary`.
fn diagnostics(ilg: &str, entries: &[u8], path: &Path, what: &str) -> Vec<Diagnostic> {
    let entries = String::from_utf8_lossy(entries);
    let lines: Vec<&str> = ilg.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        // A rejected entry is left out of the index, and makeindex goes
        // on (exit status 0): a warning, not an error that fails the
        // document (the doc package with hyperref makes such entries).
        let rejected = line.starts_with("!! ");
        if !rejected && !line.starts_with("## Warning") {
            continue;
        }
        let severity = Severity::Warning;
        let Some(msg) = lines.get(i + 1).and_then(|l| l.trim().strip_prefix("-- ")) else {
            continue;
        };
        let msg = msg.trim_end_matches('.').replace('\'', "`");
        let mut d = Diagnostic::new(severity, format!("{what}: {msg}"));
        d.origin = Some("makeindex".to_owned());
        let n = line
            .split_once("line = ")
            .and_then(|(_, r)| r.split([')', ';']).next())
            .and_then(|n| n.trim().parse::<usize>().ok());
        if what == "glossary" {
            // The entries of the glossaries package are its own markup;
            // the line is shown instead.
            if let Some(n) = n {
                d.notes.push(format!("line {n} of the glossary's entries"));
            }
        } else if let Some(entry) = n.and_then(|n| entries.lines().nth(n.checked_sub(1)?)) {
            let entry = entry
                .strip_prefix("\\indexentry{")
                .and_then(|e| e.rsplit_once("}{"))
                .map_or(entry, |(e, _)| e);
            d.notes.push(format!("the entry: \\index{{{entry}}}"));
        }
        if rejected {
            d.notes
                .push(format!("makeindex leaves this entry out of the {what}"));
        }
        d.notes
            .push(format!("makeindex's transcript is {}", path.display()));
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_index_program_falls_back_to_makeindex() {
        let dir = std::env::temp_dir().join(format!("retex-index-cmd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("j.idx"), "\\indexentry{x}{1}\n").unwrap();
        let words = ["retex-no-such-indexer".to_owned(), "j.idx".to_owned()];
        let out = update_command(&dir, "j", &words, "imakeidx", "the document asks for");
        assert!(out.ran.is_some());
        assert!(
            std::fs::read_to_string(dir.join("j.ind"))
                .unwrap()
                .contains("\\item x, 1")
        );
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.message.contains("needs retex-no-such-indexer")),
            "{:?}",
            out.diagnostics
                .iter()
                .map(|d| &d.message)
                .collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_entries_no_run() {
        let dir = std::env::temp_dir().join(format!("retex-index-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = update(&dir, "none", None);
        assert!(out.ran.is_none() && out.diagnostics.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn entries_in_docs_format() {
        let dir = std::env::temp_dir().join(format!("retex-index-doc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(doc_entries(&dir, "missing"));
        std::fs::write(
            dir.join("doc.idx"),
            "\\indexentry{foo=\\verb!*+\\foo+|usage}{3}\n",
        )
        .unwrap();
        assert!(doc_entries(&dir, "doc"));
        // tcolorbox's documentation library (keytheorems' manual).
        std::fs::write(
            dir.join("tcb.idx"),
            "\\indexentry{Commands!keytheoremset@\\tcbIndexPrintComC {keytheoremset}|hyperpage}{2}\n",
        )
        .unwrap();
        assert!(!doc_entries(&dir, "tcb"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn glossaries_of_the_aux_file() {
        let aux = "\\relax \n\\providecommand\\@newglossary[4]{}\n\
            \\@xdylanguage{main}{german}\n\\@gls@codepage{main}{utf8}\n\
            \\@newglossary{main}{glg}{gls}{glo}\n\
            \\@newglossary{acronym}{alg}{acr}{acn}\n\
            \\@istfilename{g.ist}\n\\@glsorder{letter}\n";
        let g = parse_aux(aux);
        assert_eq!(g.glossaries.len(), 2);
        assert_eq!(
            g.glossaries[1],
            ["acronym", "alg", "acr", "acn"].map(String::from)
        );
        assert_eq!(g.style.as_deref(), Some("g.ist"));
        assert!(g.letter && !g.bib2gls);
        assert_eq!(g.languages, [("main".into(), "german".into())]);
        assert!(parse_aux("\\glsxtr@record{x}{}{page}{glsnumberformat}{1}\n").bib2gls);
    }

    #[test]
    fn glossary_command_lines() {
        // As makeglossaries runs them.
        let mut run = Run::new("c", ["glo", "gls", "glg", "retex-glo"], Kind::Glossary);
        run.style = Some("c.ist".into());
        run.letter = true;
        assert_eq!(
            run.args().join(" "),
            "-q -l -s c.ist -t c.glg -o c.gls c.glo"
        );
        run.program = Program::Xindy {
            language: "german".into(),
            codepage: xindy_codepage("german", "utf8"),
        };
        run.style = Some("c".into());
        assert_eq!(
            run.args().join(" "),
            "-M ord/letorder -L german -C din5007-utf8 -I xindy -M c -t c.glg -o c.gls c.glo"
        );
        let idx = Run::new("i", ["idx", "ind", "ilg", "retex-idx"], Kind::Index);
        assert_eq!(idx.args().join(" "), "-q i.idx");
    }

    #[test]
    fn several_formats_of_a_location() {
        // As makeglossaries rewrites them.
        let e = |k: &str, f: &str, p: u32| {
            format!(
                "\\glossaryentry{{{k}?\\glossentry{{{k}}}|setentrycounter[]{{page}}\"\\{f}}}{{{p}}}\n"
            )
        };
        let g = "glsnumberformat";
        let cases: [(Vec<String>, Vec<String>); 5] = [
            (
                vec![e("k", g, 3), e("k", g, 3), e("k", "hyperbf", 3)],
                vec![e("k", "hyperbf", 3), e("k", "hyperbf", 3)],
            ),
            (
                vec![e("k", "hyperbf", 3), e("k", g, 3), e("k", g, 3)],
                vec![e("k", "hyperbf", 3)],
            ),
            (
                vec![e("k", g, 3), e("k", "hyperbf", 3), e("k", "hyperit", 3)],
                vec![e("k", "hyperit", 3)],
            ),
            (
                vec![
                    e("k", g, 3),
                    e("j", g, 3),
                    e("k", "hyperbf", 3),
                    e("k", g, 4),
                ],
                vec![e("k", "hyperbf", 3), e("j", g, 3), e("k", g, 4)],
            ),
            (
                vec![
                    e("k", g, 3),
                    e("k", "hyperbf", 3),
                    e("k", g, 5),
                    e("k", "hyperit", 5),
                ],
                vec![e("k", "hyperbf", 3), e("k", "hyperit", 5)],
            ),
        ];
        for (input, output) in cases {
            assert_eq!(merge_encaps(&input.concat()), Some(output.concat()));
        }
        assert_eq!(
            merge_encaps(&[e("k", g, 3), e("k", "hyperbf", 4)].concat()),
            None
        );
    }

    #[test]
    fn transcript() {
        let ilg = "This is makeindex, version 2.17.\n\
            !! Input index error (file = i.idx, line = 1):\n   \
            -- Extra `@' at position 3 of first argument.\n\
            .done (2 entries accepted, 1 rejected).\n\
            ## Warning (input = i.idx, line = 3; output = i.ind, line = 7):\n   \
            -- Unmatched range opening operator (.\n";
        let entries = b"\\indexentry{a@@b}{1}\n\\indexentry{good}{1}\n\\indexentry{x|(}{2}\n";
        let ds = diagnostics(ilg, entries, Path::new("i.ilg"), "index");
        assert_eq!(ds.len(), 2);
        assert_eq!(
            ds[0].message,
            "index: Extra `@` at position 3 of first argument"
        );
        assert_eq!(ds[0].severity, Severity::Warning);
        assert_eq!(ds[0].notes[0], "the entry: \\index{a@@b}");
        assert_eq!(
            ds[0].notes[1],
            "makeindex leaves this entry out of the index"
        );
        assert_eq!(ds[1].severity, Severity::Warning);
        assert_eq!(ds[1].notes[0], "the entry: \\index{x|(}");
    }
}
