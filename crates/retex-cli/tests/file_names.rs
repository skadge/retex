//! A main file with spaces in its name: TeX reads it as one file name,
//! and LaTeX reads `\jobname.aux` back under the whole name.

use std::path::Path;
use std::process::Command;

const DOC: &str = "\\documentclass{article}\n\\title{Robots}\n\\begin{document}\n\
    \\section{One}\\label{one}\nSee section~\\ref{one} of \\jobname.\n\\end{document}\n";

const NAME: &str = "Robots with personality";

/// Builds `NAME.tex` in `dir` with `args`; returns whether retex
/// succeeded, and its messages.
fn build(dir: &Path, args: &[&str]) -> (bool, String) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(format!("{NAME}.tex")), DOC).unwrap();
    let main = format!("{NAME}.tex");
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(args)
        .args(["--color=never", &main])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(dir)
        .output()
        .unwrap();
    let messages = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), messages)
}

/// The PDF's text, as far as a plain search of its bytes shows whether a
/// word is there: the job's files are checked instead where possible.
fn check(dir: &Path, ok: bool, messages: &str) {
    assert!(ok, "{messages}");
    assert!(!messages.contains("not found"), "{messages}");
    assert!(dir.join(format!("{NAME}.pdf")).is_file(), "{messages}");
    // The reference resolved: the .aux was read back under the whole
    // name, not as `with personality.aux` typeset in the text.
    assert!(!messages.contains("undefined"), "{messages}");
    assert!(!dir.join("Robots.aux").exists());
}

#[test]
fn a_main_file_with_spaces_in_its_name() {
    let dir = std::env::temp_dir().join(format!("retex-file-names-{}", std::process::id()));
    let (ok, messages) = build(&dir, &[]);
    check(&dir, ok, &messages);
    // The build files keep the whole name.
    let aux = std::fs::read_dir(dir.join(".retex"))
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
        .any(|f| f.file_name().to_string_lossy() == format!("{NAME}.aux"));
    let beside = dir.join(format!("{NAME}.aux")).is_file();
    assert!(aux || beside, "{messages}");

    // With a prelude (`--accessible` puts \DocumentMetadata before the
    // document), the name goes through the other first line.
    let (ok, messages) = build(&dir, &["--accessible"]);
    check(&dir, ok, &messages);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The library builds such a file too.
#[test]
fn the_library_builds_a_file_with_spaces_in_its_name() {
    let dir = std::env::temp_dir().join(format!("retex-file-names-lib-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{NAME}.tex"));
    std::fs::write(&path, DOC).unwrap();
    let doc = retex::Retex::new().compile_file(&path).expect("a PDF");
    assert_eq!(doc.pages(), 1);
    let undefined: Vec<_> = doc
        .diagnostics()
        .iter()
        .filter(|d| d.message.contains("undefined") || d.message.contains("not found"))
        .collect();
    assert!(undefined.is_empty(), "{undefined:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--no-aux-dir` and `-output-directory` leave the current directory
/// without `.retex/` (#95): the identity an earlier build chose is not
/// looked up there either.
#[test]
fn no_hidden_directory_with_no_aux_dir_or_an_output_directory() {
    let dir = std::env::temp_dir().join(format!("retex-no-aux-dir-{}", std::process::id()));
    for args in [
        &["--no-aux-dir"][..],
        &["-output-directory=out"],
        &["--no-aux-dir", "-output-directory=out"],
    ] {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(dir.join("hello.tex"), DOC).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(args)
            .args(["--color=never", "hello.tex"])
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        let messages = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {messages}");
        assert!(!dir.join(".retex").exists(), "{args:?}: {messages}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
