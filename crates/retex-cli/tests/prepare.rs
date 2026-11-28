//! `Retex::prepare` makes the format before the first build, in a cache
//! of this test's own.

use std::path::Path;
use std::time::Instant;

fn formats(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            found.extend(formats(&p));
        } else if p.extension().is_some_and(|x| x == "fmt") {
            found.push(p.display().to_string());
        }
    }
    found
}

/// The test runs again as a child process with a cache of its own
/// (`RETEX_CACHE` is read once per process, and setting it here would
/// need `unsafe`).
#[test]
fn prepare_makes_the_format() {
    if let Some(cache) = std::env::var_os("RETEX_PREPARE_CACHE") {
        return in_child(Path::new(&cache));
    }
    let cache = std::env::temp_dir().join(format!("retex-prepare-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(&cache).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "prepare_makes_the_format", "--nocapture"])
        .env("RETEX_PREPARE_CACHE", &cache)
        .env("RETEX_CACHE", &cache)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&cache);
    eprintln!("{}", String::from_utf8_lossy(&out.stderr));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

fn in_child(cache: &Path) {
    let tex = retex::Retex::new().downloads(retex::Downloads::Never);
    assert!(formats(cache).is_empty());
    let started = Instant::now();
    tex.prepare().expect("prepare");
    eprintln!("prepare: {:?}", started.elapsed());
    let fmts = formats(cache);
    for name in ["lualatex.fmt", "pdflatex.fmt"] {
        assert!(
            fmts.iter().any(|f| f.ends_with(name)),
            "no {name} in {fmts:?}"
        );
    }
    let started = Instant::now();
    let doc = tex
        .compile(r"\documentclass{article}\begin{document}Hello\end{document}")
        .expect("compile");
    assert_eq!(doc.pages(), 1);
    // A document written for pdflatex uses the other prepared format.
    let doc = tex
        .compile("% !TEX program = pdflatex\n\\documentclass{article}\\begin{document}Hello\\end{document}")
        .expect("compile as pdflatex");
    assert_eq!(doc.pages(), 1);
    // No other format: the builds used the prepared ones.
    assert_eq!(formats(cache), fmts);
    eprintln!("first build after prepare: {:?}", started.elapsed());
}
