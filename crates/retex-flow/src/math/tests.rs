use super::encodings::{TABLES, styled, unicode};
use super::transcript::Glyph;
use super::*;

/// The MathML of a transcription, without the element `math`.
fn ml(s: &str) -> String {
    let m = Math::read(s).unwrap_or_else(|| panic!("{s}"));
    let x = m.mathml(false);
    let start = x.find('>').unwrap() + 1;
    x[start..].trim_end_matches("</math>").to_owned()
}

#[test]
fn fractions_scripts_and_signs() {
    assert_eq!(
        ml(
            "Tn0{ccmmi10:120}{}{ccmr10:50}n4{ccmsy10:0}{}{}n0{f1{n0{ccmmi10:97}{}{}}{n0{ccmr10:50}{}{}}{}{}}{}{}"
        ),
        "<msup><mi>x</mi><mn>2</mn></msup><mo>−</mo><mfrac><mi>a</mi><mn>2</mn></mfrac>"
    );
    assert_eq!(
        ml("Tn5{ccmr10:61}{}{}n4{ccmsy10:0}{}{}n0{ccmr10:49}{}{}"),
        "<mo>=</mo><mo form=\"prefix\">−</mo><mn>1</mn>"
    );
}

#[test]
fn numbers_and_names_are_joined() {
    assert_eq!(
        ml("Tn0{ccmr10:49}{}{}n0{ccmmi10:58}{}{}n0{ccmr10:50}{}{ccmr10:51}"),
        "<msup><mn>1.2</mn><mn>3</mn></msup>"
    );
    let sin = "n3{n0{ccmr10:115}{}{}n0{ccmr10:105}{}{}n0{ccmr10:110}{}{}}{}{}";
    assert_eq!(
        ml(&format!("T{sin}n0{{ccmmi10:120}}{{}}{{}}")),
        "<mi>sin</mi><mo>\u{2061}</mo><mspace width=\"0.167em\"/><mi>x</mi>"
    );
}

#[test]
fn composed_symbols() {
    assert_eq!(ml("Tn5{ccmsy10:54}{}{}n5{ccmr10:61}{}{}"), "<mo>≠</mo>");
    assert_eq!(ml("Tn5{ccmsy10:55}{}{}n5{ccmsy10:33}{}{}"), "<mo>↦</mo>");
    assert_eq!(
        ml("Tn5{ccmsy10:0}{}{}s-167n5{ccmsy10:33}{}{}"),
        "<mo>⟶</mo>"
    );
    // A piece without the other.
    assert_eq!(Math::read("Tn5{ccmsy10:55}{}{}"), None);
}

#[test]
fn roots_and_text() {
    assert_eq!(
        ml(
            "Ts278n0{b{mT{n0{ccmr10:51}{}{}}}}{}{}s-556n0{b{mT{r0{ccmmi10:98}{}{}{ccmsy10:112}{}}}}{}{}"
        ),
        "<mroot><mi>b</mi><mn>3</mn></mroot>"
    );
    assert_eq!(
        ml("Tn0{ccmmi10:120}{}{}n0{b{_ccmr10:105ccmr10:102_}}{}{}"),
        "<mi>x</mi><mtext>\u{a0}if\u{a0}</mtext>"
    );
}

#[test]
fn what_is_not_a_formula_or_not_known() {
    // `m$^2$`, `\textsuperscript`: a script without a base.
    assert_eq!(Math::read("Tn0{}{}{ccmr10:50}"), None);
    assert_eq!(Math::read("Tn0{b{ccmr10:97}}{}{}"), None);
    // An unknown font, an unknown element, a character no table has.
    assert_eq!(Math::read("Tn0{cwasy10:97}{}{}"), None);
    assert_eq!(Math::read("Tn0{ccmmi10:97}{}{}?"), None);
    assert_eq!(Math::read("Tn0{ccmmi10:300}{}{}"), None);
}

#[test]
fn damaged_transcriptions() {
    for s in [
        "",
        "T",
        "X",
        "Tn",
        "Tn0{",
        "Tn0{}",
        "Tn999{}{}{}",
        "Tc:",
        "Té",
        "Tn0{é}{}{}",
        "T}",
    ] {
        assert_eq!(Math::read(s), None, "{s}");
    }
    assert_eq!(Math::read(&format!("T{}", "b{".repeat(100_000))), None);
}

#[test]
fn tables_are_complete() {
    for (name, t) in TABLES {
        assert_eq!(t.chars().count(), 128, "{name}");
    }
}

#[test]
fn styled_letters_and_back() {
    use Variant::*;
    for (c, v, s) in [
        ('R', Blackboard, 'ℝ'),
        ('h', Italic, 'ℎ'),
        ('L', Script, 'ℒ'),
        ('g', Fraktur, '𝔤'),
        ('x', BoldItalic, '𝒙'),
        ('α', Italic, '𝛼'),
        ('1', Blackboard, '𝟙'),
        ('A', Monospace, '𝙰'),
        ('z', Monospace, '𝚣'),
    ] {
        assert_eq!(styled(c, v), s);
        assert_eq!(unstyled(s), (c, v));
    }
    let tfm = |n: &str, c| unicode(&Glyph::Tfm(n.into(), c));
    assert_eq!(tfm("msbm7", 82), Some(('R', Blackboard)));
    assert_eq!(tfm("cmsy10", 76), Some(('L', Script)));
}

#[test]
fn letters_of_a_formula() {
    let m = Math::read("Tn0{u119909}{}{}n0{b{ccmr10:12_}}{}{}n0{ccmr10:50}{}{}").unwrap();
    let mut drawn: Vec<char> = letters("𝟐𝒙\u{fb01}").collect();
    drawn.sort_unstable();
    assert_eq!(m.letters(), drawn);
}
