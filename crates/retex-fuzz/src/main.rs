//! A fuzzer for retex, on stable Rust and without external tools.
//!
//! * `retex-fuzz parsers [SECONDS] [TARGET...]` mutates seed files (fonts,
//!   images, PDF files, patterns, map files, bibliographies, indexes) and
//!   runs them through retex's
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
//!   Two targets make most of their inputs from scratch: `svg` random SVG
//!   documents ([`svggen`]) and `pdfout` random PDF files ([`pdfgen`]).
//! * `retex-fuzz repro TARGET FILE` runs one input in this process, and
//!   `retex-fuzz gen [tex|latex|svg|pdf] [SEED]` prints a random document.
//!
//! Findings go to `target/fuzz-findings/<target>/`: the input (`crash-<hash>.bin`
//! or `.tex`) and what happened (`.txt`). Build with
//! `cargo build --profile fuzz -p retex-fuzz -p retex`, which keeps
//! debug assertions.

mod fontgen;
mod latexgen;
mod lpeggen;
mod luagen;
mod mpgen;
mod mutate;
mod pdfgen;
mod runner;
mod svggen;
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

/// The hang limit of `target`: BibTeX stops a style that loops after
/// 2^28 function calls, some 15 s; MetaPost programs full of errors in
/// loops take as long in mpost.
fn hang_limit(target: Target) -> Duration {
    if matches!(target, Target::Bibtex | Target::Mp) {
        Duration::from_secs(30)
    } else {
        HANG
    }
}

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
        Some("regen") => {
            // The input a worker was running, from its state file.
            let (Some(t), Some(state), Some(out)) =
                (arg(1).and_then(Target::from_name), arg(2), arg(3))
            else {
                return usage();
            };
            let bytes = std::fs::read(state).expect("read the state file");
            let Ok(state) = <[u8; 8]>::try_from(bytes.as_slice()) else {
                eprintln!("regen: a state file has 8 bytes");
                return ExitCode::FAILURE;
            };
            let data = input(&mut Rng(u64::from_le_bytes(state)), t, &seeds(t));
            std::fs::write(out, data).expect("write the input");
            ExitCode::SUCCESS
        }
        Some("gen") => {
            // A generated document, for inspection.
            let seed = arg(2).and_then(|s| s.parse().ok()).unwrap_or(1u64) | 1;
            let doc = match arg(1) {
                Some("latex") => latexgen::document(&mut Rng(seed)).0.into_bytes(),
                Some("svg") => svggen::document(&mut Rng(seed)).into_bytes(),
                Some("pdf") => pdfgen::document(&mut Rng(seed)),
                Some("mp") => mpgen::program(&mut Rng(seed), seed % 4 == 1).into_bytes(),
                _ => texgen::document(&mut Rng(seed)).into_bytes(),
            };
            let _ = std::io::stdout().write_all(&doc);
            ExitCode::SUCCESS
        }
        Some("lpegdiff") => {
            let secs = arg(1).and_then(|s| s.parse().ok()).unwrap_or(60);
            lpeg_diff(Duration::from_secs(secs))
        }
        Some("lpegcheck") => lpeg_check(),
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
         retex-fuzz repro TARGET FILE\n       \
         retex-fuzz regen TARGET STATE-FILE OUT\n       retex-fuzz gen [tex|latex|svg|pdf|mp] [SEED]\n       \
         retex-fuzz lpegdiff [SECONDS]\n       retex-fuzz lpegcheck"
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
    let pdfs = root.join("crates/retex-pdf-reader/tests/data");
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
            let mut v = files_with_ext(&pdfs, "pdf", 1 << 20, 16);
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
        Target::Svg => {
            let mut v: Vec<PathBuf> = [
                "docs/logo/retex.svg",
                "web/favicon.svg",
                "samples/magazine/images/shade-sides.svg",
                "samples/magazine/images/shade-bottom.svg",
                "crates/retex-cli/tests/errors/image-svg/diagram.svg",
            ]
            .iter()
            .map(|p| root.join(p))
            .collect();
            v.extend(files_with_ext(
                &root.join("samples/magazine/images"),
                "svg",
                200_000,
                4,
            ));
            v
        }
        Target::Images => {
            let mut v = Vec::new();
            for ext in ["gif", "webp", "tiff"] {
                v.extend(files_with_ext(&images, ext, 1 << 20, 16));
            }
            v.push(root.join("crates/retex-cli/tests/data/gradient.jp2"));
            v
        }
        Target::PdfOut => {
            let mut v = files_with_ext(&pdfs, "pdf", 1 << 20, 16);
            v.extend(files_with_ext(&root.join("samples/m1"), "pdf", 40_000, 3));
            v
        }
        Target::BibSyntax => files_with_ext(
            &root.join("crates/retex-bib/tests/data/biber/bib"),
            "bib",
            200_000,
            10,
        ),
        Target::Bibtex | Target::Makeindex => Vec::new(),
        Target::Mp => files_with_ext(
            &root.join("crates/retex-mp/src/testdata"),
            "mp",
            1 << 20,
            32,
        ),
        Target::Lpeg => files_with_ext(
            &root.join("crates/retex-lpeg/tests/lpeg/cases"),
            "lua",
            1 << 20,
            16,
        ),
        Target::Highlight => {
            let mut v = Vec::new();
            for (dir, ext) in [
                ("crates/retex-fuzz/src", "rs"),
                ("crates/retex-fuzz", "py"),
                ("tools", "py"),
                ("tools", "sh"),
                ("web", "json"),
                ("docs/logo", "svg"),
                (".", "md"),
                ("crates/retex-cli/tests/data/fuzz", "tex"),
            ] {
                v.extend(files_with_ext(&root.join(dir), ext, 64 << 10, 4));
            }
            v
        }
        Target::Lsp => {
            let mut v = files_with_ext(
                &root.join("crates/retex-cli/tests/data/fuzz"),
                "tex",
                64 << 10,
                16,
            );
            v.extend(tex(&["article.cls", "graphicx.sty", "sample2e.tex"]));
            v
        }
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
    match target {
        Target::Images => out.push(jbig2_seed()),
        Target::Bibtex => out.extend(bibtex_seeds()),
        Target::BibSyntax => out.extend(
            ["xampl.bib", "biblatex-examples.bib"]
                .iter()
                .filter_map(|n| kpsewhich(n).and_then(|p| std::fs::read(p).ok())),
        ),
        Target::Makeindex => out.extend(makeindex_seeds()),
        _ => {}
    }
    if out.is_empty() {
        out.push(b"seed".to_vec());
    }
    out
}

/// A one-page JBIG2 file: a page information segment, the end of the
/// page and of the file.
fn jbig2_seed() -> Vec<u8> {
    let mut d = b"\x97JB2\r\n\x1a\n\x01\x00\x00\x00\x01".to_vec();
    // Page information: 64 x 32 pixels at 3780 pixels per metre.
    d.extend_from_slice(&[0, 0, 0, 0, 48, 0, 1, 0, 0, 0, 19]);
    for v in [64u32, 32, 3780, 3780] {
        d.extend_from_slice(&v.to_be_bytes());
    }
    d.extend_from_slice(&[1, 0, 0]);
    // A generic region segment with a few bytes of data.
    d.extend_from_slice(&[0, 0, 0, 1, 38, 0, 1, 0, 0, 0, 26]);
    for v in [64u32, 32, 0, 0] {
        d.extend_from_slice(&v.to_be_bytes());
    }
    d.extend_from_slice(&[0, 1, 3, 0xfd, 2, 0xfe, 0xff, 0xff, 0xff, 0xff]);
    d.extend_from_slice(&[0, 0, 0, 2, 49, 0, 1, 0, 0, 0, 0]);
    d.extend_from_slice(&[0, 0, 0, 3, 51, 0, 0, 0, 0, 0, 0]);
    d
}

/// Inputs of `bibtex`: an `.aux` file, a style and a database,
/// separated by NUL bytes.
fn bibtex_seeds() -> Vec<Vec<u8>> {
    let read = |n: &str| kpsewhich(n).and_then(|p| std::fs::read(p).ok());
    let mut bibs: Vec<Vec<u8>> = ["xampl.bib", "biblatex-examples.bib"]
        .iter()
        .filter_map(|n| read(n))
        .collect();
    for b in &mut bibs {
        b.truncate(48 << 10);
    }
    let mut out = Vec::new();
    for (i, bst) in [
        "plain.bst",
        "alpha.bst",
        "unsrt.bst",
        "abbrv.bst",
        "apalike.bst",
    ]
    .iter()
    .enumerate()
    {
        let (Some(style), Some(bib)) = (read(bst), bibs.get(i % bibs.len().max(1))) else {
            continue;
        };
        let cites = if i % 2 == 0 {
            "\\citation{*}\n".to_owned()
        } else {
            "\\citation{knuth:1984}\n\\citation{whole-set}\n\\citation{aksin}\n\\citation{missing}\n".to_owned()
        };
        let aux = format!("\\relax\n{cites}\\bibstyle{{fuzz}}\n\\bibdata{{fuzz}}\n");
        let mut d = aux.into_bytes();
        d.push(targets::SEPARATOR);
        d.extend_from_slice(&style);
        d.push(targets::SEPARATOR);
        d.extend_from_slice(bib);
        out.push(d);
    }
    out
}

/// Inputs of `makeindex`: an `.idx` file and a style, separated by a NUL
/// byte.
fn makeindex_seeds() -> Vec<Vec<u8>> {
    let idx = "\\indexentry{alpha}{1}\n\\indexentry{alpha!beta}{2}\n\\indexentry{alpha!beta!gamma|textbf}{3}\n\
        \\indexentry{\"Ubel@\\\"{U}bel}{iv}\n\\indexentry{range|(}{5}\n\\indexentry{range|)}{9}\n\
        \\indexentry{see|see{alpha}}{4}\n\\indexentry{num@10}{1-2}\n\\indexentry{\"!quoted\"|}{12}\n\
        \\indexentry{Zeta|hyperpage}{A-3}\n\\indexentry{zeta}{xii}\n\\indexentry{$\\alpha$}{7}\n";
    let mut out = Vec::new();
    let mut styles: Vec<Vec<u8>> = ["gind.ist", "gglo.ist", "ltxdoc.ist"]
        .iter()
        .filter_map(|n| kpsewhich(n).and_then(|p| std::fs::read(p).ok()))
        .collect();
    styles.push(b"quote '+'\nlevel '>'\nactual '='\nencap '/'\npage_compositor \".\"\nheading_prefix \"{\\\\bf \"\nheadings_flag 1\nline_max 20\nindent_length 3\n".to_vec());
    for st in styles {
        let mut d = idx.as_bytes().to_vec();
        d.push(targets::SEPARATOR);
        d.extend_from_slice(&st);
        out.push(d);
    }
    out
}

/// The input for `target` made from random state `rng`.
fn input(rng: &mut Rng, target: Target, seeds: &[Vec<u8>]) -> Vec<u8> {
    let mut data = rng.pick(seeds).clone();
    let other = rng.pick(seeds);
    match target {
        Target::Otf if !rng.one_in(3) => mutate::mutate_sfnt(rng, &mut data, other),
        Target::Svg if !rng.one_in(3) => {
            data = svggen::document(rng).into_bytes();
            if rng.one_in(4) {
                let doc = data.clone();
                mutate(rng, &mut data, &doc);
            }
        }
        Target::Lpeg if !rng.one_in(3) => {
            let n = 1 + rng.below(20);
            data = lpeggen::cases(rng, n).into_bytes();
            if rng.one_in(6) {
                let doc = data.clone();
                mutate(rng, &mut data, &doc);
            }
        }
        Target::Mp if !rng.one_in(3) => {
            let plain = rng.one_in(2);
            data = mpgen::program(rng, plain).into_bytes();
            if rng.one_in(5) {
                let doc = data.clone();
                mutate(rng, &mut data, &doc);
            }
        }
        Target::PdfOut if !rng.one_in(4) => {
            data = pdfgen::document(rng);
            if rng.one_in(5) {
                let doc = data.clone();
                mutate(rng, &mut data, &doc);
            }
        }
        _ => mutate(rng, &mut data, other),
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
            .arg("--core=0")
            .arg(exe)
            .args([
                "worker",
                target.name(),
                &seed.to_string(),
                &secs.to_string(),
                &slot.to_string(),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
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
            "hang\n".to_owned()
        } else {
            // What the process said before it died (an allocation that
            // failed, a stack overflow), its last lines.
            let stderr = String::from_utf8_lossy(&out.stderr);
            let lines: Vec<&str> = stderr.lines().collect();
            let tail = lines[lines.len().saturating_sub(4)..].join("\n");
            format!("worker died: {}\n{tail}\n", out.status)
        };
        if let Ok(bytes) = std::fs::read(state_file(target, slot))
            && let Ok(state) = <[u8; 8]>::try_from(bytes.as_slice())
        {
            let mut rng = Rng(u64::from_le_bytes(state));
            let data = input(&mut rng, target, &seeds);
            let kind = if what.starts_with("hang") {
                "hang"
            } else {
                "crash"
            };
            if save(&dir, kind, "bin", &data, &what) {
                println!("{}: {}", target.name(), what.lines().next().unwrap_or(""));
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
        // The frames in retex's crates: where a panic in a dependency
        // came from.
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let lines: Vec<&str> = bt.lines().map(str::trim).collect();
        let frames: Vec<String> = lines
            .windows(2)
            .filter(|w| {
                w[1].starts_with("at ")
                    && w[1].contains("crates/retex-")
                    && !w[1].contains("retex-fuzz")
            })
            .map(|w| format!("{} {}", w[0], w[1]))
            .take(8)
            .collect();
        PANIC.with(|p| {
            *p.borrow_mut() = format!("panic at {at}: {msg}\n{}\n", frames.join("\n"));
        });
    }));
    let seeds = seeds(target);
    let dir = out_dir().join(target.name());
    let state = File::create(state_file(target, slot)).expect("state file");
    // The watchdog: the time (in ms since `start`) the current input began.
    static BEGAN: AtomicU64 = AtomicU64::new(u64::MAX);
    let start = Instant::now();
    let limit = hang_limit(target);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let began = BEGAN.load(Ordering::Relaxed);
            if began != u64::MAX
                && start.elapsed().as_millis() as u64 > began + limit.as_millis() as u64
            {
                // Not println!: it panics when the supervisor has gone
                // (a closed pipe), and the worker would then run on.
                let mut out = std::io::stdout();
                let _ = out.write_all(b"hang\n");
                let _ = out.flush();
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
                println!("{}: {}", target.name(), what.lines().next().unwrap_or(""));
                found += 1;
            }
        }
    }
    println!("runs {runs}");
    println!("found {found}");
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// LPeg against the reference

/// Runs each saved difference (`lpegdiff/diff-*.lua`) again with retex's
/// lpeg and lists those that still differ from the recorded texlua result,
/// one line per case (the file, then texlua's result), sorted by result.
fn lpeg_check() -> ExitCode {
    let dir = out_dir().join("lpegdiff");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("lpegcheck: no {}", dir.display());
        return ExitCode::FAILURE;
    };
    let (mut total, mut open) = (0usize, Vec::new());
    for e in entries.flatten() {
        let path = e.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !name.starts_with("diff-") || !name.ends_with(".lua") {
            continue;
        }
        let (Ok(src), Ok(what)) = (
            std::fs::read_to_string(&path),
            std::fs::read_to_string(path.with_extension("txt")),
        ) else {
            continue;
        };
        let Some(theirs) = what.lines().find_map(|l| l.strip_prefix("texlua: ")) else {
            continue;
        };
        total += 1;
        let ours = std::panic::catch_unwind(|| targets::lpeg_cases(&src))
            .unwrap_or_else(|_| "panic".to_owned());
        let ours = ours
            .lines()
            .find_map(|l| l.split_once('\t'))
            .map(|(_, b)| b);
        if ours != Some(theirs) {
            open.push(format!(
                "{theirs}\t{name}\tretex: {}",
                ours.unwrap_or("(none)")
            ));
        }
    }
    open.sort();
    for l in &open {
        println!("{l}");
    }
    eprintln!("lpegcheck: {} of {total} differences remain", open.len());
    ExitCode::SUCCESS
}

/// Runs random LPeg cases in the reference `texlua` and with retex's lpeg
/// for `duration`, and saves each case whose results differ (in
/// `lpegdiff/`, with both results).
fn lpeg_diff(duration: Duration) -> ExitCode {
    let dir = out_dir().join("lpegdiff");
    let _ = std::fs::create_dir_all(&dir);
    let work = std::env::temp_dir().join(format!("retex-lpegdiff-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&work);
    let driver = work.join("driver.lua");
    let _ = std::fs::write(&driver, targets::lpeg_driver());
    let mut rng = Rng(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
        | 1);
    let end = Instant::now() + duration;
    let (mut runs, mut found) = (0usize, 0usize);
    // The reference's output for case file `src`, or None if it failed
    // (an error, a crash, more than 10 s).
    let reference = |src: &str| -> Option<String> {
        let file = work.join("cases.lua");
        std::fs::write(&file, src).ok()?;
        let mut child = Command::new("timeout")
            .args(["10", "texlua"])
            .arg(&driver)
            .arg(&file)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut out = String::new();
        std::io::Read::read_to_string(child.stdout.as_mut()?, &mut out).ok()?;
        child.wait().ok()?.success().then_some(out)
    };
    let lines = |out: &str| -> std::collections::HashMap<String, String> {
        out.lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .collect()
    };
    while Instant::now() < end {
        let src = lpeggen::cases(&mut rng, 40);
        let ours = std::panic::catch_unwind(|| targets::lpeg_cases(&src))
            .unwrap_or_else(|_| "panic".to_owned());
        runs += 1;
        let cases: Vec<&str> = src.lines().filter(|l| l.starts_with("T(\"")).collect();
        let theirs = match reference(&src) {
            Some(out) if out.trim_end() == ours.trim_end() => continue,
            Some(out) => lines(&out),
            None => {
                // One case at a time: those that make the reference fail
                // are its own, the others compared.
                let mut all = std::collections::HashMap::new();
                for line in &cases {
                    let one = format!("{}{line}\n", lpeggen::PRELUDE);
                    match reference(&one) {
                        Some(out) => all.extend(lines(&out)),
                        None => {
                            let ours = targets::lpeg_cases(&one);
                            let what = format!("retex: {ours}\n");
                            let _ = save(&dir, "texlua-crash", "lua", one.as_bytes(), &what);
                        }
                    }
                }
                all
            }
        };
        let mine = lines(&ours);
        if !ours.contains('\t') || ours.contains("driver error") {
            // What stopped the whole file.
            let what = format!("retex: {}\n", ours.lines().last().unwrap_or(""));
            let _ = save(&dir, "retex-abort", "lua", src.as_bytes(), &what);
        }
        for line in &cases {
            let name = line[3..].split('"').next().unwrap_or("");
            let Some(a) = theirs.get(name) else {
                continue;
            };
            // A case missing from the file's output (the file stopped):
            // alone.
            let alone;
            let b = match mine.get(name) {
                Some(b) => Some(b),
                None => {
                    let one = format!("{}{line}\n", lpeggen::PRELUDE);
                    alone = lines(&targets::lpeg_cases(&one));
                    alone.get(name)
                }
            };
            if Some(a) != b {
                let case = format!("{}{line}\n", lpeggen::PRELUDE);
                let b = b.map_or("(none)", String::as_str);
                let what = format!("texlua: {a}\nretex:  {b}\n");
                if save(&dir, "diff", "lua", case.as_bytes(), &what) {
                    found += 1;
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    println!(
        "lpegdiff: {runs} files of 40 cases, {found} new difference(s) in {}",
        dir.display()
    );
    ExitCode::SUCCESS
}
