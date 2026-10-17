//! `cargo xtask pgf`: the pgf/TikZ l3build test suite as the litmus test.
//!
//! The pgf repository is cloned into `target/pgf` at the commit pinned in
//! `xtask/pgf.lock`. Its test suite is run with `l3build check -e luatex`
//! for the configurations `config-regression`, `config-examples` and
//! `config-examples-pdf`, one `l3build` invocation per test, spread over
//! `-j N` workers. Each worker has its own mirror of the checkout
//! (`target/pgf-work/wK`, hard links), because l3build keeps its sandbox in
//! `build/` below the checkout. A worker's first test of a configuration
//! sets up the sandbox. Later ones pass `--rerun`, which skips that set-up
//! (documented l3build option), as in a sequential run.
//!
//! # Engine override
//!
//! l3build runs a test for engine `luatex` with the LaTeX format as
//! `luahbtex --fmt=lualatex <checkopts> -utc -jobname=NAME "\input NAME.lvt"`
//! (observed by running it with logging wrappers on `PATH`). The binary and
//! format come from the documented `specialformats` table (l3build manual,
//! "Non-standard formats/binaries"). The engine is substituted without
//! touching the clone. A generated driver script,
//! `target/pgf-work/l3build-engine.lua`, defines
//! `specialformats.latex.luatex = {binary = "engine.sh", format = "lualatex"}`
//! and then runs the installed `l3build.lua` with `texlua`. pgf's `build.lua`
//! extends an existing `specialformats` table instead of replacing it, so
//! the definition survives. Black-box checks confirm this: a logging wrapper
//! given as `binary` is the program that runs, with the same arguments, and
//! the driver with `luahbtex` reproduces the plain `l3build` results.
//! `engine.sh` puts the test harness first on `TEXINPUTS` and then runs the
//! candidate, or `luahbtex` for `--baseline`.
//!
//! # Test harness
//!
//! pgf's references need a newer `regression-test.tex` than TeX Live 2025's
//! (`\BEGINBOXTEST`, added in l3build 2026-08-02 according to its changelog).
//! The release pinned in `xtask/pgf.lock` is downloaded, and only its TeX
//! macro files are extracted into `target/l3build-<version>/`. The installed
//! l3build Lua program is still the one that runs the suite.
//!
//! Every fact used here comes from the l3build manual, from pgf's own
//! configuration files, or from observing l3build as a black box. l3build's
//! Lua sources are not a permitted reference (see CONTRIBUTING.md).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Value, json};

use crate::util::{self, Args, EngineCmd, Result};

/// The l3build configurations that make up the suite.
pub const CONFIGS: &[&str] = &[
    "config-regression",
    "config-examples",
    "config-examples-pdf",
];

const USAGE: &str = "usage: cargo xtask pgf [--engine CMD] [--baseline] [--filter REGEX] \
                     [-j N] [--timeout SECS]";

/// One test of the suite.
#[derive(Clone, Debug)]
struct Test {
    config: String,
    name: String,
}

impl Test {
    fn id(&self) -> String {
        format!("{}/{}", self.config, self.name)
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

/// The pinned pgf revision.
struct Lock {
    repository: String,
    commit: String,
    /// Release of the l3build test harness (`regression-test.tex`) the pgf
    /// references were generated with.
    l3build_version: String,
    /// Download URL of that release's TDS archive.
    l3build_url: String,
    /// SHA-256 of the archive.
    l3build_sha256: String,
}

/// Runs the command; returns whether the gate passed (no test that passes
/// with the real luatex fails with the candidate).
pub fn run(mut args: Args) -> Result<bool> {
    let root = util::workspace_root();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let baseline = args.flag("--baseline");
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
        return Err(USAGE.into());
    }
    if baseline && engine.is_some() {
        return Err("--baseline always uses the installed luatex; drop --engine".into());
    }
    util::require_tools(&[
        "git",
        "l3build",
        "texlua",
        "kpsewhich",
        "timeout",
        "curl",
        "unzip",
        "sha256sum",
    ])?;
    let engine = if baseline {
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

    let lock = read_lock(&root.join("xtask/pgf.lock"))?;
    let pgf = root.join("target/pgf");
    ensure_checkout(&pgf, &lock)?;
    let harness = ensure_harness(&root, &lock)?;

    let mut tests = discover_tests(&pgf)?;
    if let Some(re) = &filter {
        tests.retain(|t| re.is_match(&t.id()));
    }
    if tests.is_empty() {
        return Err("no tests selected".into());
    }
    let results_path = root.join(if baseline {
        "bench/pgf-baseline.json"
    } else {
        "bench/pgf-results.json"
    });
    let baseline_path = root.join("bench/pgf-baseline.json");
    let previous = util::read_json(&baseline_path);
    // Longest tests first (durations from the last baseline) for better
    // load balancing.
    let durations: HashMap<String, f64> = test_entries(previous.as_ref())
        .map(|(id, t)| (id, t.get("seconds").and_then(Value::as_f64).unwrap_or(0.0)))
        .collect();
    tests.sort_by(|a, b| {
        let (da, db) = (
            durations.get(&a.id()).copied().unwrap_or(f64::MAX),
            durations.get(&b.id()).copied().unwrap_or(f64::MAX),
        );
        db.total_cmp(&da).then_with(|| a.id().cmp(&b.id()))
    });

    let work = root.join("target/pgf-work");
    let jobs = jobs.min(tests.len());
    let reference = EngineCmd {
        program: "luahbtex".into(),
        args: vec![],
    };
    let invocation = prepare_workers(
        &pgf,
        &work,
        jobs,
        engine.as_ref().unwrap_or(&reference),
        &harness,
    )?;
    let engine_desc = match &engine {
        None => format!("luahbtex (installed): {}", installed_version("luahbtex")),
        Some(e) => format!("{}: {}", e.shell_string(), e.version_line()),
    };
    println!(
        "pgf {} ({} tests, {} worker(s), engine {})",
        &lock.commit[..12.min(lock.commit.len())],
        tests.len(),
        jobs,
        engine_desc
    );

    let started = Instant::now();
    let outcomes = run_tests(
        tests,
        &work,
        jobs,
        &invocation,
        Duration::from_secs(timeout),
    )?;
    let wall = started.elapsed().as_secs_f64();

    print_table(&outcomes, if baseline { None } else { previous.as_ref() });
    let summary = summarize(&outcomes);
    for (config, (pass, fail, timeout)) in &summary {
        println!("{config:22} {pass:3} passed, {fail:3} failed, {timeout:3} timed out");
    }
    println!("wall time {wall:.1} s with {jobs} worker(s)");

    let mut doc = json!({
        "pgf_repository": lock.repository,
        "pgf_commit": lock.commit,
        "engine": engine_desc,
        "l3build": installed_l3build(),
        "l3build_harness": lock.l3build_version,
        "recorded_unix": util::unix_now(),
        "jobs": jobs,
        "wall_seconds": (wall * 10.0).round() / 10.0,
        "filter": filter.as_ref().map(|f| f.as_str().to_string()),
    });
    let mut all: BTreeMap<String, Value> = BTreeMap::new();
    if filter.is_some() {
        // A filtered run updates its tests in the existing file.
        let existing = util::read_json(&results_path);
        for (id, t) in test_entries(existing.as_ref()) {
            all.insert(id, t.clone());
        }
    }
    for o in &outcomes {
        all.insert(
            o.test.id(),
            json!({
                "config": o.test.config,
                "name": o.test.name,
                "status": o.status,
                "seconds": (o.seconds * 100.0).round() / 100.0,
                "reason": o.reason,
            }),
        );
    }
    let mut counts: BTreeMap<String, BTreeMap<&str, u64>> = BTreeMap::new();
    for t in all.values() {
        let config = t["config"].as_str().unwrap_or("?").to_string();
        let status = match t["status"].as_str() {
            Some("pass") => "pass",
            Some("timeout") => "timeout",
            _ => "fail",
        };
        *counts.entry(config).or_default().entry(status).or_default() += 1;
    }
    doc["summary"] = json!(counts);
    doc["tests"] = Value::Array(all.into_values().collect());
    util::write_json(&results_path, &doc)?;
    println!("results written to {}", util::display_path(&results_path));

    if baseline {
        return Ok(true);
    }
    // Gate: every test that passes with the real luatex must pass.
    let Some(base) = previous else {
        println!("no bench/pgf-baseline.json: run `cargo xtask pgf --baseline` first");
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

fn test_entries(doc: Option<&Value>) -> impl Iterator<Item = (String, &Value)> {
    doc.and_then(|d| d.get("tests"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            Some((
                format!(
                    "{}/{}",
                    t.get("config")?.as_str()?,
                    t.get("name")?.as_str()?
                ),
                t,
            ))
        })
}

fn read_lock(path: &Path) -> Result<Lock> {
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
    let get = |k: &str| {
        fields
            .get(k)
            .cloned()
            .ok_or_else(|| format!("{}: missing `{k}`", path.display()))
    };
    Ok(Lock {
        repository: get("repository")?,
        commit: get("commit")?,
        l3build_version: get("l3build_version")?,
        l3build_url: get("l3build_url")?,
        l3build_sha256: get("l3build_sha256")?,
    })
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

/// Clones the repository if needed and checks out the pinned commit.
fn ensure_checkout(pgf: &Path, lock: &Lock) -> Result<()> {
    if !pgf.join(".git").exists() {
        println!(
            "cloning {} into {}",
            lock.repository,
            util::display_path(pgf)
        );
        let parent = pgf.parent().ok_or("bad target path")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let status = Command::new("git")
            .args(["clone", "--quiet", &lock.repository])
            .arg(pgf)
            .status()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if !status.success() {
            return Err("git clone failed".into());
        }
    }
    if git(pgf, &["rev-parse", "HEAD"]).ok().as_deref() != Some(lock.commit.as_str()) {
        if git(
            pgf,
            &["cat-file", "-e", &format!("{}^{{commit}}", lock.commit)],
        )
        .is_err()
        {
            println!("fetching {}", lock.repository);
            git(pgf, &["fetch", "--quiet", "origin"])?;
        }
        git(pgf, &["checkout", "--quiet", "--detach", &lock.commit])?;
    }
    let dirty = git(pgf, &["status", "--porcelain", "--untracked-files=no"])?;
    if !dirty.is_empty() {
        return Err(format!(
            "{} has local modifications; restore it with `git -C {} checkout .`",
            util::display_path(pgf),
            pgf.display()
        ));
    }
    Ok(())
}

/// Lists the `.lvt`/`.pvt` tests of each configuration.
fn discover_tests(pgf: &Path) -> Result<Vec<Test>> {
    let re = Regex::new(r#"(?m)^\s*testfiledir\s*=\s*"([^"]+)""#).expect("valid regex");
    let mut tests = Vec::new();
    for config in CONFIGS {
        let path = pgf.join(format!("{config}.lua"));
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let dir = re
            .captures(&text)
            .map(|c| c[1].to_string())
            .ok_or_else(|| format!("{}: no testfiledir", path.display()))?;
        let mut names: Vec<String> = fs::read_dir(pgf.join(&dir))
            .map_err(|e| format!("{dir}: {e}"))?
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.strip_suffix(".lvt")
                    .or_else(|| n.strip_suffix(".pvt"))
                    .map(str::to_string)
            })
            .collect();
        names.sort();
        tests.extend(names.into_iter().map(|name| Test {
            config: (*config).to_string(),
            name,
        }));
    }
    Ok(tests)
}

/// Downloads the pinned l3build release (unless already present) and
/// extracts its TeX macro files (`tex/latex/l3build/`, i.e.
/// `regression-test.tex`) into `target/l3build-<version>/`. Only these
/// runtime inputs are used; the release's Lua code is not.
fn ensure_harness(root: &Path, lock: &Lock) -> Result<PathBuf> {
    let dir = root.join(format!("target/l3build-{}", lock.l3build_version));
    let stamp = dir.join(".sha256");
    if fs::read_to_string(&stamp).is_ok_and(|s| s.trim() == lock.l3build_sha256)
        && dir.join("regression-test.tex").is_file()
    {
        return Ok(dir);
    }
    println!(
        "fetching l3build {} test harness from {}",
        lock.l3build_version, lock.l3build_url
    );
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let zip = dir.join("l3build.tds.zip");
    let status = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--location", "-o"])
        .arg(&zip)
        .arg(&lock.l3build_url)
        .status()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !status.success() {
        return Err(format!("download of {} failed", lock.l3build_url));
    }
    let out = Command::new("sha256sum")
        .arg(&zip)
        .output()
        .map_err(|e| format!("cannot run sha256sum: {e}"))?;
    let digest = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    if digest != lock.l3build_sha256 {
        return Err(format!(
            "{}: sha256 {digest} does not match l3build_sha256 in xtask/pgf.lock",
            lock.l3build_url
        ));
    }
    let status = Command::new("unzip")
        .args(["-q", "-o", "-j"])
        .arg(&zip)
        .arg("tex/latex/l3build/*")
        .arg("-d")
        .arg(&dir)
        .status()
        .map_err(|e| format!("cannot run unzip: {e}"))?;
    if !status.success() || !dir.join("regression-test.tex").is_file() {
        return Err(format!(
            "{}: no tex/latex/l3build/regression-test.tex",
            lock.l3build_url
        ));
    }
    fs::remove_file(&zip).map_err(|e| e.to_string())?;
    fs::write(&stamp, format!("{}\n", lock.l3build_sha256)).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Creates the worker mirrors, the engine wrapper and the l3build driver;
/// returns the l3build invocation prefix.
///
/// l3build sets `TEXINPUTS` itself before calling the engine (observed:
/// `.:<checkout>/tex//:`), so the harness directory is prepended by a
/// wrapper script, `target/pgf-work/engine.sh`, that l3build runs as the
/// `luatex` binary. The reference and the candidate go through the same
/// wrapper.
fn prepare_workers(
    pgf: &Path,
    work: &Path,
    jobs: usize,
    engine: &EngineCmd,
    harness: &Path,
) -> Result<Vec<String>> {
    if work.exists() {
        fs::remove_dir_all(work).map_err(|e| format!("{}: {e}", work.display()))?;
    }
    for k in 0..jobs {
        util::link_tree(pgf, &work.join(format!("w{k}")), &[".git", "build"])?;
    }
    fs::create_dir_all(work.join("out")).map_err(|e| e.to_string())?;
    let wrapper = work.join("engine.sh");
    let script = format!(
        "#!/bin/sh\n\
         # Generated by `cargo xtask pgf`: the pinned l3build test harness first on TEXINPUTS.\n\
         TEXINPUTS={}:\"$TEXINPUTS\"\n\
         export TEXINPUTS\n\
         exec {} \"$@\"\n",
        util::shell_quote(&harness.to_string_lossy()),
        engine.shell_string()
    );
    fs::write(&wrapper, script).map_err(|e| format!("{}: {e}", wrapper.display()))?;
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", wrapper.display()))?;
    }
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
        "-- Generated by `cargo xtask pgf`. Runs l3build with engine `luatex`\n\
         -- mapped to engine.sh through the documented `specialformats` table.\n\
         specialformats = {{ latex = {{ luatex = {{ binary = {}, format = \"lualatex\" }} }} }}\n\
         dofile({})\n",
        lua_string(&util::shell_quote(&wrapper.to_string_lossy())),
        lua_string(&l3build)
    );
    fs::write(&driver, script).map_err(|e| format!("{}: {e}", driver.display()))?;
    Ok(vec!["texlua".into(), driver.to_string_lossy().into_owned()])
}

fn lua_string(s: &str) -> String {
    let mut level = 0;
    while s.contains(&format!("]{}]", "=".repeat(level))) {
        level += 1;
    }
    let eq = "=".repeat(level);
    format!("[{eq}[{s}]{eq}]")
}

fn run_tests(
    tests: Vec<Test>,
    work: &Path,
    jobs: usize,
    invocation: &[String],
    timeout: Duration,
) -> Result<Vec<Outcome>> {
    let total = tests.len();
    let queue = Mutex::new(VecDeque::from(tests));
    let results = Mutex::new(Vec::with_capacity(total));
    let errors = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for k in 0..jobs {
            let (queue, results, errors) = (&queue, &results, &errors);
            s.spawn(move || {
                let dir = work.join(format!("w{k}"));
                let mut initialized: Vec<String> = Vec::new();
                loop {
                    let Some(test) = queue.lock().expect("queue").pop_front() else {
                        break;
                    };
                    let rerun = initialized.contains(&test.config);
                    match run_one(&test, &dir, work, invocation, rerun, timeout) {
                        Ok(o) => {
                            if !rerun {
                                initialized.push(test.config.clone());
                            }
                            let mut r = results.lock().expect("results");
                            r.push(o.clone());
                            println!(
                                "[{:3}/{total}] {:4} {:7.1}s  {}",
                                r.len(),
                                o.status,
                                o.seconds,
                                test.id()
                            );
                        }
                        Err(e) => errors.lock().expect("errors").push(e),
                    }
                }
            });
        }
    });
    let errors = errors.into_inner().expect("errors");
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let mut results = results.into_inner().expect("results");
    results.sort_by_key(|o| {
        (
            CONFIGS.iter().position(|c| *c == o.test.config),
            o.test.name.clone(),
        )
    });
    Ok(results)
}

fn run_one(
    test: &Test,
    dir: &Path,
    work: &Path,
    invocation: &[String],
    rerun: bool,
    timeout: Duration,
) -> Result<Outcome> {
    let out_dir = work.join("out").join(&test.config);
    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let terminal = out_dir.join(format!("{}.txt", test.name));
    let mut cmd = Command::new("timeout");
    cmd.args(["--kill-after=10", &timeout.as_secs().to_string()])
        .args(invocation)
        .args(["check", "-c", &test.config, "-e", "luatex"]);
    if rerun {
        cmd.arg("--rerun");
    }
    cmd.arg(&test.name).current_dir(dir).env("MKTEXFMT", "0");
    // timeout(1) enforces the limit on the whole process group; the outer
    // limit only guards against timeout(1) itself hanging.
    let outcome = util::run_logged(&mut cmd, &terminal, timeout + Duration::from_secs(60))?;
    let code = outcome.status.and_then(|s| s.code());
    let testdir = dir.join("build").join(format!("test-{}", test.config));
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
        let e = m.entry(o.test.config.clone()).or_default();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_long_strings() {
        assert_eq!(lua_string("/a/b"), "[[/a/b]]");
        assert_eq!(lua_string("x]]y"), "[=[x]]y]=]");
    }

    #[test]
    fn lock_file_parses() {
        let lock = read_lock(&util::workspace_root().join("xtask/pgf.lock")).unwrap();
        assert_eq!(lock.commit.len(), 40);
        assert!(lock.repository.starts_with("https://"));
    }
}
