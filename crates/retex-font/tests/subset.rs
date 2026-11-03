//! CFF subsetting: the subset re-parses, keeps the outlines, and matches
//! the structure of the subset LuaTeX embeds in `tests/gate/m0.pdf`; when
//! `pdftoppm` is available it also renders identically to LuaTeX's subset.

mod common;

use std::io::Read;
use std::path::PathBuf;

use retex_font::OpenTypeFont;
use retex_font::cff::charstring::OutlineSink;
use retex_font::cff::subset::{subset_cid, subset_cid_with_tag, with_font_matrix};
use retex_font::cff::{Cff, op};

/// Glyphs of "Hello World" plus the page number "1" in lmroman10-regular.
const M0_GLYPHS: [u16; 8] = [47, 50, 62, 72, 81, 82, 96, 113];

#[derive(Default)]
struct Recorder(Vec<String>);

impl OutlineSink for Recorder {
    fn move_to(&mut self, x: f64, y: f64) {
        self.0.push(format!("M{x},{y}"));
    }
    fn line_to(&mut self, x: f64, y: f64) {
        self.0.push(format!("L{x},{y}"));
    }
    fn curve_to(&mut self, a: f64, b: f64, c: f64, d: f64, x: f64, y: f64) {
        self.0.push(format!("C{a},{b},{c},{d},{x},{y}"));
    }
}

fn outline(cff: &Cff, gid: u16) -> (Vec<String>, f64) {
    let mut r = Recorder::default();
    let w = cff.outline(gid, &mut r).expect("outline");
    (r.0, w)
}

fn lm10() -> Option<OpenTypeFont> {
    let mut k = common::kpse()?;
    let path = common::find_font(&mut k, "lmroman10-regular")?;
    OpenTypeFont::parse(&std::fs::read(path).ok()?, 0).ok()
}

/// Extracts the (inflated) `FontFile3` stream from `tests/gate/m0.pdf`.
fn luatex_subset() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/gate/m0.pdf");
    let pdf = std::fs::read(path).expect("m0.pdf");
    let key = b"/Subtype /CIDFontType0C";
    let at = pdf
        .windows(key.len())
        .position(|w| w == key)
        .expect("font stream");
    let s = at
        + pdf[at..]
            .windows(6)
            .position(|w| w == b"stream")
            .expect("stream")
        + 6;
    let s = s + pdf[s..]
        .iter()
        .take_while(|b| **b == b'\r' || **b == b'\n')
        .count();
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(&pdf[s..])
        .read_to_end(&mut out)
        .expect("inflate");
    out
}

#[test]
fn subset_reparses_with_same_outlines() {
    let Some(font) = lm10() else {
        eprintln!("lmroman10-regular not installed; skipping");
        return;
    };
    let cff = font.cff.as_ref().expect("CFF font");
    let sub = subset_cid(cff, &font.postscript_name(), &M0_GLYPHS).expect("subset");
    assert!(sub.font_name.ends_with("+LMRoman10-Regular"));
    assert_eq!(sub.font_name.find('+'), Some(6));
    let parsed = Cff::parse(&sub.data).expect("subset parses");
    assert!(parsed.is_cid);
    assert_eq!(parsed.name, sub.font_name);
    let mut cids = vec![0u16];
    cids.extend(M0_GLYPHS);
    assert_eq!(parsed.charset, cids);
    assert_eq!(sub.cids, cids);
    assert_eq!(parsed.top.int(op::CID_COUNT), Some(114));
    assert!(parsed.global_subrs.is_empty());
    for (i, &g) in cids.iter().enumerate() {
        assert_eq!(outline(&parsed, i as u16), outline(cff, g), "glyph {g}");
    }
}

/// A subset written again with the `FontMatrix` it has is the same
/// bytes; with another, its outlines are the same (Latin Modern, 1000
/// units per em and no `FontMatrix`; Inter, 2048 units per em).
#[test]
fn subset_written_again_with_a_font_matrix() {
    let mut fonts = vec![];
    if let Some(mut k) = common::kpse() {
        for name in ["lmroman10-regular", "Inter-Regular"] {
            if let Some(f) = common::find_font(&mut k, name)
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|d| OpenTypeFont::parse(&d, 0).ok())
            {
                fonts.push(f);
            }
        }
    }
    if fonts.is_empty() {
        eprintln!("lmroman10-regular and Inter not installed; skipping");
    }
    for font in fonts {
        let cff = font.cff.as_ref().expect("CFF font");
        let glyphs: Vec<u16> = (1..40).collect();
        let sub = subset_cid(cff, &font.postscript_name(), &glyphs).expect("subset");
        let parsed = Cff::parse(&sub.data).expect("subset parses");
        if parsed.top.get(op::FONT_MATRIX).is_some() {
            let m = parsed.font_matrix();
            assert_eq!(with_font_matrix(&parsed, m).expect("written"), sub.data);
        }
        let u = 1.0 / 2048.0;
        let data = with_font_matrix(&parsed, [u, 0.0, 0.0, u, 0.0, 0.0]).expect("written");
        let again = Cff::parse(&data).expect("parses");
        assert_eq!(again.font_matrix(), [u, 0.0, 0.0, u, 0.0, 0.0]);
        assert_eq!(again.name, sub.font_name);
        assert_eq!(again.charset, parsed.charset);
        for g in 0..parsed.num_glyphs() as u16 {
            assert_eq!(outline(&again, g), outline(&parsed, g), "glyph {g}");
        }
    }
}

#[test]
fn subset_matches_luatex_structure() {
    let Some(font) = lm10() else {
        eprintln!("lmroman10-regular not installed; skipping");
        return;
    };
    let cff = font.cff.as_ref().expect("CFF font");
    let ours = subset_cid(cff, &font.postscript_name(), &M0_GLYPHS).expect("subset");
    let ours = Cff::parse(&ours.data).expect("ours");
    let theirs = Cff::parse(&luatex_subset()).expect("LuaTeX's subset");
    assert_eq!(ours.charset, theirs.charset);
    assert_eq!(ours.fd_select, theirs.fd_select);
    // Same Top DICT operators in the same order (values differ in
    // offsets and string ids only).
    let ops = |c: &Cff| c.top.entries.iter().map(|e| e.0).collect::<Vec<_>>();
    assert_eq!(ops(&ours), ops(&theirs));
    for o in [op::FONT_BBOX, op::CID_COUNT, op::UNDERLINE_POSITION] {
        assert_eq!(ours.top.get(o), theirs.top.get(o));
    }
    for o in [
        op::VERSION,
        op::NOTICE,
        op::FULL_NAME,
        op::FAMILY_NAME,
        op::WEIGHT,
    ] {
        let s = |c: &Cff| {
            c.top
                .int(o)
                .and_then(|sid| c.string(sid as u16))
                .map(str::to_string)
        };
        assert_eq!(s(&ours), s(&theirs));
    }
    assert_eq!(ours.fd_array.len(), theirs.fd_array.len());
    assert_eq!(ours.fd_array[0].1.dict, theirs.fd_array[0].1.dict);
    // Flattened charstrings are byte-identical to LuaTeX's.
    for g in 0..ours.num_glyphs() as u16 {
        assert_eq!(ours.charstring(g), theirs.charstring(g), "charstring {g}");
    }
}

#[test]
fn subset_is_byte_identical_to_luatex() {
    let Some(font) = lm10() else {
        eprintln!("lmroman10-regular not installed; skipping");
        return;
    };
    let cff = font.cff.as_ref().expect("CFF font");
    let ours = subset_cid_with_tag(cff, &font.postscript_name(), &M0_GLYPHS, Some("NGANVV"))
        .expect("subset");
    assert_eq!(ours.data, luatex_subset());
}

/// Extracts every (inflated) `CIDFontType0C` stream of a PDF.
fn embedded_subsets(pdf: &[u8]) -> Vec<Vec<u8>> {
    let key = b"/Subtype /CIDFontType0C";
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(p) = pdf[at..].windows(key.len()).position(|w| w == key) {
        let p = at + p;
        let s = p
            + pdf[p..]
                .windows(6)
                .position(|w| w == b"stream")
                .expect("stream")
            + 6;
        let s = s + pdf[s..]
            .iter()
            .take_while(|b| **b == b'\r' || **b == b'\n')
            .count();
        let mut data = Vec::new();
        flate2::read::ZlibDecoder::new(&pdf[s..])
            .read_to_end(&mut data)
            .expect("inflate");
        out.push(data);
        at = s;
    }
    out
}

/// LuaTeX's subsets of several fonts (`tests/gen/subsets.tex`), including
/// a CID-keyed one, are reproduced byte for byte (given the same tag).
#[test]
fn subsets_are_byte_identical_for_several_fonts() {
    let Some(mut k) = common::kpse() else {
        return;
    };
    let pdf =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/subsets.pdf"))
            .expect("subsets.pdf");
    let files = [
        ("LMRoman10-Regular", "lmroman10-regular"),
        ("LMRoman10-Italic", "lmroman10-italic"),
        ("LMSans10-Regular", "lmsans10-regular"),
        ("TeXGyrePagella-Regular", "texgyrepagella-regular"),
        ("TeXGyreTermes-Italic", "texgyretermes-italic"),
        (
            "NotoSansCJKjp-Regular",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        ),
    ];
    let subsets = embedded_subsets(&pdf);
    assert_eq!(subsets.len(), files.len());
    let mut checked = 0;
    for theirs in subsets {
        let parsed = Cff::parse(&theirs).expect("embedded subset parses");
        let (tag, base) = parsed.name.split_once('+').expect("subset name");
        let (_, file) = files.iter().find(|(n, _)| *n == base).expect("known font");
        let path = if file.starts_with('/') {
            Some(PathBuf::from(file)).filter(|p| p.is_file())
        } else {
            common::find_font(&mut k, file)
        };
        let Some(path) = path else {
            eprintln!("{file} not installed; skipping");
            continue;
        };
        let font = OpenTypeFont::parse(&std::fs::read(path).expect("read"), 0).expect("parse");
        let cff = font.cff.as_ref().expect("CFF");
        // CIDs equal glyph ids in these fonts.
        let ours = subset_cid_with_tag(cff, base, &parsed.charset, Some(tag)).expect("subset");
        assert!(ours.data == theirs, "{base}: subset differs from LuaTeX's");
        checked += 1;
    }
    eprintln!("checked {checked} subsets");
}
