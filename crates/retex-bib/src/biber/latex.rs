//! LaTeX in field values to Unicode (biber decodes its data sources), and
//! back (`--output-safechars`, `texencoding=ascii`).
//!
//! The tables are retex's own, from the LaTeX macros of the standard
//! encodings (accents, letters, text symbols); what biber does with them
//! was checked by running it. Accents compose with their argument (one
//! character, braced or not) and lose the braces of a group they fill
//! (`{\"o}` is `ö`); letters keep them (`{\ss}` is `{ß}`) and eat a
//! following `{}` or spaces, as TeX does after a control word.

use crate::collate;

/// Accent macros and their combining characters.
const ACCENTS: &[(&str, char)] = &[
    ("`", '\u{300}'),
    ("'", '\u{301}'),
    ("^", '\u{302}'),
    ("~", '\u{303}'),
    ("=", '\u{304}'),
    ("u", '\u{306}'),
    (".", '\u{307}'),
    ("\"", '\u{308}'),
    ("r", '\u{30A}'),
    ("H", '\u{30B}'),
    ("v", '\u{30C}'),
    ("G", '\u{30F}'),
    ("d", '\u{323}'),
    ("c", '\u{327}'),
    ("k", '\u{328}'),
    ("b", '\u{331}'),
];

/// Letter macros (eat `{}` and spaces after them).
const LETTERS: &[(&str, char)] = &[
    ("i", 'ı'),
    ("j", 'ȷ'),
    ("l", 'ł'),
    ("L", 'Ł'),
    ("o", 'ø'),
    ("O", 'Ø'),
    ("ae", 'æ'),
    ("AE", 'Æ'),
    ("oe", 'œ'),
    ("OE", 'Œ'),
    ("aa", 'å'),
    ("AA", 'Å'),
    ("ss", 'ß'),
    ("dh", 'ð'),
    ("DH", 'Ð'),
    ("th", 'þ'),
    ("TH", 'Þ'),
    ("ng", 'ŋ'),
    ("NG", 'Ŋ'),
    ("dj", 'đ'),
    ("DJ", 'Đ'),
    ("ij", 'ĳ'),
    ("IJ", 'Ĳ'),
    ("textflorin", 'ƒ'),
];

/// Symbol macros (eat spaces after them, not `{}`).
const SYMBOLS: &[(&str, char)] = &[
    ("textquotedblleft", '“'),
    ("textquotedblright", '”'),
    ("textquoteleft", '‘'),
    ("textquoteright", '’'),
    ("textendash", '–'),
    ("textemdash", '—'),
    ("S", '§'),
    ("P", '¶'),
    ("copyright", '©'),
    ("pounds", '£'),
    ("dag", '†'),
    ("ddag", '‡'),
    ("textregistered", '®'),
    ("textdegree", '°'),
    ("guillemotleft", '«'),
    ("guillemotright", '»'),
    ("guilsinglleft", '‹'),
    ("guilsinglright", '›'),
    ("textless", '<'),
    ("textgreater", '>'),
    ("textbullet", '•'),
    ("textperiodcentered", '·'),
    ("textexclamdown", '¡'),
    ("textquestiondown", '¿'),
    ("textsection", '§'),
    ("textparagraph", '¶'),
    ("textcopyright", '©'),
    ("textsterling", '£'),
    ("textdollar", '$'),
    ("textyen", '¥'),
    ("textcent", '¢'),
    ("textonehalf", '½'),
    ("textonequarter", '¼'),
    ("textthreequarters", '¾'),
    ("textbar", '|'),
    ("textordfeminine", 'ª'),
    ("textordmasculine", 'º'),
    ("textcurrency", '¤'),
    ("textbrokenbar", '¦'),
    ("texttwosuperior", '²'),
    ("textthreesuperior", '³'),
    ("textonesuperior", '¹'),
    ("textreferencemark", '※'),
    ("textinterrobang", '‽'),
    ("textpertenthousand", '‱'),
    ("textperthousand", '‰'),
    ("quotedblbase", '„'),
    ("quotesinglbase", '‚'),
    ("textquotedbl", '"'),
    ("textquotesingle", '\''),
    ("textasteriskcentered", '*'),
    ("textminus", '−'),
    ("nobreakspace", '\u{a0}'),
];

fn accent_mark(name: &str) -> Option<char> {
    ACCENTS.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

/// Decodes the LaTeX of a field value.
pub(crate) fn decode(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        // `{\"o}`: an accent filling a group loses the braces.
        if c[i] == '{'
            && c.get(i + 1) == Some(&'\\')
            && let Some((text, end)) = accent_at(&c, i + 1)
            && c.get(end) == Some(&'}')
        {
            out.push_str(&text);
            i = end + 1;
            continue;
        }
        if c[i] == '\\' {
            if let Some((text, end)) = accent_at(&c, i) {
                out.push_str(&text);
                i = end;
                continue;
            }
            let (name, end) = control_word(&c, i + 1);
            if !name.is_empty() {
                if let Some(&(_, ch)) = LETTERS.iter().find(|(n, _)| *n == name) {
                    out.push(ch);
                    i = skip_after_word(&c, end, true);
                    continue;
                }
                if let Some(&(_, ch)) = SYMBOLS.iter().find(|(n, _)| *n == name) {
                    out.push(ch);
                    i = skip_after_word(&c, end, false);
                    continue;
                }
            }
            // `\ ` after a letter is a space.
            if c.get(i + 1) == Some(&' ') && out.ends_with(|ch: char| !ch.is_ascii()) {
                out.push(' ');
                i += 2;
                continue;
            }
            // Anything else stays, with its name.
            out.push('\\');
            if name.is_empty() {
                if let Some(&n) = c.get(i + 1) {
                    out.push(n);
                    i += 2;
                } else {
                    i += 1;
                }
            } else {
                out.push_str(&name);
                i = end;
            }
            continue;
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

/// A control word's name (letters) from `i`, and the position after it.
fn control_word(c: &[char], i: usize) -> (String, usize) {
    let mut j = i;
    while j < c.len() && c[j].is_ascii_alphabetic() {
        j += 1;
    }
    (c[i..j].iter().collect(), j)
}

/// After a letter or symbol macro: its spaces, and for letters `{}`.
fn skip_after_word(c: &[char], mut i: usize, eat_group: bool) -> usize {
    if eat_group && c.get(i) == Some(&'{') && c.get(i + 1) == Some(&'}') {
        return i + 2;
    }
    while c.get(i).is_some_and(|ch| *ch == ' ') {
        i += 1;
    }
    i
}

/// An accent command at `i` (its backslash) and its argument: the
/// composed text and the position after.
fn accent_at(c: &[char], i: usize) -> Option<(String, usize)> {
    let first = *c.get(i + 1)?;
    let (mark, mut j) = if first.is_ascii_alphabetic() {
        let (name, end) = control_word(c, i + 1);
        (accent_mark(&name)?, end)
    } else {
        (accent_mark(&first.to_string())?, i + 2)
    };
    while c.get(j) == Some(&' ') {
        j += 1;
    }
    // The argument: a braced character, a letter macro, a character.
    let (base, end) = if c.get(j) == Some(&'{') {
        let (b, k) = accent_arg(c, j + 1)?;
        if c.get(k) != Some(&'}') {
            return None;
        }
        (b, k + 1)
    } else {
        accent_arg(c, j)?
    };
    Some((compose_accent(&base, mark), end))
}

/// One character, or a letter macro (`\i`, `\AA`), as an accent's
/// argument.
fn accent_arg(c: &[char], j: usize) -> Option<(String, usize)> {
    let ch = *c.get(j)?;
    if ch == '\\' {
        let (name, end) = control_word(c, j + 1);
        let &(_, l) = LETTERS.iter().find(|(n, _)| *n == name)?;
        return Some((l.to_string(), end));
    }
    if ch == '{' || ch == '}' || ch == ' ' {
        return None;
    }
    Some((ch.to_string(), j + 1))
}

/// A base and an accent, precomposed when Unicode has the character (an
/// acute or grave on a dotless i makes an accented i).
fn compose_accent(base: &str, mark: char) -> String {
    let base = match (base, mark) {
        ("ı", '\u{301}' | '\u{300}') => "i",
        ("ȷ", '\u{301}' | '\u{300}') => "j",
        _ => base,
    };
    let mut s = base.to_owned();
    s.push(mark);
    collate::nfc(&s)
}

/// Encodes for a `.bbl` file in safe characters: accented letters as
/// accent commands, special letters and symbols as macros. With `ascii`,
/// characters without a macro are written `\x{hex}`.
pub(crate) fn encode(s: &str, ascii: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = crate::collate::nfd(s).chars().collect();
    let is_mark = |c: char| ACCENTS.iter().any(|(_, a)| *a == c);
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        let mut j = i + 1;
        while j < chars.len() && is_mark(chars[j]) {
            j += 1;
        }
        let marks = &chars[i + 1..j];
        // The base: ASCII, a letter macro, a symbol macro.
        let base: Option<String> = if ch.is_ascii() {
            Some(ch.to_string())
        } else if let Some(&(name, _)) = LETTERS
            .iter()
            .find(|(n, c)| *c == ch && !matches!(*n, "aa" | "AA" | "textflorin"))
        {
            Some(format!("\\{name}{{}}"))
        } else if marks.is_empty()
            && let Some(&(name, _)) = SYMBOLS.iter().find(|(_, c)| *c == ch)
        {
            Some(format!("\\{name}{{}}"))
        } else {
            None
        };
        match (ch, base) {
            ('—', _) if marks.is_empty() => out.push_str("---"),
            ('–', _) if marks.is_empty() => out.push_str("--"),
            (_, Some(mut inner)) => {
                for m in marks {
                    let (name, _) = ACCENTS.iter().find(|(_, a)| a == m).unwrap();
                    inner = format!("\\{name}{{{inner}}}");
                }
                out.push_str(&inner);
            }
            (_, None) => {
                let cluster: String = chars[i..j].iter().collect();
                let composed = crate::collate::nfc(&cluster);
                if ascii {
                    for c in composed.chars() {
                        out.push_str(&format!("\\x{{{:x}}}", c as u32));
                    }
                } else {
                    out.push_str(&composed);
                }
            }
        }
        i = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_and_letters() {
        assert_eq!(decode(r#"{\'E}t{\'e} {\`a} M{\"u}ller"#), "Été à Müller");
        assert_eq!(decode(r"S{\o}ren {\ss} \ss{} \o x"), "S{ø}ren {ß} ß øx");
        assert_eq!(decode(r"\'{\i} {\'Et} \'{Et}"), r"í {Ét} \'{Et}");
        assert_eq!(decode(r"\textquotedblleft{}x \S 5"), "“{}x §5");
        assert_eq!(decode(r"\TeX{} \textbf{x} \&"), r"\TeX{} \textbf{x} \&");
    }

    #[test]
    fn encoding_back() {
        assert_eq!(
            encode("Été ß Ødegård", false),
            r"\'{E}t\'{e} \ss{} \O{}deg\r{a}rd"
        );
        assert_eq!(encode("∑", true), r"\x{2211}");
    }
}
