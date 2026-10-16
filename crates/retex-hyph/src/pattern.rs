//! Parsing of hyphenation patterns.
//!
//! LuaTeX accepts the same syntax from `\patterns` (after expansion and
//! conversion to a string) and from `lang.patterns`: patterns are separated
//! by white space (space, tab, line feed, carriage return, form feed). In a
//! pattern, an ASCII digit sets the inter-letter value at the current
//! position; any other character is a letter. Observed details:
//!
//! * Several digits in a row: the last one wins (`a12b` is stored as `a2b`).
//! * A zero digit is the same as no digit (`a0b` is stored as `ab`).
//! * Letters are taken literally: no lowercasing and no `\lccode` or
//!   `\hjcode` mapping happens when patterns are loaded, at the TeX level or
//!   from Lua. A pattern `A1B` therefore only matches words whose hj-mapped
//!   letters are `A` and `B`.
//! * `.` is an ordinary letter. The word is surrounded by `.` before
//!   matching, which is what makes `.ab1c` match at the start of a word. A
//!   word letter whose hj code is `.` would match a `.` in a pattern too.
//! * A pattern without letters (`1`, `12`) is accepted but has no effect.
//!
//! This is Liang's scheme (Liang 1983; *TeX: The Program* §919–§923) with
//! LuaTeX's Unicode letters.

/// A parsed pattern: its letters and the `letters.len() + 1` values between
/// (and around) them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pattern {
    pub(crate) letters: Vec<u32>,
    pub(crate) values: Vec<u8>,
}

/// Returns true for the characters that separate patterns and exceptions.
pub(crate) fn is_separator(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

/// Parses one white-space-free pattern token.
pub(crate) fn parse_pattern(token: &str) -> Pattern {
    let mut letters = Vec::with_capacity(token.len());
    let mut values = vec![0u8];
    for c in token.chars() {
        if let Some(d) = c.to_digit(10) {
            if let Some(last) = values.last_mut() {
                *last = d as u8;
            }
        } else {
            letters.push(c as u32);
            values.push(0);
        }
    }
    Pattern { letters, values }
}

/// Renders a pattern the way LuaTeX reports it from `lang.patterns(l)`:
/// non-zero digits only.
pub(crate) fn render_pattern(letters: &[u32], values: &[u8], out: &mut String) {
    for (i, &v) in values.iter().enumerate() {
        if v > 0 {
            out.push(char::from(b'0' + v.min(9)));
        }
        if let Some(&c) = letters.get(i) {
            out.push(char::from_u32(c).unwrap_or(char::REPLACEMENT_CHARACTER));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(s: &str) -> String {
        let p = parse_pattern(s);
        let mut out = String::new();
        render_pattern(&p.letters, &p.values, &mut out);
        out
    }

    #[test]
    fn digits_and_letters() {
        let p = parse_pattern(".ach4");
        assert_eq!(
            p.letters,
            vec!['.' as u32, 'a' as u32, 'c' as u32, 'h' as u32]
        );
        assert_eq!(p.values, vec![0, 0, 0, 0, 4]);
    }

    #[test]
    fn rendering_matches_luatex() {
        assert_eq!(rt("a12b"), "a2b");
        assert_eq!(rt("a0b0c"), "abc");
        assert_eq!(rt("12"), "2");
        assert_eq!(rt("1𝔄"), "1𝔄");
        assert_eq!(rt("a.1b"), "a.1b");
    }
}
