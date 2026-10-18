//! expl3's `\__tl_trim_spaces:nn` (behind `\tl_trim_spaces:n`,
//! `\tl_trim_spaces_apply:nN`, l3clist and l3keyval):
//!
//! ```tex
//! \cs_new:Npn \__tl_trim_spaces:nn #1#2
//!   {
//!     \__tl_trim_spaces_auxi:w
//!       \__tl_trim_mark: #2 \s__tl_nil
//!       \__tl_trim_mark: \__tl_trim_spaces_auxi:w
//!       \__tl_trim_mark: ~
//!       \__tl_trim_mark: \__tl_trim_spaces_auxii:w
//!     {#1}
//!   }
//! ```
//!
//! The auxiliaries remove the leading and the trailing explicit space
//! tokens (character code 32, category 10) of `#2` and finally leave
//! `#1{\__tl_trim_mark:<trimmed>}` (the mark keeps a braced group from
//! losing its braces as a delimited argument, and expands to nothing when
//! `#1` expands the group's first token). The native implementation leaves
//! the same tokens at once. It declines when `#2` contains the markers the
//! auxiliaries delimit their arguments with, and when the auxiliaries have
//! other definitions.

use std::cell::RefCell;

use super::Native;
use super::deps::Deps;
use crate::Engine;
use crate::token::{Token, TokenList};

/// `\__tl_trim_spaces:nn` of expl3 2025 and later.
pub(super) const TRIM_SPACES: Native = Native {
    name: "__tl_trim_spaces:nn",
    fingerprints: &[(16, 0x8450_0cf1_5dbc_0126)],
    executes: false,
    run: run_trim,
};

const NAMES: &[&str] = &[
    "__tl_trim_spaces_auxi:w",
    "__tl_trim_spaces_auxii:w",
    "__tl_trim_spaces_auxiii:w",
    "__tl_trim_spaces_auxiv:w",
    "__tl_trim_mark:",
    "s__tl_nil",
];

const KNOWN: &[u64] = &[0x101c_e402_7c72_cb09];

thread_local! {
    static DEPS: RefCell<Deps> = RefCell::new(Deps::new("trim_spaces", NAMES, KNOWN));
}

fn run_trim(e: &mut Engine, args: &[TokenList]) -> bool {
    if !DEPS.with(|d| d.borrow_mut().check(e)) {
        return false;
    }
    let mut markers = Vec::with_capacity(NAMES.len());
    for n in NAMES {
        let Some(cs) = e.hash.lookup(n.as_bytes()) else {
            return false;
        };
        markers.push(Token::cs(cs));
    }
    let tl = &args[1];
    if tl.iter().any(|t| markers.contains(t)) {
        return false;
    }
    let start = tl
        .iter()
        .position(|&t| t != Token::SPACE)
        .unwrap_or(tl.len());
    let end = tl
        .iter()
        .rposition(|&t| t != Token::SPACE)
        .map_or(start, |i| i + 1);
    let mut out = Vec::with_capacity(args[0].len() + end - start + 3);
    out.extend_from_slice(&args[0]);
    out.push(Token::LEFT_BRACE);
    out.push(markers[4]);
    out.extend_from_slice(&tl[start..end]);
    out.push(Token::RIGHT_BRACE);
    e.native_insert(out);
    true
}
