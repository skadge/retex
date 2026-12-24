//! Developer automation for retex.
//!
//! * `cargo xtask ci`: formatting, lints and tests (the commit gate).
//! * `cargo xtask oracle`: differential test against `lualatex` (logs, PDF
//!   fonts, 300 dpi rasters).
//! * `cargo xtask bench`: wall-time comparison with `lualatex`.
//! * `cargo xtask pgf`: the pgf/TikZ l3build suite with the candidate engine.
//! * `cargo xtask latex2e`, `cargo xtask l3`: the LaTeX team's l3build
//!   suites (kernel and required packages; expl3).
//! * `cargo xtask babel`: babel's l3build suite.
//! * `cargo xtask svg`: SVG conversion on resvg's test suite.
//! * `cargo xtask corpus`: real-world documents (arXiv papers, CTAN
//!   package documentation) compiled with lualatex and the candidate.
//! * `cargo xtask bib`: BibTeX and biber (retex-bib) against the installed
//!   programs.
//! * `cargo xtask index`: makeindex (retex-index) against the installed
//!   program.
//! * `cargo xtask wasm`: retex as a WebAssembly module, for the browser.
//! * `cargo xtask ooxml`: DOCX and PPTX files against ECMA-376's schemas.
//! * `cargo xtask odt-check`: the ODT (or DOCX) output as LibreOffice lays
//!   it out, against the PDF (the torture suite `tests/odt/`).
//!
//! See CONTRIBUTING.md for the full option lists.

mod babel;
mod bench;
mod bib;
mod bundle;
mod corpus;
mod cross;
mod diff;
mod harness;
mod index;
mod l3build;
mod latex;
mod lognorm;
mod odtcheck;
mod ooxml;
mod oracle;
mod pgf;
mod python;
mod raster;
mod sizes;
mod svg;
mod util;
mod wasm;

use std::path::Path;
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: cargo xtask <command> [options]

commands:
  ci                      fmt --check, clippy -D warnings, tests (not the slow ones)
         [--full]         all tests, the Python package's, the ODT torture suite
                          (odt-check) and the minimum Rust version (before a release)
  file-sizes [--update]   the limits on the lines of Rust files (also in ci);
                          --update lowers those of shorter files
  oracle FILE|DIR|GLOB... compare the candidate engine with lualatex
         [--engine CMD] [--keep] [--single-pass] [--external-passes] [--timeout SECS]
  bench FILE.tex          time lualatex and the candidate engine
         [--engine CMD] [--runs N] [--min-speedup X] [--save-baseline]
  pgf                     run the pgf/TikZ l3build suite (luatex engine)
         [--engine CMD] [--baseline] [--filter REGEX] [-j N] [--timeout SECS] [--list]
  latex2e                 run the latex3/latex2e l3build suite (luatex engine)
  l3                      run the latex3/latex3 (expl3) l3build suite (luatex engine)
  babel                   run the latex3/babel l3build suite (luatex engine)
         (same options as pgf)
  cross                   clippy for Windows and macOS (cross-compiled with zig)
         [--wine] [--filter TEXT] [--keep]  and the tests and samples under Wine
  svg                     SVG conversion on resvg's test suite
         [--filter TEXT] [-j N] [--save-baseline] [--list]
  corpus list|fetch|run|add|search  arXiv and CTAN documents (corpus/manifest.toml)
         (cargo xtask corpus help for the options)
  bib sets|list|prepare|ref|run  BibTeX and biber against the installed programs
         (cargo xtask bib help for the options)
  index sets|list|prepare|ref|run  makeindex against the installed program
         (cargo xtask index help for the options)
  wasm                    retex as a WebAssembly module (nightly, wasi-sdk)
         [--wasi-sdk DIR]
  python                  the Python package: its wheel (maturin), tested in a
         new virtual environment (uv) [--keep]
  ooxml FILE.docx|pptx... the WordprocessingML or PresentationML parts against
         --xsd DIR        ECMA-376's transitional schemas (xmllint; DIR, or
         [--keep]         RETEX_OOXML_XSD: the schemas' folder, from ECMA-376 Part 4)
  odt-check [FILE|DIR...] the ODT (or DOCX) as LibreOffice lays it out, against the
         [--format odt|docx] [--report DIR] [--engine CMD] [-j N] [--timeout SECS]
         [--keep]         PDF; without files, the suite tests/odt/ and its expected
                          failures; --corpus [NAME...] [--tag T] [--limit N]: rank
                          cached corpus documents (fails nothing)

  bundle-check [ARCHIVE]  the documents of crates/retex-data/core/ typeset by retex in
         [--retex BIN]    bwrap with only the bundle, no TeX Live and no network,
         [--online]       against lualatex (cargo xtask oracle); a T1 document must
         [--keep]         fail naming the package lm (--online: and download it).
         [--timeout S]    The bundle is the archive of core.lock, made by retex
         [--any-archive]  bundle --locked; an ARCHIVE given must have the lock's
                          SHA-256 (--any-archive: any). Each run within S seconds
                          (default 300)

The default candidate engine is target/release/retex.";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    }
    let command = args.remove(0);
    let mut args = util::Args::new(args);
    let result = match command.as_str() {
        "ci" => Ok(ci(args.flag("--full"))),
        "file-sizes" => sizes::run(args),
        "oracle" => oracle::run(args),
        "bundle-check" => bundle::run(args),
        "bench" => bench::run(args),
        "pgf" => pgf::run(args),
        "latex2e" => latex::run("latex2e", args),
        "l3" => latex::run("l3", args),
        "babel" => babel::run(args),
        "svg" => svg::run(args),
        "cross" => cross::run(args),
        "corpus" => corpus::run(args),
        "bib" => bib::run(args),
        "index" => index::run(args),
        "wasm" => wasm::run(args),
        "python" => python::run(args),
        "ooxml" => ooxml::run(args),
        "odt-check" => odtcheck::run(args),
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

/// The browser editor's tests (`web/test/`), in Node (`NODE`, or `node`)
/// 20 or later; skipped, with a note, without it.
fn web_tests() -> bool {
    let node = std::env::var("NODE").unwrap_or_else(|_| "node".to_owned());
    let major = Command::new(&node)
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            let v = String::from_utf8_lossy(&o.stdout).trim().to_owned();
            v.strip_prefix('v')?.split('.').next()?.parse::<u32>().ok()
        });
    if major.is_none_or(|m| m < 20) {
        eprintln!("xtask ci: the browser editor's tests need Node 20 or later (NODE): skipped");
        return true;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut tests: Vec<_> = std::fs::read_dir(root.join("web/test"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(".test.mjs"))
        .collect();
    tests.sort();
    eprintln!("$ {node} --test web/test/*.test.mjs");
    Command::new(&node)
        .args(["--test", "--test-reporter=dot"])
        .args(&tests)
        .status()
        .is_ok_and(|s| s.success())
}

/// The crates that hosts link into the browser's WebAssembly
/// (`wasm32-unknown-unknown`: no threads, processes or clock), and those
/// they depend on (docs/design/embedding.md, R9).
const BROWSER_CRATES: &[&str] = &[
    "retex-lsp",
    "retex-diag",
    "retex-highlight",
    "retex-svg",
    "retex-image",
    "retex-pdf-reader",
    "retex-pdf",
    "retex-kpath",
    "retex-font",
    "retex-synctex",
    "retex-fragments",
];

/// Checks that the browser crates build for `wasm32-unknown-unknown`
/// (when that target is installed), and that they do not gate code on
/// `target_os = "wasi"`, which takes the threaded branch in the browser
/// and panics at run time (`target_family = "wasm"` is meant).
fn browser_crates() -> bool {
    let root = util::workspace_root();
    let mut ok = true;
    for krate in BROWSER_CRATES {
        let src = root.join("crates").join(krate).join("src");
        for file in util::files_with_extension(&src, "rs") {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            for (i, line) in text.lines().enumerate() {
                if line.contains("target_os = \"wasi\"") {
                    eprintln!(
                        "{}:{}: target_os = \"wasi\" in a browser crate: use target_family = \"wasm\"",
                        file.display(),
                        i + 1
                    );
                    ok = false;
                }
            }
        }
    }
    if !ok {
        eprintln!("xtask ci: wasi-only gates in the browser crates");
        return false;
    }
    let installed = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("wasm32-unknown-unknown"));
    if !installed {
        eprintln!(
            "xtask ci: the browser crates' check needs the wasm32-unknown-unknown target \
             (rustup target add wasm32-unknown-unknown): skipped"
        );
        return true;
    }
    let mut args = vec!["check", "--target", "wasm32-unknown-unknown"];
    for krate in BROWSER_CRATES {
        args.extend(["-p", krate]);
    }
    if !cargo(&args) {
        eprintln!("xtask ci: the browser crates do not build for wasm32-unknown-unknown");
        return false;
    }
    true
}

/// The gate of every commit; with `full`, of a release: the slow tests
/// too (`#[ignore = "slow: ..."]`), the Python package's tests (`cargo
/// xtask python`), the ODT torture suite (`cargo xtask odt-check`) and a
/// check with the minimum Rust version.
fn ci(full: bool) -> bool {
    let test_all: &[&str] = &["test", "--workspace", "--quiet", "--", "--include-ignored"];
    let mut steps: Vec<&[&str]> = vec![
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
        // The library's documentation (docs.rs): no broken links, no
        // rustdoc warnings. Its examples run as doctests in the step
        // above.
        &[
            "rustdoc", "-p", "retex", "--lib", "--quiet", "--", "-D", "warnings",
        ],
        // retex without package downloads (no HTTP client, xz or tar).
        &[
            "clippy",
            "-p",
            "retex",
            "--no-default-features",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    ];
    if full {
        steps[2] = test_all;
    }
    for step in steps {
        if !cargo(step) {
            eprintln!("xtask ci: step failed");
            return false;
        }
    }
    if !sizes::run(util::Args::new(Vec::new())).unwrap_or_else(|e| {
        eprintln!("xtask ci: {e}");
        false
    }) {
        eprintln!("xtask ci: a file is over its limit of lines");
        return false;
    }
    if !web_tests() {
        eprintln!("xtask ci: the browser editor's tests fail");
        return false;
    }
    if !browser_crates() {
        return false;
    }
    if full {
        if let Some(missing) = python::missing_tools() {
            eprintln!(
                "xtask ci: the Python package's tests need maturin and uv: {missing} \
                 (uv: https://docs.astral.sh/uv/, then uv tool install maturin)"
            );
            return false;
        }
        match python::test(false) {
            Ok(true) => {}
            Ok(false) => {
                eprintln!("xtask ci: the Python package's tests fail (cargo xtask python)");
                return false;
            }
            Err(e) => {
                eprintln!("xtask ci: the Python package's tests: {e}");
                return false;
            }
        }
        // The ODT torture suite with LibreOffice (cargo xtask odt-check),
        // against its expected failures; skipped without LibreOffice.
        if !cargo(&["build", "--release", "-p", "retex"]) || !odtcheck::suite() {
            eprintln!("xtask ci: the ODT torture suite fails (cargo xtask odt-check)");
            return false;
        }
        // Through rustup's `cargo`, which selects the toolchain.
        let msrv = ["+1.88", "check", "--workspace", "--all-targets"];
        eprintln!("$ cargo {}", msrv.join(" "));
        let ok = Command::new("cargo")
            .args(msrv)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            eprintln!(
                "xtask ci: the minimum Rust version (1.88) fails (rustup toolchain install 1.88)"
            );
            return false;
        }
    }
    eprintln!("xtask ci: all green");
    true
}
