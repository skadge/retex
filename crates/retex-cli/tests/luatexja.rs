//! luatexja (LuaTeX-ja) compared with lualatex.
//!
//! luatexja is in TeX Live 2026, not 2025: these tests run when
//! `kpsewhich` finds it and the Harano Aji fonts (with TeX Live 2026's
//! `bin` first on the `PATH`), and are skipped otherwise. The expected
//! files were written by TeX Live 2026's lualatex (the luatexja of TeX
//! Live revision 80679).

use std::path::{Path, PathBuf};
use std::process::Command;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

/// Whether luatexja and its default fonts are installed, from TeX Live
/// 2026: TeX Live 2025's (Debian's texlive-lang-japanese) typesets some
/// of these documents differently, under lualatex too.
fn have_luatexja() -> bool {
    let tl2026 = Command::new("luatex")
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("TeX Live 2026"))
        .unwrap_or(false);
    tl2026
        && [
            "luatexja.sty",
            "ltjsarticle.cls",
            "HaranoAjiMincho-Regular.otf",
        ]
        .iter()
        .all(|f| {
            Command::new("kpsewhich")
                .arg(f)
                .output()
                .map(|o| o.status.success() && !o.stdout.is_empty())
                .unwrap_or(false)
        })
}

/// Whether luatexja, its vertical-writing classes and the Harano Aji
/// fonts are installed, from any TeX Live: for tests that check that a
/// document builds without errors, and do not compare its typesetting
/// with lualatex's.
fn have_luatexja_any() -> bool {
    [
        "luatexja.sty",
        "ltjtarticle.cls",
        "HaranoAjiMincho-Regular.otf",
    ]
    .iter()
    .all(|f| {
        Command::new("kpsewhich")
            .arg(f)
            .output()
            .map(|o| o.status.success() && !o.stdout.is_empty())
            .unwrap_or(false)
    })
}

/// Runs retex on `tests/data/<name>.tex` (with `files` next to it) and
/// returns the file `<name>.<ext>` it writes.
fn run(name: &str, files: &[&str], ext: &str) -> String {
    let dir = std::env::temp_dir().join(format!("retex-ltj-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    for f in std::iter::once(tex.as_str()).chain(files.iter().copied()) {
        std::fs::copy(data(f), dir.join(f)).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "--passes=1",
            "-interaction=nonstopmode",
            &tex,
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    // Logs break lines inside UTF-8 sequences, as LuaTeX's do.
    let res = std::fs::read(dir.join(format!("{name}.{ext}")))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_else(|_| panic!("no output:\n{}", String::from_utf8_lossy(&out.stdout)));
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn compare(got: &str, expected: &str) {
    for (i, (g, x)) in got.lines().zip(expected.lines()).enumerate() {
        assert_eq!(g, x, "line {}", i + 1);
    }
    assert_eq!(got.lines().count(), expected.lines().count());
}

/// The fontloader tables luatexja reads from `font.getfont` (vertical
/// metrics of the glyphs, `vert` substitutions, CID ordering, …).
#[test]
fn font_tables() {
    if !have_luatexja() {
        eprintln!("luatexja or Harano Aji not installed; skipped");
        return;
    }
    let got = run("luatexja-fontdata", &["luatexja-fontdata.lua"], "out");
    compare(
        &got,
        &std::fs::read_to_string(data("luatexja-fontdata.expected")).unwrap(),
    );
}

/// The `\\showbox0` displays of a log, from `> \\box0=` to `! OK`.
fn box_displays(log: &str) -> String {
    let mut boxes = String::new();
    let mut inside = false;
    for l in log.lines() {
        if l.starts_with("> \\box0=") {
            inside = true;
        }
        if inside {
            boxes.push_str(l);
            boxes.push('\n');
        }
        if l.starts_with("! OK") {
            inside = false;
        }
    }
    boxes
}

/// Compares the box displays of `tests/data/<name>.tex` with
/// `<name>.expected`.
fn compare_boxes(name: &str) {
    if !have_luatexja() {
        eprintln!("luatexja or Harano Aji not installed; skipped");
        return;
    }
    let log = run(name, &[], "log");
    compare(
        &box_displays(&log),
        &String::from_utf8_lossy(&std::fs::read(data(&format!("{name}.expected"))).unwrap()),
    );
}

/// Paragraphs of Japanese text: JFM glue, kanjiskip and xkanjiskip,
/// line breaking, as box displays.
#[test]
fn japanese_paragraphs() {
    compare_boxes("luatexja-boxes");
}

/// luaotfload's normalization of combining characters in Harano Aji.
#[test]
fn normalization() {
    compare_boxes("luatexja-normalize");
}

/// Ideographic variation sequences: the selector goes, the other
/// characters keep their nodes and what luatexja recorded about them.
#[test]
fn variation_sequences() {
    compare_boxes("luatexja-ivs");
}

/// Single adjustments (`palt`) as kerns around the glyph, pair kerns
/// before the second glyph, and luatexja's handling of both.
#[test]
fn proportional_alternates() {
    compare_boxes("luatexja-palt");
}

/// luaotfload's `-normalize`: no composition, no replacement.
#[test]
fn normalization_off() {
    compare_boxes("luatexja-normalize-off");
}

/// Vertical writing with `luatexja_cmapidv`: Identity-V fonts and RTT
/// boxes, the page content's text matrices and glyph runs as lualatex's.
#[test]
fn vertical_writing_identity_v() {
    if !have_luatexja() {
        eprintln!("luatexja or Harano Aji not installed; skipped");
        return;
    }
    let pdf = run("luatexja-cmapidv", &[], "pdf");
    let got: String = pdf
        .lines()
        .filter(|l| l.contains(" Tm ") || l.ends_with(" cm") || l.contains("/Identity-"))
        .map(|l| match l.find("/Encoding /Identity-") {
            Some(i) => format!("{}\n", &l[i..i + "/Encoding /Identity-H".len()]),
            None => format!("{l}\n"),
        })
        .collect();
    compare(
        &got,
        &std::fs::read_to_string(data("luatexja-cmapidv.expected")).unwrap(),
    );
}

/// Characters NFC replaces keep their glyph where the replacement has
/// another width (Harano Aji's U+212B).
#[test]
fn replacement_by_width() {
    if !have_luatexja() {
        eprintln!("luatexja or Harano Aji not installed; skipped");
        return;
    }
    let log = run("luatexja-nfc-width", &[], "log");
    let got: String = log
        .lines()
        .filter(|l| l.starts_with("C "))
        .map(|l| format!("{}\n", l.split(" (").next().unwrap_or(l)))
        .collect();
    compare(
        &got,
        &std::fs::read_to_string(data("luatexja-nfc-width.expected")).unwrap(),
    );
}

/// Vertical writing: tate boxes with the vertical forms of brackets
/// (luatexja turns vrt2 on in its vertical fonts), yoko boxes in them,
/// a vertical paragraph.
#[test]
fn vertical_writing() {
    compare_boxes("luatexja-tate");
}

/// A vertical-writing class builds (#108): luatexja refused to unbox
/// \box255 and the parts of a \vsplit ("Incompatible direction list
/// can't be unboxed") when pre_output_filter was not called and \vsplit
/// did not call vpack_filter.
#[test]
fn vertical_writing_class() {
    if !have_luatexja_any() {
        eprintln!("luatexja or Harano Aji not installed; skipped");
        return;
    }
    let log = run("luatexja-tate-class", &[], "log");
    let errors: Vec<&str> = log.lines().filter(|l| l.starts_with('!')).collect();
    assert!(errors.is_empty(), "errors: {errors:?}");
    assert!(
        log.contains("Output written on luatexja-tate-class.pdf (2 pages"),
        "{log}"
    );
}
