//! The highlighting of the fixtures of `tests/data`, compared with
//! latexminted's (`tools/minted/oracle.py` writes the `.minted` files).
//!
//! `tests/data/LEXER/CASE` is code for lexer LEXER, `CASE.opts` its
//! options (`key=value` lines, minted's `pyopt` keys) and `CASE.minted`
//! what TeX Live's latexminted makes of it.

use std::path::Path;

#[test]
fn fixtures() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let mut failures = Vec::new();
    let mut count = 0;
    let mut dirs: Vec<_> = std::fs::read_dir(&data).unwrap().flatten().collect();
    dirs.sort_by_key(|d| d.path());
    for dir in dirs {
        let lexer = dir.file_name().to_string_lossy().into_owned();
        let mut files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .collect();
        files.sort();
        for f in files {
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".minted") || name.ends_with(".opts") {
                continue;
            }
            let Ok(expected) = std::fs::read_to_string(f.with_file_name(format!("{name}.minted")))
            else {
                continue;
            };
            let code = std::fs::read_to_string(&f).unwrap();
            let mut opts = retex_highlight::Options {
                lexer: lexer.clone(),
                ..Default::default()
            };
            if let Ok(o) = std::fs::read_to_string(f.with_file_name(format!("{name}.opts"))) {
                for line in o.lines().filter(|l| !l.trim().is_empty()) {
                    let (k, v) = line.split_once('=').unwrap();
                    opts.set(k, v).unwrap();
                }
            }
            count += 1;
            let got = retex_highlight::highlight(&code, &opts).unwrap();
            if got != expected {
                let line = got
                    .lines()
                    .zip(expected.lines())
                    .position(|(a, b)| a != b)
                    .unwrap_or(got.lines().count().min(expected.lines().count()));
                failures.push(format!(
                    "{lexer}/{name}, line {}:\n  got      {}\n  expected {}",
                    line + 1,
                    got.lines().nth(line).unwrap_or("<end>"),
                    expected.lines().nth(line).unwrap_or("<end>"),
                ));
            }
        }
    }
    assert!(count > 0, "no fixtures in {}", data.display());
    assert!(
        failures.is_empty(),
        "{} of {count} fixtures differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
