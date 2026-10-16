//! Differential tests against the `lpeg` of the reference `texlua`.
//!
//! `tests/lpeg/cases/*.lua` hold Lua snippets; `tests/lpeg/driver.lua` runs
//! each one under `pcall` and serializes the results deterministically.
//! The reference outputs in `tests/lpeg/ref/` were recorded with `texlua`
//! (TeX Live 2025, LuaTeX 1.22, LPeg 1.0.1).
//!
//! * `reference_is_current` reruns the cases in `texlua` and checks the
//!   committed references (skipped when `texlua` is missing). With
//!   `LPEG_BLESS=1` it rewrites them instead.
//! * `retex_matches_reference` runs the cases with this crate's `lpeg` and
//!   compares with the references.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

const CASES: &[&str] = &["basic", "captures", "grammar", "errors", "programs"];

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/lpeg")
}

fn reference_path(case: &str) -> PathBuf {
    dir().join("ref").join(format!("{case}.txt"))
}

fn run_retex(case: &str) -> String {
    let lua = mlua::Lua::new();
    retex_lpeg::install(&lua).expect("install lpeg");
    let driver = fs::read_to_string(dir().join("driver.lua")).expect("driver");
    let src =
        fs::read_to_string(dir().join("cases").join(format!("{case}.lua"))).expect("case file");
    lua.load(&driver)
        .set_name("=driver")
        .call::<String>((src, true))
        .unwrap_or_else(|e| panic!("{case}: driver failed: {e}"))
}

/// Runs the cases in texlua; `None` if texlua is not installed.
fn run_texlua(case: &str) -> Option<String> {
    let out = Command::new("texlua")
        .arg(dir().join("driver.lua"))
        .arg(dir().join("cases").join(format!("{case}.lua")))
        .current_dir(dir())
        .output();
    match out {
        Ok(o) => {
            assert!(
                o.status.success(),
                "texlua failed on {case}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            Some(String::from_utf8(o.stdout).expect("utf-8 output"))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => panic!("cannot run texlua: {e}"),
    }
}

#[test]
fn reference_is_current() {
    let bless = std::env::var_os("LPEG_BLESS").is_some();
    for case in CASES {
        let Some(out) = run_texlua(case) else {
            eprintln!("texlua not found: skipping the reference check");
            return;
        };
        let path = reference_path(case);
        if bless {
            fs::write(&path, &out).expect("write reference");
            continue;
        }
        let committed = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == out,
            "{} is out of date; rerun with LPEG_BLESS=1",
            path.display()
        );
    }
}

#[test]
fn retex_matches_reference() {
    let mut failures = Vec::new();
    let mut total = 0;
    for case in CASES {
        let reference = fs::read_to_string(reference_path(case)).expect("reference file");
        let ours = run_retex(case);
        let r: Vec<&str> = reference.lines().collect();
        let o: Vec<&str> = ours.lines().collect();
        total += r.len();
        if r.len() != o.len() {
            failures.push(format!(
                "{case}: {} reference lines, {} ours",
                r.len(),
                o.len()
            ));
        }
        for (a, b) in r.iter().zip(&o) {
            if a != b {
                failures.push(format!("{case}:\n  texlua: {a}\n  retex:  {b}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {total} cases differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("{total} cases match");
}
