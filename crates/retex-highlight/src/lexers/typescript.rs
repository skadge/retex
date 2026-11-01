//! Pygments' `typescript` lexer: its `javascript` lexer (see
//! `javascript.rs`) after rules of its own, as observed with
//! `tools/minted/tok.py`. In this order:
//!
//! * Words: `boolean`, `number` and `string` are `k+kt`; `abstract`,
//!   `implements`, `private`, `protected`, `public` and `readonly` plain
//!   keywords, and `enum`, `interface` and `override` declarations, after
//!   which a regular expression may follow; `declare` and `type` are
//!   reserved words. The others are JavaScript's.
//! * `module` followed by a run of letters, digits, `_`, `$`, `.` and `?`
//!   (even without a space between: `moduleName` is `module` and `Name`)
//!   is `k+kr` and `n+nx`; a regular expression may follow.
//! * `name: Type`: such a run, then `:` (whitespace around it allowed,
//!   newlines too), then another run, are `n+nx`, `o` and `k+kt`,
//!   wherever they are: `{a: 1}` makes `1` a type, `case 1: x` makes `1`
//!   a name and `x` a type, `a ? b : c` makes `c` a type, `if: x` makes
//!   `if` a name, but `string: x` is the type `string`, `:` and a name.
//!   No regular expression may follow.
//! * `@` and a name is a decorator, `k+kd`.

use crate::Token;
use crate::token::{self, Tok};

use super::javascript::lex_dialect;

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    lex_dialect(code, out, Some(ts_word));
}

/// The words of the `typescript` lexer that are not JavaScript's, or of
/// another type (see [`Words`](super::javascript::Words)).
pub(super) fn ts_word(w: &str, after_word: bool) -> Option<(Tok, bool)> {
    if after_word && matches!(w, "declare" | "type" | "boolean" | "number" | "string") {
        return None;
    }
    Some(match w {
        "abstract" | "implements" | "private" | "protected" | "public" | "readonly" => {
            (token::KEYWORD, true)
        }
        "enum" | "interface" | "override" => (token::KEYWORD_DECLARATION, true),
        "declare" | "type" => (token::KEYWORD_RESERVED, false),
        "boolean" | "number" | "string" => (token::KEYWORD_TYPE, false),
        _ => return None,
    })
}
