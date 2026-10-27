//! The figure cache: a TikZ picture recorded in one build is replayed in
//! the next, with the same PDF.

use std::path::Path;
use std::process::Command;

const DOC: &str = "\\documentclass{article}
\\usepackage{tikz}
\\begin{document}
Some text before the picture.

\\begin{figure}[htbp]
\\centering
\\begin{tikzpicture}
  \\draw[thick] (0,0) rectangle (2,1);
  \\node at (1,0.5) {A node};
\\end{tikzpicture}
\\caption{A picture.}
\\end{figure}
And after it, \\begin{tikzpicture}[baseline]\\draw (0,0) circle (2pt);\\end{tikzpicture} in a line.
\\end{document}
";

/// Builds `doc.tex` in `dir`; returns the messages and the PDF.
fn build(dir: &Path, figures: &str) -> (String, Vec<u8>) {
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--color=never", "doc.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .env("RETEX_FIGURES", figures)
        .env("SOURCE_DATE_EPOCH", "1700000000")
        .current_dir(dir)
        .output()
        .unwrap();
    let messages = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let pdf = std::fs::read(dir.join("doc.pdf")).unwrap_or_default();
    (messages, pdf)
}

#[test]
fn pictures_replayed_in_the_next_build() {
    let dir = std::env::temp_dir().join(format!("retex-figures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doc.tex"), DOC).unwrap();
    let (_, plain) = build(&dir, "off");
    let (first, recorded) = build(&dir, "on");
    assert!(first.contains("2 cacheable"), "{first}");
    assert_eq!(plain, recorded);
    let (second, replayed) = build(&dir, "on");
    assert!(second.contains("2 replayed"), "{second}");
    assert_eq!(plain, replayed, "the replayed PDF differs");
    // An edited picture is typeset again (the one before it, from the same
    // state, is replayed).
    std::fs::write(
        dir.join("doc.tex"),
        DOC.replace("circle (2pt)", "circle (3pt)"),
    )
    .unwrap();
    let (third, _) = build(&dir, "on");
    assert!(third.contains("1 replayed"), "{third}");
    let _ = std::fs::remove_dir_all(&dir);
}
