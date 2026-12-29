//! TeX font behaviour beyond raw metrics: ToUnicode text, the m0
//! sample, loading through [`FontLoader`] and the speed of loading.

mod common;

use std::time::Instant;

use retex_font::{FontLoader, FontRequest, OpenTypeFont, ShapedGlyph, ShapedItem, Shaper, TexFont};

fn lm10_data() -> Option<(std::path::PathBuf, Vec<u8>)> {
    let mut k = common::kpse()?;
    let path = common::find_font(&mut k, "lmroman10-regular")?;
    let data = std::fs::read(&path).ok()?;
    Some((path, data))
}

#[test]
fn tounicode_of_ligatures_matches_luatex() {
    let Some((path, data)) = lm10_data() else {
        return;
    };
    let font = OpenTypeFont::parse(&data, 0).expect("parse");
    let req = FontRequest::parse("[lmroman10-regular]:+tlig;").expect("request");
    let tex = TexFont::new(&font, &req, path, 655360).expect("tex font");
    // From LuaTeX's ToUnicode CMap (tests/data/subsets.pdf): glyph 0x7B
    // is ffi, 0x7D is fi; plain letters map to themselves.
    let text = |gid: u16| tex.tounicode(tex.code_of_glyph(gid).expect("code"));
    assert_eq!(text(0x7B), [0x66, 0x66, 0x69]);
    assert_eq!(text(0x7D), [0x66, 0x69]);
    assert_eq!(text(0x3E), [0x48]);
    // TeX's ligatures of dashes and quotes are their characters (LuaTeX:
    // "a--b---c" is extracted as "a–b—c").
    let lig = |c: u32| tex.tounicode(c);
    assert_eq!(lig(0x2013), [0x2013]);
    assert_eq!(lig(0x2014), [0x2014]);
    assert_eq!(lig(0x201C), [0x201C]);
    // Unencoded variants get the text of their base glyph.
    assert_eq!(font.glyph_name(1), Some("acute.dup"));
    assert_eq!(text(1), [0xB4]);
    // A ligature in the private use area is its letters (LuaTeX: Linux
    // Libertine's Th, U+E049, is extracted as "Th").
    let mut k = common::kpse().expect("kpse");
    if let Some(path) = common::find_font(&mut k, "LinLibertine_R") {
        let data = std::fs::read(&path).unwrap();
        let font = OpenTypeFont::parse(&data, 0).expect("parse");
        let req = FontRequest::parse("[LinLibertine_R]:+liga;").expect("request");
        let tex = TexFont::new(&font, &req, path, 655360).expect("tex font");
        assert_eq!(tex.tounicode(0xE049), [0x54, 0x68]);
    }
    // Variants encoded in the private use area get the text of their base
    // glyph (LuaTeX: Erewhon's small capitals, E.sc at U+F765, extract as
    // capitals).
    if let Some(path) = common::find_font(&mut k, "Erewhon-Regular") {
        let data = std::fs::read(&path).unwrap();
        let font = OpenTypeFont::parse(&data, 0).expect("parse");
        let req = FontRequest::parse("[Erewhon-Regular]:+smcp;").expect("request");
        let tex = TexFont::new(&font, &req, path, 655360).expect("tex font");
        assert_eq!(tex.tounicode(0xF765), [0x45]);
    }
    // The names of Adobe's expert fonts: CMU's old-style digits, encoded
    // at U+F730 and on, are the digits (#119), and Overlock's small
    // capitals the lower-case letters.
    for (name, code, text) in [
        ("cmunorm", 0xF730, 0x30),
        ("cmunorm", 0xF739, 0x39),
        ("Overlock-Regular-OTF", 0xF6F9, 0x142),
        ("Overlock-Regular-OTF", 0xF721, 0x21),
    ] {
        if let Some(path) = common::find_font(&mut k, name) {
            let data = std::fs::read(&path).unwrap();
            let font = OpenTypeFont::parse(&data, 0).expect("parse");
            let req = FontRequest::parse(&format!("[{name}]:+onum;")).expect("request");
            let tex = TexFont::new(&font, &req, path, 655360).expect("tex font");
            assert_eq!(tex.tounicode(code), [text], "{name} U+{code:04X}");
        }
    }
    // Glyphs whose names say nothing get the text of those they replace:
    // in Harano Aji, a CID font, the full-width `!` and the glyph that
    // the same glyph replaces as U+30F0.
    if let Some(path) = common::find_font(&mut k, "HaranoAjiMincho-Regular") {
        let data = std::fs::read(&path).unwrap();
        let font = OpenTypeFont::parse(&data, 0).expect("parse");
        let req = FontRequest::parse("[HaranoAjiMincho-Regular]:+vert;").expect("request");
        let tex = TexFont::new(&font, &req, path, 655360).expect("tex font");
        for (glyph, text) in [(232, 0xFF01), (391, 0x30F0)] {
            let code = tex.code_of_glyph(glyph).expect("code");
            assert_eq!(tex.tounicode(code), [text], "glyph {glyph}");
        }
    }
}

/// `tests/gate/m0.tex`: LaTeX typesets "Hello World" in
/// `"[lmroman10-regular]:+tlig;" at 10pt`; LuaTeX's `\showbox` gives
/// H e l l o, glue, W, `\kern-0.83 (font)`, o r l d.
#[test]
fn m0_hello_world() {
    let Some(mut k) = common::kpse() else { return };
    if common::find_font(&mut k, "lmroman10-regular").is_none() {
        return;
    }
    let mut loader = FontLoader::new(retex_kpath::shared(k));
    let f = loader
        .load("[lmroman10-regular]:+tlig;", 655360)
        .expect("load");
    assert_eq!(f.tex.name, "[lmroman10-regular]:+tlig;");
    assert_eq!(
        f.tex.params,
        [0, 218235, 109117, 72745, 282460, 655360, 72745, 447611]
    );
    let glyph = |c: u32, cluster: usize| {
        ShapedItem::Glyph(ShapedGlyph {
            code: c,
            glyph: f.tex.char(c).map(|m| m.glyph),
            components: Vec::new(),
            parts: Vec::new(),
            x_offset: 0,
            y_offset: 0,
            cluster,
            injection: None,
            unsafe_to_break: false,
        })
    };
    let hello: Vec<u32> = "Hello".chars().map(u32::from).collect();
    let world: Vec<u32> = "World".chars().map(u32::from).collect();
    assert_eq!(
        f.shaper.shape(&f.file, &f.tex, &hello),
        hello
            .iter()
            .enumerate()
            .map(|(i, &c)| glyph(c, i))
            .collect::<Vec<_>>()
    );
    let mut expect = vec![glyph(0x57, 0), ShapedItem::Kern(-54395)];
    expect.extend(
        "orld"
            .chars()
            .enumerate()
            .map(|(i, c)| glyph(u32::from(c), i + 1)),
    );
    assert_eq!(f.shaper.shape(&f.file, &f.tex, &world), expect);
    // Box dimensions from \showbox: (6.94+0.22)x52.54 with a 3.33pt space.
    let mut width = f.tex.params[1];
    let (mut height, mut depth) = (0, 0);
    for w in [&hello, &world] {
        for it in f.shaper.shape(&f.file, &f.tex, w) {
            match it {
                ShapedItem::Glyph(g) => {
                    let m = f.tex.char(g.code).expect("char");
                    width += m.width;
                    height = height.max(m.height);
                    depth = depth.max(m.depth);
                }
                ShapedItem::Kern(k) => width += k,
            }
        }
    }
    let pt = |sp: i32| retex_arith::Scaled(sp).to_string();
    assert_eq!(
        (pt(height), pt(depth), pt(width)),
        ("6.94".into(), "0.22".into(), "52.54".into())
    );
    // Equivalent requests share the font.
    let g = loader
        .load("lmroman10-regular:+tlig", 655360)
        .expect("load");
    assert!(std::sync::Arc::ptr_eq(&f, &g));
}

/// `name:` requests pick the optical size and style like luaotfload
/// (observed with luatex; see the module docs of `names`).
#[test]
fn name_lookup() {
    let Some(mut k) = common::kpse() else { return };
    if common::find_font(&mut k, "lmroman12-regular").is_none() {
        return;
    }
    let mut loader = FontLoader::new(retex_kpath::shared(k));
    let file = |l: &mut FontLoader, r: &str, size: i32| {
        let p = l.load(r, size).expect(r).tex.path.clone();
        p.file_stem().expect("stem").to_string_lossy().into_owned()
    };
    let pt = |x: f64| (x * 65536.0) as i32;
    for (size, expect) in [
        (12.0, "lmroman12-regular"),
        (5.0, "lmroman5-regular"),
        (5.5, "lmroman5-regular"),
        (6.5, "lmroman6-regular"),
        (7.5, "lmroman7-regular"),
        (8.5, "lmroman8-regular"),
        (9.5, "lmroman9-regular"),
        (10.5, "lmroman10-regular"),
        (11.0, "lmroman10-regular"),
        (13.0, "lmroman12-regular"),
        (14.5, "lmroman17-regular"),
        (20.0, "lmroman17-regular"),
        (4.0, "lmroman5-regular"),
        (10.0, "lmroman10-regular"),
        (11.01, "lmroman10-regular"),
        (8.0, "lmroman8-regular"),
        (9.0, "lmroman9-regular"),
        (6.0, "lmroman6-regular"),
        (11.04, "lmroman10-regular"),
        (11.05, "lmroman12-regular"),
        (9.54, "lmroman10-regular"),
        (5.51, "lmroman5-regular"),
        (5.55, "lmroman6-regular"),
        (24.5, "lmroman17-regular"),
        (2.9, "lmroman5-regular"),
    ] {
        let got = file(&mut loader, "name:Latin Modern Roman:+tlig;", pt(size));
        assert_eq!(got, expect, "Latin Modern Roman at {size}pt");
    }
    assert_eq!(
        file(&mut loader, "name:Latin Modern Roman:+tlig;", -2000),
        "lmroman10-regular"
    );
    for (req, expect) in [
        ("name:Latin Modern Roman/I:+tlig;", "lmroman12-italic"),
        ("name:Latin Modern Roman/B:+tlig;", "lmroman12-bold"),
        ("name:Latin Modern Roman/BI:+tlig;", "lmroman10-bolditalic"),
        ("name:TeX Gyre Termes/BI:+tlig;", "texgyretermes-bolditalic"),
        ("name:texgyretermes:+tlig;", "texgyretermes-regular"),
        (
            "name:Latin Modern Roman Slanted:+tlig;",
            "lmromanslant12-regular",
        ),
        ("name:latinmodernroman:+tlig;", "lmroman12-regular"),
        ("Latin Modern Roman:+tlig;", "lmroman12-regular"),
        ("TeX Gyre Pagella:+tlig;", "texgyrepagella-regular"),
    ] {
        assert_eq!(file(&mut loader, req, pt(12.0)), expect, "{req}");
    }
    assert_eq!(
        file(&mut loader, "name:LMRoman12-Regular:+tlig;", pt(10.0)),
        "lmroman12-regular"
    );
}

/// Parsing lmroman10-regular and building its TeX font and shaper must
/// take well under a millisecond (release builds; debug builds get a
/// generous bound).
#[test]
fn loading_is_fast() {
    let Some((path, data)) = lm10_data() else {
        return;
    };
    let req = FontRequest::parse("[lmroman10-regular]:+tlig;").expect("request");
    let runs = 20;
    let start = Instant::now();
    for _ in 0..runs {
        let font = OpenTypeFont::parse(&data, 0).expect("parse");
        let tex = TexFont::new(&font, &req, path.clone(), 655360).expect("tex");
        let shaper = Shaper::new(&font, &req);
        std::hint::black_box((tex, shaper));
    }
    let per = start.elapsed() / runs;
    eprintln!("parse + TeX font: {per:?}");
    let limit = if cfg!(debug_assertions) { 20 } else { 1 };
    assert!(per.as_millis() < limit, "loading took {per:?}");
}

#[test]
fn monospaced_fonts_have_rigid_spaces() {
    // \fontdimen2, 3, 4 and 7 at 10pt, from LuaTeX: monospaced fonts get
    // no stretch, shrink or extra space.
    let Some(mut k) = common::kpse() else {
        return;
    };
    for (name, expected) in [
        ("lmmono10-regular", [344064, 0, 0, 0]),
        ("lmmonoprop10-regular", [229376, 114688, 76459, 76459]),
    ] {
        let Some(path) = common::find_font(&mut k, name) else {
            return;
        };
        let data = std::fs::read(&path).expect("read");
        let font = OpenTypeFont::parse(&data, 0).expect("parse");
        let req = FontRequest::parse(&format!("[{name}]:")).expect("request");
        let tex = TexFont::new(&font, &req, path, 655360).expect("tex font");
        let p = &tex.params;
        assert_eq!([p[1], p[2], p[3], p[6]], expected, "{name}");
    }
}

#[test]
fn name_lookup_follows_directory_precedence() {
    // A font in several directories is taken from the first (the TeX tree
    // before the system fonts, as luaotfload), not the first in path order.
    let Some((path, data)) = lm10_data() else {
        return;
    };
    let root = std::env::temp_dir().join(format!("retex-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (first, second) = (root.join("b"), root.join("a"));
    for d in [&first, &second] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join(path.file_name().unwrap()), &data).unwrap();
    }
    let db = retex_font::names::NameDatabase::scan(&[first.clone(), second]);
    let found = db
        .lookup("Latin Modern Roman", retex_font::Style::Regular, 10 * 65536)
        .expect("found");
    assert!(found.path.starts_with(&first), "{}", found.path.display());
    let _ = std::fs::remove_dir_all(&root);
}

/// A collection (`ttcf`) of the fonts `members`: their table directories,
/// one after the other, with table offsets made relative to the file.
fn collection(members: &[Vec<u8>]) -> Vec<u8> {
    let header = 12 + 4 * members.len();
    let mut out = b"ttcf\0\x01\0\0".to_vec();
    out.extend_from_slice(&(members.len() as u32).to_be_bytes());
    let mut base = header;
    for m in members {
        out.extend_from_slice(&(base as u32).to_be_bytes());
        base += m.len().next_multiple_of(4);
    }
    for m in members {
        let start = out.len() as u32;
        let mut m = m.clone();
        let tables = u16::from_be_bytes([m[4], m[5]]) as usize;
        for t in 0..tables {
            let at = 12 + 16 * t + 8;
            let off = u32::from_be_bytes(m[at..at + 4].try_into().unwrap());
            m[at..at + 4].copy_from_slice(&(off + start).to_be_bytes());
        }
        out.extend_from_slice(&m);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// Every font of a collection is indexed with its number, found by name
/// (`Noto Serif CJK SC` is font 2 of `NotoSerifCJK-Regular.ttc` for
/// luaotfload) and by a subfont selector, a number or a PostScript name,
/// and loaded on its own.
#[test]
fn fonts_of_a_collection() {
    let Some(mut k) = common::kpse() else { return };
    let (Some(regular), Some(bold)) = (
        common::find_font(&mut k, "lmroman10-regular"),
        common::find_font(&mut k, "lmroman10-bold"),
    ) else {
        return;
    };
    let root = std::env::temp_dir().join(format!("retex-ttc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("fonts")).unwrap();
    let ttc = root.join("fonts/lm.ttc");
    let data = collection(&[
        std::fs::read(regular).unwrap(),
        std::fs::read(bold).unwrap(),
    ]);
    std::fs::write(&ttc, data).unwrap();
    // The database, also through its cache file.
    let dirs = [root.join("fonts")];
    let db = retex_font::names::NameDatabase::scan_cached(&dirs, Some(&root));
    let members: Vec<(u32, &str)> = db
        .entries
        .iter()
        .map(|e| (e.index, e.psname.as_str()))
        .collect();
    assert_eq!(members, [(0, "lmroman10regular"), (1, "lmroman10bold")]);
    let cached = retex_font::names::NameDatabase::scan_cached(&dirs, Some(&root));
    assert_eq!(cached.entries, db.entries);
    let found = |name: &str, style| db.lookup(name, style, 0).map(|e| (e.path.clone(), e.index));
    use retex_font::Style;
    assert_eq!(
        found("LMRoman10-Bold", Style::Regular),
        Some((ttc.clone(), 1))
    );
    assert_eq!(
        found("Latin Modern Roman", Style::Bold),
        Some((ttc.clone(), 1))
    );
    assert_eq!(
        found("Latin Modern Roman", Style::Regular),
        Some((ttc.clone(), 0))
    );
    // Only the first font for the readers of one font per file.
    assert_eq!(db.family_files("Latin Modern Roman"), [ttc.as_path()]);
    // Subfont selectors (observed with luatex on NotoSerifCJK-Regular.ttc:
    // `(1)`, `(NotoSerifCJKkr-Regular)` and `(Noto Serif CJK KR Regular)`
    // are font 1; a full name, `(Noto Serif CJK KR)`, is font 0).
    use retex_font::names::subfont_index;
    assert_eq!(subfont_index(&ttc, "1"), 1);
    assert_eq!(subfont_index(&ttc, "LMRoman10-Bold"), 1);
    assert_eq!(subfont_index(&ttc, "lm roman 10 bold"), 1);
    assert_eq!(subfont_index(&ttc, "LM Roman 10"), 0);
    // Loading: each member on its own.
    let mut loader = FontLoader::new(retex_kpath::shared(k));
    let path = ttc.display();
    let first = loader.load(&format!("[{path}]"), 655360).expect("load");
    let second = loader.load(&format!("[{path}](1)"), 655360).expect("load");
    let named = loader
        .load(&format!("[{path}](LMRoman10-Bold)"), 655360)
        .expect("load");
    assert_eq!(
        (first.index(), first.tex.psname.as_str()),
        (0, "LMRoman10-Regular")
    );
    assert_eq!(
        (second.index(), second.tex.psname.as_str()),
        (1, "LMRoman10-Bold")
    );
    assert_eq!(named.index(), 1);
    assert!(!std::sync::Arc::ptr_eq(&first.file, &second.file));
    assert!(std::sync::Arc::ptr_eq(&second.file, &named.file));
    assert!(loader.load(&format!("[{path}](2)"), 655360).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

/// A colour glyph (`COLR`) in mode=harf has the box of its layers, its
/// base glyph being empty; in node mode, the base glyph's (values from
/// LuaTeX 1.22 with Twemoji Mozilla at 10pt: U+1F600 is 8.75pt high and
/// 1.25pt deep, U+1F389 8.59375pt and 1.32813pt).
#[test]
fn colour_glyphs_have_the_box_of_their_layers() {
    let Some(mut k) = common::kpse() else { return };
    let Some(path) = common::find_font(&mut k, "TwemojiMozilla.ttf") else {
        return;
    };
    let data = std::fs::read(&path).expect("read");
    let font = OpenTypeFont::parse(&data, 0).expect("parse");
    let pt = |x: f64| (x * 65536.0).round() as i32;
    let harf = FontRequest::parse("[TwemojiMozilla.ttf]:mode=harf;").expect("request");
    let tex = TexFont::new(&font, &harf, path.clone(), 655360).expect("tex font");
    let m = tex.char(0x1F600).expect("U+1F600");
    assert_eq!((m.height, m.depth), (pt(8.75), pt(1.25)));
    let m = tex.char(0x1F389).expect("U+1F389");
    assert_eq!((m.height, m.depth), (pt(8.59375), 87040));
    let node = FontRequest::parse("[TwemojiMozilla.ttf]:mode=node;").expect("request");
    let tex = TexFont::new(&font, &node, path, 655360).expect("tex font");
    let m = tex.char(0x1F600).expect("U+1F600");
    assert_eq!((m.height, m.depth), (0, 0));
}
