//! The print checks of `-output-format=pdf-x4` on the preflight cases
//! (`tests/preflight/cases`): what retex reports on each, against what a
//! commercial preflight tool's profiles found on the same files
//! (`tests/preflight/results`). The pictures the cases include are made
//! here (the cases' own are made by ImageMagick, which CI does not have).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The cases checked, and the print warnings retex gives on each (the
/// start of each message, after `warning (print): `). The control cases
/// must give none.
const EXPECTED: &[(&str, &[&str])] = &[
    ("control-cmyk", &[]),
    ("control-gray", &[]),
    (
        "color-ink-coverage",
        &["page 1: 2 objects with 400% total ink, above 320%"],
    ),
    (
        "color-rich-black-text",
        &[
            "page 1: text of 9 pt in rich black",
            "page 1: text of 7.97 pt in more than one ink",
        ],
    ),
    (
        "color-registration",
        &[
            "page 1: 2 objects with 400% total ink",
            "page 1: text of 10 pt in rich black",
        ],
    ),
    (
        "color-spot-named-process",
        &["page 1: registration colour (all inks at 100%)"],
    ),
    (
        "color-white-overprint",
        &["page 1: a white object set to overprint"],
    ),
    ("font-tiny-text", &["page 1: white text of 4 pt"]),
    (
        "geom-near-trim",
        &["page 1: content 0.7 mm from the trim, inside the 3 mm safety margin"],
    ),
    (
        "geom-no-bleed",
        &["page 1: art at the edge of the page stops short of the 3 mm bleed along all four edges"],
    ),
    ("geom-bleed-boxes", &[]),
    (
        "lines-hairline",
        &["page 1: 3 lines thinner than 0.25 pt, one of width 0"],
    ),
    (
        "img-low-resolution",
        &["page 1: image lowres.png prints at 16 ppi, below 150 ppi"],
    ),
    (
        "img-gray",
        &["page 1: one-bit image bw.png prints at 190 ppi, below 550 ppi"],
    ),
];

/// A PNG of `w` by `h` pixels of `depth` bits, colour type `ty` (0
/// gray, 2 RGB), with rows `rows` (filter bytes added here).
fn png(w: u32, h: u32, depth: u8, ty: u8, rows: &[Vec<u8>]) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([depth, ty, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    let mut raw = Vec::new();
    for r in rows {
        raw.push(0);
        raw.extend_from_slice(r);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw).unwrap();
    chunk(b"IDAT", &z.finish().unwrap());
    chunk(b"IEND", &[]);
    out
}

/// The pictures of the cases checked, as `tools/preflight/run.py` makes
/// them: their sizes and kinds (the content does not matter here).
fn pictures(dir: &Path) {
    let gradient = |w: u32, h: u32, channels: usize| -> Vec<Vec<u8>> {
        (0..h)
            .map(|y| {
                (0..w as usize * channels)
                    .map(|x| ((x as u32 * 7 + y * 3) % 256) as u8)
                    .collect()
            })
            .collect()
    };
    std::fs::write(
        dir.join("lowres.png"),
        png(50, 30, 8, 2, &gradient(50, 30, 3)),
    )
    .unwrap();
    std::fs::write(
        dir.join("gray.png"),
        png(300, 200, 8, 0, &gradient(300, 200, 1)),
    )
    .unwrap();
    // One bit per pixel: 300 pixels in 38 bytes a row.
    let bits: Vec<Vec<u8>> = (0..200u32)
        .map(|y| {
            (0..38u32)
                .map(|x| if (x + y / 8) % 2 == 0 { 0xf0 } else { 0x0f })
                .collect()
        })
        .collect();
    std::fs::write(dir.join("bw.png"), png(300, 200, 1, 0, &bits)).unwrap();
}

fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/preflight/cases")
}

/// The print warnings of `case` built as a PDF/X-4 in `dir`.
fn warnings(dir: &Path, case: &str) -> Vec<String> {
    std::fs::copy(
        cases_dir().join(format!("{case}.tex")),
        dir.join(format!("{case}.tex")),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--color=never",
            "--output-format=pdf-x4",
            &format!("{case}.tex"),
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(dir)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{case}: {text}");
    text.lines()
        .filter_map(|l| l.strip_prefix("warning (print): "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn print_checks_on_the_preflight_cases() {
    let dir = std::env::temp_dir().join(format!("retex-preflight-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    pictures(&dir);
    let mut wrong = Vec::new();
    for (case, expected) in EXPECTED {
        let got = warnings(&dir, case);
        let matches = got.len() == expected.len()
            && expected
                .iter()
                .all(|e| got.iter().any(|g| g.starts_with(e)));
        if !matches {
            wrong.push(format!("{case}: expected {expected:?}, got {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every case of `EXPECTED` is one of the cases with results.
#[test]
fn the_cases_have_results() {
    let results = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/preflight/results");
    for (case, _) in EXPECTED {
        assert!(cases_dir().join(format!("{case}.tex")).is_file(), "{case}");
        assert!(results.join(format!("{case}.json")).is_file(), "{case}");
    }
}
