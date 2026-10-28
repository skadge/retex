//! `cargo xtask index`: the differential test harness of makeindex.
//!
//! The cases ([`cases`]) are runs of makeindex on input files: hand-written
//! ones, generated ones, every installed style, and the `.idx` and `.glo`
//! files of corpus documents (compiled once with lualatex). Each runs with
//! the installed `makeindex` for the reference outputs (cached, keyed by
//! its version and a hash of the inputs) and with a candidate, by default
//! retex-index's `makeindex` example; the output files, the transcripts
//! (without their banner), the terminal output and the exit statuses are
//! compared. Results go to `target/index/results.json`; the gate is that
//! no case passing in `bench/index-baseline.json` fails.
//!
//! See `docs/manual/chapters/testing.tex`.

mod cases;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use crate::corpus;
use crate::util::{self, Args, Result};
use cases::Case;

const USAGE: &str = "usage: cargo xtask index <command> [PATTERN...] [options]

commands:
  sets                    the sets of cases and what they cover
  list                    the cases (id, origin)
  prepare                 compile the corpus documents for their .idx files (lualatex)
  ref                     run makeindex for the reference outputs (cached)
  run                     reference, run the candidate and compare

options:
  --set S                 cases of the sets matching S (wildcards; S,T for several)
  -j N                    parallel runs (default 2)
  --self                  the candidate is makeindex itself (self-test)
  --candidate CMD         the candidate (run as CMD ARGS in the run directory)
  --fresh                 run makeindex again, ignoring the cache
  --keep                  keep the run directories of failing cases
  --results FILE          where results go (default target/index/results.json)
  --compare FILE          the baseline (default bench/index-baseline.json)
  --save-baseline         write the results as the baseline

PATTERN is a wildcard pattern (*, ?) matched against case ids (SET/NAME).
The default candidate is retex-index's makeindex example (built in release
mode). The cache is $RETEX_INDEX_DIR, else index/ in the corpus cache.";

/// Where the harness keeps its files.
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    fn new() -> Self {
        let root = std::env::var_os("RETEX_INDEX_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| corpus::cache_dir().join("index"));
        Layout { root }
    }

    /// The files collected from a corpus document's compilation.
    fn build_dir(&self, entry: &str) -> PathBuf {
        self.root.join("build").join(entry)
    }

    /// A case's reference outputs.
    fn ref_dir(&self, id: &str) -> PathBuf {
        self.root.join("ref").join(id)
    }

    /// Where a run happens.
    fn work_dir(&self, id: &str) -> PathBuf {
        self.root.join("work").join(id)
    }
}

/// FNV-1a over length-prefixed items: cache keys, not security.
struct Hasher(u64);

impl Hasher {
    fn new() -> Self {
        Hasher(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, b: &[u8]) {
        for &x in (b.len() as u64).to_le_bytes().iter().chain(b) {
            self.0 = (self.0 ^ u64::from(x)).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn hex(&self) -> String {
        format!("{:016x}", self.0)
    }
}

/// Runs the command.
pub fn run(mut args: Args) -> Result<bool> {
    let root = util::workspace_root();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut sets = Vec::new();
    while let Some(s) = args.value(&["--set"])? {
        sets.extend(s.split(',').map(str::to_owned));
    }
    let jobs = args.parsed::<usize>(&["-j", "--jobs"])?.unwrap_or(2).max(1);
    let self_test = args.flag("--self");
    let candidate = args.value(&["--candidate"])?;
    let fresh = args.flag("--fresh");
    let keep = args.flag("--keep");
    let results = args
        .value(&["--results"])?
        .map(|r| cwd.join(r))
        .unwrap_or_else(|| root.join("target/index/results.json"));
    let compare = args.value(&["--compare"])?.map(|c| cwd.join(c));
    let save_baseline = args.flag("--save-baseline");
    let mut words = args.positional()?;
    if words.is_empty() {
        return Err(USAGE.into());
    }
    let command = words.remove(0);
    match command.as_str() {
        "sets" => {
            for (name, what) in cases::SETS {
                println!("{name:14} {what}");
            }
            return Ok(true);
        }
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            return Ok(true);
        }
        "list" | "prepare" | "ref" | "run" => {}
        other => return Err(format!("unknown index command `{other}`\n\n{USAGE}")),
    }
    util::require_tools(&["kpsewhich"])?;
    let layout = Layout::new();
    let cases: Vec<Case> = cases::enumerate(&sets, &layout, jobs)?
        .into_iter()
        .filter(|c| words.is_empty() || words.iter().any(|w| util::wildcard_match(w, &c.id)))
        .collect();
    if command == "list" {
        for c in &cases {
            println!("{:44} {}  {}", c.id, c.args.join(" "), c.provenance);
        }
        println!("{} cases", cases.len());
        return Ok(true);
    }
    if command == "prepare" {
        println!("{} cases; cache {}", cases.len(), layout.root.display());
        return Ok(true);
    }
    util::require_tools(&["makeindex"])?;
    let version = makeindex_version();
    let candidate = if command == "run" {
        Some(if self_test {
            vec!["makeindex".to_owned()]
        } else if let Some(c) = candidate {
            let e = util::EngineCmd::parse(&c, &cwd)?;
            e.check_exists()?;
            std::iter::once(e.program).chain(e.args).collect()
        } else {
            vec![build_candidate()?]
        })
    } else {
        None
    };
    println!(
        "{} cases, {jobs} workers; cache {}",
        cases.len(),
        layout.root.display()
    );
    if let Some(c) = &candidate {
        println!("candidate: {}", c.join(" "));
    }
    let records = pipeline(
        &cases,
        &layout,
        &version,
        candidate.as_deref(),
        fresh,
        keep,
        jobs,
    );
    report(&records, candidate.is_some());
    let Some(candidate) = candidate else {
        return Ok(true);
    };
    let doc = json!({
        "makeindex": version,
        "candidate": candidate.join(" "),
        "cases": records.iter().map(Record::to_json).collect::<Vec<Value>>(),
    });
    let baseline_path = root.join("bench/index-baseline.json");
    let out_path = if save_baseline {
        baseline_path.clone()
    } else {
        results
    };
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    util::write_json(&out_path, &doc)?;
    println!("results written to {}", util::display_path(&out_path));
    if save_baseline {
        return Ok(true);
    }
    let baseline = compare.or(Some(baseline_path).filter(|p| p.is_file()));
    Ok(gate(&records, baseline.as_deref()))
}

/// The banner of the installed makeindex, part of the cache keys.
fn makeindex_version() -> String {
    let out = Command::new("makeindex")
        .arg("-q")
        .arg("/nonexistent")
        .output()
        .ok();
    let tl = Command::new("kpsewhich")
        .arg("-var-value=SELFAUTOPARENT")
        .output()
        .ok();
    format!(
        "{} {}",
        out.map(|o| String::from_utf8_lossy(&o.stderr)
            .lines()
            .next()
            .unwrap_or("")
            .to_owned())
            .unwrap_or_default(),
        tl.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default()
    )
}

/// Builds the makeindex example in release mode; returns its path.
fn build_candidate() -> Result<String> {
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--release",
            "-p",
            "retex-index",
            "--example",
            "makeindex",
        ])
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err("building the makeindex example failed".into());
    }
    let root = util::workspace_root();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(|t| root.join(t))
        .unwrap_or_else(|| root.join("target"));
    let exe = if cfg!(windows) {
        "makeindex.exe"
    } else {
        "makeindex"
    };
    Ok(target
        .join("release/examples")
        .join(exe)
        .to_string_lossy()
        .into_owned())
}

/// What a run of makeindex produced.
#[derive(Default)]
struct Outcome {
    code: Option<i32>,
    /// The files it wrote, by name.
    files: BTreeMap<String, Vec<u8>>,
    /// Its standard output and error.
    terminal: Vec<u8>,
}

/// Runs `program` with the case's arguments in `dir` (made afresh).
fn execute(case: &Case, program: &[String], dir: &Path) -> Result<Outcome> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, data) in &case.files {
        std::fs::write(dir.join(name), data).map_err(|e| e.to_string())?;
    }
    let log = dir.join(".terminal");
    let mut cmd = Command::new(&program[0]);
    cmd.args(&program[1..])
        .args(&case.args)
        .current_dir(dir)
        .env("LC_ALL", "C.UTF-8")
        .env_remove("INDEXSTYLE");
    let outcome = util::run_logged(&mut cmd, &log, Duration::from_secs(60))?;
    let mut out = Outcome {
        code: outcome.status.and_then(|s| s.code()),
        terminal: std::fs::read(&log).unwrap_or_default(),
        ..Default::default()
    };
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == ".terminal" || case.files.contains_key(&name) {
            continue;
        }
        out.files
            .insert(name, std::fs::read(e.path()).unwrap_or_default());
    }
    Ok(out)
}

/// The reference outputs, from the cache or a run of makeindex.
fn reference(case: &Case, layout: &Layout, version: &str, fresh: bool) -> Result<Outcome> {
    let mut h = Hasher::new();
    h.bytes(version.as_bytes());
    for a in &case.args {
        h.bytes(a.as_bytes());
    }
    for (n, d) in &case.files {
        h.bytes(n.as_bytes());
        h.bytes(d);
    }
    let key = h.hex();
    let dir = layout.ref_dir(&case.id);
    let meta = dir.join("meta.json");
    if !fresh
        && let Some(m) = util::read_json(&meta)
        && m.get("key").and_then(Value::as_str) == Some(key.as_str())
    {
        let mut out = Outcome {
            code: m.get("code").and_then(Value::as_i64).map(|c| c as i32),
            terminal: std::fs::read(dir.join("terminal")).unwrap_or_default(),
            ..Default::default()
        };
        for name in m
            .get("files")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = name.as_str().unwrap_or_default();
            out.files.insert(
                name.to_owned(),
                std::fs::read(dir.join("out").join(name)).unwrap_or_default(),
            );
        }
        return Ok(out);
    }
    let work = layout.work_dir(&format!("ref/{}", case.id));
    let out = execute(case, &["makeindex".to_owned()], &work)?;
    let _ = std::fs::remove_dir_all(&work);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("out")).map_err(|e| e.to_string())?;
    for (n, d) in &out.files {
        std::fs::write(dir.join("out").join(n), d).map_err(|e| e.to_string())?;
    }
    std::fs::write(dir.join("terminal"), &out.terminal).map_err(|e| e.to_string())?;
    util::write_json(
        &meta,
        &json!({"key": key, "code": out.code, "files": out.files.keys().collect::<Vec<_>>()}),
    )?;
    Ok(out)
}

/// The transcript's name in a case: `-t`, else the first input's base name
/// with `.ilg`.
fn transcript_name(case: &Case) -> Option<String> {
    let mut it = case.args.iter();
    let mut input = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "-t" => return it.next().cloned(),
            "-s" | "-o" | "-p" => {
                it.next();
            }
            _ if a.starts_with('-') => {}
            _ => {
                input.get_or_insert(a.clone());
            }
        }
    }
    let input = input?;
    let base = match input.rfind('.') {
        Some(i) if !input[i..].contains('/') => &input[..i],
        _ => &input,
    };
    Some(format!("{base}.ilg"))
}

/// Without the banner line (`This is makeindex, version 2.17 [...]`),
/// which names the build.
fn without_banner(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for line in data.split_inclusive(|&c| c == b'\n') {
        if !line.starts_with(b"This is makeindex, version") {
            out.extend_from_slice(line);
        }
    }
    out
}

/// How a candidate's outcome compares with the reference.
struct Comparison {
    /// The output files (but the transcript) are the same.
    files_same: bool,
    /// The transcripts are the same, without their banners.
    log_same: bool,
    /// The terminal outputs are the same, without banners.
    terminal_same: bool,
    exit_same: bool,
    note: String,
}

impl Comparison {
    fn pass(&self) -> bool {
        self.files_same && self.log_same && self.terminal_same && self.exit_same
    }
}

fn compare(case: &Case, r: &Outcome, c: &Outcome) -> Comparison {
    let ilg = transcript_name(case).unwrap_or_default();
    let names: std::collections::BTreeSet<&String> = r.files.keys().chain(c.files.keys()).collect();
    let mut files_same = true;
    let mut log_same = true;
    let mut notes = Vec::new();
    for n in names {
        let (a, b) = (r.files.get(n), c.files.get(n));
        if *n == ilg {
            let same = a.map(|a| without_banner(a)) == b.map(|b| without_banner(b));
            if !same {
                log_same = false;
                notes.push(format!("{n} differs"));
            }
        } else if a != b {
            files_same = false;
            notes.push(match (a, b) {
                (None, _) => format!("{n} not written by makeindex"),
                (_, None) => format!("{n} missing"),
                _ => format!("{n} differs"),
            });
        }
    }
    let terminal_same = without_banner(&r.terminal) == without_banner(&c.terminal);
    if !terminal_same {
        notes.push("terminal output differs".into());
    }
    let exit_same = r.code == c.code;
    if !exit_same {
        notes.push(format!("exit {:?}, makeindex {:?}", c.code, r.code));
    }
    Comparison {
        files_same,
        log_same,
        terminal_same,
        exit_same,
        note: notes.join("; "),
    }
}

/// The outcome of one case.
struct Record {
    id: String,
    /// `reference`, `pass`, `fail` or `error`.
    status: &'static str,
    note: String,
    ref_code: Option<i32>,
    cmp: Option<Comparison>,
}

impl Record {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "status": self.status,
            "files": self.cmp.as_ref().map(|c| c.files_same),
            "log": self.cmp.as_ref().map(|c| c.log_same),
            "terminal": self.cmp.as_ref().map(|c| c.terminal_same),
            "exit": self.cmp.as_ref().map(|c| c.exit_same),
            "ref_exit": self.ref_code,
            "note": self.note,
        })
    }
}

fn pipeline(
    cases: &[Case],
    layout: &Layout,
    version: &str,
    candidate: Option<&[String]>,
    fresh: bool,
    keep: bool,
    jobs: usize,
) -> Vec<Record> {
    let queue = Mutex::new(cases.iter().rev().collect::<Vec<_>>());
    let records = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let Some(case) = queue.lock().expect("queue").pop() else {
                        break;
                    };
                    let r = one(case, layout, version, candidate, fresh, keep);
                    if r.status == "fail" || r.status == "error" {
                        println!("{} {}: {}", r.status, r.id, r.note);
                    }
                    records.lock().expect("records").push(r);
                }
            });
        }
    });
    let mut records = records.into_inner().expect("records");
    records.sort_by(|a, b| a.id.cmp(&b.id));
    records
}

fn one(
    case: &Case,
    layout: &Layout,
    version: &str,
    candidate: Option<&[String]>,
    fresh: bool,
    keep: bool,
) -> Record {
    let mut rec = Record {
        id: case.id.clone(),
        status: "reference",
        note: String::new(),
        ref_code: None,
        cmp: None,
    };
    let r = match reference(case, layout, version, fresh) {
        Ok(r) => r,
        Err(e) => {
            rec.status = "error";
            rec.note = format!("reference: {e}");
            return rec;
        }
    };
    rec.ref_code = r.code;
    let Some(candidate) = candidate else {
        return rec;
    };
    let work = layout.work_dir(&format!("run/{}", case.id));
    let c = match execute(case, candidate, &work) {
        Ok(c) => c,
        Err(e) => {
            rec.status = "error";
            rec.note = e;
            return rec;
        }
    };
    let cmp = compare(case, &r, &c);
    rec.status = if cmp.pass() { "pass" } else { "fail" };
    rec.note = cmp.note.clone();
    if rec.status == "pass" || !keep {
        let _ = std::fs::remove_dir_all(&work);
    }
    rec.cmp = Some(cmp);
    rec
}

/// Prints the summary table, per set.
fn report(records: &[Record], ran: bool) {
    #[derive(Default)]
    struct Row {
        cases: usize,
        ref_fatal: usize,
        pass: usize,
        files: usize,
        log: usize,
        other: usize,
        error: usize,
    }
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    for r in records {
        let set = r.id.split('/').next().unwrap_or("").to_owned();
        for key in [set, "total".to_owned()] {
            let row = rows.entry(key).or_default();
            row.cases += 1;
            row.ref_fatal += usize::from(r.ref_code.is_some_and(|c| c != 0));
            match r.status {
                "pass" => row.pass += 1,
                "error" => row.error += 1,
                "fail" => {
                    let c = r.cmp.as_ref().expect("comparison");
                    if !c.files_same {
                        row.files += 1;
                    } else if !c.log_same {
                        row.log += 1;
                    } else {
                        row.other += 1;
                    }
                }
                _ => {}
            }
        }
    }
    println!();
    print!("{:14} {:>6} {:>7}", "set", "cases", "fatal");
    if ran {
        print!(
            " {:>6} {:>9} {:>8} {:>7} {:>6} {:>7}",
            "pass", "ind diff", "log diff", "other", "error", "pass %"
        );
    }
    println!();
    let order: Vec<&str> = cases::SETS
        .iter()
        .map(|(s, _)| *s)
        .chain(["total"])
        .collect();
    for name in order {
        let Some(r) = rows.get(name) else { continue };
        print!("{name:14} {:>6} {:>7}", r.cases, r.ref_fatal);
        if ran {
            print!(
                " {:>6} {:>9} {:>8} {:>7} {:>6} {:>6.1}%",
                r.pass,
                r.files,
                r.log,
                r.other,
                r.error,
                100.0 * r.pass as f64 / r.cases.max(1) as f64
            );
        }
        println!();
    }
    println!("(fatal: makeindex exits with 1; ind diff: an output file differs; log diff: only");
    println!("the transcript; other: only the terminal output or the exit status)");
}

/// The gate: nothing that passed in the baseline fails now.
fn gate(records: &[Record], baseline: Option<&Path>) -> bool {
    let Some(path) = baseline else {
        println!("no baseline to compare with");
        return true;
    };
    let Some(doc) = util::read_json(path) else {
        println!("cannot read the baseline {}", path.display());
        return false;
    };
    let passed: HashSet<String> = doc
        .get("cases")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|c| c.get("status").and_then(Value::as_str) == Some("pass"))
        .filter_map(|c| c.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let regressed: Vec<&Record> = records
        .iter()
        .filter(|r| r.status != "pass" && passed.contains(&r.id))
        .collect();
    let newly = records
        .iter()
        .filter(|r| r.status == "pass" && !passed.contains(&r.id))
        .count();
    for r in &regressed {
        println!("regressed: {} ({}) {}", r.id, r.status, r.note);
    }
    println!(
        "against {}: {} regressed, {newly} newly passing",
        util::display_path(path),
        regressed.len()
    );
    regressed.is_empty()
}

/// The cases of the corpus: each `.idx` and `.glo` file a document's
/// compilation writes. Documents are compiled once (lualatex, one pass
/// with `-draftmode`); the files are kept in the cache's `build/`
/// directory, keyed by the entry's archive and lualatex's version.
pub fn corpus_cases(layout: &Layout, jobs: usize) -> Result<Vec<Case>> {
    let entries = cases::corpus_entries()?;
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    util::require_tools(&["lualatex"])?;
    let lualatex = Command::new("lualatex")
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .map(str::to_owned)
        })
        .unwrap_or_default();
    let queue = Mutex::new(entries.iter().collect::<Vec<_>>());
    let found = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let Some((e, dir)) = queue.lock().expect("queue").pop() else {
                        break;
                    };
                    match collect(e, dir, layout, &lualatex) {
                        Ok(cs) => found.lock().expect("found").extend(cs),
                        Err(err) => println!("corpus entry {}: {err}", e.name),
                    }
                }
            });
        }
    });
    let mut cases = found.into_inner().expect("found");
    cases.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(cases)
}

/// The cases of one corpus entry, compiling it if needed.
fn collect(e: &corpus::Entry, dir: &Path, layout: &Layout, lualatex: &str) -> Result<Vec<Case>> {
    let build = layout.build_dir(&e.name);
    let key = format!("{} {} {}\n", e.sha256, e.main, lualatex);
    let stamp = build.join(".key");
    if std::fs::read_to_string(&stamp).ok().as_deref() != Some(key.as_str()) {
        compile(e, dir, &build)?;
        std::fs::write(&stamp, &key).map_err(|e| e.to_string())?;
    }
    let info = std::fs::read_to_string(build.join(".info")).unwrap_or_default();
    let doc = info.lines().any(|l| l == "doc");
    let main_text = std::fs::read_to_string(dir.join(&e.main)).unwrap_or_default();
    let mut cases = Vec::new();
    let mut names: Vec<String> = std::fs::read_dir(&build)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in &names {
        let Some((stem, ext)) = name.rsplit_once('.') else {
            continue;
        };
        if ext != "idx" && ext != "glo" {
            continue;
        }
        let data = std::fs::read(build.join(name)).map_err(|e| e.to_string())?;
        if data.is_empty() {
            continue;
        }
        let mut files = BTreeMap::new();
        files.insert(name.clone(), data);
        let mut args = Vec::new();
        let style = |s: &str, files: &mut BTreeMap<String, Vec<u8>>, args: &mut Vec<String>| {
            let local = build.join(s);
            let data = std::fs::read(&local)
                .ok()
                .or_else(|| cases::kpsewhich(s).and_then(|p| std::fs::read(p).ok()));
            if let Some(d) = data {
                files.insert(s.to_owned(), d);
                args.push("-s".to_owned());
                args.push(s.to_owned());
            }
        };
        if ext == "glo" {
            if names.contains(&format!("{stem}.ist")) {
                // The glossaries package writes its own style.
                style(&format!("{stem}.ist"), &mut files, &mut args);
            } else if doc {
                style("gglo.ist", &mut files, &mut args);
            } else {
                continue;
            }
            args.push("-o".to_owned());
            args.push(format!("{stem}.gls"));
        } else if doc {
            style("gind.ist", &mut files, &mut args);
        } else if let Some(s) = imakeidx_style(&main_text, stem, &e.main) {
            style(&s, &mut files, &mut args);
        }
        args.push(name.clone());
        cases.push(Case {
            id: format!("index-corpus/{}/{name}", e.name),
            provenance: format!("corpus entry {} ({})", e.name, e.source),
            args,
            files,
        });
    }
    Ok(cases)
}

/// The style imakeidx runs makeindex with for the index `stem`: the `-s`
/// of the `options` of its `\makeindex[...]` (`name=` selects the index,
/// none the main one).
fn imakeidx_style(text: &str, stem: &str, main: &str) -> Option<String> {
    let job = Path::new(main).file_stem()?.to_string_lossy().into_owned();
    let mut rest = text;
    while let Some(i) = rest.find("\\makeindex[") {
        rest = &rest[i + 11..];
        let end = rest.find(']')?;
        let opts = &rest[..end];
        let name = opts
            .split(',')
            .find_map(|o| {
                o.trim()
                    .strip_prefix("name")
                    .map(|v| v.trim_start_matches([' ', '=']).trim())
            })
            .unwrap_or(&job);
        if name != stem {
            continue;
        }
        let o = opts.split("options").nth(1)?;
        let mut words = o.trim_start_matches([' ', '=']).split_whitespace();
        while let Some(w) = words.next() {
            if w == "-s" {
                return words
                    .next()
                    .map(|s| s.trim_matches(|c| c == ',' || c == '}').to_owned());
            }
        }
    }
    None
}

/// Compiles an entry's document once and keeps its `.idx`, `.glo` and
/// `.ist` files in `build`.
fn compile(e: &corpus::Entry, dir: &Path, build: &Path) -> Result<()> {
    let main = dir.join(&e.main);
    let tmp = util::TempDir::new(&format!("index-{}", e.name), false)?;
    let parent = main.parent().ok_or("no parent directory")?;
    util::copy_support_files(parent, tmp.path())?;
    let file = main.file_name().ok_or("no file name")?;
    let mut cmd = Command::new("lualatex");
    cmd.args(["-interaction=nonstopmode", "-draftmode", "-recorder"])
        .arg(file)
        .current_dir(tmp.path())
        .env("TEXMF_OUTPUT_DIRECTORY", tmp.path());
    util::deterministic_env(&mut cmd);
    let log = tmp.path().join(".xtask-terminal");
    util::run_logged(&mut cmd, &log, cases::COMPILE_TIMEOUT)?;
    let _ = std::fs::remove_dir_all(build);
    std::fs::create_dir_all(build).map_err(|e| e.to_string())?;
    let stem = Path::new(file)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let fls = std::fs::read_to_string(tmp.path().join(format!("{stem}.fls"))).unwrap_or_default();
    let doc = fls.lines().any(|l| {
        l.starts_with("INPUT ") && (l.ends_with("/doc.sty") || l.ends_with("/doc-2016.sty"))
    });
    std::fs::write(build.join(".info"), if doc { "doc\n" } else { "" })
        .map_err(|e| e.to_string())?;
    for f in std::fs::read_dir(tmp.path())
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.ends_with(".idx") || name.ends_with(".glo") || name.ends_with(".ist") {
            let _ = std::fs::copy(f.path(), build.join(&name));
        }
    }
    Ok(())
}
