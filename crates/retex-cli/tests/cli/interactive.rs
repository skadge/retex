//! Interactive PDF features (`\pdfextension annot`, `startlink`, `dest`,
//! `outline`, `obj`, `catalog`/`info`/`names`/`trailer`, page attributes,
//! colour stacks across pages) compared with LuaTeX 1.22.
//!
//! The inputs are in `tests/data/interactive`; they draw only rules, so
//! the uncompressed PDF files can be compared byte for byte (except the
//! `/ID`, whose exact input LuaTeX does not document). The expected files
//! come from `tools/gen-pdf-expected.sh` (`luatex -ini`, `TZ=UTC`,
//! `SOURCE_DATE_EPOCH=0`).

use std::path::{Path, PathBuf};
use std::process::Command;

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/interactive")
}

/// Runs `retex -ini` on `<name>.tex`; returns the log and the PDF file.
fn run(name: &str) -> (String, Vec<u8>) {
    let dir = std::env::temp_dir().join(format!("retex-interactive-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in [format!("{name}.tex"), "data.txt".to_owned()] {
        std::fs::copy(data_dir().join(&f), dir.join(&f)).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", &format!("{name}.tex")])
        .current_dir(&dir)
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    (log, pdf)
}

/// Replaces the hex digits of `/ID [ <…> <…> ]` by `0`.
fn mask_id(pdf: &[u8]) -> Vec<u8> {
    let mut out = pdf.to_vec();
    if let Some(i) = out.windows(7).position(|w| w == b"/ID [ <") {
        let mut j = i + 7;
        while j < out.len() && out[j] != b']' {
            if out[j].is_ascii_hexdigit() {
                out[j] = b'0';
            }
            j += 1;
        }
    }
    out
}

/// The log without its banner and without the line LuaTeX's extra memory
/// count is on (not modelled exactly).
fn log_lines(log: &str, skip_banner: bool) -> Vec<String> {
    log.lines()
        .skip(usize::from(skip_banner))
        .filter(|l| !l.contains("words of extra memory"))
        .map(str::to_owned)
        .collect()
}

fn check(name: &str) {
    let (log, pdf) = run(name);
    let expected_pdf = std::fs::read(data_dir().join(format!("{name}.pdf.expected"))).unwrap();
    let (got, want) = (mask_id(&pdf), mask_id(&expected_pdf));
    if got != want {
        let g = String::from_utf8_lossy(&got);
        let w = String::from_utf8_lossy(&want);
        let first = g
            .lines()
            .zip(w.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        panic!(
            "{name}: PDF differs from LuaTeX's at line {}:\n  retex:  {:?}\n  luatex: {:?}",
            first + 1,
            g.lines().nth(first),
            w.lines().nth(first)
        );
    }
    let expected_log =
        std::fs::read_to_string(data_dir().join(format!("{name}.log.expected"))).unwrap();
    assert_eq!(
        log_lines(&log, true),
        log_lines(&expected_log, false),
        "{name}: log differs"
    );
}

#[test]
fn annotations_links_dests_outlines_objects() {
    check("annots");
}

#[test]
fn links_across_lines_with_margins() {
    check("link-lines");
}

#[test]
fn links_across_pages_and_name_trees() {
    check("link-pages");
}

#[test]
fn actions_info_outline_counts_and_object_files() {
    check("actions");
}

#[test]
fn colour_stacks_at_page_starts() {
    check("colorstacks");
}

#[test]
fn lua_dictionary_texts() {
    check("lua-texts");
}

#[test]
fn xyz_zoom_and_trailer_id() {
    check("zoom");
}

#[test]
fn running_dimensions_in_nested_boxes() {
    check("boxes");
}

#[test]
fn missing_pages_dests_and_threads() {
    check("missing");
}

#[test]
fn continued_links_end_at_the_endlink() {
    check("link-end");
}

#[test]
fn object_streams_and_their_statistics() {
    check("objstm");
}

#[test]
fn no_object_streams_after_an_uncompressed_object() {
    check("objstm-off");
}

#[test]
fn box_resources_nested_and_numbered() {
    check("forms");
}
