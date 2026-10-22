//! `retex profile`: time goes to the macros running and to the packages
//! that defined them.

use std::process::Command;

#[test]
fn profile_charges_packages_and_macros() {
    let dir = std::env::temp_dir().join(format!("retex-profile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("mini.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\\dump\n",
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "mini.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(st.status.success() || dir.join("mini.fmt").exists());
    // A package whose macro loops for a while, called by the document.
    std::fs::write(
        dir.join("slow.sty"),
        "\\def\\slowstep{\\advance\\count1 by 1 \
         \\ifnum\\count1<400000 \\expandafter\\slowstep\\fi}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("doc.tex"),
        "\\input slow.sty\n\\def\\work{\\count1=0 \\slowstep}\n\\work\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["profile", "-fmt=mini", "--stacks=stacks.txt", "doc.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{report}\n{err}");
    assert!(report.contains("profile of doc.tex: one pass"), "{report}");
    // The loop's time goes to the package, and to its macro.
    let package_line = report
        .lines()
        .skip_while(|l| !l.starts_with("Time by package"))
        .nth(1)
        .unwrap_or_default();
    assert!(package_line.ends_with("  slow"), "{report}");
    assert!(report.contains("\\slowstep"), "{report}");
    // `\work` calls `\slowstep` last: it is no longer on the stack.
    let stacks = std::fs::read_to_string(dir.join("stacks.txt")).unwrap();
    assert!(
        stacks.lines().any(|l| l.starts_with("doc.tex;\\slowstep ")),
        "{stacks}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
