//! A fuzzer for retex, on stable Rust and without external tools.
//!
//! * `retex-fuzz parsers [SECONDS] [TARGET...]` mutates seed files (fonts,
//!   images, PDF files, patterns, map files) and runs them through retex's
//!   parsers ([`targets`]). Each target runs in a worker process that
//!   catches panics; the supervisor restarts workers that abort, overflow
//!   their stack or run out of memory, and regenerates the input that
//!   killed them from the random state the worker recorded before running
//!   it.
//! * `retex-fuzz tex [SECONDS] [JOBS]` runs random ini-mode TeX input
//!   through the `retex` binary ([`texgen`], with Lua chunks from
//!   [`luagen`] and OpenType fonts from [`fontgen`]), and
//!   `retex-fuzz latex [SECONDS] [JOBS]` random LaTeX documents
//!   ([`latexgen`]); [`runner`] runs them.
//! * `retex-fuzz repro TARGET FILE` runs one input in this process, and
//!   `retex-fuzz gen [tex|latex] [SEED]` prints a random document.
//!
//! Findings go to `target/fuzz-findings/<target>/`: the input (`crash-<hash>.bin`
//! or `.tex`) and what happened (`.txt`). Build with
//! `cargo build --profile fuzz -p retex-fuzz -p retex`, which keeps
//! debug assertions.

mod fontgen;
mod latexgen;
mod luagen;
mod mutate;
mod runner;
mod targets;
mod texgen;

use std::cell::RefCell;
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use mutate::{Rng, mutate};
use targets::Target;

/// Inputs taking longer than this count as hangs.
const HANG: Duration = Duration::from_secs(10);

/// The worker's exit code after a hang.
const HANG_EXIT: i32 = 86;

/// The address-space limit of a worker, in bytes.
const MEMORY_LIMIT: u64 = 4 << 30;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    match arg(0) {
        Some("parsers") => {
            let secs = arg(1).and_then(|s| s.parse().ok()).unwrap_or(60);
            let names = args.get(2..).unwrap_or_default();
            let targets: Vec<Target> = if names.is_empty() {
                targets::ALL.to_vec()
            } else {
                names.iter().filter_map(|n| Target::from_name(n)).collect()
            };
            supervise(&targets, Duration::from_secs(secs))
        }
        Some("worker") => {
            let (Some(t), Some(seed), Some(secs)) = (
                arg(1).and_then(Target::from_name),
                arg(2).and_then(|s| s.parse().ok()),
                arg(3).and_then(|s| s.parse().ok()),
            ) else {
                return usage();
            };
            let slot = arg(4).and_then(|s| s.parse().ok()).unwrap_or(0);
            worker(t, seed, Duration::from_secs(secs), slot)
        }
        Some("repro") => {
            let (Some(t), Some(file)) = (arg(1).and_then(Target::from_name), arg(2)) else {
                return usage();
            };
            let data = std::fs::read(file).expect("read the input");
            let start = Instant::now();
            t.run(&data);
            println!("no crash ({:.2?})", start.elapsed());
            ExitCode::SUCCESS
        }
        Some("gen") => {
            // A generated document, for inspection.
            let seed = arg(2).and_then(|s| s.parse().ok()).unwrap_or(1u64) | 1;
            let doc = match arg(1) {
                Some("latex") => latexgen::document(&mut Rng(seed)).0,
                _ => texgen::document(&mut Rng(seed)),
            };
            print!("{doc}");
            ExitCode::SUCCESS
        }
        Some(m @ ("tex" | "latex")) => {
            let mode = if m == "tex" {
                &texgen::MODE
            } else {
                &latexgen::MODE
            };
            let secs = arg(1).and_then(|s| s.parse().ok()).unwrap_or(60);
            let jobs = arg(2).and_then(|s| s.parse().ok()).unwrap_or(4);
            runner::fuzz(mode, &out_dir(), Duration::from_secs(secs), jobs)
        }
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: retex-fuzz parsers [SECONDS] [TARGET...]\n       \
         retex-fuzz tex [SECONDS] [JOBS]\n       retex-fuzz latex [SECONDS] [JOBS]\n       \
         retex-fuzz repro TARGET FILE\n       retex-fuzz gen [tex|latex] [SEED]"
    );
    ExitCode::FAILURE
}

/// `target/fuzz-findings` in the workspace.
fn out_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fuzz-findings")
}

/// A short hash of `data` for file names.
fn hash(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h = (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Saves a finding unless the same input was saved before. Returns whether
/// it is new.
fn save(dir: &Path, kind: &str, ext: &str, data: &[u8], what: &str) -> bool {
    let _ = std::fs::create_dir_all(dir);
    let base = dir.join(format!("{kind}-{}", hash(data)));
    let input = base.with_extension(ext);
    if input.exists() {
        return false;
    }
    let _ = std::fs::write(&input, data);
    let _ = std::fs::write(base.with_extension("txt"), what);
    true
}

// ---------------------------------------------------------------------------
// Seeds

/// The path of a TeX file, through `kpsewhich`.
fn kpsewhich(name: &str) -> Option<PathBuf> {
    let out = Command::new("kpsewhich").arg(name).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// Installed fonts with these file names, through `fc-list`.
fn system_fonts(names: &[&str]) -> Vec<PathBuf> {
    let Ok(out) = Command::new("fc-list").args(["-f", "%{file}\\n"]).output() else {
        return Vec::new();
    };
    let list = String::from_utf8_lossy(&out.stdout);
    let mut found: Vec<PathBuf> = names
        .iter()
        .filter_map(|n| {
            list.lines()
                .find(|l| Path::new(l).file_name().is_some_and(|f| f == *n))
                .map(PathBuf::from)
        })
        .collect();
    found.dedup();
    found
}

/// Files in `dir` with extension `ext`, smallest first, at most `n`.
fn files_with_ext(dir: &Path, ext: &str, max_size: u64, n: usize) -> Vec<PathBuf> {
    let mut found: Vec<(u64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.len(), p)))
        .filter(|(len, _)| *len <= max_size)
        .collect();
    found.sort();
    found.into_iter().take(n).map(|(_, p)| p).collect()
}

/// The seed inputs of `target`, at most `limit` bytes each.
fn seeds(target: Target) -> Vec<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let images = root.join("crates/retex-image/tests/data");
    let tex =
        |names: &[&str]| -> Vec<PathBuf> { names.iter().filter_map(|n| kpsewhich(n)).collect() };
    let paths: Vec<PathBuf> = match target {
        Target::Otf => {
            let mut v = tex(&[
                "lmmono10-regular.otf",
                "lmroman10-regular.otf",
                "texgyrepagella-regular.otf",
                "latinmodern-math.otf",
                "texgyretermes-math.otf",
                "DejaVuSans.ttf",
                "DejaVuSansMono.ttf",
            ]);
            // Complex scripts, a math font with TrueType outlines and
            // variable fonts (CFF2 and TrueType), where installed.
            v.extend(system_fonts(&[
                "NotoSansHebrew-Regular.ttf",
                "NotoNaskhArabic-Regular.ttf",
                "NotoSansDevanagari-Regular.ttf",
                "NotoSansMath-Regular.ttf",
                "Cantarell-VF.otf",
                "Ubuntu[wdth,wght].ttf",
            ]));
            v
        }
        Target::Tfm => tex(&["cmr10.tfm", "cmmi10.tfm", "cmex10.tfm", "ptmr8r.tfm"]),
        Target::Vf => tex(&["ptmr7t.vf", "pplr7t.vf", "ptmb7t.vf"]),
        Target::Type1 => tex(&["cmr10.pfb", "cmmi10.pfb"]),
        Target::Png => files_with_ext(&images, "png", 1 << 20, 16),
        Target::Jpeg => files_with_ext(&images, "jpg", 1 << 20, 16),
        Target::Pdf => {
            let mut v = files_with_ext(&images, "pdf", 1 << 20, 16);
            for m in ["m1", "m4", "m5"] {
                v.extend(files_with_ext(
                    &root.join("samples").join(m),
                    "pdf",
                    40_000,
                    3,
                ));
            }
            v
        }
        Target::Hyph => tex(&["hyphen.tex", "hyph-el-monoton.pat.txt"]),
        Target::Text => tex(&["8r.enc", "cm-super-t1.enc", "pdftex.map", "lm.map"]),
    };
    let mut out: Vec<Vec<u8>> = paths
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .map(|mut d| {
            // Large map files: their start is enough.
            if target == Target::Text {
                d.truncate(64 << 10);
            }
            d
        })
        .collect();
    if target == Target::Hyph {
        // Serialized languages, from the pattern files.
        let serialized: Vec<Vec<u8>> = out
            .iter()
            .map(|d| {
                let mut lang = retex_hyph::Language::new();
                lang.add_patterns(&String::from_utf8_lossy(d));
                lang.to_bytes()
            })
            .collect();
        out.extend(serialized);
    }
    if out.is_empty() {
        out.push(b"seed".to_vec());
    }
    out
}

/// The input for `target` made from random state `rng`.
fn input(rng: &mut Rng, target: Target, seeds: &[Vec<u8>]) -> Vec<u8> {
    let mut data = rng.pick(seeds).clone();
    let other = rng.pick(seeds);
    if target == Target::Otf && !rng.one_in(3) {
        mutate::mutate_sfnt(rng, &mut data, other);
    } else {
        mutate(rng, &mut data, other);
    }
    data
}

// ---------------------------------------------------------------------------
// Supervisor

/// The file where a worker records its random state; `slot` tells
/// workers for the same target apart (`parsers 60 otf otf`).
fn state_file(target: Target, slot: usize) -> PathBuf {
    out_dir()
        .join(target.name())
        .join(format!("current-{slot}"))
}

fn supervise(targets: &[Target], duration: Duration) -> ExitCode {
    let exe = std::env::current_exe().expect("own path");
    let end = Instant::now() + duration;
    let mut seed: u64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
        | 1;
    let mut found = 0;
    std::thread::scope(|s| {
        let handles: Vec<_> = targets
            .iter()
            .enumerate()
            .map(|(slot, &t)| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1) | 1;
                let (exe, start) = (&exe, seed);
                s.spawn(move || supervise_target(exe, t, start, end, slot))
            })
            .collect();
        for h in handles {
            found += h.join().unwrap_or(0);
        }
    });
    println!("{found} new finding(s) in {}", out_dir().display());
    if found == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Runs workers for `target` until `end`; returns the number of new
/// findings from workers that died.
fn supervise_target(exe: &Path, target: Target, mut seed: u64, end: Instant, slot: usize) -> usize {
    let seeds = seeds(target);
    let dir = out_dir().join(target.name());
    let mut found = 0;
    let mut runs = 0u64;
    while Instant::now() < end {
        let secs = end
            .saturating_duration_since(Instant::now())
            .as_secs()
            .max(1);
        let _ = std::fs::create_dir_all(&dir);
        let status = Command::new("prlimit")
            .arg(format!("--as={MEMORY_LIMIT}"))
            .arg(exe)
            .args([
                "worker",
                target.name(),
                &seed.to_string(),
                &secs.to_string(),
                &slot.to_string(),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output();
        let Ok(out) = status else {
            eprintln!("cannot start the worker (is prlimit installed?)");
            return found;
        };
        let stdout = String::from_utf8_lossy(&out.stdout);
        let last = |key: &str| {
            stdout
                .lines()
                .filter_map(|l| l.strip_prefix(key))
                .next_back()
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        runs += last("runs ").unwrap_or(0);
        found += last("found ").unwrap_or(0) as usize;
        if out.status.success() {
            break;
        }
        // The worker died: regenerate the input it was running.
        let what = if out.status.code() == Some(HANG_EXIT) {
            "hang".to_owned()
        } else {
            format!("worker died: {}", out.status)
        };
        if let Ok(bytes) = std::fs::read(state_file(target, slot))
            && let Ok(state) = <[u8; 8]>::try_from(bytes.as_slice())
        {
            let mut rng = Rng(u64::from_le_bytes(state));
            let data = input(&mut rng, target, &seeds);
            let kind = if what == "hang" { "hang" } else { "crash" };
            if save(&dir, kind, "bin", &data, &what) {
                println!("{}: {what}", target.name());
                found += 1;
            }
        }
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1) | 1;
    }
    println!("{}: {runs} inputs", target.name());
    found
}

// ---------------------------------------------------------------------------
// Worker

thread_local! {
    /// The message and location of the last panic.
    static PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

fn worker(target: Target, seed: u64, duration: Duration, slot: usize) -> ExitCode {
    std::panic::set_hook(Box::new(|info| {
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let at = info.location().map(|l| l.to_string()).unwrap_or_default();
        PANIC.with(|p| *p.borrow_mut() = format!("panic at {at}: {msg}"));
    }));
    let seeds = seeds(target);
    let dir = out_dir().join(target.name());
    let state = File::create(state_file(target, slot)).expect("state file");
    // The watchdog: the time (in ms since `start`) the current input began.
    static BEGAN: AtomicU64 = AtomicU64::new(u64::MAX);
    let start = Instant::now();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let began = BEGAN.load(Ordering::Relaxed);
            if began != u64::MAX
                && start.elapsed().as_millis() as u64 > began + HANG.as_millis() as u64
            {
                println!("hang");
                let _ = std::io::stdout().flush();
                std::process::exit(HANG_EXIT);
            }
        }
    });
    let mut rng = Rng(seed);
    let (mut runs, mut found) = (0u64, 0u64);
    while start.elapsed() < duration {
        let _ = state.write_at(&rng.0.to_le_bytes(), 0);
        let data = input(&mut rng, target, &seeds);
        BEGAN.store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
        let result = std::panic::catch_unwind(|| target.run(&data));
        BEGAN.store(u64::MAX, Ordering::Relaxed);
        runs += 1;
        if result.is_err() {
            let what = PANIC.with(|p| p.borrow().clone());
            if save(&dir, "crash", "bin", &data, &what) {
                println!("{}: {what}", target.name());
                found += 1;
            }
        }
    }
    println!("runs {runs}");
    println!("found {found}");
    ExitCode::SUCCESS
}
