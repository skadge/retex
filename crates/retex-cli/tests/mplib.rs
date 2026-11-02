//! MetaPost through luamplib: `mplib` is retex-mp in process. luamplib
//! loads (ProfCollege does at every document, issue #4), and figures are
//! drawn, `btex` labels included.

use std::process::Command;

fn run(name: &str, body: &str) -> String {
    let dir = std::env::temp_dir().join(format!("retex-mplib-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("m.tex"),
        format!("\\documentclass{{article}}\n\\usepackage{{luamplib}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"),
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=lualatex", "-interaction=nonstopmode", "m.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("m.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    log
}

#[test]
fn luamplib_loads_without_figures() {
    let log = run("load", "Hello!");
    assert!(!log.contains("\n! "), "{log}");
    assert!(log.contains("Output written"), "{log}");
}

#[test]
fn figures_are_drawn() {
    let log = run(
        "draw",
        "\\begin{mplibcode}\nbeginfig(1); draw fullcircle scaled 2cm withcolor red;\n\
         fill unitsquare scaled 1cm withcolor (0,.5,1); label(btex $x^2$ etex, origin);\n\
         endfig;\n\\end{mplibcode}",
    );
    assert!(!log.contains("\n! "), "{log}");
    assert!(!log.contains("Error"), "{log}");
    assert!(log.contains("Output written"), "{log}");
}

/// The figures' objects as Lua sees them, against what LuaTeX's mplib
/// gives for the same code (retex-mp's test data, written by
/// `export_dump.lua` under `luatex --luaonly`). The double-precision pens
/// are left out: Debian's LuaTeX computes their pen_info with fused
/// multiply-adds, which retex does not by default.
#[test]
fn lua_objects_match_luatex() {
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../retex-mp/src/testdata");
    for (src, mode, log) in [
        ("export_figs.mp", "scaled", "export_figs.mplog"),
        ("export_figs.mp", "double", "export_figs_double.mplog"),
        ("export_pens.mp", "scaled", "export_pens.mplog"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["--luaonly", "export_dump.lua", src, mode])
            .current_dir(&data)
            .output()
            .unwrap();
        let want = std::fs::read_to_string(data.join(log)).unwrap();
        // On Windows the standard output writes line ends as \r\n (a
        // lone \r, as in one prescript, is the data's own).
        let got = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert_eq!(got, want, "{src} {mode}");
    }
}
