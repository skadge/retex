//! Runs random documents through the `retex` binary.
//!
//! Each document runs in batch mode in a scratch directory. A panic (exit
//! code 101, or "panicked" in its output) or a signal is a crash. A
//! timeout is a hang only if the reference engine (luatex or lualatex)
//! finishes the same input in time.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::mutate::Rng;

/// A kind of document.
pub struct Mode {
    /// The name of the findings directory and of the mode in messages.
    pub name: &'static str,
    /// Makes a document; the second value is extra arguments for retex.
    pub generate: fn(&mut Rng) -> (String, Vec<&'static str>),
    /// Arguments for both engines before the file name.
    pub args: &'static [&'static str],
    /// The reference engine.
    pub reference: &'static str,
    /// The time limit of one run.
    pub timeout: Duration,
    /// Runs each document twice in the same directory (the second run
    /// reads the auxiliary files and preamble snapshot of the first).
    pub twice: fn(&mut Rng) -> bool,
}

/// How one run ended.
enum Outcome {
    Fine,
    Crash(String),
    Timeout,
}

/// Kills process group `pgid` (the engine and processes it forked, such
/// as the holder of a preamble snapshot).
fn kill_group(pgid: u32) {
    let _ = Command::new("kill")
        .args(["-s", "KILL", "--", &format!("-{pgid}")])
        .stderr(Stdio::null())
        .status();
}

/// Runs `cmd` on `dir/fuzz.tex` with a time limit. The engine runs in its
/// own process group, which is killed at the end, and its output goes to
/// files, so that a forked process cannot outlive the run or keep it
/// waiting.
fn run(cmd: &Path, args: &[&str], dir: &Path, timeout: Duration) -> Outcome {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    let (Ok(out), Ok(err)) = (
        File::create(dir.join("stdout.txt")),
        File::create(dir.join("stderr.txt")),
    ) else {
        return Outcome::Fine;
    };
    let Ok(mut child) = Command::new(cmd)
        .args(args)
        .args(["-interaction=batchmode", "fuzz.tex"])
        .current_dir(dir)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
    else {
        return Outcome::Fine;
    };
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => break None,
        }
    };
    kill_group(child.id());
    let Some(status) = status else {
        let _ = child.wait();
        return Outcome::Timeout;
    };
    let read = |f: &str| {
        String::from_utf8_lossy(&std::fs::read(dir.join(f)).unwrap_or_default()).into_owned()
    };
    let (stdout, stderr) = (read("stdout.txt"), read("stderr.txt"));
    let panicked = stderr.contains("panicked") || stdout.contains("panicked");
    if panicked || status.code() == Some(101) || status.signal().is_some() {
        let msg = stderr.lines().find(|l| l.contains("panicked")).map_or_else(
            || format!("{status}\n{stderr}"),
            |l| format!("{l}\n{stderr}"),
        );
        return Outcome::Crash(msg);
    }
    Outcome::Fine
}

/// Writes `doc` to a fresh `dir/fuzz.tex`.
fn prepare(dir: &Path, doc: &str) {
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join("fuzz.tex"), doc);
}

/// The `retex` binary built with the fuzz profile (or release).
fn retex_binary() -> Option<PathBuf> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    ["fuzz/retex", "release/retex"]
        .iter()
        .map(|p| target.join(p))
        .find(|p| p.exists())
}

/// Runs random documents of `mode` for `duration` on `jobs` threads.
pub fn fuzz(mode: &Mode, out: &Path, duration: Duration, jobs: usize) -> ExitCode {
    let Some(retex) = retex_binary() else {
        eprintln!("build retex first: cargo build --profile fuzz -p retex");
        return ExitCode::FAILURE;
    };
    println!("fuzzing {} ({})", retex.display(), mode.name);
    let found_dir = out.join(mode.name);
    let end = Instant::now() + duration;
    let runs = AtomicUsize::new(0);
    let found = AtomicUsize::new(0);
    let base = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64);
    std::thread::scope(|s| {
        for j in 0..jobs {
            let (retex, found_dir, runs, found) = (&retex, &found_dir, &runs, &found);
            s.spawn(move || {
                let mut rng = Rng((base ^ (j as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1);
                let dir = std::env::temp_dir().join(format!(
                    "retex-fuzz-{}-{}-{j}",
                    mode.name,
                    std::process::id()
                ));
                while Instant::now() < end {
                    let (doc, extra) = (mode.generate)(&mut rng);
                    let twice = (mode.twice)(&mut rng);
                    let args: Vec<&str> = extra.iter().chain(mode.args).copied().collect();
                    runs.fetch_add(1, Ordering::Relaxed);
                    prepare(&dir, &doc);
                    let mut outcome = run(retex, &args, &dir, mode.timeout);
                    let mut how = format!("retex {}", args.join(" "));
                    if twice && matches!(outcome, Outcome::Fine) {
                        outcome = run(retex, &args, &dir, mode.timeout);
                        how.push_str(", run twice in the same directory");
                    }
                    match outcome {
                        Outcome::Fine => {}
                        Outcome::Crash(msg) => {
                            let what = format!("{how}\n{msg}");
                            if crate::save(found_dir, "crash", "tex", doc.as_bytes(), &what) {
                                println!("{}: {}", mode.name, msg.lines().next().unwrap_or(""));
                                found.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        Outcome::Timeout => {
                            // A hang only if the reference engine finishes.
                            prepare(&dir, &doc);
                            let reference = Path::new(mode.reference);
                            if let Outcome::Fine = run(reference, mode.args, &dir, mode.timeout)
                                && crate::save(
                                    found_dir,
                                    "hang",
                                    "tex",
                                    doc.as_bytes(),
                                    &format!("{how}\ntimeout; {} finishes", mode.reference),
                                )
                            {
                                println!("{}: hang", mode.name);
                                found.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
                let _ = std::fs::remove_dir_all(&dir);
            });
        }
    });
    let found = found.load(Ordering::Relaxed);
    println!(
        "{}: {} documents, {found} new finding(s) in {}",
        mode.name,
        runs.load(Ordering::Relaxed),
        found_dir.display()
    );
    if found == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
