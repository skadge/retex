//! `unicode.utf8` (slnunicode) against LuaTeX: `tests/data/unicode-utf8/
//! probe.lua` run with `retex --luaonly` prints what texlua 1.22 printed
//! (`probe.expected`): Lua patterns over UTF-8 characters, with byte
//! positions and Unicode's character classes.

use std::path::Path;
use std::process::Command;

#[test]
fn unicode_utf8_as_luatex() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unicode-utf8");
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--luaonly", "probe.lua"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let got = String::from_utf8_lossy(&out.stdout);
    let want = std::fs::read_to_string(dir.join("probe.expected")).unwrap();
    for (i, (g, w)) in got.lines().zip(want.lines()).enumerate() {
        assert_eq!(g, w, "line {} of the probe", i + 1);
    }
    assert_eq!(got.lines().count(), want.lines().count(), "{got}");
}
