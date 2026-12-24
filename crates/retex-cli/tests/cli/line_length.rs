//! Line lengths from kpathsea: `max_print_line`, `error_line` and
//! `half_error_line` set in the environment (as l3build does) change how
//! the log is broken, as with LuaTeX 1.22.

use std::process::Command;

/// Runs `retex -ini` with environment `env` on a file that shows a long
/// message and an error with context; returns the log.
fn run(tag: &str, env: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!("retex-lines-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let long = "x".repeat(150);
    std::fs::write(
        dir.join("t.tex"),
        format!(
            "\\catcode`\\{{=1 \\catcode`\\}}=2\n\\message{{{long}}}\n\\undefined {long}\n\\end\n"
        ),
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .current_dir(&dir);
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap();
    let log = std::fs::read_to_string(dir.join("t.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    log
}

#[test]
fn max_print_line_from_environment() {
    let x = "x".repeat(150);
    let wide = run("wide", &[("max_print_line", "9999")]);
    assert!(wide.contains(&format!("(./t.tex {x}\n")), "{wide}");
    let narrow = run("narrow", &[]);
    assert!(!narrow.contains(&x), "{narrow}");
}

#[test]
fn error_lines_from_environment() {
    // LuaTeX: the second context line fills `error_line` (60 here), ending
    // with `...`.
    let log = run("err", &[("error_line", "60"), ("half_error_line", "40")]);
    let after = log.split("\nl.3 \\undefined\n").nth(1).expect("context");
    let line = after.lines().next().unwrap();
    assert_eq!(line.len(), 60, "{log}");
    assert!(line.ends_with("..."), "{log}");
}
