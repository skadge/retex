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
