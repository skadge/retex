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

const USAGE: &str = "usage: cargo xtask oracle FILE.tex|DIR|GLOB... [--engine CMD] [--keep] \
                     [--single-pass] [--external-passes] [--timeout SECS]";

struct Options {
    engine: EngineCmd,
    keep: bool,
    reference_passes: bool,
    candidate_passes: bool,
    timeout: Duration,
}

/// One compiled side (reference or candidate).
struct Side {
    dir: TempDir,
    exit: Option<i32>,
    passes: u32,
    log: Option<String>,
    pdf: Option<PathBuf>,
}

/// The outcome of one comparison.
struct Check {
    name: &'static str,
    ok: bool,
    detail: String,
}

/// Runs the command; returns whether every input matched.
pub fn run(mut args: Args) -> Result<bool> {
    let root = util::workspace_root();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let engine = args
        .value(&["--engine"])?
        .unwrap_or_else(|| root.join("target/release/retex").to_string_lossy().into());
    let mut engine = EngineCmd::parse(&engine, &cwd)?;
    // retex's default terminal output is its own; the oracle compares
    // LuaTeX's (lua* names imply compatibility mode).
    if !engine.program_name().starts_with("lua") {
        engine.args.insert(0, "--compat=lualatex".into());
    }
    let keep = args.flag("--keep");
    let single = args.flag("--single-pass");
    let external = args.flag("--external-passes");
    let timeout = args.parsed::<u64>(&["--timeout"])?.unwrap_or(600);
    let inputs = args.positional()?;
    if inputs.is_empty() {
        return Err(USAGE.into());
    }
    let files = util::expand_inputs(&inputs)?;
    util::require_tools(&["lualatex", "pdftoppm", "pdffonts", "pdfinfo", "kpsewhich"])?;
    engine.check_exists()?;
    let opts = Options {
        reference_passes: !single,
        candidate_passes: !single && (external || engine.program_name().starts_with("lua")),
        engine,
        keep,
        timeout: Duration::from_secs(timeout),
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
        program: "lualatex".into(),
        args: vec![],
    };
    let (ref_side, cand_side) = std::thread::scope(|s| {
        let r = s.spawn(|| {
            compile(
                &reference,
                src_dir,
                &file_name,
                "ref",
                opts.reference_passes,
                opts,
            )
        });
        let c = s.spawn(|| {
            compile(
                &opts.engine,
                src_dir,
                &file_name,
                "cand",
                opts.candidate_passes,
                opts,
            )
        });
        (r.join(), c.join())
    });
    let ref_side = ref_side.map_err(|_| "reference thread panicked")??;
    let cand_side = cand_side.map_err(|_| "candidate thread panicked")??;
    let exit_str = |e: Option<i32>| e.map_or("killed (timeout)".to_string(), |c| c.to_string());
    println!(
        "  reference: lualatex, {} run(s), exit {}   candidate: {}, {} run(s), exit {}",
        ref_side.passes,
        exit_str(ref_side.exit),
        opts.engine.program_name(),
        cand_side.passes,
        exit_str(cand_side.exit)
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
    checks.push(compare_logs(&ref_side, &cand_side, &stem, normalizer));
    let out_dir = util::workspace_root().join("target/oracle").join(&stem);
    let _ = fs::remove_dir_all(&out_dir);
    match (&ref_side.pdf, &cand_side.pdf) {
        (Some(rp), Some(cp)) => {
            checks.push(compare_pdf_meta(rp, cp)?);
            checks.push(compare_rasters(&ref_side, &cand_side, &stem, &out_dir)?);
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

/// Copies the input's directory into a fresh temporary directory and runs
/// the engine there, to a fixed point if `fixpoint` is set.
fn compile(
    engine: &EngineCmd,
    src_dir: &Path,
    file_name: &str,
    label: &str,
    fixpoint: bool,
    opts: &Options,
) -> Result<Side> {
    let dir = TempDir::new(label, opts.keep)?;
    util::copy_document_dir(&src_dir.join(file_name), dir.path())?;
    let is_output = |name: &str| {
        name.ends_with(".log")
            || name.ends_with(".pdf")
            || name.ends_with(".synctex.gz")
            || name.starts_with(".xtask")
    };
    let mut passes = 0;
    let mut exit;
    loop {
        passes += 1;
        let before = util::snapshot_dir(dir.path());
        let mut cmd = engine.command();
        cmd.arg("-interaction=nonstopmode")
            .arg(file_name)
            .current_dir(dir.path());
        util::deterministic_env(&mut cmd);
        let terminal = dir.path().join(format!(".xtask-terminal-{passes}.txt"));
        let outcome = util::run_logged(&mut cmd, &terminal, opts.timeout)?;
        exit = outcome.status.map(|s| s.code().unwrap_or(-1));
        if !fixpoint || passes >= MAX_PASSES || exit.is_none() {
            break;
        }
        let after = util::snapshot_dir(dir.path());
        let changed = after
            .iter()
            .filter(|(name, _)| !is_output(name))
            .any(|(name, hash)| before.get(name) != Some(hash));
        if !changed {
            break;
        }
    }
    let stem = file_name.trim_end_matches(".tex");
    let log = fs::read(dir.path().join(format!("{stem}.log")))
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    let pdf = Some(dir.path().join(format!("{stem}.pdf"))).filter(|p| p.is_file());
    Ok(Side {
        dir,
        exit,
        passes,
        log,
        pdf,
    })
}

fn compare_logs(r: &Side, c: &Side, stem: &str, normalizer: &Normalizer) -> Check {
    let (Some(rl), Some(cl)) = (&r.log, &c.log) else {
        return Check {
            name: "log",
            ok: r.log.is_none() && c.log.is_none(),
            detail: format!(
                "log missing: reference {}, candidate {}",
                if r.log.is_some() { "present" } else { "absent" },
                if c.log.is_some() { "present" } else { "absent" }
            ),
        };
    };
    let a = normalizer.normalize(rl, r.dir.path());
    let b = normalizer.normalize(cl, c.dir.path());
    match diff::unified(
        &a,
        &b,
        &format!("lualatex/{stem}.log"),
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

fn pdf_pages(pdf: &Path) -> Result<u32> {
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

fn compare_pdf_meta(r: &Path, c: &Path) -> Result<Check> {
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

fn compare_rasters(r: &Side, c: &Side, stem: &str, out_dir: &Path) -> Result<Check> {
    let rasterize = |side: &Side| -> Result<Vec<PathBuf>> {
        let dir = side.dir.path().join(".xtask-raster");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        raster::rasterize(side.pdf.as_ref().expect("pdf present"), &dir, "page")
    };
    let (rr, cr) = std::thread::scope(|s| {
        let a = s.spawn(|| rasterize(r));
        let b = s.spawn(|| rasterize(c));
        (a.join(), b.join())
    });
    let rpages = rr.map_err(|_| "rasterizer panicked")??;
    let cpages = cr.map_err(|_| "rasterizer panicked")??;
    let mut problems = Vec::new();
    if rpages.len() != cpages.len() {
        problems.push(format!(
            "rendered pages: reference {}, candidate {}",
            rpages.len(),
            cpages.len()
        ));
    }
    let mut total = 0u64;
    for (i, (rp, cp)) in rpages.iter().zip(&cpages).enumerate() {
        let page = i + 1;
        let (a, b) = (raster::load_png(rp)?, raster::load_png(cp)?);
        if (a.width, a.height) != (b.width, b.height) {
            problems.push(format!(
                "page {page}: size {}x{} vs {}x{}",
                a.width, a.height, b.width, b.height
            ));
            continue;
        }
        let n = raster::count_differences(&a, &b);
        total += n;
        if n > 0 {
            fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
            let path = out_dir.join(format!("{stem}-page-{page}-diff.png"));
            raster::write_diff_png(&a, &b, &path)?;
            problems.push(format!(
                "page {page}: {n} differing pixels (of {}), diff image {}",
                u64::from(a.width) * u64::from(a.height),
                util::display_path(&path)
            ));
        }
    }
    Ok(if problems.is_empty() {
        Check {
            name: "raster",
            ok: true,
            detail: format!(
                "{} page(s) at {} dpi, 0 differing pixels",
                rpages.len(),
                raster::DPI
            ),
        }
    } else {
        Check {
            name: "raster",
            ok: false,
            detail: format!("{total} differing pixels in total\n{}", problems.join("\n")),
        }
    })
}
