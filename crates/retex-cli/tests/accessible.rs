//! `--accessible`: a tagged PDF (PDF/UA-2) with LaTeX's tagging, and the
//! accessibility checks.

use std::path::Path;
use std::process::Command;

/// Builds `text` as `name.tex` with `--accessible` in `dir`; returns the
/// messages.
fn build(dir: &Path, name: &str, text: &str) -> String {
    std::fs::write(dir.join(format!("{name}.tex")), text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--accessible", "--color=never", &format!("{name}.tex")])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(dir)
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn tagged_pdf_and_what_screen_readers_miss() {
    let dir = std::env::temp_dir().join(format!("retex-accessible-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let messages = build(
        &dir,
        "paper",
        "\\documentclass{article}\n\\usepackage{graphicx,tikz}\n\\title{A Paper}\n\
         \\begin{document}\n\\maketitle\n\\section{One}\nText.\n\
         \\includegraphics[width=1cm]{example-image}\n\
         \\includegraphics[width=1cm, alt={A grey rectangle}]{example-image}\n\
         \\begin{tikzpicture}\\draw (0,0) circle (1);\\end{tikzpicture}\n\
         \\begin{tikzpicture}[alt={A circle}]\\draw (0,0) circle (1);\\end{tikzpicture}\n\
         \\end{document}\n",
    );
    let pdf = std::fs::read(dir.join("paper.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-2.0"), "{messages}");
    assert!(
        messages.contains("image `example-image.pdf` has no alternative text"),
        "{messages}"
    );
    assert_eq!(
        messages.matches("has no alternative text").count(),
        2,
        "{messages}"
    );
    assert!(
        messages.contains("this TikZ picture has no alternative text\n  --> paper.tex:10"),
        "{messages}"
    );
    assert!(
        !messages.contains("not tagged") && !messages.contains("no title"),
        "{messages}"
    );

    let messages = build(
        &dir,
        "untitled",
        "\\documentclass{article}\n\\begin{document}\nText.\n\\end{document}\n",
    );
    assert!(messages.contains("the PDF has no title"), "{messages}");

    let messages = build(
        &dir,
        "slides",
        "\\documentclass{beamer}\n\\begin{document}\n\\begin{frame}Hi\\end{frame}\n\\end{document}\n",
    );
    assert!(messages.contains("the PDF is not tagged"), "{messages}");
    assert!(
        messages.contains("the beamer class does not support LaTeX's tagging yet"),
        "{messages}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
