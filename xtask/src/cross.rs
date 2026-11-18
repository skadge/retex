//! `cargo xtask cross`: Windows and macOS from Linux.
//!
//! Without a Windows or macOS machine, retex is checked in two ways:
//!
//! 1. Cross-compilation: `cargo clippy --all-targets -D warnings` for
//!    `x86_64-pc-windows-gnu` and `aarch64-apple-darwin`, with zig as the
//!    C compiler of the bundled C code (Lua, mimalloc), through
//!    `cargo-zigbuild`'s wrapper. This finds Unix-only code and `cfg`
//!    mistakes. The macOS program is linked too.
//! 2. `--wine`: the tests of the Windows build run under Wine, and
//!    the Windows build of retex typesets the samples under
//!    Wine, with this machine's TeX Live (Wine maps `/` to its `Z:` drive),
//!    and each sample is compared at 300 dpi with its reference PDF (the
//!    sample gate). This finds what goes wrong with Windows paths, path
//!    separators and the C library at run time.
//!
//! Needed: `rustup target add x86_64-pc-windows-gnu aarch64-apple-darwin`,
//! zig (for example `uv tool install ziglang`, then a `zig` link on
//! `PATH`), `cargo install cargo-zigbuild`; for `--wine`, Wine and
//! `pdftoppm`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::raster;
use crate::util::{self, Args, Result, TempDir};

const USAGE: &str = "usage: cargo xtask cross [--wine] [--filter TEXT] [--keep]";

/// The targets checked, and zig's names for them.
const TARGETS: &[(&str, &str)] = &[
    ("x86_64-pc-windows-gnu", "x86_64-windows-gnu"),
    ("aarch64-apple-darwin", "aarch64-macos"),
];

/// Samples that cannot pass under Wine, and why: makeindex is a Linux
/// program here, which a Windows program cannot start (on Windows,
/// TeX Live has `makeindex.exe`).
const WINE_ONLY_FAILURES: &[(&str, &str)] = &[
    ("imakeidx", "no makeindex.exe for the shell escape"),
    ("index", "no makeindex.exe"),
    (
        "multilingual",
        "EB Garamond from the user's font directory (~/.fonts), which Wine does not show",
    ),
];

/// Samples built with more than `retex NAME.tex`: their options, and the
/// files besides `NAME.pdf` compared with the references next to the
/// sample (the magazine's PDF/X-4, with bleed and crop marks). The
/// variable fonts take luaotfload's instances only in compatibility
/// mode; the default mode embeds the specification's outlines.
pub const SAMPLE_OPTIONS: &[(&str, &[&str], &[&str])] = &[
    (
        "magazine",
        &["-output-format=pdf,pdf-x4", "--bleed=3mm", "--crop-marks"],
        &["magazine.pdf-x4.pdf"],
    ),
    ("variable-fonts", &["--compat=lualatex"], &[]),
];

pub fn run(mut args: Args) -> Result<bool> {
    let wine = args.flag("--wine");
    let keep = args.flag("--keep");
    let filter = args.value(&["--filter"])?;
    if !args.positional()?.is_empty() {
        return Err(USAGE.into());
    }
    util::require_tools(&["zig", "cargo-zigbuild"])?;
    let root = util::workspace_root();
    let wrappers = root.join("target/cross");
    write_wrappers(&wrappers)?;
    let mut ok = true;
    for (target, _) in TARGETS {
        eprintln!("== {target}");
        let mut cmd = cargo(&wrappers, target);
        cmd.args(["clippy", "--workspace", "--exclude", "xtask"])
            .args([
                "--exclude",
                "retex-fuzz",
                "--all-targets",
                "--target",
                target,
            ])
            .args(["--", "-D", "warnings"]);
        if !cmd.status().is_ok_and(|s| s.success()) {
            eprintln!("xtask cross: clippy fails for {target}");
            ok = false;
        }
    }
    // The macOS program links (it cannot run here).
    if ok {
        let target = "aarch64-apple-darwin";
        eprintln!("== retex for {target}");
        let mut cmd = cargo(&wrappers, target);
        cmd.args(["zigbuild", "-p", "retex", "--target", target]);
        if !cmd.status().is_ok_and(|s| s.success()) {
            eprintln!("xtask cross: retex does not link for {target}");
            ok = false;
        }
    }
    if wine && ok {
        ok = wine_gate(&root, &wrappers, filter.as_deref(), keep)?;
    }
    eprintln!("xtask cross: {}", if ok { "all green" } else { "failures" });
    Ok(ok)
}

/// Writes the C compiler and archiver wrappers of each target.
fn write_wrappers(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let write = |name: &str, body: String| -> Result<()> {
        let p = dir.join(name);
        std::fs::write(&p, body).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    for (_, zig) in TARGETS {
        // zig makes mimalloc's __DATE__ an error (reproducibility).
        write(
            &format!("cc-{zig}.sh"),
            format!(
                "#!/bin/sh\nexec cargo-zigbuild zig cc -- -g -fno-sanitize=all \
                 -Wno-error=date-time -target {zig} \"$@\"\n"
            ),
        )?;
    }
    write("ar.sh", "#!/bin/sh\nexec zig ar \"$@\"\n".to_owned())?;
    // Linking Windows import libraries (raw-dylib) calls MinGW's dlltool.
    write(
        "x86_64-w64-mingw32-dlltool",
        "#!/bin/sh\nexec zig dlltool \"$@\"\n".to_owned(),
    )
}

/// `cargo` with the C compiler and archiver of `target`.
fn cargo(wrappers: &Path, target: &str) -> Command {
    let zig = TARGETS
        .iter()
        .find(|(t, _)| *t == target)
        .map_or("", |(_, z)| z);
    let var = target.replace('-', "_");
    let mut cmd = Command::new(env!("CARGO"));
    cmd.env(format!("CC_{var}"), wrappers.join(format!("cc-{zig}.sh")))
        .env(format!("AR_{var}"), wrappers.join("ar.sh"))
        // Also for `cargo zigbuild`, which uses its own wrapper.
        .env(format!("CFLAGS_{var}"), "-Wno-error=date-time");
    cmd
}

/// Runs the tests of the Windows build under Wine, with this machine's
/// TeX Live (`cnf`: its `texmf.cnf` directories).
fn wine_tests(wrappers: &Path, cnf: &str) -> bool {
    let target = "x86_64-pc-windows-gnu";
    eprintln!("== tests of {target} under Wine");
    let mut cmd = cargo(wrappers, target);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs = vec![wrappers.to_path_buf()];
    dirs.extend(std::env::split_paths(&path));
    cmd.env("PATH", std::env::join_paths(dirs).unwrap_or(path))
        .env("WINEDEBUG", "-all")
        .env("TEXMFCNF", cnf)
        .env("CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER", "wine")
        .env(
            "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
            wrappers.join("cc-x86_64-windows-gnu.sh"),
        )
        .args([
            "test",
            "--workspace",
            "--exclude",
            "xtask",
            "--exclude",
            "retex-fuzz",
        ])
        .args(["--lib", "--tests", "--no-fail-fast", "--target", target]);
    cmd.status().is_ok_and(|s| s.success())
}

/// Builds retex for Windows and runs the unit tests and the sample gate
/// under Wine.
fn wine_gate(root: &Path, wrappers: &Path, filter: Option<&str>, keep: bool) -> Result<bool> {
    util::require_tools(&["wine", "pdftoppm", "kpsewhich"])?;
    let target = "x86_64-pc-windows-gnu";
    eprintln!("== retex.exe for {target}");
    let mut build = cargo(wrappers, target);
    build.args(["zigbuild", "--release", "-p", "retex", "--target", target]);
    if !build.status().is_ok_and(|s| s.success()) {
        return Err("cannot build retex.exe".into());
    }
    // Where cargo put it: CARGO_TARGET_DIR when set, as for the build.
    let exe = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join("target"))
        .join(format!("{target}/release/retex.exe"));
    // This machine's texmf.cnf files, as a Windows path list.
    let out = Command::new("kpsewhich")
        .args(["-all", "texmf.cnf"])
        .output()
        .map_err(|e| e.to_string())?;
    let cnf: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| Path::new(l).parent().map(|p| p.display().to_string()))
        .collect();
    let cnf = cnf.join(";");
    let tests = filter.is_some() || wine_tests(wrappers, &cnf);
    let tmp = TempDir::new("cross-wine", keep)?;
    let cache = tmp.path().join("cache");
    let mut samples: Vec<PathBuf> = [
        "tests/gate/*/*.tex",
        "samples/paper/*.tex",
        "samples/slides/*.tex",
        "samples/multilingual/*.tex",
        "samples/magazine/*.tex",
    ]
    .iter()
    .flat_map(|g| util::glob(&format!("{}/{g}", root.display())))
    .filter(|t| reference_pdf(t).is_file())
    .filter(|t| filter.is_none_or(|f| t.to_string_lossy().contains(f)))
    .collect();
    samples.sort();
    let (mut passed, mut failed, mut expected) = (0, 0, 0);
    for tex in &samples {
        let name = tex
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let work = tmp.path().join(&name);
        std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
        util::copy_document_dir(tex, &work)?;
        let options = SAMPLE_OPTIONS.iter().find(|(n, ..)| *n == name);
        // The references copied with the sample are not its output.
        for other in options.map_or(&[][..], |o| o.2) {
            let _ = std::fs::remove_file(work.join(other));
        }
        let mut cmd = Command::new("wine");
        cmd.arg(&exe)
            .args(options.map_or(&[][..], |o| o.1))
            .arg(format!("{name}.tex"))
            .current_dir(&work)
            .env("WINEDEBUG", "-all")
            .env("TEXMFCNF", &cnf)
            .env("RETEX_CACHE", &cache);
        util::deterministic_env(&mut cmd);
        let run = util::run_logged(&mut cmd, &work.join("retex.out"), Duration::from_secs(600))?;
        let mut verdict = compare(
            &work.join(format!("{name}.pdf")),
            &reference_pdf(tex),
            &work,
        );
        for other in options.map_or(&[][..], |o| o.2) {
            if verdict.is_ok() {
                let reference = tex.with_file_name(other);
                verdict = compare(&work.join(other), &reference, &work)
                    .map_err(|e| format!("{other}: {e}"));
            }
        }
        let why = WINE_ONLY_FAILURES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, w)| w);
        match (&verdict, why) {
            (Ok(()), _) => passed += 1,
            (Err(e), Some(w)) => {
                expected += 1;
                eprintln!("{name}: {e} (expected under Wine: {w})");
            }
            (Err(e), None) => {
                failed += 1;
                eprintln!(
                    "{name}: {e} ({:.1} s, see {})",
                    run.elapsed.as_secs_f64(),
                    work.join("retex.out").display()
                );
            }
        }
    }
    eprintln!(
        "wine: {passed}/{} samples identical, {failed} failed, {expected} expected failures",
        samples.len()
    );
    Ok(failed == 0 && tests)
}

/// Compares two PDFs at 300 dpi.
fn compare(candidate: &Path, reference: &Path, dir: &Path) -> Result<()> {
    if !candidate.is_file() {
        return Err("no PDF".into());
    }
    let a = raster::rasterize(candidate, dir, "cand")?;
    let b = raster::rasterize(reference, dir, "ref")?;
    if a.len() != b.len() {
        return Err(format!("{} pages, reference {}", a.len(), b.len()));
    }
    for (i, (pa, pb)) in a.iter().zip(&b).enumerate() {
        let d = raster::count_differences(&raster::load_png(pa)?, &raster::load_png(pb)?);
        if d > 0 {
            return Err(format!("page {}: {d} pixels differ", i + 1));
        }
    }
    Ok(())
}

/// The PDF a sample's pages are compared with: the `NAME.pdf` next to it,
/// lualatex's in `tests/gate/`, retex's own (as typeset on Linux) for the
/// showcases of `samples/`.
fn reference_pdf(tex: &Path) -> PathBuf {
    tex.with_extension("pdf")
}
