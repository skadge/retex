//! Pygments' `matlab` lexer, as observed with `tools/minted/tok.py`.
//!
//! **Comments.** `%` starts a comment (`Comment`) to the end of the line.
//! `%{` followed by whitespace that contains a newline (anywhere on a
//! line) opens a block comment: `%{` and that whitespace up to its last
//! newline are one `Comment.Multiline` token, then each line is one
//! (newline included) until a line that is whitespace (blank lines
//! included) then `%}`, the last token, up to `%}`. A `%}` elsewhere is an
//! ordinary comment. `...` is a keyword, and the rest of its line a
//! comment. `!` at the very start of a line starts a shell escape to the
//! end of the line (`String.Other`).
//!
//! **Words.** The keywords (`if`, `end`, `function`, ...) and Pygments'
//! list of MATLAB's functions (`Name.Builtin`, the longest that matches,
//! some with dots: `containers.Map`) are whole words (letters, digits and
//! `_` of any script), but not right after a `.`; other names (an ASCII
//! letter or `_`, then word characters) are `Name`.
//!
//! **Properties.** `properties` is a keyword only at the start of a line
//! (after whitespace, newlines included). Followed by whitespace and `(`,
//! its attributes are lexed apart: `name = value` is `Name.Builtin`, `=`
//! and a value that is a keyword (an ASCII letter then word characters)
//! or a number (`Number`); `,` and `)` are punctuation (`)` ends them),
//! anything else plain text, one character at a time. Then up to an `end`
//! (not after a `.`, a keyword), all names are plain names, `...` is
//! three dots (punctuation), and there is neither command syntax nor
//! shell escape nor `function`.
//!
//! **Functions.** `function` at the start of a line (after whitespace,
//! newlines included) is followed by its declaration: either, on one
//! line, `[outputs =] name(arguments)`, where the outputs (characters
//! other than whitespace) and the arguments are plain text, and the name
//! everything up to the last `(` followed by a `)` (`Name.Function`, even
//! `[a, b] = f` when the outputs hold a space), the arguments up to the
//! last `)`, then whitespace (newlines included, so that the next line
//! does not start a line); or else a plain name (an ASCII letter or `_`,
//! then word characters), `Name.Function`. Characters before such a name
//! are errors.
//!
//! **Command syntax.** At the start of a line or after a `;` (then after
//! whitespace, newlines included), a word (letters, digits and `_`, not a
//! keyword) followed by whitespace (newlines included) and not by `=`,
//! `(` or an operator (`&*+-/<>^|~`, `\` before whitespace, `.*`, `./`,
//! `.\`, `.^`) is a
//! command (`Name`), unless it is a builtin right there, without
//! whitespace before (so `hold on` is one indented or after `; `, and so
//! is a row of a matrix after a `;`): its arguments, up to the end of the
//! line, a `;` or an
//! `=` (punctuation) starting an argument, are strings: quoted (`'...'`,
//! across lines) or runs of characters other than whitespace, `'` and
//! `;`, not starting with an operator. Spaces and tabs between them are
//! whitespace, and any other character ends the arguments.
//!
//! **Strings and transposes.** A `'` right after a word character, `)`,
//! `]` or `.` starts a run of transposes (`Operator`); anywhere else it is
//! a string (its `'` one token, then the text up to the next `'`, across
//! lines; without one, the characters up to the end of the line are
//! errors). `"..."` (`""` inside, across lines) is a string, one token; a
//! `"` without an end is plain text.
//!
//! **Numbers.** Not after a word character, and not followed by one:
//! floats (`1.`, but not before an operator, `.5`, `1.5e-3`, exponents
//! `e`, `E` or `f`), `Float`; integers, `Integer`. Otherwise digits are
//! plain text, one by one (no hexadecimal, binary or imaginary numbers:
//! `1i` is `1` then the builtin `i`).
//!
//! **Operators.** `.* ./ .\ .^ == ~= <= >= && ||` and `+ - * / \ ^ & | ~
//! < >` are operators; `= ( ) [ ] { } , ; : . @` punctuation; other
//! characters plain text.
//!
//! As in Pygments, a character no rule takes is an error, and a newline
//! no rule takes ends every state.

use crate::Token;
use crate::scan::{Scanner, is_digit, is_ident, is_space};
use crate::token::{self, Tok};

/// The states of the lexer (Pygments' states, observed).
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Root,
    /// After `function` at the start of a line.
    Function,
    /// In a `'...'` string, after its `'`.
    String,
    /// In a block comment.
    Block,
    /// In a `properties` block, up to its `end`.
    Properties,
    /// In the attributes of `properties (...)`.
    Attributes,
    /// The arguments of a command.
    Command,
}

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut l = Lexer {
        s: Scanner::new(code, out),
        stack: Vec::new(),
        last_quote: code.rfind('\''),
        last_dquote: code.rfind('"'),
        ws: Runs::default(),
        word: Runs::default(),
        run: Runs::default(),
        lines: [(1, 0, None); 2],
        eq: (usize::MAX, None),
    };
    while !l.s.done() {
        match l.stack.last().copied().unwrap_or(State::Root) {
            State::Root => l.root(),
            State::Function => l.function(),
            State::String => l.string(),
            State::Block => l.block(),
            State::Properties => l.properties(),
            State::Attributes => l.attributes(),
            State::Command => l.command(),
        }
    }
}

const KEYWORDS: &[&str] = &[
    "break",
    "case",
    "catch",
    "classdef",
    "continue",
    "dynamicprops",
    "else",
    "elseif",
    "end",
    "for",
    "function",
    "global",
    "if",
    "methods",
    "otherwise",
    "parfor",
    "persistent",
    "return",
    "spmd",
    "switch",
    "try",
    "while",
];

/// The most dots a builtin has (`matlab.net.http.field.AcceptField`).
const MAX_DOTS: usize = 4;

/// The operators of two characters.
const OPERATORS: &[&str] = &[".*", "./", ".\\", ".^", "==", "~=", "<=", ">=", "&&", "||"];

/// Whether `s` starts with an operator other than `==` (and transposes):
/// what an argument of a command cannot start with, and (or `==`) what
/// cannot follow the float `1.`.
fn operator_start(s: &str) -> bool {
    s.starts_with(|c| "&*+-/<>\\^|~".contains(c))
        || [".*", "./", ".\\", ".^"].iter().any(|op| s.starts_with(op))
}

/// The parentheses of a declaration's line: the last `(` before the last
/// `)`, and that `)`.
type Parens = Option<(usize, usize)>;

struct Lexer<'a, 'o> {
    s: Scanner<'a, 'o>,
    /// The states above the root one.
    stack: Vec<State>,
    /// Where the last `'` and `"` of the code are (a string without an end
    /// fails without looking for one again).
    last_quote: Option<usize>,
    last_dquote: Option<usize>,
    /// The runs of whitespace, of word characters and of characters other
    /// than whitespace last measured, so that no run is scanned again from
    /// each of its characters.
    ws: Runs,
    word: Runs,
    run: Runs,
    /// The last lines whose parentheses were found (start, end, them).
    lines: [(usize, usize, Parens); 2],
    /// The last `=` found in a declaration's outputs (the end of their
    /// run, where).
    eq: (usize, Option<usize>),
}

/// The last runs of characters of a kind measured (start, end).
#[derive(Default)]
struct Runs {
    runs: [(usize, usize); 4],
    next: usize,
}

impl Runs {
    /// The end of the run from `i` of the characters `f` accepts.
    fn end(&mut self, src: &str, i: usize, f: impl Fn(char) -> bool) -> usize {
        if let Some(&(_, end)) = self.runs.iter().find(|(s, e)| *s <= i && i <= *e && s < e) {
            return end;
        }
        let end = i + src[i..].find(|c| !f(c)).unwrap_or(src.len() - i);
        self.runs[self.next] = (i, end);
        self.next = (self.next + 1) % self.runs.len();
        end
    }
}

/// The end of the line of `i` (its newline, or the end).
fn line_end(src: &str, i: usize) -> usize {
    i + src[i..].find('\n').unwrap_or(src.len() - i)
}

impl<'a> Lexer<'a, '_> {
    fn src(&self) -> &'a str {
        self.s.src
    }

    /// The end of the whitespace from `i`.
    fn ws_end(&mut self, i: usize) -> usize {
        self.ws.end(self.s.src, i, is_space)
    }

    /// The end of the word characters from `i`.
    fn word_end(&mut self, i: usize) -> usize {
        self.word.end(self.s.src, i, is_ident)
    }

    /// The end of the characters other than whitespace from `i`.
    fn run_end(&mut self, i: usize) -> usize {
        self.run.end(self.s.src, i, |c| !is_space(c))
    }

    /// The length of a name at `i`: an ASCII letter or `_`, then word
    /// characters.
    fn name_len(&mut self, i: usize) -> usize {
        match self.src()[i..].chars().next() {
            Some(c) if c == '_' || c.is_ascii_alphabetic() => self.word_end(i) - i,
            _ => 0,
        }
    }

    /// Pushes the text from `start` to `end` as a token and moves there.
    fn tok(&mut self, kind: Tok, start: usize, end: usize) {
        self.s.pos = start;
        self.s.push(kind, end - start);
    }

    /// Whether `i` is at the start of a line.
    fn at_line_start(&self, i: usize) -> bool {
        i == 0 || self.src().as_bytes()[i - 1] == b'\n'
    }

    fn push_state(&mut self, state: State) {
        self.stack.push(state);
    }

    fn pop_state(&mut self) {
        self.stack.pop();
    }

    /// A character no rule takes: an error, or at a newline, back to the
    /// root state (from any depth).
    fn error(&mut self) {
        if self.s.peek() == Some('\n') {
            self.stack.clear();
            self.s.push(token::WHITESPACE, 1);
        } else {
            let n = self.s.peek().map_or(1, char::len_utf8);
            self.s.push(token::ERROR, n);
        }
    }

    /// Comments and block comments.
    fn comment(&mut self) -> bool {
        let rest = self.s.rest();
        if rest.starts_with("%{") {
            let p = self.s.pos;
            let ws = &self.src()[p + 2..self.ws_end(p + 2)];
            if let Some(nl) = ws.rfind('\n') {
                self.s.push(token::COMMENT_MULTILINE, 2 + nl + 1);
                self.push_state(State::Block);
                return true;
            }
        }
        if rest.starts_with('%') {
            self.s.push(token::COMMENT, line_end(rest, 0));
            return true;
        }
        false
    }

    fn root(&mut self) {
        let src = self.src();
        let p = self.s.pos;
        let prev = self.s.prev();
        let q = self.ws_end(p);
        if self.comment() {
            return;
        }
        // A shell escape, from the very start of a line.
        if self.at_line_start(p) && self.s.starts_with("!") {
            let n = line_end(self.s.rest(), 0);
            self.s.push(token::STRING_OTHER, n);
            return;
        }
        // `function` and `properties` at the start of a line.
        if self.at_line_start(p) || src[p..q].contains('\n') {
            let word = &src[q..self.word_end(q)];
            if word == "function" {
                self.tok(token::WHITESPACE, p, q);
                self.s.push(token::KEYWORD, word.len());
                self.push_state(State::Function);
                return;
            }
            if word == "properties" {
                self.tok(token::WHITESPACE, p, q);
                self.s.push(token::KEYWORD, word.len());
                self.push_state(State::Properties);
                let w = self.s.pos;
                let paren = self.ws_end(w);
                if paren > w && src[paren..].starts_with('(') {
                    self.tok(token::WHITESPACE, w, paren);
                    self.s.push(token::PUNCTUATION, 1);
                    self.push_state(State::Attributes);
                }
                return;
            }
        }
        // Keywords and builtins.
        if prev != Some('.') {
            let w = self.word_end(p);
            if KEYWORDS.contains(&&src[p..w]) {
                self.s.push(token::KEYWORD, w - p);
                return;
            }
            if let Some(n) = self.builtin(p) {
                self.s.push(token::NAME_BUILTIN, n);
                return;
            }
        }
        if self.s.starts_with("...") {
            self.s.push(token::KEYWORD, 3);
            let n = line_end(self.s.rest(), 0);
            self.s.push(token::COMMENT, n);
            return;
        }
        if (p == 0 || matches!(prev, Some('\n' | ';'))) && self.command_syntax(p, q) {
            return;
        }
        self.code(q);
    }

    /// The longest builtin at `p` that a word character does not follow
    /// (some have dots: `containers.Map`).
    fn builtin(&mut self, p: usize) -> Option<usize> {
        let src = self.src();
        let mut end = self.word_end(p);
        if end == p {
            return None;
        }
        let mut found = None;
        for _ in 0..MAX_DOTS + 1 {
            if BUILTINS.binary_search(&&src[p..end]).is_ok() {
                found = Some(end - p);
            }
            if !src[end..].starts_with('.') {
                break;
            }
            let next = self.word_end(end + 1);
            if next == end + 1 {
                break;
            }
            end = next;
        }
        found
    }

    /// In a `properties` block: names are plain names, `end` ends it.
    fn properties(&mut self) {
        if self.comment() {
            return;
        }
        let p = self.s.pos;
        let w = self.word_end(p);
        if &self.src()[p..w] == "end" && self.s.prev() != Some('.') {
            self.s.push(token::KEYWORD, 3);
            self.pop_state();
            return;
        }
        let q = self.ws_end(p);
        self.code(q);
    }

    /// Whitespace (up to `q`), strings, operators, numbers, punctuation
    /// and names, the same everywhere.
    fn code(&mut self, q: usize) {
        let p = self.s.pos;
        let rest = self.s.rest();
        let prev = self.s.prev();
        let Some(c) = self.s.peek() else { return };
        if is_space(c) {
            self.tok(token::WHITESPACE, p, q);
            return;
        }
        if c == '\'' {
            if prev.is_some_and(|c| is_ident(c) || matches!(c, ')' | ']' | '.')) {
                let n = rest.len() - rest.trim_start_matches('\'').len();
                self.s.push(token::OPERATOR, n);
            } else {
                self.s.push(token::STRING, 1);
                self.push_state(State::String);
            }
            return;
        }
        if c == '"' {
            match self.double_quoted(p) {
                Some(end) => self.tok(token::STRING, p, end),
                None => self.s.push(token::TEXT, 1),
            }
            return;
        }
        if let Some(op) = OPERATORS.iter().find(|op| rest.starts_with(**op)) {
            self.s.push(token::OPERATOR, op.len());
            return;
        }
        if "+-*/\\^&|~<>".contains(c) {
            self.s.push(token::OPERATOR, 1);
            return;
        }
        if !prev.is_some_and(is_ident)
            && let Some((kind, n)) = number(rest)
        {
            self.s.push(kind, n);
            return;
        }
        if "=()[]{},;:.@".contains(c) {
            self.s.push(token::PUNCTUATION, 1);
            return;
        }
        match self.name_len(p) {
            0 => self.s.push(token::TEXT, c.len_utf8()),
            n => self.s.push(token::NAME, n),
        }
    }

    /// Command syntax from `p` (a line start or after `;`), whose
    /// whitespace ends at `q`: the word, its whitespace, then the
    /// arguments' state.
    fn command_syntax(&mut self, p: usize, q: usize) -> bool {
        let src = self.src();
        let w = self.word_end(q);
        if w == q || KEYWORDS.contains(&&src[q..w]) {
            return false;
        }
        let t = self.ws_end(w);
        // Not before `=`, `(` or an operator (`\` only before whitespace).
        let after = &src[t..];
        let backslash = after
            .strip_prefix('\\')
            .is_some_and(|s| !s.starts_with(|c: char| !is_space(c)));
        if t == w
            || after.starts_with(|c| "&(*+-/<=>^|~".contains(c))
            || backslash
            || [".*", "./", ".\\", ".^"]
                .iter()
                .any(|op| after.starts_with(op))
        {
            return false;
        }
        self.tok(token::WHITESPACE, p, q);
        self.tok(token::NAME, q, w);
        self.tok(token::WHITESPACE, w, t);
        self.push_state(State::Command);
        true
    }

    /// The end of the `"` string at `p`, if it ends: `""` is a quote in
    /// it, and when the last `""` is not followed by an end, its first
    /// quote ends the string (as a regular expression backtracks).
    fn double_quoted(&self, p: usize) -> Option<usize> {
        if self.last_dquote.is_none_or(|l| l <= p) {
            return None;
        }
        let b = self.src().as_bytes();
        let mut i = p + 1;
        let mut last_pair = None;
        while i < b.len() {
            if b[i] == b'"' {
                if b.get(i + 1) == Some(&b'"') {
                    last_pair = Some(i);
                    i += 2;
                    continue;
                }
                return Some(i + 1);
            }
            i += 1;
        }
        last_pair.map(|i| i + 1)
    }

    /// After `function`: a declaration, or a plain name.
    fn function(&mut self) {
        if self.declaration() {
            self.pop_state();
            return;
        }
        let p = self.s.pos;
        let q = self.ws_end(p);
        let n = self.name_len(q);
        if n > 0 {
            self.tok(token::WHITESPACE, p, q);
            self.tok(token::NAME_FUNCTION, q, q + n);
            self.pop_state();
            return;
        }
        self.error();
    }

    /// The parentheses of the line of `i`.
    fn line_parens(&mut self, i: usize) -> Parens {
        if let Some(&(_, _, parens)) = self.lines.iter().find(|(s, e, _)| *s <= i && i <= *e) {
            return parens;
        }
        let src = self.src();
        let start = src[..i].rfind('\n').map_or(0, |n| n + 1);
        let end = line_end(src, i);
        let line = &src[start..end];
        let parens = line
            .rfind(')')
            .and_then(|j| line[..j].rfind('(').map(|o| (start + o, start + j)));
        self.lines.swap(0, 1);
        self.lines[0] = (start, end, parens);
        parens
    }

    /// A function's name from `n` and its arguments, on its line: the name
    /// (one character at least) up to the last `(` that a `)` follows,
    /// the arguments up to the last `)`.
    fn name_args(&mut self, n: usize) -> Option<(usize, (usize, usize))> {
        self.line_parens(n)
            .filter(|&(open, _)| open > n)
            .map(|r| (n, r))
    }

    /// The name from `n`, or from the character before (whitespace that
    /// the whitespace before the name gives back, as a regular expression
    /// backtracks), whose whitespace starts at `ws`.
    fn name_args_back(&mut self, ws: usize, n: usize) -> Option<(usize, (usize, usize))> {
        let before = self.src()[ws..n].chars().next_back();
        self.name_args(n).or_else(|| match before {
            Some(c) if c != '\n' => self.name_args(n - c.len_utf8()),
            _ => None,
        })
    }

    /// `[outputs =] name(arguments)` from the current position, as the
    /// regular expression `(\s*)(?:(\S+)(\s*)(=)(\s*))?(.+)(\()(.*)(\))`
    /// would match it (observed).
    fn declaration(&mut self) -> bool {
        let p = self.s.pos;
        let b = self.src().as_bytes();
        let a = self.ws_end(p);
        // With outputs: characters other than whitespace, then (after
        // whitespace) `=`, the longest first: after the whole run, at its
        // last character, then before the line's `(` (where the name
        // follows the `=` at once).
        let run = self.run_end(a);
        if run > a {
            let mut eqs = Vec::new();
            let e = self.ws_end(run);
            if b.get(e) == Some(&b'=') {
                eqs.push((run, e));
            }
            if run - 1 > a && b[run - 1] == b'=' {
                eqs.push((run - 1, run - 1));
            }
            if let Some(eq) = self.inner_eq(a, run) {
                eqs.push((eq, eq));
            }
            for (out_end, eq) in eqs {
                let d0 = eq + 1;
                let d1 = self.ws_end(d0);
                if let Some((name, (open, close))) = self.name_args_back(d0, d1) {
                    self.tok(token::WHITESPACE, p, a);
                    self.tok(token::TEXT, a, out_end);
                    self.tok(token::WHITESPACE, out_end, eq);
                    self.tok(token::PUNCTUATION, eq, d0);
                    self.tok(token::WHITESPACE, d0, name);
                    self.name_and_args(name, open, close);
                    return true;
                }
            }
        }
        // Without.
        let Some((name, (open, close))) = self.name_args_back(p, a) else {
            return false;
        };
        self.tok(token::WHITESPACE, p, name);
        self.name_and_args(name, open, close);
        true
    }

    /// The last `=` of the outputs from `a` to `run` before their last
    /// character that a name and its arguments follow at once (before the
    /// line's `(`, not at it).
    fn inner_eq(&mut self, a: usize, run: usize) -> Option<usize> {
        if self.eq.0 != run {
            let open = self.line_parens(a).map_or(0, |(open, _)| open);
            let end = (run - 1).min(open.saturating_sub(1));
            let b = self.src().as_bytes();
            let eq = (a + 1..end).rev().find(|&i| b[i] == b'=');
            self.eq = (run, eq);
        }
        // From a later start in the same run, the same `=` if after it.
        self.eq.1.filter(|&eq| eq > a)
    }

    fn name_and_args(&mut self, name: usize, open: usize, close: usize) {
        self.tok(token::NAME_FUNCTION, name, open);
        self.tok(token::PUNCTUATION, open, open + 1);
        self.tok(token::TEXT, open + 1, close);
        self.tok(token::PUNCTUATION, close, close + 1);
        // And the whitespace after (so that a `function` on a next line
        // is not at the start of one).
        let end = self.ws_end(close + 1);
        self.tok(token::WHITESPACE, close + 1, end);
    }

    /// In a `'` string: up to the next `'`.
    fn string(&mut self) {
        let p = self.s.pos;
        if self.last_quote.is_some_and(|l| l >= p) {
            let end = p + self.s.rest().find('\'').unwrap_or(0) + 1;
            self.tok(token::STRING, p, end);
            self.pop_state();
        } else {
            self.error();
        }
    }

    /// In a block comment, at the start of a line.
    fn block(&mut self) {
        let src = self.src();
        let p = self.s.pos;
        if !self.at_line_start(p) {
            return self.error();
        }
        let q = self.ws_end(p);
        if src[q..].starts_with("%}") {
            self.tok(token::COMMENT_MULTILINE, p, q + 2);
            self.pop_state();
        } else if let Some(n) = src[p..].find('\n') {
            self.s.push(token::COMMENT_MULTILINE, n + 1);
        } else {
            self.error();
        }
    }

    /// In the attributes of `properties (...)`.
    fn attributes(&mut self) {
        let src = self.src();
        let p = self.s.pos;
        let Some(c) = self.s.peek() else { return };
        // `name = value`.
        let w = self.word_end(p);
        if w > p {
            let e = self.ws_end(w);
            if src[e..].starts_with('=') {
                let v = self.ws_end(e + 1);
                let value = &src[v..];
                let digits = value.find(|c| !is_digit(c)).unwrap_or(value.len());
                let (kind, n) = if digits > 0 {
                    (token::NUMBER, digits)
                } else if value.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    (token::KEYWORD, self.word_end(v) - v)
                } else {
                    (token::TEXT, 0)
                };
                if n > 0 {
                    self.tok(token::NAME_BUILTIN, p, w);
                    self.tok(token::WHITESPACE, w, e);
                    self.tok(token::PUNCTUATION, e, e + 1);
                    self.tok(token::WHITESPACE, e + 1, v);
                    self.tok(kind, v, v + n);
                    return;
                }
            }
        }
        match c {
            ',' => self.s.push(token::PUNCTUATION, 1),
            ')' => {
                self.s.push(token::PUNCTUATION, 1);
                self.pop_state();
            }
            c if is_space(c) => {
                let q = self.ws_end(p);
                self.tok(token::WHITESPACE, p, q);
            }
            c => self.s.push(token::TEXT, c.len_utf8()),
        }
    }

    /// In the arguments of a command.
    fn command(&mut self) {
        let p = self.s.pos;
        let rest = self.s.rest();
        match self.s.peek() {
            Some(' ' | '\t') => {
                let n = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                self.s.push(token::WHITESPACE, n);
            }
            Some('=') => {
                self.s.push(token::PUNCTUATION, 1);
                self.pop_state();
            }
            Some('\'') if self.last_quote.is_some_and(|l| l > p) => {
                let n = rest[1..].find('\'').unwrap_or(0);
                self.s.push(token::STRING, n + 2);
            }
            // A word, not starting with an operator.
            Some(c) if !is_space(c) && c != ';' && c != '\'' && !operator_start(rest) => {
                let n = rest
                    .find(|c| is_space(c) || c == '\'' || c == ';')
                    .unwrap_or(rest.len());
                self.s.push(token::STRING, n);
            }
            _ => self.pop_state(),
        }
    }
}

/// The number at the start of `s` (not after a word character): a float
/// or an integer not followed by a word character.
fn number(s: &str) -> Option<(Tok, usize)> {
    let digits = |i: usize| s[i..].find(|c| !is_digit(c)).unwrap_or(s.len() - i);
    let free = |i: usize| !s[i..].starts_with(is_ident);
    let int = digits(0);
    // An exponent: of digits of any script after a point, of ASCII ones
    // otherwise.
    let exponent = |i: usize, ascii: bool| {
        let b = s.as_bytes();
        if !matches!(b.get(i), Some(b'e' | b'E' | b'f')) {
            return None;
        }
        let sign = usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
        let from = i + 1 + sign;
        let d = if ascii {
            b[from..].iter().take_while(|c| c.is_ascii_digit()).count()
        } else {
            digits(from)
        };
        (d > 0).then_some(1 + sign + d)
    };
    // Floats with a point (and an optional exponent).
    if s[int..].starts_with('.') {
        let frac = digits(int + 1);
        if int + frac > 0 {
            let end = int + 1 + frac;
            if let Some(e) = exponent(end, false)
                && free(end + e)
            {
                return Some((token::NUMBER_FLOAT, end + e));
            }
            // `1.` is no float before an operator (`1./x` is `1`, `./`).
            let operator = frac == 0 && (operator_start(&s[end..]) || s[end..].starts_with("=="));
            if free(end) && !operator {
                return Some((token::NUMBER_FLOAT, end));
            }
        }
    }
    if int == 0 {
        return None;
    }
    if let Some(e) = exponent(int, true)
        && free(int + e)
    {
        return Some((token::NUMBER_FLOAT, int + e));
    }
    free(int).then_some((token::NUMBER_INTEGER, int))
}

/// Pygments' MATLAB functions (`Name.Builtin`), sorted.
const BUILTINS: &[&str] = &[
    "COM",
    "Combine",
    "Execute",
    "FactoryGroup",
    "FactorySetting",
    "FunctionTestCase",
    "GetVariable",
    "GraphPlot",
    "H5.close",
    "H5.garbage_collect",
    "H5.get_libversion",
    "H5.open",
    "H5.set_free_list_limits",
    "H5A.close",
    "H5A.create",
    "H5A.delete",
    "H5A.get_info",
    "H5A.get_name",
    "H5A.get_space",
    "H5A.get_type",
    "H5A.iterate",
    "H5A.open",
    "H5A.open_by_idx",
    "H5A.open_by_name",
    "H5A.read",
    "H5A.write",
    "H5D.close",
    "H5D.create",
    "H5D.get_access_plist",
    "H5D.get_create_plist",
    "H5D.get_offset",
    "H5D.get_space",
    "H5D.get_space_status",
    "H5D.get_storage_size",
    "H5D.get_type",
    "H5D.open",
    "H5D.read",
    "H5D.set_extent",
    "H5D.vlen_get_buf_size",
    "H5D.write",
    "H5DS.attach_scale",
    "H5DS.detach_scale",
    "H5DS.get_label",
    "H5DS.get_num_scales",
    "H5DS.get_scale_name",
    "H5DS.is_scale",
    "H5DS.iterate_scales",
    "H5DS.set_label",
    "H5DS.set_scale",
    "H5E.clear",
    "H5E.get_major",
    "H5E.get_minor",
    "H5E.walk",
    "H5F.close",
    "H5F.create",
    "H5F.flush",
    "H5F.get_access_plist",
    "H5F.get_create_plist",
    "H5F.get_filesize",
    "H5F.get_freespace",
    "H5F.get_info",
    "H5F.get_mdc_config",
    "H5F.get_mdc_hit_rate",
    "H5F.get_mdc_size",
    "H5F.get_name",
    "H5F.get_obj_count",
    "H5F.get_obj_ids",
    "H5F.is_hdf5",
    "H5F.mount",
    "H5F.open",
    "H5F.reopen",
    "H5F.set_mdc_config",
    "H5F.unmount",
    "H5G.close",
    "H5G.create",
    "H5G.get_info",
    "H5G.open",
    "H5I.dec_ref",
    "H5I.get_file_id",
    "H5I.get_name",
    "H5I.get_ref",
    "H5I.get_type",
    "H5I.inc_ref",
    "H5I.is_valid",
    "H5L.copy",
    "H5L.create_external",
    "H5L.create_hard",
    "H5L.create_soft",
    "H5L.delete",
    "H5L.exists",
    "H5L.get_info",
    "H5L.get_name_by_idx",
    "H5L.get_val",
    "H5L.iterate",
    "H5L.iterate_by_name",
    "H5L.move",
    "H5L.visit",
    "H5L.visit_by_name",
    "H5ML.compare_values",
    "H5ML.get_constant_names",
    "H5ML.get_constant_value",
    "H5ML.get_function_names",
    "H5ML.get_mem_datatype",
    "H5O.close",
    "H5O.copy",
    "H5O.get_comment",
    "H5O.get_comment_by_name",
    "H5O.get_info",
    "H5O.link",
    "H5O.open",
    "H5O.open_by_idx",
    "H5O.set_comment",
    "H5O.set_comment_by_name",
    "H5O.visit",
    "H5O.visit_by_name",
    "H5P.all_filters_avail",
    "H5P.close",
    "H5P.close_class",
    "H5P.copy",
    "H5P.create",
    "H5P.equal",
    "H5P.exist",
    "H5P.fill_value_defined",
    "H5P.get",
    "H5P.get_alignment",
    "H5P.get_alloc_time",
    "H5P.get_attr_creation_order",
    "H5P.get_attr_phase_change",
    "H5P.get_btree_ratios",
    "H5P.get_char_encoding",
    "H5P.get_chunk",
    "H5P.get_chunk_cache",
    "H5P.get_class",
    "H5P.get_class_name",
    "H5P.get_class_parent",
    "H5P.get_copy_object",
    "H5P.get_create_intermediate_group",
    "H5P.get_driver",
    "H5P.get_edc_check",
    "H5P.get_external",
    "H5P.get_external_count",
    "H5P.get_family_offset",
    "H5P.get_fapl_core",
    "H5P.get_fapl_family",
    "H5P.get_fapl_multi",
    "H5P.get_fclose_degree",
    "H5P.get_fill_time",
    "H5P.get_fill_value",
    "H5P.get_filter",
    "H5P.get_filter_by_id",
    "H5P.get_gc_references",
    "H5P.get_hyper_vector_size",
    "H5P.get_istore_k",
    "H5P.get_layout",
    "H5P.get_libver_bounds",
    "H5P.get_link_creation_order",
    "H5P.get_link_phase_change",
    "H5P.get_mdc_config",
    "H5P.get_meta_block_size",
    "H5P.get_multi_type",
    "H5P.get_nfilters",
    "H5P.get_nprops",
    "H5P.get_sieve_buf_size",
    "H5P.get_size",
    "H5P.get_sizes",
    "H5P.get_small_data_block_size",
    "H5P.get_sym_k",
    "H5P.get_userblock",
    "H5P.get_version",
    "H5P.isa_class",
    "H5P.iterate",
    "H5P.modify_filter",
    "H5P.remove_filter",
    "H5P.set",
    "H5P.set_alignment",
    "H5P.set_alloc_time",
    "H5P.set_attr_creation_order",
    "H5P.set_attr_phase_change",
    "H5P.set_btree_ratios",
    "H5P.set_char_encoding",
    "H5P.set_chunk",
    "H5P.set_chunk_cache",
    "H5P.set_copy_object",
    "H5P.set_create_intermediate_group",
    "H5P.set_deflate",
    "H5P.set_edc_check",
    "H5P.set_external",
    "H5P.set_family_offset",
    "H5P.set_fapl_core",
    "H5P.set_fapl_family",
    "H5P.set_fapl_log",
    "H5P.set_fapl_multi",
    "H5P.set_fapl_sec2",
    "H5P.set_fapl_split",
    "H5P.set_fapl_stdio",
    "H5P.set_fclose_degree",
    "H5P.set_fill_time",
    "H5P.set_fill_value",
    "H5P.set_filter",
    "H5P.set_fletcher32",
    "H5P.set_gc_references",
    "H5P.set_hyper_vector_size",
    "H5P.set_istore_k",
    "H5P.set_layout",
    "H5P.set_libver_bounds",
    "H5P.set_link_creation_order",
    "H5P.set_link_phase_change",
    "H5P.set_mdc_config",
    "H5P.set_meta_block_size",
    "H5P.set_multi_type",
    "H5P.set_nbit",
    "H5P.set_scaleoffset",
    "H5P.set_shuffle",
    "H5P.set_sieve_buf_size",
    "H5P.set_sizes",
    "H5P.set_small_data_block_size",
    "H5P.set_sym_k",
    "H5P.set_userblock",
    "H5R.create",
    "H5R.dereference",
    "H5R.get_name",
    "H5R.get_obj_type",
    "H5R.get_region",
    "H5S.close",
    "H5S.copy",
    "H5S.create",
    "H5S.create_simple",
    "H5S.extent_copy",
    "H5S.get_select_bounds",
    "H5S.get_select_elem_npoints",
    "H5S.get_select_elem_pointlist",
    "H5S.get_select_hyper_blocklist",
    "H5S.get_select_hyper_nblocks",
    "H5S.get_select_npoints",
    "H5S.get_select_type",
    "H5S.get_simple_extent_dims",
    "H5S.get_simple_extent_ndims",
    "H5S.get_simple_extent_npoints",
    "H5S.get_simple_extent_type",
    "H5S.is_simple",
    "H5S.offset_simple",
    "H5S.select_all",
    "H5S.select_elements",
    "H5S.select_hyperslab",
    "H5S.select_none",
    "H5S.select_valid",
    "H5S.set_extent_none",
    "H5S.set_extent_simple",
    "H5T.array_create",
    "H5T.close",
    "H5T.commit",
    "H5T.committed",
    "H5T.copy",
    "H5T.create",
    "H5T.detect_class",
    "H5T.enum_create",
    "H5T.enum_insert",
    "H5T.enum_nameof",
    "H5T.enum_valueof",
    "H5T.equal",
    "H5T.get_array_dims",
    "H5T.get_array_ndims",
    "H5T.get_class",
    "H5T.get_create_plist",
    "H5T.get_cset",
    "H5T.get_ebias",
    "H5T.get_fields",
    "H5T.get_inpad",
    "H5T.get_member_class",
    "H5T.get_member_index",
    "H5T.get_member_name",
    "H5T.get_member_offset",
    "H5T.get_member_type",
    "H5T.get_member_value",
    "H5T.get_native_type",
    "H5T.get_nmembers",
    "H5T.get_norm",
    "H5T.get_offset",
    "H5T.get_order",
    "H5T.get_pad",
    "H5T.get_precision",
    "H5T.get_sign",
    "H5T.get_size",
    "H5T.get_strpad",
    "H5T.get_super",
    "H5T.get_tag",
    "H5T.insert",
    "H5T.is_variable_str",
    "H5T.lock",
    "H5T.open",
    "H5T.pack",
    "H5T.set_cset",
    "H5T.set_ebias",
    "H5T.set_fields",
    "H5T.set_inpad",
    "H5T.set_norm",
    "H5T.set_offset",
    "H5T.set_order",
    "H5T.set_pad",
    "H5T.set_precision",
    "H5T.set_sign",
    "H5T.set_size",
    "H5T.set_strpad",
    "H5T.set_tag",
    "H5T.vlen_create",
    "H5Z.filter_avail",
    "H5Z.get_filter_info",
    "Inf",
    "KeyValueDatastore",
    "KeyValueStore",
    "MException",
    "MException.last",
    "MemoizedFunction",
    "NET",
    "NET.Assembly",
    "NET.GenericClass",
    "NET.NetException",
    "NET.addAssembly",
    "NET.convertArray",
    "NET.createArray",
    "NET.createGeneric",
    "NET.disableAutoRelease",
    "NET.enableAutoRelease",
    "NET.invokeGenericMethod",
    "NET.isNETSupported",
    "NET.setStaticProperty",
    "NaN",
    "NaT",
    "Quit",
    "RandStream",
    "Remove",
    "RemoveAll",
    "Setting",
    "SettingsGroup",
    "TallDatastore",
    "Test",
    "TestResult",
    "Tiff",
    "ValueIterator",
    "VideoReader",
    "VideoWriter",
    "abs",
    "accumarray",
    "acos",
    "acosd",
    "acosh",
    "acot",
    "acotd",
    "acoth",
    "acsc",
    "acscd",
    "acsch",
    "actxGetRunningServer",
    "actxserver",
    "add",
    "addCause",
    "addCorrection",
    "addFile",
    "addFolderIncludingChildFiles",
    "addGroup",
    "addLabel",
    "addPath",
    "addReference",
    "addSetting",
    "addShortcut",
    "addShutdownFile",
    "addStartupFile",
    "addStyle",
    "addToolbarExplorationButtons",
    "addboundary",
    "addcats",
    "addedge",
    "addevent",
    "addlistener",
    "addmulti",
    "addnode",
    "addpath",
    "addpoints",
    "addpref",
    "addprop",
    "addsample",
    "addsampletocollection",
    "addtodate",
    "addts",
    "addvars",
    "adjacency",
    "airy",
    "align",
    "alim",
    "all",
    "allchild",
    "alpha",
    "alphaShape",
    "alphaSpectrum",
    "alphaTriangulation",
    "alphamap",
    "alphanumericBoundary",
    "alphanumericsPattern",
    "amd",
    "analyzeCodeCompatibility",
    "ancestor",
    "angle",
    "animatedline",
    "annotation",
    "ans",
    "any",
    "appdesigner",
    "append",
    "area",
    "arguments",
    "array2table",
    "array2timetable",
    "arrayDatastore",
    "arrayfun",
    "asFewOfPattern",
    "asManyOfPattern",
    "ascii",
    "asec",
    "asecd",
    "asech",
    "asin",
    "asind",
    "asinh",
    "assert",
    "assignin",
    "atan",
    "atan2",
    "atan2d",
    "atand",
    "atanh",
    "audiodevinfo",
    "audioinfo",
    "audioplayer",
    "audioread",
    "audiorecorder",
    "audiowrite",
    "autumn",
    "axes",
    "axis",
    "axtoolbar",
    "axtoolbarbtn",
    "balance",
    "bandwidth",
    "bar",
    "bar3",
    "bar3h",
    "barh",
    "barycentricToCartesian",
    "base2dec",
    "batchStartupOptionUsed",
    "bctree",
    "beep",
    "bench",
    "besselh",
    "besseli",
    "besselj",
    "besselk",
    "bessely",
    "beta",
    "betainc",
    "betaincinv",
    "betaln",
    "between",
    "bfsearch",
    "bicg",
    "bicgstab",
    "bicgstabl",
    "biconncomp",
    "bin2dec",
    "binary",
    "binscatter",
    "bitand",
    "bitcmp",
    "bitget",
    "bitnot",
    "bitor",
    "bitset",
    "bitshift",
    "bitxor",
    "blanks",
    "ble",
    "blelist",
    "blkdiag",
    "bluetooth",
    "bluetoothlist",
    "bone",
    "boundary",
    "boundaryFacets",
    "boundaryshape",
    "boundingbox",
    "bounds",
    "box",
    "boxchart",
    "brighten",
    "brush",
    "bsxfun",
    "bubblechart",
    "bubblechart3",
    "bubblelegend",
    "bubblelim",
    "bubblesize",
    "builddocsearchdb",
    "builtin",
    "bvp4c",
    "bvp5c",
    "bvpget",
    "bvpinit",
    "bvpset",
    "bvpxtend",
    "caldays",
    "caldiff",
    "calendar",
    "calendarDuration",
    "calllib",
    "calmonths",
    "calquarters",
    "calweeks",
    "calyears",
    "camdolly",
    "cameratoolbar",
    "camlight",
    "camlookat",
    "camorbit",
    "campan",
    "campos",
    "camproj",
    "camroll",
    "camtarget",
    "camup",
    "camva",
    "camzoom",
    "canUseParallelPool",
    "cart2pol",
    "cart2sph",
    "cartesianToBarycentric",
    "caseInsensitivePattern",
    "caseSensitivePattern",
    "cast",
    "cat",
    "categorical",
    "categories",
    "caxis",
    "cd",
    "cdf2rdf",
    "cdfepoch",
    "cdfinfo",
    "cdflib",
    "cdfread",
    "ceil",
    "cell",
    "cell2mat",
    "cell2struct",
    "cell2table",
    "celldisp",
    "cellfun",
    "cellplot",
    "cellstr",
    "centrality",
    "centroid",
    "cgs",
    "char",
    "characterListPattern",
    "characteristic",
    "checkcode",
    "chol",
    "cholupdate",
    "choose",
    "circshift",
    "circumcenter",
    "cla",
    "clabel",
    "class",
    "classUnderlying",
    "clc",
    "clear",
    "clearAllMemoizedCaches",
    "clearPersonalValue",
    "clearTemporaryValue",
    "clearpoints",
    "clearvars",
    "clf",
    "clibArray",
    "clibRelease",
    "clibgen.buildInterface",
    "clibgen.generateLibraryDefinition",
    "clipboard",
    "clock",
    "clone",
    "close",
    "closeFile",
    "closereq",
    "cmpermute",
    "cmunique",
    "codeCompatibilityReport",
    "colamd",
    "collapse",
    "colon",
    "colorbar",
    "colorcube",
    "colormap",
    "colororder",
    "colperm",
    "combine",
    "comet",
    "comet3",
    "compan",
    "compass",
    "complex",
    "compose",
    "computer",
    "comserver",
    "cond",
    "condeig",
    "condensation",
    "condest",
    "coneplot",
    "conj",
    "conncomp",
    "containers.Map",
    "contains",
    "containsrange",
    "contour",
    "contour3",
    "contourc",
    "contourf",
    "contourslice",
    "contrast",
    "conv",
    "conv2",
    "convertCharsToStrings",
    "convertContainedStringsToChars",
    "convertStringsToChars",
    "convertTo",
    "convertvars",
    "convexHull",
    "convhull",
    "convhulln",
    "convn",
    "cool",
    "copper",
    "copyHDU",
    "copyfile",
    "copygraphics",
    "copyobj",
    "corrcoef",
    "cos",
    "cosd",
    "cosh",
    "cospi",
    "cot",
    "cotd",
    "coth",
    "count",
    "countcats",
    "cov",
    "cplxpair",
    "cputime",
    "createCategory",
    "createFile",
    "createImg",
    "createLabel",
    "createTbl",
    "criticalAlpha",
    "cross",
    "csc",
    "cscd",
    "csch",
    "ctranspose",
    "cummax",
    "cummin",
    "cumprod",
    "cumsum",
    "cumtrapz",
    "curl",
    "cylinder",
    "daspect",
    "datacursormode",
    "datastore",
    "datatip",
    "date",
    "datenum",
    "dateshift",
    "datestr",
    "datetick",
    "datetime",
    "datevec",
    "day",
    "days",
    "dbclear",
    "dbcont",
    "dbdown",
    "dbmex",
    "dbquit",
    "dbstack",
    "dbstatus",
    "dbstep",
    "dbstop",
    "dbtype",
    "dbup",
    "dde23",
    "ddeget",
    "ddensd",
    "ddesd",
    "ddeset",
    "deblank",
    "dec2base",
    "dec2bin",
    "dec2hex",
    "decic",
    "decomposition",
    "deconv",
    "deg2rad",
    "degree",
    "del2",
    "delaunay",
    "delaunayTriangulation",
    "delaunayn",
    "delete",
    "deleteCol",
    "deleteFile",
    "deleteHDU",
    "deleteKey",
    "deleteRecord",
    "deleteRows",
    "delevent",
    "delimitedTextImportOptions",
    "delsample",
    "delsamplefromcollection",
    "demo",
    "descriptor",
    "det",
    "details",
    "detectImportOptions",
    "detrend",
    "deval",
    "dfsearch",
    "diag",
    "dialog",
    "diary",
    "diff",
    "diffuse",
    "digitBoundary",
    "digitsPattern",
    "digraph",
    "dir",
    "disableDefaultInteractivity",
    "discretize",
    "disp",
    "display",
    "dissect",
    "distances",
    "dither",
    "divergence",
    "dmperm",
    "doc",
    "docsearch",
    "dos",
    "dot",
    "double",
    "drag",
    "dragrect",
    "drawnow",
    "dsearchn",
    "duration",
    "echo",
    "echodemo",
    "echotcpip",
    "edgeAttachments",
    "edgecount",
    "edges",
    "edit",
    "eig",
    "eigs",
    "ellipj",
    "ellipke",
    "ellipsoid",
    "empty",
    "enableDefaultInteractivity",
    "enableNETfromNetworkDrive",
    "enableservice",
    "endsWith",
    "enumeration",
    "eomday",
    "eps",
    "eq",
    "erase",
    "eraseBetween",
    "erf",
    "erfc",
    "erfcinv",
    "erfcx",
    "erfinv",
    "error",
    "errorbar",
    "errordlg",
    "etime",
    "etree",
    "etreeplot",
    "eval",
    "evalc",
    "evalin",
    "event.DynamicPropertyEvent",
    "event.EventData",
    "event.PropertyEvent",
    "event.hasListener",
    "event.listener",
    "event.proplistener",
    "eventlisteners",
    "events",
    "exceltime",
    "exist",
    "exit",
    "exp",
    "expand",
    "expint",
    "expm",
    "expm1",
    "export",
    "export2wsdlg",
    "exportapp",
    "exportgraphics",
    "exportsetupdlg",
    "extract",
    "extractAfter",
    "extractBefore",
    "extractBetween",
    "eye",
    "ezpolar",
    "faceNormal",
    "factor",
    "factorial",
    "false",
    "fclose",
    "fcontour",
    "feather",
    "featureEdges",
    "feof",
    "ferror",
    "feval",
    "fewerbins",
    "fft",
    "fft2",
    "fftn",
    "fftshift",
    "fftw",
    "fgetl",
    "fgets",
    "fieldnames",
    "figure",
    "figurepalette",
    "fileDatastore",
    "fileMode",
    "fileName",
    "fileattrib",
    "filemarker",
    "fileparts",
    "fileread",
    "filesep",
    "fill",
    "fill3",
    "fillmissing",
    "filloutliers",
    "filter",
    "filter2",
    "fimplicit",
    "fimplicit3",
    "find",
    "findCategory",
    "findEvent",
    "findFile",
    "findLabel",
    "findall",
    "findedge",
    "findfigs",
    "findgroups",
    "findnode",
    "findobj",
    "findprop",
    "finish",
    "fitsdisp",
    "fitsinfo",
    "fitsread",
    "fitswrite",
    "fix",
    "fixedWidthImportOptions",
    "flag",
    "flintmax",
    "flip",
    "flipedge",
    "fliplr",
    "flipud",
    "floor",
    "flow",
    "flush",
    "fmesh",
    "fminbnd",
    "fminsearch",
    "fopen",
    "format",
    "fplot",
    "fplot3",
    "fprintf",
    "frame2im",
    "fread",
    "freeBoundary",
    "freqspace",
    "frewind",
    "fscanf",
    "fseek",
    "fsurf",
    "ftell",
    "ftp",
    "full",
    "fullfile",
    "func2str",
    "function_handle",
    "functions",
    "functiontests",
    "funm",
    "fwrite",
    "fzero",
    "gallery",
    "gamma",
    "gammainc",
    "gammaincinv",
    "gammaln",
    "gather",
    "gca",
    "gcbf",
    "gcbo",
    "gcd",
    "gcf",
    "gcmr",
    "gco",
    "genpath",
    "geoaxes",
    "geobasemap",
    "geobubble",
    "geodensityplot",
    "geolimits",
    "geoplot",
    "geoscatter",
    "get",
    "getAColParms",
    "getAxes",
    "getBColParms",
    "getColName",
    "getColType",
    "getColorbar",
    "getConstantValue",
    "getEqColType",
    "getFileFormats",
    "getHDUnum",
    "getHDUtype",
    "getHdrSpace",
    "getImgSize",
    "getImgType",
    "getLayout",
    "getLegend",
    "getMockHistory",
    "getNumCols",
    "getNumHDUs",
    "getNumInputs",
    "getNumInputsImpl",
    "getNumOutputs",
    "getNumOutputsImpl",
    "getNumRows",
    "getOpenFiles",
    "getProfiles",
    "getPropertyGroupsImpl",
    "getReport",
    "getTimeStr",
    "getVersion",
    "getabstime",
    "getappdata",
    "getaudiodata",
    "getdatasamples",
    "getdatasamplesize",
    "getenv",
    "getfield",
    "getframe",
    "getinterpmethod",
    "getnext",
    "getpixelposition",
    "getplayer",
    "getpoints",
    "getpref",
    "getqualitydesc",
    "getrangefromclass",
    "getsamples",
    "getsampleusingtime",
    "gettimeseriesnames",
    "gettsafteratevent",
    "gettsafterevent",
    "gettsatevent",
    "gettsbeforeatevent",
    "gettsbeforeevent",
    "gettsbetweenevents",
    "getvaropts",
    "ginput",
    "gmres",
    "gobjects",
    "gplot",
    "grabcode",
    "gradient",
    "graph",
    "gray",
    "grid",
    "griddata",
    "griddatan",
    "griddedInterpolant",
    "groot",
    "groupcounts",
    "groupfilter",
    "groupsummary",
    "grouptransform",
    "gsvd",
    "gtext",
    "guidata",
    "guide",
    "guihandles",
    "gunzip",
    "gzip",
    "h5create",
    "h5disp",
    "h5info",
    "h5read",
    "h5readatt",
    "h5write",
    "h5writeatt",
    "hadamard",
    "handle",
    "hankel",
    "hasFactoryValue",
    "hasFrame",
    "hasGroup",
    "hasPersonalValue",
    "hasSetting",
    "hasTemporaryValue",
    "hasdata",
    "hasnext",
    "hdfan",
    "hdfdf24",
    "hdfdfr8",
    "hdfh",
    "hdfhd",
    "hdfhe",
    "hdfhx",
    "hdfinfo",
    "hdfml",
    "hdfpt",
    "hdfread",
    "hdfv",
    "hdfvf",
    "hdfvh",
    "hdfvs",
    "head",
    "heatmap",
    "height",
    "help",
    "helpdlg",
    "hess",
    "hex2dec",
    "hex2num",
    "hgexport",
    "hggroup",
    "hgtransform",
    "hidden",
    "highlight",
    "hilb",
    "histcounts",
    "histcounts2",
    "histogram",
    "histogram2",
    "hms",
    "hold",
    "holes",
    "home",
    "horzcat",
    "hot",
    "hour",
    "hours",
    "hover",
    "hsv",
    "hsv2rgb",
    "hypot",
    "i",
    "ichol",
    "idealfilter",
    "idivide",
    "ifft",
    "ifft2",
    "ifftn",
    "ifftshift",
    "ilu",
    "im2double",
    "im2frame",
    "im2gray",
    "im2java",
    "imag",
    "image",
    "imageDatastore",
    "imagesc",
    "imapprox",
    "imfinfo",
    "imformats",
    "imgCompress",
    "import",
    "importdata",
    "imread",
    "imresize",
    "imshow",
    "imtile",
    "imwrite",
    "inShape",
    "incenter",
    "incidence",
    "ind2rgb",
    "ind2sub",
    "indegree",
    "inedges",
    "infoImpl",
    "inmem",
    "inner2outer",
    "innerjoin",
    "inpolygon",
    "input",
    "inputParser",
    "inputdlg",
    "inputname",
    "insertATbl",
    "insertAfter",
    "insertBTbl",
    "insertBefore",
    "insertCol",
    "insertImg",
    "insertRows",
    "int16",
    "int2str",
    "int32",
    "int64",
    "int8",
    "integral",
    "integral2",
    "integral3",
    "interp1",
    "interp2",
    "interp3",
    "interpft",
    "interpn",
    "interpstreamspeed",
    "intersect",
    "intmax",
    "intmin",
    "inv",
    "invhilb",
    "ipermute",
    "iqr",
    "isCompressedImg",
    "isConnected",
    "isDone",
    "isDoneImpl",
    "isInactivePropertyImpl",
    "isInputSizeMutableImpl",
    "isInterior",
    "isKey",
    "isLoaded",
    "isLocked",
    "isMATLABReleaseOlderThan",
    "isPartitionable",
    "isStringScalar",
    "isa",
    "isaUnderlying",
    "isappdata",
    "isbanded",
    "isbetween",
    "iscalendarduration",
    "iscategorical",
    "iscategory",
    "iscell",
    "iscellstr",
    "ischange",
    "ischar",
    "iscolumn",
    "iscom",
    "isdag",
    "isdatetime",
    "isdiag",
    "isdst",
    "isduration",
    "isempty",
    "isenum",
    "isequal",
    "isequaln",
    "isevent",
    "isfield",
    "isfile",
    "isfinite",
    "isfloat",
    "isfolder",
    "isgraphics",
    "ishandle",
    "ishermitian",
    "ishold",
    "ishole",
    "isinf",
    "isinteger",
    "isinterface",
    "isinterior",
    "isisomorphic",
    "isjava",
    "iskeyword",
    "isletter",
    "islocalmax",
    "islocalmin",
    "islogical",
    "ismac",
    "ismatrix",
    "ismember",
    "ismembertol",
    "ismethod",
    "ismissing",
    "ismultigraph",
    "isnan",
    "isnat",
    "isnumeric",
    "isobject",
    "isocaps",
    "isocolors",
    "isomorphism",
    "isonormals",
    "isordinal",
    "isosurface",
    "isoutlier",
    "ispc",
    "isplaying",
    "ispref",
    "isprime",
    "isprop",
    "isprotected",
    "isreal",
    "isrecording",
    "isregular",
    "isrow",
    "isscalar",
    "issimplified",
    "issorted",
    "issortedrows",
    "isspace",
    "issparse",
    "isstring",
    "isstrprop",
    "isstruct",
    "isstudent",
    "issymmetric",
    "istable",
    "istall",
    "istimetable",
    "istril",
    "istriu",
    "isundefined",
    "isunix",
    "isvalid",
    "isvarname",
    "isvector",
    "isweekend",
    "j",
    "javaArray",
    "javaMethod",
    "javaMethodEDT",
    "javaObject",
    "javaObjectEDT",
    "javaaddpath",
    "javachk",
    "javaclasspath",
    "javarmpath",
    "jet",
    "join",
    "jsondecode",
    "jsonencode",
    "juliandate",
    "keyboard",
    "keys",
    "kron",
    "labeledge",
    "labelnode",
    "lag",
    "laplacian",
    "lastwarn",
    "layout",
    "lcm",
    "ldl",
    "leapseconds",
    "legend",
    "legendre",
    "length",
    "letterBoundary",
    "lettersPattern",
    "lib.pointer",
    "libfunctions",
    "libfunctionsview",
    "libisloaded",
    "libpointer",
    "libstruct",
    "license",
    "light",
    "lightangle",
    "lighting",
    "lin2mu",
    "line",
    "lineBoundary",
    "lines",
    "linkaxes",
    "linkdata",
    "linkprop",
    "linsolve",
    "linspace",
    "listModifiedFiles",
    "listRequiredFiles",
    "listdlg",
    "listener",
    "listfonts",
    "load",
    "loadObjectImpl",
    "loadlibrary",
    "loadobj",
    "localfunctions",
    "log",
    "log10",
    "log1p",
    "log2",
    "logical",
    "loglog",
    "logm",
    "logspace",
    "lookAheadBoundary",
    "lookBehindBoundary",
    "lookfor",
    "lower",
    "ls",
    "lscov",
    "lsqminnorm",
    "lsqnonneg",
    "lsqr",
    "lu",
    "magic",
    "makehgtform",
    "makima",
    "mapreduce",
    "mapreducer",
    "maskedPattern",
    "mat2cell",
    "mat2str",
    "matches",
    "material",
    "matfile",
    "matlab.System",
    "matlab.addons.disableAddon",
    "matlab.addons.enableAddon",
    "matlab.addons.install",
    "matlab.addons.installedAddons",
    "matlab.addons.isAddonEnabled",
    "matlab.addons.toolbox.installToolbox",
    "matlab.addons.toolbox.installedToolboxes",
    "matlab.addons.toolbox.packageToolbox",
    "matlab.addons.toolbox.toolboxVersion",
    "matlab.addons.toolbox.uninstallToolbox",
    "matlab.addons.uninstall",
    "matlab.apputil.create",
    "matlab.apputil.getInstalledAppInfo",
    "matlab.apputil.install",
    "matlab.apputil.package",
    "matlab.apputil.run",
    "matlab.apputil.uninstall",
    "matlab.codetools.requiredFilesAndProducts",
    "matlab.engine.engineName",
    "matlab.engine.isEngineShared",
    "matlab.engine.shareEngine",
    "matlab.exception.JavaException",
    "matlab.exception.PyException",
    "matlab.io.Datastore",
    "matlab.io.datastore.DsFileReader",
    "matlab.io.datastore.DsFileSet",
    "matlab.io.datastore.Partitionable",
    "matlab.io.datastore.Shuffleable",
    "matlab.io.hdf4.sd",
    "matlab.io.hdfeos.gd",
    "matlab.io.hdfeos.sw",
    "matlab.io.saveVariablesToScript",
    "matlab.lang.OnOffSwitchState",
    "matlab.lang.makeUniqueStrings",
    "matlab.lang.makeValidName",
    "matlab.mixin.Copyable",
    "matlab.mixin.CustomDisplay",
    "matlab.mixin.Heterogeneous",
    "matlab.mixin.SetGet",
    "matlab.mixin.SetGetExactNames",
    "matlab.mixin.util.PropertyGroup",
    "matlab.mock.AnyArguments",
    "matlab.mock.InteractionHistory",
    "matlab.mock.InteractionHistory.forMock",
    "matlab.mock.MethodCallBehavior",
    "matlab.mock.PropertyBehavior",
    "matlab.mock.PropertyGetBehavior",
    "matlab.mock.PropertySetBehavior",
    "matlab.mock.TestCase",
    "matlab.mock.actions.AssignOutputs",
    "matlab.mock.actions.Invoke",
    "matlab.mock.actions.ReturnStoredValue",
    "matlab.mock.actions.StoreValue",
    "matlab.mock.actions.ThrowException",
    "matlab.mock.constraints.Occurred",
    "matlab.mock.constraints.WasAccessed",
    "matlab.mock.constraints.WasCalled",
    "matlab.mock.constraints.WasSet",
    "matlab.net.ArrayFormat",
    "matlab.net.QueryParameter",
    "matlab.net.URI",
    "matlab.net.base64decode",
    "matlab.net.base64encode",
    "matlab.net.http.AuthInfo",
    "matlab.net.http.AuthenticationScheme",
    "matlab.net.http.Cookie",
    "matlab.net.http.CookieInfo",
    "matlab.net.http.Credentials",
    "matlab.net.http.Disposition",
    "matlab.net.http.HTTPException",
    "matlab.net.http.HTTPOptions",
    "matlab.net.http.HeaderField",
    "matlab.net.http.LogRecord",
    "matlab.net.http.MediaType",
    "matlab.net.http.Message",
    "matlab.net.http.MessageBody",
    "matlab.net.http.MessageType",
    "matlab.net.http.ProgressMonitor",
    "matlab.net.http.ProtocolVersion",
    "matlab.net.http.RequestLine",
    "matlab.net.http.RequestMessage",
    "matlab.net.http.RequestMethod",
    "matlab.net.http.ResponseMessage",
    "matlab.net.http.StartLine",
    "matlab.net.http.StatusClass",
    "matlab.net.http.StatusCode",
    "matlab.net.http.StatusLine",
    "matlab.net.http.field.AcceptField",
    "matlab.net.http.field.AuthenticateField",
    "matlab.net.http.field.AuthenticationInfoField",
    "matlab.net.http.field.AuthorizationField",
    "matlab.net.http.field.ContentDispositionField",
    "matlab.net.http.field.ContentLengthField",
    "matlab.net.http.field.ContentLocationField",
    "matlab.net.http.field.ContentTypeField",
    "matlab.net.http.field.CookieField",
    "matlab.net.http.field.DateField",
    "matlab.net.http.field.GenericField",
    "matlab.net.http.field.GenericParameterizedField",
    "matlab.net.http.field.HTTPDateField",
    "matlab.net.http.field.IntegerField",
    "matlab.net.http.field.LocationField",
    "matlab.net.http.field.MediaRangeField",
    "matlab.net.http.field.SetCookieField",
    "matlab.net.http.field.URIReferenceField",
    "matlab.net.http.io.BinaryConsumer",
    "matlab.net.http.io.ContentConsumer",
    "matlab.net.http.io.ContentProvider",
    "matlab.net.http.io.FileConsumer",
    "matlab.net.http.io.FileProvider",
    "matlab.net.http.io.FormProvider",
    "matlab.net.http.io.GenericConsumer",
    "matlab.net.http.io.GenericProvider",
    "matlab.net.http.io.ImageConsumer",
    "matlab.net.http.io.ImageProvider",
    "matlab.net.http.io.JSONConsumer",
    "matlab.net.http.io.JSONProvider",
    "matlab.net.http.io.MultipartConsumer",
    "matlab.net.http.io.MultipartFormProvider",
    "matlab.net.http.io.MultipartProvider",
    "matlab.net.http.io.StringConsumer",
    "matlab.net.http.io.StringProvider",
    "matlab.perftest.FixedTimeExperiment",
    "matlab.perftest.FrequentistTimeExperiment",
    "matlab.perftest.TestCase",
    "matlab.perftest.TimeExperiment",
    "matlab.system.mixin.FiniteSource",
    "matlab.tall.reduce",
    "matlab.tall.transform",
    "matlab.test.behavior.Missing",
    "matlab.uitest.TestCase",
    "matlab.uitest.TestCase.forInteractiveUse",
    "matlab.uitest.unlock",
    "matlab.unittest.Test",
    "matlab.unittest.TestCase",
    "matlab.unittest.TestResult",
    "matlab.unittest.TestRunner",
    "matlab.unittest.TestSuite",
    "matlab.unittest.constraints.BooleanConstraint",
    "matlab.unittest.constraints.Constraint",
    "matlab.unittest.constraints.Tolerance",
    "matlab.unittest.diagnostics.ConstraintDiagnostic",
    "matlab.unittest.diagnostics.Diagnostic",
    "matlab.unittest.fixtures.Fixture",
    "matlab.unittest.measurement.MeasurementResult",
    "matlab.unittest.plugins.OutputStream",
    "matlab.unittest.plugins.QualifyingPlugin",
    "matlab.unittest.plugins.TestRunnerPlugin",
    "matlab.wsdl.createWSDLClient",
    "matlab.wsdl.setWSDLToolPath",
    "matlabRelease",
    "matlabrc",
    "matlabroot",
    "max",
    "maxflow",
    "maxk",
    "mean",
    "median",
    "memmapfile",
    "memoize",
    "memory",
    "mergecats",
    "mergevars",
    "mesh",
    "meshc",
    "meshgrid",
    "meshz",
    "meta.ArrayDimension",
    "meta.DynamicProperty",
    "meta.EnumeratedValue",
    "meta.FixedDimension",
    "meta.MetaData",
    "meta.UnrestrictedDimension",
    "meta.Validation",
    "meta.abstractDetails",
    "meta.class",
    "meta.class.fromName",
    "meta.event",
    "meta.method",
    "meta.package",
    "meta.package.fromName",
    "meta.package.getAllPackages",
    "meta.property",
    "metaclass",
    "methodsview",
    "mex",
    "mexext",
    "mfilename",
    "mget",
    "milliseconds",
    "min",
    "mink",
    "minres",
    "minspantree",
    "minute",
    "minutes",
    "mislocked",
    "missing",
    "mkdir",
    "mkpp",
    "mldivide",
    "mlintrpt",
    "mlock",
    "mmfileinfo",
    "mod",
    "mode",
    "month",
    "more",
    "morebins",
    "movAbsHDU",
    "movNamHDU",
    "movRelHDU",
    "move",
    "movefile",
    "movegui",
    "movevars",
    "movie",
    "movmad",
    "movmax",
    "movmean",
    "movmedian",
    "movmin",
    "movprod",
    "movstd",
    "movsum",
    "movvar",
    "mpower",
    "mput",
    "mrdivide",
    "msgbox",
    "mtimes",
    "mu2lin",
    "multibandread",
    "multibandwrite",
    "munlock",
    "mustBeA",
    "mustBeFile",
    "mustBeFinite",
    "mustBeFloat",
    "mustBeFolder",
    "mustBeGreaterThan",
    "mustBeGreaterThanOrEqual",
    "mustBeInRange",
    "mustBeInteger",
    "mustBeLessThan",
    "mustBeLessThanOrEqual",
    "mustBeMember",
    "mustBeNegative",
    "mustBeNonNan",
    "mustBeNonempty",
    "mustBeNonnegative",
    "mustBeNonpositive",
    "mustBeNonsparse",
    "mustBeNonzero",
    "mustBeNonzeroLengthText",
    "mustBeNumeric",
    "mustBeNumericOrLogical",
    "mustBePositive",
    "mustBeReal",
    "mustBeScalarOrEmpty",
    "mustBeText",
    "mustBeTextScalar",
    "mustBeUnderlyingType",
    "mustBeValidVariableName",
    "mustBeVector",
    "namedPattern",
    "namedargs2cell",
    "namelengthmax",
    "nargin",
    "narginchk",
    "nargout",
    "nargoutchk",
    "native2unicode",
    "nccreate",
    "ncdisp",
    "nchoosek",
    "ncinfo",
    "ncread",
    "ncreadatt",
    "ncwrite",
    "ncwriteatt",
    "ncwriteschema",
    "ndgrid",
    "ndims",
    "nearest",
    "nearestNeighbor",
    "nearestvertex",
    "neighbors",
    "netcdf.abort",
    "netcdf.close",
    "netcdf.copyAtt",
    "netcdf.create",
    "netcdf.defDim",
    "netcdf.defGrp",
    "netcdf.defVar",
    "netcdf.defVarChunking",
    "netcdf.defVarDeflate",
    "netcdf.defVarFill",
    "netcdf.defVarFletcher32",
    "netcdf.delAtt",
    "netcdf.endDef",
    "netcdf.getAtt",
    "netcdf.getChunkCache",
    "netcdf.getConstant",
    "netcdf.getConstantNames",
    "netcdf.getVar",
    "netcdf.inq",
    "netcdf.inqAtt",
    "netcdf.inqAttID",
    "netcdf.inqAttName",
    "netcdf.inqDim",
    "netcdf.inqDimID",
    "netcdf.inqDimIDs",
    "netcdf.inqFormat",
    "netcdf.inqGrpName",
    "netcdf.inqGrpNameFull",
    "netcdf.inqGrpParent",
    "netcdf.inqGrps",
    "netcdf.inqLibVers",
    "netcdf.inqNcid",
    "netcdf.inqUnlimDims",
    "netcdf.inqVar",
    "netcdf.inqVarChunking",
    "netcdf.inqVarDeflate",
    "netcdf.inqVarFill",
    "netcdf.inqVarFletcher32",
    "netcdf.inqVarID",
    "netcdf.inqVarIDs",
    "netcdf.open",
    "netcdf.putAtt",
    "netcdf.putVar",
    "netcdf.reDef",
    "netcdf.renameAtt",
    "netcdf.renameDim",
    "netcdf.renameVar",
    "netcdf.setChunkCache",
    "netcdf.setDefaultFormat",
    "netcdf.setFill",
    "netcdf.sync",
    "newline",
    "newplot",
    "nextpow2",
    "nexttile",
    "nnz",
    "nonzeros",
    "norm",
    "normalize",
    "normest",
    "notify",
    "now",
    "nsidedpoly",
    "nthroot",
    "nufft",
    "null",
    "num2cell",
    "num2hex",
    "num2ruler",
    "num2str",
    "numArgumentsFromSubscript",
    "numRegions",
    "numboundaries",
    "numedges",
    "numel",
    "numnodes",
    "numpartitions",
    "numsides",
    "nzmax",
    "ode113",
    "ode15i",
    "ode15s",
    "ode23",
    "ode23s",
    "ode23t",
    "ode23tb",
    "ode45",
    "odeget",
    "odeset",
    "odextend",
    "onCleanup",
    "ones",
    "open",
    "openDiskFile",
    "openFile",
    "openProject",
    "openfig",
    "opengl",
    "openvar",
    "optimget",
    "optimset",
    "optionalPattern",
    "ordeig",
    "orderfields",
    "ordqz",
    "ordschur",
    "orient",
    "orth",
    "outdegree",
    "outedges",
    "outerjoin",
    "overlaps",
    "overlapsrange",
    "pack",
    "pad",
    "padecoef",
    "pagectranspose",
    "pagemtimes",
    "pagetranspose",
    "pan",
    "parallelplot",
    "pareto",
    "parquetinfo",
    "parquetread",
    "parquetwrite",
    "partition",
    "parula",
    "pascal",
    "patch",
    "path",
    "pathsep",
    "pathtool",
    "pattern",
    "pause",
    "pbaspect",
    "pcg",
    "pchip",
    "pcode",
    "pcolor",
    "pdepe",
    "pdeval",
    "peaks",
    "perimeter",
    "perl",
    "perms",
    "permute",
    "pi",
    "pie",
    "pie3",
    "pink",
    "pinv",
    "planerot",
    "play",
    "playblocking",
    "plot",
    "plot3",
    "plotbrowser",
    "plotedit",
    "plotmatrix",
    "plottools",
    "plus",
    "pointLocation",
    "pol2cart",
    "polaraxes",
    "polarhistogram",
    "polarplot",
    "polarscatter",
    "poly",
    "polyarea",
    "polybuffer",
    "polyder",
    "polyeig",
    "polyfit",
    "polyint",
    "polyshape",
    "polyval",
    "polyvalm",
    "posixtime",
    "possessivePattern",
    "pow2",
    "ppval",
    "predecessors",
    "prefdir",
    "preferences",
    "press",
    "preview",
    "primes",
    "print",
    "printdlg",
    "printopt",
    "printpreview",
    "prism",
    "processTunedPropertiesImpl",
    "prod",
    "profile",
    "propedit",
    "properties",
    "propertyeditor",
    "psi",
    "publish",
    "pwd",
    "pyargs",
    "pyenv",
    "qmr",
    "qr",
    "qrdelete",
    "qrinsert",
    "qrupdate",
    "quad2d",
    "quadgk",
    "quarter",
    "questdlg",
    "quit",
    "quiver",
    "quiver3",
    "qz",
    "rad2deg",
    "rand",
    "randi",
    "randn",
    "randperm",
    "rank",
    "rat",
    "rats",
    "rbbox",
    "rcond",
    "read",
    "readATblHdr",
    "readBTblHdr",
    "readCard",
    "readCol",
    "readFrame",
    "readImg",
    "readKey",
    "readKeyCmplx",
    "readKeyDbl",
    "readKeyLongLong",
    "readKeyLongStr",
    "readKeyUnit",
    "readRecord",
    "readall",
    "readcell",
    "readline",
    "readlines",
    "readmatrix",
    "readstruct",
    "readtable",
    "readtimetable",
    "readvars",
    "real",
    "reallog",
    "realmax",
    "realmin",
    "realpow",
    "realsqrt",
    "record",
    "recordblocking",
    "rectangle",
    "rectint",
    "recycle",
    "reducepatch",
    "reducevolume",
    "refresh",
    "refreshSourceControl",
    "refreshdata",
    "regexp",
    "regexpPattern",
    "regexpi",
    "regexprep",
    "regexptranslate",
    "regions",
    "registerevent",
    "regmatlabserver",
    "rehash",
    "release",
    "releaseImpl",
    "reload",
    "rem",
    "remove",
    "removeCategory",
    "removeFile",
    "removeGroup",
    "removeLabel",
    "removePath",
    "removeReference",
    "removeSetting",
    "removeShortcut",
    "removeShutdownFile",
    "removeStartupFile",
    "removeStyle",
    "removeToolbarExplorationButtons",
    "removecats",
    "removets",
    "removevars",
    "rename",
    "renamecats",
    "renamevars",
    "reordercats",
    "reordernodes",
    "repelem",
    "replace",
    "replaceBetween",
    "repmat",
    "resample",
    "rescale",
    "reset",
    "resetImpl",
    "reshape",
    "residue",
    "restoredefaultpath",
    "resume",
    "rethrow",
    "retime",
    "reverse",
    "rgb2gray",
    "rgb2hsv",
    "rgb2ind",
    "rgbplot",
    "ribbon",
    "rlim",
    "rmappdata",
    "rmboundary",
    "rmdir",
    "rmedge",
    "rmfield",
    "rmholes",
    "rmmissing",
    "rmnode",
    "rmoutliers",
    "rmpath",
    "rmpref",
    "rmprop",
    "rmslivers",
    "rng",
    "roots",
    "rosser",
    "rot90",
    "rotate",
    "rotate3d",
    "round",
    "rowfun",
    "rows2vars",
    "rref",
    "rsf2csf",
    "rtickangle",
    "rtickformat",
    "rticklabels",
    "rticks",
    "ruler2num",
    "run",
    "runChecks",
    "runperf",
    "runtests",
    "save",
    "saveObjectImpl",
    "saveas",
    "savefig",
    "saveobj",
    "savepath",
    "scale",
    "scatter",
    "scatter3",
    "scatteredInterpolant",
    "scatterhistogram",
    "schur",
    "scroll",
    "sec",
    "secd",
    "sech",
    "second",
    "seconds",
    "semilogx",
    "semilogy",
    "sendmail",
    "serialport",
    "serialportlist",
    "set",
    "setBscale",
    "setCompressionType",
    "setHCompScale",
    "setHCompSmooth",
    "setProperties",
    "setTileDim",
    "setTscale",
    "setabstime",
    "setappdata",
    "setcats",
    "setdiff",
    "setenv",
    "setfield",
    "setinterpmethod",
    "setpixelposition",
    "setpref",
    "settimeseriesnames",
    "settings",
    "setuniformtime",
    "setup",
    "setupImpl",
    "setvaropts",
    "setvartype",
    "setxor",
    "sgtitle",
    "shading",
    "sheetnames",
    "shg",
    "shiftdim",
    "shortestpath",
    "shortestpathtree",
    "showplottool",
    "shrinkfaces",
    "shuffle",
    "sign",
    "simplify",
    "sin",
    "sind",
    "single",
    "sinh",
    "sinpi",
    "size",
    "slice",
    "smooth3",
    "smoothdata",
    "snapnow",
    "sort",
    "sortboundaries",
    "sortregions",
    "sortrows",
    "sortx",
    "sorty",
    "sound",
    "soundsc",
    "spalloc",
    "sparse",
    "spaugment",
    "spconvert",
    "spdiags",
    "specular",
    "speye",
    "spfun",
    "sph2cart",
    "sphere",
    "spinmap",
    "spline",
    "split",
    "splitapply",
    "splitlines",
    "splitvars",
    "spones",
    "spparms",
    "sprand",
    "sprandn",
    "sprandsym",
    "sprank",
    "spreadsheetDatastore",
    "spreadsheetImportOptions",
    "spring",
    "sprintf",
    "spy",
    "sqrt",
    "sqrtm",
    "squeeze",
    "ss2tf",
    "sscanf",
    "stack",
    "stackedplot",
    "stairs",
    "standardizeMissing",
    "start",
    "startat",
    "startsWith",
    "startup",
    "std",
    "stem",
    "stem3",
    "step",
    "stepImpl",
    "stlread",
    "stlwrite",
    "stop",
    "str2double",
    "str2func",
    "str2num",
    "strcat",
    "strcmp",
    "strcmpi",
    "stream2",
    "stream3",
    "streamline",
    "streamparticles",
    "streamribbon",
    "streamslice",
    "streamtube",
    "strfind",
    "string",
    "strings",
    "strip",
    "strjoin",
    "strjust",
    "strlength",
    "strncmp",
    "strncmpi",
    "strrep",
    "strsplit",
    "strtok",
    "strtrim",
    "struct",
    "struct2cell",
    "struct2table",
    "structfun",
    "sub2ind",
    "subgraph",
    "subplot",
    "subsasgn",
    "subscribe",
    "subsindex",
    "subspace",
    "subsref",
    "substruct",
    "subtitle",
    "subtract",
    "subvolume",
    "successors",
    "sum",
    "summary",
    "summer",
    "superclasses",
    "surf",
    "surf2patch",
    "surface",
    "surfaceArea",
    "surfc",
    "surfl",
    "surfnorm",
    "svd",
    "svds",
    "swapbytes",
    "swarmchart",
    "swarmchart3",
    "sylvester",
    "symamd",
    "symbfact",
    "symmlq",
    "symrcm",
    "synchronize",
    "sysobjupdate",
    "system",
    "table",
    "table2array",
    "table2cell",
    "table2struct",
    "table2timetable",
    "tabularTextDatastore",
    "tail",
    "tall",
    "tallrng",
    "tan",
    "tand",
    "tanh",
    "tar",
    "tcpclient",
    "tempdir",
    "tempname",
    "testsuite",
    "tetramesh",
    "texlabel",
    "text",
    "textBoundary",
    "textscan",
    "textwrap",
    "tfqmr",
    "thetalim",
    "thetatickformat",
    "thetaticklabels",
    "thetaticks",
    "thingSpeakRead",
    "thingSpeakWrite",
    "throw",
    "throwAsCaller",
    "tic",
    "tiledlayout",
    "time",
    "timeit",
    "timeofday",
    "timer",
    "timerange",
    "timerfind",
    "timerfindall",
    "timeseries",
    "timetable",
    "timetable2table",
    "timezones",
    "title",
    "toc",
    "todatenum",
    "toeplitz",
    "toolboxdir",
    "topkrows",
    "toposort",
    "trace",
    "transclosure",
    "transform",
    "translate",
    "transpose",
    "transreduction",
    "trapz",
    "treelayout",
    "treeplot",
    "triangulation",
    "tril",
    "trimesh",
    "triplot",
    "trisurf",
    "triu",
    "true",
    "tscollection",
    "tsdata.event",
    "tsearchn",
    "turbo",
    "turningdist",
    "type",
    "typecast",
    "tzoffset",
    "uialert",
    "uiaxes",
    "uibutton",
    "uibuttongroup",
    "uicheckbox",
    "uiconfirm",
    "uicontextmenu",
    "uicontrol",
    "uidatepicker",
    "uidropdown",
    "uieditfield",
    "uifigure",
    "uigauge",
    "uigetdir",
    "uigetfile",
    "uigetpref",
    "uigridlayout",
    "uihtml",
    "uiimage",
    "uiknob",
    "uilabel",
    "uilamp",
    "uilistbox",
    "uimenu",
    "uint16",
    "uint32",
    "uint64",
    "uint8",
    "uiopen",
    "uipanel",
    "uiprogressdlg",
    "uipushtool",
    "uiputfile",
    "uiradiobutton",
    "uiresume",
    "uisave",
    "uisetcolor",
    "uisetfont",
    "uisetpref",
    "uislider",
    "uispinner",
    "uistack",
    "uistyle",
    "uiswitch",
    "uitab",
    "uitabgroup",
    "uitable",
    "uitextarea",
    "uitogglebutton",
    "uitoggletool",
    "uitoolbar",
    "uitree",
    "uitreenode",
    "uiwait",
    "uminus",
    "underlyingType",
    "underlyingValue",
    "unicode2native",
    "union",
    "unique",
    "uniquetol",
    "unix",
    "unloadlibrary",
    "unmesh",
    "unmkpp",
    "unregisterallevents",
    "unregisterevent",
    "unstack",
    "unsubscribe",
    "untar",
    "unwrap",
    "unzip",
    "update",
    "uplus",
    "upper",
    "usejava",
    "userpath",
    "validateFunctionSignaturesJSON",
    "validateInputsImpl",
    "validatePropertiesImpl",
    "validateattributes",
    "validatecolor",
    "validatestring",
    "values",
    "vander",
    "var",
    "varargin",
    "varargout",
    "varfun",
    "vartype",
    "vecnorm",
    "ver",
    "verLessThan",
    "version",
    "vertcat",
    "vertexAttachments",
    "vertexNormal",
    "view",
    "viewmtx",
    "visdiff",
    "volume",
    "volumebounds",
    "voronoi",
    "voronoiDiagram",
    "voronoin",
    "wait",
    "waitbar",
    "waitfor",
    "waitforbuttonpress",
    "warndlg",
    "warning",
    "waterfall",
    "web",
    "weboptions",
    "webread",
    "websave",
    "webwrite",
    "week",
    "weekday",
    "what",
    "which",
    "whitespaceBoundary",
    "whitespacePattern",
    "who",
    "whos",
    "width",
    "wildcardPattern",
    "wilkinson",
    "winopen",
    "winqueryreg",
    "winter",
    "withinrange",
    "withtol",
    "wordcloud",
    "write",
    "writeChecksum",
    "writeCol",
    "writeComment",
    "writeDate",
    "writeHistory",
    "writeImg",
    "writeKey",
    "writeKeyUnit",
    "writeVideo",
    "writeall",
    "writecell",
    "writeline",
    "writematrix",
    "writestruct",
    "writetable",
    "writetimetable",
    "xcorr",
    "xcov",
    "xlabel",
    "xlim",
    "xline",
    "xmlread",
    "xmlwrite",
    "xor",
    "xslt",
    "xtickangle",
    "xtickformat",
    "xticklabels",
    "xticks",
    "year",
    "years",
    "ylabel",
    "ylim",
    "yline",
    "ymd",
    "ytickangle",
    "ytickformat",
    "yticklabels",
    "yticks",
    "yyaxis",
    "yyyymmdd",
    "zeros",
    "zip",
    "zlabel",
    "zlim",
    "zoom",
    "ztickangle",
    "ztickformat",
    "zticklabels",
    "zticks",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(code: &str) -> Vec<(Tok, String)> {
        let mut out = Vec::new();
        lex(code, &mut out);
        out.into_iter()
            .map(|t| (t.kind, t.text.into_owned()))
            .collect()
    }

    fn tok(kind: Tok, text: &str) -> (Tok, String) {
        (kind, text.to_owned())
    }

    #[test]
    fn sorted() {
        assert!(BUILTINS.windows(2).all(|w| w[0] < w[1]));
        let dots = BUILTINS.iter().map(|b| b.matches('.').count()).max();
        assert_eq!(dots, Some(MAX_DOTS));
    }

    #[test]
    fn numbers() {
        assert_eq!(number("1.5e3"), Some((token::NUMBER_FLOAT, 5)));
        assert_eq!(number("1."), Some((token::NUMBER_FLOAT, 2)));
        assert_eq!(number("1.e"), Some((token::NUMBER_INTEGER, 1)));
        assert_eq!(number("1i"), None);
        assert_eq!(number(".5"), Some((token::NUMBER_FLOAT, 2)));
    }

    #[test]
    fn commands() {
        // A builtin at the very start of a line is no command, but one
        // after whitespace is.
        let t = toks("hold on\n");
        assert_eq!(t[0], tok(token::NAME_BUILTIN, "hold"));
        assert_eq!(t[2], tok(token::NAME, "on"));
        let t = toks("  hold on\n");
        assert_eq!(t[1], tok(token::NAME, "hold"));
        assert_eq!(t[3], tok(token::STRING, "on"));
    }

    #[test]
    fn declaration() {
        let t = toks("function [a, b] = f(x)\n");
        assert_eq!(t[2], tok(token::NAME_FUNCTION, "[a, b] = f"));
        let t = toks("function y = f(x(1)) % (c)\n");
        assert_eq!(t[6], tok(token::NAME_FUNCTION, "f(x(1)) % "));
        let t = toks("function ( b\n= f(x)\n");
        assert_eq!(t[4], tok(token::TEXT, "b"));
    }

    #[test]
    fn long_inputs() {
        // Linear time on what a regular expression would scan again.
        let n = 100_000;
        for code in [
            format!("x = '{}\n", "a".repeat(n)),
            format!("function {}\n", "=".repeat(n)),
            format!("function a{}(x)\n", "=a".repeat(n)),
            format!("%{{\n{}x", "\n".repeat(n)),
            format!("x = \"{}", "a".repeat(n)),
            format!("function {}\n", "[".repeat(n)),
            format!("function {}(\n", " ".repeat(n)),
            format!("x = {}\n", "é".repeat(n)),
            format!("properties ({}\n", "a".repeat(n)),
            format!("x = {}\n", "'\"".repeat(n)),
            format!("b {}\n", "'a".repeat(n)),
        ] {
            let t = toks(&code);
            assert_eq!(t.iter().map(|t| t.1.as_str()).collect::<String>(), code);
        }
    }
}
