//! `--output-format=svg`: one SVG document of all pages.

use std::process::Command;

/// The SVG of a two-page document: a link to the second page on the
/// first, and a red rule.
fn convert(format: &str) -> (std::path::PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("retex-svgout-{format}-{}", std::process::id()));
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
            &format!("--output-format={format}"),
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
fn pages_glyphs_text_and_links() {
    let (dir, svg) = convert("svg");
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
    // Glyphs as shared outlines, the text in an invisible layer.
    assert!(svg.contains("<use xlink:href=\"#f"));
    assert!(svg.contains(">Hi</text>") && svg.contains(">Two</text>"));
    // Invisible in SVG 1.1 terms: Inkscape paints CSS's `transparent`
    // black.
    assert!(svg.contains("fill-opacity:0") && !svg.contains("transparent"));
    // The rule in red, the link to the second page.
    assert!(svg.contains("fill=\"#ff0000\""));
    assert!(svg.contains("<a xlink:href=\"#page2\">"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn editable_text() {
    let (dir, svg) = convert("svg-editable");
    assert!(!dir.join("doc.pdf").exists());
    // The text visible, in Latin Modern for cmr10, at its size (10pt is
    // 9.963bp) and
    // position; no glyph outlines and no invisible layer.
    assert!(
        svg.contains("font-family=\"'Latin Modern Roman', serif\""),
        "{svg}"
    );
    assert!(
        svg.contains("font-size=\"9.963\"") && svg.contains(">Hi</text>"),
        "{svg}"
    );
    assert!(!svg.contains("<use xlink:href=\"#f") && !svg.contains("class=\"t\""));
    let _ = std::fs::remove_dir_all(&dir);
}
