//! Pygments' `java` lexer, as observed.
//!
//! Names are letters, digits, `_` and `$` of any script, not starting
//! with a digit. Keywords are of three kinds: statements (`k`: `if`,
//! `new`, `return`, `this`, ...), declarations and modifiers (`k+kd`:
//! `public`, `static`, `extends`, `super`, ...) and primitive types
//! (`k+kt`); `true`, `false` and `null` are `k+kc`, `import` and
//! `package` `k+kn` with the name after them (`n+nn`, dots and a final
//! `*` included).
//!
//! A name followed by `(` and preceded by words (and the `.`, `[]` and
//! `<>` glued to them) and whitespace is a method (`n+nf`): `int f(`,
//! `List<T> f(`, `public Foo(`, but not `new Foo(` (`new` is a statement
//! keyword, which comes first) nor `f(`. The name after `class` and
//! `interface` is a class (`n+nc`, the whitespace before it is plain
//! text); so is the name after `record`, which is a keyword only at the
//! start of a line, after `public`, `private`, `protected`, `static` or
//! `strictfp` only. `var` is a keyword when whitespace follows it. A name
//! after a `.` is an attribute (`n+na`), a name at the very start of a
//! line followed by `:` a label (`n+nl`), `@name` an annotation
//! (`n+nd`).
//!
//! Strings (`l+s`, text blocks too) have no escapes but `\\` and `\"`
//! keep them going; characters are `l+s+sc`. Numbers: floats (`1.`,
//! `.5`, `1e5` with one digit before the exponent, `1f`, hex floats),
//! hex, binary, octal (`0` then digits or `_`), decimal; `L` ends
//! integers. Comments are `c+c1` (without their newline) and `c+cm`.
//!
//! Where no rule applies, a character is an error; after `class`,
//! `import` and `var`, such errors go on until the name, or the end of
//! the line.

use crate::Token;
use crate::scan::{Scanner, is_ident, is_space};
use crate::token;

const KEYWORDS: &[&str] = &[
    "assert",
    "break",
    "case",
    "catch",
    "continue",
    "default",
    "do",
    "else",
    "finally",
    "for",
    "goto",
    "if",
    "instanceof",
    "new",
    "return",
    "switch",
    "this",
    "throw",
    "try",
    "while",
];

const DECLARATIONS: &[&str] = &[
    "abstract",
    "const",
    "enum",
    "extends",
    "final",
    "implements",
    "native",
    "private",
    "protected",
    "public",
    "sealed",
    "static",
    "strictfp",
    "super",
    "synchronized",
    "throws",
    "transient",
    "volatile",
    "yield",
];

const TYPES: &[&str] = &[
    "boolean", "byte", "char", "double", "float", "int", "long", "short", "void",
];

/// The modifiers that may come before a `record` keyword on its line.
const RECORD_MODIFIERS: &[&str] = &["private", "protected", "public", "static", "strictfp"];

/// The state after a word that wants a name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Root,
    /// After `class`, `interface`, `record`: a class name.
    Class,
    /// After `import`, `package`: a namespace.
    Import,
    /// After `var`: a variable.
    Var,
}

fn is_name_start(c: char) -> bool {
    c == '$' || c == '_' || (c.is_alphanumeric() && !c.is_ascii_digit())
}

fn is_name(c: char) -> bool {
    c == '$' || is_ident(c)
}

/// The length of the name at the start of `s`.
fn name_len(s: &str) -> usize {
    match s.chars().next() {
        Some(c) if is_name_start(c) => {
            let c0 = c.len_utf8();
            c0 + s[c0..].find(|c| !is_name(c)).unwrap_or(s.len() - c0)
        }
        _ => 0,
    }
}

fn starts_with_word(s: &str, w: &str) -> bool {
    s.starts_with(w) && !s[w.len()..].starts_with(is_ident)
}

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut lx = Lexer {
        s: Scanner::new(code, out),
        state: State::Root,
        no_method_before: 0,
    };
    lx.run();
}

struct Lexer<'a, 'o> {
    s: Scanner<'a, 'o>,
    state: State,
    /// No method declaration starts before this position (a search
    /// failed there: all the starts it went through fail the same way).
    no_method_before: usize,
}

impl<'a> Lexer<'a, '_> {
    fn run(&mut self) {
        while let Some(c) = self.s.peek() {
            match self.state {
                State::Root => self.root(c),
                st => self.after_keyword(st, c),
            }
        }
    }

    /// One token in the states that want a name.
    fn after_keyword(&mut self, st: State, c: char) {
        let s = &mut self.s;
        let rest = s.rest();
        if st == State::Class && is_space(c) {
            let start = s.pos;
            s.eat_while(is_space);
            s.token(token::TEXT, start);
            return;
        }
        let n = match st {
            State::Import => {
                let n = rest
                    .find(|c| !(is_ident(c) || c == '.'))
                    .unwrap_or(rest.len());
                if n > 0 && rest[n..].starts_with('*') {
                    n + 1
                } else {
                    n
                }
            }
            _ => name_len(rest),
        };
        if n > 0 {
            let kind = match st {
                State::Class => token::NAME_CLASS,
                State::Import => token::NAME_NAMESPACE,
                _ => token::NAME,
            };
            s.push(kind, n);
            self.state = State::Root;
        } else if c == '\n' {
            // No rule for a newline: back to the root state.
            s.push(token::WHITESPACE, 1);
            self.state = State::Root;
        } else {
            s.push(token::ERROR, c.len_utf8());
        }
    }

    fn at_line_start(&self) -> bool {
        self.s.pos == 0 || self.s.prev() == Some('\n')
    }

    /// The length of the `record` declaration's start at the current
    /// position (a line start): whitespace, modifiers, then `record`;
    /// and the length of the whitespace.
    fn record(&self) -> Option<(usize, usize)> {
        let rest = self.s.rest();
        let lead = rest.len() - rest.trim_start_matches(is_space).len();
        let mut i = lead;
        loop {
            let r = &rest[i..];
            if starts_with_word(r, "record") {
                return Some((lead, i + 6));
            }
            let m = RECORD_MODIFIERS.iter().find(|m| r.starts_with(**m))?;
            let after = &r[m.len()..];
            let ws = after.len() - after.trim_start_matches(is_space).len();
            if ws == 0 {
                return None;
            }
            i += m.len() + ws;
        }
    }

    /// The method declaration at the current position: the length of
    /// the words before the name, of the name and of the whitespace
    /// before its `(`.
    fn method(&mut self) -> Option<(usize, usize, usize)> {
        if self.s.pos < self.no_method_before {
            return None;
        }
        let rest = self.s.rest();
        let mut i = 0;
        loop {
            // One word, with the `.`, `[]`, `<>`, `?` glued to it, then
            // whitespace.
            let r = &rest[i..];
            if !r.starts_with(is_name_start) {
                break;
            }
            let w = r
                .find(|c: char| !(is_name(c) || matches!(c, '.' | '[' | ']' | '<' | '>' | '?')))
                .unwrap_or(r.len());
            let ws = r[w..].len() - r[w..].trim_start_matches(is_space).len();
            if ws == 0 {
                break;
            }
            i += w + ws;
            let name = name_len(&rest[i..]);
            if name > 0 {
                let after = &rest[i + name..];
                let ws2 = after.len() - after.trim_start_matches(is_space).len();
                if after[ws2..].starts_with('(') {
                    return Some((i, name, ws2));
                }
            }
        }
        self.no_method_before = self.s.pos + i.max(1);
        None
    }

    fn root(&mut self, c: char) {
        let start = self.s.pos;
        let rest = self.s.rest();
        if self.at_line_start()
            && let Some((lead, len)) = self.record()
        {
            self.s.push(token::WHITESPACE, lead);
            // The modifiers, lexed on their own.
            lex(&self.s.src[self.s.pos..start + len - 6], self.s.out);
            self.s.pos = start + len - 6;
            self.s.push(token::KEYWORD_DECLARATION, 6);
            self.state = State::Class;
            return;
        }
        let line_start = self.at_line_start();
        let s = &mut self.s;
        match c {
            c if c != '\n' && is_space(c) => {
                s.eat_while(|c| c != '\n' && is_space(c));
                return s.token(token::WHITESPACE, start);
            }
            '/' if rest.starts_with("//") => {
                s.until("\n");
                return s.token(token::COMMENT_SINGLE, start);
            }
            '/' if rest.starts_with("/*") => {
                if let Some(end) = rest[2..].find("*/") {
                    return s.push(token::COMMENT_MULTILINE, end + 4);
                }
            }
            '@' if rest[1..].starts_with(is_name_start) && !rest[1..].starts_with('$') => {
                let n = rest[1..]
                    .find(|c| !(is_ident(c) || c == '.'))
                    .unwrap_or(rest.len() - 1);
                return s.push(token::NAME_DECORATOR, 1 + n);
            }
            _ => {}
        }
        let name = &rest[..name_len(rest)];
        // Keywords end where `\w` ends (`super$x` is `super` and `$x`).
        let word = if name.starts_with('$') {
            ""
        } else {
            &name[..name.find(|c: char| !is_ident(c)).unwrap_or(name.len())]
        };
        if KEYWORDS.contains(&word) {
            return self.s.push(token::KEYWORD, word.len());
        }
        if c == '\n' {
            // A label after empty lines (the other whitespace comes
            // first), or a newline.
            if line_start && let Some(lead) = label(rest) {
                let s = &mut self.s;
                s.push(token::WHITESPACE, lead);
                let n = name_len(s.rest());
                // `default:` is a keyword still.
                let kind = if &s.rest()[..n] == "default" {
                    token::KEYWORD
                } else {
                    token::NAME_LABEL
                };
                s.push(kind, n);
                return s.push(token::PUNCTUATION, 1);
            }
            return self.s.push(token::WHITESPACE, 1);
        }
        if !name.is_empty()
            && let Some((prefix, len, ws)) = self.method()
        {
            let s = &mut self.s;
            lex(&s.src[start..start + prefix], s.out);
            s.pos = start + prefix;
            s.push(token::NAME_FUNCTION, len);
            s.push(token::WHITESPACE, ws);
            return s.push(token::PUNCTUATION, 1);
        }
        let s = &mut self.s;
        if !name.is_empty() {
            let after = &rest[word.len()..];
            let ws = after.len() - after.trim_start_matches(is_space).len();
            if DECLARATIONS.contains(&word) {
                s.push(token::KEYWORD_DECLARATION, word.len());
            } else if TYPES.contains(&word) {
                s.push(token::KEYWORD_TYPE, word.len());
            } else if (word == "package" || word == "import") && ws > 0 {
                let mut n = word.len();
                if word == "import" && starts_with_word(&after[ws..], "static") {
                    let a = &after[ws + 6..];
                    let ws2 = a.len() - a.trim_start_matches(is_space).len();
                    if ws2 > 0 {
                        n += ws + 6;
                    }
                }
                s.push(token::KEYWORD_NAMESPACE, n);
                let a = s.rest();
                s.push(
                    token::WHITESPACE,
                    a.len() - a.trim_start_matches(is_space).len(),
                );
                self.state = State::Import;
            } else if matches!(word, "true" | "false" | "null") {
                s.push(token::KEYWORD_CONSTANT, word.len());
            } else if word == "class" || word == "interface" {
                s.push(token::KEYWORD_DECLARATION, word.len());
                self.state = State::Class;
            } else if word == "var" && ws > 0 {
                s.push(token::KEYWORD_DECLARATION, 3);
                s.push(token::WHITESPACE, ws);
                self.state = State::Var;
            } else if line_start && label(rest) == Some(0) {
                s.push(token::NAME_LABEL, name.len());
                s.push(token::PUNCTUATION, 1);
            } else {
                s.push(token::NAME, name.len());
            }
            return;
        }
        match c {
            '"' if rest.starts_with("\"\"\"\n") => text_block(s),
            '"' => string(s),
            '\'' => match char_lit(rest) {
                Some(n) => s.push(token::STRING_CHAR, n),
                None => s.push(token::ERROR, 1),
            },
            '.' if name_len(&rest[1..]) > 0 => {
                s.push(token::PUNCTUATION, 1);
                s.push(token::NAME_ATTRIBUTE, name_len(&rest[1..]));
            }
            '0'..='9' | '.' if number(rest).is_some() => {
                let (kind, n) = number(rest).unwrap_or((token::NUMBER, 1));
                s.push(kind, n);
            }
            '~' | '^' | '*' | '!' | '%' | '&' | '[' | ']' | '<' | '>' | '|' | '+' | '=' | '/'
            | '?' | '-' => s.push(token::OPERATOR, 1),
            '{' | '}' | '(' | ')' | ';' | ':' | '.' | ',' => s.push(token::PUNCTUATION, 1),
            _ => s.push(token::ERROR, c.len_utf8()),
        }
    }
}

/// The length of the whitespace before the label (`name:`) at the
/// start of `s`, if there is one.
fn label(s: &str) -> Option<usize> {
    let lead = s.len() - s.trim_start_matches(is_space).len();
    let n = name_len(&s[lead..]);
    (n > 0 && s[lead + n..].starts_with(':')).then_some(lead)
}

/// The length of the character literal at the start of `s` (its `'`).
fn char_lit(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.get(1) == Some(&b'\\') {
        if b.get(2) == Some(&b'u')
            && b.len() >= 8
            && b[3..7].iter().all(u8::is_ascii_hexdigit)
            && b[7] == b'\''
        {
            return Some(8);
        }
        let c = s[2..].chars().next()?;
        return s[2 + c.len_utf8()..]
            .starts_with('\'')
            .then(|| 3 + c.len_utf8());
    }
    let c = s[1..].chars().next()?;
    s[1 + c.len_utf8()..]
        .starts_with('\'')
        .then(|| 2 + c.len_utf8())
}

/// The body of a string, up to `end` (`"` or `"""`).
fn string_body(s: &mut Scanner<'_, '_>, end: &str) {
    while let Some(c) = s.peek() {
        let start = s.pos;
        if s.starts_with(end) {
            s.push(token::STRING, end.len());
            return;
        }
        match c {
            '"' => s.push(token::STRING, 1),
            '\\' if s.starts_with("\\\\") || s.starts_with("\\\"") => s.push(token::STRING, 2),
            '\\' => s.push(token::STRING, 1),
            _ => {
                s.eat_while(|c| c != '"' && c != '\\');
                s.token(token::STRING, start);
            }
        }
    }
}

fn string(s: &mut Scanner<'_, '_>) {
    s.push(token::STRING, 1);
    string_body(s, "\"");
}

fn text_block(s: &mut Scanner<'_, '_>) {
    s.push(token::STRING, 4);
    string_body(s, "\"\"\"");
}

/// The length of a run of digits (of `f`) and `_` after a first digit.
fn digits(s: &str, f: fn(&u8) -> bool) -> usize {
    let b = s.as_bytes();
    if !b.first().is_some_and(f) {
        return 0;
    }
    1 + b[1..].iter().take_while(|c| f(c) || **c == b'_').count()
}

/// The length of an exponent (`e+5`, `p-2`) of letter `e` (either case).
fn exponent(s: &str, e: u8) -> usize {
    let b = s.as_bytes();
    if !b.first().is_some_and(|c| c.eq_ignore_ascii_case(&e)) {
        return 0;
    }
    let sign = usize::from(matches!(b.get(1), Some(b'+' | b'-')));
    let d = digits(&s[1 + sign..], u8::is_ascii_digit);
    if d == 0 { 0 } else { 1 + sign + d }
}

fn float_suffix(s: &str) -> usize {
    usize::from(s.starts_with(['f', 'F', 'd', 'D']))
}

fn long_suffix(s: &str) -> usize {
    usize::from(s.starts_with(['l', 'L']))
}

/// The type and length of the number at the start of `s`.
fn number(s: &str) -> Option<(token::Tok, usize)> {
    let dec = u8::is_ascii_digit;
    let hex = u8::is_ascii_hexdigit;
    let b = s.as_bytes();
    let x = b.len() > 1 && b[0] == b'0' && matches!(b[1], b'x' | b'X');
    // Hex floats: `0x1.8p1`, `0x.8p-2`.
    if x {
        let h = &s[2..];
        let int = digits(h, hex);
        let mut i = int;
        if h[i..].starts_with('.') {
            i += 1 + digits(&h[i + 1..], hex);
        }
        if i > usize::from(int == 0) {
            let e = exponent(&h[i..], b'p');
            if e > 0 {
                let n = 2 + i + e;
                return Some((token::NUMBER_FLOAT, n + float_suffix(&s[n..])));
            }
        }
    }
    // Floats: `1.`, `1.5`, `.5`, with an exponent and a suffix; or one
    // digit with an exponent or a suffix.
    let int = digits(s, dec);
    let point = if int > 0 && s[int..].starts_with('.') {
        Some(int + 1 + digits(&s[int + 1..], dec))
    } else if int == 0 && s.starts_with('.') && digits(&s[1..], dec) > 0 {
        Some(1 + digits(&s[1..], dec))
    } else {
        None
    };
    if let Some(i) = point {
        let n = i + exponent(&s[i..], b'e');
        return Some((token::NUMBER_FLOAT, n + float_suffix(&s[n..])));
    }
    if int > 0 {
        let e = exponent(&s[1..], b'e');
        if e > 0 {
            let n = 1 + e;
            return Some((token::NUMBER_FLOAT, n + float_suffix(&s[n..])));
        }
        if float_suffix(&s[1..]) == 1 {
            return Some((token::NUMBER_FLOAT, 2));
        }
    }
    if x {
        let n = digits(&s[2..], hex);
        if n > 0 {
            return Some((token::NUMBER_HEX, 2 + n + long_suffix(&s[2 + n..])));
        }
    }
    if b.len() > 1 && b[0] == b'0' && matches!(b[1], b'b' | b'B') {
        let n = digits(&s[2..], |c| matches!(c, b'0' | b'1'));
        if n > 0 {
            return Some((token::NUMBER_BIN, 2 + n + long_suffix(&s[2 + n..])));
        }
    }
    if b.first() == Some(&b'0') {
        let n = b[1..]
            .iter()
            .take_while(|c| matches!(c, b'0'..=b'7' | b'_'))
            .count();
        if n > 0 {
            return Some((token::NUMBER_OCT, 1 + n + long_suffix(&s[1 + n..])));
        }
        return Some((token::NUMBER_INTEGER, 1));
    }
    if int > 0 {
        return Some((token::NUMBER_INTEGER, int + long_suffix(&s[int..])));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(code: &str, text: &str) -> token::Tok {
        let mut out = Vec::new();
        lex(code, &mut out);
        out.iter().find(|t| t.text == text).map_or("?", |t| t.kind)
    }

    #[test]
    fn methods() {
        assert_eq!(kind_of("List<T> f(", "f"), token::NAME_FUNCTION);
        assert_eq!(kind_of("new Foo()", "Foo"), token::NAME);
        assert_eq!(kind_of("public Foo(int x)", "Foo"), token::NAME_FUNCTION);
    }

    #[test]
    fn records() {
        assert_eq!(
            kind_of("public record R", "record"),
            token::KEYWORD_DECLARATION
        );
        assert_eq!(kind_of("final record R", "record"), token::NAME);
        assert_eq!(kind_of("record R", "R"), token::NAME_CLASS);
    }
}
