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
    update_file(dir, job, Kind::Index, style)
}

/// Makes doc's change history, `<job>.glo` into `<job>.gls`, if it
/// changed.
pub fn update_changes(dir: &Path, job: &str) -> Outcome {
    update_file(dir, job, Kind::Changes, Some("gglo.ist"))
}

/// What a run makes.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// `.idx` into `.ind` (transcript `.ilg`).
    Index,
    /// `.glo` into `.gls` (transcript `.glg`).
    Changes,
}

impl Kind {
    /// The extensions of the input, the output, the transcript and the
    /// hash file.
    fn exts(self) -> [&'static str; 4] {
        match self {
            Kind::Index => ["idx", "ind", "ilg", "retex-idx"],
            Kind::Changes => ["glo", "gls", "glg", "retex-glo"],
        }
    }
}

fn update_file(dir: &Path, job: &str, kind: Kind, style: Option<&str>) -> Outcome {
    let [e_in, e_out, e_log, e_state] = kind.exts();
    let idx = dir.join(format!("{job}.{e_in}"));
    let Ok(entries) = std::fs::read(&idx) else {
        return Outcome::default();
    };
    let ind = dir.join(format!("{job}.{e_out}"));
    if let (Some(i), Some(o)) = (modified(&idx), modified(&ind))
        && o > i
    {
        return Outcome::default();
    }
    let ilg = dir.join(format!("{job}.{e_log}"));
    let transcript = |out: &mut Outcome| {
        if let Ok(t) = std::fs::read(&ilg) {
            out.diagnostics = diagnostics(&String::from_utf8_lossy(&t), &entries, &ilg);
        }
    };
    let key = format!(
        "{:016x}{} {}",
        hash(&entries),
        style.unwrap_or_default(),
        env!("CARGO_PKG_VERSION")
    );
    let state = dir.join(format!("{job}.{e_state}"));
    if ind.is_file() && std::fs::read_to_string(&state).is_ok_and(|s| s.trim() == key) {
        let mut out = Outcome::default();
        transcript(&mut out);
        return out;
    }
    crate::progress::note("running makeindex");
    if crate::report::name_tools() {
        let _hold = crate::progress::hold(false);
        eprintln!("retex: running makeindex {job}.{e_in}");
    }
    let mut args: Vec<String> = vec!["-q".into()];
    if let Some(s) = style {
        args.extend(["-s".into(), s.into()]);
    }
    if kind == Kind::Changes {
        args.extend([
            "-o".into(),
            format!("{job}.{e_out}"),
            "-t".into(),
            format!("{job}.{e_log}"),
        ]);
    }
    args.push(format!("{job}.{e_in}"));
    let result = if external() {
        run_external(dir, &args)
    } else {
        run_internal(dir, &args).map(|(code, _)| (code, String::new()))
    };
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
                Some(error(if msg.is_empty() {
                    format!("makeindex failed (exit status {code})")
                } else {
                    msg
                }))
            };
            transcript(&mut out);
            out.diagnostics.extend(failure);
            out
        }
        Err(e) => Outcome {
            ran: None,
            diagnostics: vec![error(e)],
        },
    }
}

/// Whether the installed makeindex runs instead of retex-index
/// (`RETEX_MAKEINDEX=external`).
pub fn external() -> bool {
    std::env::var("RETEX_MAKEINDEX").is_ok_and(|v| v == "external")
}

/// Runs the installed makeindex in `dir`: its exit status and standard
/// error.
fn run_external(dir: &Path, args: &[String]) -> Result<(i32, String), String> {
    let o = Command::new("makeindex")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("cannot run makeindex: {e}"))?;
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
            *kpse = Kpathsea::new(kopts).ok();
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
        match run_internal(dir, args) {
            Ok(r) => Some(r),
            Err(e) => Some((1, format!("{e}\n").into_bytes())),
        }
    })
}

fn error(message: String) -> Diagnostic {
    let mut d = Diagnostic::new(Severity::Error, message);
    d.origin = Some("makeindex".to_owned());
    d
}

/// The diagnostics of makeindex's transcript `ilg`: `!! Input index
/// error (file = x.idx, line = 3):` and `## Warning (input = …):` with
/// the message on the next line (`   -- …`). The entry in question, line
/// `n` of `entries` (the `.idx` file), is shown in a note.
fn diagnostics(ilg: &str, entries: &[u8], path: &Path) -> Vec<Diagnostic> {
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
        let mut d = Diagnostic::new(severity, format!("index: {msg}"));
        d.origin = Some("makeindex".to_owned());
        let n = line
            .split_once("line = ")
            .and_then(|(_, r)| r.split([')', ';']).next())
            .and_then(|n| n.trim().parse::<usize>().ok());
        if let Some(entry) = n.and_then(|n| entries.lines().nth(n.checked_sub(1)?)) {
            let entry = entry
                .strip_prefix("\\indexentry{")
                .and_then(|e| e.rsplit_once("}{"))
                .map_or(entry, |(e, _)| e);
            d.notes.push(format!("the entry: \\index{{{entry}}}"));
        }
        if rejected {
            d.notes
                .push("makeindex leaves this entry out of the index".to_owned());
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
    fn no_entries_no_run() {
        let dir = std::env::temp_dir().join(format!("retex-index-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = update(&dir, "none", None);
        assert!(out.ran.is_none() && out.diagnostics.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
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
        let ds = diagnostics(ilg, entries, Path::new("i.ilg"));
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
