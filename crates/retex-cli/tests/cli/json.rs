//! `--message-format=json`: JSON Lines on stdout, nothing else.

use crate::common;

use std::process::Command;

#[test]
fn diagnostics_and_the_end_of_the_build_as_json_lines() {
    let dir = std::env::temp_dir().join(format!("retex-json-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("mini.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\\dump\n",
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "mini.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(st.status.success() || dir.join("mini.fmt").exists());
    std::fs::write(
        dir.join("doc.tex"),
        "\\message{hello \"there\"}\n\\undefinedcs\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.args([
        "--message-format=json",
        "-fmt=mini",
        "--no-aux-dir",
        "doc.tex",
    ])
    .env("RETEX_CACHE", &dir)
    .current_dir(&dir);
    common::tl_env(&mut cmd);
    let out = cmd.output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines
            .iter()
            .all(|l| l.starts_with("{\"type\":") && l.ends_with('}')),
        "{stdout}"
    );
    assert!(
        lines.contains(
            &"{\"type\":\"diagnostic\",\"severity\":\"note\",\"message\":\"hello \\\"there\\\"\",\
              \"category\":null,\"origin\":null,\"file\":\"doc.tex\",\"line\":1,\"column\":null,\"end_column\":null,\
              \"source\":null,\"notes\":[],\"help\":[],\"fixes\":[]}"
        ),
        "{stdout}"
    );
    assert!(
        lines.iter().any(|l| l.contains("\"severity\":\"error\"")
            && l.contains("\"line\":2,\"column\":1,\"end_column\":13")),
        "{stdout}"
    );
    let last = lines.last().copied().unwrap_or_default();
    assert!(
        last.starts_with("{\"type\":\"finished\",\"status\":\"failed\",\"output\":null,"),
        "{stdout}"
    );
    assert!(
        last.contains("\"errors\":1,") && last.ends_with("\"version\":2}"),
        "{last}"
    );
    assert_eq!(out.status.code(), Some(1));
}

/// With an engine named the records are written too (#120), and an image
/// that is missing or cannot be read is an error of a build that goes on:
/// only LuaTeX's own output (`--compat` without records) stops there.
#[test]
fn records_with_an_engine_named() {
    let dir = std::env::temp_dir().join(format!("retex-json-compat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("mini.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\directlua{tex.enableprimitives('',{'saveimageresource','outputmode'})}\n\\dump\n",
    )
    .unwrap();
    std::fs::write(dir.join("bad.png"), "not an image\n").unwrap();
    let run = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
        cmd.args(args)
            .env("RETEX_CACHE", &dir)
            .current_dir(&dir)
            .stdin(std::process::Stdio::null());
        common::tl_env(&mut cmd);
        cmd.output().unwrap()
    };
    run(&["-ini", "-interaction=nonstopmode", "mini.ini"]);
    assert!(dir.join("mini.fmt").exists());
    std::fs::write(
        dir.join("doc.tex"),
        "\\outputmode=1 \\undefinedcs\n\\saveimageresource{missing.png}\n\
         \\saveimageresource{bad.png}\n\\shipout\\hbox{\\vrule width 9pt height 9pt}\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let args = [
        "--compat=lualatex",
        "-fmt=mini",
        "-interaction=nonstopmode",
        "doc.tex",
    ];
    let out = run(&[&["--message-format=json"], &args[..]].concat());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout
            .lines()
            .all(|l| l.starts_with("{\"type\":") && l.ends_with('}')),
        "{stdout}"
    );
    let error = |what: &str| {
        stdout
            .lines()
            .any(|l| l.contains("\"severity\":\"error\"") && l.contains(what))
    };
    assert!(
        error("undefinedcs") && error("missing.png") && error("bad.png"),
        "{stdout}"
    );
    assert!(dir.join("doc.pdf").exists(), "{stdout}");
    std::fs::remove_file(dir.join("doc.pdf")).unwrap();
    // Without records: LuaTeX's output, and no PDF, as with LuaTeX.
    let out = run(&args);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("no output PDF file produced") && !stdout.contains("{\"type\":"),
        "{stdout}"
    );
    assert!(!dir.join("doc.pdf").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
