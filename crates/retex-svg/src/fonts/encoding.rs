//! The named encodings of simple PDF fonts (ISO 32000-1, annex D).

use retex_font::cff::std_strings::MAC_GLYPH_NAMES;
use retex_font::type1::standard_encoding_name;

/// The glyph names of `WinAnsiEncoding`'s codes 128 to 255 (empty: none).
const WIN_ANSI: [&str; 128] = [
    "Euro",
    "bullet",
    "quotesinglbase",
    "florin",
    "quotedblbase",
    "ellipsis",
    "dagger",
    "daggerdbl",
    "circumflex",
    "perthousand",
    "Scaron",
    "guilsinglleft",
    "OE",
    "bullet",
    "Zcaron",
    "bullet",
    "bullet",
    "quoteleft",
    "quoteright",
    "quotedblleft",
    "quotedblright",
    "bullet",
    "endash",
    "emdash",
    "tilde",
    "trademark",
    "scaron",
    "guilsinglright",
    "oe",
    "bullet",
    "zcaron",
    "Ydieresis",
    "space",
    "exclamdown",
    "cent",
    "sterling",
    "currency",
    "yen",
    "brokenbar",
    "section",
    "dieresis",
    "copyright",
    "ordfeminine",
    "guillemotleft",
    "logicalnot",
    "hyphen",
    "registered",
    "macron",
    "degree",
    "plusminus",
    "twosuperior",
    "threesuperior",
    "acute",
    "mu",
    "paragraph",
    "periodcentered",
    "cedilla",
    "onesuperior",
    "ordmasculine",
    "guillemotright",
    "onequarter",
    "onehalf",
    "threequarters",
    "questiondown",
    "Agrave",
    "Aacute",
    "Acircumflex",
    "Atilde",
    "Adieresis",
    "Aring",
    "AE",
    "Ccedilla",
    "Egrave",
    "Eacute",
    "Ecircumflex",
    "Edieresis",
    "Igrave",
    "Iacute",
    "Icircumflex",
    "Idieresis",
    "Eth",
    "Ntilde",
    "Ograve",
    "Oacute",
    "Ocircumflex",
    "Otilde",
    "Odieresis",
    "multiply",
    "Oslash",
    "Ugrave",
    "Uacute",
    "Ucircumflex",
    "Udieresis",
    "Yacute",
    "Thorn",
    "germandbls",
    "agrave",
    "aacute",
    "acircumflex",
    "atilde",
    "adieresis",
    "aring",
    "ae",
    "ccedilla",
    "egrave",
    "eacute",
    "ecircumflex",
    "edieresis",
    "igrave",
    "iacute",
    "icircumflex",
    "idieresis",
    "eth",
    "ntilde",
    "ograve",
    "oacute",
    "ocircumflex",
    "otilde",
    "odieresis",
    "divide",
    "oslash",
    "ugrave",
    "uacute",
    "ucircumflex",
    "udieresis",
    "yacute",
    "thorn",
    "ydieresis",
];

/// The glyph names of the codes of the encoding `name`, if it is one of
/// PDF's.
pub fn named(name: &str) -> Option<Vec<Option<String>>> {
    let of: fn(usize) -> Option<&'static str> = match name {
        "StandardEncoding" => standard_encoding_name,
        "WinAnsiEncoding" => |c| match c {
            39 => Some("quotesingle"),
            96 => Some("grave"),
            127 => Some("bullet"),
            128.. => WIN_ANSI.get(c - 128).copied(),
            _ => standard_encoding_name(c),
        },
        // (The names of `post` tables are in the order of these codes.)
        "MacRomanEncoding" => |c| match c {
            32..=126 => MAC_GLYPH_NAMES.get(c - 29).copied(),
            202 => Some("space"),
            128.. => MAC_GLYPH_NAMES.get(c - 30).copied(),
            _ => None,
        },
        _ => return None,
    };
    Some((0..256).map(|c| of(c).map(str::to_owned)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accented_letters() {
        let at = |e: &str, c: usize| named(e).unwrap()[c].clone().unwrap_or_default();
        for (win, mac, name) in [
            (0xE9, 0x8E, "eacute"),
            (0xEA, 0x90, "ecircumflex"),
            (0xC0, 0xCB, "Agrave"),
            (0xFF, 0xD8, "ydieresis"),
            (0xAB, 0xC7, "guillemotleft"),
            (0x80, 0xDB, "Euro"),
            (0x27, 0x27, "quotesingle"),
            (0x41, 0x41, "A"),
            (0x7E, 0x7E, "asciitilde"),
        ] {
            assert_eq!(at("WinAnsiEncoding", win), name);
            // (The code was `currency` before the euro.)
            let mac_name = if name == "Euro" { "currency" } else { name };
            assert_eq!(at("MacRomanEncoding", mac), mac_name);
        }
        assert_eq!(at("MacRomanEncoding", 0xFF), "caron");
        assert!(named("Identity-H").is_none());
    }
}
