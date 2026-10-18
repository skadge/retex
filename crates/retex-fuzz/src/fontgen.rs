//! Random OpenType font requests (luaotfload's syntax, and fontspec's
//! options) and text for them in several scripts.

use crate::mutate::Rng;

/// Font files found through kpathsea.
pub const FILES: &[&str] = &[
    "lmroman10-regular.otf",
    "lmroman10-italic.otf",
    "lmmono10-regular.otf",
    "lmsans10-bold.otf",
    "latinmodern-math.otf",
    "texgyretermes-math.otf",
    "texgyrepagella-regular.otf",
    "texgyreheros-regular.otf",
    "DejaVuSans.ttf",
    "DejaVuSerif.ttf",
    "DejaVuSansMono.ttf",
];

/// Fonts by name, some installed on the system only (or not at all).
pub const NAMES: &[&str] = &[
    "Latin Modern Roman",
    "Latin Modern Math",
    "TeX Gyre Pagella",
    "TeX Gyre Termes Math",
    "DejaVu Sans",
    "Noto Naskh Arabic",
    "Noto Sans Devanagari",
    "Noto Sans Hebrew",
    "Noto Sans Math",
    "Cantarell",
    "Ubuntu",
    "No Such Font",
];

/// luaotfload features and options, valid and odd.
const FEATURES: &[&str] = &[
    "+liga",
    "-liga",
    "+kern",
    "-kern",
    "+smcp",
    "+c2sc",
    "+onum",
    "+lnum",
    "+tnum",
    "+ss01",
    "+ss20",
    "+salt=2",
    "+aalt=99",
    "+calt",
    "+dlig",
    "+hlig",
    "+swsh",
    "+frac",
    "+sups",
    "+subs",
    "+zero",
    "+ccmp",
    "+locl",
    "+mark",
    "+mkmk",
    "+init",
    "+medi",
    "+fina",
    "+isol",
    "+rlig",
    "+tlig",
    "+trep",
    "+anum",
    "+ssty=1",
    "+flac",
    "+dtls",
    "+vert",
    "+zzzz",
    "+kern=2",
    "-",
    "+",
    "",
    "=",
    "script=latn",
    "script=arab",
    "script=deva",
    "script=hebr",
    "script=math",
    "script=dflt",
    "script=",
    "script=xxxx",
    "language=TRK",
    "language=DEU",
    "language=ARA",
    "language=dflt",
    "language=xx",
    "mode=node",
    "mode=base",
    "mode=harf",
    "mode=plug",
    "mode=bogus",
    "color=FF0000",
    "color=FF000080",
    "color=zz",
    "embolden=2",
    "embolden=-1",
    "slant=0.2",
    "slant=-10",
    "extend=1.5",
    "extend=0",
    "squeeze=0.5",
    "letterspace=10",
    "letterspace=-50",
    "kernfactor=0.1",
    "expansion=default",
    "protrusion=default",
    "protrusion=nonexistent",
    "featurefile=nonexistent.fea",
    "axis={wght=700}",
    "axis={wght=-1,wdth=9999}",
    "instance=Bold",
    "fallback=nonexistent",
    "multiscript=auto",
    "sub=1",
    "fontindex=3",
];

/// A random luaotfload font request, with braces for `\font`.
pub fn spec(rng: &mut Rng) -> String {
    let base = match rng.below(6) {
        0..=2 => format!("file:{}", rng.word(FILES)),
        3 => format!("name:{}", rng.word(NAMES)),
        4 => rng.word(FILES).to_owned(),
        _ => format!(
            "{}{}",
            rng.word(NAMES),
            rng.word(&["", "/B", "/I", "/BI", "/S=12", "/AAT", "(1)"])
        ),
    };
    let mut out = base;
    let n = rng.below(5);
    for i in 0..n {
        out.push(if i == 0 { ':' } else { ';' });
        out.push_str(rng.word(FEATURES));
    }
    out
}

/// A font size for `\font`.
pub fn size(rng: &mut Rng) -> &'static str {
    rng.word(&[
        "",
        "",
        " at 7pt",
        " at 10pt",
        " at 0pt",
        " at 1sp",
        " at 2048pt",
        " at -1pt",
        " scaled 2000",
        " scaled 1",
        " scaled 32768",
        " at 16383pt",
    ])
}

/// Text in several scripts, with ligatures, kerning pairs, marks and
/// control characters.
pub fn text(rng: &mut Rng) -> String {
    const PIECES: &[&str] = &[
        "office ",
        "ffi ffl Th st ",
        "AVATAR Wave ",
        "fi\u{200C}x ",
        "a\u{200D}b ",
        "e\u{301}\u{302}\u{323} ",
        "\u{301}",
        "سلام عليكم ",
        "لا ",
        "ـــ",
        "नमस्ते क्षत्रिय ",
        "र्क ",
        "שָׁלוֹם ",
        "\u{202E}abc\u{202C} ",
        "\u{200F}",
        "0123 1/2 ",
        "∑∫√ ",
        "\u{1F600}\u{1F3FB} ",
        "\u{FFFD}",
        "\u{E000}",
        "\u{10FFFD}",
        "ﬁ ﬀ ",
        "ǅ ß ẞ ",
        "Ꭰ ",
        " ",
        "  ",
        "\\-",
        "of\\-fice ",
        "\\discretionary{f-}{fi}{ffi}",
        "\\char\"10FFFF ",
        "\\char0 ",
        "\\kern1pt ",
        "\\/",
    ];
    let n = 1 + rng.below(6);
    (0..n).map(|_| rng.word(PIECES)).collect()
}
