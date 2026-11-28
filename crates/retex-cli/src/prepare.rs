//! `retex prepare`: what the first build of a document makes before it
//! typesets (the TeX tree, the LaTeX format, the default fonts' data),
//! made now, as [`crate::Retex::prepare`] does for a program.

use std::process::ExitCode;
use std::time::Instant;

use crate::{Downloads, Identity, Retex};

const USAGE: &str = "\
Usage: retex prepare [--lualatex|--pdflatex] [--tl=YEAR] [--offline]
  makes the TeX tree and the lualatex and pdflatex formats in retex's cache
  now (about 5 s and 30 s), so that the first build of a document starts at once
  --lualatex   only lualatex's format
  --pdflatex   only pdflatex's format, for documents written for pdflatex
  --tl=YEAR    the TeX Live year, as for a build
  --offline    no package downloads
";

/// Runs `retex prepare ARGS`.
pub fn run(args: &[String]) -> ExitCode {
    let mut tex = Retex::new();
    let mut only = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let year = if let Some(y) = a.strip_prefix("--tl=").or_else(|| a.strip_prefix("-tl=")) {
            Some(y.to_owned())
        } else if a == "--tl" || a == "-tl" {
            Some(it.next().cloned().unwrap_or_default())
        } else {
            None
        };
        if let Some(y) = year {
            match y.parse::<u16>() {
                Ok(y) => tex = tex.texlive(y),
                Err(_) => {
                    eprintln!("retex prepare: --tl takes a year (2025, 2026), not `{y}`");
                    return ExitCode::from(2);
                }
            }
        } else if a == "--lualatex" {
            only = Some("lualatex");
        } else if a == "--pdflatex" {
            only = Some("pdflatex");
        } else if a == "--offline" {
            tex = tex.downloads(Downloads::Never);
        } else if a == "-h" || a == "--help" {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        } else {
            eprintln!("retex prepare: unknown argument {a}\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    // Auto's builds use lualatex's format for a document not written for
    // pdflatex (Retex::prepare does the same with Identity::Auto).
    let identities = [
        ("lualatex", Identity::Auto),
        ("pdflatex", Identity::PdfLatex),
    ];
    for (name, identity) in identities
        .into_iter()
        .filter(|(n, _)| only.is_none_or(|o| o == *n))
    {
        let started = Instant::now();
        // One identity at a time, to report each format.
        let tex = tex.clone().identity(identity);
        let result = match identity {
            Identity::Auto => tex.prepare_lualatex(),
            _ => tex.prepare(),
        };
        if let Err(e) = result {
            match &e {
                crate::Error::Failed { diagnostics, .. } if !diagnostics.is_empty() => {
                    for d in diagnostics {
                        eprintln!("{d}");
                    }
                }
                _ => eprintln!("retex prepare: {e}"),
            }
            eprintln!("retex prepare: {name} is not ready");
            return ExitCode::FAILURE;
        }
        eprintln!(
            "retex prepare: {name} ready in {:.1} s",
            started.elapsed().as_secs_f64()
        );
    }
    ExitCode::SUCCESS
}
