//! Pygments' `markdown` lexer, as observed with `tools/minted/tok.py`.
//!
//! The lexer reads lines, not Markdown's block structure: there are no
//! paragraphs, no indented code, no HTML, no tables and no horizontal
//! rules (`---` alone is plain text). Below, whitespace is Python's `\s`
//! (newlines included) and a line's text is at least one character
//! other than a newline, followed by a newline.
//!
//! **At the start of a line**, the first of these that applies:
//!
//! * `#`, a character other than `#` (a newline too), then a line's text
//!   is a heading (`Generic.Heading`, its newline plain `Text`); 2 to 6
//!   `#` instead of one, a subheading (`Generic.Subheading`).
//! * A line's text followed by a line of `=` is a heading (both lines,
//!   their newlines plain), followed by a line of `-` a subheading.
//! * Whitespace (blank lines included), three backticks and a language
//!   (letters, digits, `_` and `-`), then a newline, or whitespace other
//!   than newlines, the rest of the line (`Text`) and a newline: a fenced
//!   block, if a closing fence follows. The closing fence is the first
//!   line start (from the line after the opening one) from which
//!   whitespace (newlines included) and three backticks lead to a
//!   newline. The opening backticks (with the whitespace before them) and
//!   the language are `String.Backtick`, the newline `Text.Whitespace`,
//!   the lines between are lexed with the language's lexer, found by
//!   its Pygments name, case aside (when Pygments has no lexer of that
//!   name, they are one `String`, even empty), and the closing fence, its
//!   newline included, is `String.Backtick`. With a newline right after
//!   the opening backticks, the whole block is one `String.Backtick`
//!   token. A language Pygments has a lexer for but retex does not is
//!   lexed as an unknown one (one `String`, unlike Pygments), except
//!   `output` (all of it `Generic.Output`, as Pygments' lexer does).
//! * Whitespace, `*` or `-`, a space, `[ ]`, `[x]` or `[X]` (a task),
//!   then a space and a line's text; whitespace, `*` or `-`, a whitespace
//!   character and a line's text (a bullet); whitespace, ASCII digits and
//!   `.`, then a space and a line's text (a numbered item): the
//!   whitespace is `Text.Whitespace`, the marker (`* ` or `- ` with the
//!   box of a task, two tokens) `Keyword`, the whitespace after a
//!   bullet's marker `Text.Whitespace`, and the rest of the line, its
//!   newline included, is lexed on its own as inline text (below).
//! * Whitespace, `>`, a whitespace character (`Keyword`, all three), then
//!   a line's text, all of it `Generic.Emph` (no inline markup).
//!
//! **Inline text** (anywhere else), the first of these that applies at a
//! character:
//!
//! * `\` and a character other than a newline is `Text`.
//! * Inline code (`` ` ``, characters other than `` ` `` and newlines, at
//!   least one, `` ` ``, `String.Backtick`), strong text (`**` or `__`, a
//!   character other than a space, a newline and the marker's, characters
//!   other than the marker's and newlines, the marker again,
//!   `Generic.Strong`), emphasis (the same with `*` or `_`,
//!   `Generic.Emph`) and strikethrough (`~~`, `Generic.Deleted`), in that
//!   order. Each is tried first after the current character (then plain
//!   `Text`, even a newline: `(*a*)`, `x_y_`), unless that character is
//!   the marker's, then at it.
//! * `[`, a text without `]` (`Name.Tag`, newlines allowed), `](`, a URL
//!   without `)` (`Name.Attribute`), `)`: a link (the punctuation `Text`);
//!   the same starting with `![` is an image. `[text][label]` is a
//!   reference link, its label (possibly empty) `Name.Label`.
//! * At the start of a line, or of the rest of a list item's line:
//!   whitespace and `[` (`Text`), a label without `]` (`Name.Label`),
//!   `]:` and whitespace (`Text`), then the rest of the line (at least one
//!   character, `Name.Attribute`), a reference definition. The whitespace
//!   after `]:` may span lines (when the text ends there, it gives back
//!   characters so that the rest is not empty).
//! * `@` or `#` and letters, digits, `_`, `/` and `:` is `Name.Entity`.
//! * A run of characters other than whitespace and `\` is `Text` (so
//!   markup inside a word is not markup: `a*b*` is, `ab*c*` is not).
//! * A newline is `Text.Whitespace`, any other character plain `Text`.

use crate::Token;
use crate::lexers;
use crate::scan::{Scanner, is_ident, is_space};
use crate::token::{self, Tok};

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut l = Lexer {
        s: Scanner::new(code, out),
        blank: (usize::MAX, 0),
        closing: (usize::MAX, None),
        bracket: Next::default(),
        paren: Next::default(),
        region: 0,
    };
    let end = code.len();
    while l.s.pos < end {
        if (l.s.pos == 0 || code.as_bytes()[l.s.pos - 1] == b'\n') && l.line() {
            continue;
        }
        l.inline(end);
    }
}

/// The first occurrence of a byte at or after a position, remembered:
/// the queries come at increasing positions, so that a search done once
/// answers the next ones up to what it found (linear time over many
/// unclosed brackets).
#[derive(Default)]
struct Next {
    from: usize,
    /// Where it is (`None`: nowhere after `from`), once searched.
    at: Option<Option<usize>>,
}

impl Next {
    fn find(&mut self, src: &str, from: usize, b: u8) -> Option<usize> {
        if let Some(at) = self.at
            && self.from <= from
            && at.is_none_or(|a| a >= from)
        {
            return at;
        }
        let at = src.as_bytes()[from..]
            .iter()
            .position(|&c| c == b)
            .map(|i| from + i);
        self.from = from;
        self.at = Some(at);
        at
    }
}

struct Lexer<'a, 'o> {
    s: Scanner<'a, 'o>,
    /// The last run of whitespace found at a line start: (start, end).
    blank: (usize, usize),
    /// The last closing fence searched for: (from, start of the fence).
    closing: (usize, Option<usize>),
    /// The next `]`.
    bracket: Next,
    /// The next `)`.
    paren: Next,
    /// Where the text being lexed starts (a line start, for the
    /// reference definitions): 0, or the rest of a list item's line.
    region: usize,
}

/// The character at byte `i` of `s`, if any.
fn char_at(s: &str, i: usize) -> Option<char> {
    s.get(i..).and_then(|r| r.chars().next())
}

/// The end of a line's text starting at `i` (at least one character
/// other than a newline, then a newline): the position of the newline.
fn line_text(s: &str, i: usize) -> Option<usize> {
    let n = s[i..].find('\n')?;
    (n > 0).then_some(i + n)
}

impl<'a> Lexer<'a, '_> {
    fn src(&self) -> &'a str {
        self.s.src
    }

    fn push(&mut self, kind: Tok, a: usize, b: usize) {
        if a < b {
            let src = self.src();
            self.s.out.push(Token::new(kind, &src[a..b]));
        }
    }

    /// The end of the whitespace (newlines included) from line start `i`.
    fn blank_end(&mut self, i: usize) -> usize {
        let (a, b) = self.blank;
        if a <= i && i <= b {
            return b;
        }
        let s = self.src();
        let end = s[i..].find(|c| !is_space(c)).map_or(s.len(), |n| i + n);
        self.blank = (i, end);
        end
    }

    /// The rules of the start of a line, at the current position; whether
    /// one applied.
    fn line(&mut self) -> bool {
        let s = self.src();
        let p = self.s.pos;
        let end = self.heading(p).or_else(|| self.setext(p)).or_else(|| {
            let w = self.blank_end(p);
            self.fence(p, w)
                .or_else(|| self.item(p, w))
                .or_else(|| self.quote(p, w))
        });
        match end {
            Some(e) => {
                debug_assert!(e > p && e <= s.len());
                self.s.pos = e;
                true
            }
            None => false,
        }
    }

    /// `# Heading` and `## Subheading`.
    fn heading(&mut self, p: usize) -> Option<usize> {
        let s = self.src();
        let hashes = s[p..].bytes().take_while(|&b| b == b'#').count();
        let kind = match hashes {
            1 => token::GENERIC_HEADING,
            2..=6 => token::GENERIC_SUBHEADING,
            _ => return None,
        };
        // A character other than `#` (a newline too), then a line's text.
        let c = char_at(s, p + hashes)?;
        let nl = line_text(s, p + hashes + c.len_utf8())?;
        self.push(kind, p, nl);
        self.push(token::TEXT, nl, nl + 1);
        Some(nl + 1)
    }

    /// A line underlined with `=` or `-`.
    fn setext(&mut self, p: usize) -> Option<usize> {
        let s = self.src();
        let nl = line_text(s, p)?;
        let u = nl + 1;
        let kind = match s.as_bytes().get(u) {
            Some(b'=') => token::GENERIC_HEADING,
            Some(b'-') => token::GENERIC_SUBHEADING,
            _ => return None,
        };
        let m = s.as_bytes()[u];
        let n = s[u..].bytes().take_while(|&b| b == m).count();
        if s.as_bytes().get(u + n) != Some(&b'\n') {
            return None;
        }
        self.push(kind, p, nl);
        self.push(token::TEXT, nl, u);
        self.push(kind, u, u + n);
        self.push(token::TEXT, u + n, u + n + 1);
        Some(u + n + 1)
    }

    /// The start of the first closing fence from line start `from`: a line
    /// start from which whitespace and three backticks lead to a newline.
    fn closing(&mut self, from: usize) -> Option<usize> {
        let (f, at) = self.closing;
        if f <= from && at.is_none_or(|a| a >= from) {
            return at;
        }
        let s = self.src();
        let mut i = from;
        let at = loop {
            if i >= s.len() {
                break None;
            }
            let w = s[i..].find(|c| !is_space(c)).map_or(s.len(), |n| i + n);
            if s[w..].starts_with("```\n") {
                break Some(i);
            }
            // No line start up to `w` can start a closing fence: the next
            // one is after `w`.
            match s[w..].find('\n') {
                Some(n) => i = w + n + 1,
                None => break None,
            }
        };
        self.closing = (from, at);
        at
    }

    /// A fenced block, from line start `p` (whitespace up to `w`).
    fn fence(&mut self, p: usize, w: usize) -> Option<usize> {
        let s = self.src();
        if !s[w..].starts_with("```") {
            return None;
        }
        let tick_end = w + 3;
        if s.as_bytes().get(tick_end) == Some(&b'\n') {
            // No language: one token.
            let c = self.closing(tick_end + 1)?;
            let e = self.blank_end_at(c) + 4;
            self.push(token::STRING_BACKTICK, p, e);
            return Some(e);
        }
        // The language.
        let lang_end = s[tick_end..]
            .find(|c: char| !(is_ident(c) || c == '-'))
            .map_or(s.len(), |n| tick_end + n);
        if lang_end == tick_end {
            return None;
        }
        // Then a newline, or whitespace and the rest of the line.
        let (ws_end, nl) = match char_at(s, lang_end)? {
            '\n' => (lang_end, lang_end),
            c if is_space(c) => {
                let ws_end = s[lang_end..]
                    .find(|c: char| c == '\n' || !is_space(c))
                    .map_or(s.len(), |n| lang_end + n);
                (ws_end, ws_end + s[ws_end..].find('\n')?)
            }
            _ => return None,
        };
        let body = nl + 1;
        let c = self.closing(body)?;
        let e = self.blank_end_at(c) + 4;
        self.push(token::STRING_BACKTICK, p, tick_end);
        self.push(token::STRING_BACKTICK, tick_end, lang_end);
        self.push(token::WHITESPACE, lang_end, ws_end);
        self.push(token::TEXT, ws_end, nl);
        self.push(token::WHITESPACE, nl, body);
        let lang = &s[tick_end..lang_end];
        match lexers::find(lang) {
            Some(lex) => lex(&s[body..c], self.s.out),
            // Pygments' `output` lexer: all of it as output.
            None if lang.eq_ignore_ascii_case("output") => {
                self.push(token::GENERIC_OUTPUT, body, c)
            }
            // A language Pygments has no lexer for (or one retex lacks:
            // then this is not what Pygments gives).
            None => self.push(token::STRING, body, c),
        }
        self.push(token::STRING_BACKTICK, c, e);
        Some(e)
    }

    /// The end of the whitespace from `i`, not cached (a closing fence).
    fn blank_end_at(&self, i: usize) -> usize {
        let s = self.src();
        s[i..].find(|c| !is_space(c)).map_or(s.len(), |n| i + n)
    }

    /// A task, a bullet or a numbered item, from line start `p`
    /// (whitespace up to `w`).
    fn item(&mut self, p: usize, w: usize) -> Option<usize> {
        let s = self.src();
        let b = s.as_bytes();
        match b.get(w)? {
            b'*' | b'-' => {
                // A task.
                if b.get(w + 1) == Some(&b' ')
                    && b.get(w + 2) == Some(&b'[')
                    && matches!(b.get(w + 3), Some(b' ' | b'x' | b'X'))
                    && b.get(w + 4) == Some(&b']')
                    && b.get(w + 5) == Some(&b' ')
                    && let Some(nl) = line_text(s, w + 6)
                {
                    self.push(token::WHITESPACE, p, w);
                    self.push(token::KEYWORD, w, w + 2);
                    self.push(token::KEYWORD, w + 2, w + 5);
                    self.inline_text(w + 5, nl + 1);
                    return Some(nl + 1);
                }
                // A bullet.
                let c = char_at(s, w + 1).filter(|&c| is_space(c))?;
                let rest = w + 1 + c.len_utf8();
                let nl = line_text(s, rest)?;
                self.push(token::WHITESPACE, p, w);
                self.push(token::KEYWORD, w, w + 1);
                self.push(token::WHITESPACE, w + 1, rest);
                self.inline_text(rest, nl + 1);
                Some(nl + 1)
            }
            b'0'..=b'9' => {
                let d = w + b[w..].iter().take_while(|c| c.is_ascii_digit()).count();
                if b.get(d) != Some(&b'.') || b.get(d + 1) != Some(&b' ') {
                    return None;
                }
                let nl = line_text(s, d + 2)?;
                self.push(token::WHITESPACE, p, w);
                self.push(token::KEYWORD, w, d + 1);
                self.inline_text(d + 1, nl + 1);
                Some(nl + 1)
            }
            _ => None,
        }
    }

    /// A block quote line, from line start `p` (whitespace up to `w`).
    fn quote(&mut self, p: usize, w: usize) -> Option<usize> {
        let s = self.src();
        if s.as_bytes().get(w) != Some(&b'>') {
            return None;
        }
        let c = char_at(s, w + 1).filter(|&c| is_space(c))?;
        let rest = w + 1 + c.len_utf8();
        let nl = line_text(s, rest)?;
        self.push(token::KEYWORD, p, rest);
        self.push(token::GENERIC_EMPH, rest, nl + 1);
        Some(nl + 1)
    }

    /// A reference definition at the start of a line (of the text being
    /// lexed, which ends at `end`), `p`.
    fn definition(&mut self, p: usize, end: usize) -> Option<usize> {
        let src = self.src();
        let s = &src[..end];
        let w = self.blank_end(p).min(end);
        if s.as_bytes().get(w) != Some(&b'[') {
            return None;
        }
        let close = self.bracket.find(src, w + 1, b']').filter(|&i| i < end)?;
        if s.as_bytes().get(close + 1) != Some(&b':') {
            return None;
        }
        let colon = close + 2;
        let ws_end = s[colon..]
            .find(|c| !is_space(c))
            .map_or(s.len(), |n| colon + n);
        // The rest: at least one character other than a newline, the
        // whitespace giving back what it must.
        let url = if ws_end < s.len() {
            ws_end
        } else {
            s[colon..ws_end].rfind(|c| c != '\n').map(|n| colon + n)?
        };
        let url_end = s[url..].find('\n').map_or(s.len(), |n| url + n);
        self.push(token::TEXT, p, w + 1);
        self.push(token::NAME_LABEL, w + 1, close);
        self.push(token::TEXT, close, url);
        self.push(token::NAME_ATTRIBUTE, url, url_end);
        Some(url_end)
    }

    /// Lexes `start..end` as inline text, on its own.
    fn inline_text(&mut self, start: usize, end: usize) {
        let region = std::mem::replace(&mut self.region, start);
        self.s.pos = start;
        while self.s.pos < end {
            self.inline(end);
        }
        self.region = region;
    }

    /// One inline rule at the current position, text ending at `end`.
    fn inline(&mut self, end: usize) {
        let s = &self.src()[..end];
        let p = self.s.pos;
        let c = char_at(s, p).expect("text left");
        let next = p + c.len_utf8();
        // An escape.
        if c == '\\'
            && let Some(d) = char_at(s, next)
            && d != '\n'
        {
            self.push(token::TEXT, p, next + d.len_utf8());
            self.s.pos = next + d.len_utf8();
            return;
        }
        // Markup, possibly after this character.
        const MARKUP: [(&str, Tok); 6] = [
            ("`", token::STRING_BACKTICK),
            ("**", token::GENERIC_STRONG),
            ("__", token::GENERIC_STRONG),
            ("*", token::GENERIC_EMPH),
            ("_", token::GENERIC_EMPH),
            ("~~", token::GENERIC_DELETED),
        ];
        for (marker, kind) in MARKUP {
            let at = if marker.starts_with(c) { p } else { next };
            if let Some(e) = markup(s, at, marker) {
                self.push(token::TEXT, p, at);
                self.push(kind, at, e);
                self.s.pos = e;
                return;
            }
        }
        if let Some(e) = self.link(s, p) {
            self.s.pos = e;
            return;
        }
        // At the start of a line, a reference definition.
        if (p == self.region || s.as_bytes()[p - 1] == b'\n')
            && let Some(e) = self.definition(p, end)
        {
            self.s.pos = e;
            return;
        }
        // `#tag` and `@user`.
        if c == '#' || c == '@' {
            let n = s[next..]
                .find(|c: char| !(is_ident(c) || c == '/' || c == ':'))
                .map_or(s.len(), |n| next + n);
            if n > next {
                self.push(token::NAME_ENTITY, p, n);
                self.s.pos = n;
                return;
            }
        }
        // A word, or a character.
        let e = if c == '\\' || is_space(c) {
            next
        } else {
            s[p..]
                .find(|c| c == '\\' || is_space(c))
                .map_or(s.len(), |n| p + n)
        };
        let kind = if c == '\n' {
            token::WHITESPACE
        } else {
            token::TEXT
        };
        self.push(kind, p, e);
        self.s.pos = e;
    }

    /// A link, an image or a reference link at `p` (in `s`); its end.
    fn link(&mut self, s: &'a str, p: usize) -> Option<usize> {
        let open = if s[p..].starts_with("![") {
            p + 2
        } else if s[p..].starts_with('[') {
            p + 1
        } else {
            return None;
        };
        // The full text for the searches, which remember what they found.
        let src = self.src();
        let end = s.len();
        let close = self.bracket.find(src, open, b']').filter(|&i| i < end)?;
        if close == open {
            return None;
        }
        let image = open == p + 2;
        let (kind, last) = match s.as_bytes().get(close + 1)? {
            b'(' => {
                let paren = self.paren.find(src, close + 2, b')').filter(|&i| i < end)?;
                (token::NAME_ATTRIBUTE, paren)
            }
            b'[' if !image => {
                let label = self
                    .bracket
                    .find(src, close + 2, b']')
                    .filter(|&i| i < end)?;
                (token::NAME_LABEL, label)
            }
            _ => return None,
        };
        if kind == token::NAME_ATTRIBUTE && last == close + 2 {
            return None;
        }
        self.push(token::TEXT, p, open);
        self.push(token::NAME_TAG, open, close);
        self.push(token::TEXT, close, close + 1);
        self.push(token::TEXT, close + 1, close + 2);
        self.push(kind, close + 2, last);
        self.push(token::TEXT, last, last + 1);
        Some(last + 1)
    }
}

/// The end of inline markup with `marker` at `at` in `s`: code (`` ` ``,
/// then at least one character other than `` ` `` and newlines), or the
/// marker, a character other than a space, a newline and the marker's, then
/// characters other than the marker's and newlines; then the marker.
fn markup(s: &str, at: usize, marker: &str) -> Option<usize> {
    if !s.get(at..)?.starts_with(marker) {
        return None;
    }
    let m = marker.chars().next().expect("marker");
    let inner = at + marker.len();
    let first = char_at(s, inner)?;
    if first == m || first == '\n' || (m != '`' && first == ' ') {
        return None;
    }
    let after = inner + first.len_utf8();
    let stop = s[after..].find([m, '\n']).map_or(s.len(), |n| after + n);
    s[stop..].starts_with(marker).then_some(stop + marker.len())
}
