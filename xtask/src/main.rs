//! Developer automation for retex.
//!
//! * `cargo xtask ci`: formatting, lints and tests (the commit gate).
//! * `cargo xtask oracle`: differential test against `lualatex` (logs, PDF
//!   fonts, 300 dpi rasters).
//! * `cargo xtask bench`: wall-time comparison with `lualatex`.
//! * `cargo xtask pgf`: the pgf/TikZ l3build suite with the candidate engine.
//!
//! See CONTRIBUTING.md for the full option lists.

mod bench;
mod diff;
mod lognorm;
mod oracle;
mod pgf;
mod raster;
mod util;

use std::process::{Command, ExitCode};

const USAGE: &str = "usage: cargo xtask <command> [options]

commands:
  ci                      fmt --check, clippy -D warnings, tests
  oracle FILE|DIR|GLOB... compare the candidate engine with lualatex
         [--engine CMD] [--keep] [--single-pass] [--external-passes] [--timeout SECS]
  bench FILE.tex          time lualatex and the candidate engine
         [--engine CMD] [--runs N] [--min-speedup X] [--save-baseline]
  pgf                     run the pgf/TikZ l3build suite (luatex engine)
         [--engine CMD] [--baseline] [--filter REGEX] [-j N] [--timeout SECS]

The default candidate engine is target/release/retex.";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    }
    let command = args.remove(0);
    let args = util::Args::new(args);
    let result = match command.as_str() {
        "ci" => Ok(ci()),
        "oracle" => oracle::run(args),
        "bench" => bench::run(args),
        "pgf" => pgf::run(args),
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            Ok(true)
        }
        other => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("xtask {command}: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Runs a cargo subcommand, reporting whether it succeeded.
fn cargo(args: &[&str]) -> bool {
    eprintln!("$ cargo {}", args.join(" "));
    Command::new(env!("CARGO"))
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn ci() -> bool {
    let steps: &[&[&str]] = &[
        &["fmt", "--all", "--check"],
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &["test", "--workspace", "--quiet"],
    ];
    for step in steps {
        if !cargo(step) {
            eprintln!("xtask ci: step failed");
            return false;
        }
    }
    eprintln!("xtask ci: all green");
    true
}
