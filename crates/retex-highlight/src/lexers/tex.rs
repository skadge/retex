//! Pygments' `tex` lexer (also `latex`), as observed.
//!
//! Outside math, a control sequence (`\` and a run of ASCII letters, `@`,
//! `_` and `:`, or `\` and one other non-space character, or a lone `\`)
//! is a keyword, and so are the `*`s right after it; the `[...]` right
//! after it (or after those, not across lines) are `Name.Attribute`.
//! Braces and `& _ ^` are `Name.Builtin`, `%` starts a comment to the end
//! of the line (newline included) and everything else is plain `Text`,
//! newlines included.
//!
//! `$` and `\(` start inline math, ended by `$` or `\)` (strings); `$$`
//! and `\[` start display math (`String.Backtick`), ended by `$$` or `\]`
//! (strings). In math, control sequences (with ASCII letters only) are
//! variables, digits numbers, `- = ! + * / ( ) [ ]` operators, a lone `$`
//! in display math and anything else `Name.Builtin`; comments, braces
//! and `& _ ^` are as outside.

use crate::Token;
use crate::scan::{Scanner, is_space};
use crate::token;

/// Where the lexer is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Text,
    /// Right after a control sequence (outside math).
    Command,
    /// Inline math: `$...$`, `\(...\)`.
    Inline,
    /// Display math: `$$...$$`, `\[...\]`.
    Display,
}

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut s = Scanner::new(code, out);
    let mut state = State::Text;
    // Where the first `]` or newline after a position is, remembered for
    // the positions before it (linear time with many unclosed `[`).
    let mut ahead: Option<(usize, Option<usize>)> = None;
    while !s.done() {
        match state {
            State::Command => {
                if s.starts_with("*") {
                    s.push(token::KEYWORD, 1);
                } else if let Some(n) = attribute(s.src, s.pos, &mut ahead) {
                    s.push(token::NAME_ATTRIBUTE, n);
                } else {
                    state = State::Text;
                }
                continue;
            }
            State::Inline | State::Display => {
                let end = if state == State::Inline {
                    ["\\)", "$"]
                } else {
                    ["\\]", "$$"]
                };
                if let Some(e) = end.iter().find(|e| s.starts_with(e)) {
                    s.push(token::STRING, e.len());
                    state = State::Text;
                } else if !general(&mut s) {
                    math(&mut s);
                }
                continue;
            }
            State::Text => {}
        }
        if general(&mut s) {
            continue;
        }
        let r = s.rest();
        if r.starts_with("\\[") || r.starts_with("$$") {
            s.push(token::STRING_BACKTICK, 2);
            state = State::Display;
        } else if r.starts_with("\\(") {
            s.push(token::STRING, 2);
            state = State::Inline;
        } else if r.starts_with('$') {
            s.push(token::STRING, 1);
            state = State::Inline;
        } else if let Some(after) = r.strip_prefix('\\') {
            let n = after
                .find(|c: char| !(c.is_ascii_alphabetic() || "@_:".contains(c)))
                .unwrap_or(after.len());
            let n = if n > 0 { n } else { one_non_space(after) };
            s.push(token::KEYWORD, 1 + n);
            state = State::Command;
        } else {
            let start = s.pos;
            if s.eat_while(|c| !"\\{}$&_^%".contains(c)) == 0 {
                // A `%` without a newline after it.
                s.bump();
                s.token(token::ERROR, start);
            } else {
                s.token(token::TEXT, start);
            }
        }
    }
}

/// The length of the next character if it is not whitespace, else 0.
fn one_non_space(r: &str) -> usize {
    r.chars()
        .next()
        .filter(|&c| !is_space(c))
        .map_or(0, char::len_utf8)
}

/// The length of the `[...]` at position `pos` of `src`, on one line.
fn attribute(src: &str, pos: usize, ahead: &mut Option<(usize, Option<usize>)>) -> Option<usize> {
    if !src[pos..].starts_with('[') {
        return None;
    }
    let from = pos + 1;
    let end = match *ahead {
        Some((f, at)) if f <= from && at.is_none_or(|a| from <= a) => at,
        _ => {
            let at = src[from..].find([']', '\n']).map(|i| from + i);
            *ahead = Some((from, at));
            at
        }
    }?;
    (src.as_bytes()[end] == b']').then_some(end + 1 - pos)
}

/// The rules of text and math: comments, braces and `& _ ^`.
fn general(s: &mut Scanner<'_, '_>) -> bool {
    match s.peek() {
        Some('%') => match s.rest().find('\n') {
            Some(nl) => {
                s.push(token::COMMENT, nl + 1);
                true
            }
            None => false,
        },
        Some('{' | '}' | '&' | '_' | '^') => {
            s.push(token::NAME_BUILTIN, 1);
            true
        }
        _ => false,
    }
}

/// The other rules of math (`$` and the ends of math are done).
fn math(s: &mut Scanner<'_, '_>) {
    let r = s.rest();
    let start = s.pos;
    if let Some(after) = r.strip_prefix('\\') {
        let n = after
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(after.len());
        let n = if n > 0 { n } else { one_non_space(after) };
        s.push(token::NAME_VARIABLE, 1 + n);
    } else if s.eat_while(|c| c.is_ascii_digit()) > 0 {
        s.token(token::NUMBER, start);
    } else if s.eat_if(|c| "-=!+*/()[]".contains(c)) {
        s.token(token::OPERATOR, start);
    } else if s.eat_while(|c| !"=!+*/()[]\\$%&_^{}-".contains(c) && !c.is_ascii_digit()) > 0 {
        s.token(token::NAME_BUILTIN, start);
    } else {
        // A `$` in display math, or a `%` without a newline after it.
        let kind = if s.starts_with("$") {
            token::NAME_BUILTIN
        } else {
            token::ERROR
        };
        s.bump();
        s.token(kind, start);
    }
}
