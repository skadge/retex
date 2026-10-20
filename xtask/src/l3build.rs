//! Shared machinery of the l3build suites (`cargo xtask pgf`, `latex2e`,
//! `l3`): pinned checkouts, per-worker sandboxes, one `l3build check`
//! invocation per test, per-test results in JSON and the gate against the
//! real-luatex baseline.
//!
//! # Workers
//!
//! l3build keeps its sandbox in `build/` below the repository's main
//! directory (observed: `build/test` for the module's own configuration,
//! `build/test-CONFIG` for `CONFIG.lua`, and `build/local` for installed
//! dependencies, shared by all modules of a repository). Each of the `-j N`
//! workers has its own mirror of the checkout (`<work>/wK`, hard links). A
//! worker's first test of a module and configuration sets up the sandbox;
//! later ones pass `--rerun`, which skips that set-up (documented l3build
//! option), as in a sequential run. Tests are handed out in chunks of one
//! module and configuration, so that a worker sets a sandbox up once per
//! chunk.
//!
//! Every fact used here comes from the l3build manual, from the suites'
//! own configuration files, or from observing l3build as a black box.
//! l3build's Lua sources are not a permitted reference (see
//! CONTRIBUTING.md).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Value, json};

use crate::util::{self, Args, EngineCmd, Result};

/// One test of a suite.
#[derive(Clone, Debug)]
pub struct Test {
    /// Module directory relative to the checkout (`""` for the root).
    pub module: String,
    /// l3build configuration (`build` for the module's own `build.lua`).
    pub config: String,
    /// Test name (file name without `.lvt`/`.pvt`).
    pub name: String,
    /// Files the test writes with `filecontents` (literal names only).
    pub writes: Vec<String>,
}

impl Test {
    /// `config/name`, or `module/config/name` below the root.
    pub fn id(&self) -> String {
        if self.module.is_empty() {
            format!("{}/{}", self.config, self.name)
        } else {
            format!("{}/{}/{}", self.module, self.config, self.name)
        }
    }

    fn group(&self) -> (String, String) {
        (self.module.clone(), self.config.clone())
    }
}

/// Result of one test.
#[derive(Clone, Debug)]
struct Outcome {
    test: Test,
    status: &'static str,
    seconds: f64,
    reason: String,
}

/// Options common to the suite commands.
pub struct Common {
    /// `--baseline`: run the installed luatex.
    pub baseline: bool,
    /// The candidate engine (`None` with `--baseline`).
    pub engine: Option<EngineCmd>,
    /// `--filter REGEX`, matched against test ids.
    pub filter: Option<Regex>,
    /// `-j N`.
    pub jobs: usize,
    /// `--timeout SECS` per test.
    pub timeout: Duration,
    /// `--list`: print the selected tests and stop.
    pub list: bool,
    /// `--tl YEAR`: the revisions of that TeX Live, from
    /// `xtask/<suite>-tlYEAR.lock` (the engines and TeX tree are the
    /// ones on `PATH` and given with `--engine`).
    pub tl: Option<u32>,
}

impl Common {
    /// The name of the suite's lock, checkout and results: `suite`, or
    /// `suite-tlYEAR` with `--tl`.
    pub fn variant(&self, suite: &str) -> String {
        match self.tl {
            Some(year) => format!("{suite}-tl{year}"),
            None => suite.to_owned(),
        }
    }
}

/// Parses `--engine`, `--baseline`, `--filter`, `-j` and `--timeout`.
pub fn parse_common(mut args: Args, usage: &str) -> Result<Common> {
    let root = util::workspace_root();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let baseline = args.flag("--baseline");
    let list = args.flag("--list");
    let engine = args.value(&["--engine"])?;
    let filter = args
        .value(&["--filter"])?
        .map(|f| Regex::new(&f).map_err(|e| format!("--filter: {e}")))
        .transpose()?;
    let default_jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
    let jobs = args
        .parsed::<usize>(&["-j", "--jobs"])?
        .unwrap_or(default_jobs)
        .max(1);
    let timeout = args.parsed::<u64>(&["--timeout"])?.unwrap_or(1800);
    let tl = args.parsed::<u32>(&["--tl"])?;
    if !args.positional()?.is_empty() {
        return Err(usage.into());
    }
    if baseline && engine.is_some() {
        return Err("--baseline always uses the luatex on PATH; drop --engine".into());
    }
    let engine = if baseline || list {
        None
    } else {
        // l3build reads the log of one run, as luatex writes it, and does
        // its own reruns: retex runs in compatibility mode, single-pass.
        let e = match engine {
            // A retex binary given without its mode gets the same
            // arguments as the default (otherwise it would run in the
            // default output mode, with its own reruns).
            Some(spec) => {
                let mut e = EngineCmd::parse(&spec, &cwd)?;
                let name = std::path::Path::new(&e.program)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name.starts_with("retex") && !e.args.iter().any(|a| a.starts_with("--compat")) {
                    e.args
                        .extend(["--compat=lualatex".into(), "--passes=1".into()]);
                }
                e
            }
            None => EngineCmd {
                program: root.join("target/release/retex").to_string_lossy().into(),
                args: vec!["--compat=lualatex".into(), "--passes=1".into()],
            },
        };
        e.check_exists()?;
        Some(e)
    };
    Ok(Common {
        baseline,
        engine,
        filter,
        jobs,
        timeout: Duration::from_secs(timeout),
        list,
        tl,
    })
}

/// A pinned repository revision, from a `key = value` lock file.
pub struct Lock {
    /// All fields of the file.
    pub fields: HashMap<String, String>,
    path: PathBuf,
}

impl Lock {
    /// Reads a lock file (`#` starts a comment line).
    pub fn read(path: &Path) -> Result<Lock> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut fields = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                fields.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
        Ok(Lock {
            fields,
            path: path.to_path_buf(),
        })
    }

    /// A required field.
    pub fn get(&self, key: &str) -> Result<String> {
        self.fields
            .get(key)
            .cloned()
            .ok_or_else(|| format!("{}: missing `{key}`", self.path.display()))
    }

    /// The `repository` field.
    pub fn repository(&self) -> Result<String> {
        self.get("repository")
    }

    /// The `commit` field.
    pub fn commit(&self) -> Result<String> {
        self.get("commit")
    }
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Clones the repository into `dir` if needed and checks out the pinned
/// commit.
pub fn ensure_checkout(dir: &Path, repository: &str, commit: &str) -> Result<()> {
    if !dir.join(".git").exists() {
        println!("cloning {repository} into {}", util::display_path(dir));
        let parent = dir.parent().ok_or("bad target path")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let status = Command::new("git")
            .args(["clone", "--quiet", repository])
            .arg(dir)
            .status()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if !status.success() {
            return Err("git clone failed".into());
        }
    }
    if git(dir, &["rev-parse", "HEAD"]).ok().as_deref() != Some(commit) {
        if git(dir, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_err() {
            println!("fetching {repository}");
            git(dir, &["fetch", "--quiet", "origin"])?;
        }
        git(dir, &["checkout", "--quiet", "--detach", commit])?;
    }
    let dirty = git(dir, &["status", "--porcelain", "--untracked-files=no"])?;
    if !dirty.is_empty() {
        return Err(format!(
            "{} has local modifications; restore it with `git -C {} checkout .`",
            util::display_path(dir),
            dir.display()
        ));
    }
    Ok(())
}

/// How the engine is substituted for luatex.
pub enum EngineSetup {
    /// The l3build manual's `specialformats` table maps engine `luatex` to
    /// `<work>/engine.sh`, which puts `harness` first on `TEXINPUTS`. The
    /// suite runs `texlua <work>/l3build-engine.lua` (a driver that defines
    /// the table and then runs the installed `l3build.lua`).
    SpecialFormats { harness: PathBuf },
    /// Wrappers named `luahbtex` and `luatex` in `<work>/bin`, first on
    /// `PATH`. This also covers suites whose `build.lua` builds its own
    /// formats with `luatex -ini`/`luahbtex -ini` or replaces
    /// `specialformats`.
    PathWrappers,
}

/// A suite ready to run.
pub struct Suite {
    /// Command name (`pgf`, `latex2e`, `l3`, `babel`).
    pub command: &'static str,
    /// Results go to `bench/<name>-results.json`, the baseline to
    /// `bench/<name>-baseline.json` (the command name, or with `--tl`
    /// `<command>-tlYEAR`).
    pub name: String,
    /// The checkout.
    pub checkout: PathBuf,
    /// The pinned commit.
    pub commit: String,
    /// Fields recorded at the start of the JSON results.
    pub meta: serde_json::Map<String, Value>,
    /// All tests (before `--filter`).
    pub tests: Vec<Test>,
    /// Engine substitution.
    pub setup: EngineSetup,
    /// Extra environment for l3build.
    pub env: Vec<(String, String)>,
    /// Files written into every worker mirror (path relative to the
    /// checkout, contents), such as generated l3build configurations. The
    /// checkout itself is never modified.
    pub extra_files: Vec<(String, String)>,
    /// The largest number of consecutive tests of one module and
    /// configuration given to one worker.
    pub chunk: usize,
    /// Whether a worker may pass `--rerun` for a configuration it set up
    /// earlier although it ran other configurations of the module since
    /// (pgf); otherwise only directly after a test of the same group.
    pub rerun_across_configs: bool,
    /// Modules (relative to the checkout) installed into `build/local`
    /// with `l3build unpack` whenever a worker starts on a module. A
    /// sequential l3build run leaves their files there from the modules
    /// before (l3's `l3ldb` and `xcoffins` replace the default
    /// `checkdeps`, `l3kernel` and `l3backend`, and still need them).
    pub preinstall: Vec<String>,
}

/// Runs the suite; returns whether the gate passed (no test that passes
/// with the real luatex fails with the candidate).
pub fn run(suite: Suite, opts: Common) -> Result<bool> {
    let root = util::workspace_root();
    let Suite {
        command,
        name,
        checkout,
        commit,
        meta,
        mut tests,
        setup,
        env,
        extra_files,
        chunk,
        rerun_across_configs,
        preinstall,
    } = suite;
    if let Some(re) = &opts.filter {
        tests.retain(|t| re.is_match(&t.id()));
    }
    if tests.is_empty() {
        return Err("no tests selected".into());
    }
    if opts.list {
        for t in &tests {
            println!("{}", t.id());
        }
        println!("{} tests", tests.len());
        return Ok(true);
    }
    let results_path = root.join(format!(
        "bench/{name}-{}.json",
        if opts.baseline { "baseline" } else { "results" }
    ));
    let baseline_path = root.join(format!("bench/{name}-baseline.json"));
    let previous = util::read_json(&baseline_path);
    let durations: HashMap<String, f64> = test_entries(previous.as_ref())
        .map(|(id, t)| (id, t.get("seconds").and_then(Value::as_f64).unwrap_or(0.0)))
        .collect();
    let order: HashMap<String, usize> =
        tests.iter().enumerate().map(|(i, t)| (t.id(), i)).collect();
    let chunks = make_chunks(tests, &durations, opts.jobs, chunk);
    let total: usize = chunks.iter().map(Vec::len).sum();

    // One work directory per command: every run starts it afresh.
    let work = root.join(format!("target/{command}-work"));
    let jobs = opts.jobs.min(chunks.len());
    let reference = EngineCmd {
        program: "luahbtex".into(),
        args: vec![],
    };
    let (invocation, path_dir) = prepare_workers(
        command,
        &checkout,
        &work,
        jobs,
        opts.engine.as_ref(),
        &reference,
        &setup,
        &extra_files,
    )?;
    let engine_desc = match &opts.engine {
        None => format!("luahbtex (installed): {}", installed_version("luahbtex")),
        Some(e) => format!("{}: {}", e.shell_string(), e.version_line()),
    };
    println!(
        "{name} {} ({total} tests, {jobs} worker(s), engine {engine_desc})",
        &commit[..12.min(commit.len())],
    );

    let mut env = env;
    if let Some(dir) = path_dir {
        let path = std::env::var("PATH").unwrap_or_default();
        env.push(("PATH".into(), format!("{}:{path}", dir.display())));
    }
    let started = Instant::now();
    let mut outcomes = run_tests(
        chunks,
        total,
        &work,
        jobs,
        &invocation,
        &env,
        rerun_across_configs,
        &preinstall,
        opts.timeout,
    )?;
    outcomes.sort_by_key(|o| order.get(&o.test.id()).copied());
    let wall = started.elapsed().as_secs_f64();

    print_table(
        &outcomes,
        if opts.baseline {
            None
        } else {
            previous.as_ref()
        },
    );
    let summary = summarize(&outcomes);
    for (config, c) in &summary {
        let tags = if c.pass_tags > 0 {
            format!("; +{} pass except font subset tags", c.pass_tags)
        } else {
            String::new()
        };
        println!(
            "{config:40} {:4} passed, {:4} failed, {:3} timed out{tags}",
            c.pass, c.fail, c.timeout
        );
    }
    println!("wall time {wall:.1} s with {jobs} worker(s)");

    let existing = opts
        .filter
        .as_ref()
        .and_then(|_| util::read_json(&results_path));
    let mut doc = Value::Object(meta);
    match &existing {
        // A filtered run updates its tests in the existing file and keeps
        // the description of the full run.
        Some(old @ Value::Object(_)) => {
            for k in ["engine", "l3build", "recorded_unix", "jobs", "wall_seconds"] {
                doc[k] = old.get(k).cloned().unwrap_or(Value::Null);
            }
            doc["filter"] = old.get("filter").cloned().unwrap_or(Value::Null);
            doc["last_filtered_unix"] = json!(util::unix_now());
        }
        _ => {
            doc["engine"] = json!(engine_desc);
            doc["l3build"] = json!(installed_l3build());
            doc["recorded_unix"] = json!(util::unix_now());
            doc["jobs"] = json!(jobs);
            doc["wall_seconds"] = json!((wall * 10.0).round() / 10.0);
            doc["filter"] = json!(opts.filter.as_ref().map(|f| f.as_str().to_string()));
        }
    }
    let mut all: BTreeMap<String, Value> = BTreeMap::new();
    for (id, t) in test_entries(existing.as_ref()) {
        all.insert(id, t.clone());
    }
    for o in &outcomes {
        let mut entry = json!({
            "config": o.test.config,
            "name": o.test.name,
            "status": o.status,
            "seconds": (o.seconds * 100.0).round() / 100.0,
            "reason": o.reason,
        });
        if !o.test.module.is_empty() {
            entry["module"] = json!(o.test.module);
        }
        all.insert(o.test.id(), entry);
    }
    let mut counts: BTreeMap<String, BTreeMap<&str, u64>> = BTreeMap::new();
    for t in all.values() {
        let status = match t["status"].as_str() {
            Some("pass") => "pass",
            Some(PASS_TAGS) => PASS_TAGS,
            Some("timeout") => "timeout",
            _ => "fail",
        };
        *counts
            .entry(group_label(t))
            .or_default()
            .entry(status)
            .or_default() += 1;
    }
    doc["summary"] = json!(counts);
    doc["tests"] = Value::Array(all.into_values().collect());
    util::write_json(&results_path, &doc)?;
    println!("results written to {}", util::display_path(&results_path));

    if opts.baseline {
        return Ok(true);
    }
    // Gate: every test that passes with the real luatex must pass.
    let Some(base) = previous else {
        let tl = opts.tl.map_or(String::new(), |y| format!(" --tl {y}"));
        println!("no bench/{name}-baseline.json: run `cargo xtask {command}{tl} --baseline` first");
        return Ok(outcomes.iter().all(|o| is_pass(o.status)));
    };
    let base_pass: HashMap<String, bool> = test_entries(Some(&base))
        .map(|(id, t)| (id, t["status"].as_str().is_some_and(is_pass)))
        .collect();
    let regressions: Vec<&Outcome> = outcomes
        .iter()
        .filter(|o| !is_pass(o.status) && base_pass.get(&o.test.id()) == Some(&true))
        .collect();
    let passing = outcomes.iter().filter(|o| is_pass(o.status)).count();
    let tags = outcomes.iter().filter(|o| o.status == PASS_TAGS).count();
    let luatex = outcomes
        .iter()
        .filter(|o| base_pass.get(&o.test.id()) == Some(&true))
        .count();
    println!(
        "candidate passes {passing}/{} selected tests ({} outright, +{tags} passing except \
         font subset tags); luatex passes {luatex}; {} test(s) that pass with luatex fail",
        outcomes.len(),
        passing - tags,
        regressions.len()
    );
    Ok(regressions.is_empty())
}

/// `module/config` (or `config` at the root) of a JSON test entry.
fn group_label(t: &Value) -> String {
    let config = t["config"].as_str().unwrap_or("?");
    match t.get("module").and_then(Value::as_str) {
        Some(m) if !m.is_empty() => format!("{m}/{config}"),
        _ => config.to_string(),
    }
}

fn test_entries(doc: Option<&Value>) -> impl Iterator<Item = (String, &Value)> {
    doc.and_then(|d| d.get("tests"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            Some((
                format!("{}/{}", group_label(t), t.get("name")?.as_str()?),
                t,
            ))
        })
}

/// Splits the tests into chunks of one module and configuration, at most
/// `max` tests each (and few enough that every worker gets work), longest
/// first by the durations of the last baseline.
///
/// Tests that write the same file with `filecontents` stay in one chunk:
/// `filecontents` does not replace an existing file, so in l3build's
/// sequential run a later test reads the file of an earlier one (latex2e
/// github-0479c only passes with the file of github-0479b). A chunk runs
/// in name order, as l3build does.
fn make_chunks(
    tests: Vec<Test>,
    durations: &HashMap<String, f64>,
    jobs: usize,
    max: usize,
) -> Vec<Vec<Test>> {
    let mut groups: BTreeMap<(String, String), Vec<Test>> = BTreeMap::new();
    for t in tests {
        groups.entry(t.group()).or_default().push(t);
    }
    // An unknown duration counts as long, so that new tests start early.
    let secs = |t: &Test| durations.get(&t.id()).copied().unwrap_or(60.0);
    let cost = |c: &Vec<Test>| c.iter().map(secs).sum::<f64>();
    let mut chunks = Vec::new();
    for (_, group) in groups {
        let size = group.len().div_ceil(jobs).clamp(1, max.max(1));
        let mut units = clusters(group);
        units.sort_by(|a, b| {
            cost(b)
                .total_cmp(&cost(a))
                .then_with(|| a[0].name.cmp(&b[0].name))
        });
        let mut chunk: Vec<Test> = Vec::new();
        for unit in units {
            if !chunk.is_empty() && chunk.len() + unit.len() > size {
                chunks.push(std::mem::take(&mut chunk));
            }
            chunk.extend(unit);
        }
        if !chunk.is_empty() {
            chunks.push(chunk);
        }
    }
    for c in &mut chunks {
        c.sort_by(|a, b| a.name.cmp(&b.name));
    }
    chunks.sort_by(|a, b| cost(b).total_cmp(&cost(a)));
    chunks
}

/// Groups the tests of one group that write a common file.
fn clusters(tests: Vec<Test>) -> Vec<Vec<Test>> {
    let mut owner: HashMap<&str, usize> = HashMap::new();
    let mut parent: Vec<usize> = (0..tests.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for (i, t) in tests.iter().enumerate() {
        for w in &t.writes {
            if let Some(&j) = owner.get(w.as_str()) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a] = b;
            } else {
                owner.insert(w, i);
            }
        }
    }
    let mut by_root: BTreeMap<usize, Vec<Test>> = BTreeMap::new();
    let roots: Vec<usize> = (0..tests.len()).map(|i| root(&mut parent, i)).collect();
    for (t, r) in tests.into_iter().zip(roots) {
        by_root.entry(r).or_default().push(t);
    }
    by_root.into_values().collect()
}

/// The files a test source writes with `filecontents` (or `filecontents*`),
/// except names made from macros such as `\jobname`.
pub fn written_files(testfiles: &Path, name: &str) -> Vec<String> {
    let re = Regex::new(r"\\begin\{filecontents\*?\}(?:\[[^\]]*\])?\{([^}\\]+)\}").expect("regex");
    ["lvt", "pvt"]
        .iter()
        .filter_map(|ext| fs::read(testfiles.join(format!("{name}.{ext}"))).ok())
        .flat_map(|text| {
            let text = String::from_utf8_lossy(&text).into_owned();
            re.captures_iter(&text)
                .map(|c| c[1].trim().to_string())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Creates the worker mirrors and the engine wrappers; returns the l3build
/// invocation prefix and the directory to put first on `PATH`, if any.
///
/// l3build sets `TEXINPUTS` itself before calling the engine (observed:
/// `.:<checkout>/tex//:` for pgf), so a harness directory is prepended by
/// the wrapper script. The reference and the candidate go through the same
/// wrappers.
#[allow(clippy::too_many_arguments)]
fn prepare_workers(
    name: &str,
    checkout: &Path,
    work: &Path,
    jobs: usize,
    engine: Option<&EngineCmd>,
    reference: &EngineCmd,
    setup: &EngineSetup,
    extra_files: &[(String, String)],
) -> Result<(Vec<String>, Option<PathBuf>)> {
    if work.exists() {
        fs::remove_dir_all(work).map_err(|e| format!("{}: {e}", work.display()))?;
    }
    for k in 0..jobs {
        let mirror = work.join(format!("w{k}"));
        util::link_tree(checkout, &mirror, &[".git", "build"])?;
        for (rel, contents) in extra_files {
            let path = mirror.join(rel);
            // A hard link to the checkout's file must not be written through.
            let _ = fs::remove_file(&path);
            fs::write(&path, contents).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    fs::create_dir_all(work.join("out")).map_err(|e| e.to_string())?;
    match setup {
        EngineSetup::SpecialFormats { harness } => {
            let wrapper = work.join("engine.sh");
            let script = format!(
                "#!/bin/sh\n\
                 # Generated by `cargo xtask {name}`: the pinned l3build test harness first on TEXINPUTS.\n\
                 TEXINPUTS={}:\"$TEXINPUTS\"\n\
                 export TEXINPUTS\n\
                 exec {} \"$@\"\n",
                util::shell_quote(&harness.to_string_lossy()),
                engine.unwrap_or(reference).shell_string()
            );
            write_script(&wrapper, &script)?;
            let l3build = Command::new("kpsewhich")
                .args(["-format=texmfscripts", "l3build.lua"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .map_err(|e| format!("cannot run kpsewhich: {e}"))?;
            if l3build.is_empty() {
                return Err("kpsewhich cannot find l3build.lua".into());
            }
            let driver = work.join("l3build-engine.lua");
            let script = format!(
                "-- Generated by `cargo xtask {name}`. Runs l3build with engine `luatex`\n\
                 -- mapped to engine.sh through the documented `specialformats` table.\n\
                 specialformats = {{ latex = {{ luatex = {{ binary = {}, format = \"lualatex\" }} }} }}\n\
                 dofile({})\n",
                lua_string(&util::shell_quote(&wrapper.to_string_lossy())),
                lua_string(&l3build)
            );
            fs::write(&driver, script).map_err(|e| format!("{}: {e}", driver.display()))?;
            Ok((
                vec!["texlua".into(), driver.to_string_lossy().into_owned()],
                None,
            ))
        }
        EngineSetup::PathWrappers => {
            let bin = work.join("bin");
            fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
            for program in ["luahbtex", "luatex"] {
                // The real program, resolved before the wrappers shadow it.
                let target = match engine {
                    Some(e) => e.shell_string(),
                    None => util::shell_quote(
                        &util::which(program)
                            .ok_or_else(|| format!("{program} not found on PATH"))?
                            .to_string_lossy(),
                    ),
                };
                let script = format!(
                    "#!/bin/sh\n\
                     # Generated by `cargo xtask {name}`: l3build's `{program}`.\n\
                     exec {target} \"$@\"\n"
                );
                write_script(&bin.join(program), &script)?;
            }
            Ok((vec!["l3build".into()], Some(bin)))
        }
    }
}

fn write_script(path: &Path, script: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, script).map_err(|e| format!("{}: {e}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// A Lua long string literal.
pub fn lua_string(s: &str) -> String {
    let mut level = 0;
    while s.contains(&format!("]{}]", "=".repeat(level))) {
        level += 1;
    }
    let eq = "=".repeat(level);
    format!("[{eq}[{s}]{eq}]")
}

#[allow(clippy::too_many_arguments)]
fn run_tests(
    chunks: Vec<Vec<Test>>,
    total: usize,
    work: &Path,
    jobs: usize,
    invocation: &[String],
    env: &[(String, String)],
    rerun_across_configs: bool,
    preinstall: &[String],
    timeout: Duration,
) -> Result<Vec<Outcome>> {
    let queue = Mutex::new(VecDeque::from(chunks));
    let results = Mutex::new(Vec::with_capacity(total));
    let errors = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for k in 0..jobs {
            let (queue, results, errors) = (&queue, &results, &errors);
            s.spawn(move || {
                let dir = work.join(format!("w{k}"));
                // Groups whose sandbox this worker set up, and the module
                // whose dependencies are installed.
                let mut initialized: Vec<(String, String)> = Vec::new();
                let mut module: Option<String> = None;
                loop {
                    let Some(chunk) = queue.lock().expect("queue").pop_front() else {
                        break;
                    };
                    for test in chunk {
                        if module.as_ref() != Some(&test.module) {
                            // Another module's dependencies (build/local
                            // is shared by all modules) must not be seen:
                            // base's github-1336 found the multicol.sty
                            // installed for required/tools. l3build
                            // installs the module's own when it sets up.
                            if module.is_some() {
                                let _ = fs::remove_dir_all(dir.join("build").join("local"));
                                initialized.clear();
                            }
                            for m in preinstall {
                                let _ = Command::new(&invocation[0])
                                    .args(&invocation[1..])
                                    .args(["unpack", "-q"])
                                    .current_dir(dir.join(m))
                                    .envs(env.iter().map(|(k, v)| (k, v)))
                                    .output();
                            }
                        }
                        if module.as_ref() != Some(&test.module) || !rerun_across_configs {
                            if initialized.last().is_none_or(|g| *g != test.group()) {
                                initialized.clear();
                            }
                            module = Some(test.module.clone());
                        }
                        let rerun = initialized.contains(&test.group());
                        match run_one(&test, &dir, work, invocation, env, rerun, timeout) {
                            Ok(o) => {
                                if !rerun {
                                    initialized.push(test.group());
                                }
                                let mut r = results.lock().expect("results");
                                r.push(o.clone());
                                println!(
                                    "[{:4}/{total}] {:4} {:7.1}s  {}",
                                    r.len(),
                                    o.status,
                                    o.seconds,
                                    test.id()
                                );
                            }
                            Err(e) => errors.lock().expect("errors").push(e),
                        }
                    }
                }
            });
        }
    });
    let errors = errors.into_inner().expect("errors");
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(results.into_inner().expect("results"))
}

/// The sandbox of a configuration (observed layout, see the module docs).
fn test_dir(worker: &Path, config: &str) -> PathBuf {
    let build = worker.join("build");
    if config == "build" {
        build.join("test")
    } else {
        build.join(format!("test-{config}"))
    }
}

fn run_one(
    test: &Test,
    dir: &Path,
    work: &Path,
    invocation: &[String],
    env: &[(String, String)],
    rerun: bool,
    timeout: Duration,
) -> Result<Outcome> {
    let out_dir = work.join("out").join(&test.module).join(&test.config);
    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let terminal = out_dir.join(format!("{}.txt", test.name));
    let mut cmd = Command::new("timeout");
    cmd.args(["--kill-after=10", &timeout.as_secs().to_string()])
        .args(invocation)
        .args(["check", "-e", "luatex"]);
    if test.config != "build" {
        cmd.args(["-c", &test.config]);
    }
    if rerun {
        cmd.arg("--rerun");
    }
    cmd.arg(&test.name)
        .current_dir(dir.join(&test.module))
        .env("MKTEXFMT", "0");
    for (k, v) in env {
        cmd.env(k, v);
    }
    // timeout(1) enforces the limit on the whole process group; the outer
    // limit only guards against timeout(1) itself hanging.
    let outcome = util::run_logged(&mut cmd, &terminal, timeout + Duration::from_secs(60))?;
    let code = outcome.status.and_then(|s| s.code());
    let testdir = test_dir(dir, &test.config);
    let diff = testdir.join(format!("{}.luatex.diff", test.name));
    let log = testdir.join(format!("{}.log", test.name));
    let _ = fs::copy(&log, out_dir.join(format!("{}.log", test.name)));
    let has_diff = fs::copy(&diff, out_dir.join(format!("{}.diff", test.name))).is_ok();
    let (status, reason) = match code {
        Some(0) => ("pass", String::new()),
        Some(124) | Some(137) | None => {
            ("timeout", format!("killed after {} s", timeout.as_secs()))
        }
        Some(_) if has_diff && only_subset_tags_differ(&terminal, &diff, &test.name) => (
            PASS_TAGS,
            "output matches the reference once font subset tags \
             (ABCDEF+ prefixes and their CMap forms) are normalised"
                .to_string(),
        ),
        Some(_) => ("fail", failure_reason(&terminal, &log, &diff, has_diff)),
    };
    Ok(Outcome {
        test: test.clone(),
        status,
        seconds: outcome.elapsed.as_secs_f64(),
        reason,
    })
}

/// Status of a test whose only difference from the reference is in font
/// subset tags. It counts as a pass, but is reported separately.
pub const PASS_TAGS: &str = "pass-tags";

/// Whether a status counts as passing (`pass` or [`PASS_TAGS`]).
fn is_pass(status: &str) -> bool {
    status == "pass" || status == PASS_TAGS
}

/// Whether a failed check differs from its reference only in font subset
/// tags: of the difference files that l3build lists (observed terminal
/// output: `Check failed with difference files` followed by `  - PATH`
/// lines, which also name the files left in the sandbox by earlier tests),
/// this test has exactly one, its `.luatex.diff`, and [`diff_is_tags_only`]
/// holds for it.
fn only_subset_tags_differ(terminal: &Path, diff: &Path, name: &str) -> bool {
    let term = fs::read(terminal)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let Some((_, listed)) = term.split_once("Check failed with difference files") else {
        return false;
    };
    let prefix = format!("{name}.");
    let files: Vec<&str> = listed
        .lines()
        .filter_map(|l| l.trim().strip_prefix("- "))
        .map(|f| f.rsplit('/').next().unwrap_or(f))
        .filter(|f| f.starts_with(&prefix))
        .collect();
    if files != [format!("{name}.luatex.diff")] {
        return false;
    }
    fs::read(diff).is_ok_and(|b| diff_is_tags_only(&String::from_utf8_lossy(&b)))
}

/// Replaces font subset tags by a placeholder: six uppercase letters before
/// `+` in a font name (`/BaseFont /ABCDEF+LMRoman10-Regular`), and the forms
/// that luatex writes in a ToUnicode CMap (observed: `(TeX-ABCDEF-Name-0)`,
/// `/TeX-Identity-ABCDEF-Name`, `TeX ABCDEF-Name 0`, `/Ordering
/// (ABCDEF-Name)`).
fn normalise_subset_tags(line: &str) -> String {
    use std::sync::LazyLock;
    static PLUS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|[^A-Za-z0-9])[A-Z]{6}\+").expect("regex"));
    static CMAP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(TeX-Identity-|TeX-|TeX |\()[A-Z]{6}-").expect("regex"));
    let line = PLUS.replace_all(line, "${1}******+");
    CMAP.replace_all(&line, "${1}******-").into_owned()
}

/// Whether a context diff (`diff -c`, the format of l3build's difference
/// files, observed) differs only in font subset tags: every hunk shows both
/// sides, and the two sides are equal line by line once tags are normalised.
/// Anything unexpected (another format, a one-sided hunk, an unknown line)
/// keeps the test a failure.
fn diff_is_tags_only(diff: &str) -> bool {
    #[derive(PartialEq)]
    enum Part {
        Header,
        Old,
        New,
    }
    let mut lines = diff.lines();
    if !lines.next().is_some_and(|l| l.starts_with("*** "))
        || !lines.next().is_some_and(|l| l.starts_with("--- "))
    {
        return false;
    }
    let mut hunks = 0;
    let (mut old, mut new) = (Vec::new(), Vec::new());
    let mut part = Part::Header;
    let finish = |old: &mut Vec<String>, new: &mut Vec<String>| {
        let ok = !old.is_empty() && *old == *new;
        old.clear();
        new.clear();
        ok
    };
    for line in lines {
        if line == "***************" {
            if hunks > 0 && !(part == Part::New && finish(&mut old, &mut new)) {
                return false;
            }
            hunks += 1;
            part = Part::Header;
        } else if line.starts_with("*** ") && line.ends_with(" ****") && part == Part::Header {
            part = Part::Old;
        } else if line.starts_with("--- ") && line.ends_with(" ----") && part == Part::Old {
            part = Part::New;
        } else if line.starts_with("\\ ") {
            // `\ No newline at end of file`.
        } else {
            let target = match (&part, line.get(..2)) {
                (Part::Old, Some("  " | "! " | "- ")) => &mut old,
                (Part::New, Some("  " | "! " | "+ ")) => &mut new,
                _ => return false,
            };
            target.push(normalise_subset_tags(&line[2..]));
        }
    }
    hunks > 0 && part == Part::New && finish(&mut old, &mut new)
}

/// A short explanation of a failure, from the terminal output and the log.
fn failure_reason(terminal: &Path, log: &Path, diff: &Path, has_diff: bool) -> String {
    let term = fs::read(terminal)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let log_text = fs::read(log)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let mut reasons = Vec::new();
    if term.contains("gnuplot: not found") || log_text.contains("gnuplot: not found") {
        reasons.push("gnuplot not installed".to_string());
    }
    let lines: Vec<&str> = log_text.lines().collect();
    // `! OK.` ends every `\showbox` in box tests; it is not an error.
    if let Some(i) = lines
        .iter()
        .position(|l| l.starts_with("! ") && !l.starts_with("! OK"))
    {
        let mut msg = lines[i].trim_end().to_string();
        // Package errors continue on lines prefixed with `(package)`.
        for l in lines[i + 1..].iter().take(3) {
            if l.starts_with('(') && !l.starts_with("(./") {
                msg.push(' ');
                msg.push_str(l.split_once(')').map_or(*l, |(_, r)| r).trim());
            } else {
                break;
            }
        }
        if let Some(ctx) = lines[i + 1..].iter().take(6).find(|l| l.starts_with("l.")) {
            msg.push_str(&format!(" [{}]", ctx.trim()));
        }
        reasons.push(format!("first TeX error: {msg}"));
    }
    if has_diff {
        let changed = fs::read_to_string(diff)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.starts_with("! ") || l.starts_with("+ ") || l.starts_with("- "))
            .count();
        reasons.push(format!(
            "output differs from reference ({changed} diff lines)"
        ));
    } else {
        reasons.push("no difference file (l3build or engine error)".to_string());
    }
    reasons.join("; ")
}

fn print_table(outcomes: &[Outcome], baseline: Option<&Value>) {
    let base: HashMap<String, String> = test_entries(baseline)
        .map(|(id, t)| (id, t["status"].as_str().unwrap_or("?").to_string()))
        .collect();
    let width = outcomes
        .iter()
        .map(|o| o.test.id().len())
        .max()
        .unwrap_or(10);
    println!();
    if baseline.is_some() {
        println!(
            "{:width$}  {:9}  {:>8}  luatex",
            "test", "result", "time (s)"
        );
    } else {
        println!("{:width$}  {:9}  {:>8}", "test", "result", "time (s)");
    }
    for o in outcomes {
        let mut line = format!("{:width$}  {:9}  {:>8.1}", o.test.id(), o.status, o.seconds);
        if baseline.is_some() {
            line.push_str(&format!(
                "  {}",
                base.get(&o.test.id()).map_or("-", String::as_str)
            ));
        }
        println!("{line}");
    }
    println!();
}

/// Per-group counts of the summary.
#[derive(Default)]
struct Counts {
    pass: usize,
    pass_tags: usize,
    fail: usize,
    timeout: usize,
}

fn summarize(outcomes: &[Outcome]) -> BTreeMap<String, Counts> {
    let mut m: BTreeMap<String, Counts> = BTreeMap::new();
    for o in outcomes {
        let key = if o.test.module.is_empty() {
            o.test.config.clone()
        } else {
            format!("{}/{}", o.test.module, o.test.config)
        };
        let e = m.entry(key).or_default();
        match o.status {
            "pass" => e.pass += 1,
            PASS_TAGS => e.pass_tags += 1,
            "timeout" => e.timeout += 1,
            _ => e.fail += 1,
        }
    }
    m
}

fn installed_version(program: &str) -> String {
    Command::new(program)
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .map(str::to_string)
        })
        .unwrap_or_else(|| "(unknown)".into())
}

fn installed_l3build() -> String {
    Command::new("l3build")
        .arg("version")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .find_map(|l| l.strip_prefix("Release "))
                .map(|v| v.trim().to_string())
        })
        .unwrap_or_else(|| "(unknown)".into())
}

/// Lists the `.lvt`/`.pvt` test names in a directory, sorted.
pub fn list_tests(dir: &Path) -> Result<Vec<String>> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.strip_suffix(".lvt")
                .or_else(|| n.strip_suffix(".pvt"))
                .map(str::to_string)
        })
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_long_strings() {
        assert_eq!(lua_string("/a/b"), "[[/a/b]]");
        assert_eq!(lua_string("x]]y"), "[=[x]]y]=]");
    }

    #[test]
    fn chunks_stay_within_one_group() {
        let t = |m: &str, c: &str, n: &str| Test {
            module: m.into(),
            config: c.into(),
            name: n.into(),
            writes: vec![],
        };
        let tests = vec![
            t("a", "build", "1"),
            t("a", "build", "2"),
            t("a", "build", "3"),
            t("a", "x", "1"),
            t("b", "build", "1"),
        ];
        let chunks = make_chunks(tests, &HashMap::new(), 2, 10);
        assert_eq!(chunks.iter().map(Vec::len).sum::<usize>(), 5);
        for c in &chunks {
            assert!(c.iter().all(|x| x.group() == c[0].group()));
        }
        assert_eq!(chunks.len(), 4);
    }

    #[test]
    fn writers_of_one_file_share_a_chunk_in_name_order() {
        let t = |n: &str, w: &[&str]| Test {
            module: "base".into(),
            config: "build".into(),
            name: n.into(),
            writes: w.iter().map(|s| s.to_string()).collect(),
        };
        let tests = vec![
            t("c", &["x.sty"]),
            t("a", &[]),
            t("b", &["x.sty", "y.sty"]),
            t("d", &["y.sty"]),
        ];
        let chunks = make_chunks(tests, &HashMap::new(), 4, 10);
        let names: Vec<Vec<&str>> = chunks
            .iter()
            .map(|c| c.iter().map(|t| t.name.as_str()).collect())
            .collect();
        assert!(names.contains(&vec!["b", "c", "d"]), "{names:?}");
    }

    const HEAD: &str = "*** ./build/test/t.tpf\tdate\n--- ./build/test/t.luatex.pdf\tdate\n";

    #[test]
    fn tag_only_diff_passes() {
        let diff = format!(
            "{HEAD}***************\n\
             *** 5,9 ****\n\
             \x20 endobj\n\
             ! << /Type /FontDescriptor /FontName /WWFETY+LMRoman10-Regular /Flags 4 >>\n\
             ! %%BeginResource: CMap (TeX-WWFETY-LMRoman10-Regular-0)\n\
             ! /Ordering (WWFETY-LMRoman10-Regular)\n\
             \x20 endobj\n\
             --- 5,9 ----\n\
             \x20 endobj\n\
             ! << /Type /FontDescriptor /FontName /OOCGDN+LMRoman10-Regular /Flags 4 >>\n\
             ! %%BeginResource: CMap (TeX-OOCGDN-LMRoman10-Regular-0)\n\
             ! /Ordering (OOCGDN-LMRoman10-Regular)\n\
             \x20 endobj\n\
             ***************\n\
             *** 20,22 ****\n\
             ! /CMapName /TeX-Identity-WWFETY-LMRoman10-Regular def\n\
             ! %%Title: (TeX-WWFETY-LMRoman10-Regular-0 TeX WWFETY-LMRoman10-Regular 0)\n\
             \x20 /CMapType 2 def\n\
             --- 20,22 ----\n\
             ! /CMapName /TeX-Identity-OOCGDN-LMRoman10-Regular def\n\
             ! %%Title: (TeX-OOCGDN-LMRoman10-Regular-0 TeX OOCGDN-LMRoman10-Regular 0)\n\
             \x20 /CMapType 2 def\n"
        );
        assert!(diff_is_tags_only(&diff));
    }

    #[test]
    fn tag_and_other_change_fails() {
        let diff = format!(
            "{HEAD}***************\n\
             *** 5,7 ****\n\
             \x20 endobj\n\
             ! << /BaseFont /WWFETY+LMRoman10-Regular >>\n\
             ! << /Length 4545 >>\n\
             --- 5,7 ----\n\
             \x20 endobj\n\
             ! << /BaseFont /OOCGDN+LMRoman10-Regular >>\n\
             ! << /Length 4549 >>\n"
        );
        assert!(!diff_is_tags_only(&diff));
        // A one-sided hunk (lines added or removed) is never tags only.
        let added = format!(
            "{HEAD}***************\n*** 1,2 ****\n--- 1,3 ----\n\
             \x20 a\n+ /BaseFont /WWFETY+X\n\x20 b\n"
        );
        assert!(!diff_is_tags_only(&added));
        // A six-letter word that is not a tag is not normalised.
        let word = format!(
            "{HEAD}***************\n*** 1 ****\n! WARN TEX-MC-ABCDEF-NO-KIDS\n\
             --- 1 ----\n! WARN TEX-MC-UVWXYZ-NO-KIDS\n"
        );
        assert!(!diff_is_tags_only(&word));
        assert!(!diff_is_tags_only(""));
    }
}
