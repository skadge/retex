//! A character scanner for the lexers.

use crate::Token;
use crate::token::Tok;

/// Scans `src` from byte offset `pos`, pushing tokens to `out`.
pub struct Scanner<'a, 'o> {
    pub src: &'a str,
    pub pos: usize,
    pub out: &'o mut Vec<Token<'a>>,
}

impl<'a, 'o> Scanner<'a, 'o> {
    pub fn new(src: &'a str, out: &'o mut Vec<Token<'a>>) -> Scanner<'a, 'o> {
        Scanner { src, pos: 0, out }
    }

    pub fn done(&self) -> bool {
        self.pos >= self.src.len()
    }

    /// The text not scanned yet.
    pub fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    pub fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// The character `n` characters ahead (`peek_nth(0)` is `peek()`).
    pub fn peek_nth(&self, n: usize) -> Option<char> {
        self.rest().chars().nth(n)
    }

    /// The character before the current position.
    pub fn prev(&self) -> Option<char> {
        self.src[..self.pos].chars().next_back()
    }

    pub fn starts_with(&self, s: &str) -> bool {
        self.rest().starts_with(s)
    }

    /// Moves past one character.
    pub fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    /// Moves past `s` if the text starts with it.
    pub fn eat(&mut self, s: &str) -> bool {
        if self.starts_with(s) {
            self.pos += s.len();
            true
        } else {
            false
        }
    }

    /// Moves past one character if `f` accepts it.
    pub fn eat_if(&mut self, f: impl Fn(char) -> bool) -> bool {
        match self.peek() {
            Some(c) if f(c) => {
                self.pos += c.len_utf8();
                true
            }
            _ => false,
        }
    }

    /// Moves past the characters `f` accepts; returns how many bytes.
    pub fn eat_while(&mut self, f: impl Fn(char) -> bool) -> usize {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if !f(c) {
                break;
            }
            self.pos += c.len_utf8();
        }
        self.pos - start
    }

    /// Moves up to (not past) the first occurrence of `s`, or to the end;
    /// whether `s` was found.
    pub fn until(&mut self, s: &str) -> bool {
        match self.rest().find(s) {
            Some(i) => {
                self.pos += i;
                true
            }
            None => {
                self.pos = self.src.len();
                false
            }
        }
    }

    /// Pushes the text from `start` to the current position as a token.
    pub fn token(&mut self, kind: Tok, start: usize) {
        if start < self.pos {
            self.out.push(Token::new(kind, &self.src[start..self.pos]));
        }
    }

    /// Pushes text `s` (the next text) as a token and moves past it.
    pub fn push(&mut self, kind: Tok, len: usize) {
        let start = self.pos;
        self.pos += len;
        self.token(kind, start);
    }
}

pub fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

pub fn is_ident(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// Whether `c` is whitespace as Pygments' regular expressions see it
/// (`\s`: also the separators U+001C to U+001F).
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// The length in bytes of the ASCII identifier at the start of `s`: a
/// letter or `_`, then letters, digits and `_` of any script (`\w`).
pub fn ascii_ident_len(s: &str) -> usize {
    match s.chars().next() {
        Some(c) if c == '_' || c.is_ascii_alphabetic() => {
            1 + s[1..].find(|c| !is_ident(c)).unwrap_or(s.len() - 1)
        }
        _ => 0,
    }
}

/// Whether `c` is a digit for Pygments' regular expressions (`\d` of
/// Python): a decimal digit of Unicode (general category `Nd`, which comes
/// in runs of ten from a zero; the zeros of Unicode 15.1, as Python 3.13
/// reports them).
pub fn is_digit(c: char) -> bool {
    const ZEROS: [u32; 68] = [
        0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
        0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
        0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
        0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
        0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60,
        0x16AC0, 0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0,
        0x1E950, 0x1FBF0,
    ];
    let c = c as u32;
    let i = ZEROS.partition_point(|&z| z <= c);
    i > 0 && c - ZEROS[i - 1] < 10
}

/// Whether there is a word boundary (`\b`) between `a` and `b`, the
/// characters before and after (`None` at the ends of the text).
pub fn is_boundary(a: Option<char>, b: Option<char>) -> bool {
    a.is_some_and(is_ident) != b.is_some_and(is_ident)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanning() {
        let mut out = Vec::new();
        let mut s = Scanner::new("abc  déf", &mut out);
        let start = s.pos;
        s.eat_while(is_ident);
        s.token(crate::token::NAME, start);
        assert_eq!(s.eat_while(char::is_whitespace), 2);
        assert_eq!(s.peek_nth(1), Some('é'));
        assert!(!s.until("x"));
        assert!(s.done());
        assert_eq!(out[0].text, "abc");
    }
}
