//! retex has no MetaPost, but has `mplib`: luamplib loads (ProfCollege
//! does at every document, issue #4) and a document that draws no figure
//! compiles; drawing one stops with an error that says why.

use std::process::Command;

fn run(name: &str, body: &str) -> String {
    let dir = std::env::temp_dir().join(format!("retex-mplib-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("m.tex"),
        format!("\\documentclass{{article}}\n\\usepackage{{luamplib}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"),
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", "m.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("m.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    log
}

#[test]
fn luamplib_loads_without_figures() {
    let log = run("load", "Hello!");
    assert!(!log.contains("\n! "), "{log}");
    assert!(log.contains("Output written"), "{log}");
}

#[test]
fn figures_stop_with_a_clear_error() {
    let log = run(
        "draw",
        "\\begin{mplibcode}\nbeginfig(1); draw origin--(10,10); endfig;\n\\end{mplibcode}",
    );
    assert!(log.contains("retex has no MetaPost (mplib) yet"), "{log}");
}
