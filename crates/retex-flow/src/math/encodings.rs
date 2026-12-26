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

/// The accents of T1 (`fourier`'s text font).
const T1: &str = "\u{300}\u{301}\u{302}\u{303}\u{308}\u{30b}\u{30a}\u{30c}\u{306}\u{304}\u{307}";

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
        Glyph::Unicode(u, font) => {
            let c = char::from_u32(*u)?;
            return (!c.is_control()).then(|| match unstyled(c) {
                (c, Variant::Upright) if c.is_alphanumeric() => (c, *font),
                styled => styled,
            });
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
    let named = |names: &str| names.split(' ').any(|n| n == family);
    if let Some((_, extra)) = EXTRA.iter().find(|f| named(f.0))
        && let Some(&(_, c)) = extra.iter().find(|e| u32::from(e.0) == code)
    {
        return Some((c, Variant::Upright));
    }
    if let Some(&(layout, _, v)) = FONTS.iter().find(|f| named(f.1)) {
        return Some(match layout {
            Layout::Oml => of(at(OML)?, v),
            Layout::Oms => of(at(OMS)?, v),
            Layout::Omx => (at(OMX)?, Variant::Upright),
            Layout::Ot1 => (at(OT1)?, v),
            Layout::T1 => (at(T1).or_else(|| at(OT1).filter(char::is_ascii))?, v),
            Layout::Msa => (at(MSA)?, v),
            Layout::Msb if code >= 128 => (MSA.chars().nth(code as usize - 128)?, v),
            Layout::Msb => match at(MSB)? {
                c if c.is_ascii_uppercase() => (c, Variant::Blackboard),
                '𝕜' => ('k', Variant::Blackboard),
                c => (c, v),
            },
            Layout::Letters => letters(v)?,
        });
    }
    None
}

/// The character of glyph `code` of a font of symbols with the PostScript
/// name `font`, of which a PDF file does not say the character, or the one
/// with the glyph's code: of TeX's fonts of mathematics (but the letters and
/// digits of ASCII) and Zapf's dingbats (pifont's `\ding`).
pub fn symbol(font: &str, code: u32) -> Option<char> {
    if matches!(font, "Dingbats" | "ZapfDingbats") {
        return dingbat(code);
    }
    let name = font.to_ascii_lowercase();
    let known = ["msam", "msbm", "cmsy", "cmbsy", "cmmi", "cmex"];
    if !known.iter().any(|k| name.starts_with(k)) {
        return None;
    }
    let (c, v) = unicode(&Glyph::Tfm(name, code))?;
    match v {
        Variant::Blackboard => Some(styled(c, v)),
        _ => Some(c).filter(|c| !c.is_ascii()),
    }
}

/// The character of glyph `code` of Zapf's dingbats: Unicode has them in
/// the order of the font, but for those it had elsewhere.
fn dingbat(code: u32) -> Option<char> {
    let c = match code {
        0x25 => 0x260e,
        0x2a => 0x261b,
        0x2b => 0x261e,
        0x48 => 0x2605,
        0x6c => 0x25cf,
        0x6e => 0x25a0,
        0x73 => 0x25b2,
        0x74 => 0x25bc,
        0x75 => 0x25c6,
        0x77 => 0x25d7,
        0x21..=0x7e => 0x2701 + (code - 0x21),
        0xa8 => 0x2663,
        0xa9 => 0x2666,
        0xaa => 0x2665,
        0xab => 0x2660,
        0xac..=0xb5 => 0x2460 + (code - 0xac),
        0xd5 => 0x2192,
        0xd6 => 0x2194,
        0xd7 => 0x2195,
        0xf0 => return None,
        0xa1..=0xfe => 0x2761 + (code - 0xa1),
        _ => return None,
    };
    char::from_u32(c)
}

/// Whether character `code` of the font with the PostScript name `font` is
/// a symbol, not a letter or digit. The PDF's text of the symbols is not
/// always right: it may be the character with the symbol's code.
pub fn is_symbol(font: &str, code: u32) -> bool {
    // Fonts of symbols only, whatever their layout.
    let all = [
        "LMMathExtension",
        "EUEX",
        "txex",
        "pxex",
        "Fourier-Math-Extension",
        "PazoMath",
        "StandardSym",
    ];
    if all.iter().any(|n| font.starts_with(n)) && !font.contains("Blackboard") {
        return true;
    }
    // The names of the fonts with a TFM file of another name.
    let tfm = [
        ("LMMathSymbols", "lmsy"),
        ("LMMathItalic", "lmmi"),
        ("HFBRSY", "cmbrsy"),
        ("HFBRMI", "cmbrmi"),
        ("HFBR", "cmbr"),
        ("EURM", "zeurm"),
        ("txsys", "txsy"),
        ("pxsys", "pxsy"),
        ("Fourier-Math-Symbols", "futsy"),
    ];
    // (`MathDesign-CH-Regular-Symbol-10`.)
    let design = [
        ("-Symbol-", "cmsy"),
        ("-Extension-", "cmex"),
        ("-MathItalic-", "cmmi"),
        ("-OT1-", "cmr"),
    ];
    let tfm = tfm.iter().find(|n| font.starts_with(n.0)).or_else(|| {
        design
            .iter()
            .find(|n| font.starts_with("MathDesign-") && font.contains(n.0))
    });
    let name = tfm.map_or(font, |n| n.1).to_owned();
    unicode(&Glyph::Tfm(name, code)).is_some_and(|(c, _)| {
        matches!(c, 'ℜ' | 'ℑ') || super::letters(c.encode_utf8(&mut [0; 4])).next().is_none()
    })
}

/// The layout of a font's first 128 characters.
#[derive(Clone, Copy)]
enum Layout {
    Oml,
    Oms,
    Omx,
    Ot1,
    /// T1's accents, and ASCII.
    T1,
    Msa,
    /// Then the AMS symbols A, from character 128.
    Msb,
    /// Only letters.
    Letters,
}

/// The fonts with the classic layouts, by their names without a size, and
/// the alphabet of their letters: Computer Modern and Latin Modern, and
/// the fonts of cmbright, concmath, eulervm, mathptmx, mathpazo, txfonts,
/// newtxmath, pxfonts, newpxmath, mathdesign, fourier, anttor, iwona and
/// kurier. (Euler's upright letters are those of variables.)
const FONTS: &[(Layout, &str, Variant)] = &[
    (
        Layout::Oml,
        "cmmi lmmi futmii xccmi cmbrmi zeurm zptmcm7m zplmr7m txmi ntxmi pxmi zplmi mdbchri7m mdputri7m mi-anttri mi-iwonari mi-kurierri",
        Variant::Italic,
    ),
    (
        Layout::Oml,
        "cmmib lmmib futmiib cmbrmb zeurb zplmb7m txbmi ntxbmi pxbmi zplbmi mdbchbi7m mdputbi7m mi-anttbi mi-iwonabi mi-kurierbi",
        Variant::BoldItalic,
    ),
    (
        Layout::Oms,
        "cmsy lmsy futsy xccsy cmbrsy zeusm zptmcm7y zplmr7y txsy ntxsy pxsy zplsy mdbchr7y mdputr7y sy-anttrz sy-iwonarz sy-kurierrz",
        Variant::Script,
    ),
    (
        Layout::Oms,
        "cmbsy lmbsy zeusb zplmb7y txbsy ntxbsy pxbsy zplbsy mdbchb7y mdputb7y sy-anttbz sy-iwonabz sy-kurierbz",
        Variant::BoldScript,
    ),
    (
        Layout::Omx,
        "cmex lmex fourier-mex xccex zeuex zptmcm7v zplmr7v txex txbex ntxexx ntxbexx pxex pxbex zplexx zplbexx mdbchr7v mdbchb7v mdputr7v mdputb7v ex-anttr ex-anttb ex-iwonar ex-iwonab ex-kurierr ex-kurierb",
        Variant::Upright,
    ),
    (
        Layout::Ot1,
        "cmr rm-lmr ccr cmbr mdbchr7m mdputr7m zptmcm7t zplmr7t ptmr7t pplr7t txr ntx-regular-tlf-ot pxr mdbchr7t mdputr7t rm-anttr rm-iwonar rm-kurierr",
        Variant::Upright,
    ),
    (
        Layout::Ot1,
        "cmbx cmb cmbrbx rm-lmbx zplmb7t ptmb7t pplb7t txb ntx-bold-tlf-ot pxb rm-lmb mdbchb7t mdputb7t rm-anttb rm-iwonab rm-kurierb",
        Variant::Bold,
    ),
    (
        Layout::Ot1,
        "cmti rm-lmri ccti cmbrsl ptmri7t pplri7t txi ntx-italic-tlf-ot pxi mdbchri7t mdputri7t rm-iwonari rm-kurierri",
        Variant::Italic,
    ),
    (Layout::Ot1, "cmbxti rm-lmbxi", Variant::BoldItalic),
    (Layout::Ot1, "cmss rm-lmss txss", Variant::SansSerif),
    (Layout::Ot1, "cmssbx rm-lmssbx", Variant::BoldSansSerif),
    (Layout::Ot1, "cmssi rm-lmsso", Variant::SansSerifItalic),
    (Layout::Ot1, "cmtt rm-lmtt cmtl txtt", Variant::Monospace),
    (Layout::Oml, "futmi", Variant::Upright),
    (Layout::T1, "futr8t", Variant::Upright),
    (Layout::T1, "futb8t", Variant::Bold),
    (Layout::T1, "futri8t", Variant::Italic),
    (Layout::Msa, "msam txsya pxsya", Variant::Upright),
    (
        Layout::Msb,
        "msbm cmbrbs txsyb pxsyb ntxsym zplsym",
        Variant::Upright,
    ),
    (
        Layout::Letters,
        "eufm ntxmia zplmia txmia pxmia",
        Variant::Fraktur,
    ),
    (Layout::Letters, "eufb", Variant::BoldFraktur),
    (Layout::Letters, "eusm rsfs", Variant::Script),
    (Layout::Letters, "eusb", Variant::BoldScript),
    (
        Layout::Letters,
        "fplmbb fourier-bb mdbchrma",
        Variant::Blackboard,
    ),
];

/// The characters of fonts beyond their layout, or other than there: what
/// the packages declare for the names of `unicode-math`.
const EXTRA: &[(&str, &[(u8, char)])] = &[
    (
        "ntxsy ntxbsy zplsy zplbsy",
        &[
            (154, '∄'),
            (156, '∅'),
            (157, '/'),
            (158, '\u{300}'),
            (159, '\u{301}'),
            (160, '\u{302}'),
            (161, '\u{303}'),
            (162, '\u{304}'),
            (163, '\u{306}'),
            (164, '\u{307}'),
            (165, '\u{308}'),
            (166, '\u{30a}'),
            (167, '\u{30c}'),
            (174, '\u{20d7}'),
            (185, '('),
            (186, ')'),
            (187, '['),
            (188, ']'),
            (207, '+'),
            (218, '⧠'),
        ],
    ),
    (
        "zeusm zeusb",
        &[
            (168, '('),
            (169, ')'),
            (171, '+'),
            (186, ':'),
            (189, '='),
            (219, '['),
            (221, ']'),
        ],
    ),
    (
        "futsy futsyb",
        &[
            (128, '+'),
            (129, '='),
            (130, '<'),
            (131, '>'),
            (132, '⩽'),
            (133, '⩾'),
            (136, '⊨'),
            (137, '◀'),
            (138, '▶'),
            (141, '∥'),
            (142, '∦'),
            (144, '⊭'),
            (145, '⊺'),
            (146, 'ℏ'),
            (147, '∄'),
            (148, '∁'),
            (155, '∉'),
            (157, 'ℏ'),
            (159, '⫋'),
            (160, '⇉'),
            (161, '⇇'),
            (163, '↶'),
            (164, '↷'),
        ],
    ),
    ("zeurm zeurb", &[(128, 'ℏ')]),
    ("zeuex", &[(153, '∞')]),
    (
        "ntxexx ntxbexx zplexx zplbexx",
        &[
            (175, '∫'),
            (178, '∮'),
            (195, '⨆'),
            (199, '⨀'),
            (201, '⨁'),
            (203, '⨂'),
            (205, '∑'),
            (206, '∏'),
            (208, '⋃'),
            (209, '⋂'),
            (210, '⨄'),
            (211, '⋀'),
            (212, '⋁'),
            (221, '∐'),
        ],
    ),
    (
        "ntxmia ntxbmia zplmia zplbmia",
        &[
            (0, 'Γ'),
            (1, 'Δ'),
            (2, 'Θ'),
            (3, 'Λ'),
            (4, 'Ξ'),
            (5, 'Π'),
            (6, 'Σ'),
            (7, 'Υ'),
            (8, 'Φ'),
            (9, 'Ψ'),
            (10, 'Ω'),
            (54, '⊄'),
            (55, '⊅'),
            (56, '∉'),
            (57, '∌'),
            (58, '≔'),
            (59, '≕'),
            (60, '≠'),
            (61, '='),
            (91, 'ℏ'),
            (92, 'ℏ'),
            (94, 'Ƶ'),
            (95, 'Å'),
        ],
    ),
    (
        "txsyc txbsyc pxsyc pxbsyc ntxsyc ntxbsyc zplsyc zplbsyc",
        &[
            (17, '≐'),
            (18, '⟜'),
            (25, '⊫'),
            (27, '≅'),
            (28, '⪳'),
            (29, '⪴'),
            (32, '≴'),
            (33, '≵'),
            (36, '⋠'),
            (37, '⋡'),
            (38, '≹'),
            (39, '≸'),
            (44, '≠'),
            (45, '≭'),
            (46, '≢'),
            (47, '≁'),
            (48, '≉'),
            (49, '⊄'),
            (50, '⊅'),
            (59, '≄'),
            (60, '∉'),
            (64, '⋢'),
            (65, '⋣'),
            (90, '⨝'),
            (102, '⇜'),
            (105, '⧆'),
            (106, '⧅'),
            (107, '◫'),
            (112, '♧'),
            (113, '♦'),
            (114, '♥'),
            (115, '♤'),
            (116, '⇗'),
            (117, '⇘'),
            (118, '⇖'),
            (119, '⇙'),
        ],
    ),
    (
        "ntxsym zplsym",
        &[(30, '⟋'), (31, '⟍'), (118, '⪷'), (119, '⪸'), (124, 'ℸ')],
    ),
    ("txsyb pxsyb", &[(118, '⪷'), (119, '⪸')]),
];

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
