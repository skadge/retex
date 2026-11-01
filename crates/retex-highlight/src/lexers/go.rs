//! Pygments' `go` lexer, as observed.
//!
//! Names (letters, digits and `_` of any script, not starting with a
//! digit) are `n+nx`, but keywords: statements (`k`), declarations
//! (`k+kd`: `func`, `type`, `struct`, `map`, `chan`, ...), `package` and
//! `import` (`k+kn`), `nil`, `true`, `false`, `iota` (`k+kc`) and the
//! predeclared types (`k+kt`). A built-in function or a type right before
//! `(` is `n+nb` (`len(x)`, `string(b)`).
//!
//! Strings (`"..."`, with `\"`, and raw strings in backquotes) are one
//! `l+s` token each; an unterminated one is an error at its quote.
//! Characters are `l+s+sc`. Numbers: decimal, octal (`0` then digits),
//! hex, floats and imaginary numbers (`l+m`; their exponents need a
//! sign); no `_`, `0b` or `0o`. Operators are `o`, but `=`, `!`, `^`, `<`
//! and `>` alone, which are punctuation (`p`) like brackets.

use crate::Token;
use crate::scan::{Scanner, is_ident, is_space};
use crate::token;

const KEYWORDS: &[&str] = &[
    "break",
    "case",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "go",
    "goto",
    "if",
    "range",
    "return",
    "select",
    "switch",
];

const DECLARATIONS: &[&str] = &[
    "chan",
    "const",
    "func",
    "interface",
    "map",
    "struct",
    "type",
    "var",
];

const TYPES: &[&str] = &[
    "any",
    "bool",
    "byte",
    "comparable",
    "complex128",
    "complex64",
    "error",
    "float",
    "float32",
    "float64",
    "int",
    "int16",
    "int32",
    "int64",
    "int8",
    "rune",
    "string",
    "uint",
    "uint16",
    "uint32",
    "uint64",
    "uint8",
    "uintptr",
];

const BUILTINS: &[&str] = &[
    "append", "cap", "clear", "close", "complex", "copy", "delete", "imag", "len", "make", "max",
    "min", "new", "panic", "print", "println", "real", "recover",
];

/// The operators of more than one character, longest first.
const OPERATORS: &[&str] = &[
    "<<=", ">>=", "&^=", "...", "<<", ">>", "<=", ">=", "&^", "+=", "-=", "*=", "/=", "%=", "&=",
    "|=", "&&", "||", "<-", "++", "--", "==", "!=", ":=",
];

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut s = Scanner::new(code, out);
    while let Some(c) = s.peek() {
        let start = s.pos;
        let rest = s.rest();
        match c {
            '\n' => s.push(token::WHITESPACE, 1),
            c if is_space(c) => {
                s.eat_while(is_space);
                s.token(token::WHITESPACE, start);
            }
            '/' if rest.starts_with("//") => {
                s.until("\n");
                s.token(token::COMMENT_SINGLE, start);
            }
            '/' if rest.starts_with("/*") && rest[2..].contains("*/") => {
                s.eat("/*");
                s.until("*/");
                s.eat("*/");
                s.token(token::COMMENT_MULTILINE, start);
            }
            // A line continuation, plain text.
            '\\' if rest.starts_with("\\\n") => s.push(token::TEXT, 1),
            '"' => match string_len(rest) {
                Some(n) => s.push(token::STRING, n),
                None => s.push(token::ERROR, 1),
            },
            '`' => match rest[1..].find('`') {
                Some(n) => s.push(token::STRING, n + 2),
                None => s.push(token::ERROR, 1),
            },
            '\'' => match char_len(rest) {
                Some(n) => s.push(token::STRING_CHAR, n),
                None => s.push(token::ERROR, 1),
            },
            '0'..='9' | '.' if number(rest).is_some() => {
                let (kind, n) = number(rest).unwrap_or((token::NUMBER, 1));
                s.push(kind, n);
            }
            c if is_ident(c) && !c.is_ascii_digit() => {
                let n = rest.find(|c| !is_ident(c)).unwrap_or(rest.len());
                let w = &rest[..n];
                let kind = if rest[n..].starts_with('(')
                    && (BUILTINS.contains(&w) || TYPES.contains(&w))
                {
                    token::NAME_BUILTIN
                } else if KEYWORDS.contains(&w) {
                    token::KEYWORD
                } else if DECLARATIONS.contains(&w) {
                    token::KEYWORD_DECLARATION
                } else if w == "package" || w == "import" {
                    token::KEYWORD_NAMESPACE
                } else if matches!(w, "nil" | "true" | "false" | "iota") {
                    token::KEYWORD_CONSTANT
                } else if TYPES.contains(&w) {
                    token::KEYWORD_TYPE
                } else {
                    token::NAME_OTHER
                };
                s.push(kind, n);
            }
            _ => {
                if let Some(op) = OPERATORS.iter().find(|op| rest.starts_with(**op)) {
                    s.push(token::OPERATOR, op.len());
                } else if matches!(c, '+' | '-' | '*' | '/' | '%' | '&' | '|' | '~') {
                    s.push(token::OPERATOR, 1);
                } else if "^<>=!()[]{}.,;:".contains(c) {
                    s.push(token::PUNCTUATION, 1);
                } else {
                    s.push(token::ERROR, c.len_utf8());
                }
            }
        }
    }
}

/// The length of the string at the start of `s` (its `"`), if it ends.
fn string_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 1;
    while i < b.len() {
        match b[i] {
            b'"' => return Some(i + 1),
            b'\\' if i + 1 < b.len() => i += 2,
            _ => i += 1,
        }
    }
    None
}

/// The length of the character literal at the start of `s` (its `'`).
fn char_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let body = if b.get(1) == Some(&b'\\') {
        let hex = |from: usize, n: usize| {
            b.len() >= from + n && b[from..from + n].iter().all(u8::is_ascii_hexdigit)
        };
        match *b.get(2)? {
            b'\'' | b'"' | b'\\' | b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v' => 2,
            b'x' if hex(3, 2) => 4,
            b'u' if hex(3, 4) => 6,
            b'U' if hex(3, 8) => 10,
            b'0'..=b'7' => {
                1 + b[2..]
                    .iter()
                    .take(3)
                    .take_while(|c| c.is_ascii_digit() && **c < b'8')
                    .count()
            }
            _ => return None,
        }
    } else {
        s[1..].chars().next()?.len_utf8()
    };
    (b.get(1 + body) == Some(&b'\'')).then_some(body + 2)
}

fn digits(s: &str) -> usize {
    s.bytes().take_while(u8::is_ascii_digit).count()
}

/// The length of an exponent at the start of `s`; with a sign only if
/// `signed`.
fn exponent(s: &str, signed: bool) -> usize {
    let b = s.as_bytes();
    if !matches!(b.first(), Some(b'e' | b'E')) {
        return 0;
    }
    let sign = usize::from(matches!(b.get(1), Some(b'+' | b'-')));
    if signed && sign == 0 {
        return 0;
    }
    let d = digits(&s[1 + sign..]);
    if d == 0 { 0 } else { 1 + sign + d }
}

/// The type and length of the number at the start of `s`.
fn number(s: &str) -> Option<(token::Tok, usize)> {
    let int = digits(s);
    // Imaginary numbers, whose exponents have a sign.
    let imag = |n: usize| (n > 0 && s[n..].starts_with('i')).then_some(n + 1);
    let point = |from: usize| from + 1 + digits(&s[from + 1..]);
    let candidates = [
        (int > 0).then_some(int),
        (int > 0 && s[int..].starts_with('.')).then(|| {
            let p = point(int);
            p + exponent(&s[p..], true)
        }),
        (int == 0 && s.starts_with('.') && digits(&s[1..]) > 0).then(|| {
            let p = point(0);
            p + exponent(&s[p..], true)
        }),
        (int > 0).then(|| {
            let e = exponent(&s[int..], true);
            if e > 0 { int + e } else { 0 }
        }),
    ];
    if let Some(n) = candidates.iter().flatten().find_map(|&n| imag(n)) {
        return Some((token::NUMBER, n));
    }
    // Floats.
    if int > 0 && s[int..].starts_with('.') {
        let p = point(int);
        let frac = p - int - 1;
        let e = if frac > 0 {
            exponent(&s[p..], false)
        } else {
            0
        };
        return Some((token::NUMBER_FLOAT, p + e));
    }
    if int == 0 && s.starts_with('.') {
        let d = digits(&s[1..]);
        if d == 0 {
            return None;
        }
        return Some((token::NUMBER_FLOAT, 1 + d + exponent(&s[1 + d..], false)));
    }
    if int > 0 {
        let e = exponent(&s[int..], false);
        if e > 0 {
            return Some((token::NUMBER_FLOAT, int + e));
        }
    }
    let b = s.as_bytes();
    if b.len() > 2 && b[0] == b'0' && matches!(b[1], b'x' | b'X') && b[2].is_ascii_hexdigit() {
        let n = b[2..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        return Some((token::NUMBER_HEX, 2 + n));
    }
    if b.first() == Some(&b'0') {
        let n = b[1..]
            .iter()
            .take_while(|c| (b'0'..=b'7').contains(c))
            .count();
        return Some(if n > 0 {
            (token::NUMBER_OCT, 1 + n)
        } else {
            (token::NUMBER_INTEGER, 1)
        });
    }
    (int > 0).then_some((token::NUMBER_INTEGER, int))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(number("1.5i"), Some((token::NUMBER, 4)));
        assert_eq!(number("1e5i"), Some((token::NUMBER_FLOAT, 3)));
        assert_eq!(number("08"), Some((token::NUMBER_INTEGER, 1)));
        assert_eq!(number("1.e5"), Some((token::NUMBER_FLOAT, 2)));
    }

    #[test]
    fn builtins() {
        let mut out = Vec::new();
        lex("len(x) len", &mut out);
        assert_eq!(out[0].kind, token::NAME_BUILTIN);
        assert_eq!(out.last().map(|t| t.kind), Some(token::NAME_OTHER));
    }
}
