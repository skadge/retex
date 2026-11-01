//! Pygments' `yaml` lexer, as observed.
//!
//! The lexer follows the indentation of block collections. A line starts
//! with its indentation (spaces before a character other than whitespace;
//! anything else is an error, and the line starts again after it), then
//! the `-`, `?` and `:` indicators (`Punctuation.Indicator`, followed by
//! a space or the end of the line) of the nodes that start there. Each of
//! them, each key and each other `:` indicator sets the indentation, to
//! that of its node (the line's, or after the indicators before it); a
//! line indented less pops back to the enclosing levels, and when it
//! falls between two its indentation is in part an error
//! (`Text.Whitespace.Error`: what is beyond the level, or only the last
//! space at the top). Comment lines and blank lines are only whitespace
//! and comments. `---` and `...` (`Name.Namespace`) and the `%YAML` and
//! `%TAG` directives (`Name.Tag`, with a number and tags) start again at
//! the top.
//!
//! A key (the longest start of the line, or of what follows a quoted
//! scalar or a flow collection, up to a `:` followed by a space or the end
//! of the line, without `? , [ ] { } # " '`) is `Name.Tag`, and its `:`
//! `Punctuation`; `&anchor` is `Name.Label`, `*alias` `Name.Variable`,
//! `!tag` `Keyword.Type`, `#` starts a comment. A plain scalar
//! (`Literal.Scalar.Plain`, one token per word and per run of inner
//! spaces) goes on over the next lines indented more than its node (but
//! not on a line starting with `---` or `...`), where a `#` is plain too;
//! `:` followed by a space ends it (an indicator, or the start of a key).
//! Tabs are errors, and so is whitespace other than spaces and newlines
//! and what cannot start a node where a node starts.
//!
//! Quoted scalars are strings, their inner spaces `Name.Variable`, their
//! hexadecimal escapes (and `''`) `String.Escape`, other escapes of double
//! quoted scalars strings, and invalid ones errors. In flow collections
//! (`[ ]` and `{ }`, with indicators `,`, `:` and `?`), plain scalars are
//! `Name.Variable` (and go on over lines), and the keys of mappings (with
//! the spaces before them, up to the first `:`, followed by a space)
//! `Name.Tag`. A block scalar (`|` or `>`, with its indicators, then from
//! a space on only whitespace and a comment) has its lines
//! `Name.Constant`, after their indentation; it ends at the first line
//! indented less than its first one (or than its indentation indicator
//! says).
//!
//! When no rule matches a newline (in a directive), it is plain text and
//! the lexer starts again at the top level, keeping the indentation.

use crate::Token;
use crate::scan::{Scanner, is_ident as is_word, is_space};
use crate::token::{self, Tok};

/// `Literal.Scalar.Plain`, a type of the YAML lexer only.
const PLAIN: Tok = "l+lScalar+lScalarPlain";
/// `Punctuation.Indicator`.
const INDICATOR: Tok = "p+pIndicator";
/// `Text.Whitespace.Error`.
const WHITESPACE_ERROR: Tok = "+w+wError";

/// What the lexer is in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// The start of a line, in block context.
    Line,
    /// In a line, in block context.
    Block,
    /// A plain scalar, in block context.
    Plain,
    /// A flow sequence or (`map`) mapping.
    Flow { map: bool },
    /// A plain scalar in a flow collection.
    FlowPlain,
    /// A quoted scalar.
    Quoted { double: bool },
    /// The header of a block scalar (`ignored`: after a space, where only
    /// whitespace and a comment may follow).
    Header { ignored: bool },
    /// The lines of a block scalar.
    Content,
    /// The rest of a directive: whitespace and a comment.
    Ignored,
    /// After `%YAML`.
    Version,
    /// After `%TAG`.
    Handle,
    /// After the handle of `%TAG`.
    Prefix,
}

/// The characters that cannot be in a key (outside the `:` rule).
const NOT_IN_KEY: &str = "?,[]{}#\"'";

/// The characters that cannot be in a key of a flow mapping.
const NOT_IN_FLOW_KEY: &str = "?,[]{}\"'";

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut l = Lexer {
        s: Scanner::new(code, out),
        stack: vec![State::Line],
        indent: -1,
        indents: Vec::new(),
        next_indent: 0,
        cont: false,
        parent: -1,
        explicit: None,
        block_indent: None,
        block_ahead: None,
        flow_ahead: None,
    };
    while !l.s.done() {
        let state = *l.stack.last().expect("state");
        let matched = match state {
            State::Line => l.line(),
            State::Block => l.block(),
            State::Plain => l.plain(),
            State::Flow { map } => l.flow(map),
            State::FlowPlain => l.flow_plain(),
            State::Quoted { double } => l.quoted(double),
            State::Header { ignored } => l.header(ignored),
            State::Content => {
                l.content();
                true
            }
            State::Ignored => l.ignored(),
            State::Version => l.version(),
            State::Handle => l.handle(),
            State::Prefix => l.prefix(),
        };
        if !matched {
            if l.s.starts_with("\n") {
                l.s.push(token::TEXT, 1);
                l.stack = vec![State::Line];
            } else {
                l.error();
            }
        }
    }
}

struct Lexer<'a, 'o> {
    s: Scanner<'a, 'o>,
    stack: Vec<State>,
    /// The indentation of the current block collection (-1 at the top).
    indent: isize,
    /// The indentations of the enclosing ones.
    indents: Vec<isize>,
    /// The indentation of the next node of the line.
    next_indent: isize,
    /// Whether the line ended in a plain scalar (which may go on).
    cont: bool,
    /// The indentation of the node of a block scalar.
    parent: isize,
    /// The indentation indicator of a block scalar.
    explicit: Option<isize>,
    /// The indentation of the lines of a block scalar, once known.
    block_indent: Option<usize>,
    /// What the rule of block keys found ahead.
    block_ahead: Option<Ahead>,
    /// What the rule of flow keys found ahead.
    flow_ahead: Option<Ahead>,
}

/// Whether `c` (the next character, if any) ends an indicator: a space or
/// the end of the line.
fn ends_indicator(c: Option<char>) -> bool {
    matches!(c, None | Some(' ' | '\n'))
}

/// Whether `c` may be in a tag.
fn is_tag(c: char) -> bool {
    is_word(c) || "-;/?:@&=+$,.!~*'()[]%#".contains(c)
}

/// The length of the run of spaces at the start of `r`.
fn spaces(r: &str) -> usize {
    r.len() - r.trim_start_matches(' ').len()
}

/// What the key rules found ahead of a position: the first character
/// that stops a key from there (`stop`), and the last `:` before it that
/// may end a key (block keys) or whether `stop` is such a `:` (flow
/// keys). It holds for all the positions up to `stop`, so that the rules
/// look at each character once.
#[derive(Clone, Copy)]
struct Ahead {
    from: usize,
    stop: usize,
    colon: Option<usize>,
}

impl Ahead {
    fn holds(this: Option<Ahead>, pos: usize) -> Option<Ahead> {
        this.filter(|a| a.from <= pos && pos <= a.stop)
    }
}

/// Whether a `:` at `i` in `src` may end a key (a space or the end of the
/// line follows).
fn key_colon(src: &str, i: usize) -> bool {
    src[i..].starts_with(':') && ends_indicator(src[i + 1..].chars().next())
}

/// The length of the tag at the start of `r` (which starts with `!`).
fn tag(r: &str) -> usize {
    let body = &r[1..];
    if let Some(v) = body.strip_prefix('<') {
        let n = v.find(|c| !is_tag(c)).unwrap_or(v.len());
        if n > 0 && v[n..].starts_with('>') {
            return n + 3;
        }
    }
    1 + body.find(|c| !is_tag(c)).unwrap_or(body.len())
}

impl Lexer<'_, '_> {
    fn top(&mut self) -> &mut State {
        self.stack.last_mut().expect("state")
    }

    fn error(&mut self) {
        let n = self.s.peek().map_or(1, char::len_utf8);
        self.s.push(token::ERROR, n);
    }

    /// The run of newlines at the position, as whitespace.
    fn newlines(&mut self) {
        let start = self.s.pos;
        self.s.eat_while(|c| c == '\n');
        self.s.token(token::WHITESPACE, start);
    }

    /// The length of the block key at the position (without its `:`).
    fn block_key(&mut self) -> Option<usize> {
        let (src, pos) = (self.s.src, self.s.pos);
        let first = src[pos..].chars().next()?;
        if first == ' ' || first == '\n' || NOT_IN_KEY.contains(first) {
            return None;
        }
        let a = Ahead::holds(self.block_ahead, pos).unwrap_or_else(|| {
            let r = &src[pos..];
            let stop = pos
                + r.find(|c| c == '\n' || NOT_IN_KEY.contains(c))
                    .unwrap_or(r.len());
            let colon = src[pos..stop]
                .rmatch_indices(':')
                .map(|(i, _)| pos + i)
                .find(|&i| key_colon(src, i));
            Ahead {
                from: pos,
                stop,
                colon,
            }
        });
        self.block_ahead = Some(a);
        // The longest key: up to the last `:` (not at the position).
        a.colon.filter(|&i| i > pos).map(|i| i - pos)
    }

    /// The length of the key of a flow mapping at the position, spaces
    /// before it included (without its `:`, the first one).
    fn flow_key(&mut self) -> Option<usize> {
        let (src, pos) = (self.s.src, self.s.pos);
        let a = Ahead::holds(self.flow_ahead, pos).unwrap_or_else(|| {
            let r = &src[pos..];
            let stop = pos
                + r.find(|c| c == ':' || c == '\n' || NOT_IN_FLOW_KEY.contains(c))
                    .unwrap_or(r.len());
            Ahead {
                from: pos,
                stop,
                colon: key_colon(src, stop).then_some(stop),
            }
        });
        self.flow_ahead = Some(a);
        a.colon.filter(|&i| i > pos).map(|i| i - pos)
    }

    /// A block collection at indentation `n`.
    fn set_indent(&mut self, n: isize) {
        if n > self.indent {
            self.indents.push(self.indent);
            self.indent = n;
        }
    }

    /// The start of a line in block context (again after errors).
    fn line(&mut self) -> bool {
        let r = self.s.rest();
        let n = spaces(r);
        let after = &r[n..];
        let bol = self.s.prev().is_none_or(|c| c == '\n');
        let dashes = n == 0 && bol && (after.starts_with("---") || after.starts_with("..."));
        let marker = dashes && ends_indicator(after[3..].chars().next());
        if marker {
            self.s.push(token::NAME_NAMESPACE, 3);
            self.indent = -1;
            self.indents.clear();
            self.next_indent = 0;
            self.cont = false;
            *self.top() = State::Block;
            return true;
        }
        // (Not on a line starting with `---` or `...`, as observed.)
        if self.cont && n as isize > self.indent && !dashes {
            // Plain again: it goes on if the line ends in it.
            self.cont = false;
            self.s.push(token::WHITESPACE, n);
            *self.top() = State::Plain;
            return true;
        }
        self.cont = false;
        if n == 0 && bol {
            for (name, state) in [("%YAML", State::Version), ("%TAG", State::Handle)] {
                if after.starts_with(name) && ends_indicator(after[name.len()..].chars().next()) {
                    self.s.push(token::NAME_TAG, name.len());
                    self.indent = -1;
                    self.indents.clear();
                    *self.top() = state;
                    return true;
                }
            }
        }
        if after.is_empty() || after.starts_with('\n') || after.starts_with('#') {
            self.s.push(token::WHITESPACE, n);
            *self.top() = State::Block;
            return true;
        }
        // The indentation, before a character other than whitespace; else
        // an error (and the line starts again after it).
        if after.chars().next().is_some_and(is_space) {
            return false;
        }
        let ni = n as isize;
        if ni < self.indent {
            while ni < self.indent {
                self.indent = self.indents.pop().unwrap_or(-1);
            }
            if ni != self.indent && n > 0 {
                // As Python's slices: up to the level, or all but the
                // last space at the top (-1).
                let good = if self.indent < 0 {
                    n - 1
                } else {
                    self.indent as usize
                };
                self.s.push(token::WHITESPACE, good);
                self.s.push(WHITESPACE_ERROR, n - good);
            } else {
                self.s.push(token::WHITESPACE, n);
            }
        } else {
            self.s.push(token::WHITESPACE, n);
        }
        self.next_indent = ni;
        // The indicators of the nodes that start here, each of them at
        // the indentation of its node.
        loop {
            let r = self.s.rest();
            let mut it = r.chars();
            match (it.next(), it.next()) {
                (Some(c), next) if "-?:".contains(c) && ends_indicator(next) => {
                    self.set_indent(self.next_indent);
                    self.s.push(INDICATOR, 1);
                    let sp = spaces(&r[1..]);
                    self.s.push(token::WHITESPACE, sp);
                    self.next_indent += 1 + sp as isize;
                }
                _ => break,
            }
        }
        *self.top() = State::Block;
        true
    }

    /// In a line in block context.
    fn block(&mut self) -> bool {
        let r = self.s.rest();
        let Some(c) = r.chars().next() else {
            return false;
        };
        let next = r[c.len_utf8()..].chars().next();
        if c == '\n' {
            self.newlines();
            *self.top() = State::Line;
            return true;
        }
        if let Some(n) = self.block_key() {
            self.s.push(token::NAME_TAG, n);
            self.s.push(token::PUNCTUATION, 1);
            self.set_indent(self.next_indent);
            *self.top() = State::Block;
            return true;
        }
        match c {
            ' ' => {
                let n = spaces(r);
                self.s.push(token::WHITESPACE, n);
            }
            '#' => self.comment(),
            ':' if ends_indicator(next) => {
                self.s.push(INDICATOR, 1);
                self.set_indent(self.next_indent);
                *self.top() = State::Block;
            }
            '|' | '>' => {
                self.s.push(INDICATOR, 1);
                self.parent = self.indent;
                self.explicit = None;
                *self.top() = State::Header { ignored: false };
            }
            '[' | '{' => {
                self.s.push(INDICATOR, 1);
                *self.top() = State::Block;
                self.stack.push(State::Flow { map: c == '{' });
            }
            '"' | '\'' => {
                self.s.push(token::STRING, 1);
                *self.top() = State::Block;
                self.stack.push(State::Quoted { double: c == '"' });
            }
            _ if self.node_property() => *self.top() = State::Block,
            _ if !is_space(c) && !"-?:,[]{}#&*!|>'\"%@`".contains(c)
                || "-?:".contains(c) && next.is_some_and(|c| !is_space(c)) =>
            {
                *self.top() = State::Plain;
            }
            _ => return false,
        }
        true
    }

    /// An anchor, an alias or a tag.
    fn node_property(&mut self) -> bool {
        let r = self.s.rest();
        let name = |r: &str| r.find(|c| !(is_word(c) || c == '-')).unwrap_or(r.len());
        if let Some(a) = r.strip_prefix('&')
            && name(a) > 0
        {
            self.s.push(token::NAME_LABEL, 1 + name(a));
        } else if let Some(a) = r.strip_prefix('*')
            && name(a) > 0
        {
            self.s.push(token::NAME_VARIABLE, 1 + name(a));
        } else if r.starts_with('!') {
            self.s.push(token::KEYWORD_TYPE, tag(r));
        } else {
            return false;
        }
        true
    }

    /// A comment, to the end of the line.
    fn comment(&mut self) {
        let r = self.s.rest();
        let n = r.find('\n').unwrap_or(r.len());
        self.s.push(token::COMMENT_SINGLE, n);
    }

    /// A plain scalar in block context.
    fn plain(&mut self) -> bool {
        let r = self.s.rest();
        let Some(c) = r.chars().next() else {
            return false;
        };
        match c {
            '\n' => {
                self.newlines();
                self.cont = true;
                *self.top() = State::Line;
            }
            ' ' => {
                let n = spaces(r);
                match r[n..].chars().next() {
                    None | Some('\n') => self.s.push(token::WHITESPACE, n),
                    Some('#') => {
                        self.s.push(token::WHITESPACE, n);
                        *self.top() = State::Block;
                    }
                    Some(':') if ends_indicator(r[n + 1..].chars().next()) => {
                        self.s.push(token::WHITESPACE, n);
                    }
                    _ => self.s.push(PLAIN, n),
                }
            }
            _ if is_space(c) => self.error(),
            // The end of the scalar: a key from there (`: b: c`), or the
            // indicator.
            ':' if ends_indicator(r[1..].chars().next()) => *self.top() = State::Block,
            _ => {
                let mut it = r.char_indices().peekable();
                let mut n = r.len();
                while let Some((i, c)) = it.next() {
                    let stop = match c {
                        ':' => it.peek().is_none_or(|&(_, c)| is_space(c)),
                        _ => is_space(c),
                    };
                    if stop {
                        n = i;
                        break;
                    }
                }
                if n == 0 {
                    return false;
                }
                self.s.push(PLAIN, n);
            }
        }
        true
    }

    /// In a flow collection.
    fn flow(&mut self, map: bool) -> bool {
        let r = self.s.rest();
        let Some(c) = r.chars().next() else {
            return false;
        };
        if map && let Some(n) = self.flow_key() {
            self.s.push(token::NAME_TAG, n);
            self.s.push(token::PUNCTUATION, 1);
            return true;
        }
        match c {
            '\n' => self.newlines(),
            ' ' => {
                let n = spaces(r);
                self.s.push(token::WHITESPACE, n);
            }
            '#' => self.comment(),
            '[' | '{' => {
                self.s.push(INDICATOR, 1);
                self.stack.push(State::Flow { map: c == '{' });
            }
            ']' | '}' if (c == '}') == map => {
                self.s.push(INDICATOR, 1);
                self.stack.pop();
            }
            ',' | ':' => self.s.push(INDICATOR, 1),
            '?' => self.s.push(INDICATOR, 1),
            '"' | '\'' => {
                self.s.push(token::STRING, 1);
                self.stack.push(State::Quoted { double: c == '"' });
            }
            _ if self.node_property() => {}
            _ if !is_space(c) && !",[]{}#&*!|>'\"%@`:".contains(c) => {
                self.stack.push(State::FlowPlain);
            }
            _ => return false,
        }
        true
    }

    /// A plain scalar in a flow collection.
    fn flow_plain(&mut self) -> bool {
        let r = self.s.rest();
        let ends = |c: char| is_space(c) || ",[]{}:?".contains(c);
        match r.chars().next() {
            // It goes on over the next lines (where a `#` is plain).
            Some('\n') => self.newlines(),
            Some(' ') => {
                let n = spaces(r);
                let bol = self.s.prev() == Some('\n');
                match r[n..].chars().next() {
                    Some(c) if !bol && !ends(c) && c != '#' => self.s.push(token::NAME_VARIABLE, n),
                    Some('#') => {
                        self.s.push(token::WHITESPACE, n);
                        self.stack.pop();
                    }
                    _ => self.s.push(token::WHITESPACE, n),
                }
            }
            Some(c) if is_space(c) => self.error(),
            Some(c) if !ends(c) => {
                let n = r.find(ends).unwrap_or(r.len());
                self.s.push(token::NAME_VARIABLE, n);
            }
            _ => {
                self.stack.pop();
            }
        }
        true
    }

    /// In a quoted scalar.
    fn quoted(&mut self, double: bool) -> bool {
        let r = self.s.rest();
        let Some(c) = r.chars().next() else {
            return false;
        };
        let quote = if double { '"' } else { '\'' };
        match c {
            _ if c == quote && !double && r.starts_with("''") => {
                self.s.push(token::STRING_ESCAPE, 2);
            }
            _ if c == quote => {
                self.s.push(token::STRING, 1);
                self.stack.pop();
            }
            '\\' if double => return self.escape(),
            '\n' => self.newlines(),
            ' ' => {
                let n = spaces(r);
                let edge = self.s.prev() == Some('\n') || r[n..].starts_with('\n');
                let kind = if edge {
                    token::WHITESPACE
                } else {
                    token::NAME_VARIABLE
                };
                self.s.push(kind, n);
            }
            _ if is_space(c) => self.error(),
            _ => {
                let n = r
                    .find(|c: char| is_space(c) || c == quote || double && c == '\\')
                    .unwrap_or(r.len());
                self.s.push(token::STRING, n);
            }
        }
        true
    }

    /// An escape in a double-quoted scalar.
    fn escape(&mut self) -> bool {
        let r = &self.s.rest()[1..];
        let Some(c) = r.chars().next() else {
            return false;
        };
        let hex = |n: usize| {
            r.len() > n
                && r[1..]
                    .chars()
                    .take(n)
                    .filter(char::is_ascii_hexdigit)
                    .count()
                    == n
        };
        match c {
            'x' if hex(2) => self.s.push(token::STRING_ESCAPE, 4),
            'u' if hex(4) => self.s.push(token::STRING_ESCAPE, 6),
            'U' if hex(8) => self.s.push(token::STRING_ESCAPE, 10),
            _ if "0abt\tnvfre \"\\N_LP\n".contains(c) => self.s.push(token::STRING, 2),
            _ => self.error(),
        }
        true
    }

    /// The rest of the line of `|` or `>`.
    fn header(&mut self, ignored: bool) -> bool {
        let r = self.s.rest();
        let Some(c) = r.chars().next() else {
            return false;
        };
        if c == '\n' {
            self.s.push(token::WHITESPACE, 1);
            // (At the top, as from a node at 0.)
            self.block_indent = self.explicit.map(|d| (self.parent.max(0) + d) as usize);
            *self.top() = State::Content;
            return true;
        }
        if ignored {
            return self.ignored_rest();
        }
        // The chomping and indentation indicators (anywhere before a
        // space, as observed), then from a space on only whitespace and a
        // comment.
        let b = r.as_bytes();
        let digit = |i: usize| b.get(i).is_some_and(|d| (b'1'..=b'9').contains(d));
        let sign = |i: usize| matches!(b.get(i), Some(b'+' | b'-'));
        let n = if sign(0) {
            1 + digit(1) as usize
        } else if digit(0) {
            1 + sign(1) as usize
        } else {
            0
        };
        if n > 0 && ends_indicator(r[n..].chars().next()) {
            self.explicit = r[..n]
                .bytes()
                .find(u8::is_ascii_digit)
                .map(|d| (d - b'0') as isize);
            self.s.push(INDICATOR, n);
        } else if c == ' ' {
            *self.top() = State::Header { ignored: true };
        } else {
            return false;
        }
        true
    }

    /// Whitespace before a comment or the end of the line, or a comment
    /// (the newline is not done).
    fn ignored_rest(&mut self) -> bool {
        let r = self.s.rest();
        match r.chars().next() {
            Some(' ') => {
                let n = spaces(r);
                if !matches!(r[n..].chars().next(), None | Some('\n' | '#')) {
                    return false;
                }
                self.s.push(token::WHITESPACE, n);
            }
            Some('#') => self.comment(),
            _ => return false,
        }
        true
    }

    /// A line of a block scalar (or the end of it).
    fn content(&mut self) {
        let r = self.s.rest();
        let n = spaces(r);
        let after = &r[n..];
        let marker = n == 0
            && (after.starts_with("---") || after.starts_with("..."))
            && ends_indicator(after[3..].chars().next());
        if marker {
            *self.top() = State::Line;
            return;
        }
        let blank = after.is_empty() || after.starts_with('\n');
        if !blank {
            let bi = match self.block_indent {
                Some(bi) => bi,
                None if n as isize > self.parent && n > 0 => n,
                None => usize::MAX,
            };
            if n < bi || n == 0 {
                *self.top() = State::Line;
                return;
            }
            self.block_indent = Some(bi);
            self.s.push(token::WHITESPACE, n);
            // The text, without whitespace other than spaces and tabs
            // (errors).
            let line = &after[..after.find('\n').unwrap_or(after.len())];
            let mut run = 0;
            for (i, c) in line.char_indices() {
                if is_space(c) && c != ' ' && c != '\t' {
                    self.s.push(token::NAME_CONSTANT, i - run);
                    self.s.push(token::ERROR, c.len_utf8());
                    run = i + c.len_utf8();
                }
            }
            self.s.push(token::NAME_CONSTANT, line.len() - run);
        } else {
            match self.block_indent {
                Some(bi) if n > bi => {
                    self.s.push(token::WHITESPACE, bi);
                    self.s.push(token::NAME_CONSTANT, n - bi);
                }
                _ => self.s.push(token::WHITESPACE, n),
            }
        }
        if self.s.starts_with("\n") {
            self.s.push(token::WHITESPACE, 1);
        }
    }

    /// The rest of a directive line: whitespace before a comment or the
    /// end of the line.
    fn ignored(&mut self) -> bool {
        if self.s.starts_with("\n") {
            self.s.push(token::WHITESPACE, 1);
            *self.top() = State::Line;
            return true;
        }
        self.ignored_rest()
    }

    /// The version of `%YAML`.
    fn version(&mut self) -> bool {
        let r = self.s.rest();
        let n = spaces(r);
        let digits = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        let major = digits(&r[n..]);
        let v = &r[n + major..];
        if n == 0 || major == 0 || !v.starts_with('.') || digits(&v[1..]) == 0 {
            return false;
        }
        self.s.push(token::WHITESPACE, n);
        self.s.push(token::NUMBER, major + 1 + digits(&v[1..]));
        *self.top() = State::Ignored;
        true
    }

    /// The handle of `%TAG`, between spaces.
    fn handle(&mut self) -> bool {
        let r = self.s.rest();
        let n = spaces(r);
        let h = &r[n..];
        let len = if !h.starts_with('!') {
            0
        } else {
            let name = h[1..]
                .find(|c| !(is_word(c) || c == '-'))
                .unwrap_or(h.len() - 1);
            if h[1 + name..].starts_with('!') {
                name + 2
            } else {
                1
            }
        };
        let after = spaces(&h[len..]);
        if n == 0 || len == 0 || after == 0 {
            return false;
        }
        self.s.push(token::WHITESPACE, n);
        self.s.push(token::KEYWORD_TYPE, len);
        self.s.push(token::WHITESPACE, after);
        *self.top() = State::Prefix;
        true
    }

    /// The prefix of `%TAG`.
    fn prefix(&mut self) -> bool {
        let r = self.s.rest();
        let n = if r.starts_with('!') {
            1
        } else {
            r.find(|c| !is_tag(c) || c == '#').unwrap_or(r.len())
        };
        if n == 0 {
            return false;
        }
        self.s.push(token::KEYWORD_TYPE, n);
        *self.top() = State::Ignored;
        true
    }
}
