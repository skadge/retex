//! Pygments' `xml` lexer, as observed.
//!
//! Between tags, runs of whitespace are `Text.Whitespace` and other runs
//! `Text`; `&...;` (non-space characters up to the first `;`) is an
//! entity and a `&` without one an error. `<!-- -->` is a multiline
//! comment; `<![CDATA[ ]]>`, `<? ?>` (processing instructions, `<?xml`)
//! and `<! >` (declarations, and comments without their `-->`) are
//! `Comment.Preproc`; all of them may span lines.
//!
//! A tag is `Name.Tag`: `<` and its name (`< a` too), then its attributes,
//! then `>` or `/>` (spaces allowed between). An attribute is its name, up
//! to its `=` (`Name.Attribute`, spaces included), then its value, a
//! string: quoted, across lines, or else the characters up to whitespace
//! or `>` (an unclosed quote included). Any other character in a tag is an
//! error. A closing tag, `</name>`, is one token.

use crate::Token;
use crate::scan::{Scanner, is_ident as is_word, is_space};
use crate::token;

/// Where the lexer is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Text,
    /// In a tag, between attributes.
    Tag,
    /// After the `=` of an attribute.
    Value,
}

/// A character of a name (of tags and attributes).
fn is_name(c: char) -> bool {
    is_word(c) || ":.-".contains(c)
}

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut s = Scanner::new(code, out);
    let mut state = State::Text;
    while !s.done() {
        let start = s.pos;
        if s.eat_while(is_space) > 0 {
            s.token(token::WHITESPACE, start);
            continue;
        }
        match state {
            State::Text => text(&mut s, &mut state),
            State::Tag => {
                let r = s.rest();
                let name = r.find(|c| !is_name(c)).unwrap_or(r.len());
                let after = &r[name..];
                let sp = after.find(|c| !is_space(c)).unwrap_or(after.len());
                if name > 0 && after[sp..].starts_with('=') {
                    s.push(token::NAME_ATTRIBUTE, name + sp + 1);
                    state = State::Value;
                } else if let Some(n) = tag_end(r) {
                    s.push(token::NAME_TAG, n);
                    state = State::Text;
                } else {
                    error(&mut s);
                }
            }
            State::Value => {
                let r = s.rest();
                let quoted = r
                    .chars()
                    .next()
                    .filter(|&q| q == '"' || q == '\'')
                    .and_then(|q| r[1..].find(q));
                let n = match quoted {
                    Some(i) => i + 2,
                    None => r.find(|c| is_space(c) || c == '>').unwrap_or(r.len()),
                };
                if n > 0 {
                    s.push(token::STRING, n);
                    state = State::Tag;
                } else {
                    error(&mut s);
                }
            }
        }
    }
}

/// One character as an error.
fn error(s: &mut Scanner<'_, '_>) {
    let n = s.peek().map_or(1, char::len_utf8);
    s.push(token::ERROR, n);
}

/// The length of `>` or `/>` (with spaces between) at the start of `r`.
fn tag_end(r: &str) -> Option<usize> {
    let after = r.strip_prefix('/').unwrap_or(r);
    let body = after.trim_start_matches(is_space);
    body.starts_with('>').then_some(r.len() - body.len() + 1)
}

/// The length of the text from `open` to the first `close` after it, at
/// the start of `r`.
fn delimited(r: &str, open: &str, close: &str) -> Option<usize> {
    let body = r.strip_prefix(open)?;
    body.find(close).map(|i| open.len() + i + close.len())
}

/// The rules between tags (whitespace is done).
fn text(s: &mut Scanner<'_, '_>, state: &mut State) {
    let r = s.rest();
    let start = s.pos;
    if r.starts_with('&') {
        match r.find(|c: char| c == ';' || is_space(c)) {
            Some(i) if r.as_bytes()[i] == b';' => s.push(token::NAME_ENTITY, i + 1),
            _ => error(s),
        }
        return;
    }
    if !r.starts_with('<') {
        s.eat_while(|c| c != '<' && c != '&' && !is_space(c));
        s.token(token::TEXT, start);
        return;
    }
    let found = delimited(r, "<![CDATA[", "]]>")
        .map(|n| (token::COMMENT_PREPROC, n))
        .or_else(|| delimited(r, "<!--", "-->").map(|n| (token::COMMENT_MULTILINE, n)))
        .or_else(|| delimited(r, "<?", "?>").map(|n| (token::COMMENT_PREPROC, n)))
        .or_else(|| delimited(r, "<!", ">").map(|n| (token::COMMENT_PREPROC, n)));
    if let Some((kind, n)) = found {
        s.push(kind, n);
        return;
    }
    // `<name` (an opening tag) or `</name>`, spaces allowed.
    let after = r[1..].trim_start_matches(is_space);
    let name = after.find(|c| !is_name(c)).unwrap_or(after.len());
    if name > 0 {
        s.push(token::NAME_TAG, r.len() - after.len() + name);
        *state = State::Tag;
        return;
    }
    if let Some(slash) = after.strip_prefix('/') {
        let name_at = slash.trim_start_matches(is_space);
        let name = name_at.find(|c| !is_name(c)).unwrap_or(name_at.len());
        let end = name_at[name..].trim_start_matches(is_space);
        if name > 0 && end.starts_with('>') {
            s.push(token::NAME_TAG, r.len() - end.len() + 1);
            return;
        }
    }
    error(s);
}
