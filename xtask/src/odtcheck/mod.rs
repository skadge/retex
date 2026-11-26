//! `cargo xtask odt-check`: retex's ODT (or DOCX) output against its
//! PDF, as LibreOffice lays the document out.
//!
//! For each document, retex writes the PDF and the ODT; LibreOffice
//! (`soffice --headless --convert-to pdf`, with a private profile per
//! worker) converts the ODT to PDF; the two PDFs are compared at the
//! scale of the page (see [`compare`] for the checks and [`tolerance`]
//! for their limits). A soft score, the similarity of blurred page
//! images, ranks the HTML report. The torture suite is `tests/odt/`;
//! `tests/odt/expected-failures.txt` (`-docx.txt` for DOCX) lists the
//! documents known to fail, with the reason.

mod compare;
pub mod coverage;
mod layout;
mod report;
mod score;
pub mod tolerance;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::raster;
use crate::util::{self, Args, EngineCmd, Result};
use compare::Check;
use coverage::Coverage;
use layout::Geometry;

const USAGE: &str = "usage: cargo xtask odt-check [FILE|DIR...] [--format odt|docx] \
                     [--report DIR] [--engine CMD] [-j N] [--timeout SECS] [--keep]
       cargo xtask odt-check --corpus [NAME...] [--tag T]... [--limit N] [options]
       cargo xtask odt-check --styles FILE.odt|FILE.docx...

Without files, the torture suite tests/odt/ with its expected failures.";

/// How a document's outcome compares with the expectations file.
#[derive(Clone, Debug, PartialEq)]
pub enum Expect {
    /// Not listed: it must pass.
    Pass,
    /// Listed as failing, with the reason.
    Fail(String),
    /// Corpus documents: ranked, never failing the run.
    Rank,
}

/// One document to check.
struct Job {
    /// Name in the report (the path from the workspace root, or the
    /// corpus entry's name).
    name: String,
    /// The least style coverage (shares of paragraphs and characters),
    /// if the suite sets one.
    least: Option<(f64, f64)>,
    /// The directory copied for the runs.
    src: PathBuf,
    /// The main file, relative to `src`.
    main: PathBuf,
    /// Copy every file (a corpus document's shipped `.bbl`, ...).
    copy_all: bool,
    expect: Expect,
}

/// What a document came to.
pub struct DocResult {
    pub name: String,
    pub expect: Expect,
    /// The checks; an error before they could run is one failed check.
    pub checks: Vec<Check>,
    pub score: f64,
    pub pages: (usize, usize),
    /// The report's sub-directory of the document (thumbnails, PDFs).
    pub dir: String,
    pub thumbs: (Vec<String>, Vec<String>),
    pub elapsed: Duration,
    /// How much of the document's formatting comes from named styles.
    pub coverage: Option<Coverage>,
}

impl DocResult {
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.ok)
    }
    pub fn failed_checks(&self) -> Vec<&'static str> {
        self.checks
            .iter()
            .filter(|c| !c.ok)
            .map(|c| c.name)
            .collect()
    }
}

struct Ctx {
    engine: EngineCmd,
    format: String,
    report: PathBuf,
    work: PathBuf,
    timeout: Duration,
}

/// The directory for build products: `CARGO_TARGET_DIR` or `target/`.
fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| util::workspace_root().join("target"))
}

/// The suite's directory.
fn suite_dir() -> PathBuf {
    util::workspace_root().join("tests/odt")
}

/// The expectations file of a format.
fn expectations_path(format: &str) -> PathBuf {
    let name = if format == "odt" {
        "expected-failures.txt".to_owned()
    } else {
        format!("expected-failures-{format}.txt")
    };
    suite_dir().join(name)
}

/// The file of the least style coverage of a format's documents.
fn coverage_path(format: &str) -> PathBuf {
    let name = if format == "odt" {
        "style-coverage.txt".to_owned()
    } else {
        format!("style-coverage-{format}.txt")
    };
    suite_dir().join(name)
}

/// The least style coverage of documents (relative to `tests/odt/`):
/// the shares of their paragraphs and of their characters, in percent.
fn read_least_coverage(path: &Path) -> BTreeMap<String, (f64, f64)> {
    let text = fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let doc = w.next()?.to_owned();
            let p = w.next()?.trim_end_matches('%').parse().ok()?;
            let c = w.next()?.trim_end_matches('%').parse().ok()?;
            Some((doc, (p, c)))
        })
        .collect()
}

/// Reads an expectations file: a document (relative to `tests/odt/`)
/// a line, then its reason; `#` starts a comment line.
fn read_expectations(path: &Path) -> BTreeMap<String, String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| match l.split_once(char::is_whitespace) {
            Some((p, r)) => (p.to_owned(), r.trim().to_owned()),
            None => (l.to_owned(), String::new()),
        })
        .collect()
}

pub fn run(mut args: Args) -> Result<bool> {
    if args.flag("--styles") {
        return styles_only(args.positional()?);
    }
    let root = util::workspace_root();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let format = args
        .value(&["--format"])?
        .unwrap_or_else(|| "odt".to_owned());
    if !matches!(format.as_str(), "odt" | "docx") {
        return Err(format!("--format {format}: odt or docx"));
    }
    let engine = args.value(&["--engine"])?.unwrap_or_else(|| {
        target_dir()
            .join("release/retex")
            .to_string_lossy()
            .into_owned()
    });
    let engine = EngineCmd::parse(&engine, &cwd)?;
    let report = args
        .value(&["--report"])?
        .map(|r| cwd.join(r))
        .unwrap_or_else(|| {
            target_dir()
                .join("odt-check")
                .join(format!("report-{format}"))
        });
    let jobs = args.parsed::<usize>(&["-j", "--jobs"])?.unwrap_or(3).max(1);
    let timeout = args.parsed::<u64>(&["--timeout"])?.unwrap_or(300);
    let keep = args.flag("--keep");
    let corpus = args.flag("--corpus");
    let mut tags = Vec::new();
    while let Some(t) = args.value(&["--tag"])? {
        tags.push(t);
    }
    let limit = args.parsed::<usize>(&["--limit"])?.unwrap_or(30);
    let inputs = args.positional()?;
    if inputs.iter().any(|a| a == "help") {
        println!("{USAGE}");
        return Ok(true);
    }
    if util::which("soffice").is_none() {
        println!("odt-check: LibreOffice (soffice) is not installed: skipped");
        return Ok(true);
    }
    util::require_tools(&["pdftotext", "pdftohtml", "pdftoppm"])?;
    engine.check_exists()?;
    let list = if corpus {
        corpus_jobs(&inputs, &tags, limit)?
    } else {
        let suite = inputs.is_empty();
        let inputs = if suite {
            vec![suite_dir().to_string_lossy().into_owned()]
        } else {
            inputs
        };
        let expected = read_expectations(&expectations_path(&format));
        let least = read_least_coverage(&coverage_path(&format));
        util::expand_inputs(&inputs)?
            .into_iter()
            .map(|f| {
                let abs = cwd.join(&f);
                let abs = fs::canonicalize(&abs).unwrap_or(abs);
                let name = abs
                    .strip_prefix(&root)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| f.to_string_lossy().into_owned());
                let in_suite = abs.strip_prefix(suite_dir()).ok();
                let expect = in_suite
                    .and_then(|r| expected.get(&*r.to_string_lossy()))
                    .map_or(Expect::Pass, |r| Expect::Fail(r.clone()));
                Job {
                    least: in_suite.and_then(|r| least.get(&*r.to_string_lossy()).copied()),
                    name,
                    src: abs.parent().unwrap_or(&root).to_path_buf(),
                    main: PathBuf::from(abs.file_name().unwrap_or_default()),
                    copy_all: false,
                    expect,
                }
            })
            .collect()
    };
    let work = target_dir()
        .join("odt-check")
        .join(format!("work-{format}"));
    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_dir_all(&report);
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    fs::create_dir_all(&report).map_err(|e| format!("{}: {e}", report.display()))?;
    let ctx = Ctx {
        engine,
        format: format.clone(),
        report: report.clone(),
        work: work.clone(),
        timeout: Duration::from_secs(timeout),
    };
    let start = Instant::now();
    let results = run_jobs(&list, &ctx, jobs);
    let elapsed = start.elapsed();
    if !keep {
        // The work directories, not the LibreOffice profiles' parent.
        let _ = fs::remove_dir_all(&work);
    }
    let index = report::write(&report, &results, &format, elapsed)?;
    let ok = summarize(&results, corpus);
    println!(
        "odt-check: {} documents in {:.0} s; report {}",
        results.len(),
        elapsed.as_secs_f64(),
        index.display()
    );
    Ok(ok)
}

/// The style coverage of ODT and DOCX files, without LibreOffice: a
/// line each, the roles of each, and the total.
fn styles_only(files: Vec<String>) -> Result<bool> {
    let mut all = coverage::Coverage::default();
    for f in &files {
        let c = coverage::of_file(Path::new(f))?;
        println!("{f}: {}", c.summary());
        for line in c.by_role().lines() {
            println!("    {line}");
        }
        for (k, v) in &c.roles {
            all.roles.entry(k.clone()).or_default().add(v);
        }
        all.total.add(&c.total);
    }
    if files.len() > 1 {
        println!("total: {}", all.summary());
        for line in all.by_role().lines() {
            println!("    {line}");
        }
    }
    Ok(true)
}

/// Prints one line a document and the unexpected outcomes; whether the
/// run met the expectations (newly passing documents are reported but
/// do not fail it).
fn summarize(results: &[DocResult], corpus: bool) -> bool {
    let mut ok = true;
    let mut news = Vec::new();
    for r in results {
        let verdict = if r.passed() { "pass" } else { "FAIL" };
        println!(
            "{:<48} {verdict:<4} score {:>3.0}%  pages {}/{}  {}{}",
            r.name,
            100.0 * r.score,
            r.pages.0,
            r.pages.1,
            r.coverage.as_ref().map_or(String::new(), |c| format!(
                "styles {:.0}%/{:.0}%  ",
                c.total.paragraph_share(),
                c.total.char_share()
            )),
            r.failed_checks().join(",")
        );
        for c in r.checks.iter().filter(|c| !c.ok || c.warn) {
            for line in c.detail.lines() {
                let tag = if c.warn { " (warning)" } else { "" };
                println!("    {}{tag}: {line}", c.name);
            }
        }
        match (&r.expect, r.passed()) {
            (Expect::Pass, false) => {
                ok = false;
                news.push(format!(
                    "newly failing: {} ({})",
                    r.name,
                    r.failed_checks().join(", ")
                ));
            }
            (Expect::Fail(_), true) => {
                news.push(format!(
                    "newly passing: {} (remove it from the expected failures)",
                    r.name
                ));
            }
            _ => {}
        }
    }
    // The style coverage of all the documents.
    let mut all = coverage::Counts::default();
    let mut roles: BTreeMap<String, coverage::Counts> = BTreeMap::new();
    for c in results.iter().filter_map(|r| r.coverage.as_ref()) {
        all.add(&c.total);
        for (k, v) in &c.roles {
            roles.entry(k.clone()).or_default().add(v);
        }
    }
    if all.paragraphs > 0 {
        println!(
            "odt-check: named styles: {:.1}% of {} paragraphs, {:.1}% of {} characters",
            all.paragraph_share(),
            all.paragraphs,
            all.char_share(),
            all.chars
        );
        for (k, v) in &roles {
            println!(
                "    {k:<28} {:>5.1}% of {:>5} paragraphs ({} structural)  {:>5.1}% of {:>6} characters",
                v.paragraph_share(),
                v.paragraphs,
                v.structural,
                v.char_share(),
                v.chars
            );
        }
    }
    if corpus {
        return true;
    }
    for n in &news {
        println!("odt-check: {n}");
    }
    ok
}

fn run_jobs(list: &[Job], ctx: &Ctx, jobs: usize) -> Vec<DocResult> {
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, DocResult)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for worker in 0..jobs.min(list.len().max(1)) {
            let (next, results) = (&next, &results);
            s.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = list.get(i) else { break };
                    let r = check_document(job, ctx, worker);
                    eprintln!(
                        "odt-check: {} {} ({:.0} s)",
                        job.name,
                        if r.passed() { "pass" } else { "FAIL" },
                        r.elapsed.as_secs_f64()
                    );
                    results.lock().expect("lock").push((i, r));
                }
            });
        }
    });
    let mut v = results.into_inner().expect("lock");
    v.sort_by_key(|(i, _)| *i);
    v.into_iter().map(|(_, r)| r).collect()
}

/// A file-system-safe name for a document's directories.
fn slug(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn check_document(job: &Job, ctx: &Ctx, worker: usize) -> DocResult {
    let start = Instant::now();
    let dir = slug(&job.name);
    let mut result = DocResult {
        name: job.name.clone(),
        expect: job.expect.clone(),
        checks: Vec::new(),
        score: 0.0,
        pages: (0, 0),
        dir: dir.clone(),
        thumbs: (Vec::new(), Vec::new()),
        elapsed: Duration::ZERO,
        coverage: None,
    };
    if let Err(e) = check_into(job, ctx, worker, &dir, &mut result) {
        result.checks.push(Check {
            name: "run",
            ok: false,
            skipped: false,
            warn: false,
            detail: e,
        });
    }
    result.elapsed = start.elapsed();
    result
}

fn check_into(job: &Job, ctx: &Ctx, worker: usize, dir: &str, out: &mut DocResult) -> Result<()> {
    let work = ctx.work.join(dir);
    let report = ctx.report.join(dir);
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&report).map_err(|e| format!("{}: {e}", report.display()))?;
    let src = work.join("src");
    if job.copy_all {
        util::copy_tree(&job.src, &src)?;
    } else {
        fs::create_dir_all(&src).map_err(|e| e.to_string())?;
        util::copy_document_dir(&job.src.join(&job.main), &src)?;
    }
    let main_dir = src.join(job.main.parent().unwrap_or(Path::new("")));
    let file = job
        .main
        .file_name()
        .ok_or("no main file")?
        .to_string_lossy()
        .into_owned();
    let stem = Path::new(&file)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();

    // retex: the PDF, then the ODT (or DOCX).
    let pdf = main_dir.join(format!("{stem}.pdf"));
    run_engine(ctx, &main_dir, &stem, &file, None)?;
    if !pdf.is_file() {
        return Err(format!(
            "retex wrote no PDF (see {})",
            main_dir.join(format!("{stem}.log")).display()
        ));
    }
    let log = fs::read_to_string(main_dir.join(format!("{stem}.log"))).unwrap_or_default();
    let geometry = Geometry::from_log(&log);
    let a_pdf = report.join("retex.pdf");
    fs::copy(&pdf, &a_pdf).map_err(|e| e.to_string())?;
    let office = main_dir.join(format!("{stem}.{}", ctx.format));
    run_engine(ctx, &main_dir, &stem, &file, Some(&ctx.format))?;
    if !office.is_file() {
        return Err(format!("retex wrote no {}", ctx.format.to_uppercase()));
    }
    let doc_copy = report.join(format!("document.{}", ctx.format));
    fs::copy(&office, &doc_copy).map_err(|e| e.to_string())?;
    // The style coverage, against the suite's least.
    match coverage::of_file(&doc_copy) {
        Ok(c) => {
            if let Some((p, ch)) = job.least {
                let (sp, sc) = (c.total.paragraph_share(), c.total.char_share());
                out.checks.push(Check {
                    name: "styles",
                    ok: sp + 1e-9 >= p && sc + 1e-9 >= ch,
                    skipped: false,
                    warn: false,
                    detail: format!(
                        "{} (at least {p:.0}% and {ch:.0}%)\n{}",
                        c.summary(),
                        c.by_role().trim_end()
                    ),
                });
            }
            out.coverage = Some(c);
        }
        Err(e) => {
            out.checks.push(Check {
                name: "styles",
                ok: job.least.is_none(),
                skipped: false,
                warn: true,
                detail: format!("no style coverage: {e}"),
            });
        }
    }

    // LibreOffice.
    let b_pdf = report.join("libreoffice.pdf");
    let convert = libreoffice(ctx, worker, &office, &work.join("lo"));
    let converted = match convert {
        Ok(p) => {
            fs::copy(&p, &b_pdf).map_err(|e| e.to_string())?;
            out.checks.push(Check {
                name: "convert",
                ok: true,
                skipped: false,
                warn: false,
                detail: "LibreOffice converted the file".to_owned(),
            });
            true
        }
        Err(e) => {
            out.checks.push(Check {
                name: "convert",
                ok: false,
                skipped: false,
                warn: false,
                detail: e,
            });
            false
        }
    };

    // Page images: thumbnails, pictures and the score.
    let a_png = raster::rasterize_at(&a_pdf, &report, "a", tolerance::RASTER_DPI)?;
    let a_img = load_all(&a_png)?;
    out.thumbs.0 = names(&a_png);
    let a = layout::read(&a_pdf, &a_img, geometry.as_ref(), None)?;
    let size = a.pages.first().map(|p| (p.width, p.height));
    out.pages.0 = a.pages.len();
    if !converted {
        return Ok(());
    }
    let b_png = raster::rasterize_at(&b_pdf, &report, "b", tolerance::RASTER_DPI)?;
    let b_img = load_all(&b_png)?;
    out.thumbs.1 = names(&b_png);
    let b = layout::read(&b_pdf, &b_img, geometry.as_ref(), size)?;
    out.pages.1 = b.pages.len();
    if std::env::var_os("ODTCHECK_DEBUG").is_some() {
        for (side, l) in [("a", &a), ("b", &b)] {
            let _ = fs::write(report.join(format!("{side}-layout.txt")), layout::dump(l));
        }
    }
    out.checks
        .extend(compare::compare(&a, &b, geometry.as_ref()));
    out.score = score::document_similarity(&a_img, &b_img);
    Ok(())
}

fn load_all(paths: &[PathBuf]) -> Result<Vec<raster::Image>> {
    paths.iter().map(|p| raster::load_png(p)).collect()
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .collect()
}

/// Runs retex on `file` in `dir` with the geometry prelude, writing a
/// PDF, or the given format.
fn run_engine(ctx: &Ctx, dir: &Path, stem: &str, file: &str, format: Option<&str>) -> Result<()> {
    let mut cmd = ctx.engine.command();
    util::deterministic_env(&mut cmd);
    cmd.current_dir(dir)
        .arg("-interaction=nonstopmode")
        .arg(format!("-jobname={stem}"));
    if let Some(f) = format {
        cmd.arg(format!("-output-format={f}"));
    }
    cmd.arg(format!("{}\\input{{{file}}}", layout::PRELUDE));
    let out = dir.join(format!("{stem}.{}.out", format.unwrap_or("pdf")));
    let r = util::run_logged(&mut cmd, &out, ctx.timeout)?;
    if r.status.is_none() {
        return Err(format!("retex timed out after {} s", ctx.timeout.as_secs()));
    }
    Ok(())
}

/// Converts `file` to PDF with LibreOffice, in worker `worker`'s
/// profile; the PDF's path.
fn libreoffice(ctx: &Ctx, worker: usize, file: &Path, out_dir: &Path) -> Result<PathBuf> {
    let profile = target_dir()
        .join("odt-check")
        .join(format!("lo-profile-{worker}"));
    fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("soffice");
    cmd.arg(format!(
        "-env:UserInstallation=file://{}",
        profile.display()
    ))
    .args([
        "--headless",
        "--norestore",
        "--convert-to",
        "pdf",
        "--outdir",
    ])
    .arg(out_dir)
    .arg(file);
    let log = out_dir.join("soffice.out");
    let limit = Duration::from_secs(180).min(ctx.timeout.max(Duration::from_secs(60)));
    let r = util::run_logged(&mut cmd, &log, limit)?;
    let pdf = out_dir.join(Path::new(file.file_stem().unwrap_or_default()).with_extension("pdf"));
    let text = fs::read_to_string(&log).unwrap_or_default();
    if r.status.is_none() {
        // A stuck office process keeps the profile locked.
        let _ = Command::new("pkill")
            .arg("-f")
            .arg(profile.to_string_lossy().as_ref())
            .status();
        return Err(format!("LibreOffice timed out after {} s", limit.as_secs()));
    }
    if !r.status.is_some_and(|s| s.success()) || !pdf.is_file() {
        let msg: Vec<&str> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(4)
            .collect();
        return Err(format!(
            "LibreOffice did not convert the file: {}",
            msg.join(" / ")
        ));
    }
    if fs::metadata(&pdf).map_or(0, |m| m.len()) == 0 {
        return Err("LibreOffice wrote an empty PDF".to_owned());
    }
    Ok(pdf)
}

/// The corpus documents to rank: cached entries that compile without
/// preparation, those matching the names and tags, at most `limit`.
fn corpus_jobs(names: &[String], tags: &[String], limit: usize) -> Result<Vec<Job>> {
    let cache = crate::corpus::cache_dir();
    let mut out = Vec::new();
    // Large documents only when asked for by tag.
    let large = tags.iter().any(|t| t == "large");
    let entries: Vec<_> = crate::corpus::manifest_entries()?
        .into_iter()
        .filter(|e| {
            e.exclude.is_none()
                && e.prepare.is_empty()
                && e.also.is_empty()
                && e.args.is_empty()
                && e.engine.as_deref().is_none_or(|x| x == "lualatex")
                && e.has_tags(tags)
                && (large || !e.tags.iter().any(|t| t == "large"))
                && (names.is_empty() || names.iter().any(|n| util::wildcard_match(n, &e.name)))
        })
        .collect();
    // Spread over the manifest (arXiv and CTAN, years and fields).
    let step = (entries.len() / limit.max(1)).max(1);
    for e in entries.into_iter().step_by(step) {
        if out.len() >= limit {
            break;
        }
        let Ok(source) = e.source() else { continue };
        let Some(tree) = crate::corpus::cached_source(&cache, &source, &e.sha256) else {
            continue;
        };
        out.push(Job {
            least: None,
            name: e.name.clone(),
            src: tree,
            main: PathBuf::from(&e.main),
            copy_all: true,
            expect: Expect::Rank,
        });
    }
    if out.is_empty() {
        return Err("no cached corpus documents match (cargo xtask corpus fetch)".to_owned());
    }
    Ok(out)
}

/// `cargo xtask ci --full`: the torture suite with its expectations;
/// skipped, with a note, without LibreOffice.
pub fn suite() -> bool {
    if util::which("soffice").is_none() {
        eprintln!("xtask ci: odt-check needs LibreOffice (soffice): skipped");
        return true;
    }
    match run(Args::new(Vec::new())) {
        Ok(ok) => ok,
        Err(e) => {
            eprintln!("xtask ci: odt-check: {e}");
            false
        }
    }
}
