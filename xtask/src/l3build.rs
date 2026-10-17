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
    if !args.positional()?.is_empty() {
        return Err(usage.into());
    }
    if baseline && engine.is_some() {
        return Err("--baseline always uses the installed luatex; drop --engine".into());
    }
    let engine = if baseline || list {
        None
    } else {
        // l3build reads the log of one run, as luatex writes it, and does
        // its own reruns: retex runs in compatibility mode, single-pass.
        let e = match engine {
            Some(spec) => EngineCmd::parse(&spec, &cwd)?,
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

fn git(dir: &Path, args: &[&str]) -> Result<String> {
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
    /// Command name (`pgf`, `latex2e`, `l3`): results go to
    /// `bench/<name>-results.json`, the baseline to
    /// `bench/<name>-baseline.json`.
    pub name: &'static str,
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
    /// The largest number of consecutive tests of one module and
    /// configuration given to one worker.
    pub chunk: usize,
    /// Whether a worker may pass `--rerun` for a configuration it set up
    /// earlier although it ran other configurations of the module since
    /// (pgf); otherwise only directly after a test of the same group.
    pub rerun_across_configs: bool,
}

/// Runs the suite; returns whether the gate passed (no test that passes
/// with the real luatex fails with the candidate).
pub fn run(suite: Suite, opts: Common) -> Result<bool> {
    let root = util::workspace_root();
    let Suite {
        name,
        checkout,
        commit,
        meta,
        mut tests,
        setup,
        env,
        chunk,
        rerun_across_configs,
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

    let work = root.join(format!("target/{name}-work"));
    let jobs = opts.jobs.min(chunks.len());
    let reference = EngineCmd {
        program: "luahbtex".into(),
        args: vec![],
    };
    let (invocation, path_dir) = prepare_workers(
        name,
        &checkout,
        &work,
        jobs,
        opts.engine.as_ref(),
        &reference,
        &setup,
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
    for (config, (pass, fail, timeout)) in &summary {
        println!("{config:40} {pass:4} passed, {fail:4} failed, {timeout:3} timed out");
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
        println!("no bench/{name}-baseline.json: run `cargo xtask {name} --baseline` first");
        return Ok(outcomes.iter().all(|o| o.status == "pass"));
    };
    let base_pass: HashMap<String, bool> = test_entries(Some(&base))
        .map(|(id, t)| (id, t["status"] == "pass"))
        .collect();
    let regressions: Vec<&Outcome> = outcomes
        .iter()
        .filter(|o| o.status != "pass" && base_pass.get(&o.test.id()) == Some(&true))
        .collect();
    let passing = outcomes.iter().filter(|o| o.status == "pass").count();
    println!(
        "candidate passes {passing}/{} selected tests; {} test(s) that pass with luatex fail",
        outcomes.len(),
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
    let mut chunks = Vec::new();
    for (_, mut group) in groups {
        group.sort_by(|a, b| {
            secs(b)
                .total_cmp(&secs(a))
                .then_with(|| a.name.cmp(&b.name))
        });
        let size = group.len().div_ceil(jobs).clamp(1, max.max(1));
        let mut rest = group.as_slice();
        while !rest.is_empty() {
            let (head, tail) = rest.split_at(size.min(rest.len()));
            chunks.push(head.to_vec());
            rest = tail;
        }
    }
    let cost = |c: &Vec<Test>| c.iter().map(secs).sum::<f64>();
    chunks.sort_by(|a, b| cost(b).total_cmp(&cost(a)));
    chunks
}

/// Creates the worker mirrors and the engine wrappers; returns the l3build
/// invocation prefix and the directory to put first on `PATH`, if any.
///
/// l3build sets `TEXINPUTS` itself before calling the engine (observed:
/// `.:<checkout>/tex//:` for pgf), so a harness directory is prepended by
/// the wrapper script. The reference and the candidate go through the same
/// wrappers.
fn prepare_workers(
    name: &str,
    checkout: &Path,
    work: &Path,
    jobs: usize,
    engine: Option<&EngineCmd>,
    reference: &EngineCmd,
    setup: &EngineSetup,
) -> Result<(Vec<String>, Option<PathBuf>)> {
    if work.exists() {
        fs::remove_dir_all(work).map_err(|e| format!("{}: {e}", work.display()))?;
    }
    for k in 0..jobs {
        util::link_tree(checkout, &work.join(format!("w{k}")), &[".git", "build"])?;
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
        Some(_) => ("fail", failure_reason(&terminal, &log, &diff, has_diff)),
    };
    Ok(Outcome {
        test: test.clone(),
        status,
        seconds: outcome.elapsed.as_secs_f64(),
        reason,
    })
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
            "{:width$}  {:7}  {:>8}  luatex",
            "test", "result", "time (s)"
        );
    } else {
        println!("{:width$}  {:7}  {:>8}", "test", "result", "time (s)");
    }
    for o in outcomes {
        let mut line = format!("{:width$}  {:7}  {:>8.1}", o.test.id(), o.status, o.seconds);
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

fn summarize(outcomes: &[Outcome]) -> BTreeMap<String, (usize, usize, usize)> {
    let mut m: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for o in outcomes {
        let key = if o.test.module.is_empty() {
            o.test.config.clone()
        } else {
            format!("{}/{}", o.test.module, o.test.config)
        };
        let e = m.entry(key).or_default();
        match o.status {
            "pass" => e.0 += 1,
            "timeout" => e.2 += 1,
            _ => e.1 += 1,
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
}
