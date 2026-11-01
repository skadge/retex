//! Pygments' `c`, `cpp` and `cuda` lexers, as observed (`tools/minted/tok.py`).
//!
//! The lexers work the same way; C++ has more keywords and a few more
//! rules, CUDA (C otherwise) more names ([`Lang`]). The lexer is a stack
//! of states:
//!
//! * **root**, at the top level of the code. A *function definition*
//!   (`int *f(int a) const {`) or *declaration* (`int f(int a);`) found
//!   here makes the function's name `Name.Function`. Its shape, as
//!   observed: a type (one name, `::` allowed), then `*`, `&` or blanks
//!   (and after them, comments), the name, blanks and comments, the
//!   arguments in parentheses (no `;`, quote or `)` inside: the first `)`
//!   ends them), blanks and comments, then any text without `;`, `{`,
//!   `/` or quotes up to `{` (a definition) or `;` (a declaration). The
//!   parts are lexed again, each on its own, as code of their own (so a
//!   part starts a line). The keywords (`static`, `const`, `return`,
//!   `__declspec`, ...) and `struct s` leave the lexer in root, before the
//!   function rule is tried; so do the basic types (`int`, `unsigned`,
//!   ...), after it, which is how `unsigned long f(void)` is a function.
//!   Anything else starts a *statement*.
//! * **statement**, up to `;` or `{` (back to the state below: `struct s {`
//!   is root inside its braces, `x = {1};` is too until `;`).
//! * **function**, the body of a function definition, up to its `}`;
//!   braces nest. Nothing in it is a function definition.
//! * **case**, after `case` up to `:`: names are `Name.Constant`, `;`,
//!   `{` and `}` are errors.
//! * **macro**, a preprocessor line: `#` at the start of a line (after
//!   blanks and one-line comments), up to the end of the line, lines
//!   ending with `\` continued; `#include <file>` and `#include "file"`
//!   have a `Comment.PreprocFile`, the rest of their line is a
//!   `Comment.Single`. `#if 0` up to its `#else`, `#elif` or `#endif`
//!   (nested `#if` counted) is a comment. (In those one-line comments,
//!   any `*/` of the line may be the end, which makes `/* a */ x */ #y` a
//!   directive: see [`directive`].)
//! * **string**, a `"` string; a newline in it ends it, as an error
//!   would: the whole stack is back to root.
//! * C++ only: **namespace** after `namespace` up to `{` or `;`, where
//!   every name (keywords too) is `Name.Namespace`; after `enum`, the next
//!   name is `Name.Class` (`class` and `struct` between are keywords).
//!
//! A character no rule takes is an `Error` token, except a newline: that
//! one is `Text.Whitespace` and the stack is back to root.
//!
//! Whatever the state, a name followed by `:` (not `::`) at the start of
//! a line is a label (`Name.Label`, the colon `Punctuation`), except
//! `default`, `public`, `private` and `protected`; `struct` and `union`
//! (C++: `class`, `typename`, `concept` too) before a name make it
//! `Name.Class`. Names of standard and platform types (`size_t`,
//! `uint8_t`, `FILE`, ...) are `Keyword.Type`, as whole names only.
//!
//! Numbers: hexadecimal floats (`0x1.8p3`), decimal floats (`1.5`, `1e5`,
//! `.5f`, also `1f` and `1l`), hexadecimal, binary, octal and decimal
//! integers with `u`/`l` suffixes, `'` separating digits; all but the
//! hexadecimal floats and `1f` may start with `-` (`a-1` is a name and a
//! number). Python's `\d` (Unicode decimal digits) is approximated by
//! ASCII digits here.

use crate::Token;
use crate::scan::Scanner;
use crate::token::{self, Tok};

/// The `c` lexer.
pub fn lex_c<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    Lexer::new(code, out, &C).run();
}

/// The `cpp` lexer.
pub fn lex_cpp<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    Lexer::new(code, out, &CPP).run();
}

/// The `cuda` lexer: C's, with CUDA's names.
pub fn lex_cuda<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    Lexer::new(code, out, &CUDA).run();
}

/// What differs between the C and C++ lexers.
struct Lang {
    cpp: bool,
    /// `Keyword` (sorted).
    keywords: &'static [&'static str],
    /// The types (`Keyword.Type`, sorted); a keyword or a type leaves root
    /// in root, a type after the function rule is tried.
    types: &'static [&'static str],
    /// The words before a name that make it `Name.Class`.
    class_words: &'static [&'static str],
    /// More names of another type, as [`NAME_TYPES`] (sorted).
    names: &'static [(&'static str, Tok)],
}

/// `Keyword.Reserved` (sorted); `__int8` to `__int64` and `__wchar_t` are
/// types for root.
#[rustfmt::skip]
const RESERVED: &[&str] = &[
    "__asm", "__assume", "__based", "__cdecl", "__declspec", "__except", "__fastcall",
    "__finally", "__forceinline", "__identifier", "__inline", "__int16", "__int32", "__int64",
    "__int8", "__leave", "__m128", "__m128d", "__m128i", "__m64", "__noop", "__raise",
    "__stdcall", "__try", "__unaligned", "__w64", "__wchar_t", "_inline", "inline", "naked",
    "restrict", "thread"
];

/// The reserved words that are types for root.
const RESERVED_TYPES: &[&str] = &["__int16", "__int32", "__int64", "__int8", "__wchar_t"];

/// `Name.Builtin`.
const BUILTINS: &[&str] = &["NULL", "false", "true"];

/// The labels that are not (`default:` is a keyword and an operator).
const NOT_LABELS: &[&str] = &["default", "private", "protected", "public"];

/// The names that are `Keyword.Type` (sorted): Pygments' options
/// `stdlibhighlighting`, `c99highlighting` and `platformhighlighting`
/// (all on by default) make these names types, the whole name only
/// (`size_t$` is a name, `int$` a keyword and a name).
#[rustfmt::skip]
const NAME_TYPES: &[&str] = &[
    "DIR", "FILE", "atomic_bool", "atomic_char", "atomic_char16_t", "atomic_char32_t",
    "atomic_int", "atomic_int_fast16_t", "atomic_int_fast32_t", "atomic_int_fast64_t",
    "atomic_int_fast8_t", "atomic_int_least16_t", "atomic_int_least32_t",
    "atomic_int_least64_t", "atomic_int_least8_t", "atomic_intmax_t", "atomic_intptr_t",
    "atomic_llong", "atomic_long", "atomic_ptrdiff_t", "atomic_schar", "atomic_short",
    "atomic_size_t", "atomic_uchar", "atomic_uint", "atomic_uint_fast16_t",
    "atomic_uint_fast32_t", "atomic_uint_fast64_t", "atomic_uint_fast8_t",
    "atomic_uint_least16_t", "atomic_uint_least32_t", "atomic_uint_least64_t",
    "atomic_uint_least8_t", "atomic_uintmax_t", "atomic_uintptr_t", "atomic_ullong",
    "atomic_ulong", "atomic_ushort", "atomic_wchar_t", "clock_t", "clockid_t", "cpu_set_t",
    "cpumask_t", "dev_t", "div_t", "fpos_t", "gid_t", "id_t", "ino_t", "int16_t", "int32_t",
    "int64_t", "int8_t", "int_fast16_t", "int_fast32_t", "int_fast64_t", "int_fast8_t",
    "int_least16_t", "int_least32_t", "int_least64_t", "int_least8_t", "intmax_t", "intptr_t",
    "jmp_buf", "key_t", "ldiv_t", "mbstate_t", "mode_t", "nfds_t", "off_t", "pid_t",
    "ptrdiff_t", "rlim_t", "sig_atomic_t", "sig_t", "sighandler_t", "siginfo_t", "sigset_t",
    "sigval_t", "size_t", "socklen_t", "ssize_t", "time_t", "timer_t", "uid_t", "uint16_t",
    "uint32_t", "uint64_t", "uint8_t", "uint_fast16_t", "uint_fast32_t", "uint_fast64_t",
    "uint_fast8_t", "uint_least16_t", "uint_least32_t", "uint_least64_t", "uint_least8_t",
    "uintmax_t", "uintptr_t", "va_list", "wchar_t", "wctrans_t", "wctype_t", "wint_t"
];

#[rustfmt::skip]
const C: Lang = Lang {
    cpp: false,
    keywords: &[
        "_Alignas", "_Alignof", "_Generic", "_Imaginary", "_Noreturn", "_Pragma",
        "_Static_assert", "_Thread_local", "alignas", "alignof", "asm", "auto", "break", "case",
        "complex", "const", "continue", "default", "do", "else", "enum", "extern", "for",
        "goto", "if", "imaginary", "noreturn", "register", "restricted", "return", "sizeof",
        "static", "static_assert", "struct", "switch", "thread_local", "typedef", "union",
        "volatile", "while"
    ],
    // C has no char8_t, char16_t and char32_t types: they are names.
    types: &[
        "_Atomic", "_BitInt", "_Bool", "_Complex", "__int128", "bool", "char", "double",
        "float", "int", "long", "short", "signed", "unsigned", "void"
    ],
    class_words: &["struct", "union"],
    names: &[],
};

/// CUDA's names: qualifiers, vector types, built-in variables and
/// synchronization functions (sorted).
#[rustfmt::skip]
const CUDA_NAMES: &[(&str, Tok)] = {
    use token::{KEYWORD_RESERVED as R, KEYWORD_TYPE as T, NAME_BUILTIN as B, NAME_FUNCTION as F};
    &[
        ("__constant__", T), ("__device__", T), ("__forceinline__", R), ("__global__", R),
        ("__host__", R), ("__noinline__", R), ("__restrict__", T), ("__shared__", T),
        ("__syncthreads", F), ("__syncthreads_and", F), ("__syncthreads_count", F),
        ("__syncthreads_or", F), ("__threadfence", F), ("__threadfence_block", F),
        ("__threadfence_system", F), ("blockDim", B), ("blockIdx", B), ("char1", T),
        ("char2", T), ("char3", T), ("char4", T), ("dim3", T), ("double1", T), ("double2", T),
        ("float1", T), ("float2", T), ("float3", T), ("float4", T), ("gridDim", B), ("int1", T),
        ("int2", T), ("int3", T), ("int4", T), ("long1", T), ("long2", T), ("long3", T),
        ("long4", T), ("longlong1", T), ("longlong2", T), ("short1", T), ("short2", T),
        ("short3", T), ("short4", T), ("threadIdx", B), ("uchar1", T), ("uchar2", T),
        ("uchar3", T), ("uchar4", T), ("uint1", T), ("uint2", T), ("uint3", T), ("uint4", T),
        ("ulong1", T), ("ulong2", T), ("ulong3", T), ("ulong4", T), ("ulonglong1", T),
        ("ulonglong2", T), ("ushort1", T), ("ushort2", T), ("ushort3", T), ("ushort4", T),
        ("warpSize", B),
    ]
};

const CUDA: Lang = Lang {
    names: CUDA_NAMES,
    ..C
};

#[rustfmt::skip]
const CPP: Lang = Lang {
    cpp: true,
    keywords: &[
        "_Pragma", "__restrict", "alignas", "alignof", "and", "and_eq", "asm", "auto", "bitand",
        "bitor", "break", "case", "catch", "class", "co_await", "co_return", "co_yield",
        "compl", "concept", "const", "const_cast", "consteval", "constexpr", "constinit",
        "continue", "decltype", "default", "delete", "do", "dynamic_cast", "else", "enum",
        "explicit", "export", "extern", "final", "for", "friend", "goto", "if", "import",
        "module", "mutable", "namespace", "new", "noexcept", "not", "not_eq", "nullptr",
        "operator", "or", "or_eq", "override", "private", "protected", "public", "register",
        "reinterpret_cast", "requires", "restricted", "return", "sizeof", "static",
        "static_assert", "static_cast", "struct", "switch", "template", "this", "thread_local",
        "throw", "throws", "try", "typedef", "typeid", "typename", "union", "using", "virtual",
        "volatile", "while", "xor", "xor_eq"
    ],
    types: &[
        "_BitInt", "__int128", "bool", "char", "char16_t", "char32_t", "char8_t", "double",
        "float", "int", "long", "short", "signed", "unsigned", "void"
    ],
    class_words: &["class", "concept", "struct", "typename", "union"],
    names: &[],
};

impl Lang {
    /// The type of keyword `w`, if it is one.
    fn keyword(&self, w: &str) -> Option<Tok> {
        if self.keywords.binary_search(&w).is_ok() {
            Some(token::KEYWORD)
        } else if RESERVED.binary_search(&w).is_ok() {
            Some(token::KEYWORD_RESERVED)
        } else if self.types.contains(&w) {
            Some(token::KEYWORD_TYPE)
        } else if BUILTINS.contains(&w) {
            Some(token::NAME_BUILTIN)
        } else {
            None
        }
    }

    /// Whether `w` is a type for root (the function rule comes first).
    fn root_type(&self, w: &str) -> bool {
        self.types.contains(&w) || RESERVED_TYPES.contains(&w)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Root,
    Statement,
    Function,
    Case,
    Namespace,
    EnumName,
    Macro,
    If0,
    Str,
}

struct Lexer<'a, 'o> {
    s: Scanner<'a, 'o>,
    lang: &'static Lang,
    stack: Vec<State>,
    /// The ends of the arguments and of the text after them (`[;"')]` and
    /// `[;{/"']`) for the function rule.
    next: [Next; 2],
}

/// Python's `\s`.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Python's `\w` (approximately: Rust's alphanumeric characters).
fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

fn char_at(src: &str, i: usize) -> Option<char> {
    src.get(i..).and_then(|s| s.chars().next())
}

/// The length of a universal character name (`\u00e9`, `\U0001F600`) at `i`.
fn ucn(src: &str, i: usize) -> Option<usize> {
    let b = src.as_bytes();
    let n = match b.get(i..i + 2)? {
        b"\\u" => 4,
        b"\\U" => 8,
        _ => return None,
    };
    let hex = b.get(i + 2..i + 2 + n)?;
    hex.iter().all(u8::is_ascii_hexdigit).then_some(n + 2)
}

/// The end of the identifier at `i`: a letter, `_`, `$` or universal
/// character name, then those and digits.
fn ident(src: &str, i: usize) -> Option<usize> {
    let mut j = i;
    loop {
        if let Some(n) = ucn(src, j) {
            j += n;
        } else {
            match char_at(src, j) {
                Some(c) if c == '$' || (is_word(c) && (j > i || !is_digit(c))) => j += c.len_utf8(),
                _ => break,
            }
        }
    }
    (j > i).then_some(j)
}

/// The end of the name of the function rule at `i`: identifier characters
/// and `::`, not starting with a digit.
fn ident_ns(src: &str, i: usize) -> Option<usize> {
    let mut j = i;
    loop {
        if src[j..].starts_with("::") {
            j += 2;
        } else if let Some(n) = ucn(src, j) {
            j += n;
        } else {
            match char_at(src, j) {
                Some(c) if c == '$' || (is_word(c) && (j > i || !is_digit(c))) => j += c.len_utf8(),
                _ => break,
            }
        }
    }
    (j > i).then_some(j)
}

/// The end of the run of word characters at `i` (a keyword candidate).
fn word(src: &str, i: usize) -> usize {
    src[i..]
        .char_indices()
        .find(|&(_, c)| !is_word(c))
        .map_or(src.len(), |(k, _)| i + k)
}

/// The end of the `/* */` comment at `i` (`/` and `*` may be separated by
/// a line continuation), if it is terminated.
fn block_comment(src: &str, i: usize) -> Option<usize> {
    let b = src.as_bytes();
    let mut j = i + 1;
    if b.get(i) != Some(&b'/') {
        return None;
    }
    if b.get(j..j + 2) == Some(b"\\\n") {
        j += 2;
    }
    if b.get(j) != Some(&b'*') {
        return None;
    }
    j += 1;
    while j < b.len() {
        if b[j] == b'*' {
            let mut k = j + 1;
            if b.get(k..k + 2) == Some(b"\\\n") {
                k += 2;
            }
            if b.get(k) == Some(&b'/') {
                return Some(k + 1);
            }
        }
        j += 1;
    }
    None
}

/// Whether a `/* */` comment starts at `i`, terminated or not.
fn block_comment_start(src: &str, i: usize) -> bool {
    let b = src.as_bytes();
    b.get(i) == Some(&b'/')
        && (b.get(i + 1) == Some(&b'*') || b.get(i + 1..i + 4) == Some(b"\\\n*"))
}

/// The end of the `//` comment at `i`: up to a newline that does not
/// follow a backslash; at the end of the code without one, up to the last
/// newline (after a backslash) if there is one.
fn line_comment(src: &str, i: usize) -> Option<usize> {
    let b = src.as_bytes();
    if b.get(i..i + 2) != Some(b"//") {
        return None;
    }
    let mut last = None;
    for j in i + 2..b.len() {
        if b[j] == b'\n' {
            if b[j - 1] != b'\\' {
                return Some(j + 1);
            }
            last = Some(j + 1);
        }
    }
    last
}

/// The end of the blanks and comments at `i`, as the function rule takes
/// them (`//` up to the end of the line, `/* */` terminated).
fn blanks_comments(src: &str, mut i: usize) -> usize {
    loop {
        if let Some(c) = char_at(src, i).filter(|&c| is_space(c)) {
            i += c.len_utf8();
        } else if let Some(j) = block_comment(src, i) {
            i = j;
        } else if src[i..].starts_with("//") {
            match src[i..].find('\n') {
                Some(k) => i += k + 1,
                None => return i,
            }
        } else {
            return i;
        }
    }
}

/// The end of the blanks at `i`.
fn blanks(src: &str, i: usize) -> usize {
    src[i..]
        .char_indices()
        .find(|&(_, c)| !is_space(c))
        .map_or(src.len(), |(k, _)| i + k)
}

/// The end of the first line from `i` (after its newline), if it has one.
fn line_end(src: &str, i: usize) -> Option<usize> {
    src[i..].find('\n').map(|k| i + k + 1)
}

/// `D` of the number rules: digits, single `'` between them.
fn digits(b: &[u8], mut i: usize, ok: fn(u8) -> bool) -> Option<usize> {
    let start = i;
    loop {
        let run = b[i..].iter().take_while(|&&c| ok(c)).count();
        if run == 0 {
            return (i > start).then_some(i);
        }
        i += run;
        if b.get(i) == Some(&b'\'') && b.get(i + 1).is_some_and(|&c| ok(c)) {
            i += 1;
        } else {
            return Some(i);
        }
    }
}

fn dec(c: u8) -> bool {
    c.is_ascii_digit()
}

fn hex(c: u8) -> bool {
    c.is_ascii_hexdigit()
}

/// The integer suffixes: `u`, `ul`, `ull`, `l`, `ll`, `lu`, `llu`, any case.
fn int_suffix(b: &[u8], i: usize) -> usize {
    let l = |j: usize| matches!(b.get(j), Some(b'l' | b'L'));
    let u = |j: usize| matches!(b.get(j), Some(b'u' | b'U'));
    if u(i) {
        let mut j = i + 1;
        while j < i + 3 && l(j) {
            j += 1;
        }
        j
    } else if l(i) {
        let j = if l(i + 1) { i + 2 } else { i + 1 };
        if u(j) { j + 1 } else { j }
    } else {
        i
    }
}

/// The number at `i`: its type and end.
fn number(src: &str, i: usize) -> Option<(Tok, usize)> {
    let b = src.as_bytes();
    let fl = |j: usize| matches!(b.get(j), Some(b'f' | b'F' | b'l' | b'L'));
    // Hexadecimal float (no `-`).
    if b.get(i) == Some(&b'0') && matches!(b.get(i + 1), Some(b'x' | b'X')) {
        let m = i + 2;
        let mant = match digits(b, m, hex) {
            Some(j) if b.get(j) == Some(&b'.') => digits(b, j + 1, hex),
            Some(j) => Some(j),
            None if b.get(m) == Some(&b'.') => digits(b, m + 1, hex),
            None => None,
        };
        if let Some(j) = mant
            && matches!(b.get(j), Some(b'p' | b'P'))
        {
            let k = j + 1 + usize::from(matches!(b.get(j + 1), Some(b'+' | b'-')));
            if let Some(e) = digits(b, k, hex) {
                let e = if matches!(b.get(e), Some(b'l' | b'L')) {
                    e + 1
                } else {
                    e
                };
                return Some((token::NUMBER_FLOAT, e));
            }
        }
    }
    let s = if b.get(i) == Some(&b'-') { i + 1 } else { i };
    // Decimal float with an exponent: `1e5`, `1.5e-3f`, `.5e5`.
    let int = digits(b, s, dec);
    let frac = match int {
        Some(j) if b.get(j) == Some(&b'.') => digits(b, j + 1, dec),
        Some(j) => Some(j),
        None if b.get(s) == Some(&b'.') => digits(b, s + 1, dec),
        None => None,
    };
    if let Some(j) = frac
        && matches!(b.get(j), Some(b'e' | b'E'))
    {
        let k = j + 1 + usize::from(matches!(b.get(j + 1), Some(b'+' | b'-')));
        if let Some(e) = digits(b, k, dec) {
            return Some((token::NUMBER_FLOAT, if fl(e) { e + 1 } else { e }));
        }
    }
    // Decimal float without: `1.`, `1.5`, `.5`.
    let point = match int {
        Some(j) if b.get(j) == Some(&b'.') => Some(digits(b, j + 1, dec).unwrap_or(j + 1)),
        None if b.get(s) == Some(&b'.') => digits(b, s + 1, dec),
        _ => None,
    };
    if let Some(e) = point {
        return Some((token::NUMBER_FLOAT, if fl(e) { e + 1 } else { e }));
    }
    // `1f`, `1l` (no `-`).
    if s == i
        && let Some(j) = int
        && fl(j)
    {
        return Some((token::NUMBER_FLOAT, j + 1));
    }
    if b.get(s) == Some(&b'0') {
        if matches!(b.get(s + 1), Some(b'x' | b'X'))
            && let Some(j) = digits(b, s + 2, hex)
        {
            return Some((token::NUMBER_HEX, int_suffix(b, j)));
        }
        if matches!(b.get(s + 1), Some(b'b' | b'B'))
            && let Some(j) = digits(b, s + 2, |c| matches!(c, b'0' | b'1'))
        {
            return Some((token::NUMBER_BIN, int_suffix(b, j)));
        }
        // Octal: `0` then octal digits, each run after an optional `'`.
        let mut j = s + 1;
        loop {
            let k = j + usize::from(b.get(j) == Some(&b'\''));
            let run = b[k.min(b.len())..]
                .iter()
                .take_while(|c| (b'0'..=b'7').contains(c))
                .count();
            if run == 0 {
                break;
            }
            j = k + run;
        }
        if j > s + 1 {
            return Some((token::NUMBER_OCT, int_suffix(b, j)));
        }
    }
    int.map(|j| (token::NUMBER_INTEGER, int_suffix(b, j)))
}

/// The end of the escape sequence of a string at `i` (after its `\`).
fn string_escape(b: &[u8], i: usize) -> Option<usize> {
    let run = |from: usize, max: usize, ok: fn(u8) -> bool| {
        b[from.min(b.len())..]
            .iter()
            .take(max)
            .take_while(|&&c| ok(c))
            .count()
    };
    match *b.get(i)? {
        b'\\' | b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v' | b'"' | b'\'' => Some(i + 1),
        b'x' => {
            let n = run(i + 1, 4, hex);
            (n >= 2).then_some(i + 1 + n)
        }
        b'u' => (run(i + 1, 4, hex) == 4).then_some(i + 5),
        b'U' => (run(i + 1, 8, hex) == 8).then_some(i + 9),
        b'0'..=b'7' => Some(i + run(i, 3, |c| (b'0'..=b'7').contains(&c))),
        _ => None,
    }
}

/// The end of the content of a character literal at `i` (after its `'`),
/// followed by the closing `'`.
fn char_content(src: &str, i: usize) -> Option<usize> {
    let b = src.as_bytes();
    let closes = |j: usize| b.get(j) == Some(&b'\'');
    if b.get(i) == Some(&b'\\') {
        // `\` and any character but a newline, then 1 to 3 octal digits,
        // then `x` and 1 or 2 hexadecimal digits, as the alternatives come.
        if let Some(c) = char_at(src, i + 1).filter(|&c| c != '\n')
            && closes(i + 1 + c.len_utf8())
        {
            return Some(i + 1 + c.len_utf8());
        }
        let oct = b[i + 1..]
            .iter()
            .take(3)
            .take_while(|c| (b'0'..=b'7').contains(c))
            .count();
        if let Some(n) = (1..=oct).rev().find(|&n| closes(i + 1 + n)) {
            return Some(i + 1 + n);
        }
        if b.get(i + 1) == Some(&b'x') {
            let h = b[i + 2..]
                .iter()
                .take(2)
                .take_while(|c| c.is_ascii_hexdigit())
                .count();
            if let Some(n) = (1..=h).rev().find(|&n| closes(i + 2 + n)) {
                return Some(i + 2 + n);
            }
        }
        return None;
    }
    let c = char_at(src, i)?;
    (c != '\'' && c != '\n' && closes(i + c.len_utf8())).then_some(i + c.len_utf8())
}

/// The string and character prefixes.
fn prefix(src: &str, i: usize, quote: char) -> Option<usize> {
    let r = &src[i..];
    ["L", "u8", "u", "U", ""]
        .iter()
        .find(|p| r.starts_with(**p) && r[p.len()..].starts_with(quote))
        .map(|p| p.len())
}

/// A C++ raw string at `i`: the ends of its prefix, of its delimiter and
/// of its content, and its end.
fn raw_string(src: &str, i: usize) -> Option<[usize; 4]> {
    let r = &src[i..];
    let p = ["u8R\"", "uR\"", "UR\"", "LR\"", "R\""]
        .iter()
        .find(|p| r.starts_with(*p))?
        .len()
        - 1;
    // The delimiter: up to 16 characters, not `\`, parentheses or blanks.
    let d0 = i + p + 1;
    let (dlen, _) = src[d0..]
        .char_indices()
        .take(17)
        .find(|&(_, c)| matches!(c, '\\' | '(' | ')') || is_space(c))?;
    if src.as_bytes()[d0 + dlen] != b'(' {
        return None;
    }
    let delim = &src[d0..d0 + dlen];
    let c0 = d0 + dlen + 1;
    let mut from = c0;
    while let Some(k) = src[from..].find(')') {
        let close = from + k;
        let after = &src[close + 1..];
        if after.starts_with(delim) && after[delim.len()..].starts_with('"') {
            return Some([i + p, d0 + dlen, close, close + 1 + dlen + 1]);
        }
        from = close + 1;
    }
    None
}

/// What `target` takes (its end) after blanks and comments of one line
/// each, from `i`: its position and its end. As with Pygments' regular
/// expression (which backtracks), a comment may end at any `*/` of its
/// line: in `/* a */ b */ #x`, `a */ b` is in the comment. What the
/// regular expression finds first is the target after the first `*/`
/// that has one.
fn directive(
    src: &str,
    i: usize,
    target: impl Fn(usize) -> Option<usize>,
) -> Option<(usize, usize)> {
    let mut q = blanks(src, i);
    if let Some(end) = target(q) {
        return Some((q, end));
    }
    // `comment` is the first comment of a line, `from` where the next
    // `*/` of the line is looked for; every `*/` there may end a comment.
    let mut comment = q;
    while src[comment..].starts_with("/*") {
        let line = src[comment..].find('\n').map_or(src.len(), |k| comment + k);
        let mut from = comment + 2;
        let mut next = None;
        while let Some(k) = src[from..line].find("*/") {
            let e = from + k + 2;
            q = blanks(src, e);
            if let Some(end) = target(q) {
                return Some((q, end));
            }
            if src[e..q].contains('\n') {
                next = Some(q);
            }
            from += k + 1;
        }
        comment = next?;
    }
    None
}

/// The parts of a function definition or declaration (see the module
/// documentation): the ends of the type, of what is between it and the
/// name, of the name, of what is between it and `(`, of the arguments, of
/// the blanks and comments after them and of the text up to `{` or `;`;
/// and whether that is `{`.
struct Function {
    ends: [usize; 7],
    definition: bool,
}

/// The next byte of a set from a position, remembered: the function rule
/// looks for the end of the arguments and of what follows them from
/// positions that only grow, and finding it again each time would make
/// lexing quadratic (`a b(` over and over, with no `)`).
struct Next {
    set: &'static [u8],
    /// The last search: where from, what it found.
    from: usize,
    found: Option<usize>,
}

impl Next {
    const fn new(set: &'static [u8]) -> Next {
        Next {
            set,
            from: usize::MAX,
            found: None,
        }
    }

    fn find(&mut self, b: &[u8], i: usize) -> Option<usize> {
        if !(self.from <= i && self.found.is_none_or(|f| i <= f)) {
            self.from = i;
            self.found = b[i..]
                .iter()
                .position(|c| self.set.contains(c))
                .map(|k| i + k);
        }
        self.found
    }
}

fn function(src: &str, i: usize, next: &mut [Next; 2]) -> Option<Function> {
    let b = src.as_bytes();
    let ty = ident_ns(src, i)?;
    // `*`, `&` and blanks, then blanks and comments.
    let mut sep = ty;
    loop {
        match char_at(src, sep) {
            Some(c) if c == '*' || c == '&' || is_space(c) => sep += c.len_utf8(),
            _ => break,
        }
    }
    if sep == ty {
        return None;
    }
    let sep = blanks_comments(src, sep);
    let name = ident_ns(src, sep)?;
    let open = blanks_comments(src, name);
    if b.get(open) != Some(&b'(') {
        return None;
    }
    let close = next[0].find(b, open + 1)?;
    if b[close] != b')' {
        return None;
    }
    let args = close + 1;
    let comments = blanks_comments(src, args);
    let text = next[1].find(b, comments)?;
    let definition = match b[text] {
        b'{' => true,
        b';' => false,
        _ => return None,
    };
    Some(Function {
        ends: [ty, sep, name, open, args, comments, text],
        definition,
    })
}

impl<'a, 'o> Lexer<'a, 'o> {
    fn new(src: &'a str, out: &'o mut Vec<Token<'a>>, lang: &'static Lang) -> Lexer<'a, 'o> {
        Lexer {
            s: Scanner::new(src, out),
            lang,
            stack: vec![State::Root],
            next: [Next::new(b";\"')"), Next::new(b";{/\"'")],
        }
    }

    fn run(&mut self) {
        while !self.s.done() {
            let done = match *self.stack.last().unwrap_or(&State::Root) {
                State::Root => self.root(),
                State::Statement => self.statement(),
                State::Function => self.function_body(),
                State::Case => self.case(),
                State::Namespace => self.namespace(),
                State::EnumName => self.enum_name(),
                State::Macro => self.macro_line(),
                State::If0 => self.if0(),
                State::Str => self.string(),
            };
            if !done {
                self.recover();
            }
        }
    }

    /// No rule took the next character.
    fn recover(&mut self) {
        let Some(c) = self.s.peek() else { return };
        if c == '\n' {
            self.stack.clear();
            self.stack.push(State::Root);
            self.s.push(token::WHITESPACE, 1);
        } else {
            self.s.push(token::ERROR, c.len_utf8());
        }
    }

    fn src(&self) -> &'a str {
        self.s.src
    }

    fn line_start(&self) -> bool {
        self.s.pos == 0 || self.src().as_bytes()[self.s.pos - 1] == b'\n'
    }

    /// Lexes `src[start..end]` as code of its own.
    fn sublex(&mut self, start: usize, end: usize) {
        if start < end {
            let src = self.src();
            Lexer::new(&src[start..end], self.s.out, self.lang).run();
        }
    }

    /// Moves to `end`, lexing what is skipped as code of its own.
    fn sublex_to(&mut self, end: usize) {
        let start = self.s.pos;
        self.sublex(start, end);
        self.s.pos = end;
    }

    fn root(&mut self) -> bool {
        if self.label() || self.whitespace() {
            return true;
        }
        let src = self.src();
        let pos = self.s.pos;
        let w = &src[pos..word(src, pos)];
        // Keywords (not types, not `true`), staying in root.
        if !self.lang.root_type(w)
            && let Some(kind) = self.lang.keyword(w)
            && kind != token::NAME_BUILTIN
        {
            return self.keyword(w, kind);
        }
        if let Some(f) = function(src, pos, &mut self.next) {
            let [ty, sep, name, open, args, comments, text] = f.ends;
            self.sublex_to(ty);
            self.sublex_to(sep);
            self.s.push(token::NAME_FUNCTION, name - sep);
            self.sublex_to(open);
            self.sublex_to(args);
            self.sublex_to(comments);
            self.sublex_to(text);
            self.s.push(token::PUNCTUATION, 1);
            if f.definition {
                self.stack.push(State::Function);
            }
            return true;
        }
        // Types, staying in root.
        if self.lang.root_type(w) {
            let kind = self.lang.keyword(w).unwrap_or(token::KEYWORD_TYPE);
            self.s.push(kind, w.len());
            return true;
        }
        // Anything else starts a statement (which takes it).
        self.stack.push(State::Statement);
        true
    }

    fn statement(&mut self) -> bool {
        if self.core() {
            return true;
        }
        match self.s.peek() {
            Some('}') => self.s.push(token::PUNCTUATION, 1),
            Some(';' | '{') => {
                self.s.push(token::PUNCTUATION, 1);
                self.stack.pop();
            }
            _ => return false,
        }
        true
    }

    fn function_body(&mut self) -> bool {
        if self.core() {
            return true;
        }
        match self.s.peek() {
            Some(';') => self.s.push(token::PUNCTUATION, 1),
            Some('{') => {
                self.s.push(token::PUNCTUATION, 1);
                self.stack.push(State::Function);
            }
            Some('}') => {
                self.s.push(token::PUNCTUATION, 1);
                self.stack.pop();
            }
            _ => return false,
        }
        true
    }

    fn case(&mut self) -> bool {
        let src = self.src();
        let pos = self.s.pos;
        if self.s.peek() == Some(':')
            && self.s.prev() != Some(':')
            && char_at(src, pos + 1) != Some(':')
        {
            self.s.push(token::PUNCTUATION, 1);
            self.stack.pop();
            return true;
        }
        if let Some(end) = ident(src, pos) {
            self.s.push(token::NAME_CONSTANT, end - pos);
            return true;
        }
        self.core()
    }

    fn namespace(&mut self) -> bool {
        let src = self.src();
        let pos = self.s.pos;
        // `inline namespace`'s keyword (reserved) is the one keyword here.
        if &src[pos..word(src, pos)] == "inline" {
            self.s.push(token::KEYWORD_RESERVED, 6);
            return true;
        }
        if let Some(end) = ident(src, pos) {
            self.s.push(token::NAME_NAMESPACE, end - pos);
            return true;
        }
        match self.s.peek() {
            // Back to root, wherever the namespace was.
            Some(';' | '{') => {
                self.s.push(token::PUNCTUATION, 1);
                self.stack.clear();
                self.stack.push(State::Root);
                true
            }
            Some('}') => {
                self.s.push(token::PUNCTUATION, 1);
                true
            }
            _ => self.core(),
        }
    }

    fn enum_name(&mut self) -> bool {
        if self.label() || self.whitespace() {
            return true;
        }
        let src = self.src();
        let pos = self.s.pos;
        let w = &src[pos..word(src, pos)];
        if w == "class" || w == "struct" {
            self.s.push(token::KEYWORD, w.len());
        } else if let Some(end) = ident(src, pos) {
            self.s.push(token::NAME_CLASS, end - pos);
            self.stack.pop();
        } else {
            self.stack.pop();
        }
        true
    }

    /// A keyword: its token, and the state it starts.
    fn keyword(&mut self, w: &str, kind: Tok) -> bool {
        let src = self.src();
        let pos = self.s.pos;
        let end = pos + w.len();
        // `struct` and its blanks, then a name is the class name.
        if self.lang.class_words.contains(&w) {
            let name = blanks(src, end);
            if name > end {
                self.s.push(token::KEYWORD, w.len());
                self.s.push(token::WHITESPACE, name - end);
                if let Some(n) = ident(src, name) {
                    self.s.push(token::NAME_CLASS, n - name);
                }
                return true;
            }
        }
        self.s.push(kind, w.len());
        match w {
            "case" => self.stack.push(State::Case),
            // `enum` and its blanks, then what may come before its name.
            "enum" if self.lang.cpp && blanks(src, end) > end => {
                self.s.push(token::WHITESPACE, blanks(src, end) - end);
                self.stack.push(State::EnumName);
            }
            "namespace" if self.lang.cpp => self.stack.push(State::Namespace),
            _ => {}
        }
        true
    }

    /// A label at the start of a line.
    fn label(&mut self) -> bool {
        if !self.line_start() {
            return false;
        }
        let src = self.src();
        let pos = self.s.pos;
        // Blanks before the name are on its line, after it not.
        let start = src[pos..]
            .char_indices()
            .find(|&(_, c)| c == '\n' || !is_space(c))
            .map_or(src.len(), |(k, _)| pos + k);
        let Some(end) = ident(src, start) else {
            return false;
        };
        let colon = blanks(src, end);
        if !src[colon..].starts_with(':')
            || src[colon + 1..].starts_with(':')
            || NOT_LABELS.contains(&&src[start..end])
        {
            return false;
        }
        self.s.push(token::WHITESPACE, start - pos);
        self.s.push(token::NAME_LABEL, end - start);
        self.s.push(token::WHITESPACE, colon - end);
        self.s.push(token::PUNCTUATION, 1);
        true
    }

    /// Blanks, comments and preprocessor lines.
    fn whitespace(&mut self) -> bool {
        let src = self.src();
        let pos = self.s.pos;
        let first = blanks(src, pos);
        if self.line_start() && (src[first..].starts_with('#') || src[first..].starts_with("/*")) {
            let if0 = |i: usize| {
                let z = src[i..].starts_with("#if").then(|| blanks(src, i + 3))?;
                (z > i + 3 && src[z..].starts_with('0')).then_some(z + 1)
            };
            if let Some((i, end)) = directive(src, pos, if0) {
                self.sublex_to(i);
                self.s.push(token::COMMENT_PREPROC, end - i);
                self.stack.push(State::If0);
                return true;
            }
            let hash = |i: usize| src[i..].starts_with('#').then_some(i + 1);
            if let Some((i, _)) = directive(src, pos, hash) {
                self.sublex_to(i);
                self.s.push(token::COMMENT_PREPROC, 1);
                self.stack.push(State::Macro);
                return true;
            }
        }
        let rest = &src[pos..];
        let Some(c) = rest.chars().next() else {
            return false;
        };
        if c == '\n' {
            self.s.push(token::WHITESPACE, 1);
        } else if is_space(c) {
            let n = rest
                .char_indices()
                .find(|&(_, c)| c == '\n' || !is_space(c))
                .map_or(rest.len(), |(k, _)| k);
            self.s.push(token::WHITESPACE, n);
        } else if rest.starts_with("\\\n") {
            self.s.push(token::TEXT, 2);
        } else if let Some(e) = line_comment(src, pos) {
            self.s.push(token::COMMENT_SINGLE, e - pos);
        } else if block_comment_start(src, pos) {
            let e = block_comment(src, pos).unwrap_or(src.len());
            self.s.push(token::COMMENT_MULTILINE, e - pos);
        } else {
            return false;
        }
        true
    }

    /// The rules of the statement, function, case and namespace states,
    /// but `;`, `{` and `}`.
    fn core(&mut self) -> bool {
        if self.label() || self.whitespace() {
            return true;
        }
        let src = self.src();
        let pos = self.s.pos;
        if self.lang.cpp
            && let Some([p, d, close, end]) = raw_string(src, pos)
        {
            self.s.push(token::STRING_AFFIX, p - pos);
            self.s.push(token::STRING, 1);
            self.s.push(token::STRING_DELIMITER, d - (p + 1));
            self.s.push(token::STRING_DELIMITER, 1);
            self.s.push(token::STRING, close - (d + 1));
            self.s.push(token::STRING_DELIMITER, end - 1 - close);
            self.s.push(token::STRING, 1);
            return true;
        }
        if let Some(n) = prefix(src, pos, '"') {
            self.s.push(token::STRING_AFFIX, n);
            self.s.push(token::STRING, 1);
            self.stack.push(State::Str);
            return true;
        }
        if let Some(n) = prefix(src, pos, '\'')
            && let Some(e) = char_content(src, pos + n + 1)
        {
            self.s.push(token::STRING_AFFIX, n);
            self.s.push(token::STRING_CHAR, 1);
            self.s.push(token::STRING_CHAR, e - (pos + n + 1));
            self.s.push(token::STRING_CHAR, 1);
            return true;
        }
        if let Some((kind, e)) = number(src, pos) {
            self.s.push(kind, e - pos);
            return true;
        }
        let w = &src[pos..word(src, pos)];
        if !w.is_empty()
            && let Some(kind) = self.lang.keyword(w)
        {
            return self.keyword(w, kind);
        }
        if let Some(e) = ident(src, pos) {
            let name = &src[pos..e];
            let kind = if NAME_TYPES.binary_search(&name).is_ok() {
                token::KEYWORD_TYPE
            } else if let Ok(k) = self.lang.names.binary_search_by_key(&name, |&(n, _)| n) {
                self.lang.names[k].1
            } else {
                token::NAME
            };
            self.s.push(kind, e - pos);
            return true;
        }
        match self.s.peek() {
            Some(
                '~' | '!' | '%' | '^' | '&' | '*' | '+' | '=' | '|' | '?' | ':' | '<' | '>' | '/'
                | '-',
            ) => self.s.push(token::OPERATOR, 1),
            Some('(' | ')' | '[' | ']' | ',' | '.') => self.s.push(token::PUNCTUATION, 1),
            _ => return false,
        }
        true
    }

    /// A preprocessor line, after its `#`.
    fn macro_line(&mut self) -> bool {
        let src = self.src();
        let pos = self.s.pos;
        let b = src.as_bytes();
        // `#include` and its file, blanks and one-line comments around
        // `include`.
        let include = |q: usize| src[q..].starts_with("include").then_some(q + 7);
        let file = |f: usize| {
            let close = match b.get(f) {
                Some(b'"') => '"',
                Some(b'<') => '>',
                _ => return None,
            };
            src[f + 1..]
                .find(close)
                .filter(|&k| k > 0)
                .map(|k| f + k + 2)
        };
        if let Some((i, _)) = directive(src, pos, include)
            && let Some((f, fe)) = directive(src, i + 7, file)
        {
            let rest = src[fe..].find('\n').map_or(src.len(), |k| fe + k);
            self.sublex_to(i);
            self.s.push(token::COMMENT_PREPROC, 7);
            self.sublex(i + 7, f);
            self.s.pos = f;
            self.s.push(token::COMMENT_PREPROC_FILE, fe - f);
            self.s.push(token::COMMENT_SINGLE, rest - fe);
            return true;
        }
        match b[pos] {
            b'\n' => {
                self.s.push(token::COMMENT_PREPROC, 1);
                if pos == 0 || b[pos - 1] != b'\\' {
                    self.stack.pop();
                }
            }
            b'/' => {
                // A comment here has no line continuation after `/`.
                let comment = src[pos..]
                    .starts_with("/*")
                    .then(|| src[pos + 2..].find("*/"))
                    .flatten()
                    .map(|k| pos + 2 + k + 2);
                if let Some(e) = comment {
                    self.s.push(token::COMMENT_MULTILINE, e - pos);
                } else if let Some(e) = src[pos..]
                    .starts_with("//")
                    .then(|| line_end(src, pos))
                    .flatten()
                {
                    self.s.push(token::COMMENT_SINGLE, e - pos);
                    self.stack.pop();
                } else {
                    self.s.push(token::COMMENT_PREPROC, 1);
                }
            }
            _ => {
                let n = b[pos..]
                    .iter()
                    .position(|&c| c == b'/' || c == b'\n')
                    .unwrap_or(b.len() - pos);
                self.s.push(token::COMMENT_PREPROC, n);
            }
        }
        true
    }

    /// Inside `#if 0`.
    fn if0(&mut self) -> bool {
        let src = self.src();
        let pos = self.s.pos;
        if self.line_start() {
            let i = blanks(src, pos);
            let r = &src[i..];
            let unescaped = |e: usize| src.as_bytes()[e - 2] != b'\\';
            if r.starts_with("#if") {
                if let Some(e) = line_end(src, i).filter(|&e| unescaped(e)) {
                    self.s.push(token::COMMENT_PREPROC, e - pos);
                    self.stack.push(State::If0);
                    return true;
                }
            } else if r.starts_with("#else") || r.starts_with("#elif") {
                if let Some(e) = line_end(src, i) {
                    self.s.push(token::COMMENT_PREPROC, e - pos);
                    self.stack.pop();
                    return true;
                }
            } else if r.starts_with("#endif")
                && let Some(e) = line_end(src, i).filter(|&e| unescaped(e))
            {
                self.s.push(token::COMMENT_PREPROC, e - pos);
                self.stack.pop();
                return true;
            }
        }
        match line_end(src, pos) {
            Some(e) => {
                self.s.push(token::COMMENT, e - pos);
                true
            }
            None => false,
        }
    }

    /// Inside a `"` string.
    fn string(&mut self) -> bool {
        let src = self.src();
        let pos = self.s.pos;
        let b = src.as_bytes();
        match b[pos] {
            b'"' => {
                self.s.push(token::STRING, 1);
                self.stack.pop();
            }
            b'\\' => {
                if let Some(e) = string_escape(b, pos + 1) {
                    self.s.push(token::STRING_ESCAPE, e - pos);
                } else if b.get(pos + 1) == Some(&b'\n') {
                    self.s.push(token::STRING, 2);
                } else {
                    self.s.push(token::STRING, 1);
                }
            }
            b'\n' => return false,
            _ => {
                let n = b[pos..]
                    .iter()
                    .position(|&c| matches!(c, b'\\' | b'"' | b'\n'))
                    .unwrap_or(b.len() - pos);
                self.s.push(token::STRING, n);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(lex: crate::lexers::Lex, code: &str) -> Vec<(Tok, String)> {
        let mut out = Vec::new();
        lex(code, &mut out);
        out.into_iter()
            .map(|t| (t.kind, t.text.into_owned()))
            .collect()
    }

    #[test]
    fn sorted() {
        for l in [&C, &CPP] {
            assert!(l.keywords.windows(2).all(|w| w[0] < w[1]));
        }
        assert!(RESERVED.windows(2).all(|w| w[0] < w[1]));
        assert!(NAME_TYPES.windows(2).all(|w| w[0] < w[1]));
        assert!(CUDA_NAMES.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn functions() {
        let t = toks(lex_c, "static int *f(int a) {\n  return g(a);\n}\n");
        assert!(t.contains(&(token::NAME_FUNCTION, "f".into())));
        assert!(t.contains(&(token::NAME, "g".into())));
        let t = toks(lex_c, "const char * const foo(int a);\n");
        assert!(!t.iter().any(|(k, _)| *k == token::NAME_FUNCTION));
    }

    /// In a directive, `/\` and `*` on the next line start no comment (they
    /// do elsewhere).
    #[test]
    fn directive_comments() {
        let t = toks(lex_c, "#define X /\\\n* c */ y\n");
        assert!(t.iter().all(|(k, _)| *k == token::COMMENT_PREPROC));
        let t = toks(lex_c, "x /\\\n* c */ y\n");
        assert!(t.contains(&(token::COMMENT_MULTILINE, "/\\\n* c */".into())));
    }

    #[test]
    fn numbers() {
        for (n, kind) in [
            ("0x1.8p-3", token::NUMBER_FLOAT),
            ("1'000ull", token::NUMBER_INTEGER),
            ("-012u", token::NUMBER_OCT),
            ("0b1010", token::NUMBER_BIN),
            ("1l", token::NUMBER_FLOAT),
            ("-1l", token::NUMBER_INTEGER),
            (".5e-3f", token::NUMBER_FLOAT),
        ] {
            assert_eq!(number(n, 0), Some((kind, n.len())), "{n}");
        }
    }
}
