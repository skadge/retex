//! `cargo xtask bib`: the differential test harness of BibTeX and biber.
//!
//! The cases ([`cases`]) are prepared into the cache ([`prepare`]), run
//! with the installed `bibtex` and `biber` for the reference outputs
//! (cached, keyed by the program's version and a hash of the inputs) and
//! with a candidate, by default retex-bib's `bibtool` example; the `.bbl`
//! files, the exit statuses and the normalized warnings and errors of the
//! logs are compared ([`run`]). Results go to `target/bib/results.json`;
//! the gate is that no case passing in `bench/bib-baseline.json` fails.
//!
//! See `docs/manual/chapters/testing.tex`.

mod cases;
mod collation;
mod prepare;
mod run;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use crate::corpus;
use crate::util::{self, Args, Result};
use cases::{Def, Kpse, Tool};
use prepare::Case;

const USAGE: &str = "usage: cargo xtask bib <command> [PATTERN...] [options]

commands:
  sets                    the sets of cases and what they cover
  list                    the cases (id, tool, origin)
  prepare                 materialize the cases in the cache (lualatex for biber cases)
  ref                     prepare, and run bibtex/biber for the reference outputs (cached)
  run                     prepare, reference, run the candidate and compare
  collation-data          regenerate retex-bib's collation tables [--from DIR]

options:
  --set S                 cases of the sets matching S (repeatable, wildcards)
  --tool bibtex|biber     cases of one program
  -j N                    parallel runs (default 2)
  --self                  the candidate is the reference program itself (self-test)
  --bibtex CMD            the candidate for BibTeX cases (run as CMD [OPTIONS] JOB)
  --biber CMD             the candidate for biber cases
  --fresh                 run the reference programs again, ignoring the cache
  --timeout SECS          limit of each run (default 120; lualatex 300)
  --keep                  keep the run directories of failing cases
  --results FILE          where results go (default target/bib/results.json)
  --compare FILE          the baseline (default bench/bib-baseline.json)
  --save-baseline         write the results as the baseline

PATTERN is a wildcard pattern (*, ?) matched against case ids (SET/NAME).
The default candidate is retex-bib's bibtool example (built in release
mode). The cache is $RETEX_BIB_DIR, else bib/ in the corpus cache.";

/// Where the harness keeps its files.
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    fn new() -> Self {
        let root = std::env::var_os("RETEX_BIB_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| corpus::cache_dir().join("bib"));
        Layout { root }
    }

    /// A prepared case's inputs.
    pub fn case_dir(&self, id: &str) -> PathBuf {
        self.root.join("cases").join(id)
    }

    /// Where a biber case's document is compiled.
    pub fn build_dir(&self, id: &str) -> PathBuf {
        self.root.join("build").join(id)
    }

    /// A case's reference outputs.
    pub fn ref_dir(&self, id: &str) -> PathBuf {
        self.root.join("ref").join(id)
    }

    /// Where a run happens.
    pub fn work_dir(&self, id: &str) -> PathBuf {
        self.root.join("work").join(id)
    }

    /// The empty home directory of biber runs.
    pub fn home(&self) -> PathBuf {
        self.root.join("home")
    }
}

/// FNV-1a (64 bits) over length-prefixed items: cache keys, not security.
pub struct Hasher(u64);

impl Hasher {
    pub fn new() -> Self {
        Hasher(0xcbf2_9ce4_8422_2325)
    }

    fn raw(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ u64::from(x)).wrapping_mul(0x100_0000_01b3);
        }
    }

    pub fn bytes(&mut self, b: &[u8]) {
        self.raw(&(b.len() as u64).to_le_bytes());
        self.raw(b);
    }

    pub fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    pub fn hex(&self) -> String {
        format!("{:016x}", self.0)
    }
}

/// Cases left out of runs, and why.
const SKIPPED: &[(&str, &str)] = &[(
    "biber-examples/95-customlists",
    "biber makes up random keys for the entries a source map creates ($MAPUNIQ)",
)];

#[derive(PartialEq, PartialOrd, Clone, Copy)]
enum Stage {
    Prepare,
    Reference,
    Run,
}

/// Runs the command.
pub fn run(mut args: Args) -> Result<bool> {
    if args.flag("collation-data") {
        return collation::run(args);
    }
    let root = util::workspace_root();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut sets = Vec::new();
    while let Some(s) = args.value(&["--set"])? {
        sets.push(s);
    }
    let tool = args
        .value(&["--tool"])?
        .map(|t| Tool::parse(&t))
        .transpose()?;
    let jobs = args.parsed::<usize>(&["-j", "--jobs"])?.unwrap_or(2).max(1);
    let self_test = args.flag("--self");
    let bibtex_cmd = args.value(&["--bibtex"])?;
    let biber_cmd = args.value(&["--biber"])?;
    let fresh = args.flag("--fresh");
    let timeout = Duration::from_secs(args.parsed::<u64>(&["--timeout"])?.unwrap_or(120));
    let keep = args.flag("--keep");
    let results = args
        .value(&["--results"])?
        .map(|r| cwd.join(r))
        .unwrap_or_else(|| root.join("target/bib/results.json"));
    let compare = args.value(&["--compare"])?.map(|c| cwd.join(c));
    let save_baseline = args.flag("--save-baseline");
    let mut words = args.positional()?;
    if words.is_empty() {
        return Err(USAGE.into());
    }
    let command = words.remove(0);
    let stage = match command.as_str() {
        "sets" => {
            for (name, what) in cases::SETS {
                println!("{name:16} {what}");
            }
            return Ok(true);
        }
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            return Ok(true);
        }
        "list" => None,
        "prepare" => Some(Stage::Prepare),
        "ref" => Some(Stage::Reference),
        "run" => Some(Stage::Run),
        other => return Err(format!("unknown bib command `{other}`\n\n{USAGE}")),
    };
    util::require_tools(&["kpsewhich"])?;
    let defs: Vec<Def> = cases::enumerate(&sets)?
        .into_iter()
        .filter(|d| tool.is_none_or(|t| d.tool == t))
        .filter(|d| words.is_empty() || words.iter().any(|w| util::wildcard_match(w, &d.id)))
        .collect();
    let Some(stage) = stage else {
        for d in &defs {
            println!("{:48} {:6}  {}", d.id, d.tool.name(), d.provenance);
        }
        println!("{} cases", defs.len());
        return Ok(true);
    };
    if defs.is_empty() {
        return Err("no cases selected".into());
    }
    let need_biber = defs.iter().any(|d| d.tool == Tool::Biber);
    let need_bibtex = defs.iter().any(|d| d.tool == Tool::Bibtex);
    if need_biber {
        util::require_tools(&["lualatex"])?;
    }
    if stage >= Stage::Reference {
        if need_bibtex {
            util::require_tools(&["bibtex"])?;
        }
        if need_biber {
            util::require_tools(&["biber"])?;
        }
    }
    let candidate = if stage == Stage::Run {
        Some(Candidate::resolve(
            self_test,
            bibtex_cmd,
            biber_cmd,
            &cwd,
            need_bibtex,
            need_biber,
        )?)
    } else {
        None
    };
    let layout = Layout::new();
    let versions = Versions::probe(need_bibtex, need_biber);
    println!(
        "{} cases, {jobs} workers; cache {}",
        defs.len(),
        layout.root.display()
    );
    if let Some(c) = &candidate {
        println!("candidate: {}", c.describe());
    }
    let opts = Options {
        stage,
        timeout,
        fresh,
        keep,
    };
    let records = pipeline(&defs, &layout, &versions, candidate.as_ref(), &opts, jobs);
    report(&records, stage);
    if stage < Stage::Run {
        return Ok(true);
    }
    let candidate = candidate.expect("candidate");
    let doc = json!({
        "bibtex": versions.bibtex,
        "biber": versions.biber,
        "candidate": candidate.describe(),
        "cases": records.iter().map(Record::to_json).collect::<Vec<Value>>(),
    });
    let baseline_path = root.join("bench/bib-baseline.json");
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

/// The versions of the programs, part of the cache keys.
struct Versions {
    bibtex: String,
    biber: String,
    latex: String,
}

impl Versions {
    fn probe(bibtex: bool, biber: bool) -> Self {
        let first_line = |prog: &str| {
            Command::new(prog)
                .arg("--version")
                .output()
                .ok()
                .and_then(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .next()
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "(unknown)".into())
        };
        let latex = if biber {
            // biblatex writes the .bcf file: its version matters too.
            let mut h = Hasher::new();
            if let Some(p) = Kpse::default().find("biblatex.sty") {
                h.bytes(&std::fs::read(p).unwrap_or_default());
            }
            format!("{} biblatex:{}", first_line("lualatex"), h.hex())
        } else {
            String::new()
        };
        Versions {
            bibtex: if bibtex {
                first_line("bibtex")
            } else {
                String::new()
            },
            biber: if biber {
                first_line("biber")
            } else {
                String::new()
            },
            latex,
        }
    }

    fn of(&self, tool: Tool) -> &str {
        match tool {
            Tool::Bibtex => &self.bibtex,
            Tool::Biber => &self.biber,
        }
    }
}

/// The program run as the candidate, per tool.
struct Candidate {
    bibtex: Vec<String>,
    biber: Vec<String>,
}

impl Candidate {
    fn resolve(
        self_test: bool,
        bibtex: Option<String>,
        biber: Option<String>,
        cwd: &Path,
        need_bibtex: bool,
        need_biber: bool,
    ) -> Result<Self> {
        let words = |spec: &str| -> Result<Vec<String>> {
            let e = util::EngineCmd::parse(spec, cwd)?;
            e.check_exists()?;
            Ok(std::iter::once(e.program).chain(e.args).collect())
        };
        let mut bibtool = None;
        let mut default = |tool: &str| -> Result<Vec<String>> {
            if self_test {
                return Ok(vec![tool.to_owned()]);
            }
            if bibtool.is_none() {
                bibtool = Some(build_bibtool()?);
            }
            Ok(vec![bibtool.clone().expect("bibtool"), tool.to_owned()])
        };
        let bibtex = match bibtex {
            Some(s) => words(&s)?,
            None if need_bibtex => default("bibtex")?,
            None => Vec::new(),
        };
        let biber = match biber {
            Some(s) => words(&s)?,
            None if need_biber => default("biber")?,
            None => Vec::new(),
        };
        Ok(Candidate { bibtex, biber })
    }

    fn of(&self, tool: Tool) -> &[String] {
        match tool {
            Tool::Bibtex => &self.bibtex,
            Tool::Biber => &self.biber,
        }
    }

    fn describe(&self) -> String {
        [("bibtex", &self.bibtex), ("biber", &self.biber)]
            .iter()
            .filter(|(_, c)| !c.is_empty())
            .map(|(t, c)| format!("{t}: {}", c.join(" ")))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Builds the bibtool example in release mode; returns its path.
fn build_bibtool() -> Result<String> {
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--release",
            "-p",
            "retex-bib",
            "--example",
            "bibtool",
        ])
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err("building bibtool failed".into());
    }
    let root = util::workspace_root();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(|t| root.join(t))
        .unwrap_or_else(|| root.join("target"));
    let exe = if cfg!(windows) {
        "bibtool.exe"
    } else {
        "bibtool"
    };
    Ok(target
        .join("release/examples")
        .join(exe)
        .to_string_lossy()
        .into_owned())
}

struct Options {
    stage: Stage,
    timeout: Duration,
    fresh: bool,
    keep: bool,
}

/// The outcome of one case.
struct Record {
    id: String,
    tool: Tool,
    /// `unprepared` (also skipped cases), `prepared`, `reference`,
    /// `pass`, `fail` or `error`.
    status: &'static str,
    note: String,
    ref_code: Option<i32>,
    ref_tool_error: bool,
    ref_has_bbl: bool,
    cmp: Option<run::Comparison>,
    cand_code: Option<i32>,
    elapsed: (f64, f64),
}

impl Record {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "tool": self.tool.name(),
            "status": self.status,
            "bbl": self.cmp.as_ref().map(|c| c.bbl_same),
            "log": self.cmp.as_ref().map(|c| c.log_same),
            "exit": self.cmp.as_ref().map(|c| c.exit_same),
            "ref_exit": self.ref_code,
            "exit_code": self.cand_code,
            "note": self.note,
        })
    }
}

fn pipeline(
    defs: &[Def],
    layout: &Layout,
    versions: &Versions,
    candidate: Option<&Candidate>,
    opts: &Options,
    jobs: usize,
) -> Vec<Record> {
    let kpse = Kpse::default();
    let queue = Mutex::new(defs.iter().rev().collect::<Vec<_>>());
    let records = Mutex::new(Vec::new());
    let done = Mutex::new(0usize);
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let Some(def) = queue.lock().expect("queue").pop() else {
                        break;
                    };
                    let r = one(def, layout, versions, candidate, opts, &kpse);
                    let mut n = done.lock().expect("done");
                    *n += 1;
                    if r.status != "pass" && r.status != "prepared" && r.status != "reference" {
                        println!("[{}/{}] {} {}: {}", *n, defs.len(), r.status, r.id, r.note);
                    } else if n.is_multiple_of(100) {
                        println!("[{}/{}]", *n, defs.len());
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
    def: &Def,
    layout: &Layout,
    versions: &Versions,
    candidate: Option<&Candidate>,
    opts: &Options,
    kpse: &Kpse,
) -> Record {
    let mut rec = Record {
        id: def.id.clone(),
        tool: def.tool,
        status: "unprepared",
        note: String::new(),
        ref_code: None,
        ref_tool_error: false,
        ref_has_bbl: false,
        cmp: None,
        cand_code: None,
        elapsed: (0.0, 0.0),
    };
    if let Some((_, why)) = SKIPPED.iter().find(|(id, _)| *id == def.id) {
        rec.note = format!("skipped: {why}");
        return rec;
    }
    let case: Case = match prepare::prepare(def, layout, &versions.latex, kpse) {
        Ok(c) => c,
        Err(e) => {
            rec.note = e;
            return rec;
        }
    };
    rec.status = "prepared";
    if opts.stage < Stage::Reference {
        return rec;
    }
    let reference = match run::reference(
        &case,
        layout,
        versions.of(def.tool),
        opts.timeout,
        opts.fresh,
    ) {
        Ok(r) => r,
        Err(e) => {
            rec.status = "error";
            rec.note = format!("reference: {e}");
            return rec;
        }
    };
    rec.status = "reference";
    rec.ref_code = reference.code;
    rec.ref_has_bbl = reference.bbl.is_some();
    rec.ref_tool_error = run::is_tool_error(def.tool, &reference);
    rec.elapsed.0 = reference.elapsed;
    if let Some(e) = &reference.error {
        rec.note = format!("reference: {e}");
    }
    let Some(candidate) = candidate else {
        return rec;
    };
    let work = layout.work_dir(&format!("run/{}", def.id));
    let out = run::execute(
        &case,
        candidate.of(def.tool),
        &work,
        &layout.home(),
        opts.timeout,
    );
    rec.cand_code = out.code;
    rec.elapsed.1 = out.elapsed;
    let cmp = run::compare(def.tool, &reference, &out);
    rec.status = if let Some(e) = &out.error {
        rec.note = e.clone();
        "error"
    } else if cmp.pass() {
        "pass"
    } else {
        rec.note = cmp.note.clone();
        "fail"
    };
    rec.cmp = Some(cmp);
    if rec.status == "pass" || !opts.keep {
        let _ = std::fs::remove_dir_all(&work);
    }
    rec
}

/// Prints the summary table, per set.
fn report(records: &[Record], stage: Stage) {
    #[derive(Default)]
    struct Row {
        cases: usize,
        unprepared: usize,
        tool_errors: usize,
        no_bbl: usize,
        pass: usize,
        bbl: usize,
        log: usize,
        exit: usize,
        error: usize,
    }
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    for r in records {
        let set = r.id.split('/').next().unwrap_or("").to_owned();
        for key in [set, "total".to_owned()] {
            let row = rows.entry(key).or_default();
            row.cases += 1;
            match r.status {
                "unprepared" => row.unprepared += 1,
                "error" => row.error += 1,
                "pass" => row.pass += 1,
                _ => {}
            }
            if r.status != "unprepared" && stage >= Stage::Reference {
                row.tool_errors += usize::from(r.ref_tool_error);
                row.no_bbl += usize::from(!r.ref_has_bbl && r.status != "error");
            }
            if let Some(c) = &r.cmp
                && r.status == "fail"
            {
                if !c.bbl_same {
                    row.bbl += 1;
                } else if !c.log_same {
                    row.log += 1;
                } else {
                    row.exit += 1;
                }
            }
        }
    }
    let order: Vec<&str> = cases::SETS
        .iter()
        .map(|(s, _)| *s)
        .chain(["total"])
        .collect();
    println!();
    print!("{:16} {:>6} {:>10}", "set", "cases", "skipped");
    if stage >= Stage::Reference {
        print!(" {:>11} {:>7}", "tool errors", "no .bbl");
    }
    if stage == Stage::Run {
        print!(
            " {:>6} {:>8} {:>8} {:>8} {:>6} {:>7}",
            "pass", "bbl diff", "log diff", "exit", "error", "pass %"
        );
    }
    println!();
    for name in order {
        let Some(r) = rows.get(name) else { continue };
        print!("{name:16} {:>6} {:>10}", r.cases, r.unprepared);
        if stage >= Stage::Reference {
            print!(" {:>11} {:>7}", r.tool_errors, r.no_bbl);
        }
        if stage == Stage::Run {
            let ran = r.cases - r.unprepared;
            print!(
                " {:>6} {:>8} {:>8} {:>8} {:>6} {:>6.1}%",
                r.pass,
                r.bbl,
                r.log,
                r.exit,
                r.error,
                100.0 * r.pass as f64 / ran.max(1) as f64
            );
        }
        println!();
    }
    println!("(skipped: left out on purpose, or the case could not be prepared)");
    if stage >= Stage::Reference {
        println!(
            "(tool errors: reference runs with BibTeX's exit status 2 or 3, biber's non-zero \
             status, or a time-out; error cases are expected among them)"
        );
    }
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
