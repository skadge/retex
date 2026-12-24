//! Shared helpers of the tests.
//!
//! `RETEX_TEST_TL=<dir>` runs them against another TeX Live year's macro
//! packages: `<dir>/tree` holds that year's unpacked runtime archives
//! (`tex/...` or `texmf-dist/tex/...`) and `<dir>/fmt` a `lualatex.fmt`
//! built by retex from them (`retex -ini -jobname=lualatex lualatex.ini`
//! with `TEXINPUTS=<dir>/tree/tex//:`). The tree comes before the
//! installed one.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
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

/// `f` applied to each item, on as many threads as there are processors:
/// the tests that run many documents run them side by side. The results
/// are in the items' order.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<R>>> =
        items.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..n.min(items.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    *results[i].lock().unwrap() = Some(f(item));
                }
            });
        }
    });
    results
        .into_iter()
        .map(|r| r.into_inner().unwrap().expect("every item is done"))
        .collect()
}

/// Whether the TeX installation has `file`.
pub fn have(file: &str) -> bool {
    Command::new("kpsewhich")
        .arg(file)
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

/// The file `name` of `tests/data`.
pub fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}
