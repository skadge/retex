//! Error messages for common mistakes: each directory of `tests/errors/`
//! holds a document (`main.tex`) with a typical mistake (a missing brace, a
//! mistyped command, an unescaped `&`, …) and `expected.txt`, what retex
//! prints for it in the default output mode. Run with `RETEX_BLESS=1` to
//! rewrite the expected files after an intended change.

mod common;

use std::path::Path;
use std::process::Command;

/// The terminal output with what changes from run to run (times, the
/// hashed auxiliary directory) replaced.
fn normalize(out: &str) -> String {
    let mut s = String::new();
    for line in out.lines() {
        // The first run of a new version builds the format.
        if line.starts_with("retex: building the lualatex format")
            || line.starts_with("retex: format built in")
        {
            continue;
        }
        let mut l = line.to_owned();
        if let Some(i) = l.find(" in ")
            && l.starts_with("retex: ")
            && let Some(j) = l[i..].find(" s, ")
        {
            l.replace_range(i..i + j + 2, " in <time> s");
        }
        // Windows writes `.retex\main-…\main.log`.
        if cfg!(windows) && l.contains(".retex\\") {
            l = l.replace('\\', "/");
        }
        if let Some(i) = l.find(".retex/main-") {
            let end = l[i..].find('/').map_or(l.len(), |k| {
                l[i + k + 1..].find('/').map_or(i + k, |m| i + k + 1 + m)
            });
            l.replace_range(i..end, ".retex/main-<hash>");
        }
        s.push_str(&l);
        s.push('\n');
    }
    s
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let q = to.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &q);
        } else if e.file_name() != "expected.txt" {
            std::fs::copy(&p, &q).unwrap();
        }
    }
}

#[test]
fn common_mistakes_have_useful_messages() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/errors");
    let bless = std::env::var_os("RETEX_BLESS").is_some();
    let mut names: Vec<_> = std::fs::read_dir(&cases)
        .unwrap()
        .flatten()
        .filter(|e| e.path().join("main.tex").exists())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    // Cases that need BibTeX, where no BibTeX runs (retex.exe under Wine
    // cannot start the Linux one).
    let bibtex = Command::new("bibtex").arg("--version").output().is_ok();
    // A cache of the test's own: the messages for missing files depend on
    // whether TeX Live's package database is in the cache (the user's
    // may have one). The first case builds the format, alone.
    let cache = std::env::temp_dir().join(format!("retex-errors-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let run = |name: &String| {
        if !bibtex
            && matches!(
                name.as_str(),
                "undefined-citation-typo" | "bib-entry-not-closed"
            )
        {
            return None;
        }
        let work = std::env::temp_dir().join(format!("retex-errors-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        copy_dir(&cases.join(name), &work);
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .arg("main.tex")
            .env("RETEX_NO_SNAPSHOT", "1")
            .env("RETEX_CACHE", &cache)
            .env("RETEX_OFFLINE", "1")
            .env("NO_COLOR", "1")
            // Unicode symbols, whatever the locale of the test.
            .env("LC_ALL", "C.UTF-8")
            .current_dir(&work)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let got = normalize(&String::from_utf8_lossy(&out.stderr));
        let expected_path = cases.join(name).join("expected.txt");
        if bless {
            std::fs::write(&expected_path, &got).unwrap();
        } else {
            let expected = std::fs::read_to_string(&expected_path).unwrap_or_default();
            if got != expected {
                let _ = std::fs::remove_dir_all(&work);
                return Some(format!("--- {name}: expected\n{expected}--- got\n{got}"));
            }
        }
        let _ = std::fs::remove_dir_all(&work);
        None
    };
    let mut failures: Vec<String> = names.first().and_then(&run).into_iter().collect();
    failures.extend(
        common::par_map(names.get(1..).unwrap_or_default(), run)
            .into_iter()
            .flatten(),
    );
    let _ = std::fs::remove_dir_all(&cache);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
