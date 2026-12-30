//! The record of a build that ended well: with it, the next build of a
//! document whose files have not changed does nothing (`--force` builds
//! all the same).
//!
//! The record has what the last pass read, with a hash of each file, the
//! options, the TeX Live and the program of the build, the output file,
//! and the messages, which are shown again. It is in the document's
//! auxiliary directory, or, with `-output-directory`, in that directory
//! as `<job>.retex`. A build with errors, one whose auxiliary files did
//! not settle and one that asked questions leave none.
//!
//! What the output depends on besides files is not looked at: the date,
//! what programs run by the shell escape read, a new file that a search
//! would find before the one that was read.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use retex_engine::diag::Diagnostic;
use retex_engine::files::content_hash;

use crate::cmdline::{Args, Mode};
use crate::codec::{Dec, Enc};
use crate::driver::{Driver, open_viewer};
use crate::jobfiles::{aux_dir_path, normalize};
use crate::pass::PassResult;
use crate::{a11y, explain, report, texlive};

/// The first bytes of a record, with the version of its format.
const MAGIC: &[u8] = b"retex build 1\n";

/// The record's name in the document's auxiliary directory.
const NAME: &str = "last-build";

/// A file changed less than this before a build started may change again
/// without its time showing it (file systems round times): its content is
/// compared.
const RECENT: Duration = Duration::from_secs(2);

/// A file's size and time of change (nanoseconds since 1970).
type Stamp = (u64, u64);

/// A file a build read.
struct Input {
    path: PathBuf,
    /// `None`: to be compared by its content.
    stamp: Option<Stamp>,
    /// `None`: to be compared by its stamp only.
    hash: Option<u64>,
    /// Whether the build looked for the file and did not find it.
    absent: bool,
}

struct Record {
    key: u64,
    inputs: Vec<Input>,
    /// The output file: name, pages, bytes.
    output: (String, u32, u64),
    stamp: Stamp,
    /// What else the build wrote for its user (`<job>.synctex.gz`,
    /// `<job>_files/`).
    beside: Vec<PathBuf>,
    log: String,
    identity: Option<String>,
    diagnostics: Vec<Diagnostic>,
    tools: Vec<Diagnostic>,
}

/// The environment variables that change a build, as they were when the
/// program started.
static ENVIRONMENT: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Whether the builds of `args` are recorded: those of the command line
/// that write an output file once, in the default mode.
pub(crate) fn applies(args: &Args) -> bool {
    args.mode == Mode::Typeset
        && !(args.watch || args.serve || args.compat || args.embedded || args.symbols)
        && !cfg!(target_family = "wasm")
        && record_path(args).is_some()
}

/// Keeps the environment for [`key`], before the build changes it.
pub(crate) fn note_environment() {
    let mut vars: Vec<(String, String)> = std::env::vars_os()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        })
        .filter(|(k, _)| {
            // kpathsea's variables and retex's own.
            [
                "TEX",
                "RETEX",
                "BIB",
                "BST",
                "LUA",
                "SOURCE_DATE",
                "FORCE_SOURCE_DATE",
            ]
            .iter()
            .any(|p| k.starts_with(p))
                || k.contains("FONTS")
                || k.ends_with("_any")
                || k.starts_with("shell_escape")
        })
        .collect();
    vars.sort();
    let _ = ENVIRONMENT.set(format!("{vars:?}"));
}

/// What a build depends on besides its files: the program, the TeX Live,
/// the directory, the environment and the options, without those that
/// only change how messages are shown.
fn key(args: &Args) -> u64 {
    let options = Args {
        cancel: None,
        chosen_identity: None,
        force: false,
        message_format: None,
        log_file: None,
        quiet: false,
        verbose: false,
        hyperlinks: Default::default(),
        hyperlink_format: None,
        color: Default::default(),
        no_clear: false,
        notify: false,
        open: false,
        warnings: Vec::new(),
        ..args.clone()
    };
    let program = std::env::current_exe().ok().and_then(|p| stamp(&p));
    let text = format!(
        "{}\n{program:?}\n{}\n{:?}\n{}\n{options:?}",
        crate::VERSION,
        texlive::get().map(|s| s.to_string()).unwrap_or_default(),
        std::env::current_dir().ok(),
        ENVIRONMENT.get().map_or("", String::as_str),
    );
    content_hash(text.as_bytes())
}

/// Where the record of the builds of `args` is: `None` with
/// `--no-aux-dir`, or an output directory that is the current one, where
/// retex adds no file of its own.
fn record_path(args: &Args) -> Option<PathBuf> {
    let aux = aux_dir_path(args)?;
    if args.no_aux_dir {
        return None;
    }
    let Some(dir) = &args.output_dir else {
        return Some(aux.join(NAME));
    };
    if normalize(Path::new(dir)) == normalize(Path::new(".")) {
        return None;
    }
    let job = match &args.job_name {
        Some(j) => j.clone(),
        None => Path::new(args.rest.first()?)
            .file_stem()?
            .to_string_lossy()
            .into_owned(),
    };
    Some(Path::new(dir).join(format!("{job}.retex")))
}

fn stamp(p: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH);
    Some((m.len(), u64::try_from(t.ok()?.as_nanos()).ok()?))
}

fn hash(p: &Path) -> Option<u64> {
    std::fs::read(p).ok().map(|d| content_hash(&d))
}

/// Removes the record: the build that follows writes a new one if it ends
/// well.
pub(crate) fn forget(args: &Args) {
    if let Some(p) = record_path(args) {
        let _ = std::fs::remove_file(p);
    }
}

/// If the output of the last build is up to date, shows that build's
/// messages again and says so.
pub(crate) fn reuse(args: &Args) -> bool {
    let started = std::time::Instant::now();
    let Some(r) = record_path(args)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|d| Record::decode(&d))
    else {
        return false;
    };
    let dir = args.output_dir.as_deref().unwrap_or(".");
    let output = Path::new(dir).join(&r.output.0);
    if r.key != key(args) || stamp(&output) != Some(r.stamp) || !r.beside.iter().all(|p| p.exists())
    {
        return false;
    }
    if let Some(changed) = r.inputs.iter().find(|i| i.changed()) {
        if report::config().verbose {
            eprintln!("retex: {} changed", changed.path.display());
        }
        return false;
    }
    explain::set_loaded(r.inputs.iter().map(|i| i.path.as_path()));
    let main = args.rest.first().cloned().unwrap_or_default();
    let accessibility = (r.output.0.ends_with(".pdf") && a11y::wanted(args)).then(|| {
        let (_, read) = a11y::check(&output, &main, args.accessible);
        (r.output.0.clone(), read)
    });
    report::present(
        &r.diagnostics,
        &r.tools,
        &report::Outcome {
            output: Some(&r.output),
            also: None,
            kept: None,
            dir: dir.to_owned(),
            log: &r.log,
            seconds: started.elapsed().as_secs_f64(),
            passes: 0,
            watch: None,
            checks: None,
            accessibility,
            identity: r.identity.as_deref(),
            cancelled: false,
            up_to_date: true,
        },
    );
    if args.open {
        open_viewer(&output);
    }
    true
}

/// Records the build of `d`, whose last pass is `r`, if its output can be
/// known to be up to date later.
pub(crate) fn save(d: &Driver, r: &PassResult) {
    if !r.changed.is_empty() || r.prompted || d.previous_errors != Some(0) {
        return;
    }
    let (Some(path), Some(output), Some(tools)) =
        (record_path(&d.args), r.output.clone(), &d.shown_tools)
    else {
        return;
    };
    let dir = PathBuf::from(d.args.output_dir.as_deref().unwrap_or("."));
    let file = dir.join(&output.0);
    let Some(started) = SystemTime::now().checked_sub(d.started.elapsed()) else {
        return;
    };
    let (Some(stamp), Some(inputs)) = (stamp(&file), inputs(&d.args, r, &file, started)) else {
        return;
    };
    let beside = ["synctex.gz", "synctex"]
        .iter()
        .map(|e| file.with_extension(e))
        .chain(
            file.file_stem()
                .map(|s| dir.join(format!("{}_files", s.to_string_lossy()))),
        )
        .filter(|p| p.exists())
        .collect();
    let record = Record {
        key: key(&d.args),
        inputs,
        output,
        stamp,
        beside,
        log: r.log.clone(),
        identity: d.args.chosen_identity.clone(),
        diagnostics: r.diagnostics.clone(),
        tools: tools.clone(),
    };
    // Without a record, the next build is a complete one.
    let _ = std::fs::write(path, record.encode());
}

/// The files the last pass depended on. `None` if one changed since the
/// build started and what the pass read of it is not known.
fn inputs(args: &Args, r: &PassResult, output: &Path, started: SystemTime) -> Option<Vec<Input>> {
    let nanos = |t: SystemTime| {
        t.duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64)
    };
    let recent = nanos(started.checked_sub(RECENT)?);
    // (A file's time can be a few milliseconds behind the clock; what
    // changed that early in the build was read after it.)
    let start = nanos(started);
    let settled = |p: &Path| stamp(p).filter(|s| s.1 < recent);

    // Not what the job wrote itself, nor its previous output (hyperxmp
    // reads its size).
    let output = normalize(output);
    let mut seen: std::collections::HashSet<PathBuf> = r
        .written
        .iter()
        .map(|(p, _)| p.clone())
        .chain(r.lua_written.iter().cloned())
        .chain([output])
        .collect();
    let mut out = Vec::new();
    for (p, h) in &r.read {
        // A file read that is gone was a temporary one of this build's
        // (minted's).
        if (h.is_none() || p.exists()) && seen.insert(p.clone()) {
            out.push(Input {
                stamp: settled(p),
                hash: *h,
                absent: h.is_none(),
                path: p.clone(),
            });
        }
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let given: Vec<PathBuf> = beside_document(args).iter().map(|p| normalize(p)).collect();
    for p in r.watched.iter().chain(&r.lua_read).chain(&given) {
        let p = normalize(p);
        if !seen.insert(p.clone()) {
            continue;
        }
        let now = stamp(&p);
        if now.is_none() && !given.contains(&p) {
            continue;
        }
        if now.is_some_and(|s| s.1 >= start) {
            if report::config().verbose {
                eprintln!(
                    "retex: {} changed during the build: the next one is complete",
                    p.display()
                );
            }
            return None;
        }
        // The fonts of the TeX tree are compared by size and time only;
        // reading them would take longer than many builds.
        let hash = if p.starts_with(&cwd) || now.is_some_and(|s| s.1 >= recent) {
            hash(&p)
        } else {
            None
        };
        out.push(Input {
            stamp: settled(&p),
            hash,
            absent: now.is_none(),
            path: p,
        });
    }
    // The format, which this build may have made.
    out.extend(r.format.iter().map(|p| Input {
        path: normalize(p),
        stamp: stamp(p),
        hash: None,
        absent: false,
    }));
    Some(out)
}

/// The files that change a build without being read by its passes: the
/// project's settings, the index styles beside the document and the files
/// given with options.
fn beside_document(args: &Args) -> Vec<PathBuf> {
    let main = Path::new(args.rest.first().map_or("", String::as_str));
    let dir = match main.parent() {
        Some(d) if d != Path::new("") => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut out: Vec<PathBuf> = ["latexmkrc", ".latexmkrc", "00README.json"]
        .iter()
        .map(|n| dir.join(n))
        .collect();
    out.extend(
        [&args.css, &args.lua_init, &args.output_intent]
            .into_iter()
            .flatten()
            .map(PathBuf::from),
    );
    out.extend(
        std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e == "ist" || e == "xdy" || e == "mst")
            }),
    );
    out
}

impl Input {
    /// Whether the file is not as the build read it.
    fn changed(&self) -> bool {
        let now = stamp(&self.path);
        if self.absent {
            return now.is_some();
        }
        match (now, self.stamp, self.hash) {
            (None, _, _) => true,
            (Some(n), Some(s), _) if n == s => false,
            (Some(_), _, Some(h)) => hash(&self.path) != Some(h),
            _ => true,
        }
    }
}

impl Record {
    fn encode(&self) -> Vec<u8> {
        let stamp = |e: &mut Enc, s: &Stamp| {
            e.u64(s.0);
            e.u64(s.1);
        };
        let mut e = Enc(MAGIC.to_vec());
        e.u64(self.key);
        e.u64(self.inputs.len() as u64);
        for i in &self.inputs {
            e.path(&i.path);
            e.opt(&i.stamp, stamp);
            e.opt(&i.hash, |e, h| e.u64(*h));
            e.0.push(u8::from(i.absent));
        }
        e.str(&self.output.0);
        e.u64(u64::from(self.output.1));
        e.u64(self.output.2);
        stamp(&mut e, &self.stamp);
        e.u64(self.beside.len() as u64);
        for p in &self.beside {
            e.path(p);
        }
        e.str(&self.log);
        e.opt(&self.identity, |e, s| e.str(s));
        e.diagnostics(&self.diagnostics);
        e.diagnostics(&self.tools);
        e.0
    }

    fn decode(data: &[u8]) -> Option<Record> {
        let stamp = |d: &mut Dec| Some((d.u64()?, d.u64()?));
        let mut d = Dec(data.strip_prefix(MAGIC)?);
        Some(Record {
            key: d.u64()?,
            inputs: d.vec(|d| {
                Some(Input {
                    path: d.path()?,
                    stamp: d.opt(stamp)?,
                    hash: d.opt(Dec::u64)?,
                    absent: d.u8()? != 0,
                })
            })?,
            output: (d.str()?, u32::try_from(d.u64()?).ok()?, d.u64()?),
            stamp: stamp(&mut d)?,
            beside: d.vec(Dec::path)?,
            log: d.str()?,
            identity: d.opt(Dec::str)?,
            diagnostics: d.diagnostics()?,
            tools: d.diagnostics()?,
        })
    }
}
