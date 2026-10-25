//! Runs of the reference programs and of the candidate, and their
//! comparison.
//!
//! Every run happens in its own directory, a hard-linked copy of the
//! case's directory, with a fixed environment (`SOURCE_DATE_EPOCH`, the
//! C.UTF-8 locale, UTC, and for biber an empty home directory so that no
//! user configuration file is read). A case passes when the `.bbl` files
//! are identical byte for byte (or both missing), the exit statuses are
//! equal, and the warnings and errors of the logs are equal once
//! normalized ([`normalize_log`]): the statistics of BibTeX's log and
//! biber's informational messages with their timings are not compared.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::cases::Tool;
use super::prepare::Case;
use super::{Hasher, Layout};
use crate::util::{self, Result};

/// What a run produced.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// The exit status (`None`: killed after the time limit, or the
    /// program could not be started, see `error`).
    pub code: Option<i32>,
    /// The `.bbl` file, if one was written.
    pub bbl: Option<Vec<u8>>,
    /// The `.blg` file (lossily decoded: BibTeX copies the bytes of its
    /// inputs).
    pub blg: String,
    /// Seconds.
    pub elapsed: f64,
    /// Why the program did not run to its end.
    pub error: Option<String>,
}

/// Runs `cmd` (a program and its leading arguments) on a case in `work`.
pub fn execute(
    case: &Case,
    cmd: &[String],
    work: &Path,
    home: &Path,
    timeout: Duration,
) -> Outcome {
    let _ = fs::remove_dir_all(work);
    if let Err(e) = util::link_tree(&case.dir, work, &["case.json"]) {
        return Outcome {
            error: Some(e),
            ..Outcome::default()
        };
    }
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..])
        .args(&case.def.args)
        .arg(&case.def.job)
        .current_dir(work)
        .env("LC_ALL", "C.UTF-8")
        .env("LANG", "C.UTF-8")
        .env("TZ", "UTC");
    util::deterministic_env(&mut c);
    if case.def.tool == Tool::Biber {
        let _ = fs::create_dir_all(home);
        c.env("HOME", home).env("XDG_CONFIG_HOME", home);
    }
    let run = run_limited(&mut c, &work.join("terminal.txt"), work, timeout);
    let job = &case.def.job;
    let mut out = Outcome {
        bbl: fs::read(work.join(format!("{job}.bbl"))).ok(),
        blg: fs::read(work.join(format!("{job}.blg")))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default(),
        ..Outcome::default()
    };
    match run {
        Ok(r) => {
            out.elapsed = r.elapsed.as_secs_f64();
            match r.status {
                Some(s) => out.code = s.code(),
                None => out.error = Some(format!("timed out after {} s", timeout.as_secs())),
            }
        }
        Err(e) => {
            // Only the beginning of what a runaway program wrote is kept.
            out.bbl = None;
            out.blg = out.blg.chars().take(1 << 16).collect();
            out.error = Some(e);
        }
    }
    out
}

/// The most a run may write: a style that loops writes until the disk is
/// full.
const OUTPUT_LIMIT: u64 = 64 << 20;

/// What [`run_limited`] saw.
struct Ran {
    /// The exit status, `None` if the process was killed.
    status: Option<std::process::ExitStatus>,
    elapsed: Duration,
}

/// Runs a command with stdin closed and stdout/stderr redirected to
/// `output`, killing it after `timeout` or when the files of `dir` grow
/// beyond [`OUTPUT_LIMIT`].
fn run_limited(cmd: &mut Command, output: &Path, dir: &Path, timeout: Duration) -> Result<Ran> {
    let out = fs::File::create(output).map_err(|e| format!("{}: {e}", output.display()))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    cmd.stdin(Stdio::null()).stdout(out).stderr(err);
    let start = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot run {:?}: {e}", cmd.get_program()))?;
    let mut polls = 0u32;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(Ran {
                status: Some(status),
                elapsed: start.elapsed(),
            });
        }
        polls += 1;
        let too_big = polls.is_multiple_of(10) && dir_size(dir) > OUTPUT_LIMIT;
        if too_big || start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            if too_big {
                return Err(format!("killed: output beyond {} MB", OUTPUT_LIMIT >> 20));
            }
            return Ok(Ran {
                status: None,
                elapsed: start.elapsed(),
            });
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

/// The reference outcome of a case: from the cache when the case and the
/// program's version are unchanged, else by running the program.
pub fn reference(
    case: &Case,
    layout: &Layout,
    version: &str,
    timeout: Duration,
    fresh: bool,
) -> Result<Outcome> {
    let mut h = Hasher::new();
    h.str(&case.key);
    h.str(version);
    let key = h.hex();
    let dir = layout.ref_dir(&case.def.id);
    let meta = dir.join("ref.json");
    if !fresh
        && let Some(v) = util::read_json(&meta)
        && v.get("key").and_then(Value::as_str) == Some(key.as_str())
    {
        return Ok(Outcome {
            code: v.get("code").and_then(Value::as_i64).map(|c| c as i32),
            bbl: fs::read(dir.join("out.bbl")).ok(),
            blg: fs::read_to_string(dir.join("out.blg")).unwrap_or_default(),
            elapsed: v.get("elapsed").and_then(Value::as_f64).unwrap_or(0.0),
            error: v.get("error").and_then(Value::as_str).map(str::to_owned),
        });
    }
    let work = layout.work_dir(&format!("ref/{}", case.def.id));
    let out = execute(
        case,
        &[case.def.tool.name().to_owned()],
        &work,
        &layout.home(),
        timeout,
    );
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if let Some(bbl) = &out.bbl {
        fs::write(dir.join("out.bbl"), bbl).map_err(|e| e.to_string())?;
    }
    fs::write(dir.join("out.blg"), &out.blg).map_err(|e| e.to_string())?;
    let _ = fs::copy(work.join("terminal.txt"), dir.join("terminal.txt"));
    util::write_json(
        &meta,
        &json!({
            "key": key,
            "version": version,
            "code": out.code,
            "elapsed": (out.elapsed * 1000.0).round() / 1000.0,
            "error": out.error,
        }),
    )?;
    let _ = fs::remove_dir_all(&work);
    Ok(out)
}

/// Whether a reference run counts as a tool error: BibTeX's exit status 2
/// (error messages) or 3 (fatal), biber's non-zero status, a time-out.
pub fn is_tool_error(tool: Tool, out: &Outcome) -> bool {
    match out.code {
        None => true,
        Some(c) => match tool {
            Tool::Bibtex => c >= 2,
            Tool::Biber => c != 0,
        },
    }
}

/// The warnings and errors of a log, normalized for comparison.
///
/// BibTeX: the whole log but its banner, the capacity line, the
/// "Reallocated" notes of TeX Live's dynamic arrays and the statistics
/// ("You've used N entries" and the function-call counts). biber: the
/// `WARN` and `ERROR` messages without their time stamp and source
/// location, file paths reduced to their base names (biber names the
/// temporary UTF-8 copies of the databases in parse errors), sorted: the
/// order of biber's warnings varies from run to run.
pub fn normalize_log(tool: Tool, blg: &str) -> Vec<String> {
    match tool {
        Tool::Bibtex => {
            let mut out = Vec::new();
            let mut in_stats = false;
            for line in blg.lines() {
                if line.starts_with("This is BibTeX")
                    || line.starts_with("Capacity: ")
                    || line.starts_with("Reallocated ")
                {
                    continue;
                }
                if line.starts_with("You've used ") {
                    in_stats = true;
                    continue;
                }
                if in_stats {
                    let t = line.trim_start();
                    let count_line = t.split_once(" -- ").is_some_and(|(name, n)| {
                        !name.contains(' ') && n.chars().all(|c| c.is_ascii_digit())
                    });
                    if t.starts_with(|c: char| c.is_ascii_digit())
                        || t.starts_with("and the built_in function-call counts")
                        || count_line
                    {
                        continue;
                    }
                    in_stats = false;
                }
                out.push(line.to_owned());
            }
            out
        }
        Tool::Biber => {
            let mut out: Vec<String> = Vec::new();
            let mut keep = false;
            for line in blg.lines() {
                if let Some(rest) = biber_message(line) {
                    keep = rest.starts_with("WARN - ") || rest.starts_with("ERROR - ");
                    if keep {
                        out.push(base_names(rest));
                    }
                } else if keep && let Some(last) = out.last_mut() {
                    last.push('\n');
                    last.push_str(&base_names(line));
                }
            }
            out.sort();
            out
        }
    }
}

/// The message of a biber log line `[TIME] Module.pm:LINE> LEVEL - text`.
fn biber_message(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('[')?;
    let (time, rest) = rest.split_once("] ")?;
    if !time.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (_, msg) = rest.split_once("> ")?;
    Some(msg)
}

/// Replaces absolute paths by their base name, and the temporary copies
/// biber makes of its databases (`NAME_PID.utf8`) by the database's name.
fn base_names(s: &str) -> String {
    let mut out = String::new();
    for (i, word) in s.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let quote = word.starts_with(['\'', '"', '(']);
        let core = if quote { &word[1..] } else { word };
        if core.starts_with('/') && core[1..].contains('/') {
            if quote {
                out.push_str(&word[..1]);
            }
            let base = core.rsplit('/').next().unwrap_or(core);
            out.push_str(&strip_temp_suffix(base));
        } else {
            out.push_str(word);
        }
    }
    out
}

fn strip_temp_suffix(base: &str) -> String {
    // `refs.bib_12345.utf8'` -> `refs.bib'`
    if let Some(pos) = base.find(".utf8") {
        let head = &base[..pos];
        if let Some((name, pid)) = head.rsplit_once('_')
            && !pid.is_empty()
            && pid.chars().all(|c| c.is_ascii_digit())
        {
            return format!("{name}{}", &base[pos + 5..]);
        }
    }
    base.to_owned()
}

/// How a candidate's outcome compares with the reference.
#[derive(Clone, Debug)]
pub struct Comparison {
    pub bbl_same: bool,
    pub log_same: bool,
    pub exit_same: bool,
    /// A short description of the first difference.
    pub note: String,
}

impl Comparison {
    pub fn pass(&self) -> bool {
        self.bbl_same && self.log_same && self.exit_same
    }
}

/// Compares a candidate's outcome with the reference.
pub fn compare(tool: Tool, reference: &Outcome, candidate: &Outcome) -> Comparison {
    let bbl_same = reference.bbl == candidate.bbl;
    let (rl, cl) = (
        normalize_log(tool, &reference.blg),
        normalize_log(tool, &candidate.blg),
    );
    let log_same = rl == cl;
    let exit_same = reference.code == candidate.code;
    let note = if !bbl_same {
        match (&reference.bbl, &candidate.bbl) {
            (Some(_), None) => "no .bbl file written".to_owned(),
            (None, Some(_)) => "a .bbl file written where the reference writes none".to_owned(),
            (Some(r), Some(c)) => {
                let (r, c) = (String::from_utf8_lossy(r), String::from_utf8_lossy(c));
                first_difference(
                    &r.lines().collect::<Vec<_>>(),
                    &c.lines().collect::<Vec<_>>(),
                    ".bbl",
                )
            }
            (None, None) => String::new(),
        }
    } else if !log_same {
        first_difference(
            &rl.iter().map(String::as_str).collect::<Vec<_>>(),
            &cl.iter().map(String::as_str).collect::<Vec<_>>(),
            "log",
        )
    } else if !exit_same {
        format!(
            "exit status {:?}, reference {:?}",
            candidate.code, reference.code
        )
    } else {
        String::new()
    };
    Comparison {
        bbl_same,
        log_same,
        exit_same,
        note,
    }
}

fn first_difference(r: &[&str], c: &[&str], what: &str) -> String {
    let i = r.iter().zip(c).take_while(|(a, b)| a == b).count();
    let clip = |s: Option<&&str>| -> String {
        let s = s.copied().unwrap_or("(end)");
        let mut t: String = s.chars().take(60).collect();
        if s.chars().count() > 60 {
            t.push('…');
        }
        t
    };
    format!(
        "{what} line {}: expected `{}`, got `{}`",
        i + 1,
        clip(r.get(i)),
        clip(c.get(i))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bibtex_log() {
        let blg = "This is BibTeX, Version 0.99d (TeX Live 2025/Debian)
Capacity: max_strings=200000, hash_size=200000, hash_prime=170003
The top-level auxiliary file: x.aux
The style file: plain.bst
Reallocated singl_function (elt_size=4) to 100 items from 50.
Database file #1: x.bib
Warning--empty journal in a
You've used 4 entries,
            2543 wiz_defined-function locations,
            574 strings with 4825 characters,
and the built_in function-call counts, 1262 in all, are:
= -- 113
add.period$ -- 11
(There was 1 warning)
";
        assert_eq!(
            normalize_log(Tool::Bibtex, blg),
            vec![
                "The top-level auxiliary file: x.aux",
                "The style file: plain.bst",
                "Database file #1: x.bib",
                "Warning--empty journal in a",
                "(There was 1 warning)",
            ]
        );
    }

    #[test]
    fn biber_log() {
        let blg = "[0] Config.pm:328> INFO - This is Biber 2.21
[1334] Biber.pm:4307> WARN - Duplicate entry key 'dup' in file '/tmp/x/errors.bib', skipping ...
[1400] Utils.pm:411> ERROR - BibTeX subsystem: /tmp/biber_tmp_AbC/errors.bib_12345.utf8, line 12, syntax error
  continued
[1428] bbl.pm:676> INFO - Writing 't.bbl' with encoding 'UTF-8'
";
        assert_eq!(
            normalize_log(Tool::Biber, blg),
            vec![
                "ERROR - BibTeX subsystem: errors.bib, line 12, syntax error\n  continued",
                "WARN - Duplicate entry key 'dup' in file 'errors.bib', skipping ...",
            ]
        );
    }

    #[test]
    fn comparison_notes() {
        let r = Outcome {
            code: Some(0),
            bbl: Some(b"a\nb\n".to_vec()),
            ..Outcome::default()
        };
        let mut c = r.clone();
        assert!(compare(Tool::Bibtex, &r, &c).pass());
        c.bbl = Some(b"a\nc\n".to_vec());
        let cmp = compare(Tool::Bibtex, &r, &c);
        assert!(!cmp.pass());
        assert_eq!(cmp.note, ".bbl line 2: expected `b`, got `c`");
    }
}
