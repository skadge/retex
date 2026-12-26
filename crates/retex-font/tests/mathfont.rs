//! Font parameters beyond `\fontdimen7` and math constants, compared with
//! values that lualatex (luaotfload 3.29) reports for the same requests in
//! `font.getfont(id).parameters`, `font.getfont(id).MathConstants` and
//! `\fontdimen n`. Skipped when a font is not installed.

mod common;

use retex_font::texfont::MathValue;
use retex_font::{FontRequest, OpenTypeFont, TexFont};

fn load(file: &str, features: &str, size: i32) -> Option<TexFont> {
    let mut k = common::kpse()?;
    let Some(path) = common::find_font(&mut k, file) else {
        eprintln!("{file} not installed; skipping");
        return None;
    };
    let data = std::fs::read(&path).expect("read font");
    let font = OpenTypeFont::parse(&data, 0).expect("parse font");
    let req = FontRequest::parse(&format!("[{file}]:{features}")).expect("request");
    Some(TexFont::new(&font, &req, path, size).expect("tex font"))
}

#[test]
fn cap_height_is_fontdimen8() {
    for (file, size, cap) in [
        ("LinLibertine_R.otf", 589824, 388104),         // 388104.192
        ("LinLibertine_RI.otf", 589824, 380436),        // 380436.48
        ("lmroman10-regular.otf", 655360, 447611),      // 447610.88
        ("LibertinusMath-Regular.otf", 655360, 431227), // 431226.88
    ] {
        let Some(f) = load(file, "mode=node;+tlig;", size) else {
            continue;
        };
        assert_eq!(f.params.len(), 8, "{file}");
        assert_eq!(f.param(8), Some(cap), "{file}");
        assert!(f.math.is_none(), "{file}");
    }
}

#[test]
fn libertinus_math_constants() {
    let base = "mode=base;script=math;language=dflt;";
    let Some(f) = load("LibertinusMath-Regular.otf", base, 655360) else {
        return;
    };
    let m = f.math.as_ref().expect("math constants");
    assert_eq!(m.len(), 60);
    for (name, v) in [
        ("AxisHeight", MathValue::Scaled(170393.6)),
        ("ScriptPercentScaleDown", MathValue::Percent(80)),
        ("ScriptScriptPercentScaleDown", MathValue::Percent(60)),
        ("RadicalDegreeBottomRaisePercent", MathValue::Percent(50)),
        ("DelimitedSubFormulaMinHeight", MathValue::Scaled(983040.0)),
        (
            "FractionNumeratorDisplayStyleGapMin",
            MathValue::Scaled(129761.28),
        ),
        ("RadicalKernAfterDegree", MathValue::Scaled(-249036.8)),
        ("MinConnectorOverlap", MathValue::Scaled(65536.0)),
        ("SpaceBeforeScript", MathValue::Scaled(28180.48)),
        ("FractionDelimiterSize", MathValue::Scaled(661913.6)),
        (
            "FractionDelimiterDisplayStyleSize",
            MathValue::Scaled(1572864.0),
        ),
    ] {
        match (f.math_constant(name), v) {
            (Some(MathValue::Scaled(a)), MathValue::Scaled(b)) => {
                assert!((a - b).abs() < 1e-6, "{name}: {a} vs {b}")
            }
            (got, want) => assert_eq!(got, Some(want), "{name}"),
        }
    }
    // Without script=math there are no constants.
    let g = load("LibertinusMath-Regular.otf", "mode=base;", 655360).unwrap();
    assert!(g.math.is_none());
    assert_eq!(g.params.len(), 8);
}

#[test]
fn mathfontdimen_layouts() {
    let base = "mode=base;script=math;language=dflt;mathfontdimen=xetex;";
    // \fontdimen values (sp) from lualatex at 10pt.
    let Some(x) = load("LibertinusMath-Regular.otf", base, 655360) else {
        return;
    };
    assert_eq!(x.params.len(), 65);
    assert_eq!(x.param(9), Some(0));
    assert_eq!(x.param(10), Some(80));
    assert_eq!(x.param(11), Some(60));
    assert_eq!(x.param(12), Some(983040));
    assert_eq!(x.param(15), Some(170394)); // 170393.6
    assert_eq!(x.param(47), Some(129761)); // 129761.28
    assert_eq!(x.param(64), Some(-249037)); // -249036.8
    assert_eq!(x.param(65), Some(50));
    let t2 = load(
        "LibertinusMath-Regular.otf",
        &format!("{base}mathfontdimen=tex2;"),
        655360,
    )
    .unwrap();
    assert_eq!(
        &t2.params[7..],
        &[
            380109, 314573, 308019, 458752, 314573, 245760, 245760, 203162, 137626, 137626, 150733,
            29491, 1572864, 661914, 170394
        ]
    );
    let t3 = load(
        "LibertinusMath-Regular.otf",
        &format!("{base}mathfontdimen=tex3;"),
        655360,
    )
    .unwrap();
    assert_eq!(&t3.params[7..], &[431227, 98304, 98304, 163840, 406323, 0]);
    // Latin Modern Math, tex2 at 10pt.
    if let Some(lm) = load(
        "latinmodern-math.otf",
        "mode=base;script=math;language=dflt;mathfontdimen=xetex;mathfontdimen=tex2;",
        655360,
    ) {
        assert_eq!(
            &lm.params[7..],
            &[
                443679, 258212, 290980, 449577, 226099, 237896, 237896, 189399, 161874, 161874,
                163840, 131072, 1572864, 661914, 163840
            ]
        );
        assert!(matches!(
            lm.math_constant("MinConnectorOverlap"),
            Some(MathValue::Scaled(v)) if (v - 13107.2).abs() < 1e-6
        ));
    }
    // A scaled request: luaotfload scales with the unrounded size.
    let l = load(
        "LibertinusMath-Regular.otf",
        "mode=base;script=math;language=dflt;",
        -1200,
    )
    .unwrap();
    assert!(matches!(
        l.math_constant("AxisHeight"),
        Some(MathValue::Scaled(v)) if (v - 204472.32).abs() < 1e-6
    ));
}

/// A character whose glyph `+ssty=0` replaces keeps the size variants of
/// its original glyph when the substitute has none, and takes the accent
/// and kerns of the substitute. Values from `font.getfont(id).characters`
/// in lualatex at 10pt (issue 81: `\left(` at a size also used for
/// scripts did not grow).
#[test]
fn ssty_substitutes_keep_original_variants() {
    let load_with_file = |file: &str, features: &str| {
        let mut k = common::kpse()?;
        let path = common::find_font(&mut k, file)?;
        let data = std::fs::read(&path).expect("read font");
        let font = OpenTypeFont::parse(&data, 0).expect("parse font");
        let req = FontRequest::parse(&format!("[{file}]:{features}")).expect("request");
        let tex = TexFont::new(&font, &req, path, 655360).expect("tex font");
        let chars = tex.math_chars(&font);
        Some((tex, chars))
    };
    let base = "mode=base;script=math;language=dflt;";
    let ssty = "mode=base;script=math;language=dflt;+ssty=0;";
    if let Some((_, plain)) = load_with_file("LeteSansMath.otf", base) {
        let (_, script) = load_with_file("LeteSansMath.otf", ssty).unwrap();
        for c in [0x28, 0xE1C1, 0xE1C2] {
            assert_eq!(script[&c].next, plain[&c].next, "U+{c:X}");
        }
        assert_eq!(script[&0x28].next, Some(0xE1C1));
    }
    if let Some((tex, script)) = load_with_file("STIXTwoMath-Regular.otf", ssty) {
        assert_eq!(script[&0x2F].next, Some(0xF008C));
        // The accent of A.ssty (400 units), not that of A (360).
        assert_eq!(script[&0x41].top_accent, Some(262144.0));
        assert!(script[&0x41].kerns.is_none());
        assert_eq!(tex.glyph(0x41), Some(4290));
    }
}

/// Characters that share their size variants (`|` and `∣` of New Computer
/// Modern Math) have the assembly on the last variant only, and a glyph
/// listed twice (Libertinus Math's wide tilde below) does not follow
/// itself. As in `font.getfont(id).characters` in lualatex (#111).
#[test]
fn shared_variants_end_with_the_assembly() {
    let base = "mode=base;script=math;language=dflt;";
    for (file, code) in [
        ("NewCMMath-Book.otf", 0x7C),
        ("NewCMMath-Book.otf", 0x2223),
        ("LibertinusMath-Regular.otf", 0x330),
    ] {
        let Some(mut k) = common::kpse() else { return };
        let Some(path) = common::find_font(&mut k, file) else {
            continue;
        };
        let data = std::fs::read(&path).expect("read font");
        let font = OpenTypeFont::parse(&data, 0).expect("parse font");
        let req = FontRequest::parse(&format!("[{file}]:{base}")).expect("request");
        let tex = TexFont::new(&font, &req, path, 655360).expect("tex font");
        let chars = tex.math_chars(&font);
        let (mut c, mut steps) = (code, 0);
        while let Some(n) = chars.get(&c).and_then(|m| m.next) {
            assert!(chars[&c].vert.is_none(), "{file} U+{c:X}");
            c = n;
            steps += 1;
            assert!(steps < 20, "{file} U+{code:X}: the variants do not end");
        }
        assert!(steps > 2, "{file} U+{code:X}");
        if code != 0x330 {
            assert!(chars[&c].vert.is_some(), "{file} U+{code:X}");
        }
    }
}

/// With `+ssty=0`, the character of the script glyph itself has the size
/// variants that `/` keeps from its original glyph, as in the font tables
/// of LuaTeX 1.24 (#111).
#[test]
fn ssty_glyphs_share_the_original_variants() {
    let Some(mut k) = common::kpse() else { return };
    let Some(path) = common::find_font(&mut k, "NewCMMath-Book.otf") else {
        return;
    };
    let data = std::fs::read(&path).expect("read font");
    let font = OpenTypeFont::parse(&data, 0).expect("parse font");
    let req =
        FontRequest::parse("[NewCMMath-Book.otf]:mode=base;script=math;+ssty=0;").expect("request");
    let tex = TexFont::new(&font, &req, path, 458752).expect("tex font");
    let chars = tex.math_chars(&font);
    let own = tex.glyph(0x2F).and_then(|g| tex.code_of_glyph(g)).unwrap();
    assert_ne!(own, 0x2F);
    assert!(chars[&0x2F].next.is_some());
    assert_eq!(chars[&own].next, chars[&0x2F].next);
}

/// The kerns of a font in base mode, with values from
/// `font.getfont(id).characters[c].kerns` in LuaTeX 1.24 (#111): the left
/// character is taken after substitutions, the right one before them, so
/// that small capitals are kerned with their own characters.
#[test]
fn base_mode_kerns() {
    let load = |features: &str| {
        let mut k = common::kpse()?;
        let path = common::find_font(&mut k, "texgyrepagella-regular.otf")?;
        let mut loader = retex_font::FontLoader::new(retex_kpath::shared(k));
        let f = loader.load(
            &format!(
                "[{}]:mode={features}script=latn;language=dflt;",
                path.display()
            ),
            655360,
        );
        Some(f.expect("font").base_kerns())
    };
    let Some(plain) = load("base;") else { return };
    let kern = |kerns: &std::collections::HashMap<u32, Vec<(u32, f64)>>, l: char, r: u32| {
        let list = kerns.get(&u32::from(l))?;
        list.iter()
            .find(|k| k.0 == r)
            .map(|k| (k.1 * 10.0).round() / 10.0)
    };
    assert_eq!(kern(&plain, 'a', 0x76), Some(-22937.6));
    assert_eq!(kern(&plain, 'v', 0x61), Some(-19660.8));
    let caps = load("base;+smcp;").unwrap();
    assert_eq!(kern(&caps, 'a', 0x2C), Some(-22937.6));
    assert_eq!(kern(&caps, 'a', 0x76), None);
    assert_eq!(kern(&caps, 'v', 0x61), None);
    assert_eq!(kern(&caps, 'v', 0xF0010), Some(-62259.2));
    assert_eq!(kern(&caps, 'A', 0x76), Some(-55705.6));
    assert!(load("node;").unwrap().is_empty());
}

/// An advance of 0 in `hmtx` gives way to the charstring's width, except in
/// mode=harf: the brace of `\underbrace` in Concrete Math is -600 units
/// wide, the superior m of Antykwa Torunska 618 (issue #118). In versions
/// of the fonts with other advances in `hmtx`, the glyph is skipped.
#[test]
fn widths_of_charstrings_where_hmtx_has_none() {
    let math = "script=math;language=dflt;";
    for (file, features, code, width) in [
        ("Concrete-Math.otf", math, 0x23DF, -393216),
        ("Concrete-Math.otf", math, 0x23DD, -353894), // -353894.4
        ("Concrete-Math.otf", math, 0x302, 0),
        ("AntykwaTorunska-Regular.otf", "", 0xF6EF, 405012), // 405012.48
    ] {
        for (mode, width) in [("harf", 0), ("node", width), ("base", width)] {
            let Some(f) = load(file, &format!("mode={mode};{features}"), 655360) else {
                break;
            };
            let m = f.char(code).expect("character");
            if mode == "harf" && m.width != 0 {
                eprintln!("{file}: U+{code:04X} has an advance in hmtx; skipping");
                break;
            }
            assert_eq!(m.width, width, "{file} U+{code:04X} mode={mode}");
        }
    }
}
