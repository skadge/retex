//! SVG images: `\saveimageresource` converts an SVG file into a PDF page.

use std::process::Command;

#[test]
fn svg_images_become_forms_with_their_text() {
    let dir = std::env::temp_dir().join(format!("retex-svg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("fig.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
  <rect x="10" y="10" width="80" height="40" fill="#c33"/>
  <text x="100" y="40" font-family="DejaVu Sans" font-size="20" visibility="hidden">Secret</text>
  <text x="100" y="80" font-family="DejaVu Sans" font-size="20">Hello</text>
</svg>"##,
    )
    .unwrap();
    std::fs::write(
        dir.join("doc.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\
         \\directlua{tex.enableprimitives('',tex.extraprimitives())}\n\
         \\outputmode=1 \\pdfvariable compresslevel=0 \\pdfvariable objcompresslevel=0\n\
         \\pagewidth=300bp \\pageheight=200bp\n\
         \\saveimageresource{fig.svg}\n\
         \\message{[\\the\\lastsavedimageresourcepages]}\n\
         \\shipout\\hbox{\\useimageresource\\lastsavedimageresourceindex}\n\
         \\end\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "doc.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("[1]"), "terminal:\n{term}");
    let pdf = std::fs::read(dir.join("doc.pdf")).unwrap();
    let has = |s: &str| pdf.windows(s.len()).any(|w| w == s.as_bytes());
    // 200 by 100 CSS pixels are 150 by 75 bp.
    assert!(has("/BBox [ 0 0 150 75 ]"), "no form of the image's size");
    // The invisible copy of the text, when DejaVu Sans is installed: a
    // Type 3 font whose codes map to Unicode. Hidden text has none (#55).
    if has("/Subtype /Type3") {
        assert!(has("<01><0048>") && has("3 Tr"), "no text layer");
        assert!(!has("<0053>"), "hidden text in the text layer");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// An SVG file whose elements are all hidden draws nothing, with a
/// warning that says why (#55).
#[test]
fn svg_images_with_hidden_content_are_reported() {
    let dir = std::env::temp_dir().join(format!("retex-svg-hidden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("fig.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
  <g visibility="hidden"><rect width="10" height="10"/></g>
</svg>"##,
    )
    .unwrap();
    std::fs::write(
        dir.join("doc.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\
         \\directlua{tex.enableprimitives('',tex.extraprimitives())}\n\
         \\outputmode=1 \\pagewidth=300bp \\pageheight=200bp\n\
         \\saveimageresource{fig.svg}\n\
         \\shipout\\hbox{\\useimageresource\\lastsavedimageresourceindex}\n\
         \\end\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "doc.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout).replace('\n', "");
    assert!(
        term.contains("(svg inclusion): nothing is drawn"),
        "terminal:\n{term}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
