//! Pygments' `rust` lexer, as observed.
//!
//! Names start with an ASCII letter or `_` (other letters are errors,
//! one by one), then go on with letters and digits of any script. Words
//! are keywords (`k`; `let` is `k+kd`, `true` and `false` `k+kc`, the
//! reserved words `k+kr`), primitive types (`k+kt`), `self` and `Self`
//! (`n+nb+bp`), the names of the prelude (`n+nb`) or plain names.
//!
//! After `fn` the name is a function (`n+nf`), after `mod` a namespace
//! (`n+nn`), but not after `default fn` or `default type`. After `struct`, `enum`, `union`, `type`, after `->` and after
//! a `:` (not one of a `::` followed by a word character, a `::` that is
//! one token), the next word is a type: `k+kt`, `n+nb` or, whatever it is
//! (even a keyword), `n+nc`; on the way, whitespace, `&` (`k+kp`) and
//! lifetimes are skipped, anything else ends the type.
//!
//! A lifetime is `'` (`o`) then `static` and `_` (`n+nb`, any number of
//! them) then a name (`n+na`) if one follows; after `break` or
//! `continue`, `'name` is a label (`n+nl`). A character (`l+s+sc`) is one
//! character or one escape between quotes, `b'x'` a byte. Strings
//! (`l+s`) have escapes (`l+s+se`): `\n \r \t \\ \' \" \0`, `\u{...}` (one
//! to six hex digits) and `\x` with two hex digits (at most `7f` but in
//! byte strings); raw strings are one token. Macros of the standard
//! library are `n+nf+fm` with their `!`; other macros are a name and an
//! operator.
//!
//! Numbers: decimal (`l+m+mi`), hex, binary, octal, floats (`l+m+mf`),
//! with `_` anywhere after the first digit; a dot ends a float unless
//! another dot follows it (`1.0.0` is two floats, `1..2` a range); a
//! suffix (`u8`, `isize`, `f64`, ... but `i128` and `u128`) is a keyword.
//! Attributes (`#[..]`, `#![..]`, with their nested brackets) are
//! `c+cp` but for their strings; so are macro variables (`$x`) and the
//! shebang line. `///` and `//!` comments, `/** */` and `/*! */` are doc
//! strings (`l+s+sd`); block comments nest.

use crate::Token;
use crate::scan::{Scanner, ascii_ident_len, is_ident, is_space};
use crate::token;

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "box", "break", "const", "continue", "crate", "dyn", "else", "enum",
    "extern", "fn", "for", "if", "impl", "in", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "static", "struct", "super", "trait", "type", "union", "unsafe", "use", "where",
    "while",
];

const RESERVED: &[&str] = &[
    "abstract", "become", "do", "final", "macro", "override", "priv", "try", "typeof", "unsized",
    "virtual", "yield",
];

const TYPES: &[&str] = &[
    "bool", "char", "f32", "f64", "i128", "i16", "i32", "i64", "i8", "isize", "str", "u128", "u16",
    "u32", "u64", "u8", "usize",
];

const BUILTINS: &[&str] = &[
    "AsMut",
    "AsRef",
    "Box",
    "Clone",
    "Copy",
    "Default",
    "DoubleEndedIterator",
    "Drop",
    "Eq",
    "Err",
    "ExactSizeIterator",
    "Extend",
    "Fn",
    "FnMut",
    "FnOnce",
    "From",
    "Into",
    "IntoIterator",
    "Iterator",
    "None",
    "Ok",
    "Option",
    "Ord",
    "PartialEq",
    "PartialOrd",
    "Result",
    "Send",
    "Sized",
    "Some",
    "String",
    "Sync",
    "ToOwned",
    "ToString",
    "Unpin",
    "Vec",
    "drop",
];

const MACROS: &[&str] = &[
    "asm",
    "assert",
    "assert_eq",
    "assert_ne",
    "cfg",
    "column",
    "compile_error",
    "concat",
    "concat_idents",
    "dbg",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "env",
    "eprint",
    "eprintln",
    "file",
    "format",
    "format_args",
    "format_args_nl",
    "global_asm",
    "include",
    "include_bytes",
    "include_str",
    "is_aarch64_feature_detected",
    "is_arm_feature_detected",
    "is_mips64_feature_detected",
    "is_mips_feature_detected",
    "is_powerpc64_feature_detected",
    "is_powerpc_feature_detected",
    "is_x86_feature_detected",
    "line",
    "llvm_asm",
    "log_syntax",
    "macro_rules",
    "matches",
    "module_path",
    "option_env",
    "panic",
    "print",
    "println",
    "stringify",
    "thread_local",
    "todo",
    "trace_macros",
    "unimplemented",
    "unreachable",
    "vec",
    "write",
    "writeln",
];

/// The suffixes of number literals that are keywords right after them.
const SUFFIXES: &[&str] = &[
    "isize", "usize", "i16", "i32", "i64", "u16", "u32", "u64", "f32", "f64", "i8", "u8",
];

/// What the next name is, after the word before it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Expect {
    /// Anything.
    Any,
    /// A type (after `:`, `->`, `struct`, ...).
    Type,
    /// A function name (after `fn`).
    Func,
    /// A module name (after `mod`).
    Mod,
}

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut s = Scanner::new(code, out);
    let mut expect = Expect::Any;
    // The shebang line, only at the very start.
    if s.starts_with("#!") && s.peek_nth(2).is_some_and(|c| c != '[' && c != '\n') {
        s.until("\n");
        s.token(token::COMMENT_PREPROC, 0);
    }
    while let Some(c) = s.peek() {
        if expect != Expect::Any {
            if is_space(c) {
                let start = s.pos;
                s.eat_while(is_space);
                s.token(token::WHITESPACE, start);
                continue;
            }
            if expect == Expect::Type && c == '&' {
                s.push(token::KEYWORD_PSEUDO, 1);
                continue;
            }
            if expect == Expect::Type && c == '\'' {
                lifetime(&mut s);
                continue;
            }
            let n = ascii_ident_len(s.rest());
            let e = expect;
            expect = Expect::Any;
            if n > 0 {
                let word = &s.rest()[..n];
                let kind = match e {
                    Expect::Func => token::NAME_FUNCTION,
                    Expect::Mod => token::NAME_NAMESPACE,
                    // Primitive and prelude types leave the type open:
                    // `x: Option Foo` makes `Foo` a class too.
                    _ if TYPES.contains(&word) => {
                        expect = e;
                        token::KEYWORD_TYPE
                    }
                    _ if BUILTINS.contains(&word) => {
                        expect = e;
                        token::NAME_BUILTIN
                    }
                    _ => token::NAME_CLASS,
                };
                s.push(kind, n);
                continue;
            }
        }
        expect = root(&mut s, c);
    }
}

/// Scans one token of the root state, starting with `c`; what comes next.
fn root(s: &mut Scanner<'_, '_>, c: char) -> Expect {
    let start = s.pos;
    let rest = s.rest();
    match c {
        '\n' => s.push(token::WHITESPACE, 1),
        c if is_space(c) => {
            s.eat_while(is_space);
            s.token(token::WHITESPACE, start);
        }
        '/' if rest.starts_with("//") => {
            let doc =
                rest.starts_with("//!") || (rest.starts_with("///") && !rest.starts_with("////"));
            s.until("\n");
            s.eat("\n");
            let kind = if doc {
                token::STRING_DOC
            } else {
                token::COMMENT_SINGLE
            };
            s.token(kind, start);
        }
        '/' if rest.starts_with("/*") => block_comment(s),
        '#' if rest.starts_with("#[") || rest.starts_with("#![") => attribute(s),
        '$' => {
            s.bump();
            let n = ascii_ident_len(s.rest());
            // `$x`, or one of `$`, `$(`, `$)`, `$,`, `$(,` and `$),`.
            if n > 0 {
                s.pos += n;
            } else {
                s.eat_if(|c| c == '(' || c == ')');
                s.eat(",");
            }
            s.token(token::COMMENT_PREPROC, start);
        }
        '\'' => {
            if let Some(n) = char_lit(rest, false) {
                s.push(token::STRING_CHAR, n);
            } else {
                lifetime(s);
            }
        }
        '"' => string(s, 1, false),
        'b' if rest.starts_with("b\"") => string(s, 2, true),
        'b' if rest.starts_with("b'") && char_lit(&rest[1..], true).is_some() => {
            let n = char_lit(&rest[1..], true).unwrap_or(0);
            s.push(token::STRING_CHAR, 1 + n);
        }
        'r' | 'b' if raw_string(rest).is_some() => {
            let n = raw_string(rest).unwrap_or(0);
            s.push(token::STRING, n);
        }
        '0'..='9' => number(s),
        c if c == '_' || c.is_ascii_alphabetic() => return word(s),
        ':' if rest.starts_with("::") && rest[2..].starts_with(is_ident) => {
            s.push(token::PUNCTUATION, 2);
        }
        ':' => {
            s.push(token::PUNCTUATION, 1);
            return Expect::Type;
        }
        '-' if rest.starts_with("->") => {
            s.push(token::PUNCTUATION, 2);
            return Expect::Type;
        }
        '.' if rest.starts_with("..=") => s.push(token::OPERATOR, 3),
        '.' if rest.starts_with("..") => s.push(token::OPERATOR, 2),
        '{' | '}' | '(' | ')' | '[' | ']' | ',' | '.' | ';' | '#' => {
            s.push(token::PUNCTUATION, 1);
        }
        '+' | '-' | '*' | '/' | '%' | '^' | '!' | '&' | '|' | '<' | '>' | '=' | '@' | '?' | '~' => {
            s.push(token::OPERATOR, 1);
        }
        _ => {
            s.bump();
            s.token(token::ERROR, start);
        }
    }
    Expect::Any
}

/// A word (at an ASCII letter or `_`): a keyword, a name, a macro, ...
fn word(s: &mut Scanner<'_, '_>) -> Expect {
    let rest = s.rest();
    let n = ascii_ident_len(rest);
    let w = &rest[..n];
    if w == "break" || w == "continue" {
        // With the whitespace after them, and a label if one follows.
        let (ws, l) = label(&rest[n..]);
        s.push(token::KEYWORD, n);
        s.push(token::WHITESPACE, ws);
        s.push(token::NAME_LABEL, l);
        return Expect::Any;
    }
    if w == "default" {
        // `default fn` and `default type` (specialization): keywords,
        // with no function or type name after them.
        let after = &rest[n..];
        let ws = after.len() - after.trim_start_matches(is_space).len();
        let next = &after[ws..];
        if let Some(kw) = ["fn", "type"].iter().find(|k| next.starts_with(**k))
            && ws > 0
            && !next[kw.len()..].starts_with(is_ident)
        {
            s.push(token::KEYWORD, n);
            s.push(token::WHITESPACE, ws);
            s.push(token::KEYWORD, kw.len());
            return Expect::Any;
        }
    }
    if rest[n..].starts_with('!') && MACROS.contains(&w) {
        s.push(token::NAME_FUNCTION_MAGIC, n + 1);
        return Expect::Any;
    }
    let kind = if w == "let" {
        token::KEYWORD_DECLARATION
    } else if w == "true" || w == "false" {
        token::KEYWORD_CONSTANT
    } else if w == "self" || w == "Self" {
        token::NAME_BUILTIN_PSEUDO
    } else if KEYWORDS.contains(&w) {
        token::KEYWORD
    } else if RESERVED.contains(&w) {
        token::KEYWORD_RESERVED
    } else if TYPES.contains(&w) {
        token::KEYWORD_TYPE
    } else if BUILTINS.contains(&w) {
        token::NAME_BUILTIN
    } else {
        token::NAME
    };
    s.push(kind, n);
    match w {
        "fn" => Expect::Func,
        "mod" => Expect::Mod,
        "struct" | "enum" | "union" | "type" => Expect::Type,
        _ => Expect::Any,
    }
}

/// The lengths of the whitespace and of the label (`'name`, if any) at
/// the start of `s`.
fn label(s: &str) -> (usize, usize) {
    let ws = s.len() - s.trim_start_matches(is_space).len();
    let l = s[ws..].strip_prefix('\'').map_or(0, ascii_ident_len);
    (ws, if l > 0 { l + 1 } else { 0 })
}

/// A lifetime, at its `'`.
fn lifetime(s: &mut Scanner<'_, '_>) {
    s.push(token::OPERATOR, 1);
    loop {
        if s.starts_with("static") {
            s.push(token::NAME_BUILTIN, 6);
        } else if s.starts_with("_") {
            s.push(token::NAME_BUILTIN, 1);
        } else {
            break;
        }
    }
    if s.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
        let n = ascii_ident_len(s.rest());
        s.push(token::NAME_ATTRIBUTE, n);
    }
}

/// The length of the escape at the start of `s` (at its `\`), if any.
fn escape(s: &str, byte: bool) -> Option<usize> {
    let b = s.as_bytes();
    match b.get(1)? {
        b'n' | b'r' | b't' | b'\\' | b'\'' | b'"' | b'0' => Some(2),
        b'x' => {
            let hi = *b.get(2)?;
            let ok = if byte {
                hi.is_ascii_hexdigit()
            } else {
                (b'0'..=b'7').contains(&hi)
            };
            (ok && b.get(3)?.is_ascii_hexdigit()).then_some(4)
        }
        b'u' if b.get(2) == Some(&b'{') => {
            let n = b[3..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
            ((1..=6).contains(&n) && b.get(3 + n) == Some(&b'}')).then_some(4 + n)
        }
        _ => None,
    }
}

/// The length of the character literal at the start of `s` (at its `'`).
fn char_lit(s: &str, byte: bool) -> Option<usize> {
    let body = &s[1..];
    if body.starts_with('\\')
        && let Some(n) = escape(body, byte)
        && body[n..].starts_with('\'')
    {
        return Some(n + 2);
    }
    let c = body.chars().next()?;
    (c != '\n' && body[c.len_utf8()..].starts_with('\'')).then(|| c.len_utf8() + 2)
}

/// The length of the raw string (`r#"..."#`, `br"..."`) at the start of
/// `s`, if it is one and it ends.
fn raw_string(s: &str) -> Option<usize> {
    let after_r = s.strip_prefix("br").or_else(|| s.strip_prefix('r'))?;
    let hashes = after_r.len() - after_r.trim_start_matches('#').len();
    let body = after_r[hashes..].strip_prefix('"')?;
    let close = format!("\"{}", "#".repeat(hashes));
    let end = body.find(&close)?;
    Some(s.len() - body.len() + end + close.len())
}

/// A string, at its start (`"`, `b"`: `open` bytes).
fn string(s: &mut Scanner<'_, '_>, open: usize, byte: bool) {
    s.push(token::STRING, open);
    while let Some(c) = s.peek() {
        let start = s.pos;
        match c {
            '"' => {
                s.push(token::STRING, 1);
                return;
            }
            '\\' => match escape(s.rest(), byte) {
                Some(n) => s.push(token::STRING_ESCAPE, n),
                None => s.push(token::STRING, 1),
            },
            _ => {
                s.eat_while(|c| c != '"' && c != '\\');
                s.token(token::STRING, start);
            }
        }
    }
}

/// A block comment, at its `/*`: nested comments end with it.
fn block_comment(s: &mut Scanner<'_, '_>) {
    let rest = s.rest();
    let (kind, open) = if rest.starts_with("/*!") {
        (token::STRING_DOC, 3)
    } else if let Some(c) = rest.strip_prefix("/**").and_then(|r| r.chars().next())
        && c != '*'
        && c != '/'
    {
        (token::STRING_DOC, 3 + c.len_utf8())
    } else {
        (token::COMMENT_MULTILINE, 2)
    };
    s.push(kind, open);
    let mut depth = 1;
    while !s.done() {
        let start = s.pos;
        if s.eat("/*") {
            depth += 1;
        } else if s.eat("*/") {
            depth -= 1;
        } else if !s.eat_if(|c| c == '*' || c == '/') {
            s.eat_while(|c| c != '*' && c != '/');
        }
        s.token(kind, start);
        if depth == 0 {
            return;
        }
    }
}

/// An attribute, at its `#`: up to its `]`, with nested brackets.
fn attribute(s: &mut Scanner<'_, '_>) {
    let open = if s.starts_with("#!") { 3 } else { 2 };
    s.push(token::COMMENT_PREPROC, open);
    let mut depth = 1;
    while let Some(c) = s.peek() {
        let start = s.pos;
        match c {
            '"' => string(s, 1, false),
            '[' => {
                depth += 1;
                s.push(token::COMMENT_PREPROC, 1);
            }
            ']' => {
                depth -= 1;
                s.push(token::COMMENT_PREPROC, 1);
                if depth == 0 {
                    return;
                }
            }
            _ => {
                s.eat_while(|c| !matches!(c, '"' | '[' | ']'));
                s.token(token::COMMENT_PREPROC, start);
            }
        }
    }
}

fn is_digit_(c: char) -> bool {
    c.is_ascii_digit() || c == '_'
}

/// The length of the exponent at the start of `s` (`e+_1`), if any.
fn exponent(s: &str) -> Option<usize> {
    let r = s.strip_prefix(['e', 'E'])?;
    let sign = usize::from(r.starts_with(['+', '-']));
    let n = r[sign..].len() - r[sign..].trim_start_matches(is_digit_).len();
    (n > 0).then_some(1 + sign + n)
}

/// A number, at its first digit, and its suffix.
fn number(s: &mut Scanner<'_, '_>) {
    let start = s.pos;
    let rest = s.rest();
    let radix = |p: &str, f: fn(char) -> bool| {
        rest.strip_prefix(p)
            .map(|r| r.len() - r.trim_start_matches(|c| f(c) || c == '_').len())
            .filter(|&n| n > 0)
    };
    let kind = if let Some(n) =
        radix("0x", |c| c.is_ascii_hexdigit()).or_else(|| radix("0X", |c| c.is_ascii_hexdigit()))
    {
        s.pos += 2 + n;
        token::NUMBER_HEX
    } else if let Some(n) = radix("0b", |c| c == '0' || c == '1') {
        s.pos += 2 + n;
        token::NUMBER_BIN
    } else if let Some(n) = radix("0o", |c| ('0'..='7').contains(&c)) {
        s.pos += 2 + n;
        token::NUMBER_OCT
    } else {
        s.eat_while(is_digit_);
        let r = s.rest();
        if let Some(frac) = r.strip_prefix('.') {
            let digits = frac.len() - frac.trim_start_matches(is_digit_).len();
            if digits > 0
                && let Some(e) = exponent(&frac[digits..])
            {
                // A fraction and an exponent.
                s.pos += 1 + digits + e;
                token::NUMBER_FLOAT
            } else if !frac[digits..].starts_with('.') {
                s.pos += 1 + digits;
                token::NUMBER_FLOAT
            } else if digits > 0 {
                // `1.23.`: the float leaves its last digit, which is not
                // followed by a dot, to the next number.
                s.pos += digits;
                token::NUMBER_FLOAT
            } else {
                token::NUMBER_INTEGER
            }
        } else if let Some(e) = exponent(r) {
            s.pos += e;
            token::NUMBER_FLOAT
        } else {
            token::NUMBER_INTEGER
        }
    };
    s.token(kind, start);
    if let Some(suf) = SUFFIXES.iter().find(|x| s.starts_with(x)) {
        s.push(token::KEYWORD, suf.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::Tok;

    fn kinds(code: &str) -> Vec<(Tok, &str)> {
        let mut out = Vec::new();
        lex(code, &mut out);
        out.iter()
            .map(|t| match &t.text {
                std::borrow::Cow::Borrowed(b) => (t.kind, *b),
                std::borrow::Cow::Owned(_) => unreachable!("borrowed"),
            })
            .collect()
    }

    #[test]
    fn floats() {
        let k = kinds("1.0.0 1..2");
        assert_eq!(k[0], (token::NUMBER_FLOAT, "1."));
        assert_eq!(k[1], (token::NUMBER_FLOAT, "0.0"));
        assert_eq!(k[3], (token::NUMBER_INTEGER, "1"));
    }

    #[test]
    fn lifetimes() {
        let k = kinds("'static_x 'a'");
        assert_eq!(k[1], (token::NAME_BUILTIN, "static"));
        assert_eq!(k[3], (token::NAME_ATTRIBUTE, "x"));
        assert_eq!(k[5], (token::STRING_CHAR, "'a'"));
    }
}
