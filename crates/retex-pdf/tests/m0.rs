//! Reproduces `tests/gate/m0.pdf` (lualatex's "Hello World" in the article
//! class) from hard-coded glyph positions and compares
//!
//! 1. the uncompressed file with lualatex's uncompressed output
//!    (`tests/data/m0-uncompressed.pdf`, made with `\pdfvariable
//!    compresslevel=0`, `objcompresslevel=0`, `SOURCE_DATE_EPOCH=0`,
//!    `TZ=UTC`), object by object, ignoring only the font program bytes,
//!    the xref offsets and the `/ID`;
//! 2. the 300 dpi rasters of the compressed file and `tests/gate/m0.pdf`,
//!    pixel by pixel.
//!
//! The font program is the whole `CFF ` table of `lmroman10-regular.otf`
//! (lualatex embeds a subset). The tests are skipped when the font or
//! `pdftoppm` is not installed.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use retex_pdf::{
    Document, FontDescriptor, FontKind, FontProgram, FontSpec, GlyphInfo, InfoOptions, Options,
    WriterOptions,
};

/// The glyphs of the page as lualatex ships them out: TeX font 15
/// (lmroman10-regular at 10pt), CID, x and y in sp from the lower-left
/// corner. Obtained with a `pre_shipout_filter` walking the page box
/// through LuaTeX's node API.
const GLYPHS: &[(u16, i32, i32)] = &[
    (0x3e, 9782558, 46515936),  // H
    (0x32, 10274078, 46515936), // e
    (0x48, 10565058, 46515936), // l
    (0x48, 10747248, 46515936), // l
    (0x51, 10929438, 46515936), // o
    (0x71, 11475353, 46515936), // W
    (0x51, 12094668, 46515936), // o
    (0x60, 12422348, 46515936), // r
    (0x48, 12679249, 46515936), // l
    (0x2f, 12861439, 46515936), // d
    (0x52, 19940638, 9160416),  // 1 (page number)
];

/// A4 in sp (`\pagewidth`, `\pageheight` of the article class).
const PAGE: (i32, i32) = (39158276, 55380990);

fn font_spec() -> FontSpec {
    let data: &[(u16, i32, &str)] = &[
        (0x2f, 556, "d"),
        (0x32, 444, "e"),
        (0x3e, 750, "H"),
        (0x48, 278, "l"),
        (0x51, 500, "o"),
        (0x52, 500, "1"),
        (0x60, 392, "r"),
        (0x71, 1028, "W"),
    ];
    let glyphs: HashMap<u16, GlyphInfo> = data
        .iter()
        .map(|&(cid, width, u)| {
            (
                cid,
                GlyphInfo {
                    width10: width * 10,
                    advance: width,
                    unicode: u.into(),
                },
            )
        })
        .collect();
    FontSpec {
        kind: FontKind::CidCff,
        ps_name: "LMRoman10-Regular".into(),
        descriptor: FontDescriptor {
            flags: 4,
            bbox: [-430, -290, 1417, 1127],
            italic_angle: 0,
            ascent: 1127,
            descent: -290,
            cap_height: 683,
            x_height: 431,
            stem_v: 93,
        },
        glyphs,
        units_per_em: 1000,
        position_by_widths: false,
        vertical: false,
    }
}

fn cff() -> Option<Vec<u8>> {
    let path = common::kpsewhich("lmroman10-regular.otf")?;
    let otf = std::fs::read(path).ok()?;
    common::sfnt_table(&otf, b"CFF ").map(<[u8]>::to_vec)
}

fn build(writer: WriterOptions, cff: &[u8]) -> Vec<u8> {
    let info = InfoOptions {
        date: "D:19700101000000Z".into(),
        file_name: "m0.pdf".into(),
        ..Default::default()
    };
    let opts = Options {
        writer,
        info,
        ..Default::default()
    };
    let mut doc = Document::new(Vec::new(), opts).unwrap();
    let font = doc.add_font(font_spec());
    doc.define_font(15, font, 655360).unwrap();
    doc.begin_page(PAGE.0, PAGE.1).unwrap();
    for &(cid, x, y) in GLYPHS {
        doc.glyph(15, cid, x, y).unwrap();
    }
    doc.end_page().unwrap();
    doc.finish(|_, _, _| {
        Ok(FontProgram {
            tag: Some("NGANVV".into()),
            data: cff.to_vec(),
        })
    })
    .unwrap()
}

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

#[test]
fn uncompressed_matches_lualatex() {
    let Some(cff) = cff() else {
        eprintln!("lmroman10-regular.otf not found: skipped");
        return;
    };
    let ours = build(
        WriterOptions {
            compress_level: 0,
            obj_compress_level: 0,
            ..Default::default()
        },
        &cff,
    );
    let theirs = std::fs::read(data_dir().join("m0-uncompressed.pdf")).unwrap();
    let (a, b) = (common::normalize(&ours), common::normalize(&theirs));
    if a != b {
        for (i, (x, y)) in a.lines().zip(b.lines()).enumerate() {
            if x != y {
                panic!("line {}: ours\n{x}\nlualatex\n{y}", i + 1);
            }
        }
        panic!("different lengths:\n{a}\n----\n{b}");
    }
}

#[test]
fn raster_matches_m0() {
    let Some(cff) = cff() else {
        eprintln!("lmroman10-regular.otf not found: skipped");
        return;
    };
    let ours = build(WriterOptions::default(), &cff);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("m0");
    std::fs::create_dir_all(&dir).unwrap();
    let ours_pdf = dir.join("ours.pdf");
    std::fs::write(&ours_pdf, &ours).unwrap();
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/gate/m0.pdf");
    let (Some(a), Some(b)) = (
        common::render(&ours_pdf, &dir.join("ours")),
        common::render(&reference, &dir.join("ref")),
    ) else {
        eprintln!("pdftoppm not available: skipped");
        return;
    };
    let (a, b) = (common::read_png(&a), common::read_png(&b));
    let diff = common::differing_pixels(&a, &b).expect("raster sizes differ");
    eprintln!("m0: {}x{} pixels, {diff} differ", a.width, a.height);
    assert_eq!(diff, 0, "{diff} differing pixels");
}

#[test]
fn compressed_layout_matches_m0() {
    let Some(cff) = cff() else {
        eprintln!("lmroman10-regular.otf not found: skipped");
        return;
    };
    // Same object numbering as tests/gate/m0.pdf: 15 objects, object stream 6,
    // Info 14 written directly, xref stream 15. The order in the file may
    // differ: page content streams are compressed on a worker thread and
    // written later.
    let ours = build(WriterOptions::default(), &cff);
    let s = String::from_utf8_lossy(&ours);
    let objs: Vec<&str> = s
        .match_indices(" 0 obj\n")
        .map(|(i, _)| s[..i].rsplit('\n').next().unwrap_or(""))
        .collect();
    let mut objs = objs;
    objs.sort_by_key(|o| o.parse::<u32>().unwrap_or(0));
    assert_eq!(objs, ["3", "6", "9", "10", "11", "14", "15"]);
    assert!(s.contains("<< /Type /ObjStm /N 8 /First 47 /Filter /FlateDecode /Length "));
    assert!(s.contains(
        "<< /Type /XRef /Index [ 0 16 ] /Size 16 /W [ 1 2 1 ] /Root 13 0 R /Info 14 0 R /ID [ <"
    ));
}
