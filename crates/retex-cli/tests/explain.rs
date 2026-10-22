//! `retex explain`: what control sequences are and where they were
//! defined.

use std::path::{Path, PathBuf};
use std::process::Command;

mod common;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("retex-explain-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `retex explain` with `args` in `dir`: standard output, exit code.
fn explain(dir: &Path, args: &[&str], cache: Option<&Path>) -> (String, i32) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.arg("explain").args(args).current_dir(dir);
    if let Some(c) = cache {
        cmd.env("RETEX_CACHE", c);
    }
    common::tl_env(&mut cmd);
    let out = cmd.output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

#[test]
fn plain_document_is_explained_at_its_end() {
    let dir = temp_dir("plain");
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
    std::fs::write(dir.join("defs.sty"), "\\def\\greet#1{Hello #1}\n").unwrap();
    std::fs::write(
        dir.join("doc.tex"),
        "\\input defs.sty\n\\def\\greet#1{Hi #1}\n\\let\\salute\\greet\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let (out, code) = explain(
        &dir,
        &["-fmt=mini", "\\greet", "\\hbox", "\\grete", "doc.tex"],
        Some(&dir),
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(code, 1, "an undefined name: exit code 1\n{out}");
    assert!(
        out.starts_with(
            "\\greet is a macro\n  \
             defined at: doc.tex:2\n  \
             defined before at: defs.sty:1\n  \
             same as: \\salute\n  \
             parameters: #1\n  \
             expands to: Hi #1\n"
        ),
        "{out}"
    );
    assert!(out.contains("\n\\hbox is a TeX primitive\n"), "{out}");
    assert!(
        out.contains("\\grete is undefined\n  did you mean: "),
        "{out}"
    );
    assert!(out.contains("\\greet,"), "{out}");
}

#[test]
fn macros_of_formats_retex_builds_have_origins() {
    // retex builds a missing format from `<name>.ini` in its cache
    // directory, recording where the format's macros are defined.
    let dir = temp_dir("format");
    let cache = dir.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(
        cache.join("mini.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\\def\\fromformat{x}\n\\dump\n",
    )
    .unwrap();
    std::fs::write(dir.join("doc.tex"), "\\csname end\\endcsname\n").unwrap();
    let (out, code) = explain(
        &dir,
        &["-fmt=mini", "\\fromformat", "doc.tex"],
        Some(&cache),
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("\\fromformat is a macro\n  defined at: mini.ini:2 (from format mini)\n"),
        "{out}"
    );
}

fn have(file: &str) -> bool {
    Command::new("kpsewhich")
        .arg(file)
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

#[test]
fn latex_commands_at_begin_document() {
    if !have("article.cls") {
        eprintln!("skipped: no LaTeX");
        return;
    }
    let dir = temp_dir("latex");
    std::fs::write(
        dir.join("doc.tex"),
        "\\documentclass{article}\n\
         \\NewDocumentCommand\\doc{som}{x}\n\
         \\newcommand\\opt[2][a]{#1#2}\n\
         \\DeclareRobustCommand\\rob{r}\n\
         \\begin{document}\n\\undefinedhere\n\\end{document}\n",
    )
    .unwrap();
    let (out, code) = explain(&dir, &["\\doc", "\\opt", "\\rob", "\\section", "doc"], None);
    // Nothing typeset: no PDF.
    assert!(!dir.join("doc.pdf").exists());
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(code, 0, "{out}");
    for expected in [
        "it is a document command (\\NewDocumentCommand) with arguments `som`, whose code is\n    \
         \\doc code is a \\protected \\long macro\n      defined at: doc.tex:2\n",
        "it is a command with an optional argument (\\newcommand), default {a}, whose code is\n    \
         \\\\opt is a \\long macro\n      defined at: doc.tex:3\n      parameters: [#1]#2\n",
        "it is a robust command (\\DeclareRobustCommand), standing for\n    \
         \\rob␣ is a macro\n      defined at: doc.tex:4\n      expands to: r\n",
        "\\section is a macro\n  defined at: article.cls:",
    ] {
        assert!(out.contains(expected), "{expected}\n---\n{out}");
    }
}
