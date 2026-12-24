//! Differential tests of the native macros: a document typeset with them and
//! with TeX's own definitions gives the same.

#[path = "../common/mod.rs"]
mod common;

mod datatool;
mod etoolbox;
mod hyperxmp;
mod intarray;
mod l3fp;
mod l3keyval;
mod l3regex;
mod l3tl;
mod latex;
mod pgfkeys;
mod pgflength;
mod pgfmath;
mod pgfsys;
mod xcolor;

use std::path::Path;
use std::process::{Command, Output};

/// Runs retex once on `<job>.tex` in `dir`, with the native macros or
/// without them. The debug output lists the definitions compared.
fn run_job(dir: &Path, job: &str, native: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.args(["--no-aux-dir", "--passes=1", "-interaction=nonstopmode"])
        .arg(format!("{job}.tex"))
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("RETEX_NATIVE_DEBUG", "1");
    if !native {
        cmd.env("RETEX_NO_NATIVE", "1");
    }
    common::tl_env(&mut cmd);
    cmd.output().unwrap()
}

/// Runs `x.tex`: what it wrote to `x.res`, with the log; the debug
/// output; and the PDF.
fn run_with_pdf(dir: &Path, native: bool) -> (String, String, Vec<u8>) {
    let out = run_job(dir, "x", native);
    let res = std::fs::read_to_string(dir.join("x.res")).unwrap_or_default();
    let log = std::fs::read_to_string(dir.join("x.log")).unwrap_or_default();
    let pdf = std::fs::read(dir.join("x.pdf")).unwrap_or_default();
    (
        res + "\n--- log ---\n" + &log,
        String::from_utf8_lossy(&out.stderr).into_owned(),
        pdf,
    )
}

/// [`run_with_pdf`], for the tests that compare no PDF.
fn run(dir: &Path, native: bool) -> (String, String) {
    let (res, debug, _) = run_with_pdf(dir, native);
    (res, debug)
}
