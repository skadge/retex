//! Compiles a LaTeX file to PDF and prints its warnings and errors as the
//! `retex` program does.
//!
//! ```text
//! cargo run -p retex --example compile -- paper.tex
//! ```
//!
//! writes `paper.pdf` beside the source and exits with status 1 when
//! the build reported errors or wrote no PDF.

use std::path::PathBuf;
use std::process::ExitCode;

use retex::{Error, Retex, Severity};

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: compile FILE.tex");
        return ExitCode::from(2);
    };
    match Retex::new().compile_file(&path) {
        Ok(doc) => {
            for d in doc.diagnostics() {
                if d.severity >= Severity::Warning {
                    eprintln!("{d}");
                    for help in &d.help {
                        eprintln!("  help: {help}");
                    }
                }
            }
            let pdf = path.with_extension("pdf");
            if let Err(e) = std::fs::write(&pdf, doc.pdf()) {
                eprintln!("{}: {e}", pdf.display());
                return ExitCode::FAILURE;
            }
            eprintln!(
                "{}: {} pages, {} passes, {:.2} s",
                pdf.display(),
                doc.pages(),
                doc.passes(),
                doc.seconds()
            );
            if doc.errors().next().is_some() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(Error::Failed { diagnostics, .. }) => {
            for d in &diagnostics {
                eprintln!("{d}");
            }
            eprintln!("no PDF written");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
