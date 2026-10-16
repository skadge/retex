//! The job's date: local time from `TZ`, `-utc`, `SOURCE_DATE_EPOCH`.
//!
//! The expected values were observed with LuaTeX 1.22 (`luatex -ini`) on
//! the same input and environment.

use std::process::Command;

/// Runs `retex -ini` with `env` and `extra` options on a file that shows
/// `\time`, `\day`, `\month` and `\year`; returns the matching terminal
/// line and the banner line of the log.
fn run(tag: &str, env: &[(&str, &str)], extra: &[&str]) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("retex-date-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \
         \\immediate\\write16{[\\the\\time/\\the\\day/\\the\\month/\\the\\year]}\\end\n",
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.arg("-ini")
        .args(extra)
        .args(["-interaction=nonstopmode", "t.tex"])
        .current_dir(&dir)
        .env_remove("SOURCE_DATE_EPOCH")
        .env_remove("FORCE_SOURCE_DATE");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let term = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = term
        .lines()
        .find(|l| l.starts_with('['))
        .unwrap_or_default()
        .to_owned();
    let log = std::fs::read_to_string(dir.join("t.log")).unwrap_or_default();
    let banner = log.lines().next().unwrap_or_default().to_owned();
    let _ = std::fs::remove_dir_all(&dir);
    (line, banner)
}

#[test]
fn local_time_from_tz() {
    let (line, banner) = run(
        "ist",
        &[("TZ", "IST-5:30"), ("SOURCE_DATE_EPOCH", "0")],
        &[],
    );
    assert_eq!(line, "[330/1/1/1970]");
    assert!(banner.ends_with(")  1 JAN 1970 05:30"), "{banner}");
}

#[test]
fn utc_option() {
    let (line, banner) = run(
        "utc",
        &[("TZ", "IST-5:30"), ("SOURCE_DATE_EPOCH", "1790000000")],
        &["-utc"],
    );
    assert_eq!(line, "[853/21/9/2026]");
    assert!(banner.ends_with(")  21 SEP 2026 14:13"), "{banner}");
}

#[test]
fn source_date_epoch_without_force() {
    // LuaTeX honours SOURCE_DATE_EPOCH even without FORCE_SOURCE_DATE.
    let (line, _) = run(
        "noforce",
        &[("TZ", "EST5EDT,M3.2.0,M11.1.0"), ("SOURCE_DATE_EPOCH", "0")],
        &[],
    );
    assert_eq!(line, "[1140/31/12/1969]");
}
