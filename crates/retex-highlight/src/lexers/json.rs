//! Pygments' `json` lexer.
//!
//! As observed with `tools/minted/tok.py`, it reads characters, not a
//! grammar:
//!
//! * A string (`"`, escapes kept, newlines allowed) is a key (`n+nt`) if
//!   the next thing other than whitespace, comments and other strings is
//!   a `:` (`"a" "b": 1` makes both keys), else a value (`l+s+s2`). A
//!   string without its closing quote is an error up to the end.
//! * A number is a run of `-+.eE` and digits starting with `-` or a
//!   digit: `l+m+mf` if it has one of `.eE+`, else `l+m+mi` (`--1` and
//!   `1.2.3` are numbers too).
//! * A constant (`k+kc`) is a run of the letters of `true`, `false` and
//!   `null` starting with `t`, `f` or `n` (`nan` and `tru` are constants).
//! * `{}[],:` are punctuation, consecutive ones in one token, a `:`
//!   starting a new one; whitespace is spaces, tabs and newlines; there
//!   are `//` and `/* */` comments (an unterminated one is an error up to
//!   the end). Any other character is an error of its own.

use crate::Token;
use crate::scan::Scanner;
use crate::token::{self, Tok};

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut s = Scanner::new(code, out);
    // The strings, whitespace and comments since a string, whose type
    // the next other thing decides: (start, end, type; `None` for a
    // string).
    let mut queue: Vec<(usize, usize, Option<Tok>)> = Vec::new();
    fn flush<'a>(
        s: &mut Scanner<'a, '_>,
        queue: &mut Vec<(usize, usize, Option<Tok>)>,
        string: Tok,
    ) {
        for (a, b, kind) in queue.drain(..) {
            s.out.push(Token::new(kind.unwrap_or(string), &s.src[a..b]));
        }
    }
    while let Some(c) = s.peek() {
        let start = s.pos;
        let rest = s.rest();
        // Whitespace, comments and strings wait in the queue after a
        // string.
        let queued = match c {
            ' ' | '\t' | '\n' | '\r' => {
                s.eat_while(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
                Some(Some(token::WHITESPACE))
            }
            '/' if rest.starts_with("//") => {
                s.pos += rest.find('\n').unwrap_or(rest.len());
                Some(Some(token::COMMENT_SINGLE))
            }
            '/' if rest.starts_with("/*") && rest[2..].contains("*/") => {
                s.pos += rest[2..].find("*/").unwrap_or(0) + 4;
                Some(Some(token::COMMENT_MULTILINE))
            }
            '"' => string_len(rest).map(|n| {
                s.pos += n;
                None
            }),
            _ => None,
        };
        if let Some(kind) = queued {
            if let (true, Some(kind)) = (queue.is_empty(), kind) {
                s.token(kind, start);
            } else {
                queue.push((start, s.pos, kind));
            }
            continue;
        }
        flush(
            &mut s,
            &mut queue,
            if c == ':' {
                token::NAME_TAG
            } else {
                token::STRING_DOUBLE
            },
        );
        match c {
            '{' | '}' | '[' | ']' | ',' | ':' => {
                s.bump();
                s.eat_while(|c| matches!(c, '{' | '}' | '[' | ']' | ','));
                s.token(token::PUNCTUATION, start);
            }
            '-' | '0'..='9' => {
                s.eat_while(|c| matches!(c, '-' | '+' | '.' | 'e' | 'E' | '0'..='9'));
                let float = s.src[start..s.pos].contains(['+', '.', 'e', 'E']);
                s.token(
                    if float {
                        token::NUMBER_FLOAT
                    } else {
                        token::NUMBER_INTEGER
                    },
                    start,
                );
            }
            't' | 'f' | 'n' => {
                s.eat_while(|c| "truefalsn".contains(c));
                s.token(token::KEYWORD_CONSTANT, start);
            }
            // An unterminated string or comment.
            '"' | '/' if c == '"' || rest.starts_with("/*") => {
                s.pos = s.src.len();
                s.token(token::ERROR, start);
            }
            _ => {
                s.bump();
                s.token(token::ERROR, start);
            }
        }
    }
    flush(&mut s, &mut queue, token::STRING_DOUBLE);
}

/// The length of the string at the start of `s` (at a `"`), if it ends.
fn string_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}
