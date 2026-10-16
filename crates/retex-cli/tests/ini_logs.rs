//! Differential tests: run `retex -ini` on the fixtures in
//! `crates/retex-engine/tests/ini/` and compare the log and terminal output
//! with what LuaTeX produced (`tools/gen-ini-expected.sh`).
//!
//! Fixtures in [`MUST_PASS`] must match exactly; the others are reported
//! so that progress is visible, but do not fail the test.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Fixtures that must reproduce LuaTeX's output exactly.
const MUST_PASS: &[&str] = &[
    "csnames",
    "luadef",
    "luatex",
    "macros",
    "mathcodes",
    "ts-align",
    "ts-boxes",
    "ts-errors",
    "ts-hyph",
    "ts-ligkern",
    "ts-page",
    "ts-para",
    "openout",
    "writes",
];

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../retex-engine/tests/ini")
}

/// Runs retex on fixture `name`; returns (log, terminal) without banners.
fn run(name: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("retex-ini-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        fixtures_dir().join(format!("{name}.tex")),
        dir.join(format!("{name}.tex")),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", &format!("{name}.tex")])
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let term = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    let strip = |s: &str| {
        s.split_once('\n')
            .map(|(_, r)| r.to_owned())
            .unwrap_or_default()
    };
    (strip(&log), strip(&term))
}

/// A short report of the first differing line.
fn first_diff(expected: &str, got: &str) -> Option<String> {
    let e: Vec<&str> = expected.lines().collect();
    let g: Vec<&str> = got.lines().collect();
    for i in 0..e.len().max(g.len()) {
        let (a, b) = (e.get(i), g.get(i));
        if a != b {
            return Some(format!(
                "line {}:\n  expected: {:?}\n  got:      {:?}",
                i + 1,
                a.unwrap_or(&"<eof>"),
                b.unwrap_or(&"<eof>")
            ));
        }
    }
    None
}

#[test]
fn ini_fixtures_match_luatex() {
    let mut names: Vec<String> = std::fs::read_dir(fixtures_dir())
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            if p.extension()? != "tex" {
                return None;
            }
            Some(p.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    let mut failures = Vec::new();
    for name in &names {
        let (log, term) = run(name);
        let exp_log =
            std::fs::read_to_string(fixtures_dir().join(format!("{name}.log.expected"))).unwrap();
        let exp_term =
            std::fs::read_to_string(fixtures_dir().join(format!("{name}.term.expected"))).unwrap();
        let d = first_diff(&exp_log, &log)
            .map(|d| format!("log {d}"))
            .or_else(|| first_diff(&exp_term, &term).map(|d| format!("terminal {d}")));
        match d {
            None => eprintln!("PASS {name}"),
            Some(d) => {
                eprintln!("FAIL {name}: {d}");
                if MUST_PASS.contains(&name.as_str()) {
                    failures.push(name.clone());
                }
            }
        }
    }
    assert!(failures.is_empty(), "fixtures regressed: {failures:?}");
}
