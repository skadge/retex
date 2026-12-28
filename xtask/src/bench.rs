//! `cargo xtask bench`: wall-clock comparison against `lualatex`.
//!
//! Both engines compile the input in their own temporary directory (a copy of
//! the input's directory), once as a warm-up and then `--runs` times. Every
//! measured run therefore starts from the same state: auxiliary files from
//! the previous run present, font caches warm. The command prints the median
//! and minimum wall time of each engine and the speedup (ratio of medians),
//! and fails if the speedup is below `--min-speedup`.
//!
//! `bench/baseline.json` records lualatex timings on the reference machine
//! (`--save-baseline` updates the entry for the input). When an entry
//! exists, the current lualatex median is compared with it, which shows
//! whether the machine is in the same state as when the baseline was taken.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use crate::util::{self, Args, EngineCmd, Result, TempDir};

const USAGE: &str = "usage: cargo xtask bench FILE.tex [--engine CMD] [--runs N] \
                     [--min-speedup X] [--save-baseline]";

/// Timings of one engine.
struct Timing {
    samples: Vec<f64>,
    failed_runs: usize,
    /// Whether the last run left a PDF of the document.
    produced_pdf: bool,
}

/// Runs the command; returns whether the speedup target was met.
pub fn run(mut args: Args) -> Result<bool> {
    let root = util::workspace_root();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let engine = args
        .value(&["--engine"])?
        .unwrap_or_else(|| root.join("target/release/retex").to_string_lossy().into());
    let mut engine = EngineCmd::parse(&engine, &cwd)?;
    // Each run is a complete build of the unchanged document.
    if Path::new(&engine.program)
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with("retex"))
    {
        engine.args.push("--force".into());
    }
    let runs = args.parsed::<usize>(&["--runs", "-n"])?.unwrap_or(5).max(1);
    let min_speedup = args.parsed::<f64>(&["--min-speedup"])?.unwrap_or(10.0);
    let save = args.flag("--save-baseline");
    let files = args.positional()?;
    let [file] = files.as_slice() else {
        return Err(USAGE.into());
    };
    let file = std::fs::canonicalize(file).map_err(|e| format!("{file}: {e}"))?;
    util::require_tools(&["lualatex"])?;
    engine.check_exists()?;
    let key = util::display_path(&file);

    let reference = EngineCmd {
        program: "lualatex".into(),
        args: vec![],
    };
    println!("bench {key}: 1 warm-up run, then {runs} measured runs per engine");
    let r = time_engine(&reference, &file, runs)?;
    let c = time_engine(&engine, &file, runs)?;
    let (rmed, rmin) = util::median_min(&r.samples);
    let (cmed, cmin) = util::median_min(&c.samples);
    println!();
    println!("reference: lualatex; candidate: {}", engine.shell_string());
    println!("{:<12} {:>10} {:>10}", "engine", "median (s)", "min (s)");
    println!("{:<12} {:>10.4} {:>10.4}", "reference", rmed, rmin);
    println!("{:<12} {:>10.4} {:>10.4}", "candidate", cmed, cmin);
    let speedup = rmed / cmed;
    println!("speedup (median lualatex / median candidate): {speedup:.2}x (target {min_speedup}x)");
    if r.failed_runs > 0 || c.failed_runs > 0 {
        println!(
            "note: non-zero exit status in {} lualatex and {} candidate run(s)",
            r.failed_runs, c.failed_runs
        );
    }

    let baseline_path = root.join("bench/baseline.json");
    let mut baseline = util::read_json(&baseline_path).unwrap_or_else(|| json!({}));
    if let Some(recorded) = baseline
        .pointer(&format!(
            "/inputs/{}/lualatex/median_s",
            json_escape_pointer(&key)
        ))
        .and_then(Value::as_f64)
    {
        let drift = (rmed / recorded - 1.0) * 100.0;
        println!("recorded lualatex median for {key}: {recorded:.4} s (now {drift:+.0}%)");
    }
    if save {
        let entry = json!({
            "lualatex": {
                "median_s": round4(rmed),
                "min_s": round4(rmin),
                "runs": runs,
                "version": reference.version_line(),
                "recorded_unix": util::unix_now(),
            }
        });
        if !baseline.is_object() {
            baseline = json!({});
        }
        let obj = baseline.as_object_mut().expect("object");
        obj.entry("machine")
            .or_insert_with(|| json!(machine_description()));
        let inputs = obj.entry("inputs").or_insert_with(|| json!({}));
        if let Some(inputs) = inputs.as_object_mut() {
            inputs.insert(key.clone(), entry);
        }
        util::write_json(&baseline_path, &baseline)?;
        println!(
            "saved lualatex timings to {}",
            util::display_path(&baseline_path)
        );
    }
    let mut ok = true;
    if r.produced_pdf && !c.produced_pdf {
        println!("bench: FAILED: the candidate produced no PDF (timings are meaningless)");
        ok = false;
    }
    if speedup < min_speedup {
        println!("bench: FAILED: speedup {speedup:.2}x is below {min_speedup}x");
        ok = false;
    }
    Ok(ok)
}

fn time_engine(engine: &EngineCmd, file: &Path, runs: usize) -> Result<Timing> {
    let dir = TempDir::new("bench", false)?;
    util::copy_document_dir(file, dir.path())?;
    let name = file
        .file_name()
        .ok_or("no file name")?
        .to_string_lossy()
        .into_owned();
    let mut samples = Vec::with_capacity(runs);
    let mut failed_runs = 0;
    for i in 0..=runs {
        let mut cmd = engine.command();
        cmd.arg("-interaction=nonstopmode")
            .arg(&name)
            .current_dir(dir.path());
        util::deterministic_env(&mut cmd);
        let out = dir.path().join(".xtask-terminal.txt");
        let outcome = util::run_logged(&mut cmd, &out, Duration::from_secs(3600))?;
        let success = outcome.status.is_some_and(|s| s.success());
        if i == 0 {
            eprintln!(
                "  {}: warm-up {:.3} s{}",
                engine.shell_string(),
                outcome.elapsed.as_secs_f64(),
                if success { "" } else { " (non-zero exit)" }
            );
            continue;
        }
        if !success {
            failed_runs += 1;
        }
        samples.push(outcome.elapsed.as_secs_f64());
    }
    let mut pdf = name.trim_end_matches(".tex").to_string();
    pdf.push_str(".pdf");
    Ok(Timing {
        samples,
        failed_runs,
        produced_pdf: dir.path().join(pdf).is_file(),
    })
}

fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

/// Escapes a JSON pointer token (RFC 6901).
fn json_escape_pointer(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}

fn machine_description() -> String {
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("model name"))
                .map(|l| l.trim_start_matches([' ', '\t', ':']).to_string())
        })
        .unwrap_or_else(|| "unknown CPU".into());
    let kernel = Command::new("uname")
        .arg("-sr")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    format!("{cpu}, {cores} threads, {kernel}")
}
