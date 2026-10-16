//! The pass driver reruns until files read by the job stop changing.

use std::process::Command;

fn setup(dir: &std::path::Path) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("mini.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\\dump\n",
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "mini.ini"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(st.status.success() || dir.join("mini.fmt").exists());
    // Reads test.aux and writes the number of passes seen so far + 1,
    // capped at 3 so the document converges.
    std::fs::write(
        dir.join("doc.tex"),
        "\\immediate\\openin1=test.aux\n\
         \\ifeof1 \\count1=0 \\else \\read1 to \\x \\count1=\\x \\closein1 \\fi\n\
         \\ifnum\\count1<3 \\advance\\count1 1 \\fi\n\
         \\message{[seen \\the\\count1]}\n\
         \\immediate\\openout2=test.aux \\immediate\\write2{\\the\\count1}\\immediate\\closeout2\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
}

#[test]
fn reruns_until_aux_files_converge() {
    let dir = std::env::temp_dir().join(format!("retex-passes-{}", std::process::id()));
    setup(&dir);
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-fmt=mini", "-interaction=nonstopmode", "doc.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    // Pass 1 writes 1, pass 2 reads 1 and writes 2, pass 3 writes 3,
    // pass 4 reads 3 and writes 3 again: converged.
    assert!(
        term.contains("[seen 3]"),
        "terminal:\n{term}\nstderr:\n{err}"
    );
    assert_eq!(err.matches("rerunning").count(), 3, "stderr:\n{err}");

    // Classic single-pass behaviour.
    std::fs::remove_file(dir.join("test.aux")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--passes=1",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("[seen 1]"), "terminal:\n{term}");
    let _ = std::fs::remove_dir_all(&dir);
}
