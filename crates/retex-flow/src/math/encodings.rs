//! The characters of math fonts as Unicode: TeX's classic encodings (The
//! TeXbook, appendix F; the user's guide of AMSFonts), and the styled
//! letters of Unicode's mathematical alphabets.

use super::Variant;
use super::transcript::Glyph;

/// A character of the pieces that TeX puts together (`\mapsto`'s bar,
/// `\hookrightarrow`'s hooks): no Unicode character of its own.
pub const MAPS: char = '\u{e000}';
pub const HOOK_LEFT: char = '\u{e001}';
pub const HOOK_RIGHT: char = '\u{e002}';
/// `\not`.
pub const NOT: char = '\u{338}';

/// No character that is known.
const NONE: char = '\0';

/// Math italic (OML: cmmi).
const OML: &str = "ΓΔΘΛΞΠΣΥΦΨΩαβγδϵζηθικλμνξπρστυϕχ\
ψωεϑϖϱςφ↼↽⇀⇁\u{e001}\u{e002}▹◃0123456789.,</>⋆\
∂ABCDEFGHIJKLMNOPQRSTUVWXYZ♭♮♯⌣⌢\
ℓabcdefghijklmnopqrstuvwxyzıȷ℘\u{20d7}\u{0}";

/// Math symbols (OMS: cmsy).
const OMS: &str = "−⋅×∗÷⋄±∓⊕⊖⊗⊘⊙◯∘•≍≡⊆⊇≤≥⪯⪰∼≈⊂⊃≪≫≺≻\
←→↑↓↔↗↘≃⇐⇒⇑⇓⇔↖↙∝′∞∈∋△▽\u{338}\u{e000}∀∃¬∅ℜℑ⊤⊥\
ℵABCDEFGHIJKLMNOPQRSTUVWXYZ∪∩⊎∧∨\
⊢⊣⌊⌋⌈⌉{}⟨⟩|∥↕⇕∖≀√⨿∇∫⊔⊓⊑⊒§†‡¶♣♢♡♠";

/// Math extension (OMX: cmex): the delimiters' and operators' sizes, the
/// pieces of the largest delimiters left out.
const OMX: &str = "()[]⌊⌋⌈⌉{}⟨⟩|∥/\\()()[]⌊⌋⌈⌉{}⟨⟩/\\\
()[]⌊⌋⌈⌉{}⟨⟩/\\/\\\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
\0\0\0\0⟨⟩⨆⨆∮∮⨀⨀⨁⨁⨂⨂∑∏∫⋃⋂⨄⋀⋁∑∏∫⋃⋂⨄⋀⋁\
∐∐\u{302}\u{302}\u{302}\u{303}\u{303}\u{303}[]⌊⌋⌈⌉{}√√√√√√√∥↑↓\0\0\0\0⇑⇓";

/// Text (OT1: cmr).
const OT1: &str = "ΓΔΘΛΞΠΣΥΦΨΩ\u{fb00}\u{fb01}\u{fb02}\u{fb03}\u{fb04}ıȷ\u{300}\u{301}\u{30c}\u{306}\u{304}\u{30a}\u{327}ßæœøÆŒØ\
\0!”#$%&’()*+,-./0123456789:;¡=¿?\
@ABCDEFGHIJKLMNOPQRSTUVWXYZ[“]\u{302}\u{307}\
‘abcdefghijklmnopqrstuvwxyz–—\u{30b}\u{303}\u{308}";

/// AMS symbols A (msam).
const MSA: &str = "⊡⊞⊠□■⋅◊⧫↻↺⇌⇋⊟⊩⊪⊨↠↞⇇⇉⇈⇊↾⇂↿⇃↣↢⇆⇄↰↱\
⇝↭↫↬≗≿≳⪆⊸∴∵≑≜≾≲⪅⪕⪖⋞⋟≼≦⩽≶‵\0≓≒≽≧⩾≷\
⊏⊐⊳⊲⊵⊴★≬▼▶◀\0\0△▲▽≖⋚⋛⪋⪌¥⇛⇚✓⊻⊼⩞∠∡∢∝\
⌣⌢⋐⋑⋓⋒⋏⋎⋋⋌⫅⫆≏≎⋘⋙⌜⌝®Ⓢ⋔∔∽⋍⌞⌟✠∁⊺⊚⊛⊝";

/// AMS symbols B (msbm); the negations that Unicode has as a sequence
/// only are missing.
const MSB: &str = "≨≩≰≱≮≯⊀⊁≨≩\0\0⪇⪈\0\0⋨⋩⋦⋧\0\0⪵⪶⪹⪺⪉⪊≁≇╱╲\
⊊⊋\0\0⫋⫌⫋⫌⊊⊋⊈⊉∦∤∤∦⊬⊮⊭⊯⋭⋬⋪⋫↚↛⇍⇏⇎↮⋇∅\
∄ABCDEFGHIJKLMNOPQRSTUVWXYZ\u{302}\u{302}\u{303}\u{303}\0\
Ⅎ⅁\0\0\0\0℧ð≂ℶℷℸ⋖⋗⋉⋊∣∥∖∼≈≊⪸⪷↶↷ϝϰ𝕜ℏℏ϶";

/// The character of `g`, without its style, and its alphabet.
pub fn unicode(g: &Glyph) -> Option<(char, Variant)> {
    let (name, code) = match g {
        Glyph::Unicode(u) => {
            let c = char::from_u32(*u)?;
            return (!c.is_control()).then(|| unstyled(c));
        }
        Glyph::Tfm(name, code) => (name.to_ascii_lowercase(), *code),
    };
    let family = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let at = |table: &str| {
        table
            .chars()
            .nth(code as usize)
            .filter(|&c| c != NONE && code < 128)
    };
    let letters = |v: Variant| {
        let c = char::from_u32(code)?;
        c.is_ascii_alphabetic().then_some((c, v))
    };
    // The alphabet of the letters of a table of symbols.
    let of = |c: char, v: Variant| {
        let letter = c.is_alphabetic() && !matches!(c, 'ℜ' | 'ℑ' | 'ℵ' | '℘');
        (c, if letter { v } else { Variant::Upright })
    };
    Some(match family {
        "cmmi" | "lmmi" => of(at(OML)?, Variant::Italic),
        "cmmib" | "lmmib" => of(at(OML)?, Variant::BoldItalic),
        "cmsy" | "lmsy" => of(at(OMS)?, Variant::Script),
        "cmbsy" | "lmbsy" => of(at(OMS)?, Variant::BoldScript),
        "cmex" | "lmex" => (at(OMX)?, Variant::Upright),
        "msam" => (at(MSA)?, Variant::Upright),
        "msbm" => match at(MSB)? {
            c if c.is_ascii_uppercase() => (c, Variant::Blackboard),
            '𝕜' => ('k', Variant::Blackboard),
            c => (c, Variant::Upright),
        },
        "eufm" => letters(Variant::Fraktur)?,
        "eufb" => letters(Variant::BoldFraktur)?,
        "eusm" | "rsfs" => letters(Variant::Script)?,
        "eusb" => letters(Variant::BoldScript)?,
        _ => (at(OT1)?, text_variant(family)?),
    })
}

/// The alphabet of an OT1 text font.
fn text_variant(family: &str) -> Option<Variant> {
    Some(match family {
        "cmr" | "rm-lmr" => Variant::Upright,
        "cmbx" | "cmb" | "rm-lmbx" => Variant::Bold,
        "cmti" | "rm-lmri" => Variant::Italic,
        "cmbxti" | "rm-lmbxi" => Variant::BoldItalic,
        "cmss" | "rm-lmss" => Variant::SansSerif,
        "cmssbx" | "rm-lmssbx" => Variant::BoldSansSerif,
        "cmssi" | "rm-lmsso" => Variant::SansSerifItalic,
        "cmtt" | "rm-lmtt" => Variant::Monospace,
        _ => return None,
    })
}

/// The Latin alphabets of Unicode's mathematical letters: 52 letters each
/// from U+1D400.
const LATIN: [Variant; 13] = [
    Variant::Bold,
    Variant::Italic,
    Variant::BoldItalic,
    Variant::Script,
    Variant::BoldScript,
    Variant::Fraktur,
    Variant::Blackboard,
    Variant::BoldFraktur,
    Variant::SansSerif,
    Variant::BoldSansSerif,
    Variant::SansSerifItalic,
    Variant::SansSerifBoldItalic,
    Variant::Monospace,
];

/// The Greek alphabets: 58 characters each from U+1D6A8.
const GREEK: [Variant; 5] = [
    Variant::Bold,
    Variant::Italic,
    Variant::BoldItalic,
    Variant::BoldSansSerif,
    Variant::SansSerifBoldItalic,
];
const GREEK_LETTERS: &str = "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡϴΣΤΥΦΧΨΩ∇αβγδεζηθικλμνξοπρςστυφχψω∂ϵϑϰϕϱϖ";

/// The digits: ten each from U+1D7CE.
const DIGITS: [Variant; 5] = [
    Variant::Bold,
    Variant::Blackboard,
    Variant::SansSerif,
    Variant::BoldSansSerif,
    Variant::Monospace,
];

/// The styled letters that Unicode had before the alphabets.
const OLDER: &[(char, char, Variant)] = &[
    ('ℎ', 'h', Variant::Italic),
    ('ℬ', 'B', Variant::Script),
    ('ℰ', 'E', Variant::Script),
    ('ℱ', 'F', Variant::Script),
    ('ℋ', 'H', Variant::Script),
    ('ℐ', 'I', Variant::Script),
    ('ℒ', 'L', Variant::Script),
    ('ℳ', 'M', Variant::Script),
    ('ℛ', 'R', Variant::Script),
    ('ℯ', 'e', Variant::Script),
    ('ℊ', 'g', Variant::Script),
    ('ℴ', 'o', Variant::Script),
    ('ℭ', 'C', Variant::Fraktur),
    ('ℌ', 'H', Variant::Fraktur),
    ('ℑ', 'I', Variant::Fraktur),
    ('ℜ', 'R', Variant::Fraktur),
    ('ℨ', 'Z', Variant::Fraktur),
    ('ℂ', 'C', Variant::Blackboard),
    ('ℍ', 'H', Variant::Blackboard),
    ('ℕ', 'N', Variant::Blackboard),
    ('ℙ', 'P', Variant::Blackboard),
    ('ℚ', 'Q', Variant::Blackboard),
    ('ℝ', 'R', Variant::Blackboard),
    ('ℤ', 'Z', Variant::Blackboard),
];

/// The letter or digit of a styled one of Unicode, and its alphabet;
/// other characters themselves, upright.
pub fn unstyled(c: char) -> (char, Variant) {
    if let Some(&(_, base, v)) = OLDER.iter().find(|o| o.0 == c) {
        return (base, v);
    }
    let u = c as u32;
    let nth = |i: u32, n: u32| ((i / n) as usize, (i % n) as usize);
    match u {
        0x1d400..=0x1d6a3 => {
            let (a, k) = nth(u - 0x1d400, 52);
            let base = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"[k];
            (char::from(base), LATIN[a])
        }
        0x1d6a4 => ('ı', Variant::Italic),
        0x1d6a5 => ('ȷ', Variant::Italic),
        0x1d6a8..=0x1d7c9 => {
            let (a, k) = nth(u - 0x1d6a8, 58);
            (GREEK_LETTERS.chars().nth(k).unwrap_or(c), GREEK[a])
        }
        0x1d7ce..=0x1d7ff => {
            let (a, k) = nth(u - 0x1d7ce, 10);
            (char::from(b'0' + k as u8), DIGITS[a])
        }
        _ => (c, Variant::Upright),
    }
}

/// The styled letter of `c` in alphabet `v`; `c` itself where Unicode has
/// none.
pub fn styled(c: char, v: Variant) -> char {
    if let Some(o) = OLDER.iter().find(|o| o.1 == c && o.2 == v) {
        return o.0;
    }
    let pick = |alphabets: &[Variant], first: u32, size: usize, k: Option<usize>| {
        let a = alphabets.iter().position(|x| *x == v)?;
        char::from_u32(first + (a * size + k?) as u32)
    };
    let letter = match c {
        'A'..='Z' => Some(c as usize - 'A' as usize),
        'a'..='z' => Some(c as usize - 'a' as usize + 26),
        _ => None,
    };
    let digit = c.to_digit(10).map(|d| d as usize);
    let greek = GREEK_LETTERS.chars().position(|g| g == c);
    pick(&LATIN, 0x1d400, 52, letter)
        .or_else(|| pick(&DIGITS, 0x1d7ce, 10, digit))
        .or_else(|| pick(&GREEK, 0x1d6a8, 58, greek))
        .unwrap_or(c)
}

#[cfg(test)]
pub const TABLES: [(&str, &str); 6] = [
    ("OML", OML),
    ("OMS", OMS),
    ("OMX", OMX),
    ("OT1", OT1),
    ("MSA", MSA),
    ("MSB", MSB),
];
