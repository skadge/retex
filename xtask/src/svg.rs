//! `cargo xtask svg`: retex's SVG conversion on resvg's test suite.
//!
//! resvg's repository is checked out into `target/resvg` at the commit
//! pinned in `xtask/svg.lock` (shallow and sparse: the tests, their fonts
//! and resources only). Each test is an SVG file with resvg's rendering
//! as a PNG file; resvg checks those renderings against browsers. The
//! `svg2pdf` example of `retex-image` converts each file, `pdftoppm`
//! renders the PDF at the PNG's size, and the two are compared: a pixel
//! is wrong if no reference pixel within one pixel of it is within 80 in
//! every channel (anti-aliasing differs between renderers), and a test
//! passes with less than 1% wrong pixels. A test that fails is rendered
//! again with Ghostscript, which draws tiling patterns without poppler's
//! seams between tiles.
//!
//! Text uses the suite's fonts, and its generic families (Noto Serif,
//! Noto Sans, Noto Mono). Filters are not converted: tests of filters
//! (`filters/`, and others whose name contains `filter` or `feImage`) are
//! reported separately. The gate is that every test passing in
//! `bench/svg-baseline.json` still passes.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::l3build::{Lock, git};
use crate::util::{self, Args, Result};

const USAGE: &str = "usage: cargo xtask svg [--filter TEXT] [-j N] [--save-baseline] [--list]";

/// The result of one test.
struct Outcome {
    test: String,
    status: &'static str,
    wrong: f64,
    note: String,
}

/// Runs the command; returns whether the gate passed.
pub fn run(mut args: Args) -> Result<bool> {
    let filter = args.value(&["--filter"])?;
    let jobs = args
        .parsed::<usize>(&["-j", "--jobs"])?
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()));
    let save = args.flag("--save-baseline");
    let list = args.flag("--list");
    let rest = args.positional()?;
    if !rest.is_empty() {
        return Err(USAGE.into());
    }
    util::require_tools(&["git", "pdftoppm", "gs", "pdfinfo"])?;
    let root = util::workspace_root();
    let lock = Lock::read(&root.join("xtask/svg.lock"))?;
    let (repository, commit) = (lock.repository()?, lock.commit()?);
    let checkout = root.join("target/resvg");
    ensure_sparse_checkout(&checkout, &repository, &commit)?;
    let tests_dir = checkout.join("crates/resvg/tests/tests");
    let fonts = checkout.join("crates/resvg/tests/fonts");
    let mut tests = Vec::new();
    collect(&tests_dir, &mut tests);
    tests.sort();
    let tests: Vec<PathBuf> = tests
        .into_iter()
        .filter(|t| {
            let id = test_id(&tests_dir, t);
            filter.as_ref().is_none_or(|f| id.contains(f.as_str()))
        })
        .collect();
    if list {
        for t in &tests {
            println!("{}", test_id(&tests_dir, t));
        }
        println!("{} tests", tests.len());
        return Ok(true);
    }
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--release",
            "-p",
            "retex-image",
            "--example",
            "svg2pdf",
        ])
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err("building svg2pdf failed".into());
    }
    let bin = root.join("target/release/examples/svg2pdf");
    let work = root.join("target/svg-work");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    println!(
        "resvg {} ({} tests, {jobs} workers)",
        lock.get("release")?,
        tests.len()
    );
    let queue = Mutex::new(tests.iter().collect::<Vec<_>>());
    let results = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let Some(t) = queue.lock().expect("queue").pop() else {
                        break;
                    };
                    let o = run_one(&bin, &tests_dir, &fonts, &work, t);
                    results.lock().expect("results").push(o);
                }
            });
        }
    });
    let mut results = results.into_inner().expect("results");
    results.sort_by(|a, b| a.test.cmp(&b.test));

    // Per category, filters apart.
    let mut cats: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    let (mut pass, mut total) = (0, 0);
    for o in &results {
        let cat = if is_filter_test(&o.test) {
            "(filters)".to_owned()
        } else {
            o.test.split('/').next().unwrap_or("").to_owned()
        };
        let e = cats.entry(cat.clone()).or_default();
        e.1 += 1;
        if o.status == "pass" {
            e.0 += 1;
        }
        if cat != "(filters)" {
            total += 1;
            if o.status == "pass" {
                pass += 1;
            }
        }
    }
    for (cat, (p, t)) in &cats {
        println!("{cat:<16} {p:5} of {t:5}");
    }
    println!(
        "passes {pass} of {total} tests outside filters ({:.1}%)",
        100.0 * pass as f64 / total.max(1) as f64
    );
    let doc = json!({
        "repository": repository,
        "commit": commit,
        "release": lock.get("release")?,
        "tests": results.iter().map(|o| json!({
            "test": o.test,
            "status": o.status,
            "wrong": (o.wrong * 1e4).round() / 1e4,
            "note": o.note,
        })).collect::<Vec<Value>>(),
    });
    let results_path = root.join(if save {
        "bench/svg-baseline.json"
    } else {
        "bench/svg-results.json"
    });
    util::write_json(&results_path, &doc)?;
    println!("results written to {}", util::display_path(&results_path));
    if save {
        return Ok(true);
    }
    // The gate: nothing that passed in the baseline fails.
    let baseline = util::read_json(&root.join("bench/svg-baseline.json"));
    let passed: std::collections::HashSet<String> = baseline
        .as_ref()
        .and_then(|b| b.get("tests"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|t| t.get("status").and_then(Value::as_str) == Some("pass"))
        .filter_map(|t| t.get("test").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let regressed: Vec<&Outcome> = results
        .iter()
        .filter(|o| o.status != "pass" && passed.contains(&o.test))
        .collect();
    for o in &regressed {
        println!(
            "regressed: {} ({}, {:.2}% wrong) {}",
            o.test,
            o.status,
            o.wrong * 100.0,
            o.note
        );
    }
    Ok(regressed.is_empty())
}

fn is_filter_test(id: &str) -> bool {
    id.starts_with("filters/") || id.contains("filter") || id.contains("feImage")
}

fn test_id(dir: &Path, t: &Path) -> String {
    t.strip_prefix(dir)
        .unwrap_or(t)
        .with_extension("")
        .to_string_lossy()
        .into_owned()
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x == "svg") && p.with_extension("png").exists() {
            out.push(p);
        }
    }
}

/// A shallow, sparse clone of `commit` with the test directories only.
fn ensure_sparse_checkout(dir: &Path, repository: &str, commit: &str) -> Result<()> {
    if git(dir, &["rev-parse", "HEAD"]).ok().as_deref() == Some(commit) {
        return Ok(());
    }
    println!("fetching {repository} at {commit}");
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    git(dir, &["init", "--quiet"])?;
    git(dir, &["remote", "add", "origin", repository])?;
    git(
        dir,
        &[
            "sparse-checkout",
            "set",
            "crates/resvg/tests/tests",
            "crates/resvg/tests/fonts",
            "crates/resvg/tests/resources",
        ],
    )?;
    git(
        dir,
        &[
            "fetch",
            "--quiet",
            "--depth",
            "1",
            "--filter=blob:none",
            "origin",
            commit,
        ],
    )?;
    git(dir, &["checkout", "--quiet", "--detach", "FETCH_HEAD"])?;
    Ok(())
}

fn run_one(bin: &Path, tests_dir: &Path, fonts: &Path, work: &Path, svg: &Path) -> Outcome {
    let test = test_id(tests_dir, svg);
    let key = test.replace('/', "__");
    let pdf = work.join(format!("{key}.pdf"));
    let fail = |status, note: String| Outcome {
        test: test.clone(),
        status,
        wrong: 1.0,
        note,
    };
    let out = match Command::new(bin)
        .arg(svg)
        .arg(&pdf)
        .arg(fonts)
        .env("RESVG_FAMILIES", "1")
        .output()
    {
        Ok(o) => o,
        Err(e) => return fail("error", e.to_string()),
    };
    let note = String::from_utf8_lossy(&out.stderr)
        .trim()
        .replace('\n', " | ");
    if !out.status.success() {
        return fail("error", note);
    }
    let Some(reference) = read_png_on_white(&svg.with_extension("png")) else {
        return fail("error", "cannot read the reference".into());
    };
    let (w, h) = (reference.width, reference.height);
    let poppler = work.join(format!("{key}.poppler"));
    let _ = Command::new("pdftoppm")
        .args([
            "-png",
            "-singlefile",
            "-scale-to-x",
            &w.to_string(),
            "-scale-to-y",
            &h.to_string(),
        ])
        .arg(&pdf)
        .arg(&poppler)
        .output();
    let mut wrong = read_png_on_white(&poppler.with_extension("poppler.png"))
        .map_or(1.0, |img| wrong_fraction(&img, &reference));
    if wrong >= 0.01 {
        // Ghostscript at the resolution that gives the reference's width.
        let width_bp = Command::new("pdfinfo")
            .arg(&pdf)
            .output()
            .ok()
            .and_then(|o| {
                let s = String::from_utf8_lossy(&o.stdout).into_owned();
                s.split("Page size:")
                    .nth(1)?
                    .split_whitespace()
                    .next()?
                    .parse::<f64>()
                    .ok()
            });
        if let Some(wbp) = width_bp {
            let gs = work.join(format!("{key}.gs.png"));
            let _ = Command::new("gs")
                .args(["-q", "-dNOPAUSE", "-dBATCH", "-sDEVICE=png16m"])
                .arg(format!("-r{:.4}", 72.0 * f64::from(w) / wbp))
                .args(["-dTextAlphaBits=4", "-dGraphicsAlphaBits=4"])
                .arg(format!("-sOutputFile={}", gs.display()))
                .arg(&pdf)
                .output();
            if let Some(img) = read_png_on_white(&gs) {
                wrong = wrong.min(wrong_fraction(&img, &reference));
            }
        }
    }
    Outcome {
        test,
        status: if wrong < 0.01 { "pass" } else { "fail" },
        wrong,
        note,
    }
}

/// A PNG file as RGB over a white background.
fn read_png_on_white(path: &Path) -> Option<crate::raster::Image> {
    let file = std::fs::File::open(path).ok()?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(file));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let px = info.width as usize * info.height as usize;
    let mut rgb = Vec::with_capacity(px * 3);
    let over =
        |c: u8, a: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
    match info.color_type {
        png::ColorType::Rgba => {
            for p in buf.chunks_exact(4).take(px) {
                rgb.extend([over(p[0], p[3]), over(p[1], p[3]), over(p[2], p[3])]);
            }
        }
        png::ColorType::Rgb => rgb.extend_from_slice(&buf[..px * 3]),
        png::ColorType::GrayscaleAlpha => {
            for p in buf.chunks_exact(2).take(px) {
                let g = over(p[0], p[1]);
                rgb.extend([g, g, g]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in buf.iter().take(px) {
                rgb.extend([g, g, g]);
            }
        }
        png::ColorType::Indexed => return None,
    }
    Some(crate::raster::Image {
        width: info.width,
        height: info.height,
        rgb,
    })
}

/// The fraction of pixels of `got` with no pixel of `want` within one
/// pixel that is within 80 in every channel.
fn wrong_fraction(got: &crate::raster::Image, want: &crate::raster::Image) -> f64 {
    if (got.width, got.height) != (want.width, want.height) {
        return 1.0;
    }
    let (w, h) = (want.width as i64, want.height as i64);
    let at = |img: &crate::raster::Image, x: i64, y: i64| {
        let i = 3 * (y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize;
        [img.rgb[i], img.rgb[i + 1], img.rgb[i + 2]]
    };
    let mut wrong = 0usize;
    for y in 0..h {
        for x in 0..w {
            let g = at(got, x, y);
            let close = (-1..=1).any(|dy| {
                (-1..=1).any(|dx| {
                    let r = at(want, x + dx, y + dy);
                    (0..3).all(|c| g[c].abs_diff(r[c]) <= 80)
                })
            });
            if !close {
                wrong += 1;
            }
        }
    }
    wrong as f64 / (w * h) as f64
}
