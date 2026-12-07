//! The LaTeX of field values as text, for editors: decoded to Unicode as
//! biber decodes it ([`decode`]), as plain text for display and search
//! ([`plain`]), and folded to ASCII for citation keys ([`fold_key`]).
//!
//! The items of this module are part of the API kept for editors: they
//! change only in a minor release of retex, noted in its change log.

use crate::biber::latex as imp;
use crate::collate;

/// Decodes the LaTeX of a value to Unicode (in NFC): accents and special
/// letters (`{\"o}` is `ö`, `\ss` is `ß`), text symbols (`\textendash`),
/// the dash and quote ligatures (`--` is `–`, `---` is `—`, ``` `` ``` and
/// `''` are `“` and `”`) and the escaped characters `\&`, `\%`, `\$`,
/// `\#`, `\_`. Braces and other commands stay, so that the result can be
/// parsed as a name list ([`crate::names::parse_list`]).
pub fn decode(s: &str) -> String {
    let d = collate::nfc(&imp::decode(s));
    let mut out = String::with_capacity(d.len());
    let mut rest = d.as_str();
    while let Some(c) = rest.chars().next() {
        let (text, n) = if rest.starts_with("---") {
            ("—", 3)
        } else if rest.starts_with("--") {
            ("–", 2)
        } else if rest.starts_with("``") {
            ("“", 2)
        } else if rest.starts_with("''") {
            ("”", 2)
        } else if c == '\\' {
            match rest[1..].chars().next() {
                Some(e @ ('&' | '%' | '$' | '#' | '_')) => {
                    out.push(e);
                    rest = &rest[2..];
                    continue;
                }
                // Another command: copied with its name, so that its
                // letters are not taken for ligatures.
                Some(n) => {
                    let len = if n.is_ascii_alphabetic() {
                        1 + rest[1..]
                            .bytes()
                            .take_while(u8::is_ascii_alphabetic)
                            .count()
                    } else {
                        1 + n.len_utf8()
                    };
                    out.push_str(&rest[..len]);
                    rest = &rest[len..];
                    continue;
                }
                None => ("\\", 1),
            }
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        };
        out.push_str(text);
        rest = &rest[n..];
    }
    out
}

/// Commands without arguments that stand for text, spelt by [`plain`].
const TEXT_COMMANDS: &[(&str, &str)] = &[
    ("TeX", "TeX"),
    ("LaTeX", "LaTeX"),
    ("LaTeXe", "LaTeX2e"),
    ("BibTeX", "BibTeX"),
    ("ldots", "…"),
    ("dots", "…"),
    ("textellipsis", "…"),
];

/// The text of a value for display and search: [`decode`]d, the logos
/// (`\TeX`, `\LaTeX`, `\LaTeXe`, `\BibTeX`) and ellipses (`\ldots`,
/// `\dots`, `\textellipsis`) spelt, a control space a space, then other
/// commands removed (their arguments stay: `\emph{Rust}` is `Rust`),
/// braces removed (`\{` and `\}` are braces), a tie (`~`) a space, white
/// space collapsed. Math (`$...$`) is copied as written.
pub fn plain(s: &str) -> String {
    let d = decode(s);
    let mut out = String::with_capacity(d.len());
    let mut chars = d.chars().peekable();
    let mut math = false;
    while let Some(c) = chars.next() {
        if math {
            out.push(c);
            if c == '$' {
                math = false;
            } else if c == '\\'
                && let Some(n) = chars.next()
            {
                out.push(n);
            }
            continue;
        }
        match c {
            '$' => {
                math = true;
                out.push(c);
            }
            '{' | '}' => {}
            '~' => out.push(' '),
            '\\' => match chars.peek().copied() {
                Some(b @ ('{' | '}')) => {
                    chars.next();
                    out.push(b);
                }
                Some(n) if n.is_ascii_alphabetic() => {
                    let mut name = String::new();
                    while let Some(c) = chars.next_if(char::is_ascii_alphabetic) {
                        name.push(c);
                    }
                    while chars.peek() == Some(&' ') {
                        chars.next();
                    }
                    if let Some(&(_, text)) = TEXT_COMMANDS.iter().find(|(n, _)| *n == name) {
                        out.push_str(text);
                    }
                }
                // `\ `, `\,`, `\/` and the like: a space or nothing.
                Some(n) => {
                    chars.next();
                    if n == ' ' || n == ',' {
                        out.push(' ');
                    }
                }
                None => {}
            },
            c if c.is_whitespace() && c != '\u{a0}' => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => out.push(c),
        }
    }
    let t = out.trim_end();
    t.to_owned()
}

/// Folds a value to ASCII for citation keys (`{author:lower}{year}` gives
/// `lamport1978`): its [`plain`] text, accents removed (`ö` is `o`),
/// special letters spelt in ASCII (`ß` is `ss`, `æ` is `ae`, `ø` is `o`,
/// `ł` is `l`, `þ` is `th`), dashes a hyphen. Only ASCII letters, digits
/// and hyphens are kept: white space, punctuation and characters without
/// an ASCII spelling (Greek, Cyrillic, CJK) are removed.
pub fn fold_key(s: &str) -> String {
    let mut out = String::new();
    for c in collate::nfd(&plain(s)).chars() {
        let spelt = match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' => {
                out.push(c);
                continue;
            }
            'ß' => "ss",
            'æ' => "ae",
            'Æ' => "AE",
            'œ' => "oe",
            'Œ' => "OE",
            'ø' => "o",
            'Ø' => "O",
            'ł' => "l",
            'Ł' => "L",
            'đ' | 'ð' => "d",
            'Đ' | 'Ð' => "D",
            'þ' => "th",
            'Þ' => "Th",
            'ı' => "i",
            'ȷ' => "j",
            'ŋ' => "ng",
            'Ŋ' => "NG",
            'ĳ' => "ij",
            'Ĳ' => "IJ",
            'ƒ' => "f",
            '\u{2010}'..='\u{2015}' | '\u{2212}' => "-",
            _ => "",
        };
        out.push_str(spelt);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding() {
        assert_eq!(decode("G{\\\"o}del--Escher"), "Gödel–Escher");
        assert_eq!(decode("a---b ``q'' \\& \\%"), "a—b “q” & %");
        assert_eq!(decode("{\\ss} \\emph{x--y}"), "{ß} \\emph{x–y}");
        assert_eq!(decode("\\textendash"), "–");
    }

    #[test]
    fn plain_text() {
        assert_eq!(
            plain("\\emph{Rust}  in\n {NASA}~et al."),
            "Rust in NASA et al."
        );
        assert_eq!(plain("{\\\"O}zg{\\\"u}r \\{x\\}"), "Özgür {x}");
        assert_eq!(plain("$\\alpha$-{B}"), "$\\alpha$-B");
        // Text commands without arguments (#78).
        assert_eq!(plain("The {\\TeX}book"), "The TeXbook");
        assert_eq!(plain("\\LaTeX\\ Companion"), "LaTeX Companion");
        assert_eq!(plain("Bach\\ldots"), "Bach…");
        assert_eq!(
            plain("\\LaTeXe{} and \\BibTeX\\dots"),
            "LaTeX2e and BibTeX…"
        );
    }

    #[test]
    fn keys() {
        assert_eq!(fold_key("{\\\"O}zg{\\\"u}r"), "Ozgur");
        assert_eq!(fold_key("Stra{\\ss}e"), "Strasse");
        assert_eq!(fold_key("Baeza-Yates"), "Baeza-Yates");
        assert_eq!(fold_key("The {\\TeX}book"), "TheTeXbook");
        assert_eq!(
            fold_key("Time, Clocks, and the {Ordering}"),
            "TimeClocksandtheOrdering"
        );
        assert_eq!(fold_key("Łukasiewicz Ærø"), "LukasiewiczAEro");
        assert_eq!(fold_key("Ελλάδα"), "");
    }
}
