//! Pygments' `javascript` lexer, and the engine its `typescript` lexer
//! shares (`typescript.rs` gives the differences).
//!
//! As observed with `tools/minted/tok.py`:
//!
//! * A `/` starts a regular expression only where an operand may start:
//!   after an operator (`o`, `o+ow`), a plain or declaration keyword
//!   (`k`, `k+kd`), `{`, `(`, `[`, `;` or `,`, at the start of the code,
//!   and at the start of a line that starts with whitespace or `/`;
//!   whitespace and comments between keep that. Elsewhere `/` is
//!   division. A regular expression (`l+s+sr`) stays on its line, may
//!   hold `[...]` classes with `/` in them, and ends with flags of
//!   `gimuysd` and then no letter, digit or `_`. Where one would start
//!   but none matches, the rest of the line is an error (`err`), one
//!   character per token.
//! * Numbers: `0x`, `0b`, `0o` (and `0` followed by octal digits) give
//!   `l+m+mh`, `l+m+mb`, `l+m+mo`, each with an optional `n`; other digits
//!   with `n` are `l+m+mi`; everything else, integers included, is
//!   `l+m+mf`. There are no `_` separators: `1_000` is `1` and a name.
//! * Strings in `"` or `'` may span lines and keep their escapes; one
//!   without its closing quote leaves the quote an error. Template
//!   literals (`l+s+sb`) take `${...}` (`l+s+si` delimiters, code in
//!   between) up to the first `}`, without counting braces.
//! * Names are `n+nx`, `#private` names `n`; keywords, builtins and the
//!   like are words followed by no letter, digit or `_` (`if$` is the
//!   keyword `if` and the name `$`). `@` is an error.
//! * `#!/...` on the first line is `c+ch`; `<!--` alone is a comment `c`.

use crate::Token;
use crate::scan::Scanner;
use crate::token::{self, Tok};

/// The type of a word (a keyword, a builtin...) and whether a regular
/// expression may follow it; `None` for a name. The second argument
/// says whether the word follows a letter, digit or `_` (after a
/// number): some words are words only after none (`1as` is a number and
/// a name, `1if` a number and a keyword).
pub(super) type Words = fn(&str, bool) -> Option<(Tok, bool)>;

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    lex_dialect(code, out, None);
}

/// The words of the `javascript` lexer.
fn js_word(w: &str, after_word: bool) -> Option<(Tok, bool)> {
    if after_word && matches!(w, "as" | "from") {
        return None;
    }
    Some(match w {
        "async" | "await" | "break" | "case" | "catch" | "continue" | "debugger" | "default"
        | "do" | "else" | "export" | "extends" | "finally" | "for" | "if" | "import" | "of"
        | "return" | "static" | "super" | "switch" | "this" | "throw" | "try" | "while"
        | "yield" => (token::KEYWORD, true),
        "class" | "const" | "function" | "let" | "var" | "with" => {
            (token::KEYWORD_DECLARATION, true)
        }
        "abstract" | "as" | "boolean" | "byte" | "char" | "constructor" | "double" | "enum"
        | "final" | "float" | "from" | "goto" | "implements" | "int" | "interface" | "long"
        | "native" | "package" | "private" | "protected" | "public" | "short" | "synchronized"
        | "throws" | "transient" | "volatile" => (token::KEYWORD_RESERVED, false),
        "delete" | "in" | "instanceof" | "new" | "typeof" | "void" => (token::OPERATOR_WORD, true),
        "Infinity" | "NaN" | "false" | "null" | "true" | "undefined" => {
            (token::KEYWORD_CONSTANT, false)
        }
        "Array" | "ArrayBuffer" | "Atomics" | "BigInt" | "BigInt64Array" | "BigUint64Array"
        | "Boolean" | "DataView" | "Date" | "Float32Array" | "Float64Array" | "Function"
        | "Int16Array" | "Int32Array" | "Int8Array" | "Intl" | "JSON" | "Map" | "Math"
        | "Number" | "Object" | "Promise" | "Proxy" | "Reflect" | "RegExp" | "Set" | "String"
        | "Symbol" | "Uint16Array" | "Uint32Array" | "Uint8Array" | "Uint8ClampedArray"
        | "WeakMap" | "WeakSet" | "decodeURI" | "decodeURIComponent" | "document" | "encodeURI"
        | "encodeURIComponent" | "eval" | "global" | "globalThis" | "isFinite" | "isNaN"
        | "parseFloat" | "parseInt" | "window" => (token::NAME_BUILTIN, false),
        "Error" | "EvalError" | "InternalError" | "RangeError" | "ReferenceError"
        | "SyntaxError" | "TypeError" | "URIError" => (token::NAME_EXCEPTION, false),
        _ => return None,
    })
}

/// Lexes `code` as JavaScript, or as TypeScript given TypeScript's own
/// words (tried first, then its other rules, then JavaScript's).
pub(super) fn lex_dialect<'a>(code: &'a str, out: &mut Vec<Token<'a>>, typescript: Option<Words>) {
    let mut l = Lexer {
        s: Scanner::new(code, out),
        ts: typescript,
        regex: false,
        bad: false,
        stack: Vec::new(),
        fail: Fail::default(),
    };
    while !l.s.done() {
        if l.bad {
            l.bad_regex();
        } else if l.stack.last() == Some(&Ctx::Template) {
            l.template();
        } else {
            l.code();
        }
    }
}

/// Where the lexer is, besides plain code.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ctx {
    /// In a template literal.
    Template,
    /// In the `${...}` of a template literal.
    Interp,
}

/// Positions from which a construct is known not to end, for linear
/// time: a construct with no end from some position has none from any
/// later one either.
struct Fail {
    double: usize,
    single: usize,
    comment: usize,
    /// The end of a run of `name: Type` characters that is no such
    /// annotation (TypeScript).
    annotation: usize,
}

impl Default for Fail {
    fn default() -> Fail {
        Fail {
            double: usize::MAX,
            single: usize::MAX,
            comment: usize::MAX,
            annotation: 0,
        }
    }
}

struct Lexer<'a, 'o> {
    s: Scanner<'a, 'o>,
    /// TypeScript's own words, for TypeScript.
    ts: Option<Words>,
    /// A `/` here starts a regular expression.
    regex: bool,
    /// After a `/` that starts no regular expression: errors up to the
    /// end of the line.
    bad: bool,
    stack: Vec<Ctx>,
    fail: Fail,
}

/// Python's `\s`.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Python's `\w`.
fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// A character that may start a name (besides `\uXXXX`).
fn is_ident_start(c: char) -> bool {
    c == '$' || c == '_' || c.is_alphabetic()
}

/// A character that may continue a name: also digits, combining marks,
/// connector punctuation and the zero-width (non-)joiner.
/// (Without a table of Unicode categories: letters and digits as Rust
/// knows them, and the common combining marks; not the other numbers.)
fn is_ident_part(c: char) -> bool {
    is_ident_start(c)
        || (c.is_alphanumeric() && !is_other_number(c))
        || matches!(c,
            '\u{200c}' | '\u{200d}' | '\u{203f}' | '\u{2040}' | '\u{2054}' | '\u{fe33}'
            | '\u{fe34}' | '\u{fe4d}'..='\u{fe4f}' | '\u{ff3f}'
            | '\u{0300}'..='\u{036f}' | '\u{1ab0}'..='\u{1abd}' | '\u{1dc0}'..='\u{1dff}'
            | '\u{20d0}'..='\u{20dc}' | '\u{20e1}' | '\u{20e5}'..='\u{20f0}'
            | '\u{fe00}'..='\u{fe0f}' | '\u{fe20}'..='\u{fe2f}')
}

/// The common numbers that are no digits (category `No`): superscripts,
/// subscripts, fractions, circled numbers.
fn is_other_number(c: char) -> bool {
    matches!(c,
        '\u{b2}' | '\u{b3}' | '\u{b9}' | '\u{bc}'..='\u{be}' | '\u{2070}' | '\u{2074}'..='\u{2079}'
        | '\u{2080}'..='\u{2089}' | '\u{2150}'..='\u{215f}' | '\u{2189}' | '\u{2460}'..='\u{249b}'
        | '\u{24ea}'..='\u{24ff}' | '\u{2776}'..='\u{2793}' | '\u{3192}'..='\u{3195}'
        | '\u{3220}'..='\u{3229}' | '\u{3248}'..='\u{324f}' | '\u{3251}'..='\u{325f}'
        | '\u{3280}'..='\u{3289}' | '\u{32b1}'..='\u{32bf}')
}

/// The length of a `\uXXXX` escape at the start of `s`, or 0.
fn unicode_escape(s: &str) -> usize {
    let b = s.as_bytes();
    if b.len() >= 6 && b[0] == b'\\' && b[1] == b'u' && b[2..6].iter().all(u8::is_ascii_hexdigit) {
        6
    } else {
        0
    }
}

/// The length of the name at the start of `s`, or 0.
fn ident_len(s: &str) -> usize {
    let mut i = match s.chars().next() {
        Some(c) if is_ident_start(c) => c.len_utf8(),
        Some('\\') => unicode_escape(s),
        _ => return 0,
    };
    if i == 0 {
        return 0;
    }
    loop {
        let rest = &s[i..];
        match rest.chars().next() {
            Some(c) if is_ident_part(c) => i += c.len_utf8(),
            Some('\\') if unicode_escape(rest) > 0 => i += 6,
            _ => return i,
        }
    }
}

/// The length of the run of `\w` characters at the start of `s`.
fn word_len(s: &str) -> usize {
    s.find(|c: char| !is_word(c)).unwrap_or(s.len())
}

/// The length of the run of whitespace at the start of `s`.
fn space_len(s: &str) -> usize {
    s.find(|c: char| !is_space(c)).unwrap_or(s.len())
}

/// The length of the operator at the start of `s`, or 0.
fn operator_len(s: &str) -> usize {
    let b = s.as_bytes();
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    match at(0) {
        b'+' if at(1) == b'+' => 2,
        b'-' if at(1) == b'-' => 2,
        b'~' | b':' => 1,
        b'?' if at(1) == b'?' => 2 + usize::from(at(2) == b'='),
        b'?' => 1,
        b'\\' if at(1) == b'\n' => 1,
        b'<' if at(1) == b'<' => 2 + usize::from(at(2) == b'='),
        b'>' if at(1) == b'>' => {
            let n = if at(2) == b'>' { 3 } else { 2 };
            n + usize::from(at(n) == b'=')
        }
        b'=' | b'!' => {
            let n = if at(1) == b'=' { 2 } else { 1 };
            n + usize::from(at(n) == b'=')
        }
        b'*' if at(1) == b'*' => 2 + usize::from(at(2) == b'='),
        b'|' if at(1) == b'|' => 2 + usize::from(at(2) == b'='),
        b'&' if at(1) == b'&' => 2 + usize::from(at(2) == b'='),
        b'-' | b'<' | b'>' | b'+' | b'*' | b'%' | b'&' | b'|' | b'^' | b'/' => {
            1 + usize::from(at(1) == b'=')
        }
        _ => 0,
    }
}

/// The type and length of the number at the start of `s`, if any.
fn number(s: &str) -> Option<(Tok, usize)> {
    let b = s.as_bytes();
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    let run = |from: usize, f: fn(u8) -> bool| {
        b[from.min(b.len())..]
            .iter()
            .position(|&c| !f(c))
            .unwrap_or(b.len().saturating_sub(from))
    };
    let big = |n: usize| n + usize::from(at(n) == b'n');
    if at(0) == b'0' {
        let (kind, from, f): (Tok, usize, fn(u8) -> bool) = match at(1) {
            b'b' | b'B' => (token::NUMBER_BIN, 2, |c| c == b'0' || c == b'1'),
            b'x' | b'X' => (token::NUMBER_HEX, 2, |c| c.is_ascii_hexdigit()),
            b'o' | b'O' => (token::NUMBER_OCT, 2, |c| (b'0'..=b'7').contains(&c)),
            _ => (token::NUMBER_OCT, 1, |c| (b'0'..=b'7').contains(&c)),
        };
        let n = run(from, f);
        if n > 0 {
            return Some((kind, big(from + n)));
        }
    }
    let int = run(0, |c| c.is_ascii_digit());
    if int > 0 && at(int) == b'n' {
        return Some((token::NUMBER_INTEGER, int + 1));
    }
    let mut n = if int > 0 {
        if at(int) == b'.' {
            int + 1 + run(int + 1, |c| c.is_ascii_digit())
        } else {
            int
        }
    } else if at(0) == b'.' && at(1).is_ascii_digit() {
        1 + run(1, |c| c.is_ascii_digit())
    } else {
        return None;
    };
    if matches!(at(n), b'e' | b'E') {
        let sign = usize::from(matches!(at(n + 1), b'+' | b'-'));
        let digits = run(n + 1 + sign, |c| c.is_ascii_digit());
        if digits > 0 {
            n += 1 + sign + digits;
        }
    }
    Some((token::NUMBER_FLOAT, n))
}

/// The length of the regular expression at the start of `s` (at a `/`),
/// or 0.
fn regex_len(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 1;
    loop {
        match b.get(i) {
            None | Some(b'\n') => return 0,
            Some(b'/') if i > 1 => break,
            Some(b'/') => return 0,
            Some(b'\\') => i += escape_len(&s[i..]),
            Some(b'[') => {
                i += 1;
                loop {
                    match b.get(i) {
                        None | Some(b'\n') => return 0,
                        Some(b']') => break,
                        Some(b'\\') => i += escape_len(&s[i..]),
                        Some(_) => i += 1,
                    }
                }
                i += 1;
            }
            Some(_) => i += 1,
        }
        if i > b.len() {
            return 0;
        }
    }
    i += 1;
    while matches!(
        b.get(i),
        Some(b'g' | b'i' | b'm' | b'u' | b'y' | b's' | b'd')
    ) {
        i += 1;
    }
    match s[i..].chars().next() {
        Some(c) if is_word(c) => 0,
        _ => i,
    }
}

/// The length of a backslash and the character it escapes (any, a
/// newline too) at the start of `s`; past the end if there is none.
fn escape_len(s: &str) -> usize {
    1 + s[1..].chars().next().map_or(1, char::len_utf8)
}

/// A character of TypeScript's `name: Type` (Python's `[\w$.?]`).
fn is_annotation(c: char) -> bool {
    is_word(c) || matches!(c, '$' | '.' | '?')
}

fn annotation_len(s: &str) -> usize {
    s.find(|c: char| !is_annotation(c)).unwrap_or(s.len())
}

impl<'a> Lexer<'a, '_> {
    /// One token of the rest of a line after a bad regular expression.
    fn bad_regex(&mut self) {
        if self.s.peek() == Some('\n') {
            self.s.push(token::WHITESPACE, 1);
            self.bad = false;
            self.regex = true;
        } else {
            self.error();
        }
    }

    /// The next character as an error.
    fn error(&mut self) {
        let n = self.s.peek().map_or(1, char::len_utf8);
        self.s.push(token::ERROR, n);
    }

    /// One token of a template literal.
    fn template(&mut self) {
        let rest = self.s.rest();
        match rest.as_bytes()[0] {
            b'`' => {
                self.s.push(token::STRING_BACKTICK, 1);
                self.stack.pop();
            }
            b'\\' if rest.len() > 1 => self.s.push(token::STRING_BACKTICK, escape_len(rest)),
            b'\\' => self.error(),
            b'$' if rest.starts_with("${") => {
                self.s.push(token::STRING_INTERPOL, 2);
                self.stack.push(Ctx::Interp);
            }
            b'$' => self.s.push(token::STRING_BACKTICK, 1),
            _ => {
                let n = rest.find(['`', '\\', '$']).unwrap_or(rest.len());
                self.s.push(token::STRING_BACKTICK, n);
            }
        }
    }

    /// Whitespace or a comment, if one is next.
    fn space_or_comment(&mut self) -> bool {
        let rest = self.s.rest();
        let n = space_len(rest);
        if n > 0 {
            self.s.push(token::WHITESPACE, n);
        } else if rest.starts_with("<!--") {
            self.s.push(token::COMMENT, 4);
        } else if rest.starts_with("//") {
            let n = rest.find('\n').unwrap_or(rest.len());
            self.s.push(token::COMMENT_SINGLE, n);
        } else if rest.starts_with("/*") && self.s.pos < self.fail.comment {
            match rest[2..].find("*/") {
                Some(i) => self.s.push(token::COMMENT_MULTILINE, i + 4),
                None => {
                    self.fail.comment = self.s.pos;
                    return false;
                }
            }
        } else {
            return false;
        }
        true
    }

    /// One token of code.
    fn code(&mut self) {
        let pos = self.s.pos;
        let rest = self.s.rest();
        let c = rest.chars().next().unwrap_or('\0');
        if pos == 0 && rest.starts_with("#!") {
            let after = &rest[2..];
            let after = after.strip_prefix(' ').unwrap_or(after);
            if after.starts_with('/') {
                let n = rest.find('\n').unwrap_or(rest.len());
                self.s.push(token::COMMENT_HASHBANG, n);
                return;
            }
        }
        if !self.regex
            && (pos == 0 || self.s.prev() == Some('\n'))
            && (is_space(c) || c == '/' || rest.starts_with("<!--"))
        {
            self.regex = true;
        }
        if self.regex {
            if self.space_or_comment() {
                return;
            }
            self.regex = false;
            if c == '/' {
                match regex_len(rest) {
                    0 => self.bad = true,
                    n => self.s.push(token::STRING_REGEX, n),
                }
                return;
            }
        }
        if c == '}' && self.stack.last() == Some(&Ctx::Interp) {
            self.s.push(token::STRING_INTERPOL, 1);
            self.stack.pop();
            return;
        }
        if self.space_or_comment() {
            return;
        }
        if let Some(words) = self.ts
            && self.typescript(words)
        {
            return;
        }
        if rest.starts_with("...") {
            self.s.push(token::PUNCTUATION, 3);
            return;
        }
        if rest.starts_with("=>") {
            self.s.push(token::PUNCTUATION, 2);
            return;
        }
        if let Some((kind, n)) = number(rest) {
            self.s.push(kind, n);
            return;
        }
        let n = operator_len(rest);
        if n > 0 {
            self.s.push(token::OPERATOR, n);
            self.regex = true;
            return;
        }
        match c {
            '{' | '(' | '[' | ';' | ',' => {
                self.s.push(token::PUNCTUATION, 1);
                self.regex = true;
                return;
            }
            '}' | ')' | ']' | '.' => {
                self.s.push(token::PUNCTUATION, 1);
                return;
            }
            _ => {}
        }
        let w = word_len(rest);
        if w > 0
            && let Some((kind, regex)) = js_word(&rest[..w], self.s.prev().is_some_and(is_word))
        {
            self.s.push(kind, w);
            self.regex = regex;
            return;
        }
        let n = ident_len(rest);
        if n > 0 {
            self.s.push(token::NAME_OTHER, n);
            return;
        }
        match c {
            '#' if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => {
                let n = 1 + word_len(&rest[1..]);
                self.s.push(token::NAME, n);
            }
            '"' | '\'' => self.string(c),
            '`' => {
                self.s.push(token::STRING_BACKTICK, 1);
                self.stack.push(Ctx::Template);
            }
            _ => self.error(),
        }
    }

    /// A string in quotes `q`, or the quote as an error.
    fn string(&mut self, q: char) {
        let pos = self.s.pos;
        let (failed, kind) = if q == '"' {
            (self.fail.double, token::STRING_DOUBLE)
        } else {
            (self.fail.single, token::STRING_SINGLE)
        };
        if pos > failed {
            self.error();
            return;
        }
        let rest = self.s.rest();
        let b = rest.as_bytes();
        let mut i = 1;
        while i < b.len() {
            match b[i] {
                b'\\' => i += escape_len(&rest[i..]),
                c if c == q as u8 => {
                    self.s.push(kind, i + 1);
                    return;
                }
                _ => i += 1,
            }
        }
        if q == '"' {
            self.fail.double = pos;
        } else {
            self.fail.single = pos;
        }
        self.error();
    }

    /// TypeScript's own rules, which come before JavaScript's; whether
    /// one matched.
    fn typescript(&mut self, words: Words) -> bool {
        let pos = self.s.pos;
        let rest = self.s.rest();
        let after_word = self.s.prev().is_some_and(is_word);
        // Its own words.
        let w = word_len(rest);
        if w > 0
            && let Some((kind, regex)) = words(&rest[..w], after_word)
        {
            self.s.push(kind, w);
            self.regex = regex;
            return true;
        }
        // `module Name`, a regular expression may follow.
        if !after_word && let Some(after) = rest.strip_prefix("module") {
            let ws = space_len(after);
            let name = annotation_len(&after[ws..]);
            if name > 0 {
                self.s.push(token::KEYWORD_RESERVED, 6);
                self.s.push(token::WHITESPACE, ws);
                self.s.push(token::NAME_OTHER, name);
                self.regex = true;
                return true;
            }
        }
        // `name: Type`, the whitespace around `:` included.
        if pos >= self.fail.annotation {
            let left = annotation_len(rest);
            if left > 0 {
                let ws1 = space_len(&rest[left..]);
                let colon = left + ws1;
                if rest[colon..].starts_with(':') {
                    let ws2 = space_len(&rest[colon + 1..]);
                    let right = annotation_len(&rest[colon + 1 + ws2..]);
                    if right > 0 {
                        self.s.push(token::NAME_OTHER, left);
                        self.s.push(token::WHITESPACE, ws1);
                        self.s.push(token::OPERATOR, 1);
                        self.s.push(token::WHITESPACE, ws2);
                        self.s.push(token::KEYWORD_TYPE, right);
                        return true;
                    }
                }
                self.fail.annotation = pos + left;
            }
        }
        // `@decorator`.
        if let Some(after) = rest.strip_prefix('@') {
            let n = ident_len(after);
            if n > 0 {
                self.s.push(token::KEYWORD_DECLARATION, 1 + n);
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Constructs without an end are not scanned again from each later
    /// start (the time would be quadratic).
    #[test]
    fn linear() {
        let code = format!(
            "{}{}{}{}",
            "\"'/*".repeat(40_000),
            "a.".repeat(40_000),
            "x = /a\n".repeat(10_000),
            "`${".repeat(10_000)
        );
        for ts in [None, Some(super::super::typescript::ts_word as Words)] {
            let mut out = Vec::new();
            lex_dialect(&code, &mut out, ts);
            let len: usize = out.iter().map(|t| t.text.len()).sum();
            assert_eq!(len, code.len());
        }
    }
}
