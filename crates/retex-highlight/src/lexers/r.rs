//! Pygments' `splus` lexer (R and S, aliases `s` and `r`), as observed
//! with `tools/minted/tok.py`.
//!
//! **Whitespace and comments.** Runs of whitespace (newlines included)
//! are one `Text.Whitespace` token each; a comment runs from `#` to the
//! end of the line (`#'` roxygen comments too) and is `Comment.Single`.
//!
//! **Names.** A name starts with an ASCII letter and goes on with letters,
//! digits, `_` (of any script) and `.`; or it starts with `.`, followed by
//! an ASCII letter, `_` or `.` and then the same, or it is a lone `.`
//! (before a digit, a space, ...: `.5` is the name `.` and the number
//! `5`). A name in backquotes (`` `a b` ``, with `\` escaping any
//! character but a newline, newlines allowed) is a name too; a backquote
//! that does not end is plain text. A name followed by whitespace (of
//! any length, newlines included) and `(` is a function (`Name.Function`,
//! with the whitespace in the token).
//!
//! Whole names (not followed by a letter, digit, `_` or `.`) are
//! keywords: `if`, `else`, `for`, `while`, `repeat`, `break`, `next`,
//! `function`, `return`, `switch` and `in` are `Keyword.Reserved`, and
//! `TRUE`, `FALSE`, `NULL`, `NA` (and its typed versions), `Inf`, `NaN`,
//! `pi`, `letters`, `LETTERS`, `...` and `..1` (ASCII digits) are
//! `Keyword.Constant`, even before `(`. `T` and `F` not followed by a
//! letter, digit or `_` (a `.` may follow: `T.x` is `T` and the name
//! `.x`) are `Name.Builtin.Pseudo`. Other words, such as `library` or
//! `c`, are plain names (or functions, before `(`).
//!
//! **Numbers.** `Literal.Number`: an optional sign, then digits with an
//! optional fraction (`1`, `1.5`, but `1.` is `1` and the name `.`) or a
//! `.` with optional digits (only after a sign, since a `.` alone is a
//! name: `-.5`, even `+.`), an optional exponent (`e`, an optional sign,
//! digits) and an optional `L` or `i`. The sign is part of the number
//! wherever it is (`x-1` is `x` and `-1`), but before `(`, a name or
//! whitespace. Hexadecimal numbers (`0x1F`, with an optional binary
//! exponent `p3` without sign, and an optional `L` or `i`) are
//! `Literal.Number.Hex`, without sign. Digits are ASCII.
//!
//! **Operators.** `<<-`, `->>`, `:::`, `<-`, `->`, `::`, `==`, `!=`,
//! `<=`, `>=`, `&&`, `||`, `|>`, a `%` and all up to the next `%` (across
//! lines; a `%` without a next one is plain text), and one of
//! `<>=!&|+-*/^?:@$~` are `Operator` (`**` is two). `[[`, `]]`, other
//! brackets, `,` and `;` are `Punctuation`. Any other character (`_`,
//! `\`, letters that do not start a name) is plain `Text`, one by one.
//!
//! **Strings.** A `"` or `'` is a `Literal.String` token, then the
//! string up to its closing quote is another (any characters, newlines
//! included, `\` escaping any character but a newline). If the string
//! does not end from there (no closing quote, or a `\` before a newline
//! comes first), its next character is an `Error` and the string goes on
//! from the next one, but at a newline, which is `Text.Whitespace` and
//! ends the string. There are no raw strings: `r"(x)"` is the name `r`
//! and a string.

use crate::Token;
use crate::scan::{Scanner, is_ident, is_space};
use crate::token::{self, Tok};

/// The reserved words, `Keyword.Reserved`.
const KEYWORDS: &[&str] = &[
    "break", "else", "for", "function", "if", "in", "next", "repeat", "return", "switch", "while",
];

/// The constants, `Keyword.Constant` (with `...` and `..1`).
const CONSTANTS: &[&str] = &[
    "FALSE",
    "Inf",
    "LETTERS",
    "NA",
    "NA_character_",
    "NA_complex_",
    "NA_integer_",
    "NA_real_",
    "NULL",
    "NaN",
    "TRUE",
    "letters",
    "pi",
];

/// The operators of more than one character (but `%...%`), longest
/// first.
const OPERATORS: &[&str] = &[
    "<<-", "->>", ":::", "<-", "->", "::", "==", "!=", "<=", ">=", "&&", "||", "|>",
];

/// The positions from which a quoted text (a string's rest or a name in
/// backquotes) is known not to end, by quote: the cache that keeps
/// strings that do not end linear in time (each of their characters
/// tries the string again from there).
#[derive(Default)]
struct Fails {
    by_quote: [Vec<bool>; 3],
}

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut s = Scanner::new(code, out);
    let mut fails = Fails::default();
    while let Some(c) = s.peek() {
        let start = s.pos;
        let rest = s.rest();
        match c {
            '#' => {
                s.until("\n");
                s.token(token::COMMENT_SINGLE, start);
            }
            c if is_space(c) => {
                s.eat_while(is_space);
                s.token(token::WHITESPACE, start);
            }
            '"' | '\'' => {
                s.push(token::STRING, 1);
                string(&mut s, c as u8, &mut fails);
            }
            _ => {
                if let Some(n) = name_len(code, start, &mut fails) {
                    word(&mut s, n);
                } else if let Some((kind, n)) = number(rest) {
                    s.push(kind, n);
                } else if c == '%' {
                    match rest[1..].find('%') {
                        Some(i) => s.push(token::OPERATOR, i + 2),
                        None => s.push(token::TEXT, 1),
                    }
                } else if let Some(op) = OPERATORS.iter().find(|op| rest.starts_with(**op)) {
                    s.push(token::OPERATOR, op.len());
                } else if "<>=!&|+-*/^?:@$~".contains(c) {
                    s.push(token::OPERATOR, 1);
                } else if rest.starts_with("[[") || rest.starts_with("]]") {
                    s.push(token::PUNCTUATION, 2);
                } else if "()[]{},;".contains(c) {
                    s.push(token::PUNCTUATION, 1);
                } else {
                    s.push(token::TEXT, c.len_utf8());
                }
            }
        }
    }
}

/// Pushes the name of `n` bytes at the scanner's position: a keyword, a
/// constant, `T` or `F`, a function or a plain name.
fn word(s: &mut Scanner, n: usize) {
    let rest = s.rest();
    let w = &rest[..n];
    let kind = if KEYWORDS.contains(&w) {
        token::KEYWORD_RESERVED
    } else if CONSTANTS.contains(&w)
        || w == "..."
        || (w.len() > 2 && w.starts_with("..") && w[2..].bytes().all(|b| b.is_ascii_digit()))
    {
        token::KEYWORD_CONSTANT
    } else if (w.starts_with('T') || w.starts_with('F')) && !rest[1..].starts_with(is_ident) {
        // `T.x`: `T`, then the name `.x`.
        s.push(token::NAME_BUILTIN_PSEUDO, 1);
        return;
    } else {
        let space = rest[n..].find(|c| !is_space(c)).unwrap_or(rest.len() - n);
        if rest[n + space..].starts_with('(') {
            s.push(token::NAME_FUNCTION, n + space);
            return;
        }
        token::NAME
    };
    s.push(kind, n);
}

fn is_name_char(c: char) -> bool {
    is_ident(c) || c == '.'
}

/// The length of the name at byte `at` of `code`, if one starts there.
fn name_len(code: &str, at: usize, fails: &mut Fails) -> Option<usize> {
    let rest = &code[at..];
    let mut chars = rest.chars();
    let tail = |from: usize| {
        from + rest[from..]
            .find(|c| !is_name_char(c))
            .unwrap_or(rest.len() - from)
    };
    match chars.next()? {
        c if c.is_ascii_alphabetic() => Some(tail(1)),
        '.' => match chars.next() {
            Some(c) if c.is_ascii_alphabetic() || c == '_' || c == '.' => Some(tail(2)),
            _ => Some(1),
        },
        '`' => quoted(code, at + 1, b'`', fails).map(|end| end - at),
        _ => None,
    }
}

/// Lexes the rest of a string of quote `q`, after its opening quote.
fn string(s: &mut Scanner, q: u8, fails: &mut Fails) {
    while let Some(c) = s.peek() {
        if let Some(end) = quoted(s.src, s.pos, q, fails) {
            s.push(token::STRING, end - s.pos);
            return;
        }
        if c == '\n' {
            s.push(token::WHITESPACE, 1);
            return;
        }
        s.push(token::ERROR, c.len_utf8());
    }
}

/// The end (after the closing quote `q`) of the quoted text that starts
/// at byte `from` of `code`, if it ends: up to the first `q`, with `\`
/// escaping any character but a newline.
fn quoted(code: &str, from: usize, q: u8, fails: &mut Fails) -> Option<usize> {
    let b = code.as_bytes();
    let known = &mut fails.by_quote[match q {
        b'"' => 0,
        b'\'' => 1,
        _ => 2,
    }];
    // The step from `i`: the end, the next position, or a failure.
    let step = |i: usize| -> Result<usize, Option<usize>> {
        match b.get(i) {
            Some(&c) if c == q => Err(Some(i + 1)),
            Some(b'\\') => match b.get(i + 1) {
                Some(&c) if c != b'\n' => Ok(i + 2),
                _ => Err(None),
            },
            Some(_) => Ok(i + 1),
            None => Err(None),
        }
    };
    let mut i = from;
    let result = loop {
        if known.get(i) == Some(&true) {
            break None;
        }
        match step(i) {
            Ok(next) => i = next,
            Err(r) => break r,
        }
    };
    if result.is_none() {
        // Every position on the way fails too.
        if known.is_empty() {
            known.resize(b.len() + 1, false);
        }
        let mut i = from;
        while !known[i] {
            known[i] = true;
            match step(i) {
                Ok(next) => i = next,
                Err(_) => break,
            }
        }
    }
    result
}

/// The type and length of the number at the start of `s`.
fn number(s: &str) -> Option<(Tok, usize)> {
    let b = s.as_bytes();
    let digits = |from: usize| {
        b[from.min(b.len())..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let suffix = |at: usize| usize::from(matches!(b.get(at), Some(b'L' | b'i')));
    // Hexadecimal, with a binary exponent.
    if b.len() > 2 && b[0] == b'0' && matches!(b[1], b'x' | b'X') && b[2].is_ascii_hexdigit() {
        let mut n = 2 + b[2..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        if matches!(b.get(n), Some(b'p' | b'P')) && digits(n + 1) > 0 {
            n += 1 + digits(n + 1);
        }
        return Some((token::NUMBER_HEX, n + suffix(n)));
    }
    let sign = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let int = digits(sign);
    let mut n = sign + int;
    if int > 0 {
        if b.get(n) == Some(&b'.') && digits(n + 1) > 0 {
            n += 1 + digits(n + 1);
        }
    } else if sign == 1 && b.get(1) == Some(&b'.') {
        n += 1 + digits(2);
    } else {
        return None;
    }
    if matches!(b.get(n), Some(b'e' | b'E')) {
        let esign = usize::from(matches!(b.get(n + 1), Some(b'+' | b'-')));
        let e = digits(n + 1 + esign);
        if e > 0 {
            n += 1 + esign + e;
        }
    }
    Some((token::NUMBER, n + suffix(n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(code: &str) -> Vec<(Tok, String)> {
        let mut out = Vec::new();
        lex(code, &mut out);
        out.into_iter()
            .map(|t| (t.kind, t.text.into_owned()))
            .collect()
    }

    #[test]
    fn numbers() {
        assert_eq!(number("1.5e-3L"), Some((token::NUMBER, 7)));
        assert_eq!(number("2."), Some((token::NUMBER, 1)));
        assert_eq!(number("+.e3"), Some((token::NUMBER, 4)));
        assert_eq!(number("0xAp1i"), Some((token::NUMBER_HEX, 6)));
        assert_eq!(number("+0x1"), Some((token::NUMBER, 2)));
        assert_eq!(number(".5"), None);
    }

    #[test]
    fn names() {
        let k = kinds("T.x f (1) ..1 ...x");
        assert_eq!(k[0], (token::NAME_BUILTIN_PSEUDO, "T".into()));
        assert_eq!(k[1], (token::NAME, ".x".into()));
        assert_eq!(k[3], (token::NAME_FUNCTION, "f ".into()));
        assert!(k.contains(&(token::KEYWORD_CONSTANT, "..1".into())));
        assert!(k.contains(&(token::NAME, "...x".into())));
    }

    /// A string that does not end: an error for each character up to
    /// the newline, in linear time.
    #[test]
    fn unterminated() {
        let k = kinds("\"ab\nx");
        assert_eq!(k[1], (token::ERROR, "a".into()));
        assert_eq!(k[3], (token::WHITESPACE, "\n".into()));
        let long = format!("\"{}\n", "a\\".repeat(200_000));
        let mut out = Vec::new();
        lex(&long, &mut out);
        assert_eq!(out.len(), 400_002);
        let long = format!("`{}\\\n", "\\`".repeat(200_000));
        lex(&long, &mut out);
    }
}
