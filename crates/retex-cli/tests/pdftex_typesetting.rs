//! Typesetting in pdfTeX mode against pdfTeX 1.40.28: IniTeX documents
//! in `tests/pdftex/`, run with `--compat=pdftex -ini`, whose line
//! breaker trace (`\tracingparagraphs`, lines starting with `@`) and
//! word positions (`\pdfsavepos`, lines starting with `P`) must be those
//! `pdftex -ini` wrote (`<name>.expected`).

use std::path::Path;
use std::process::Command;

/// The trace and position lines of a log.
fn traced(log: &str) -> Vec<&str> {
    log.lines()
        .filter(|l| {
            l.starts_with('@')
                || l.strip_prefix('P')
                    .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
        })
        .collect()
}

fn check(name: &str) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pdftex");
    let dir = std::env::temp_dir().join(format!("retex-pdftex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(fixtures.join(&tex), dir.join(&tex)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdftex", "-ini", "-interaction=batchmode", &tex])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read(dir.join(format!("{name}.log"))).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let expected = std::fs::read_to_string(fixtures.join(format!("{name}.expected"))).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (got, want) = (traced(&log), traced(&expected));
    if let Some(i) = (0..got.len().max(want.len())).find(|&i| got.get(i) != want.get(i)) {
        panic!(
            "{name}: line {} of the trace differs:\n  pdfTeX: {:?}\n  retex:  {:?}",
            i + 1,
            want.get(i),
            got.get(i)
        );
    }
}

/// Glue set ratios in double precision; font kerns counting in a line's
/// font stretch, also in the text of an unbroken discretionary; half a
/// step of font stretch left to the glue when expansion could take up a
/// line's whole shortfall.
#[test]
fn justification() {
    check("justification");
}

/// The line breaker's font stretch after hyphenation with plain TeX's
/// patterns, where TeX82's lists differ from LuaTeX's.
#[test]
fn hyphenation() {
    check("hyphenation");
}

/// The kern TeX82's hyphenation adds between a word and a character a
/// brace kept apart from it.
#[test]
fn brace_kerns() {
    check("brace-kerns");
}

/// Kerns chosen before ligatures form, as in TeX82's main loop.
#[test]
fn ligature_kerns() {
    check("ligature-kerns");
}
