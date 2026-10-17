//! Native luaotfload compared with lualatex.
//!
//! `tests/data/otf-cases.tex` lists boxes to typeset in
//! `[lmroman10-regular]:+tlig;` at 10pt and Linux Libertine (regular and
//! bold, as fontspec requests them). `otf-ini.tex` runs them with
//! `retex -ini`; `otf-latex.tex` ran them with lualatex (TeX Live 2025,
//! luaotfload 3.29) to produce `otf-cases.expected`. `otf-dump.lua` writes
//! each box as one line. The tests are skipped when a font is not
//! installed.

use std::path::{Path, PathBuf};
use std::process::Command;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn have_font(name: &str) -> bool {
    Command::new("kpsewhich")
        .arg(name)
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

/// Runs `retex -ini` on `tests/data/<driver>.tex` (with the other `otf-*`
/// files next to it) and returns the file `<driver>.<ext>` it writes.
fn run(driver: &str, ext: &str) -> String {
    let dir = std::env::temp_dir().join(format!("retex-otf-{}-{driver}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in std::fs::read_dir(data("")).unwrap().flatten() {
        let n = f.file_name();
        if n.to_string_lossy().starts_with("otf-") {
            std::fs::copy(f.path(), dir.join(&n)).unwrap();
        }
    }
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", &format!("{driver}.tex")])
        .current_dir(&dir)
        .output()
        .unwrap();
    let res = std::fs::read_to_string(dir.join(format!("{driver}.{ext}")))
        .unwrap_or_else(|_| panic!("no output:\n{}", String::from_utf8_lossy(&out.stdout)));
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn compare(got: &str, expected: &str) {
    for (i, (g, x)) in got.lines().zip(expected.lines()).enumerate() {
        assert_eq!(g, x, "line {}", i + 1);
    }
    assert_eq!(got.lines().count(), expected.lines().count());
}

#[test]
fn shaping_with_discretionaries() {
    for f in [
        "lmroman10-regular.otf",
        "LinLibertine_R.otf",
        "LinLibertine_RB.otf",
    ] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let expected = std::fs::read_to_string(data("otf-cases.expected")).unwrap();
    compare(&run("otf-ini", "shaped"), &expected);
}

/// `luaotfload.aux` queries (`otf-aux.lua`) on Linux Libertine, Latin
/// Modern, Libertinus Math and a TFM font, compared with lualatex
/// (`otf-aux-latex.tex` produced `otf-aux.expected`).
#[test]
fn aux_functions() {
    for f in [
        "LinLibertine_R.otf",
        "lmroman10-regular.otf",
        "LibertinusMath-Regular.otf",
    ] {
        if !have_font(f) {
            eprintln!("{f} not installed; skipped");
            return;
        }
    }
    let expected = std::fs::read_to_string(data("otf-aux.expected")).unwrap();
    compare(&run("otf-aux-ini", "auxout"), &expected);
}
