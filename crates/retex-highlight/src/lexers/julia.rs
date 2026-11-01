//! Pygments' `julia` lexer, as observed with `tools/minted/tok.py`.
//!
//! **Names.** A name starts with a letter, `_` or any character from
//! U+00A1 up, and goes on with those, ASCII digits and `!`: operator
//! characters, primes, digits of other scripts and Unicode spaces from
//! U+00A1 up are name characters (`a×b` and `x′` are names). Most rules
//! below are tried before the operators, so a name may start with an
//! operator character there (`∈:a` is a range), not in the end, where an
//! operator comes first. A name is `Name`, but: keywords (`k`: `function`,
//! `end`, `in`, `isa`, `where`, `ccall`, ...), the types of `Base`
//! (`Int`, `Float64`, `Vector`, ...: `k+kt`) and its constants (`pi`,
//! `π`, `im`, `nothing`, `true`, `Inf`, `stdout`, ...: `n+nb`), as words
//! (ending before a non-word character: `Int!` is `Int` and the operator
//! `!`). `struct`, `mutable`, `abstract`, `primitive` and `type` are
//! keywords only in the declarations `struct T`, `mutable struct T`,
//! `abstract type T` and `primitive type T`, where the gap before the
//! name is plain `Text` (parentheses included) and the name a type
//! (`k+kt`), whatever it is. `where` and whitespace make the next name a
//! type. A name right before `"` or a backquote is a string prefix
//! (`sa`), before `{` a type.
//!
//! **Types.** A *type* here is a name cut at its last word boundary
//! (Python's `\w`) not before `[` or `(` (`Foo` of `Foo!`, of `Foo′` and
//! of `Foo!(`; no type in `f(` or `′`). `k+kt`: the type right after
//! `::` (`x::Int`, not `x:: Int`); a name, whitespace, `<:` or `>:`,
//! whitespace and a type (`T<:Real`); without a type after the operator,
//! a name at a word boundary before it (`a <: :b`); the type after `<:`
//! or `>:` and whitespace. Between `{` and `}`, which nest, every name is
//! a type (`Dict{K,V}`, even `f` in `{f(x)}`, where strings lose their
//! prefixes). First of all, a name, whitespace, `:` and a name are a
//! range of plain names (`x::Int :y` makes `Int` a plain name).
//!
//! **Literals.** Numbers: `0x`, `0b`, `0o` integers, hexadecimal floats
//! (`0x1.8p3`), floats (`1.` not before `.`, `.5`, `1e-3`, `1f0`) and
//! integers, with `_` between digits (decimal ones of any script after
//! the first one). `im` is a constant, not part of the number. `:name` is
//! a symbol (`l+s+ss`), but not after `)`, `]`, `.`, `:`, `<`, `>` or a
//! digit. `'c'` is a character (one character or escape, `\x41`, `\101`,
//! `\u03b1`), a run of `'` after a word character, `.`, `)` or `]` an
//! operator (transpose, with suffixes), any other `'` an error.
//!
//! **Strings.** `"..."` and `"""..."""`: escapes (`\n`, `\"`, `\$`,
//! `\x41`, `\u03b1`, `\123`, ...: `se`), interpolations (`$name`; `$(`,
//! whose code is lexed as code up to the matching parenthesis: `si`),
//! `printf` formats (`%5.2f`, `%-8s`, `%%`: `si`) in `"..."` only, the
//! rest a token between each of them (a `%` ends one). Commands in one or
//! three backquotes (`sb`) have `\$` as their only escape, and `` \` `` in
//! single ones. A run of name characters, or digits, right after the end
//! is a suffix (`sa`). `r"..."` is a regex (`sr`: `\"` is its only
//! escape, its other backslashes are errors, flags among `imsxa` after
//! it); in `r"""..."""` a `"` is an error. `raw"..."` has `\"` as its
//! only escape (`se`), no interpolation, no suffix; in `raw"""..."""` a
//! `"` is an error unless two characters but `"` follow it (observed).
//! Unterminated strings go to the end of the code.
//!
//! **Comments.** `#` to the end of the line; `#= ... =#` nest, one token
//! per character between their delimiters. **Operators** (`o`): those of
//! Julia, ASCII, dotted (`.+`, `.==`) and Unicode (`∈`, `≤`, `⊗`, `√`,
//! ...), with any number of suffixes (primes, sub- and superscripts:
//! `+₁`, `≤′`), but `.`, `..` and `...`; `$` is one. A macro is `@` and
//! a name or an undotted operator (`@time`, `@.`, `@inbounds`, `n+nd`).
//! Brackets, `,` and `;` are punctuation; `}` without `{`, a lone `@` and
//! control characters are errors. A newline is a `Text.Whitespace` token
//! of its own, other whitespace (Python's `\s`) runs another.

use crate::Token;
use crate::scan::{Scanner, is_digit, is_ident, is_space};
use crate::token::{self, Tok};

const KEYWORDS: &[&str] = &[
    "baremodule",
    "begin",
    "break",
    "catch",
    "ccall",
    "const",
    "continue",
    "do",
    "else",
    "elseif",
    "end",
    "export",
    "finally",
    "for",
    "function",
    "global",
    "if",
    "import",
    "in",
    "isa",
    "let",
    "local",
    "macro",
    "module",
    "quote",
    "return",
    "try",
    "using",
    "where",
    "while",
];

/// The types of `Base` and `Core` that are `Keyword.Type`.
const TYPES: &[&str] = &[
    "AbstractArray",
    "AbstractChannel",
    "AbstractChar",
    "AbstractDict",
    "AbstractDisplay",
    "AbstractFloat",
    "AbstractIrrational",
    "AbstractMatch",
    "AbstractMatrix",
    "AbstractPattern",
    "AbstractRange",
    "AbstractSet",
    "AbstractString",
    "AbstractUnitRange",
    "AbstractVecOrMat",
    "AbstractVector",
    "Any",
    "ArgumentError",
    "Array",
    "AssertionError",
    "BigFloat",
    "BigInt",
    "BitArray",
    "BitMatrix",
    "BitSet",
    "BitVector",
    "Bool",
    "BoundsError",
    "CapturedException",
    "CartesianIndex",
    "CartesianIndices",
    "Cchar",
    "Cdouble",
    "Cfloat",
    "Channel",
    "Char",
    "Cint",
    "Cintmax_t",
    "Clong",
    "Clonglong",
    "Cmd",
    "Colon",
    "Complex",
    "ComplexF16",
    "ComplexF32",
    "ComplexF64",
    "ComposedFunction",
    "CompositeException",
    "Condition",
    "Cptrdiff_t",
    "Cshort",
    "Csize_t",
    "Cssize_t",
    "Cstring",
    "Cuchar",
    "Cuint",
    "Cuintmax_t",
    "Culong",
    "Culonglong",
    "Cushort",
    "Cvoid",
    "Cwchar_t",
    "Cwstring",
    "DataType",
    "DenseArray",
    "DenseMatrix",
    "DenseVecOrMat",
    "DenseVector",
    "Dict",
    "DimensionMismatch",
    "Dims",
    "DivideError",
    "DomainError",
    "EOFError",
    "Enum",
    "ErrorException",
    "Exception",
    "ExponentialBackOff",
    "Expr",
    "Float16",
    "Float32",
    "Float64",
    "Function",
    "GlobalRef",
    "HTML",
    "IO",
    "IOBuffer",
    "IOContext",
    "IOStream",
    "IdDict",
    "IndexCartesian",
    "IndexLinear",
    "IndexStyle",
    "InexactError",
    "InitError",
    "Int",
    "Int128",
    "Int16",
    "Int32",
    "Int64",
    "Int8",
    "Integer",
    "InterruptException",
    "InvalidStateException",
    "Irrational",
    "KeyError",
    "LinRange",
    "LineNumberNode",
    "LinearIndices",
    "LoadError",
    "MIME",
    "Matrix",
    "Method",
    "MethodError",
    "Missing",
    "MissingException",
    "Module",
    "NTuple",
    "NamedTuple",
    "Nothing",
    "Number",
    "OrdinalRange",
    "OutOfMemoryError",
    "OverflowError",
    "Pair",
    "PartialQuickSort",
    "PermutedDimsArray",
    "Pipe",
    "ProcessFailedException",
    "Ptr",
    "QuoteNode",
    "Rational",
    "RawFD",
    "ReadOnlyMemoryError",
    "Real",
    "ReentrantLock",
    "Ref",
    "Regex",
    "RegexMatch",
    "RoundingMode",
    "SegmentationFault",
    "Set",
    "Signed",
    "Some",
    "StackOverflowError",
    "StepRange",
    "StepRangeLen",
    "StridedArray",
    "StridedMatrix",
    "StridedVecOrMat",
    "StridedVector",
    "String",
    "StringIndexError",
    "SubArray",
    "SubString",
    "SubstitutionString",
    "Symbol",
    "SystemError",
    "Task",
    "TaskFailedException",
    "Text",
    "TextDisplay",
    "Timer",
    "Tuple",
    "Type",
    "TypeError",
    "TypeVar",
    "UInt",
    "UInt128",
    "UInt16",
    "UInt32",
    "UInt64",
    "UInt8",
    "UndefInitializer",
    "UndefKeywordError",
    "UndefRefError",
    "UndefVarError",
    "Union",
    "UnionAll",
    "UnitRange",
    "Unsigned",
    "Val",
    "Vararg",
    "VecElement",
    "VecOrMat",
    "Vector",
    "VersionNumber",
    "WeakKeyDict",
    "WeakRef",
];

/// The constants of `Base` that are `Name.Builtin`.
const CONSTANTS: &[&str] = &[
    "ARGS",
    "C_NULL",
    "DEPOT_PATH",
    "ENDIAN_BOM",
    "ENV",
    "Inf",
    "Inf16",
    "Inf32",
    "Inf64",
    "InsertionSort",
    "LOAD_PATH",
    "MergeSort",
    "NaN",
    "NaN16",
    "NaN32",
    "NaN64",
    "PROGRAM_FILE",
    "QuickSort",
    "RoundDown",
    "RoundFromZero",
    "RoundNearest",
    "RoundNearestTiesAway",
    "RoundNearestTiesUp",
    "RoundToZero",
    "RoundUp",
    "VERSION",
    "devnull",
    "false",
    "im",
    "missing",
    "nothing",
    "pi",
    "stderr",
    "stdin",
    "stdout",
    "true",
    "undef",
    "π",
    "ℯ",
];

/// The ASCII operators (as well as `÷=`, `⊻=` and `≕'`, whose `≕` alone
/// is a name), longest first where
/// one is the start of another (from all the strings of up to four of
/// their characters). They also come with a `.` before them, but those of
/// [`DOTLESS`].
const OPERATORS: &[&str] = &[
    ">>>=", "<-->", "!==", "-->", "//=", "<--", "<<=", "===", ">>=", ">>>", "...", "!=", "$=",
    "%=", "&&", "&=", "*=", "++", "+=", "-=", "->", "..", "//", "/=", "::", ":=", "<:", "<<", "<=",
    "<|", "==", "=>", ">:", ">=", ">>", "\\=", "^=", "|=", "|>", "||", "÷=", "⊻=", "≕'", "!", "$",
    "%", "&", "*", "+", "-", ".", "/", ":", "<", "=", ">", "?", "\\", "^", "|", "~",
];

/// The operators of [`OPERATORS`] that a `.` does not make another one.
const DOTLESS: &[&str] = &[
    "&&", "||", "::", ":=", "$", "$=", "->", "?", ":", "...", "..", ".",
];

/// The characters from U+00A1 up that are operators on their own (from
/// a scan of every code point).
#[rustfmt::skip]
const OPERATOR_CHARS: &[(u32, u32)] = &[
    (0xA6, 0xA6), (0xAC, 0xAC), (0xB1, 0xB1), (0xD7, 0xD7), (0xF7, 0xF7), (0x2026, 0x2026),
    (0x205D, 0x205D), (0x214B, 0x214B), (0x2191, 0x2194), (0x219A, 0x219E), (0x21A0, 0x21A0),
    (0x21A2, 0x21A4), (0x21A6, 0x21A6), (0x21A9, 0x21AC), (0x21AE, 0x21AE), (0x21B6, 0x21B7),
    (0x21BA, 0x21BD), (0x21C0, 0x21C1), (0x21C4, 0x21C4), (0x21C6, 0x21C7), (0x21C9, 0x21C9),
    (0x21CB, 0x21D0), (0x21D2, 0x21D2), (0x21D4, 0x21D4), (0x21DA, 0x21DD), (0x21E0, 0x21E0),
    (0x21E2, 0x21E2), (0x21F4, 0x21FF), (0x2208, 0x220D), (0x2213, 0x2214), (0x2217, 0x221D),
    (0x2224, 0x222A), (0x2237, 0x2238), (0x223A, 0x223B), (0x223D, 0x223E), (0x2240, 0x2254),
    (0x2256, 0x228B), (0x228D, 0x229C), (0x229E, 0x22A3), (0x22A9, 0x22A9), (0x22AC, 0x22AC),
    (0x22AE, 0x22AE), (0x22B0, 0x22B7), (0x22BB, 0x22BD), (0x22C4, 0x22C7), (0x22C9, 0x22D3),
    (0x22D5, 0x22FF), (0x233F, 0x233F), (0x25B7, 0x25B7), (0x27C2, 0x27C2), (0x27C8, 0x27C9),
    (0x27D1, 0x27D2), (0x27D5, 0x27D7), (0x27F0, 0x27F1), (0x27F5, 0x27F7), (0x27F9, 0x27FF),
    (0x2900, 0x2918), (0x291D, 0x2920), (0x2944, 0x2970), (0x29B7, 0x29B8), (0x29BC, 0x29BC),
    (0x29BE, 0x29C1), (0x29E1, 0x29E1), (0x29E3, 0x29E5), (0x29F4, 0x29F4), (0x29F6, 0x29F7),
    (0x29FA, 0x29FB), (0x2A07, 0x2A08), (0x2A1D, 0x2A1D), (0x2A1F, 0x2A1F), (0x2A22, 0x2A2E),
    (0x2A30, 0x2A3D), (0x2A40, 0x2A45), (0x2A4A, 0x2A58), (0x2A5A, 0x2A63), (0x2A66, 0x2A67),
    (0x2A6A, 0x2AD9), (0x2ADB, 0x2ADB), (0x2AF7, 0x2AFA), (0x2B30, 0x2B44), (0x2B47, 0x2B4C),
    (0xFFE9, 0xFFEC),
];

/// The characters an operator may end with, any number of them: primes,
/// sub- and superscripts (from a scan of every code point).
#[rustfmt::skip]
const SUFFIXES: &[(u32, u32)] = &[
    (0xB2, 0xB3), (0xB9, 0xB9), (0x2B0, 0x2B0), (0x2B2, 0x2B3), (0x2B7, 0x2B8), (0x2E1, 0x2E3),
    (0x1D2C, 0x1D2C), (0x1D2E, 0x1D2E), (0x1D30, 0x1D31), (0x1D33, 0x1D3A), (0x1D3C, 0x1D3C),
    (0x1D3E, 0x1D43), (0x1D47, 0x1D49), (0x1D4D, 0x1D4D), (0x1D4F, 0x1D50), (0x1D52, 0x1D52),
    (0x1D56, 0x1D58), (0x1D5B, 0x1D5B), (0x1D5D, 0x1D6A), (0x1D9C, 0x1D9C), (0x1DA0, 0x1DA0),
    (0x1DA5, 0x1DA6), (0x1DAB, 0x1DAB), (0x1DB0, 0x1DB0), (0x1DB8, 0x1DB8), (0x1DBB, 0x1DBB),
    (0x1DBF, 0x1DBF), (0x2032, 0x2037), (0x2057, 0x2057), (0x2070, 0x2071), (0x2074, 0x208E),
    (0x2090, 0x2093), (0x2095, 0x209C), (0x2C7C, 0x2C7D),
];

/// The letters and digits of Rust (`char::is_alphanumeric`) that are not
/// word characters for Python's regular expressions (`\w`: those of
/// Python's `str.isalnum`), in Unicode 15.1 (Python 3.13, which
/// latexminted runs with): marks and symbols with the property
/// `Other_Alphabetic`, and letters of later versions.
#[rustfmt::skip]
const NOT_WORD: &[(u32, u32)] = &[
    (0x345, 0x345), (0x363, 0x36F), (0x5B0, 0x5BD), (0x5BF, 0x5BF), (0x5C1, 0x5C2), (0x5C4, 0x5C5),
    (0x5C7, 0x5C7), (0x610, 0x61A), (0x64B, 0x657), (0x659, 0x65F), (0x670, 0x670), (0x6D6, 0x6DC),
    (0x6E1, 0x6E4), (0x6E7, 0x6E8), (0x6ED, 0x6ED), (0x711, 0x711), (0x730, 0x73F), (0x7A6, 0x7B0),
    (0x816, 0x817), (0x81B, 0x823), (0x825, 0x827), (0x829, 0x82C), (0x88F, 0x88F), (0x897, 0x897),
    (0x8D4, 0x8DF), (0x8E3, 0x8E9), (0x8F0, 0x903), (0x93A, 0x93B), (0x93E, 0x94C), (0x94E, 0x94F),
    (0x955, 0x957), (0x962, 0x963), (0x981, 0x983), (0x9BE, 0x9C4), (0x9C7, 0x9C8), (0x9CB, 0x9CC),
    (0x9D7, 0x9D7), (0x9E2, 0x9E3), (0xA01, 0xA03), (0xA3E, 0xA42), (0xA47, 0xA48), (0xA4B, 0xA4C),
    (0xA51, 0xA51), (0xA70, 0xA71), (0xA75, 0xA75), (0xA81, 0xA83), (0xABE, 0xAC5), (0xAC7, 0xAC9),
    (0xACB, 0xACC), (0xAE2, 0xAE3), (0xAFA, 0xAFC), (0xB01, 0xB03), (0xB3E, 0xB44), (0xB47, 0xB48),
    (0xB4B, 0xB4C), (0xB56, 0xB57), (0xB62, 0xB63), (0xB82, 0xB82), (0xBBE, 0xBC2), (0xBC6, 0xBC8),
    (0xBCA, 0xBCC), (0xBD7, 0xBD7), (0xC00, 0xC04), (0xC3E, 0xC44), (0xC46, 0xC48), (0xC4A, 0xC4C),
    (0xC55, 0xC56), (0xC5C, 0xC5C), (0xC62, 0xC63), (0xC81, 0xC83), (0xCBE, 0xCC4), (0xCC6, 0xCC8),
    (0xCCA, 0xCCC), (0xCD5, 0xCD6), (0xCDC, 0xCDC), (0xCE2, 0xCE3), (0xCF3, 0xCF3), (0xD00, 0xD03),
    (0xD3E, 0xD44), (0xD46, 0xD48), (0xD4A, 0xD4C), (0xD57, 0xD57), (0xD62, 0xD63), (0xD81, 0xD83),
    (0xDCF, 0xDD4), (0xDD6, 0xDD6), (0xDD8, 0xDDF), (0xDF2, 0xDF3), (0xE31, 0xE31), (0xE34, 0xE3A),
    (0xE4D, 0xE4D), (0xEB1, 0xEB1), (0xEB4, 0xEB9), (0xEBB, 0xEBC), (0xECD, 0xECD), (0xF71, 0xF83),
    (0xF8D, 0xF97), (0xF99, 0xFBC), (0x102B, 0x1036), (0x1038, 0x1038), (0x103B, 0x103E),
    (0x1056, 0x1059), (0x105E, 0x1060), (0x1062, 0x1064), (0x1067, 0x106D), (0x1071, 0x1074),
    (0x1082, 0x108D), (0x108F, 0x108F), (0x109A, 0x109D), (0x1712, 0x1713), (0x1732, 0x1733),
    (0x1752, 0x1753), (0x1772, 0x1773), (0x17B6, 0x17C8), (0x1885, 0x1886), (0x18A9, 0x18A9),
    (0x1920, 0x192B), (0x1930, 0x1938), (0x1A17, 0x1A1B), (0x1A55, 0x1A5E), (0x1A61, 0x1A74),
    (0x1ABF, 0x1AC0), (0x1ACC, 0x1ACE), (0x1B00, 0x1B04), (0x1B35, 0x1B43), (0x1B80, 0x1B82),
    (0x1BA1, 0x1BA9), (0x1BAC, 0x1BAD), (0x1BE7, 0x1BF1), (0x1C24, 0x1C36), (0x1C89, 0x1C8A),
    (0x1DD3, 0x1DF4), (0x24B6, 0x24E9), (0x2DE0, 0x2DFF), (0xA674, 0xA67B), (0xA69E, 0xA69F),
    (0xA7CB, 0xA7CF), (0xA7D2, 0xA7D2), (0xA7D4, 0xA7D4), (0xA7DA, 0xA7DC), (0xA7F1, 0xA7F1),
    (0xA802, 0xA802), (0xA80B, 0xA80B), (0xA823, 0xA827), (0xA880, 0xA881), (0xA8B4, 0xA8C3),
    (0xA8C5, 0xA8C5), (0xA8FF, 0xA8FF), (0xA926, 0xA92A), (0xA947, 0xA952), (0xA980, 0xA983),
    (0xA9B4, 0xA9BF), (0xA9E5, 0xA9E5), (0xAA29, 0xAA36), (0xAA43, 0xAA43), (0xAA4C, 0xAA4D),
    (0xAA7B, 0xAA7D), (0xAAB0, 0xAAB0), (0xAAB2, 0xAAB4), (0xAAB7, 0xAAB8), (0xAABE, 0xAABE),
    (0xAAEB, 0xAAEF), (0xAAF5, 0xAAF5), (0xABE3, 0xABEA), (0xFB1E, 0xFB1E), (0x10376, 0x1037A),
    (0x105C0, 0x105F3), (0x10940, 0x10959), (0x10A01, 0x10A03), (0x10A05, 0x10A06),
    (0x10A0C, 0x10A0F), (0x10D24, 0x10D27), (0x10D40, 0x10D65), (0x10D69, 0x10D69),
    (0x10D6F, 0x10D85), (0x10EAB, 0x10EAC), (0x10EC2, 0x10EC7), (0x10EFA, 0x10EFC),
    (0x11000, 0x11002), (0x11038, 0x11045), (0x11073, 0x11074), (0x11080, 0x11082),
    (0x110B0, 0x110B8), (0x110C2, 0x110C2), (0x11100, 0x11102), (0x11127, 0x11132),
    (0x11145, 0x11146), (0x11180, 0x11182), (0x111B3, 0x111BF), (0x111CE, 0x111CF),
    (0x1122C, 0x11234), (0x11237, 0x11237), (0x1123E, 0x1123E), (0x11241, 0x11241),
    (0x112DF, 0x112E8), (0x11300, 0x11303), (0x1133E, 0x11344), (0x11347, 0x11348),
    (0x1134B, 0x1134C), (0x11357, 0x11357), (0x11362, 0x11363), (0x11380, 0x11389),
    (0x1138B, 0x1138B), (0x1138E, 0x1138E), (0x11390, 0x113B5), (0x113B7, 0x113C0),
    (0x113C2, 0x113C2), (0x113C5, 0x113C5), (0x113C7, 0x113CA), (0x113CC, 0x113CD),
    (0x113D1, 0x113D1), (0x113D3, 0x113D3), (0x11435, 0x11441), (0x11443, 0x11445),
    (0x114B0, 0x114C1), (0x115AF, 0x115B5), (0x115B8, 0x115BE), (0x115DC, 0x115DD),
    (0x11630, 0x1163E), (0x11640, 0x11640), (0x116AB, 0x116B5), (0x116D0, 0x116E3),
    (0x1171D, 0x1172A), (0x1182C, 0x11838), (0x11930, 0x11935), (0x11937, 0x11938),
    (0x1193B, 0x1193C), (0x11940, 0x11940), (0x11942, 0x11942), (0x119D1, 0x119D7),
    (0x119DA, 0x119DF), (0x119E4, 0x119E4), (0x11A01, 0x11A0A), (0x11A35, 0x11A39),
    (0x11A3B, 0x11A3E), (0x11A51, 0x11A5B), (0x11A8A, 0x11A97), (0x11B60, 0x11B67),
    (0x11BC0, 0x11BE0), (0x11BF0, 0x11BF9), (0x11C2F, 0x11C36), (0x11C38, 0x11C3E),
    (0x11C92, 0x11CA7), (0x11CA9, 0x11CB6), (0x11D31, 0x11D36), (0x11D3A, 0x11D3A),
    (0x11D3C, 0x11D3D), (0x11D3F, 0x11D41), (0x11D43, 0x11D43), (0x11D47, 0x11D47),
    (0x11D8A, 0x11D8E), (0x11D90, 0x11D91), (0x11D93, 0x11D96), (0x11DB0, 0x11DDB),
    (0x11DE0, 0x11DE9), (0x11EF3, 0x11EF6), (0x11F00, 0x11F01), (0x11F03, 0x11F03),
    (0x11F34, 0x11F3A), (0x11F3E, 0x11F40), (0x13460, 0x143FA), (0x16100, 0x1612E),
    (0x16130, 0x16139), (0x16D40, 0x16D6C), (0x16D70, 0x16D79), (0x16EA0, 0x16EB8),
    (0x16EBB, 0x16ED3), (0x16F4F, 0x16F4F), (0x16F51, 0x16F87), (0x16F8F, 0x16F92),
    (0x16FF0, 0x16FF6), (0x187F8, 0x187FF), (0x18CFF, 0x18CFF), (0x18D09, 0x18D1E),
    (0x18D80, 0x18DF2), (0x1BC9E, 0x1BC9E), (0x1CCF0, 0x1CCF9), (0x1E000, 0x1E006),
    (0x1E008, 0x1E018), (0x1E01B, 0x1E021), (0x1E023, 0x1E024), (0x1E026, 0x1E02A),
    (0x1E08F, 0x1E08F), (0x1E5D0, 0x1E5ED), (0x1E5F0, 0x1E5FA), (0x1E6C0, 0x1E6DE),
    (0x1E6E0, 0x1E6F5), (0x1E6FE, 0x1E6FF), (0x1E947, 0x1E947), (0x1F130, 0x1F149),
    (0x1F150, 0x1F169), (0x1F170, 0x1F189), (0x2B73A, 0x2B73F), (0x2CEA2, 0x2CEAD),
    (0x323B0, 0x33479),
];

/// Whether `c` is a word character (`\w`) for Pygments' regular
/// expressions.
fn is_word(c: char) -> bool {
    is_ident(c) && !in_table(NOT_WORD, c)
}

fn in_table(table: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    let i = table.partition_point(|&(_, hi)| hi < c);
    i < table.len() && table[i].0 <= c
}

fn is_operator_char(c: char) -> bool {
    in_table(OPERATOR_CHARS, c)
}

fn is_suffix(c: char) -> bool {
    in_table(SUFFIXES, c)
}

/// Whether a name can start with `c` (operator characters too: which of
/// them start an operator depends on the rule).
fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c as u32 >= 0xA1
}

fn is_name_char(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '!'
}

/// The length of the name at the start of `s`.
fn name_len(s: &str) -> usize {
    match s.chars().next() {
        Some(c) if is_name_start(c) => s.find(|c| !is_name_char(c)).unwrap_or(s.len()),
        _ => 0,
    }
}

/// The length of the type at the start of `s` (after `::` and `<:`): a
/// name, as long as it ends at a word boundary and not before `[` or `(`
/// (`Foo` in `Foo!` and in `Foo′`, nothing for `′` or `…` alone, nor for
/// `f(`).
fn type_len(s: &str) -> usize {
    let n = name_len(s);
    let mut end = n;
    let mut next = s[n..].chars().next();
    for last in s[..n].chars().rev() {
        if is_word(last) != next.is_some_and(is_word) && !matches!(next, Some('[' | '(')) {
            return end;
        }
        end -= last.len_utf8();
        next = Some(last);
    }
    0
}

/// The length of the whitespace at the start of `s`.
fn space_len(s: &str) -> usize {
    s.find(|c| !is_space(c)).unwrap_or(s.len())
}

/// The length of `word` at the start of `s` if it is a whole word there.
fn word_len(s: &str, words: &[&str]) -> usize {
    let n = s.find(|c| !is_word(c)).unwrap_or(s.len());
    if words.contains(&&s[..n]) { n } else { 0 }
}

/// The length of the operator at the start of `s`, with its suffixes.
fn operator_len(s: &str) -> usize {
    let (dot, rest) = match s.strip_prefix('.') {
        Some(r) => (1, r),
        None => (0, s),
    };
    let mut n = 0;
    if dot == 1
        && let Some(op) = OPERATORS
            .iter()
            .find(|op| rest.starts_with(**op) && !DOTLESS.contains(op))
    {
        n = 1 + op.len();
    }
    if dot == 1
        && n == 0
        && let Some(c) = rest.chars().next().filter(|&c| is_operator_char(c))
    {
        n = 1 + c.len_utf8();
    }
    if n == 0 {
        if let Some(op) = OPERATORS.iter().find(|op| s.starts_with(**op)) {
            n = op.len();
        } else if let Some(c) = s.chars().next().filter(|&c| is_operator_char(c)) {
            n = c.len_utf8();
        }
    }
    if n == 0 || matches!(&s[..n], "." | ".." | "...") {
        return n;
    }
    n + s[n..].find(|c| !is_suffix(c)).unwrap_or(s.len() - n)
}

/// The length of the operator of a macro (`@+`, `@.`, `@..`) at the
/// start of `s`, with its suffixes: no dotted operators, no `...`.
fn macro_operator_len(s: &str) -> usize {
    let n = match OPERATORS
        .iter()
        .find(|op| s.starts_with(**op) && !matches!(**op, "..." | "÷=" | "⊻=" | "≕'"))
    {
        Some(op) => op.len(),
        None => match s.chars().next() {
            Some(c) if is_operator_char(c) || c == '÷' => c.len_utf8(),
            _ => return 0,
        },
    };
    n + s[n..].find(|c| !is_suffix(c)).unwrap_or(s.len() - n)
}

/// The kinds of strings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Str {
    /// `"`, with escapes and interpolations.
    Plain,
    /// `"""`.
    PlainTriple,
    /// `` ` ``.
    Cmd,
    /// ```` ``` ````.
    CmdTriple,
    /// `r"`.
    Regex,
    /// `r"""`.
    RegexTriple,
    /// `raw"`.
    Raw,
    /// `raw"""`.
    RawTriple,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Root,
    /// Between `{` and `}`.
    Brace,
    /// The code of `$(...)`, up to its `)`.
    Interp,
    /// A `#= =#` comment.
    Comment,
    Str(Str),
}

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    let mut s = Scanner::new(code, out);
    let mut stack = vec![State::Root];
    while !s.done() {
        let state = *stack.last().unwrap_or(&State::Root);
        match state {
            State::Comment => comment(&mut s, &mut stack),
            State::Str(kind) => string(&mut s, &mut stack, kind),
            State::Brace => {
                if s.starts_with("}") {
                    s.push(token::PUNCTUATION, 1);
                    stack.pop();
                    continue;
                }
                let n = name_len(s.rest());
                if n > 0 {
                    s.push(token::KEYWORD_TYPE, n);
                } else {
                    code_rule(&mut s, &mut stack);
                }
            }
            State::Interp => {
                if s.starts_with("(") {
                    s.push(token::PUNCTUATION, 1);
                    stack.push(State::Interp);
                } else if s.starts_with(")") {
                    s.push(token::PUNCTUATION, 1);
                    stack.pop();
                } else {
                    code_rule(&mut s, &mut stack);
                }
            }
            State::Root => code_rule(&mut s, &mut stack),
        }
    }
}

/// One token (or a few, of one rule) of code.
fn code_rule(s: &mut Scanner<'_, '_>, stack: &mut Vec<State>) {
    let rest = s.rest();
    let Some(c) = rest.chars().next() else {
        return;
    };
    match c {
        '\n' => return s.push(token::WHITESPACE, 1),
        c if is_space(c) => {
            let n = rest
                .find(|c| c == '\n' || !is_space(c))
                .unwrap_or(rest.len());
            return s.push(token::WHITESPACE, n);
        }
        '#' if rest.starts_with("#=") => {
            s.push(token::COMMENT_MULTILINE, 2);
            stack.push(State::Comment);
            return;
        }
        '#' => {
            let n = rest.find('\n').unwrap_or(rest.len());
            return s.push(token::COMMENT, n);
        }
        '[' | ']' | '(' | ')' | ',' | ';' => return s.push(token::PUNCTUATION, 1),
        '{' => {
            s.push(token::PUNCTUATION, 1);
            stack.push(State::Brace);
            return;
        }
        _ => {}
    }
    let name = name_len(rest);
    if name > 0 && range(s, name) {
        return;
    }
    // A type right after `::`.
    if s.src[..s.pos].ends_with("::") {
        let n = type_len(rest);
        if n > 0 {
            return s.push(token::KEYWORD_TYPE, n);
        }
    }
    if name > 0 && subtype(s, name) {
        return;
    }
    // `<:` and `>:` before a type.
    if (rest.starts_with("<:") || rest.starts_with(">:")) && sub_type(s) {
        return;
    }
    if c == '@' {
        let r = &rest[1..];
        let n = match name_len(r) {
            0 => macro_operator_len(r),
            n => n,
        };
        return s.push(
            if n > 0 {
                token::NAME_DECORATOR
            } else {
                token::ERROR
            },
            1 + n,
        );
    }
    // Symbols.
    if c == ':'
        && !s
            .prev()
            .is_some_and(|p| matches!(p, ')' | ']' | '.' | ':' | '<' | '>') || is_digit(p))
        && name_len(&rest[1..]) > 0
    {
        return s.push(token::STRING_SYMBOL, 1 + name_len(&rest[1..]));
    }
    if let Some((kind, n)) = number(rest) {
        return s.push(kind, n);
    }
    if c == '\'' {
        if let Some(n) = char_len(rest) {
            return s.push(token::STRING_CHAR, n);
        }
        if s.prev()
            .is_some_and(|p| is_word(p) || matches!(p, '.' | ')' | ']'))
        {
            let n = rest.find(|c| c != '\'').unwrap_or(rest.len());
            let n = n + rest[n..].find(|c| !is_suffix(c)).unwrap_or(rest.len() - n);
            return s.push(token::OPERATOR, n);
        }
        return s.push(token::ERROR, 1);
    }
    if c == '"' || c == '`' {
        return open_string(s, stack, "");
    }
    let n = operator_len(rest);
    if n > 0 {
        return s.push(token::OPERATOR, n);
    }
    if name > 0 {
        let after = &rest[name..];
        if after.starts_with('"') || after.starts_with('`') {
            let prefix = &rest[..name];
            s.push(token::STRING_AFFIX, name);
            return open_string(s, stack, prefix);
        }
        if after.starts_with('{') {
            return s.push(token::KEYWORD_TYPE, name);
        }
        if declaration(s) {
            return;
        }
        let kind = [
            (KEYWORDS, token::KEYWORD),
            (TYPES, token::KEYWORD_TYPE),
            (CONSTANTS, token::NAME_BUILTIN),
        ]
        .iter()
        .find_map(|(words, kind)| {
            let n = word_len(rest, words);
            (n > 0).then_some((*kind, n))
        });
        return match kind {
            Some((kind, n)) => s.push(kind, n),
            None => s.push(token::NAME, name),
        };
    }
    s.push(token::ERROR, c.len_utf8());
}

/// A name, whitespace, `:` and a name (a range of plain names): whether
/// they are at the start of the text (and pushed).
fn range(s: &mut Scanner<'_, '_>, name: usize) -> bool {
    let rest = s.rest();
    let ws = space_len(&rest[name..]);
    let Some(r) = rest[name + ws..].strip_prefix(':') else {
        return false;
    };
    let n = name_len(r);
    if n == 0 {
        return false;
    }
    s.push(token::NAME, name);
    s.push(token::WHITESPACE, ws);
    s.push(token::OPERATOR, 1);
    s.push(token::NAME, n);
    true
}

/// A name (a type) before `<:` or `>:`, and maybe a type after them:
/// whether they are at the start of the text (and pushed).
fn subtype(s: &mut Scanner<'_, '_>, name: usize) -> bool {
    let rest = s.rest();
    let ws = space_len(&rest[name..]);
    let after = &rest[name + ws..];
    if !(after.starts_with("<:") || after.starts_with(">:")) {
        return false;
    }
    // With a type after the operator, any name; else one at a word
    // boundary.
    let typed = gap_then(&after[2..], 0, type_len).is_some();
    let first = rest.chars().next().is_some_and(is_word);
    if !typed && first == s.prev().is_some_and(is_word) {
        return false;
    }
    s.push(token::KEYWORD_TYPE, name);
    s.push(token::WHITESPACE, ws);
    if !sub_type(s) {
        s.push(token::OPERATOR, 2);
    }
    true
}

/// The gap (at least `min` bytes of whitespace, or of `[\s()]` for
/// `struct`) at the start of `r` and the length of what `f` finds after
/// it, the gap as long as possible: the whole gap, or up to its last
/// character that can start a name (a Unicode space, as `\u{2000}`, can).
fn gap_then(r: &str, min: usize, f: fn(&str) -> usize) -> Option<(usize, usize)> {
    gap_then_with(r, min, f, is_space)
}

fn gap_then_with(
    r: &str,
    min: usize,
    f: fn(&str) -> usize,
    gap: fn(char) -> bool,
) -> Option<(usize, usize)> {
    let g = r.find(|c| !gap(c)).unwrap_or(r.len());
    if g >= min {
        let n = f(&r[g..]);
        if n > 0 {
            return Some((g, n));
        }
    }
    let (i, _) = r[..g]
        .char_indices()
        .rev()
        .find(|&(_, c)| is_name_start(c))?;
    if i < min {
        return None;
    }
    let n = f(&r[i..]);
    (n > 0).then_some((i, n))
}

/// `<:` or `>:` at the start of the text, whitespace and a type:
/// whether they were there (and pushed).
fn sub_type(s: &mut Scanner<'_, '_>) -> bool {
    let rest = s.rest();
    let Some((ws, n)) = gap_then(&rest[2..], 0, type_len) else {
        return false;
    };
    s.push(token::OPERATOR, 2);
    s.push(token::WHITESPACE, ws);
    s.push(token::KEYWORD_TYPE, n);
    true
}

/// `where T`, `struct T`, `mutable struct T`, `abstract type T` and
/// `primitive type T` at the start of the text: whether one of them is
/// there (and pushed). The keywords need not end the name there
/// (`struct\u{2000}T`, a name with a Unicode space, is `struct T`).
fn declaration(s: &mut Scanner<'_, '_>) -> bool {
    let rest = s.rest();
    // The gap after `struct` or `type`, parentheses included, and the
    // name after it.
    let gap_name = |r: &str| gap_then_with(r, 1, name_len, |c| is_space(c) || c == '(' || c == ')');
    if let Some(r) = rest.strip_prefix("where") {
        let Some((ws, n)) = gap_then(r, 1, name_len) else {
            return false;
        };
        s.push(token::KEYWORD, 5);
        s.push(token::WHITESPACE, ws);
        s.push(token::KEYWORD_TYPE, n);
        return true;
    }
    if let Some(r) = rest.strip_prefix("struct") {
        let Some((gap, n)) = gap_name(r) else {
            return false;
        };
        s.push(token::KEYWORD, 6);
        s.push(token::TEXT, gap);
        s.push(token::KEYWORD_TYPE, n);
        return true;
    }
    for (first, second) in [
        ("mutable", "struct"),
        ("abstract", "type"),
        ("primitive", "type"),
    ] {
        let Some(r) = rest.strip_prefix(first) else {
            continue;
        };
        let ws = r.find(|c| c != ' ' && c != '\t').unwrap_or(r.len());
        let Some(r2) = r[ws..].strip_prefix(second) else {
            return false;
        };
        let Some((gap, n)) = (ws > 0).then(|| gap_name(r2)).flatten() else {
            return false;
        };
        s.push(token::KEYWORD, first.len());
        s.push(token::WHITESPACE, ws);
        s.push(token::KEYWORD, second.len());
        s.push(token::TEXT, gap);
        s.push(token::KEYWORD_TYPE, n);
        return true;
    }
    false
}

/// A `#= =#` comment, after its `#=`.
fn comment(s: &mut Scanner<'_, '_>, stack: &mut Vec<State>) {
    if s.starts_with("#=") {
        s.push(token::COMMENT_MULTILINE, 2);
        stack.push(State::Comment);
    } else if s.starts_with("=#") {
        s.push(token::COMMENT_MULTILINE, 2);
        stack.pop();
    } else {
        let n = s.peek().map_or(1, char::len_utf8);
        s.push(token::COMMENT_MULTILINE, n);
    }
}

/// Opens the string at the start of the text, after its prefix.
fn open_string(s: &mut Scanner<'_, '_>, stack: &mut Vec<State>, prefix: &str) {
    let rest = s.rest();
    let triple = rest.starts_with("\"\"\"") || rest.starts_with("```");
    let cmd = rest.starts_with('`');
    let kind = match (prefix, cmd, triple) {
        (_, true, false) => Str::Cmd,
        (_, true, true) => Str::CmdTriple,
        ("r", false, false) => Str::Regex,
        ("r", false, true) => Str::RegexTriple,
        ("raw", false, false) => Str::Raw,
        ("raw", false, true) => Str::RawTriple,
        (_, false, false) => Str::Plain,
        (_, false, true) => Str::PlainTriple,
    };
    let kind_tok = match kind {
        Str::Cmd | Str::CmdTriple => token::STRING_BACKTICK,
        Str::Regex | Str::RegexTriple => token::STRING_REGEX,
        _ => token::STRING,
    };
    s.push(kind_tok, if triple { 3 } else { 1 });
    stack.push(State::Str(kind));
}

/// One token of a string.
fn string(s: &mut Scanner<'_, '_>, stack: &mut Vec<State>, kind: Str) {
    let rest = s.rest();
    let (body, close) = match kind {
        Str::Plain | Str::Raw => (token::STRING, "\""),
        Str::PlainTriple | Str::RawTriple => (token::STRING, "\"\"\""),
        Str::Cmd => (token::STRING_BACKTICK, "`"),
        Str::CmdTriple => (token::STRING_BACKTICK, "```"),
        Str::Regex => (token::STRING_REGEX, "\""),
        Str::RegexTriple => (token::STRING_REGEX, "\"\"\""),
    };
    if rest.starts_with(close) {
        s.push(body, close.len());
        stack.pop();
        let r = s.rest();
        let n = match kind {
            Str::Raw | Str::RawTriple => 0,
            Str::Regex | Str::RegexTriple => r
                .find(|c| !matches!(c, 'i' | 'm' | 's' | 'x' | 'a'))
                .unwrap_or(r.len()),
            // A name or digits.
            _ => match name_len(r) {
                0 => r.find(|c| !is_digit(c)).unwrap_or(r.len()),
                n => n,
            },
        };
        s.push(token::STRING_AFFIX, n);
        return;
    }
    let b = rest.as_bytes();
    match kind {
        Str::Regex => {
            if rest.starts_with("\\\"") {
                s.push(body, 2);
            } else if b[0] == b'\\' {
                s.push(token::ERROR, 1);
            } else {
                let n = rest.find(['\\', '"']).unwrap_or(rest.len());
                s.push(body, n);
            }
        }
        Str::RegexTriple => {
            if b[0] == b'"' {
                s.push(token::ERROR, 1);
            } else {
                let n = rest.find('"').unwrap_or(rest.len());
                s.push(body, n);
            }
        }
        Str::Raw => {
            if rest.starts_with("\\\"") {
                s.push(token::STRING_ESCAPE, 2);
            } else {
                // Characters but `"`, a `\` with the next one but `"`.
                let mut i = 0;
                let mut chars = rest.chars().peekable();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some(d) if d != '"' => i += 1 + d.len_utf8(),
                            _ => break,
                        },
                        _ => i += c.len_utf8(),
                    }
                }
                if i == 0 {
                    s.push(token::ERROR, 1);
                } else {
                    s.push(body, i);
                }
            }
        }
        Str::RawTriple => {
            // Characters but `"`, a `"` with the two next ones if they are
            // not `"` (observed).
            let mut i = 0;
            let mut chars = rest.chars();
            while let Some(c) = chars.next() {
                if c != '"' {
                    i += c.len_utf8();
                    continue;
                }
                let mut two = chars.clone();
                match (two.next(), two.next()) {
                    (Some(d), Some(e)) if d != '"' && e != '"' => {
                        i += 1 + d.len_utf8() + e.len_utf8();
                        chars = two;
                    }
                    _ => break,
                }
            }
            if i == 0 {
                s.push(token::ERROR, 1);
            } else {
                s.push(body, i);
            }
        }
        Str::Plain | Str::PlainTriple | Str::Cmd | Str::CmdTriple => {
            let cmd = matches!(kind, Str::Cmd | Str::CmdTriple);
            let quote = if cmd { b'`' } else { b'"' };
            match b[0] {
                b'\\' => {
                    let n = if cmd {
                        // `` \` `` only in single backquotes.
                        usize::from(
                            b.get(1) == Some(&b'$')
                                || (kind == Str::Cmd && b.get(1) == Some(&b'`')),
                        )
                    } else {
                        escape_len(&rest[1..])
                    };
                    if n > 0 {
                        s.push(token::STRING_ESCAPE, 1 + n);
                    } else {
                        s.push(body, 1);
                    }
                }
                b'$' => {
                    if rest[1..].starts_with('(') {
                        s.push(token::STRING_INTERPOL, 1);
                        s.push(token::PUNCTUATION, 1);
                        stack.push(State::Interp);
                    } else {
                        let n = name_len(&rest[1..]);
                        let kind = if n > 0 { token::STRING_INTERPOL } else { body };
                        s.push(kind, 1 + n);
                    }
                }
                c if c == quote => s.push(body, 1),
                b'%' if !cmd => {
                    let n = if kind == Str::Plain {
                        format_len(rest)
                    } else {
                        0
                    };
                    if n > 0 {
                        s.push(token::STRING_INTERPOL, n);
                    } else {
                        s.push(body, 1);
                    }
                }
                _ => {
                    let n = rest
                        .find(|c| c == '\\' || c == '$' || c == quote as char || (c == '%' && !cmd))
                        .unwrap_or(rest.len());
                    s.push(body, n);
                }
            }
        }
    }
}

/// The length of the `printf` format at the start of `s` (its `%`), 0 if
/// none: flags, width, precision, `h`, `l` or `L`, conversion.
fn format_len(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 1 + b[1..].iter().take_while(|c| b"-#0 +".contains(c)).count();
    let count = |i: usize| match b.get(i) {
        Some(b'*') => 1,
        _ => b[i..].iter().take_while(|c| c.is_ascii_digit()).count(),
    };
    i += count(i);
    if b.get(i) == Some(&b'.') {
        let n = count(i + 1);
        if n == 0 {
            return 0;
        }
        i += 1 + n;
    }
    if matches!(b.get(i), Some(b'h' | b'l' | b'L')) {
        i += 1;
    }
    match b.get(i) {
        Some(c) if b"cdefgiorsuxEFGX%".contains(c) => i + 1,
        _ => 0,
    }
}

/// The length of the escape after a `\` in a string (0 if none).
fn escape_len(s: &str) -> usize {
    match s.chars().next() {
        Some('"' | '\'' | '\\' | '$' | 'n' | 'r' | 't' | 'b' | 'f' | 'a' | 'v') => 1,
        Some('x' | 'u' | 'U') => {
            let n = s[1..]
                .find(|c: char| !c.is_ascii_hexdigit())
                .unwrap_or(s.len() - 1);
            if n > 0 { 1 + n } else { 0 }
        }
        Some(c) if is_digit(c) => s.find(|c| !is_digit(c)).unwrap_or(s.len()),
        _ => 0,
    }
}

/// The length of the character literal at the start of `s` (its `'`).
fn char_len(s: &str) -> Option<usize> {
    let r = &s[1..];
    let closes = |n: usize| r[n..].starts_with('\'').then_some(n + 2);
    let mut ch = r.chars();
    match ch.next()? {
        '\\' => {
            let c = ch.next()?;
            if c == '\n' {
                return None;
            }
            // `\x`, `\u`, `\U` and octal escapes, with up to so many
            // digits; else `\` and any character.
            let max = match c {
                'x' => 3,
                'u' => 4,
                'U' => 6,
                _ => 0,
            };
            if max > 0 {
                let n = r[2..].bytes().take_while(u8::is_ascii_hexdigit).count();
                if (1..=max).contains(&n)
                    && let Some(len) = closes(2 + n)
                {
                    return Some(len);
                }
            }
            if ('0'..='7').contains(&c) {
                let n = r[1..]
                    .bytes()
                    .take_while(|b| (b'0'..=b'7').contains(b))
                    .count();
                if n <= 3
                    && let Some(len) = closes(1 + n)
                {
                    return Some(len);
                }
            }
            closes(1 + c.len_utf8())
        }
        '\'' | '\n' => None,
        c => closes(c.len_utf8()),
    }
}

/// The length of a run of digits with single `_` between them, at the
/// start of `s`, for digits `f`.
fn digits(s: &str, f: impl Fn(char) -> bool) -> usize {
    let mut i = 0;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if f(c) {
            i += c.len_utf8();
        } else if c == '_' && i > 0 && chars.peek().is_some_and(|&d| f(d)) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// The length of an exponent (`e-3`, `f0`) at the start of `s`.
fn exponent(s: &str, marks: &[u8]) -> usize {
    let b = s.as_bytes();
    if !b.first().is_some_and(|c| marks.contains(c)) {
        return 0;
    }
    let sign = usize::from(matches!(b.get(1), Some(b'+' | b'-')));
    let d = b[1 + sign..]
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    if d == 0 { 0 } else { 1 + sign + d }
}

/// The type and length of the number at the start of `s`.
fn number(s: &str) -> Option<(Tok, usize)> {
    let b = s.as_bytes();
    // Decimal digits of any script, but the first one of a number.
    let dec = is_digit;
    let hex = |c: char| c.is_ascii_hexdigit();
    if b.len() > 2 && b[0] == b'0' {
        let (f, kind): (&dyn Fn(char) -> bool, Tok) = match b[1] {
            b'x' => (&hex, token::NUMBER_HEX),
            b'b' => (&|c| c == '0' || c == '1', token::NUMBER_BIN),
            b'o' => (&|c| ('0'..='7').contains(&c), token::NUMBER_OCT),
            _ => (&dec, ""),
        };
        if !kind.is_empty() {
            let n = digits(&s[2..], f);
            if n > 0 {
                if b[1] == b'x' {
                    // Hexadecimal floats.
                    let mut m = 2 + n;
                    if b.get(m) == Some(&b'.') {
                        m += 1 + digits(&s[m + 1..], hex);
                    }
                    let e = exponent(&s[m..], b"p");
                    if e > 0 {
                        return Some((token::NUMBER_FLOAT, m + e));
                    }
                }
                return Some((kind, 2 + n));
            }
        }
    }
    let int = if b.first().is_some_and(u8::is_ascii_digit) {
        digits(s, dec)
    } else {
        0
    };
    if b.get(int) == Some(&b'.') {
        let frac = digits(&s[int + 1..], dec);
        if frac > 0 {
            let m = int + 1 + frac;
            return Some((token::NUMBER_FLOAT, m + exponent(&s[m..], b"eEf")));
        }
        if int > 0 && b.get(int + 1) != Some(&b'.') {
            let m = int + 1;
            return Some((token::NUMBER_FLOAT, m + exponent(&s[m..], b"eEf")));
        }
    }
    if int == 0 {
        return None;
    }
    let e = exponent(&s[int..], b"eEf");
    if e > 0 {
        return Some((token::NUMBER_FLOAT, int + e));
    }
    Some((token::NUMBER_INTEGER, int))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(code: &str) -> Vec<(Tok, String)> {
        let mut out = Vec::new();
        lex(code, &mut out);
        out.into_iter()
            .map(|t| (t.kind, t.text.into_owned()))
            .collect()
    }

    #[test]
    fn numbers() {
        assert_eq!(number("1_000"), Some((token::NUMBER_INTEGER, 5)));
        assert_eq!(number("0x1.8p3"), Some((token::NUMBER_FLOAT, 7)));
        assert_eq!(number("1..2"), Some((token::NUMBER_INTEGER, 1)));
        assert_eq!(number("1.e5"), Some((token::NUMBER_FLOAT, 4)));
        assert_eq!(number("1e1_0"), Some((token::NUMBER_FLOAT, 3)));
    }

    #[test]
    fn types() {
        let t = kinds("x::Int :y");
        assert_eq!(t[2], (token::NAME, "Int".to_owned()));
        let t = kinds("Foo{T}");
        assert!(t.iter().all(|(k, _)| *k != token::NAME));
    }

    #[test]
    fn operators() {
        assert_eq!(operator_len(".+₁ "), ".+₁".len());
        assert_eq!(operator_len(".&& "), 2);
        assert_eq!(operator_len("...₁"), 3);
        assert_eq!(operator_len("÷= "), "÷=".len());
    }

    #[test]
    fn linear() {
        let start = std::time::Instant::now();
        let long = [
            // Unclosed comments and strings, nested.
            "#=".repeat(50_000) + &"\"$(".repeat(20_000),
            "{".repeat(50_000) + &"raw\"\"\"\"a".repeat(20_000),
            // Long names, gaps and runs of Unicode spaces.
            "a".repeat(100_000) + &" ".repeat(100_000) + "<:" + &" ".repeat(100_000) + "(",
            "struct".to_owned() + &"\u{2000}".repeat(100_000) + "^",
            "x::".repeat(30_000) + &"a!".repeat(30_000),
            "<: \u{2000}".repeat(30_000) + &"where ".repeat(30_000),
            "'".repeat(100_000) + &"x'".repeat(50_000),
        ];
        for code in long {
            let mut out = Vec::new();
            lex(&code, &mut out);
            assert_eq!(out.iter().map(|t| t.text.len()).sum::<usize>(), code.len());
        }
        assert!(start.elapsed().as_secs() < 20);
    }
}
