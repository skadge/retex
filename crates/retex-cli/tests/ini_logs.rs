//! Differential tests: run `retex -ini` on the fixtures in
//! `crates/retex-engine/tests/ini/` and compare the log, the terminal output
//! and the DVI file (when there is a `<name>.dvi.expected`) with what LuaTeX
//! produced (`tools/gen-ini-expected.sh`).
//!
//! Every fixture must match exactly, except those in
//! [`KNOWN_DIFFERENCES`], which are only reported.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Fixtures known to differ from LuaTeX's output: reported, but they do
/// not fail the test. Every other fixture must match exactly.
const KNOWN_DIFFERENCES: &[&str] = &["pdf-whatsits", "restore-limit"];

/// Fixtures whose output depends on the platform, as LuaTeX's does: Lua's
/// own `math.random` is the C library's generator (`random` on Unix,
/// `rand` on Windows); the expected output is Linux's.
const PLATFORM_DIFFERENCES: &[&str] = if cfg!(windows) { &["random"] } else { &[] };

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../retex-engine/tests/ini")
}

/// What a run produced: log and terminal output without their banner
/// lines, and the DVI file, if any.
struct Output {
    log: String,
    term: String,
    dvi: Option<Vec<u8>>,
}

/// Runs retex on fixture `name`.
fn run(name: &str) -> Output {
    let dir = std::env::temp_dir().join(format!("retex-ini-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        fixtures_dir().join(format!("{name}.tex")),
        dir.join(format!("{name}.tex")),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", &format!("{name}.tex")])
        .current_dir(&dir)
        // The environment of tools/gen-ini-expected.sh.
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .output()
        .unwrap();
    // Logs may hold invalid UTF-8 (the invalid-utf8 fixture).
    let log = std::fs::read(dir.join(format!("{name}.log")))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let term = String::from_utf8_lossy(&out.stdout).into_owned();
    let dvi = std::fs::read(dir.join(format!("{name}.dvi"))).ok();
    let _ = std::fs::remove_dir_all(&dir);
    let strip = |s: &str| {
        s.split_once('\n')
            .map(|(_, r)| r.to_owned())
            .unwrap_or_default()
    };
    Output {
        log: strip(&log),
        term: strip(&term),
        dvi,
    }
}

/// Compares DVI files: the offset of the first differing byte.
fn dvi_diff(expected: Option<&[u8]>, got: Option<&[u8]>) -> Option<String> {
    match (expected, got) {
        (None, None) => None,
        (Some(_), None) => Some("dvi: no DVI file written".to_owned()),
        (None, Some(_)) => Some("dvi: unexpected DVI file".to_owned()),
        (Some(e), Some(g)) => {
            let at = e.iter().zip(g).position(|(a, b)| a != b);
            match at {
                None if e.len() == g.len() => None,
                None => Some(format!("dvi: length {} instead of {}", g.len(), e.len())),
                Some(i) => Some(format!("dvi: byte {i} is {} instead of {}", g[i], e[i])),
            }
        }
    }
}

/// A short report of the first differing line.
fn first_diff(expected: &str, got: &str) -> Option<String> {
    let e: Vec<&str> = expected.lines().collect();
    let g: Vec<&str> = got.lines().collect();
    for i in 0..e.len().max(g.len()) {
        let (a, b) = (e.get(i), g.get(i));
        if a != b {
            return Some(format!(
                "line {}:\n  expected: {:?}\n  got:      {:?}",
                i + 1,
                a.unwrap_or(&"<eof>"),
                b.unwrap_or(&"<eof>")
            ));
        }
    }
    None
}

#[test]
fn ini_fixtures_match_luatex() {
    let mut names: Vec<String> = std::fs::read_dir(fixtures_dir())
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            if p.extension()? != "tex" {
                return None;
            }
            Some(p.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    let mut failures = Vec::new();
    for name in &names {
        let out = run(name);
        let exp_log = String::from_utf8_lossy(
            &std::fs::read(fixtures_dir().join(format!("{name}.log.expected"))).unwrap(),
        )
        .into_owned();
        let exp_term = String::from_utf8_lossy(
            &std::fs::read(fixtures_dir().join(format!("{name}.term.expected"))).unwrap(),
        )
        .into_owned();
        let exp_dvi = std::fs::read(fixtures_dir().join(format!("{name}.dvi.expected"))).ok();
        let d = first_diff(&exp_log, &out.log)
            .map(|d| format!("log {d}"))
            .or_else(|| first_diff(&exp_term, &out.term).map(|d| format!("terminal {d}")))
            .or_else(|| dvi_diff(exp_dvi.as_deref(), out.dvi.as_deref()));
        match d {
            None => eprintln!("PASS {name}"),
            Some(d) => {
                eprintln!("FAIL {name}: {d}");
                if !KNOWN_DIFFERENCES.contains(&name.as_str())
                    && !PLATFORM_DIFFERENCES.contains(&name.as_str())
                {
                    failures.push(name.clone());
                }
            }
        }
    }
    assert!(failures.is_empty(), "fixtures regressed: {failures:?}");
}

/// With `-jobname`, a fatal error before the first file is read (the
/// file not found, in batch mode) still writes the log under the job's
/// name, as LuaTeX does (observed with `luatex -ini
/// -interaction=batchmode -jobname=foo nonexist.ini`). The format build
/// names its log so (#107).
#[test]
fn a_job_name_and_no_first_file() {
    let dir = std::env::temp_dir().join(format!("retex-ini-jobname-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-ini",
            "-interaction=batchmode",
            "-jobname=foo",
            "nonexist.ini",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let log = std::fs::read_to_string(dir.join("foo.log")).unwrap();
    assert!(
        log.contains("**nonexist.ini\n! Emergency stop.")
            && log.contains("*** (job aborted, file error in nonstop mode)"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A format of LaTeX 2026-06-01 or later belongs to TeX Live 2026: retex
/// then reports LuaTeX 1.24 everywhere, with the values that TeX Live
/// 2026's lualatex reports (observed: `\luatexversion`, `status`,
/// `kpse.version()`). The fixture `luatex-version` has LuaTeX 1.22's.
#[test]
fn luatex_124_with_a_format_of_latex_2026() {
    let dir = std::env::temp_dir().join(format!("retex-ini-124-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("fake.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\
         \\def\\fmtname{LaTeX2e}\\def\\fmtversion{2026-06-01}\n\
         \\directlua{tex.enableprimitives('', {'luatexversion', 'luatexbanner'})}\n\
         \\dump\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.tex"),
        "\\immediate\\write16{V=\\the\\luatexversion\\ \\luatexbanner}\n\
         \\directlua{texio.write_nl('S=' .. status.luatex_version .. ' '\n\
         .. status.development_id .. ' ' .. tex.luatexversion .. ' '\n\
         .. kpse.version())}\n\
         \\end\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(args)
            .env("TZ", "UTC")
            .env("SOURCE_DATE_EPOCH", "0")
            .env("FORCE_SOURCE_DATE", "1")
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    let out = run(&["-ini", "-interaction=nonstopmode", "fake.ini"]);
    assert!(out.status.success(), "{out:?}");
    let out = run(&[
        "--compat=lualatex",
        "-fmt=fake",
        "-interaction=nonstopmode",
        "use.tex",
    ]);
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(
        term.contains("V=124\\ This is LuaHBTeX, Version 1.24.0 (TeX Live 2026)")
            && term.contains("S=124 7724 124 kpathsea version 6.4.2"),
        "{term}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
