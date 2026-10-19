//! Shared helpers of the differential tests of native macros.
//!
//! `RETEX_TEST_TL=<dir>` runs them against another TeX Live year's macro
//! packages: `<dir>/tree` holds that year's unpacked runtime archives
//! (`tex/...` or `texmf-dist/tex/...`) and `<dir>/fmt` a `lualatex.fmt`
//! built by retex from them (`retex -ini -jobname=lualatex lualatex.ini`
//! with `TEXINPUTS=<dir>/tree/tex//:`). The tree comes before the
//! installed one.

#![allow(dead_code)]

use std::process::Command;

/// Points `cmd` at the TeX Live year of `RETEX_TEST_TL`, if set.
pub fn tl_env(cmd: &mut Command) {
    if let Some(dir) = std::env::var_os("RETEX_TEST_TL") {
        let dir = std::path::PathBuf::from(dir);
        let tree = dir.join("tree");
        let inputs = format!(
            ".:{}//:{}//:",
            tree.join("tex").display(),
            tree.join("texmf-dist/tex").display()
        );
        cmd.env("TEXINPUTS", inputs)
            .env("TEXFORMATS", format!("{}:", dir.join("fmt").display()));
    }
}

/// The distinct `[native]` lines of the debug output that mention `what`
/// (for the message of a skipped test).
pub fn native_lines(debug: &str, what: &str) -> String {
    let mut lines: Vec<&str> = debug
        .lines()
        .filter(|l| l.starts_with("[native]") && l.contains(what))
        .collect();
    lines.sort_unstable();
    lines.dedup();
    lines.join("\n")
}

/// Whether the debug output shows the definition of `\name` matching one
/// of its native implementations.
pub fn macro_matched(debug: &str, name: &str) -> bool {
    let start = format!("[native] \\{name}: (");
    debug
        .lines()
        .any(|l| l.starts_with(&start) && l.ends_with(") matched"))
}

/// Whether the debug output (`RETEX_NATIVE_DEBUG`) shows the dependency
/// group `label` matching a known version.
pub fn matched(debug: &str, label: &str) -> bool {
    let start = format!("[native] {label} dependencies: 0x");
    debug
        .lines()
        .any(|l| l.starts_with(&start) && l.ends_with(" matched"))
}
