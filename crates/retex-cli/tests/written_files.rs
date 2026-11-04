//! Files written during a run are found by later lookups, also in a
//! search path element with `//`, whose file names are read once when
//! the element is first walked.

use std::process::Command;

#[test]
fn files_written_during_the_run_are_found() {
    let dir = std::env::temp_dir().join(format!("retex-written-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    // A name in the directory before the run: the walk keeps a list.
    std::fs::write(dir.join("sub/existing.tex"), "").unwrap();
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
    // Forward slashes: a backslash would start a control sequence in
    // the document, and Windows takes both.
    let sub = dir.join("sub").to_string_lossy().replace('\\', "/");
    std::fs::write(
        dir.join("doc.tex"),
        format!(
            "\\immediate\\openin4=nothing.tex \\closein4\n\
             \\immediate\\openout1={sub}/late.tex \\immediate\\write1{{x}}\\immediate\\closeout1\n\
             \\immediate\\openin2=late.tex\n\
             \\ifeof2 \\message{{[openout missing]}}\\else \\message{{[openout found]}}\\closein2 \\fi\n\
             \\directlua{{local f = io.open(\"{sub}/lualate.tex\", \"w\") f:write(\"x\") f:close()}}\n\
             \\immediate\\openin3=lualate.tex\n\
             \\ifeof3 \\message{{[lua missing]}}\\else \\message{{[lua found]}}\\closein3 \\fi\n\
             \\csname end\\endcsname\n"
        ),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "--passes=1",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .env(
            "TEXINPUTS",
            format!("{sub}//{}", if cfg!(windows) { ";" } else { ":" }),
        )
        .env("openout_any", "a")
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("[openout found]"), "terminal:\n{term}");
    assert!(term.contains("[lua found]"), "terminal:\n{term}");
    std::fs::remove_dir_all(&dir).unwrap();
}
