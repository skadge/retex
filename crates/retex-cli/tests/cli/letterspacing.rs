//! Letterspacing compared with lualatex: luaotfload's `kernfactor` and
//! `letterspace` font options, as microtype's `\textls` uses them
//! (`tests/data/letterspacing.tex` writes each box as one line; lualatex
//! wrote `letterspacing.expected`). `\letterspacefont` is covered by the
//! `letterspacefont` ini fixture.

use std::path::Path;
use std::process::Command;

#[test]
fn letterspacing_like_luaotfload() {
    let have = Command::new("kpsewhich")
        .arg("texgyrepagella-regular.otf")
        .output()
        .is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
    if !have {
        eprintln!("texgyrepagella-regular.otf not installed; skipped");
        return;
    }
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let dir = std::env::temp_dir().join(format!("retex-letterspacing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        data.join("letterspacing.tex"),
        dir.join("letterspacing.tex"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-interaction=nonstopmode",
            "letterspacing.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let got = std::fs::read_to_string(dir.join("letterspacing.ls"))
        .unwrap_or_else(|_| panic!("no output:\n{}", String::from_utf8_lossy(&out.stdout)));
    let expected = std::fs::read_to_string(data.join("letterspacing.expected")).unwrap();
    for (i, (g, x)) in got.lines().zip(expected.lines()).enumerate() {
        assert_eq!(g, x, "line {}", i + 1);
    }
    assert_eq!(got.lines().count(), expected.lines().count());
    let _ = std::fs::remove_dir_all(&dir);
}
