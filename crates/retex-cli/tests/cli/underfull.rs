//! Underfull pages get an explanation in the default output mode.

use std::process::Command;

#[test]
fn underfull_pages_are_explained() {
    let dir = std::env::temp_dir().join(format!("retex-underfull-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // A format with a flush-bottom output routine: each page is packed to
    // the full \vsize.
    std::fs::write(
        dir.join("uf.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\hsize=100pt \\vsize=100pt \\baselineskip=12pt plus 1pt \\maxdepth=2pt\n\
         \\output={\\shipout\\vbox to\\vsize{\\unvbox255}}\n\\dump\n",
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "uf.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(st.status.success() || dir.join("uf.fmt").exists());
    // Two lines, then a box too tall for the rest of the page.
    std::fs::write(
        dir.join("doc.tex"),
        "\\hbox{a}\\hbox{b}\\hbox{\\vrule height 80pt}\\hbox{c}\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--no-aux-dir", "-fmt=uf", "doc.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("is ") && err.contains("shorter than the text height"),
        "stderr:\n{err}"
    );
    assert!(err.contains("did not fit"), "stderr:\n{err}");
    assert!(err.contains("\\raggedbottom"), "stderr:\n{err}");
    // It is one of the bad boxes, which are counted apart.
    assert!(err.contains("bad box: Page "), "stderr:\n{err}");
    assert!(!err.contains("warning: Page"), "stderr:\n{err}");
    // The log keeps TeX's own message.
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    assert!(log.contains("Underfull \\vbox"), "log:\n{log}");
    let _ = std::fs::remove_dir_all(&dir);
}
