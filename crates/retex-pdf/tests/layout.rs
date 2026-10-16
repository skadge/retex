//! Byte-for-byte comparison with lualatex on a document without fonts:
//! 23 pages (a two-level page tree), each with rules (filled and stroked),
//! and origin, page and direct literals.
//!
//! The references were made by `lualatex` with `compresslevel=0` and
//! `objcompresslevel` 0 (`tree-xref.pdf`) or 2 (`tree-objstm.pdf`),
//! `SOURCE_DATE_EPOCH=0` and `TZ=UTC`, from
//!
//! ```tex
//! \hoffset=-1in \voffset=-1in \pagewidth=600pt \pageheight=800pt
//! % for i = 1..23, with x, y, w, h, d as in `build` below:
//! \shipout\hbox{\vrule height 400pt width 0pt depth 0pt\kern x sp\lower y sp
//!   \hbox{\vrule width w sp height h sp depth d sp\pdfextension literal{i g}%
//!   \pdfextension literal page{0 G}\kern 1pt\pdfextension literal direct{0 g}%
//!   \vrule width 1pt height 2pt depth 0pt}}
//! ```
//!
//! `tree105-objstm.pdf` is the same with 105 pages and
//! `h = 2222 * (124 - i) + 7` (instead of `22222 * (24 - i) + 7`).
//!
//! Only the `/ID` differs (its derivation is not known).

mod common;

use std::path::Path;

use retex_pdf::{Document, InfoOptions, LiteralMode, Options, PdfDate, WriterOptions};

const PT: i32 = 65536;

fn build(obj_compress_level: u32, pages: i32, (hmul, hbase): (i32, i32)) -> Vec<u8> {
    let info = InfoOptions {
        date: PdfDate { unix: 0, offset: 0 },
        ..Default::default()
    };
    let writer = WriterOptions {
        compress_level: 0,
        obj_compress_level,
        ..Default::default()
    };
    let mut doc = Document::new(
        Vec::new(),
        Options {
            writer,
            info,
            ..Default::default()
        },
    )
    .unwrap();
    for i in 1..=pages {
        let x = 100000 * i + 12345;
        let y = 70000 * i + 54321;
        let w = 33333 * i + 1;
        let h = hmul * (hbase - i) + 7;
        let d = 1111 * i;
        let base = 400 * PT - y;
        doc.begin_page(600 * PT, 800 * PT).unwrap();
        doc.rule(x, base - d, w, h + d).unwrap();
        doc.literal(
            LiteralMode::Origin,
            x + w,
            base,
            format!("{i} g").as_bytes(),
        )
        .unwrap();
        doc.literal(LiteralMode::Page, x + w, base, b"0 G").unwrap();
        doc.literal(LiteralMode::Direct, x + w + PT, base, b"0 g")
            .unwrap();
        doc.rule(x + w + PT, base, PT, 2 * PT).unwrap();
        doc.end_page().unwrap();
    }
    doc.finish(|_, _, _| Err("no fonts expected".into()))
        .unwrap()
}

fn strip_id(pdf: &[u8]) -> String {
    let s = String::from_utf8_lossy(pdf);
    match (s.find(" /ID [ <"), s.find("> ] ")) {
        (Some(a), Some(b)) if b > a => format!("{}{}", &s[..a], &s[b + 3..]),
        _ => s.into_owned(),
    }
}

fn compare(ours: &[u8], reference: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(reference);
    let theirs = std::fs::read(path).unwrap();
    let (a, b) = (strip_id(ours), strip_id(&theirs));
    if a != b {
        let n = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
        let lo = n.saturating_sub(200);
        panic!(
            "first difference at byte {n}\n--- ours\n{}\n--- lualatex\n{}",
            &a[lo..(n + 200).min(a.len())],
            &b[lo..(n + 200).min(b.len())]
        );
    }
}

#[test]
fn xref_table_file_is_identical() {
    compare(&build(0, 23, (22222, 24)), "tree-xref.pdf");
}

#[test]
fn object_stream_file_is_identical() {
    compare(&build(2, 23, (22222, 24)), "tree-objstm.pdf");
}

/// 105 pages: full object streams (written without a final newline) and a
/// three-level page tree.
#[test]
fn full_object_streams_and_deep_page_tree() {
    compare(&build(2, 105, (2222, 124)), "tree105-objstm.pdf");
}
