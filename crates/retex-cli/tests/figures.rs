//! The figure cache: a TikZ picture recorded in one build is replayed in
//! the next, with the same PDF.

use std::path::Path;
use std::process::Command;

const DOC: &str = "\\documentclass{article}
\\usepackage{tikz}
\\begin{document}
Some text before the picture,
\\begin{tikzpicture}
  \\draw[thick] (0,0) rectangle (2,1);
  \\node at (1,0.5) {A node};
\\end{tikzpicture}
and after it, \\begin{tikzpicture}[baseline]\\draw (0,0) circle (2pt);\\end{tikzpicture} in a line.
\\end{document}
";

/// Builds `doc.tex` in `dir`; returns the messages and the PDF.
fn build(dir: &Path, figures: &str) -> (String, Vec<u8>) {
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--color=never", "--force", "doc.tex"])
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

/// Font parameters are not in the source of a picture, nor in a macro or
/// a register: a picture that uses `em` was replayed at its old size.
/// (There is text before it: a picture that starts a paragraph is not
/// replayed.)
#[test]
fn a_changed_font_parameter_is_not_replayed() {
    let dir = std::env::temp_dir().join(format!("retex-figures-font-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |setting: &str| {
        format!(
            "\\documentclass{{article}}\n\\usepackage{{tikz}}\n\\begin{{document}}\n{setting} Text,\n\
             \\begin{{tikzpicture}}\\draw (0,0) rectangle (3em,1);\\end{{tikzpicture}}\n\
             \\end{{document}}\n"
        )
    };
    let settings = [
        "\\fontdimen6\\font=10pt",
        "\\fontdimen6\\font=40pt",
        "\\fontdimen6\\font=40pt\\hyphenchar\\font=-1",
        "\\fontdimen6\\font=40pt\\hyphenchar\\font=-1\\lpcode\\font`A=100",
    ];
    for s in settings {
        std::fs::write(dir.join("doc.tex"), doc(s)).unwrap();
        let (_, plain) = build(&dir, "off");
        let (first, cached) = build(&dir, "on");
        assert!(first.contains("0 replayed"), "{s}: {first}");
        assert_eq!(plain, cached, "{s}");
        let (second, _) = build(&dir, "on");
        assert!(second.contains("1 replayed"), "{s}: {second}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `font.addcharacters` changes a font without changing its name.
#[test]
fn a_font_with_changed_characters_is_not_replayed() {
    let dir = std::env::temp_dir().join(format!("retex-figures-chars-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for width in [10, 20] {
        let doc = format!(
            "\\documentclass{{article}}\n\\usepackage{{tikz}}\n\\font\\x=cmr10\\relax\n\
             \\directlua{{font.addcharacters(font.id('x'), {{characters = {{\
             [65] = {{width = {width} * 65536, height = 65536, depth = 0, index = 65}}}}}})}}\n\
             \\begin{{document}}\nText,\n\
             \\begin{{tikzpicture}}\\node[draw] {{\\x A}};\\end{{tikzpicture}}\n\
             \\end{{document}}\n"
        );
        std::fs::write(dir.join("doc.tex"), doc).unwrap();
        let (_, plain) = build(&dir, "off");
        let (first, cached) = build(&dir, "on");
        assert!(first.contains("0 replayed"), "{width}: {first}");
        assert_eq!(plain, cached, "{width}");
        let (second, _) = build(&dir, "on");
        assert!(second.contains("1 replayed"), "{width}: {second}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
