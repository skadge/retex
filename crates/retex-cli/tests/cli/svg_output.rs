//! `--output-format=svg`: one SVG document of all pages.

use std::process::Command;

/// The SVG of a two-page document: a link to the second page on the
/// first, and a red rule.
fn convert() -> (std::path::PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("retex-svgout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("doc.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\
         \\directlua{tex.enableprimitives('',tex.extraprimitives())}\n\
         \\outputmode=1 \\pdfextension mapfile{pdftex.map}\n\
         \\pagewidth=200bp \\pageheight=100bp \\hoffset=-1in \\voffset=-1in\n\
         \\font\\r=cmr10 \\r\n\
         \\shipout\\vbox{\\hbox{\\pdfextension startlink goto page 2 {/XYZ}Hi\\pdfextension endlink}\
         \\hbox{\\pdfextension literal{1 0 0 rg}\\vrule width 50bp height 10bp}}\n\
         \\shipout\\hbox{Two}\n\
         \\end\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-ini",
            "-interaction=nonstopmode",
            "--output-format=svg",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let svg = std::fs::read_to_string(dir.join("doc.svg")).unwrap_or_else(|_| {
        panic!(
            "no SVG:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (dir, svg)
}

#[test]
fn pages_text_and_links() {
    let (dir, svg) = convert();
    assert!(!dir.join("doc.pdf").exists());
    // Two pages side by side, 20pt apart; the document's size is the
    // first page's (Inkscape's first page).
    assert_eq!(svg.matches("<inkscape:page ").count(), 2);
    assert!(svg.contains("viewBox=\"0 0 200 100\""), "{}", &svg[..400]);
    assert!(
        svg.contains("<inkscape:page x=\"220\" y=\"0\""),
        "{}",
        &svg[..800]
    );
    assert!(svg.contains("inkscape:groupmode=\"layer\""));
    // The text as text, in Latin Modern for cmr10, at its size (10pt is
    // 9.963bp) and position; no glyph outlines.
    assert!(
        svg.contains("font-family=\"'Latin Modern Roman', serif\""),
        "{svg}"
    );
    assert!(
        svg.contains("font-size=\"9.963\"") && svg.contains(">Hi</text>"),
        "{svg}"
    );
    assert!(svg.contains(">Two</text>"));
    assert!(!svg.contains("<use xlink:href=\"#f"));
    // The rule in red, the link to the second page.
    assert!(svg.contains("fill=\"#ff0000\""));
    assert!(svg.contains("<a xlink:href=\"#page2\">"));
    let _ = std::fs::remove_dir_all(&dir);
}
