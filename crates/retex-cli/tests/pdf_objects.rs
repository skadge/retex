//! PDF objects compared with LuaTeX 1.22, object by object.
//!
//! For each fixture `tests/data/<name>.tex`, `<name>.pdf.expected` holds
//! the objects of the PDF file `TZ=UTC SOURCE_DATE_EPOCH=0 luatex -ini`
//! writes for it, normalized by [`objects`]:
//!
//! * `type1-fonts`: Type 1 fonts (subset programs: clear-text part and
//!   lengths; widths, encodings, descriptors, `ToUnicode` CMaps, and the
//!   order of their objects), with built-in and file encodings, fonts
//!   sharing a font file and an encoding, and `\pdfvariable gentounicode`;
//! * `struct-dests`: the numbering of structure destinations of links;
//! * `image-order`: images written after the first page or form using
//!   them, before its resources.

use std::path::{Path, PathBuf};
use std::process::Command;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// Subset tags (`/ABCDEF+`) replaced by `/TAG+`.
fn untag(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/'
            && b.len() > i + 7
            && b[i + 1..i + 7].iter().all(u8::is_ascii_uppercase)
            && b[i + 7] == b'+'
        {
            out.push_str("/TAG+");
            i += 8;
        } else {
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// The objects of an uncompressed PDF file, one per line (streams on the
/// lines after their dictionary), up to the cross-reference table. Font
/// files keep their clear-text part (`/Length1` bytes); other binary
/// streams are left out.
fn objects(pdf: &[u8]) -> String {
    let mut out = String::new();
    let mut pos = find(pdf, b"\n", 0).unwrap_or(0);
    while let Some(start) = find(pdf, b" 0 obj", pos) {
        let Some(end) = find(pdf, b"endobj", start) else {
            break;
        };
        let num_start = pdf[..start]
            .iter()
            .rposition(|c| !c.is_ascii_digit())
            .map_or(0, |p| p + 1);
        let num = String::from_utf8_lossy(&pdf[num_start..start]);
        let body = &pdf[start + 6..end];
        let (dict, stream) = match find(body, b"stream", 0) {
            Some(s) if !body[..s].ends_with(b"end") => {
                let data = body[s + 6..].strip_prefix(b"\n").unwrap_or(&body[s + 6..]);
                let e = find(data, b"endstream", 0).unwrap_or(data.len());
                (&body[..s], Some(&data[..e]))
            }
            _ => (body, None),
        };
        let dict = String::from_utf8_lossy(dict);
        out.push_str(&format!("{num}: {}\n", untag(dict.trim())));
        if let Some(data) = stream {
            let length1 = dict
                .split("/Length1 ")
                .nth(1)
                .and_then(|t| t.split_whitespace().next()?.parse::<usize>().ok());
            let text = match length1 {
                Some(n) => &data[..n.min(data.len())],
                None => data,
            };
            if text.is_ascii() {
                out.push_str(&untag(&String::from_utf8_lossy(text)));
            }
            out.push_str("[endstream]\n");
        }
        pos = end + 6;
    }
    out
}

/// Fixtures: name, and the files they need from the TeX installation.
const FIXTURES: &[(&str, &[&str])] = &[
    (
        "type1-fonts",
        &[
            "cmr10.pfb",
            "lmr10.pfb",
            "msbm10.pfb",
            "utmr8a.pfb",
            "glyphtounicode.tex",
        ],
    ),
    ("struct-dests", &["cmr10.pfb"]),
    (
        "image-order",
        &[
            "example-image-a.pdf",
            "example-image-b.pdf",
            "example-image-c.pdf",
        ],
    ),
];

/// The PDF file `engine -ini` writes for fixture `name`.
fn run(engine: &str, name: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("retex-pdf-objects-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tex = format!("{name}.tex");
    std::fs::copy(data(&tex), dir.join(&tex)).unwrap();
    let out = Command::new(engine)
        .args(["-ini", "-interaction=nonstopmode", &tex])
        .current_dir(&dir)
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.join(format!("{name}.pdf")))
        .unwrap_or_else(|_| panic!("no PDF:\n{}", String::from_utf8_lossy(&out.stdout)));
    let _ = std::fs::remove_dir_all(&dir);
    pdf
}

#[test]
fn pdf_objects_as_luatex() {
    let mut failures = Vec::new();
    for (name, needs) in FIXTURES {
        let found = Command::new("kpsewhich")
            .args(*needs)
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().count() == needs.len());
        if !found {
            eprintln!("{name}: files not installed, skipped");
            continue;
        }
        let pdf = run(env!("CARGO_BIN_EXE_retex"), name);
        let expected = std::fs::read_to_string(data(&format!("{name}.pdf.expected"))).unwrap();
        let got = objects(&pdf);
        if got != expected {
            let line = got
                .lines()
                .zip(expected.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            failures.push(format!(
                "{name}: PDF objects differ from line {}:\n  got:      {}\n  expected: {}",
                line + 1,
                got.lines().nth(line).unwrap_or(""),
                expected.lines().nth(line).unwrap_or("")
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Writes the `.pdf.expected` files from LuaTeX's PDF files (run with
/// `cargo test -- --ignored`; needs `luatex`).
#[test]
#[ignore]
fn regenerate_expected_pdf_objects() {
    for (name, _) in FIXTURES {
        let pdf = run("luatex", name);
        std::fs::write(data(&format!("{name}.pdf.expected")), objects(&pdf)).unwrap();
    }
}
