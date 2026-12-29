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
                "undefined-citation-typo"
                    | "bib-entry-not-closed"
                    | "bib-hints-bibtex"
                    | "bib-hints-biblatex"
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
            // The search-path separator in the hints is `;` on Windows.
            let expected = if cfg!(windows) {
                expected.replace("//: ", "//; ")
            } else {
                expected
            };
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

/// The category of each error, warning and hint of the same documents
/// (`tests/error_categories.txt`; `RETEX_BLESS=1` rewrites it): programs
/// group the messages by it.
#[test]
fn common_mistakes_have_categories() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/errors");
    let work = std::env::temp_dir().join(format!("retex-categories-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    copy_dir(&dir, &work);
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    names.sort();
    let run = |name: &std::ffi::OsString| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
        cmd.args(["--message-format=json", "main.tex"])
            .env("RETEX_CACHE", work.join(".cache"))
            .current_dir(work.join(name));
        common::tl_env(&mut cmd);
        let out = cmd.output().unwrap();
        let mut table = format!("{}\n", name.to_string_lossy());
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let text = |k: &str| v[k].as_str().unwrap_or("-").to_owned();
            // Said of an older TeX Live, whatever the document.
            if text("message").starts_with("TeX Live ") {
                continue;
            }
            if text("type") == "diagnostic" && text("severity") != "note" {
                let (severity, category) = (text("severity"), text("category"));
                table += &format!("  {severity} {category}: {}\n", text("message"));
            }
        }
        table
    };
    // The first run builds the format, for the others.
    let mut got = run(&names[0]);
    got.extend(common::par_map(&names[1..], run));
    let _ = std::fs::remove_dir_all(&work);
    let file = dir.with_file_name("error_categories.txt");
    if std::env::var_os("RETEX_BLESS").is_some() {
        std::fs::write(&file, &got).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&file).unwrap();
    assert_eq!(got, expected);
}

/// An EPS figure without Ghostscript: the build says that the conversion
/// needs it, not that a `-eps-converted-to.pdf` file is missing from
/// TeX Live.
#[cfg(unix)]
#[test]
fn eps_figure_without_ghostscript() {
    let Some(kpsewhich) = std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join("kpsewhich"))
            .find(|k| k.is_file())
    }) else {
        eprintln!("skipped: no kpsewhich");
        return;
    };
    let dir = std::env::temp_dir().join(format!("retex-eps-nogs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    // A search path with kpsewhich only: no Ghostscript, no repstopdf.
    std::os::unix::fs::symlink(&kpsewhich, dir.join("bin/kpsewhich")).unwrap();
    std::fs::write(
        dir.join("fig.eps"),
        "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 100 50\n\
         newpath 10 10 moveto 90 40 lineto stroke\nshowpage\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("doc.tex"),
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\
         \\includegraphics{fig.eps}\n\\end{document}\n",
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.args(["--offline", "doc.tex"])
        .current_dir(&dir)
        .env("PATH", dir.join("bin"));
    common::tl_env(&mut cmd);
    let out = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("the figure fig.eps was not converted to PDF"),
        "{err}"
    );
    assert!(err.contains("Ghostscript (`gs`) is not installed"), "{err}");
    assert!(!err.contains("in no package of TeX Live"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
