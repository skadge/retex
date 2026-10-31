//! `cargo xtask python`: the Python package (`crates/retex-python`).
//!
//! Builds its wheel with maturin (release build, abi3), installs it in a
//! new virtual environment and runs `crates/retex-python/tests` with
//! `unittest`. Needed: `maturin` and `uv` on `PATH` (for example
//! `uv tool install maturin`). The wheel is left in the target
//! directory's `wheels/`. `cargo xtask ci --full` runs it too.

use std::path::PathBuf;
use std::process::Command;

use crate::util::{self, Args, Result, TempDir};

const USAGE: &str = "usage: cargo xtask python [--keep]";

/// Runs the command.
pub fn run(mut args: Args) -> Result<bool> {
    let keep = args.flag("--keep");
    if !args.positional()?.is_empty() {
        return Err(USAGE.into());
    }
    test(keep)
}

/// The tools the tests need, missing from `PATH`, if any.
pub fn missing_tools() -> Option<String> {
    util::require_tools(&["maturin", "uv"]).err()
}

/// Builds the wheel and runs the tests (`keep`: keep the virtual
/// environment).
pub fn test(keep: bool) -> Result<bool> {
    util::require_tools(&["maturin", "uv"])?;
    let root = util::workspace_root();
    let crate_dir = root.join("crates/retex-python");
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let wheels = target.join("wheels");
    let _ = std::fs::remove_dir_all(&wheels);
    let status = |c: &mut Command| -> Result<bool> {
        eprintln!("$ {c:?}");
        c.status().map(|s| s.success()).map_err(|e| e.to_string())
    };
    let built = status(
        Command::new("maturin")
            .args(["build", "--release", "--out"])
            .arg(&wheels)
            .current_dir(&crate_dir),
    )?;
    if !built {
        return Ok(false);
    }
    let wheel = std::fs::read_dir(&wheels)
        .map_err(|e| format!("{}: {e}", wheels.display()))?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "whl"))
        .ok_or("maturin wrote no wheel")?;
    let env = TempDir::new("python", keep)?;
    let venv = env.path().join("venv");
    if !status(Command::new("uv").args(["venv", "-q"]).arg(&venv))? {
        return Ok(false);
    }
    let python = venv.join(if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    });
    if !status(
        Command::new("uv")
            .args(["pip", "install", "-q", "--python"])
            .arg(&python)
            .arg(&wheel),
    )? {
        return Ok(false);
    }
    // numpy and Pillow, for the tests of to_numpy and to_pil (not
    // dependencies of the package); without them (offline), those tests
    // are skipped.
    if !status(
        Command::new("uv")
            .args(["pip", "install", "-q", "--python"])
            .arg(&python)
            .args(["numpy", "pillow"]),
    )? {
        eprintln!("xtask python: numpy and Pillow not installed, their tests are skipped");
    }
    let ok = status(
        Command::new(&python)
            .args(["-B", "-m", "unittest", "discover", "-v", "-s", "tests"])
            .current_dir(&crate_dir),
    )?;
    if keep {
        eprintln!(
            "xtask python: virtual environment kept in {}",
            venv.display()
        );
    }
    eprintln!("xtask python: wheel {}", wheel.display());
    Ok(ok)
}
