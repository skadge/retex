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
