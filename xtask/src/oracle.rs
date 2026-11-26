//! `cargo xtask oracle`: differential testing against `lualatex`.
//!
//! Each input is compiled by the reference (`lualatex`) and the candidate
//! engine in separate temporary directories holding a copy of the input's
//! directory. The runs share a deterministic environment (see
//! [`util::deterministic_env`]). Then the oracle compares the exit status,
//! the normalized logs, the PDF page count and fonts, and the 300 dpi rasters.
//!
//! retex compiles to a fixed point of the auxiliary files by itself. To get
//! the matching reference, `lualatex` is rerun until no file in the work
//! directory other than the log and the PDF changes (at most
//! [`MAX_PASSES`] runs). Classic engines used as the candidate (any program
//! whose name starts with `lua`, or with `--external-passes`) are driven the
//! same way. `--single-pass` runs both engines exactly once.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::diff;
use crate::lognorm::Normalizer;
use crate::raster;
use crate::util::{self, Args, EngineCmd, Result, TempDir};

/// Maximum number of runs when driving an engine to a fixed point.
pub const MAX_PASSES: u32 = 5;

const USAGE: &str = "usage: cargo xtask oracle FILE.tex|DIR|GLOB... [--engine CMD] \
                     [--reference lualatex|pdflatex] [--keep] [--single-pass] \
                     [--external-passes] [--timeout SECS] [--no-log]";

struct Options {
    engine: EngineCmd,
    /// The reference program: `lualatex`, or `pdflatex` for the
    /// documents of a pdfTeX mode (`tests/pdftex/`).
    reference: String,
    keep: bool,
    reference_passes: bool,
    candidate_passes: bool,
    timeout: Duration,
    /// The logs are not compared (`--no-log`): runs whose trees are at
    /// other paths break their lines elsewhere.
    no_log: bool,
}

/// One compiled side (reference or candidate).
pub struct Side {
    /// The temporary copy of the document's directory.
    pub dir: TempDir,
    /// The directory the engine ran in (`dir` or a subdirectory of it).
    pub work: PathBuf,
    /// Exit status of the last run, `None` if it was killed (timeout).
    pub exit: Option<i32>,
    /// Number of engine runs.
    pub passes: u32,
    /// Wall-clock time of all runs (and of the tools run between them).
    pub elapsed: Duration,
    /// The job's log file.
    pub log: Option<String>,
    /// The job's PDF file, if one was written.
    pub pdf: Option<PathBuf>,
}

/// The outcome of one comparison.
pub struct Check {
    /// What was compared (`exit`, `log`, `pdf`, `raster`).
    pub name: &'static str,
    /// Whether both sides agree.
    pub ok: bool,
    /// Human-readable details (several lines for differences).
    pub detail: String,
}

/// How to compile a document: [`compile`]'s parameters.
pub struct Compile<'a> {
    /// The engine and its leading arguments.
    pub engine: &'a EngineCmd,
    /// The directory copied into the temporary directory.
    pub src: &'a Path,
    /// The main file, relative to `src`; the engine runs in its directory.
    pub main: &'a Path,
    /// Label of the temporary directory (`ref`, `cand`).
    pub label: &'a str,
    /// Rerun the engine until the auxiliary files settle.
    pub fixpoint: bool,
    /// Limit of each engine run.
    pub timeout: Duration,
    /// Keep the temporary directory.
    pub keep: bool,
    /// Copy every file (also `.bbl`, `.ind`, ...), not only the support files.
    pub copy_all: bool,
    /// Arguments placed after the engine's own, before the file name.
    pub extra_args: &'a [String],
    /// Run after each engine run except the last, in the work directory with
    /// the job name: the tools a build driver runs between passes.
    pub between_passes: Option<PassHook<'a>>,
    /// Jobs run before the document, each `JOB=CODE`: the engine runs
    /// `CODE` (TeX code) as job `JOB`, to the fixed point with
    /// `fixpoint`. Files a document needs that its build makes first
    /// (the beamer user guide's pictures of the themes). Not timed.
    pub prepare: &'a [String],
    /// TeX code run before the document (`-jobname=STEM CODE\input{FILE}`):
    /// `\DocumentMetadata{tagging=on}`, say.
    pub prelude: Option<&'a str>,
}

/// A function run between two engine runs, with the work directory and the
/// job name.
pub type PassHook<'a> = &'a (dyn Fn(&Path, &str) + Sync);

/// Runs the command; returns whether every input matched.
pub fn run(mut args: Args) -> Result<bool> {
    let root = util::workspace_root();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let engine = args
        .value(&["--engine"])?
        .unwrap_or_else(|| root.join("target/release/retex").to_string_lossy().into());
    let mut engine = EngineCmd::parse(&engine, &cwd)?;
    let reference = args
        .value(&["--reference"])?
        .unwrap_or_else(|| "lualatex".to_owned());
    if !matches!(reference.as_str(), "lualatex" | "pdflatex") {
        return Err(format!(
            "--reference: {reference} (known: lualatex, pdflatex)"
        ));
    }
    // retex's default terminal output is its own; the oracle compares
    // the reference's (lua* and pdf* names imply compatibility mode).
    let name = engine.program_name();
    if !name.starts_with("lua") && !name.starts_with("pdf") {
        engine.args.insert(0, format!("--compat={reference}"));
    }
    let keep = args.flag("--keep");
    let single = args.flag("--single-pass");
    let external = args.flag("--external-passes");
    let timeout = args.parsed::<u64>(&["--timeout"])?.unwrap_or(600);
    let no_log = args.flag("--no-log");
    let inputs = args.positional()?;
    if inputs.is_empty() {
        return Err(USAGE.into());
    }
    let files = util::expand_inputs(&inputs)?;
    util::require_tools(&[
        reference.as_str(),
        "pdftoppm",
        "pdffonts",
        "pdfinfo",
        "kpsewhich",
    ])?;
    engine.check_exists()?;
    let opts = Options {
        reference_passes: !single,
        candidate_passes: !single
            && (external
                || engine.program_name().starts_with("lua")
                || engine.program_name().starts_with("pdf")),
        engine,
        reference,
        keep,
        timeout: Duration::from_secs(timeout),
        no_log,
    };
    let normalizer = Normalizer::from_environment();
    let mut summary = Vec::new();
    for file in &files {
        let checks = match compare_file(file, &opts, &normalizer) {
            Ok(c) => c,
            Err(e) => vec![Check {
                name: "run",
                ok: false,
                detail: e,
            }],
        };
        summary.push((file.clone(), checks));
    }
    if files.len() > 1 {
        print_summary(&summary);
    }
    let all_ok = summary.iter().all(|(_, c)| c.iter().all(|c| c.ok));
    println!(
        "oracle: {} of {} input(s) identical",
        summary
            .iter()
            .filter(|(_, c)| c.iter().all(|c| c.ok))
            .count(),
        summary.len()
    );
    Ok(all_ok)
}

fn print_summary(summary: &[(PathBuf, Vec<Check>)]) {
    let width = summary
        .iter()
        .map(|(f, _)| f.to_string_lossy().len())
        .max()
        .unwrap_or(4)
        .max(4);
    println!("\n{:width$}  exit log  pdf  raster  result", "file");
    for (file, checks) in summary {
        let cell = |name: &str| match checks.iter().find(|c| c.name == name) {
            Some(c) if c.ok => "ok",
            Some(_) => "FAIL",
            None => "-",
        };
        let ok = checks.iter().all(|c| c.ok);
        println!(
            "{:width$}  {:4} {:4} {:4} {:6}  {}",
            file.to_string_lossy(),
            cell("exit"),
            cell("log"),
            cell("pdf"),
            cell("raster"),
            if ok { "identical" } else { "DIFFERS" }
        );
    }
    println!();
}

fn compare_file(file: &Path, opts: &Options, normalizer: &Normalizer) -> Result<Vec<Check>> {
    let file = fs::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let src_dir = file.parent().ok_or("input has no parent directory")?;
    let file_name = file
        .file_name()
        .ok_or("input has no file name")?
        .to_string_lossy()
        .into_owned();
    let stem = file_name.trim_end_matches(".tex").to_string();
    println!("== {}", util::display_path(&file));

    let reference = EngineCmd {
        program: opts.reference.clone(),
        args: vec![],
    };
    // The tools a build driver runs between lualatex's passes (BibTeX,
    // biber, makeindex, makeglossaries...), as for the corpus: without
    // them the reference lacks what retex makes itself.
    let tools = |work: &Path, job: &str| crate::corpus::drive_tools(work, job, false);
    let job = |engine, label, fixpoint, between_passes| Compile {
        engine,
        src: src_dir,
        main: Path::new(&file_name),
        label,
        fixpoint,
        timeout: opts.timeout,
        keep: opts.keep,
        copy_all: false,
        extra_args: &[],
        between_passes,
        prepare: &[],
        prelude: None,
    };
    let (ref_side, cand_side) = std::thread::scope(|s| {
        let r = s.spawn(|| {
            compile(&job(
                &reference,
                "ref",
                opts.reference_passes,
                Some(&tools as PassHook),
            ))
        });
        let c = s.spawn(|| compile(&job(&opts.engine, "cand", opts.candidate_passes, None)));
        (r.join(), c.join())
    });
    let ref_side = ref_side.map_err(|_| "reference thread panicked")??;
    let cand_side = cand_side.map_err(|_| "candidate thread panicked")??;
    let exit_str = |e: Option<i32>| e.map_or("killed (timeout)".to_string(), |c| c.to_string());
    println!(
        "  reference: {}, {} run(s), exit {}, {:.2} s   candidate: {}, {} run(s), exit {}, {:.2} s",
        opts.reference,
        ref_side.passes,
        exit_str(ref_side.exit),
        ref_side.elapsed.as_secs_f64(),
        opts.engine.program_name(),
        cand_side.passes,
        exit_str(cand_side.exit),
        cand_side.elapsed.as_secs_f64()
    );
    if opts.keep {
        println!(
            "  kept: {} and {}",
            ref_side.dir.path().display(),
            cand_side.dir.path().display()
        );
    }

    let mut checks = vec![Check {
        name: "exit",
        ok: ref_side.exit == cand_side.exit,
        detail: format!(
            "reference {} vs candidate {}",
            exit_str(ref_side.exit),
            exit_str(cand_side.exit)
        ),
    }];
    if !opts.no_log {
        checks.push(compare_logs(
            (ref_side.log.as_deref(), ref_side.dir.path()),
            (cand_side.log.as_deref(), cand_side.dir.path()),
            &stem,
            normalizer,
        ));
    }
    let out_dir = util::workspace_root().join("target/oracle").join(&stem);
    let _ = fs::remove_dir_all(&out_dir);
    match (&ref_side.pdf, &cand_side.pdf) {
        (Some(rp), Some(cp)) => {
            checks.push(compare_pdf_meta(rp, cp)?);
            let diff = raster_diff(
                (rp, &ref_side.work.join(".xtask-raster")),
                (cp, &cand_side.work.join(".xtask-raster")),
                raster::DPI,
                Some((&out_dir, &stem, usize::MAX)),
            )?;
            checks.push(diff.check());
        }
        (None, None) => checks.push(Check {
            name: "pdf",
            ok: true,
            detail: "no PDF from either engine".into(),
        }),
        (r, _) => checks.push(Check {
            name: "pdf",
            ok: false,
            detail: format!(
                "PDF produced only by the {}",
                if r.is_some() {
                    "reference"
                } else {
                    "candidate"
                }
            ),
        }),
    }
    for c in &checks {
        let status = if c.ok { "ok  " } else { "FAIL" };
        let mut lines = c.detail.lines();
        println!("  {status} {:7}{}", c.name, lines.next().unwrap_or(""));
        for l in lines {
            println!("       {l}");
        }
    }
    Ok(checks)
}

/// Copies the document's directory into a fresh temporary directory and
/// runs the engine there, to a fixed point if asked.
pub fn compile(c: &Compile) -> Result<Side> {
    let dir = TempDir::new(c.label, c.keep)?;
    if c.copy_all {
        util::copy_tree(c.src, dir.path())?;
        if let Some(stem) = c.main.file_stem() {
            let pdf = c
                .main
                .with_file_name(format!("{}.pdf", stem.to_string_lossy()));
            let _ = fs::remove_file(dir.path().join(pdf));
        }
    } else {
        util::copy_document_dir(&c.src.join(c.main), dir.path())?;
    }
    let work = match c.main.parent() {
        Some(p) if !p.as_os_str().is_empty() => dir.path().join(p),
        _ => dir.path().to_path_buf(),
    };
    let file_name = c
        .main
        .file_name()
        .ok_or("input has no file name")?
        .to_string_lossy()
        .into_owned();
    let stem = Path::new(&file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_output = |name: &str| {
        name.ends_with(".log")
            || name.ends_with(".pdf")
            || name.ends_with(".synctex.gz")
            || name.starts_with(".xtask")
    };
    for job in c.prepare {
        let (name, code) = job
            .split_once('=')
            .ok_or_else(|| format!("prepare `{job}`: expected JOB=CODE"))?;
        for pass in 1..=MAX_PASSES {
            let before = util::snapshot_dir(&work);
            let mut cmd = c.engine.command();
            cmd.args(c.extra_args)
                .arg("-interaction=nonstopmode")
                .arg(format!("-jobname={name}"))
                .arg(code)
                .current_dir(&work);
            util::deterministic_env(&mut cmd);
            let terminal = work.join(format!(".xtask-prepare-{name}-{pass}.txt"));
            let outcome = util::run_logged(&mut cmd, &terminal, c.timeout)?;
            if !c.fixpoint || outcome.status.is_none() {
                break;
            }
            let after = util::snapshot_dir(&work);
            if !after
                .iter()
                .filter(|(name, _)| !is_output(name))
                .any(|(name, hash)| before.get(name) != Some(hash))
            {
                break;
            }
        }
    }
    let start = std::time::Instant::now();
    let mut passes = 0;
    let mut exit;
    loop {
        passes += 1;
        let before = util::snapshot_dir(&work);
        let mut cmd = c.engine.command();
        cmd.args(c.extra_args).arg("-interaction=nonstopmode");
        match c.prelude {
            Some(code) => cmd
                .arg(format!("-jobname={stem}"))
                .arg(format!("{code}\\input{{{file_name}}}")),
            None => cmd.arg(&file_name),
        };
        cmd.current_dir(&work);
        util::deterministic_env(&mut cmd);
        let terminal = work.join(format!(".xtask-terminal-{passes}.txt"));
        let outcome = util::run_logged(&mut cmd, &terminal, c.timeout)?;
        exit = outcome.status.map(|s| s.code().unwrap_or(-1));
        if !c.fixpoint || passes >= MAX_PASSES || exit.is_none() {
            break;
        }
        if let Some(tools) = c.between_passes {
            tools(&work, &stem);
        }
        let after = util::snapshot_dir(&work);
        let changed = after
            .iter()
            .filter(|(name, _)| !is_output(name))
            .any(|(name, hash)| before.get(name) != Some(hash));
        if !changed {
            break;
        }
    }
    let elapsed = start.elapsed();
    let log = fs::read(work.join(format!("{stem}.log")))
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    let pdf = Some(work.join(format!("{stem}.pdf"))).filter(|p| p.is_file());
    Ok(Side {
        dir,
        work,
        exit,
        passes,
        elapsed,
        log,
        pdf,
    })
}

/// Compares the normalized logs of the reference and the candidate, each
/// given with the directory it was written in.
pub fn compare_logs(
    r: (Option<&str>, &Path),
    c: (Option<&str>, &Path),
    stem: &str,
    normalizer: &Normalizer,
) -> Check {
    let (Some(rl), Some(cl)) = (r.0, c.0) else {
        return Check {
            name: "log",
            ok: r.0.is_none() && c.0.is_none(),
            detail: format!(
                "log missing: reference {}, candidate {}",
                if r.0.is_some() { "present" } else { "absent" },
                if c.0.is_some() { "present" } else { "absent" }
            ),
        };
    };
    let a = normalizer.normalize(rl, r.1);
    let b = normalizer.normalize(cl, c.1);
    match diff::unified(
        &a,
        &b,
        &format!("reference/{stem}.log"),
        &format!("candidate/{stem}.log"),
        3,
        60,
    ) {
        None => Check {
            name: "log",
            ok: true,
            detail: format!("{} normalized lines identical", a.len()),
        },
        Some(d) => Check {
            name: "log",
            ok: false,
            detail: format!("normalized logs differ:\n{}", d.trim_end()),
        },
    }
}

/// The page count of a PDF file (`pdfinfo`).
pub fn pdf_pages(pdf: &Path) -> Result<u32> {
    let out = Command::new("pdfinfo")
        .arg(pdf)
        .output()
        .map_err(|e| format!("cannot run pdfinfo: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("Pages:"))
        .and_then(|n| n.trim().parse().ok())
        .ok_or_else(|| format!("pdfinfo could not read {}", pdf.display()))
}

/// `pdffonts` rows without the subset tag and the object number, which
/// depend on PDF writer internals rather than on the rendered output.
fn pdf_fonts(pdf: &Path) -> Result<Vec<String>> {
    let out = Command::new("pdffonts")
        .arg(pdf)
        .output()
        .map_err(|e| format!("cannot run pdffonts: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines = text.lines();
    let header = lines.next().unwrap_or("");
    // Column starts are taken from the header (names may contain spaces).
    let col = |name: &str| header.find(name);
    let (Some(ty), Some(obj)) = (col("type"), col("object ID")) else {
        return Ok(Vec::new());
    };
    let mut rows: Vec<String> = lines
        .skip(1)
        .map(|l| {
            let name = l.get(..ty).unwrap_or(l).trim();
            let name = match name.split_once('+') {
                Some((tag, rest))
                    if tag.len() == 6 && tag.chars().all(|c| c.is_ascii_uppercase()) =>
                {
                    rest
                }
                _ => name,
            };
            let rest = l.get(ty..obj.min(l.len())).unwrap_or("");
            let rest: Vec<&str> = rest.split_whitespace().collect();
            format!("{name} | {}", rest.join(" "))
        })
        .collect();
    rows.sort();
    Ok(rows)
}

/// Compares the page counts and font lists of two PDF files.
pub fn compare_pdf_meta(r: &Path, c: &Path) -> Result<Check> {
    let (rp, cp) = (pdf_pages(r)?, pdf_pages(c)?);
    let (rf, cf) = (pdf_fonts(r)?, pdf_fonts(c)?);
    let mut problems = Vec::new();
    if rp != cp {
        problems.push(format!("page count: reference {rp}, candidate {cp}"));
    }
    if rf != cf {
        problems.push("fonts differ (name | type encoding emb sub uni):".to_string());
        for f in rf.iter().filter(|f| !cf.contains(f)) {
            problems.push(format!("  - {f}"));
        }
        for f in cf.iter().filter(|f| !rf.contains(f)) {
            problems.push(format!("  + {f}"));
        }
    }
    Ok(if problems.is_empty() {
        Check {
            name: "pdf",
            ok: true,
            detail: format!("{rp} page(s), {} font(s) match", rf.len()),
        }
    } else {
        Check {
            name: "pdf",
            ok: false,
            detail: problems.join("\n"),
        }
    })
}

/// The result of comparing the rasters of two PDF files.
pub struct RasterDiff {
    /// Pages rendered from the reference.
    pub ref_pages: usize,
    /// Pages rendered from the candidate.
    pub cand_pages: usize,
    /// Differing pages (1-based) of the common range, with the number of
    /// differing pixels (`u64::MAX` for pages of different sizes).
    pub differing: Vec<(usize, u64)>,
    /// Problems in words, one per line (with diff image paths).
    pub problems: Vec<String>,
    /// Resolution used.
    pub dpi: u32,
}

impl RasterDiff {
    /// Whether both PDFs render identically.
    pub fn identical(&self) -> bool {
        self.problems.is_empty()
    }

    /// The comparison as an oracle check.
    pub fn check(&self) -> Check {
        if self.identical() {
            return Check {
                name: "raster",
                ok: true,
                detail: format!(
                    "{} page(s) at {} dpi, 0 differing pixels",
                    self.cand_pages, self.dpi
                ),
            };
        }
        let total: u64 = self
            .differing
            .iter()
            .map(|&(_, n)| n)
            .filter(|&n| n != u64::MAX)
            .sum();
        Check {
            name: "raster",
            ok: false,
            detail: format!(
                "{total} differing pixels in total\n{}",
                self.problems.join("\n")
            ),
        }
    }
}

/// Renders two PDF files (each with a scratch directory for its page
/// images) at `dpi` and compares them pixel by pixel. With `diffs` (output
/// directory, file stem, maximum count), diff images of differing pages are
/// written as `<dir>/<stem>-page-N-diff.png`.
pub fn raster_diff(
    r: (&Path, &Path),
    c: (&Path, &Path),
    dpi: u32,
    diffs: Option<(&Path, &str, usize)>,
) -> Result<RasterDiff> {
    let rasterize = |(pdf, dir): (&Path, &Path)| -> Result<Vec<PathBuf>> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        raster::rasterize_at(pdf, dir, "page", dpi)
    };
    let (rr, cr) = std::thread::scope(|s| {
        let a = s.spawn(|| rasterize(r));
        let b = s.spawn(|| rasterize(c));
        (a.join(), b.join())
    });
    let rpages = rr.map_err(|_| "rasterizer panicked")??;
    let cpages = cr.map_err(|_| "rasterizer panicked")??;
    let mut out = RasterDiff {
        ref_pages: rpages.len(),
        cand_pages: cpages.len(),
        differing: Vec::new(),
        problems: Vec::new(),
        dpi,
    };
    if rpages.len() != cpages.len() {
        out.problems.push(format!(
            "rendered pages: reference {}, candidate {}",
            out.ref_pages, out.cand_pages
        ));
    }
    let mut written = 0;
    for (i, (rp, cp)) in rpages.iter().zip(&cpages).enumerate() {
        let page = i + 1;
        let (a, b) = (raster::load_png(rp)?, raster::load_png(cp)?);
        if (a.width, a.height) != (b.width, b.height) {
            out.differing.push((page, u64::MAX));
            out.problems.push(format!(
                "page {page}: size {}x{} vs {}x{}",
                a.width, a.height, b.width, b.height
            ));
            continue;
        }
        let n = raster::count_differences(&a, &b);
        if n == 0 {
            continue;
        }
        out.differing.push((page, n));
        let mut line = format!(
            "page {page}: {n} differing pixels (of {})",
            u64::from(a.width) * u64::from(a.height)
        );
        if let Some((dir, stem, max)) = diffs
            && written < max
        {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let path = dir.join(format!("{stem}-page-{page}-diff.png"));
            raster::write_diff_png(&a, &b, &path)?;
            written += 1;
            line.push_str(&format!(", diff image {}", util::display_path(&path)));
        }
        out.problems.push(line);
    }
    Ok(out)
}
