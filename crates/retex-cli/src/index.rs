//! Running makeindex from the pass driver.
//!
//! After a pass that wrote index entries (`<job>.idx`, from makeidx's
//! `\makeindex`), makeindex makes `<job>.ind` when the entries changed, as
//! one would run it by hand between two lualatex runs. A hash of the
//! entries is kept next to the `.ind` file (`<job>.retex-idx`), so an
//! unchanged index does not rerun it.
//!
//! Its messages (the `.ilg` transcript: entries it rejected, unmatched
//! ranges) become diagnostics, read again while the entries stay the same.
//!
//! The entries of documentation made with the doc package (`.dtx`
//! files, l3doc) use doc's characters (`=` for the sort key, `!` as the
//! quote, `>` for levels): makeindex runs with doc's style, `gind.ist`, as
//! the documentation of those packages says to run it.
//!
//! An `.ind` file newer than the `.idx` file was made during the pass
//! itself: imakeidx runs makeindex through the shell escape, with the
//! options the document gave, and retex leaves its result alone.

use std::path::{Path, PathBuf};
use std::process::Command;

use retex_engine::diag::{Diagnostic, Severity};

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
    let idx = dir.join(format!("{job}.idx"));
    let Ok(entries) = std::fs::read(&idx) else {
        return Outcome::default();
    };
    let ind = dir.join(format!("{job}.ind"));
    if let (Some(i), Some(o)) = (modified(&idx), modified(&ind))
        && o > i
    {
        return Outcome::default();
    }
    let ilg = dir.join(format!("{job}.ilg"));
    let transcript = |out: &mut Outcome| {
        if let Ok(t) = std::fs::read(&ilg) {
            out.diagnostics = diagnostics(&String::from_utf8_lossy(&t), &entries, &ilg);
        }
    };
    let key = format!("{:016x}{}", hash(&entries), style.unwrap_or_default());
    let state = dir.join(format!("{job}.retex-idx"));
    if ind.is_file() && std::fs::read_to_string(&state).is_ok_and(|s| s.trim() == key) {
        let mut out = Outcome::default();
        transcript(&mut out);
        return out;
    }
    crate::progress::note("running makeindex");
    if crate::report::name_tools() {
        let _hold = crate::progress::hold(false);
        eprintln!("retex: running makeindex {job}");
    }
    let mut cmd = Command::new("makeindex");
    cmd.arg("-q");
    if let Some(s) = style {
        cmd.args(["-s", s]);
    }
    let out = cmd.arg(format!("{job}.idx")).current_dir(dir).output();
    match out {
        Ok(o) => {
            let mut out = Outcome::default();
            let failure = if o.status.success() {
                let _ = std::fs::write(&state, format!("{key}\n"));
                out.ran = Some(ind);
                None
            } else {
                let _ = std::fs::remove_file(&state);
                let msg = String::from_utf8_lossy(&o.stderr).trim().to_owned();
                Some(error(if msg.is_empty() {
                    format!("makeindex failed ({})", o.status)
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
            diagnostics: vec![error(format!("cannot run makeindex: {e}"))],
        },
    }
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
        let severity = if line.starts_with("!! ") {
            Severity::Error
        } else if line.starts_with("## Warning") {
            Severity::Warning
        } else {
            continue;
        };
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
        assert_eq!(ds[0].severity, Severity::Error);
        assert_eq!(ds[0].notes[0], "the entry: \\index{a@@b}");
        assert_eq!(ds[1].severity, Severity::Warning);
        assert_eq!(ds[1].notes[0], "the entry: \\index{x|(}");
    }
}
