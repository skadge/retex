//! `cargo xtask pgf`: the pgf/TikZ l3build test suite as the litmus test.
//!
//! The pgf repository is cloned into `target/pgf` at the commit pinned in
//! `xtask/pgf.lock`. Its test suite is run with `l3build check -e luatex`
//! for the configurations `config-regression`, `config-examples` and
//! `config-examples-pdf`, one `l3build` invocation per test, spread over
//! `-j N` workers (see [`crate::l3build`] for the machinery shared with the
//! LaTeX team's suites).
//!
//! # Engine override
//!
//! l3build runs a test for engine `luatex` with the LaTeX format as
//! `luahbtex --fmt=lualatex <checkopts> -utc -jobname=NAME "\input NAME.lvt"`
//! (observed by running it with logging wrappers on `PATH`). The binary and
//! format come from the documented `specialformats` table (l3build manual,
//! "Non-standard formats/binaries"). The engine is substituted without
//! touching the clone. A generated driver script,
//! `target/pgf-work/l3build-engine.lua`, defines
//! `specialformats.latex.luatex = {binary = "engine.sh", format = "lualatex"}`
//! and then runs the installed `l3build.lua` with `texlua`. pgf's `build.lua`
//! extends an existing `specialformats` table instead of replacing it, so
//! the definition survives. Black-box checks confirm this: a logging wrapper
//! given as `binary` is the program that runs, with the same arguments, and
//! the driver with `luahbtex` reproduces the plain `l3build` results.
//! `engine.sh` puts the test harness first on `TEXINPUTS` and then runs the
//! candidate, or `luahbtex` for `--baseline`.
//!
//! # Test harness
//!
//! pgf's references need a newer `regression-test.tex` than TeX Live 2025's
//! (`\BEGINBOXTEST`, added in l3build 2026-08-02 according to its changelog).
//! The release pinned in `xtask/pgf.lock` is downloaded, and only its TeX
//! macro files are extracted into `target/l3build-<version>/`. The installed
//! l3build Lua program is still the one that runs the suite.
//!
//! Every fact used here comes from the l3build manual, from pgf's own
//! configuration files, or from observing l3build as a black box. l3build's
//! Lua sources are not a permitted reference (see CONTRIBUTING.md).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;
use serde_json::json;

use crate::l3build::{self, EngineSetup, Lock, Suite, Test};
use crate::util::{self, Args, Result};

/// The l3build configurations that make up the suite.
pub const CONFIGS: &[&str] = &[
    "config-regression",
    "config-examples",
    "config-examples-pdf",
];

const USAGE: &str = "usage: cargo xtask pgf [--engine CMD] [--baseline] [--filter REGEX] \
                     [-j N] [--timeout SECS] [--list] [--tl YEAR]";

/// Runs the command; returns whether the gate passed (no test that passes
/// with the real luatex fails with the candidate).
pub fn run(args: Args) -> Result<bool> {
    let opts = l3build::parse_common(args, USAGE)?;
    util::require_tools(&[
        "git",
        "l3build",
        "texlua",
        "kpsewhich",
        "timeout",
        "curl",
        "unzip",
        "sha256sum",
    ])?;
    let root = util::workspace_root();
    let name = opts.variant("pgf");
    let lock = Lock::read(&root.join(format!("xtask/{name}.lock")))?;
    let (repository, commit) = (lock.repository()?, lock.commit()?);
    let pgf = root.join(format!("target/{name}"));
    l3build::ensure_checkout(&pgf, &repository, &commit)?;
    let harness = ensure_harness(&root, &lock)?;
    let mut meta = serde_json::Map::new();
    meta.insert("pgf_repository".into(), json!(repository));
    meta.insert("pgf_commit".into(), json!(commit));
    meta.insert(
        "l3build_harness".into(),
        json!(lock.get("l3build_version")?),
    );
    let suite = Suite {
        command: "pgf",
        name,
        tests: discover_tests(&pgf)?,
        checkout: pgf,
        commit,
        meta,
        setup: EngineSetup::SpecialFormats { harness },
        env: Vec::new(),
        extra_files: Vec::new(),
        chunk: 1,
        rerun_across_configs: true,
        preinstall: Vec::new(),
    };
    l3build::run(suite, opts)
}

/// Lists the `.lvt`/`.pvt` tests of each configuration.
fn discover_tests(pgf: &Path) -> Result<Vec<Test>> {
    let re = Regex::new(r#"(?m)^\s*testfiledir\s*=\s*"([^"]+)""#).expect("valid regex");
    let mut tests = Vec::new();
    for config in CONFIGS {
        let path = pgf.join(format!("{config}.lua"));
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let dir = re
            .captures(&text)
            .map(|c| c[1].to_string())
            .ok_or_else(|| format!("{}: no testfiledir", path.display()))?;
        tests.extend(
            l3build::list_tests(&pgf.join(&dir))?
                .into_iter()
                .map(|name| Test {
                    module: String::new(),
                    config: (*config).to_string(),
                    writes: l3build::written_files(&pgf.join(&dir), &name),
                    name,
                }),
        );
    }
    Ok(tests)
}

/// Downloads the pinned l3build release (unless already present) and
/// extracts its TeX macro files (`tex/latex/l3build/`, i.e.
/// `regression-test.tex`) into `target/l3build-<version>/`. Only these
/// runtime inputs are used; the release's Lua code is not.
fn ensure_harness(root: &Path, lock: &Lock) -> Result<PathBuf> {
    let (version, url, sha256) = (
        lock.get("l3build_version")?,
        lock.get("l3build_url")?,
        lock.get("l3build_sha256")?,
    );
    let dir = root.join(format!("target/l3build-{version}"));
    let stamp = dir.join(".sha256");
    if fs::read_to_string(&stamp).is_ok_and(|s| s.trim() == sha256)
        && dir.join("regression-test.tex").is_file()
    {
        return Ok(dir);
    }
    println!("fetching l3build {version} test harness from {url}");
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let zip = dir.join("l3build.tds.zip");
    let status = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--location", "-o"])
        .arg(&zip)
        .arg(&url)
        .status()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !status.success() {
        return Err(format!("download of {url} failed"));
    }
    let out = Command::new("sha256sum")
        .arg(&zip)
        .output()
        .map_err(|e| format!("cannot run sha256sum: {e}"))?;
    let digest = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    if digest != sha256 {
        return Err(format!(
            "{url}: sha256 {digest} does not match l3build_sha256 in xtask/pgf.lock"
        ));
    }
    let status = Command::new("unzip")
        .args(["-q", "-o", "-j"])
        .arg(&zip)
        .arg("tex/latex/l3build/*")
        .arg("-d")
        .arg(&dir)
        .status()
        .map_err(|e| format!("cannot run unzip: {e}"))?;
    if !status.success() || !dir.join("regression-test.tex").is_file() {
        return Err(format!("{url}: no tex/latex/l3build/regression-test.tex"));
    }
    fs::remove_file(&zip).map_err(|e| e.to_string())?;
    fs::write(&stamp, format!("{sha256}\n")).map_err(|e| e.to_string())?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_file_parses() {
        let lock = Lock::read(&util::workspace_root().join("xtask/pgf.lock")).unwrap();
        assert_eq!(lock.commit().unwrap().len(), 40);
        assert!(lock.repository().unwrap().starts_with("https://"));
        assert!(lock.get("l3build_sha256").is_ok());
    }
}
