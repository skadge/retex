//! The `pdf` Lua library in PDF mode, compared with LuaTeX 1.22.
//!
//! (DVI-mode behaviour is covered by the `pdflib` ini fixture.) The inputs
//! are in `tests/data`; the expected outputs come from running
//! `TZ=UTC SOURCE_DATE_EPOCH=0 luatex -ini -interaction=nonstopmode` on
//! them:
//!
//! * `pdflib-pdf.log.expected`: the log without its banner, up to the
//!   "no pages of output" warning (LuaTeX then prints PDF statistics,
//!   which retex does not);
//! * `pdflib-late.expected`: the log lines starting with `@`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

/// Runs `retex -ini` on `tests/data/<name>.tex`; returns the log and the
/// PDF file, if any.
fn run(name: &str) -> (String, Option<Vec<u8>>) {
    let dir = std::env::temp_dir().join(format!("retex-pdflib-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        data(&format!("{name}.tex")),
        dir.join(format!("{name}.tex")),
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", &format!("{name}.tex")])
        .current_dir(&dir)
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).ok();
    let _ = std::fs::remove_dir_all(&dir);
    (log, pdf)
}

#[test]
fn feedback_and_objects_without_pages() {
    let (log, _) = run("pdflib-pdf");
    let expected = std::fs::read_to_string(data("pdflib-pdf.log.expected")).unwrap();
    let got: String = log
        .lines()
        .skip(1)
        .take(expected.lines().count())
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(got, expected);
}

#[test]
fn immediate_objects_and_late_lua() {
    let (log, pdf) = run("pdflib-late");
    let expected = std::fs::read_to_string(data("pdflib-late.expected")).unwrap();
    let got: String = log
        .lines()
        .filter(|l| l.starts_with('@'))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(got, expected);
    // pdf.print in \latelua writes to the page stream (uncompressed here).
    let pdf = pdf.expect("PDF written");
    for text in ["PRINT-ORIGIN", "PRINT-DIRECT"] {
        assert!(
            pdf.windows(text.len()).any(|w| w == text.as_bytes()),
            "{text} missing from the page stream"
        );
    }
}
