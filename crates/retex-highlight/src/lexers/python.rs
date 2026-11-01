//! Pygments' `python` lexer (Python 3), as observed with
//! `tools/minted/tok.py`.
//!
//! **Whitespace.** A newline is `Text.Whitespace`, other whitespace plain
//! `Text`, and so is a backslash (with the newline after it, a line
//! continuation). At the start of a line, whitespace (newlines included)
//! followed by a triple-quoted string that ends somewhere, with up to two
//! prefix letters among `rRuUbB`, is `Text.Whitespace` and the string a
//! docstring (`String.Doc`, one token, up to the first closing triple
//! quote, without escapes); anywhere else a triple-quoted string is an
//! ordinary one. A comment runs to the end of the line; `#!` at the very
//! start is a hashbang.
//!
//! **Names.** Keywords, builtins and the other word lists match whole
//! words (runs of letters, digits and `_`); builtins, pseudo-builtins
//! (`self`, `cls`, ...) and exceptions do not right after a `.`, keywords
//! and magic names (`__init__`, `__name__`) do. `def`, `class`, `import`
//! and `from` are keywords only when whitespace (`Text.Whitespace`, line
//! continuations included) follows: the name after `def` is a function (or a magic one), after
//! `class` a class (characters before it are errors, up to a newline);
//! `import` is followed by dotted module names, `as` and commas (their
//! whitespace is `Text.Whitespace`), `from` by a dotted module name and
//! then `import` (also in `raise E from e`, and `from None`). `yield
//! from` (one space) is a single keyword. `@name` is a decorator, anywhere.
//!
//! **Soft keywords.** `match` and `case` at the start of a line are
//! keywords unless what follows (after spaces) is one of `:,;=^&|@~)]}`
//! or a hard keyword. Then, if whitespace and, on the same line, a `_`
//! not followed by a word character come next (with no `_` in between),
//! the whitespace is `Text.Whitespace`, the text between is lexed on its
//! own and the `_` is a keyword, and the same goes on from that `_`
//! (whose whitespace may span lines). Without such a `_`, the soft
//! keyword's whitespace is plain `Text`.
//!
//! **Numbers.** Floats (`1.`, `.5`, `1e5`, with `_` between digits; a `j`
//! only after an exponent without a fraction), hexadecimal, octal and
//! binary integers with their prefixes, and decimal integers.
//!
//! **Strings.** Prefixes (`r`, `u`, `b`, `f`, `rb`, `br`, `fr`, `rf`, in
//! any case) are `String.Affix`. A string on one line that does not end
//! there stops before the newline, which goes back to plain code (out of
//! any f-string it is in). Escapes: in raw strings only `\\`, `\` before
//! the string's quote and before a newline (none in triple-quoted raw
//! strings); in other bytes `\` before a newline, a quote, `\` or a
//! letter of `abfnrtv`, octal and `\x`; in other strings also `\u`, `\U`
//! and `\N{}`.
//! Strings other than f-strings highlight `%` conversions and `{}`
//! fields of `str.format` (`String.Interpol`); `{{` is plain. In
//! f-strings, `{{` and `}}` are escapes, and `{` starts an expression,
//! lexed as code but with `Text.Whitespace`, with `#` and `\` errors and
//! with only some keywords (those of expressions, `async for` as one),
//! that a `}` (after an optional `=` and conversion `!s`, `!r`, `!a` or
//! `!f`) ends, at its own bracket depth, or a `:` turns into a format
//! spec, where `{` starts a nested expression.

use crate::Token;
use crate::scan::Scanner;
use crate::token::{self, Tok};

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut l = Lexer {
        s: Scanner::new(code, out),
        stack: Vec::new(),
    };
    l.run();
}

/// The kind of a string.
#[derive(Clone, Copy)]
struct Quote {
    /// `'` or `"`.
    q: char,
    triple: bool,
    raw: bool,
    bytes: bool,
    /// An f-string.
    fmt: bool,
    /// `String.Single` or `String.Double`.
    kind: Tok,
}

/// Where the lexer is, besides plain code.
#[derive(Clone, Copy)]
enum State {
    /// In a string.
    Str(Quote),
    /// In an expression of an f-string (of that quote), at that bracket
    /// depth.
    Expr(Quote, usize),
    /// In a format spec of an f-string.
    Spec(Quote),
}

struct Lexer<'a, 'o> {
    s: Scanner<'a, 'o>,
    stack: Vec<State>,
}

/// Python's `\s`.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Python's `\w`.
fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// A character that can start an identifier (about Unicode's XID_Start).
fn is_id_start(c: char) -> bool {
    c == '_' || c.is_alphabetic() || c == '\u{2118}' || c == '\u{212e}'
}

/// A character that can continue an identifier (about XID_Continue).
fn is_id_continue(c: char) -> bool {
    if c.is_ascii() {
        return c == '_' || c.is_ascii_alphanumeric();
    }
    let u = c as u32;
    // Numbers that are not digits (`²`, `½`, `①`) are not.
    let other_number = matches!(u, 0xb2 | 0xb3 | 0xb9 | 0xbc..=0xbe | 0x2070..=0x209f
        | 0x2150..=0x215f | 0x2189 | 0x2460..=0x24ff | 0x2776..=0x2793);
    (c.is_alphanumeric() && !other_number)
        || is_id_start(c)
        // Combining marks, connector punctuation, middle dots.
        || matches!(u, 0x300..=0x36f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff
            | 0xfe20..=0xfe2f | 0xb7 | 0x387 | 0x203f | 0x2040 | 0x2054 | 0xfe33 | 0xfe34
            | 0xfe4d..=0xfe4f | 0xff3f)
}

/// The length of the run of `f` characters at the start of `s`.
fn run(s: &str, f: impl Fn(char) -> bool) -> usize {
    s.len() - s.trim_start_matches(f).len()
}

/// The word (`\w` run) at the start of `s`.
fn word(s: &str) -> &str {
    &s[..run(s, is_word)]
}

/// The length of the identifier at the start of `s` (0 if none).
fn ident(s: &str) -> usize {
    match s.chars().next() {
        Some(c) if is_id_start(c) => c.len_utf8() + run(&s[c.len_utf8()..], is_id_continue),
        _ => 0,
    }
}

const KEYWORDS: &[&str] = &[
    "as", "assert", "async", "await", "break", "continue", "del", "elif", "else", "except",
    "finally", "for", "global", "if", "lambda", "nonlocal", "pass", "raise", "return", "try",
    "while", "with", "yield",
];

/// The keywords of [`KEYWORDS`] that are keywords in f-string expressions.
const EXPR_KEYWORDS: &[&str] = &["await", "else", "for", "if", "lambda", "yield"];

const CONSTANTS: &[&str] = &["True", "False", "None"];

const WORD_OPERATORS: &[&str] = &["and", "in", "is", "not", "or"];

/// The keywords after which `match` and `case` are names.
const HARD_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda",
    "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
];

const BUILTINS: &[&str] = &[
    "__import__",
    "abs",
    "aiter",
    "all",
    "any",
    "bin",
    "bool",
    "breakpoint",
    "bytearray",
    "bytes",
    "callable",
    "chr",
    "classmethod",
    "compile",
    "complex",
    "delattr",
    "dict",
    "dir",
    "divmod",
    "enumerate",
    "eval",
    "filter",
    "float",
    "format",
    "frozenset",
    "getattr",
    "globals",
    "hasattr",
    "hash",
    "hex",
    "id",
    "input",
    "int",
    "isinstance",
    "issubclass",
    "iter",
    "len",
    "list",
    "locals",
    "map",
    "max",
    "memoryview",
    "min",
    "next",
    "object",
    "oct",
    "open",
    "ord",
    "pow",
    "print",
    "property",
    "range",
    "repr",
    "reversed",
    "round",
    "set",
    "setattr",
    "slice",
    "sorted",
    "staticmethod",
    "str",
    "sum",
    "super",
    "tuple",
    "type",
    "vars",
    "zip",
];

const PSEUDO_BUILTINS: &[&str] = &["Ellipsis", "NotImplemented", "cls", "self"];

const EXCEPTIONS: &[&str] = &[
    "ArithmeticError",
    "AssertionError",
    "AttributeError",
    "BaseException",
    "BlockingIOError",
    "BrokenPipeError",
    "BufferError",
    "BytesWarning",
    "ChildProcessError",
    "ConnectionAbortedError",
    "ConnectionError",
    "ConnectionRefusedError",
    "ConnectionResetError",
    "DeprecationWarning",
    "EOFError",
    "EncodingWarning",
    "EnvironmentError",
    "Exception",
    "FileExistsError",
    "FileNotFoundError",
    "FloatingPointError",
    "FutureWarning",
    "GeneratorExit",
    "IOError",
    "ImportError",
    "ImportWarning",
    "IndentationError",
    "IndexError",
    "InterruptedError",
    "IsADirectoryError",
    "KeyError",
    "KeyboardInterrupt",
    "LookupError",
    "MemoryError",
    "ModuleNotFoundError",
    "NameError",
    "NotADirectoryError",
    "NotImplementedError",
    "OSError",
    "OverflowError",
    "PendingDeprecationWarning",
    "PermissionError",
    "ProcessLookupError",
    "RecursionError",
    "ReferenceError",
    "ResourceWarning",
    "RuntimeError",
    "RuntimeWarning",
    "StopAsyncIteration",
    "StopIteration",
    "SyntaxError",
    "SyntaxWarning",
    "SystemError",
    "SystemExit",
    "TabError",
    "TimeoutError",
    "TypeError",
    "UnboundLocalError",
    "UnicodeDecodeError",
    "UnicodeEncodeError",
    "UnicodeError",
    "UnicodeTranslateError",
    "UnicodeWarning",
    "UserWarning",
    "VMSError",
    "ValueError",
    "Warning",
    "WindowsError",
    "ZeroDivisionError",
];

const MAGIC_FUNCTIONS: &[&str] = &[
    "__abs__",
    "__add__",
    "__aenter__",
    "__aexit__",
    "__aiter__",
    "__and__",
    "__anext__",
    "__await__",
    "__bool__",
    "__bytes__",
    "__call__",
    "__complex__",
    "__contains__",
    "__del__",
    "__delattr__",
    "__delete__",
    "__delitem__",
    "__dir__",
    "__divmod__",
    "__enter__",
    "__eq__",
    "__exit__",
    "__float__",
    "__floordiv__",
    "__format__",
    "__ge__",
    "__get__",
    "__getattr__",
    "__getattribute__",
    "__getitem__",
    "__gt__",
    "__hash__",
    "__iadd__",
    "__iand__",
    "__ifloordiv__",
    "__ilshift__",
    "__imatmul__",
    "__imod__",
    "__imul__",
    "__index__",
    "__init__",
    "__instancecheck__",
    "__int__",
    "__invert__",
    "__ior__",
    "__ipow__",
    "__irshift__",
    "__isub__",
    "__iter__",
    "__itruediv__",
    "__ixor__",
    "__le__",
    "__len__",
    "__length_hint__",
    "__lshift__",
    "__lt__",
    "__matmul__",
    "__missing__",
    "__mod__",
    "__mul__",
    "__ne__",
    "__neg__",
    "__new__",
    "__next__",
    "__or__",
    "__pos__",
    "__pow__",
    "__prepare__",
    "__radd__",
    "__rand__",
    "__rdivmod__",
    "__repr__",
    "__reversed__",
    "__rfloordiv__",
    "__rlshift__",
    "__rmatmul__",
    "__rmod__",
    "__rmul__",
    "__ror__",
    "__round__",
    "__rpow__",
    "__rrshift__",
    "__rshift__",
    "__rsub__",
    "__rtruediv__",
    "__rxor__",
    "__set__",
    "__setattr__",
    "__setitem__",
    "__str__",
    "__sub__",
    "__subclasscheck__",
    "__truediv__",
    "__xor__",
];

const MAGIC_VARIABLES: &[&str] = &[
    "__annotations__",
    "__bases__",
    "__class__",
    "__closure__",
    "__code__",
    "__defaults__",
    "__dict__",
    "__doc__",
    "__file__",
    "__func__",
    "__globals__",
    "__kwdefaults__",
    "__module__",
    "__mro__",
    "__name__",
    "__objclass__",
    "__qualname__",
    "__self__",
    "__slots__",
    "__weakref__",
];

/// The end of `d(_?d)*` from byte `i` of `b`, if a digit `d` is there.
fn digits(b: &[u8], i: usize, d: impl Fn(u8) -> bool) -> Option<usize> {
    if !b.get(i).is_some_and(|&c| d(c)) {
        return None;
    }
    let mut j = i + 1;
    loop {
        match b.get(j) {
            Some(&c) if d(c) => j += 1,
            Some(b'_') if b.get(j + 1).is_some_and(|&c| d(c)) => j += 2,
            _ => return Some(j),
        }
    }
}

/// The end of an exponent `[eE][+-]?digits` from byte `i` of `b`.
fn exponent(b: &[u8], i: usize) -> Option<usize> {
    if !matches!(b.get(i), Some(b'e' | b'E')) {
        return None;
    }
    let j = if matches!(b.get(i + 1), Some(b'+' | b'-')) {
        i + 2
    } else {
        i + 1
    };
    digits(b, j, |c| c.is_ascii_digit())
}

/// The number at the start of `s`: its length and type.
fn number(s: &str) -> Option<(usize, Tok)> {
    let b = s.as_bytes();
    let dec = |c: u8| c.is_ascii_digit();
    let int = digits(b, 0, dec);
    if let Some(e) = int
        && b.get(e) == Some(&b'.')
    {
        let mut j = digits(b, e + 1, dec).unwrap_or(e + 1);
        j = exponent(b, j).unwrap_or(j);
        return Some((j, token::NUMBER_FLOAT));
    }
    if b.first() == Some(&b'.')
        && let Some(f) = digits(b, 1, dec)
    {
        return Some((exponent(b, f).unwrap_or(f), token::NUMBER_FLOAT));
    }
    if let Some(e) = int
        && let Some(x) = exponent(b, e)
    {
        let j = if b.get(x) == Some(&b'j') { x + 1 } else { x };
        return Some((j, token::NUMBER_FLOAT));
    }
    if b.first() == Some(&b'0') {
        let (d, kind): (fn(u8) -> bool, Tok) = match b.get(1) {
            Some(b'x' | b'X') => (|c| c.is_ascii_hexdigit(), token::NUMBER_HEX),
            Some(b'o' | b'O') => (|c| (b'0'..=b'7').contains(&c), token::NUMBER_OCT),
            Some(b'b' | b'B') => (|c| c == b'0' || c == b'1', token::NUMBER_BIN),
            _ => (|_| false, token::NUMBER_INTEGER),
        };
        // `(_?d)+` after the prefix.
        let start = if b.get(2) == Some(&b'_') { 3 } else { 2 };
        if kind != token::NUMBER_INTEGER
            && let Some(e) = digits(b, start, d)
        {
            return Some((e, kind));
        }
    }
    int.map(|e| (e, token::NUMBER_INTEGER))
}

/// The length of the `%` conversion at the start of `s` (`%-5.2f`):
/// `%(name)`, flags, width, precision, length modifier and type.
fn percent_spec(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 1;
    if b.get(i) == Some(&b'(') {
        let n = run(&s[i + 1..], is_word);
        if n == 0 || b.get(i + 1 + n) != Some(&b')') {
            return None;
        }
        i += n + 2;
    }
    while matches!(b.get(i), Some(b'-' | b'#' | b'0' | b' ' | b'+')) {
        i += 1;
    }
    let width = |i: usize| {
        if b.get(i) == Some(&b'*') {
            Some(i + 1)
        } else {
            let n = run(&s[i..], |c| c.is_ascii_digit());
            (n > 0).then_some(i + n)
        }
    };
    if let Some(j) = width(i) {
        i = j;
    }
    if b.get(i) == Some(&b'.')
        && let Some(j) = width(i + 1)
    {
        i = j;
    }
    if matches!(b.get(i), Some(b'h' | b'l' | b'L')) {
        i += 1;
    }
    match b.get(i) {
        Some(c) if b"EFGXcdefgiorsaux%".contains(c) => Some(i + 1),
        _ => None,
    }
}

/// The length of the `str.format` field at the start of `s` (`{0.x!r:>10}`).
fn format_field(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 1;
    let n = run(&s[i..], is_word);
    if n > 0 {
        i += n;
        loop {
            match b.get(i) {
                Some(b'.') => {
                    let n = run(&s[i + 1..], is_word);
                    if n == 0 {
                        break;
                    }
                    i += 1 + n;
                }
                Some(b'[') => match s[i + 1..].find(']') {
                    Some(n) if n > 0 => i += n + 2,
                    _ => break,
                },
                _ => break,
            }
        }
    }
    if b.get(i) == Some(&b'!') && matches!(b.get(i + 1), Some(b's' | b'r' | b'a')) {
        i += 2;
    }
    if b.get(i) == Some(&b':') {
        i += 1;
        let rest = &s[i..];
        let align = |c: char| matches!(c, '<' | '>' | '=' | '^');
        let mut fill = rest.chars();
        // `(.?[<>=^])?`: with a fill character, without, or no alignment.
        let starts = [
            fill.next()
                .filter(|&c| c != '\n')
                .and_then(|c| fill.next().filter(|&a| align(a)).map(|_| c.len_utf8() + 1)),
            rest.starts_with(align).then_some(1),
            Some(0),
        ];
        return starts.into_iter().flatten().find_map(|n| {
            let rest = rest.as_bytes();
            let mut j = n;
            if matches!(rest.get(j), Some(b'-' | b'+' | b' ')) {
                j += 1;
            }
            if rest.get(j) == Some(&b'#') {
                j += 1;
            }
            if rest.get(j) == Some(&b'0') {
                j += 1;
            }
            while rest.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            if rest.get(j) == Some(&b',') {
                j += 1;
            }
            if rest.get(j) == Some(&b'.') && rest.get(j + 1).is_some_and(u8::is_ascii_digit) {
                j += 1;
                while rest.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
            }
            if rest.get(j).is_some_and(|c| b"EFGXbcdefgnosx%".contains(c)) {
                j += 1;
            }
            (rest.get(j) == Some(&b'}')).then_some(i + j + 1)
        });
    }
    (b.get(i) == Some(&b'}')).then_some(i + 1)
}

/// The length of the escape at the start of `s` (a backslash) in a
/// string of kind `q`.
fn escape(s: &str, q: Quote) -> Option<usize> {
    let mut c = s[1..].chars();
    let next = c.next()?;
    if q.raw {
        return (!q.triple && (next == '\\' || next == '\n' || next == q.q)).then_some(2);
    }
    let hex = |n: usize| {
        let h = s[2..]
            .bytes()
            .take(n)
            .take_while(u8::is_ascii_hexdigit)
            .count();
        (h == n).then_some(2 + n)
    };
    match next {
        '\n' | '\\' | '\'' | '"' | 'a' | 'b' | 'f' | 'n' | 'r' | 't' | 'v' => Some(2),
        '0'..='7' => Some(
            1 + s[1..]
                .bytes()
                .take(3)
                .take_while(|c| (b'0'..=b'7').contains(c))
                .count(),
        ),
        'x' => hex(2),
        'u' if !q.bytes => hex(4),
        'U' if !q.bytes => hex(8),
        'N' if !q.bytes && s[2..].starts_with('{') => s[3..].find('}').map(|n| n + 4),
        _ => None,
    }
}

impl<'a> Lexer<'a, '_> {
    fn run(&mut self) {
        while !self.s.done() {
            match self.stack.last().copied() {
                None => self.root(),
                Some(State::Str(q)) => self.string(q),
                Some(State::Expr(q, depth)) => self.expr(q, depth),
                Some(State::Spec(q)) => self.spec(q),
            }
        }
    }

    fn push(&mut self, kind: Tok, len: usize) {
        self.s.push(kind, len);
    }

    /// Code, outside strings.
    fn root(&mut self) {
        let rest = self.s.rest();
        if self.s.pos == 0 && rest.starts_with("#!") {
            self.push(
                token::COMMENT_HASHBANG,
                rest.find('\n').unwrap_or(rest.len()),
            );
            return;
        }
        let line_start = self.s.pos == 0 || self.s.prev() == Some('\n');
        if line_start && (self.docstring() || self.soft_keyword()) {
            return;
        }
        self.code(false);
    }

    /// A docstring at the start of a line.
    fn docstring(&mut self) -> bool {
        let rest = self.s.rest();
        let ws = run(rest, is_space);
        let after = &rest[ws..];
        let affix = after
            .bytes()
            .take(2)
            .take_while(|c| b"rRuUbB".contains(c))
            .count();
        let body = &after[affix..];
        let Some(quote) = ["\"\"\"", "'''"].into_iter().find(|q| body.starts_with(q)) else {
            return false;
        };
        let Some(end) = body[3..].find(quote) else {
            return false;
        };
        self.push(token::WHITESPACE, ws);
        self.push(token::STRING_AFFIX, affix);
        self.push(token::STRING_DOC, end + 6);
        true
    }

    /// `match` or `case` at the start of a line, as a keyword.
    fn soft_keyword(&mut self) -> bool {
        let rest = self.s.rest();
        let indent = run(rest, |c| c != '\n' && is_space(c));
        let w = word(&rest[indent..]);
        if w != "match" && w != "case" {
            return false;
        }
        let after = &rest[indent + w.len()..];
        let next = after.trim_start_matches([' ', '\t']);
        if next.starts_with([':', ',', ';', '=', '^', '&', '|', '@', '~', ')', ']', '}'])
            || HARD_KEYWORDS.contains(&word(next))
        {
            return false;
        }
        self.push(token::TEXT, indent);
        self.soft_chain(w.len());
        true
    }

    /// A soft keyword (`match`, `case`, `_`) of length `len`, and the `_`
    /// that may come after it, on its line (see the module documentation).
    fn soft_chain(&mut self, mut len: usize) {
        loop {
            let after = &self.s.rest()[len..];
            let ws = run(after, is_space);
            let mid = &after[ws..];
            let underscore = (ws > 0)
                .then(|| mid.find(['_', '\n']))
                .flatten()
                .filter(|&i| mid[i..].starts_with('_'))
                .filter(|&i| !mid[i + 1..].starts_with(is_word));
            self.push(token::KEYWORD, len);
            let Some(i) = underscore else { return };
            self.push(token::WHITESPACE, ws);
            let start = self.s.pos;
            lex(&self.s.src[start..start + i], &mut *self.s.out);
            self.s.pos += i;
            len = 1;
        }
    }

    /// An expression in an f-string.
    fn expr(&mut self, q: Quote, depth: usize) {
        let rest = self.s.rest();
        if depth == 0 {
            // The end: `=` (with whitespace), a conversion, then `:` or `}`.
            let mut i = rest.strip_prefix('=').map_or(0, |r| 1 + run(r, is_space));
            let b = rest.as_bytes();
            if b.get(i) == Some(&b'!') && matches!(b.get(i + 1), Some(b's' | b'r' | b'a' | b'f')) {
                i += 2;
            }
            match b.get(i) {
                Some(b':') => {
                    self.push(token::STRING_INTERPOL, i + 1);
                    self.stack.push(State::Spec(q));
                    return;
                }
                Some(b'}') => {
                    self.push(token::STRING_INTERPOL, i + 1);
                    self.stack.pop();
                    return;
                }
                _ => {}
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        let depth = match c {
            c if is_space(c) => {
                self.push(token::WHITESPACE, run(rest, is_space));
                return;
            }
            '#' | '\\' => {
                self.push(token::ERROR, 1);
                return;
            }
            '(' | '[' | '{' => depth + 1,
            ')' | ']' | '}' => depth.saturating_sub(1),
            _ => {
                self.code(true);
                return;
            }
        };
        self.push(token::PUNCTUATION, 1);
        if let Some(State::Expr(_, d)) = self.stack.last_mut() {
            *d = depth;
        }
    }

    /// One token of code (or a few that go together), in an f-string
    /// expression if `expr`.
    fn code(&mut self, expr: bool) {
        let rest = self.s.rest();
        let Some(c) = rest.chars().next() else { return };
        match c {
            '\n' => self.push(token::WHITESPACE, 1),
            c if is_space(c) => self.push(token::TEXT, run(rest, |c| c != '\n' && is_space(c))),
            '\\' => self.push(token::TEXT, if rest[1..].starts_with('\n') { 2 } else { 1 }),
            '#' => {
                let n = rest.find('\n').unwrap_or(rest.len());
                self.push(token::COMMENT_SINGLE, n);
            }
            '\'' | '"' => self.open_string(0),
            '0'..='9' | '.' if number(rest).is_some() => {
                let (n, kind) = number(rest).unwrap_or((1, token::ERROR));
                self.push(kind, n);
            }
            '@' => match ident(&rest[1..]) {
                0 => self.push(token::OPERATOR, 1),
                n => self.push(token::NAME_DECORATOR, n + 1),
            },
            c if is_id_start(c) => self.name(expr),
            _ => {
                let two = rest.get(..2).unwrap_or("");
                if ["!=", "==", "<<", ">>", ":="].contains(&two) {
                    self.push(token::OPERATOR, 2);
                } else if "-~+/*%=<>&^|.".contains(c) {
                    self.push(token::OPERATOR, 1);
                } else if "[]{}:(),;".contains(c) {
                    self.push(token::PUNCTUATION, 1);
                } else {
                    self.push(token::ERROR, c.len_utf8());
                }
            }
        }
    }

    /// A word: a string prefix, a keyword, a builtin or a name.
    fn name(&mut self, expr: bool) {
        let rest = self.s.rest();
        let w = word(rest);
        let after = &rest[w.len()..];
        let lower = w.to_ascii_lowercase();
        if after.starts_with(['\'', '"'])
            && ["r", "u", "b", "f", "rb", "br", "fr", "rf"].contains(&lower.as_str())
        {
            self.open_string(w.len());
            return;
        }
        // `yield from`, and in f-string expressions `async for`, with one
        // space: one keyword.
        let pair = match w {
            "yield" => " from",
            "async" if expr => " for",
            _ => "",
        };
        if !pair.is_empty() && after.starts_with(pair) && !after[pair.len()..].starts_with(is_word)
        {
            self.push(token::KEYWORD, w.len() + pair.len());
            return;
        }
        // Whitespace, with line continuations (a backslash before any).
        let ws = {
            let mut i = 0;
            while let Some(c) = after[i..].chars().next() {
                let n = match c {
                    '\\' => match after[i + 1..].chars().next() {
                        Some(d) if is_space(d) => 1 + d.len_utf8(),
                        _ => break,
                    },
                    c if is_space(c) => c.len_utf8(),
                    _ => break,
                };
                i += n;
            }
            i
        };
        if !expr && ws > 0 && matches!(w, "def" | "class" | "import" | "from") {
            let kind = match w {
                "import" | "from" => token::KEYWORD_NAMESPACE,
                _ => token::KEYWORD,
            };
            self.push(kind, w.len());
            self.push(token::WHITESPACE, ws);
            match w {
                "def" => self.function_name(),
                "class" => self.class_name(),
                "import" => self.import(),
                _ => self.from(),
            }
            return;
        }
        let after_dot = self.s.prev() == Some('.');
        let kind = if KEYWORDS.contains(&w) && (!expr || EXPR_KEYWORDS.contains(&w)) {
            token::KEYWORD
        } else if CONSTANTS.contains(&w) {
            token::KEYWORD_CONSTANT
        } else if WORD_OPERATORS.contains(&w) {
            token::OPERATOR_WORD
        } else if !after_dot && BUILTINS.contains(&w) {
            token::NAME_BUILTIN
        } else if !after_dot && PSEUDO_BUILTINS.contains(&w) {
            token::NAME_BUILTIN_PSEUDO
        } else if !after_dot && EXCEPTIONS.contains(&w) {
            token::NAME_EXCEPTION
        } else if MAGIC_FUNCTIONS.contains(&w) {
            token::NAME_FUNCTION_MAGIC
        } else if MAGIC_VARIABLES.contains(&w) {
            token::NAME_VARIABLE_MAGIC
        } else {
            self.push(token::NAME, ident(rest));
            return;
        };
        self.push(kind, w.len());
    }

    /// The name after `def`.
    fn function_name(&mut self) {
        let n = ident(self.s.rest());
        let name = &self.s.rest()[..n];
        let kind = if MAGIC_FUNCTIONS.contains(&name) {
            token::NAME_FUNCTION_MAGIC
        } else {
            token::NAME_FUNCTION
        };
        self.push(kind, n);
    }

    /// The name after `class`, after errors.
    fn class_name(&mut self) {
        while let Some(c) = self.s.peek() {
            match ident(self.s.rest()) {
                0 if c == '\n' => return,
                0 => self.push(token::ERROR, c.len_utf8()),
                n => return self.push(token::NAME_CLASS, n),
            }
        }
    }

    /// What follows `import`: dotted names, `as` and commas.
    fn import(&mut self) {
        loop {
            let rest = self.s.rest();
            let ws = run(rest, is_space);
            let after = &rest[ws..];
            if ws > 0 && after.starts_with("as") {
                let ws2 = run(&after[2..], is_space);
                if ws2 > 0 {
                    self.push(token::WHITESPACE, ws);
                    self.push(token::KEYWORD, 2);
                    self.push(token::WHITESPACE, ws2);
                    continue;
                }
            }
            if after.starts_with(',') {
                self.push(token::WHITESPACE, ws);
                self.push(token::OPERATOR, 1);
                let ws2 = run(self.s.rest(), is_space);
                self.push(token::WHITESPACE, ws2);
                continue;
            }
            if !self.namespace() {
                return;
            }
        }
    }

    /// What follows `from`: a dotted name, then `import`.
    fn from(&mut self) {
        loop {
            let rest = self.s.rest();
            let ws = run(rest, is_space);
            let after = &rest[ws..];
            if ws > 0 && word(after) == "import" {
                self.push(token::WHITESPACE, ws);
                self.push(token::KEYWORD_NAMESPACE, 6);
                return;
            }
            if ws == 0 && word(after) == "None" {
                // `raise E from None`.
                self.push(token::KEYWORD_CONSTANT, 4);
                return;
            }
            if !self.namespace() {
                return;
            }
        }
    }

    /// A part of a dotted module name.
    fn namespace(&mut self) -> bool {
        let n = match ident(self.s.rest()) {
            0 if self.s.starts_with(".") => 1,
            n => n,
        };
        self.push(token::NAME_NAMESPACE, n);
        n > 0
    }

    /// A string, after a prefix of `affix` bytes.
    fn open_string(&mut self, affix: usize) {
        let rest = self.s.rest();
        let prefix = rest[..affix].to_ascii_lowercase();
        let q = rest[affix..].chars().next().unwrap_or('"');
        let triple = rest[affix..].starts_with(if q == '"' { "\"\"\"" } else { "'''" });
        let quote = Quote {
            q,
            triple,
            raw: prefix.contains('r'),
            bytes: prefix.contains('b'),
            fmt: prefix.contains('f'),
            kind: if q == '"' {
                token::STRING_DOUBLE
            } else {
                token::STRING_SINGLE
            },
        };
        self.push(token::STRING_AFFIX, affix);
        self.push(quote.kind, if triple { 3 } else { 1 });
        self.stack.push(State::Str(quote));
    }

    /// The end of the string of kind `q` at the start of `rest`, or a
    /// newline that ends it (of a string on one line): the length of the
    /// closing quote (0 for a newline, which stays).
    fn closing(rest: &str, q: Quote) -> Option<usize> {
        if q.triple {
            let three = if q.q == '"' { "\"\"\"" } else { "'''" };
            rest.starts_with(three).then_some(3)
        } else if rest.starts_with(q.q) {
            Some(1)
        } else {
            rest.starts_with('\n').then_some(0)
        }
    }

    /// Ends the string of kind `q` with its closing quote of `n` bytes,
    /// or, if `n` is 0, at a newline: that one goes back to plain code,
    /// out of any f-string the string is in.
    fn close(&mut self, q: Quote, n: usize) {
        if n == 0 {
            self.stack.clear();
        } else {
            self.push(q.kind, n);
            self.pop_string();
        }
    }

    /// Pops the states up to the string they are in, included.
    fn pop_string(&mut self) {
        while let Some(st) = self.stack.pop() {
            if matches!(st, State::Str(_)) {
                return;
            }
        }
    }

    /// A backslash in a string: an escape or not.
    fn backslash(&mut self, q: Quote) {
        match escape(self.s.rest(), q) {
            Some(n) => self.push(token::STRING_ESCAPE, n),
            None => self.push(q.kind, 1),
        }
    }

    /// A run of plain text in a string, up to any of `stop`.
    fn text(&mut self, q: Quote, stop: &[char]) {
        let rest = self.s.rest();
        let n = rest.find(stop).unwrap_or(rest.len());
        // A character of `stop` that is not special here stands alone.
        let n = if n == 0 {
            rest.chars().next().map_or(0, char::len_utf8)
        } else {
            n
        };
        self.push(q.kind, n);
    }

    /// In a string.
    fn string(&mut self, q: Quote) {
        let rest = self.s.rest();
        if let Some(n) = Self::closing(rest, q) {
            self.close(q, n);
            return;
        }
        let c = rest.chars().next().unwrap_or(' ');
        if c == '\\' {
            return self.backslash(q);
        }
        if q.fmt {
            match c {
                '{' | '}' if rest[1..].starts_with(c) => self.push(token::STRING_ESCAPE, 2),
                '{' => {
                    self.push(token::STRING_INTERPOL, 1);
                    self.stack.push(State::Expr(q, 0));
                }
                '}' => self.push(token::STRING_INTERPOL, 1),
                _ => self.text(q, &['\\', '\'', '"', '{', '}', '\n']),
            }
            return;
        }
        match c {
            '%' => match percent_spec(rest) {
                Some(n) => self.push(token::STRING_INTERPOL, n),
                None => self.push(q.kind, 1),
            },
            '{' if rest[1..].starts_with('{') => self.push(q.kind, 2),
            '{' => match format_field(rest) {
                Some(n) => self.push(token::STRING_INTERPOL, n),
                None => self.push(q.kind, 1),
            },
            _ => self.text(q, &['\\', '\'', '"', '%', '{', '\n']),
        }
    }

    /// In the format spec of an f-string.
    fn spec(&mut self, q: Quote) {
        let rest = self.s.rest();
        if let Some(n) = Self::closing(rest, q) {
            self.close(q, n);
            return;
        }
        let c = rest.chars().next().unwrap_or(' ');
        match c {
            '\\' => self.backslash(q),
            '{' | '}' if rest[1..].starts_with(c) => self.push(token::STRING_ESCAPE, 2),
            '{' => {
                self.push(token::STRING_INTERPOL, 1);
                self.stack.push(State::Expr(q, 0));
            }
            '}' => {
                self.push(token::STRING_INTERPOL, 1);
                // The spec and its expression.
                self.stack.pop();
                self.stack.pop();
            }
            _ => self.text(q, &['\\', '\'', '"', '{', '}', '\n']),
        }
    }
}
