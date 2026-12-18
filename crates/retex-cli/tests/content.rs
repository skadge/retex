//! Page content streams compared with LuaTeX 1.22: where literals of each
//! mode and colour-stack literals go relative to text objects.
//!
//! `tests/data/litmodes.tex` draws Type 1 glyphs with literals between
//! them. `litmodes.content.expected` holds the content streams of the PDF
//! file `TZ=UTC SOURCE_DATE_EPOCH=0 luatex -ini` writes for it, without
//! the lines that show glyphs (Type 1 strings are written differently).

use std::path::{Path, PathBuf};
use std::process::Command;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

/// Writes a regenerated expected file whole (a rename): the test that
/// compares with it may be reading it at the same time.
fn write_expected(name: &str, contents: impl AsRef<[u8]>) {
    let tmp = data(&format!("{name}.{}", std::process::id()));
    std::fs::write(&tmp, contents).unwrap();
    std::fs::rename(&tmp, data(name)).unwrap();
}

/// The page content streams of an uncompressed PDF file, without the
/// lines with `TJ`; one stream after the other, separated by `--`.
fn content_streams(pdf: &[u8]) -> String {
    streams(pdf, false)
}

/// The page content streams, with the `TJ` lines if `with_text`.
fn streams(pdf: &[u8], with_text: bool) -> String {
    let text = String::from_utf8_lossy(pdf);
    let mut out = String::new();
    for obj in text.split("endobj") {
        // Content streams are the streams without a /Type or /Subtype.
        let Some(dict_end) = obj.find("stream\n") else {
            continue;
        };
        let dict = &obj[..dict_end];
        if dict.contains("/Type") || dict.contains("/Subtype") || dict.contains("/Length1") {
            continue;
        }
        let body = &obj[dict_end + 7..];
        let body = body.split("endstream").next().unwrap_or_default();
        for line in body.lines().filter(|l| with_text || !l.contains("TJ")) {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("--\n");
    }
    out
}

#[test]
fn literal_modes_and_colour_stacks_in_text() {
    let dir = std::env::temp_dir().join(format!("retex-content-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(data("litmodes.tex"), dir.join("litmodes.tex")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "litmodes.tex"])
        .current_dir(&dir)
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.join("litmodes.pdf"))
        .unwrap_or_else(|_| panic!("no PDF:\n{}", String::from_utf8_lossy(&out.stdout)));
    let _ = std::fs::remove_dir_all(&dir);
    let expected = std::fs::read_to_string(data("litmodes.content.expected")).unwrap();
    assert_eq!(content_streams(&pdf), expected);
}

/// Writes `litmodes.content.expected` from LuaTeX's PDF file (run with
/// `cargo test -- --ignored`; needs `luatex`).
#[test]
#[ignore]
fn regenerate_expected_content() {
    let dir = std::env::temp_dir().join(format!("retex-content-gen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(data("litmodes.tex"), dir.join("litmodes.tex")).unwrap();
    Command::new("luatex")
        .args(["-ini", "-interaction=nonstopmode", "litmodes.tex"])
        .current_dir(&dir)
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.join("litmodes.pdf")).unwrap();
    write_expected("litmodes.content.expected", content_streams(&pdf));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Right-to-left boxes and segments, compared with LuaTeX 1.22 text
/// included (`rtlout.tex`, Type 1 glyphs): a right-to-left segment is
/// placed from its right end in list order, so its text goes into one
/// `TJ` moving left, and a right-to-left box shipped out as the page has
/// its right edge at the origin.
#[test]
fn right_to_left_output() {
    let dir = std::env::temp_dir().join(format!("retex-rtlout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(data("rtlout.tex"), dir.join("rtlout.tex")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "rtlout.tex"])
        .current_dir(&dir)
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.join("rtlout.pdf"))
        .unwrap_or_else(|_| panic!("no PDF:\n{}", String::from_utf8_lossy(&out.stdout)));
    let _ = std::fs::remove_dir_all(&dir);
    let expected = std::fs::read_to_string(data("rtlout.content.expected")).unwrap();
    assert_eq!(streams(&pdf, true), expected);
}

/// Writes `rtlout.content.expected` from LuaTeX's PDF file (run with
/// `cargo test -- --ignored`; needs `luatex`).
#[test]
#[ignore]
fn regenerate_expected_rtl_output() {
    let dir = std::env::temp_dir().join(format!("retex-rtlout-gen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(data("rtlout.tex"), dir.join("rtlout.tex")).unwrap();
    Command::new("luatex")
        .args(["-ini", "-interaction=nonstopmode", "rtlout.tex"])
        .current_dir(&dir)
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.join("rtlout.pdf")).unwrap();
    write_expected("rtlout.content.expected", streams(&pdf, true));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs `engine` with `args` on fixture `name` (`tests/data/<name>.tex`)
/// and returns the page content streams, text included, followed by the
/// lines of the log the fixture reports (`@…`) and box displays.
fn observed(engine: &str, args: &[&str], name: &str) -> String {
    let dir = std::env::temp_dir().join(format!(
        "retex-content-{name}-{}-{}",
        std::process::id(),
        engine.len()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(data(&tex), dir.join(&tex)).unwrap();
    let out = Command::new(engine)
        .args(args)
        .args(["-interaction=nonstopmode", &tex])
        .current_dir(&dir)
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf")))
        .unwrap_or_else(|_| panic!("no PDF:\n{}", String::from_utf8_lossy(&out.stdout)));
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = streams(&pdf, true);
    for line in log.lines().filter(|l| {
        l.starts_with('@')
            || l.starts_with('.')
            || l.starts_with("> \\box")
            || l.starts_with("\\hbox")
    }) {
        s.push_str(line);
        s.push('\n');
    }
    s
}

/// The fixtures compared with LuaTeX 1.22 by [`observed`]: the engine
/// arguments for retex and for luatex.
const OBSERVED: &[(&str, &[&str], &[&str])] = &[
    // Virtual fonts defined from Lua: their characters' commands and the
    // `vf` library of their `lua` commands.
    ("vf-lua", &["-ini"], &["-ini"]),
    // Functions as `\latelua` data, which insert a virtual character
    // drawing with the `vf` library (as luapstricks does).
    ("latelua-fn", &["--compat=lualatex", "-fmt=luatex"], &[]),
    // Font expansion of a virtual font's packets.
    ("vf-expansion", &["-ini"], &["-ini"]),
];

#[test]
fn observed_as_luatex() {
    for (name, args, _) in OBSERVED {
        let got = observed(env!("CARGO_BIN_EXE_retex"), args, name);
        let expected = std::fs::read_to_string(data(&format!("{name}.expected"))).unwrap();
        assert_eq!(got, expected, "{name}");
    }
}

/// Writes the `.expected` files of [`OBSERVED`] from LuaTeX's output (run
/// with `cargo test -- --ignored`; needs `luatex`).
#[test]
#[ignore]
fn regenerate_expected_observed() {
    for (name, _, args) in OBSERVED {
        let s = observed("luatex", args, name);
        write_expected(&format!("{name}.expected"), s);
    }
}
