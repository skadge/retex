//! `--log-file`: every message in full in a file (#129).

use std::process::Command;

#[test]
fn messages_are_written_in_full_to_a_file() {
    let dir = std::env::temp_dir().join(format!("retex-log-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // More bad boxes than the terminal shows.
    let boxes = "\\noindent\\rule{20cm}{1pt} x\n\n".repeat(30);
    std::fs::write(
        dir.join("doc.tex"),
        format!("\\documentclass{{article}}\\begin{{document}}\n{boxes}\\ref{{none}}\n\\end{{document}}\n"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(args)
            .arg("doc.tex")
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), err)
    };
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    let count = |text: &str| text.matches("bad box: ").count();
    let (_, err) = run(&["--log-file=m.txt", "--color=always", "--hyperlinks=always"]);
    assert!(err.contains("more bad boxes"), "{err}");
    let file = read("m.txt");
    assert_eq!(count(&file), 30, "{file}");
    assert!(file.contains("undefined reference `none`"), "{file}");
    assert!(file.contains("retex: wrote doc.pdf with"), "{file}");
    assert!(
        !file.contains('\u{1b}') && !file.contains("--verbose"),
        "{file}"
    );
    // Up to date and quiet: the same messages, one per line.
    let (_, err) = run(&["-q", "--message-format=short", "--log-file=m.txt"]);
    assert!(!err.contains("reference"), "{err}");
    let file = read("m.txt");
    let lines = file.lines().filter(|l| l.starts_with("doc.tex:"));
    assert_eq!(lines.count(), 31, "{file}");
    // JSON on stdout, text in the file.
    run(&["--message-format=json", "--log-file=m.txt"]);
    assert_eq!(count(&read("m.txt")), 30);
    // Not over a file of the build, nor a document, nor LuaTeX's output.
    let (_, err) = run(&["--no-aux-dir", "--force", "--log-file=doc.log"]);
    assert!(
        err.contains("the build writes a file of this name"),
        "{err}"
    );
    assert!(read("doc.log").starts_with("This is "));
    assert!(!run(&["--log-file"]).0);
    assert!(read("doc.tex").starts_with("\\documentclass"));
    let (ok, err) = run(&["--compat=lualatex", "--log-file=m.txt"]);
    assert!(!ok && err.contains("--log-file needs"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
