//! Pygments' `bash` lexer (also `sh`, `zsh`, `shell`, ...), as observed.
//!
//! The code is a sequence of words, split at the characters the shell
//! treats specially; a word that is not one of the forms below is plain
//! `Text` (`ls`, `-la`, `/dev/null`, `>out`, `a#b`). At the start of a
//! word:
//!
//! * the reserved words (`if`, `then`, `done`, `in`, ...) are keywords
//!   when no word character follows (`done.txt` starts with one), and the
//!   builtins (`echo`, `cd`, `export`, ...) `Name.Builtin` when
//!   whitespace, `)` or `` ` `` follows;
//! * `#!...` on the first line is a hashbang, `#` starts a comment to the
//!   end of the line (newline included), `\x` is an escape;
//! * `name=` and `name+=` (spaces allowed before the `=`) are a
//!   variable and an operator; `[ ] { } ( ) =`, `&&`, `||` and `<<<` are
//!   operators, `; & |` punctuation, a number is digits followed by a non
//!   word character (`2>&1`, not `2a`);
//! * a here document, `<<EOF ... EOF` (with `-`, spaces, `'` or `\` before
//!   the word), is one `String` up to the first later occurrence of the
//!   word, anywhere; failing that, of the longest start of the word that
//!   has one (as a backtracking regular expression finds);
//! * `'...'` and `$'...'` are single-quoted strings (an unclosed `'` is an
//!   error); `"..."` without `$` is one double-quoted string, and with a
//!   `$` the quotes and the text between expansions are tokens of their
//!   own;
//! * `$name`, `$1`, `$?` are variables; `${` (or `${#`) to `}` is
//!   interpolation, with the name a variable, `:-` a keyword and the rest
//!   punctuation; `$(` to `)` and `$((` to `))` are keywords, the first
//!   around commands, the second around arithmetic (where names are
//!   variables, numbers include `0x1F`, `16#ff` and `16#`, and the
//!   characters of `+-*/%^|&<>`, `**`, `||`, `<<` and `>>` are
//!   operators); `` `...` `` are backtick strings around commands. These
//!   nest.

use crate::Token;
use crate::scan::{Scanner, is_boundary, is_digit, is_ident as is_word, is_space};
use crate::token::{self, Tok};

/// What the lexer is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Commands, at the top level.
    Root,
    /// Commands in `$(...)`.
    Paren,
    /// Arithmetic in `$((...))`.
    Math,
    /// A parameter expansion, `${...}`.
    Curly,
    /// Commands in `` `...` ``.
    Backtick,
    /// A double-quoted string with expansions.
    Quoted,
}

const KEYWORDS: &[&str] = &[
    "if", "fi", "else", "while", "in", "do", "done", "for", "then", "return", "function", "case",
    "select", "break", "continue", "until", "esac", "elif",
];

const BUILTINS: &[&str] = &[
    "alias", "bg", "bind", "builtin", "caller", "cd", "command", "compgen", "complete", "declare",
    "dirs", "disown", "echo", "enable", "eval", "exec", "exit", "export", "false", "fc", "fg",
    "getopts", "hash", "help", "history", "jobs", "kill", "let", "local", "logout", "popd",
    "printf", "pushd", "pwd", "read", "readonly", "set", "shift", "shopt", "source", "suspend",
    "test", "time", "times", "trap", "true", "type", "typeset", "ulimit", "umask", "unalias",
    "unset", "wait",
];

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut l = Lexer {
        s: Scanner::new(code, out),
        stack: vec![State::Root],
    };
    while !l.s.done() {
        let matched = match *l.stack.last().expect("state") {
            State::Root => l.root(),
            State::Paren => l.close(")", token::KEYWORD) || l.root(),
            State::Backtick => l.close("`", token::STRING_BACKTICK) || l.root(),
            State::Math => l.close("))", token::KEYWORD) || l.math() || l.root(),
            State::Curly => l.close("}", token::STRING_INTERPOL) || l.curly() || l.root(),
            State::Quoted => l.close("\"", token::STRING_DOUBLE) || l.quoted() || l.interp(),
        };
        if !matched {
            let n = l.s.peek().map_or(1, char::len_utf8);
            l.s.push(token::ERROR, n);
        }
    }
}

struct Lexer<'a, 'o> {
    s: Scanner<'a, 'o>,
    stack: Vec<State>,
}

/// A hexadecimal digit (with the digits of `is_digit`).
fn is_hex(c: char) -> bool {
    is_digit(c) || "abcdefABCDEF".contains(c)
}

/// The characters that end a plain word.
fn is_special(c: char) -> bool {
    is_space(c) || "=[]{}()$\"'`\\<&|;".contains(c)
}

impl Lexer<'_, '_> {
    /// Ends the state at `end`, a token of type `kind`.
    fn close(&mut self, end: &str, kind: Tok) -> bool {
        if self.s.starts_with(end) {
            self.s.push(kind, end.len());
            self.stack.pop();
            true
        } else {
            false
        }
    }

    /// Starts state `state` with the `len` next bytes, of type `kind`.
    fn open(&mut self, state: State, kind: Tok, len: usize) -> bool {
        self.s.push(kind, len);
        self.stack.push(state);
        true
    }

    /// The length of the run of word characters at the position.
    fn word_len(&self) -> usize {
        let r = self.s.rest();
        r.find(|c| !is_word(c)).unwrap_or(r.len())
    }

    /// Whether the position is at the start of a word (`\b` before a word
    /// character).
    fn at_word_start(&self) -> bool {
        self.s.peek().is_some_and(is_word) && !self.s.prev().is_some_and(is_word)
    }

    /// The rules of the top level (included by the other states).
    fn root(&mut self) -> bool {
        let Some(c) = self.s.peek() else {
            return false;
        };
        if self.at_word_start() {
            let n = self.word_len();
            let word = &self.s.rest()[..n];
            if KEYWORDS.contains(&word) {
                self.s.push(token::KEYWORD, n);
                return true;
            }
            let next = self.s.rest()[n..].chars().next();
            if BUILTINS.contains(&word) && next.is_some_and(|c| is_space(c) || c == ')' || c == '`')
            {
                self.s.push(token::NAME_BUILTIN, n);
                return true;
            }
        }
        let s = &mut self.s;
        if c == '#' {
            let rest = s.rest();
            if let Some(nl) = rest.find('\n') {
                let kind = if s.pos == 0 && rest.starts_with("#!") && nl > 2 {
                    token::COMMENT_HASHBANG
                } else {
                    token::COMMENT_SINGLE
                };
                s.push(kind, nl + 1);
                return true;
            }
        }
        if c == '\\'
            && let Some(e) = s.peek_nth(1)
        {
            s.push(token::STRING_ESCAPE, 1 + e.len_utf8());
            return true;
        }
        if self.at_word_start() && self.assignment() {
            return true;
        }
        let s = &mut self.s;
        if "[]{}()=".contains(c) {
            s.push(token::OPERATOR, 1);
            return true;
        }
        if s.starts_with("<<<") {
            s.push(token::OPERATOR, 3);
            return true;
        }
        if let Some(n) = heredoc(s.rest()) {
            s.push(token::STRING, n);
            return true;
        }
        if s.starts_with("&&") || s.starts_with("||") {
            s.push(token::OPERATOR, 2);
            return true;
        }
        if c == '`' {
            return self.open(State::Backtick, token::STRING_BACKTICK, 1);
        }
        let s = &mut self.s;
        if let Some(n) = plain_double(s.rest()) {
            s.push(token::STRING_DOUBLE, n);
            return true;
        }
        if c == '"' {
            return self.open(State::Quoted, token::STRING_DOUBLE, 1);
        }
        let s = &mut self.s;
        if let Some(n) = s.rest().strip_prefix("$'").and_then(ansi_c) {
            s.push(token::STRING_SINGLE, n + 2);
            return true;
        }
        if c == '\''
            && let Some(n) = s.rest()[1..].find('\'')
        {
            s.push(token::STRING_SINGLE, n + 2);
            return true;
        }
        if ";&|".contains(c) {
            s.push(token::PUNCTUATION, 1);
            return true;
        }
        let start = s.pos;
        if s.eat_while(is_space) > 0 {
            s.token(token::WHITESPACE, start);
            return true;
        }
        if s.eat_while(is_digit) > 0 {
            if is_boundary(s.prev(), s.peek()) {
                s.token(token::NUMBER, start);
                return true;
            }
            s.pos = start;
        }
        if s.eat_while(|c| !is_special(c)) > 0 {
            s.token(token::TEXT, start);
            return true;
        }
        if c == '<' {
            s.push(token::TEXT, 1);
            return true;
        }
        self.interp()
    }

    /// `name=`, `name +=` (the position is at the start of a word).
    fn assignment(&mut self) -> bool {
        let n = self.word_len();
        let after = &self.s.rest()[n..];
        let sp = after.find(|c| !is_space(c)).unwrap_or(after.len());
        let op = if after[sp..].starts_with('=') {
            1
        } else if after[sp..].starts_with("+=") {
            2
        } else {
            return false;
        };
        self.s.push(token::NAME_VARIABLE, n);
        self.s.push(token::WHITESPACE, sp);
        self.s.push(token::OPERATOR, op);
        true
    }

    /// The expansions: `$((`, `$(`, `${`, `$name`, `$1`, `$?`, a lone `$`.
    fn interp(&mut self) -> bool {
        let s = &mut self.s;
        let r = s.rest();
        if r.starts_with("$((") {
            return self.open(State::Math, token::KEYWORD, 3);
        }
        if r.starts_with("$(") {
            return self.open(State::Paren, token::KEYWORD, 2);
        }
        if r.starts_with("${#") {
            return self.open(State::Curly, token::STRING_INTERPOL, 3);
        }
        if r.starts_with("${") {
            return self.open(State::Curly, token::STRING_INTERPOL, 2);
        }
        if !r.starts_with('$') {
            return false;
        }
        let start = s.pos;
        s.pos += 1;
        if s.eat_if(|c| c.is_ascii_alphabetic() || c == '_') {
            s.eat_while(is_word);
        } else if s.eat_while(is_digit) == 0 && !s.eat_if(|c| "#$?!_*@-".contains(c)) {
            s.token(token::TEXT, start);
            return true;
        }
        s.token(token::NAME_VARIABLE, start);
        true
    }

    /// The rules of `${...}` before those of the top level.
    fn curly(&mut self) -> bool {
        let s = &mut self.s;
        if s.starts_with(":-") {
            s.push(token::KEYWORD, 2);
            return true;
        }
        let start = s.pos;
        if s.eat_while(is_word) > 0 {
            s.token(token::NAME_VARIABLE, start);
            return true;
        }
        if s.eat_while(|c| !"}:\"'`$\\".contains(c)) > 0 {
            s.token(token::PUNCTUATION, start);
            return true;
        }
        if s.starts_with(":") {
            s.push(token::PUNCTUATION, 1);
            return true;
        }
        false
    }

    /// The rules of `$((...))` before those of the top level.
    fn math(&mut self) -> bool {
        let s = &mut self.s;
        let r = s.rest();
        if ["**", "||", "<<", ">>"].iter().any(|o| r.starts_with(o)) {
            s.push(token::OPERATOR, 2);
            return true;
        }
        let Some(c) = s.peek() else { return false };
        if "-+*/%^|&<>".contains(c) {
            s.push(token::OPERATOR, 1);
            return true;
        }
        let start = s.pos;
        if s.eat_while(is_digit) > 0 {
            // `16#ff` (a base, unless a space follows the `#`: not
            // another whitespace character), `0x1F`.
            if s.starts_with("#") && s.peek_nth(1) != Some(' ') {
                s.pos += 1;
                s.eat_while(|c| is_digit(c) || c.is_ascii_alphabetic());
            } else if &s.src[start..s.pos] == "0"
                && s.peek().is_some_and(|c| c == 'x' || c == 'X')
                && s.peek_nth(1).is_some_and(is_hex)
            {
                s.pos += 1;
                s.eat_while(is_hex);
            }
            s.token(token::NUMBER, start);
            return true;
        }
        if s.eat_if(|c| c.is_ascii_alphabetic() || c == '_') {
            s.eat_while(is_word);
            s.token(token::NAME_VARIABLE, start);
            return true;
        }
        false
    }

    /// The text of a double-quoted string, between expansions.
    fn quoted(&mut self) -> bool {
        let s = &mut self.s;
        let start = s.pos;
        while let Some(c) = s.peek() {
            match c {
                '"' | '$' => break,
                '\\' => match s.peek_nth(1) {
                    Some(e) => s.pos += 1 + e.len_utf8(),
                    None => break,
                },
                _ => s.pos += c.len_utf8(),
            }
        }
        s.token(token::STRING_DOUBLE, start);
        s.pos > start
    }
}

/// The length of the double-quoted string without `$` at the start of
/// `r` (with a `$` before it, a locale string), if there is one.
fn plain_double(r: &str) -> Option<usize> {
    let body = r.strip_prefix('$').unwrap_or(r).strip_prefix('"')?;
    let mut it = body.char_indices();
    while let Some((i, c)) = it.next() {
        match c {
            '"' => return Some(r.len() - body.len() + i + 1),
            '$' => return None,
            '\\' => {
                it.next()?;
            }
            _ => {}
        }
    }
    None
}

/// The length of the rest of a `$'...'` string, `r` being after the
/// `$'`, if it is closed.
fn ansi_c(r: &str) -> Option<usize> {
    let mut it = r.char_indices();
    while let Some((i, c)) = it.next() {
        match c {
            '\'' => return Some(i + 1),
            '\\' => {
                it.next()?;
            }
            _ => {}
        }
    }
    None
}

/// The length of the here document at the start of `r`, if there is one.
fn heredoc(r: &str) -> Option<usize> {
    let mut rest = r.strip_prefix("<<")?;
    rest = rest.strip_prefix('-').unwrap_or(rest);
    rest = rest.trim_start_matches(is_space);
    rest = rest.strip_prefix('\'').unwrap_or(rest);
    rest = rest.strip_prefix('\\').unwrap_or(rest);
    let word_at = r.len() - rest.len();
    let n = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
    if n == 0 {
        return None;
    }
    // The longest start of the word that occurs again, at least one
    // character after it.
    let mut ends: Vec<usize> = rest[..n].char_indices().map(|(j, _)| j).skip(1).collect();
    ends.push(n);
    for &k in ends.iter().rev() {
        let word = &rest[..k];
        let after = &rest[k..];
        let Some(first) = after.chars().next() else {
            continue;
        };
        let from = k + first.len_utf8();
        if let Some(j) = rest[from..].find(word) {
            return Some(word_at + from + j + word.len());
        }
    }
    None
}
