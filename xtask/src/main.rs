//! Developer automation for retex.
//!
//! * `cargo xtask ci` — formatting, lints and tests (the commit gate).

use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("ci") => ci(),
        _ => {
            eprintln!("usage: cargo xtask <ci>");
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

fn ci() -> ExitCode {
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
            return ExitCode::FAILURE;
        }
    }
    eprintln!("xtask ci: all green");
    ExitCode::SUCCESS
}
