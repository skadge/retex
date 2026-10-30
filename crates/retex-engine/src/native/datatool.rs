//! datatool's `\__datatool_if_starts_or_ends_with:nnTF` (datatool-base
//! 3.x), which datatool runs for every currency it knows, on every value
//! it parses:
//!
//! ```tex
//! \prg_new_conditional:Npnn \__datatool_if_starts_or_ends_with:nn #1 #2
//!  { T, F, TF}
//!  {
//!    \tl_clear:N \l__datatool_prefix_tl
//!    \tl_clear:N \l__datatool_suffix_tl
//!    \tl_if_eq:nnTF { #1 } { #2 }
//!     { \tl_set:Nn \l__datatool_prefix_tl { #2 } \prg_return_true: }
//!     {
//!      \int_set:Nn \l__datatool_prefix_int { \tl_count:n { #2 } }
//!      \int_set:Nn \l__datatool_suffix_int { \tl_count:n { #1 } }
//!      \int_compare:nNnTF { \l__datatool_suffix_int } > { \l__datatool_prefix_int }
//!       { …#1's first items equal to #2: prefix #2, suffix the rest…
//!         …else #1's last items equal to #2: prefix #2, suffix the start… }
//!       { \prg_return_false: }
//!     }
//!  }
//! ```
//!
//! An item is what `\tl_count:n` counts: a token other than a space, or a
//! brace group. `\tl_range:nnn` gives the items from the first to the
//! last asked for, with the spaces between them (not those around them),
//! each group in braces again: the slice of the list from the first item
//! to the last. `\tl_if_eq:nnTF` compares in a group, so it changes
//! nothing.
//!
//! The native implementation makes the same local assignments (`\let`
//! of the two token lists to `\c_empty_tl`, then the two integers, the
//! subtraction, the token lists), reads the true and false branches that
//! follow the macro (the TF form ends with `\use_i:nn` or `\use_ii:nn`),
//! and puts the chosen one back into the input. It declines for
//! arguments with macro parameter characters, spaces other than
//! character 32, braces other than `{` and `}` (which `\tl_range:nnn`
//! would turn into these), and expl3's own scan marks and quarks; with
//! `\globaldefs` or a pending `\afterassignment`; when the branches are
//! not in token lists on top of the input stack; and when the macros the
//! code runs or its variables have other definitions.

use std::cell::RefCell;
use std::rc::Rc;

use super::Native;
use super::deps::{self, Deps};
use crate::Engine;
use crate::cmd::Cmd;
use crate::eqtb::{Loc, Meaning, Val};
use crate::primitives_gen::assign_int as ip;
use crate::scan::REG_OFFSET;
use crate::token::{Macro, Token, TokenList};

/// `\__datatool_if_starts_or_ends_with:nnTF` of datatool 3.x.
pub(super) const IF_STARTS_OR_ENDS_WITH: Native = Native {
    name: "__datatool_if_starts_or_ends_with:nnTF",
    fingerprints: &[(145, 0x7b80_1562_2ca7_895b)],
    executes: true,
    run,
};

const NAMES: &[&str] = &[
    "tl_clear:N",
    "c_empty_tl",
    "tl_if_eq:nnTF",
    "tl_if_eq:enTF",
    "tl_set:Nn",
    "tl_set:Ne",
    "int_set:Nn",
    "int_sub:Nn",
    "int_compare:nNnTF",
    "tl_count:n",
    "tl_range:nnn",
    "c_one_int",
    "tl_map_function:nN",
    "__tl_map_function:Nnnnnnnnn",
    "__tl_map_function_end:w",
    "__tl_count:n",
    "__tl_range:Nnnn",
    "__tl_range:nnnNn",
    "__tl_range:nnNn",
    "__tl_range:w",
    "__tl_range_skip:w",
    "__tl_range_skip_spaces:n",
    "__tl_range_collect:nn",
    "__tl_range_collect:ff",
    "__tl_range_collect_space:nw",
    "__tl_range_collect_N:nN",
    "__tl_range_collect_group:nn",
    "__tl_range_normalize:nn",
    "tl_head:n",
    "tl_head:f",
    "__tl_head_aux:n",
    "tl_if_head_is_space:nTF",
    "tl_if_head_is_N_type:nTF",
    "__prg_TF_true:w",
    "use_i:nn",
    "use_ii:nn",
];

const KNOWN: &[u64] = &[0x720a_6847_c5fe_119c];

thread_local! {
    static DEPS: RefCell<Deps> =
        RefCell::new(Deps::new("datatool starts or ends with", NAMES, KNOWN));
}

fn why(reason: &str) -> bool {
    if super::debug() {
        eprintln!("[native] __datatool_if_starts_or_ends_with:nnTF declines ({reason})");
    }
    false
}

/// The items of `t`, as ranges of `t` (a group with its braces), or
/// `None` for a list the native implementation declines.
fn items(e: &Engine, t: &[Token]) -> Option<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (k, &tok) in t.iter().enumerate() {
        if tok.is_cs() {
            let name = e.hash.name(tok.cs_id());
            if name.starts_with(b"s__") || name.starts_with(b"q__") || name.starts_with(b"__tl_") {
                return None;
            }
            if depth == 0 {
                out.push((k, k + 1));
            }
            continue;
        }
        let c = tok.cmd_code();
        if c == Cmd::MacParam as u32 || c == Cmd::CarRet as u32 {
            return None;
        }
        if c == Cmd::Spacer as u32 {
            if tok.chr() != u32::from(b' ') {
                return None;
            }
            continue;
        }
        if c == Cmd::LeftBrace as u32 {
            if tok.chr() != u32::from(b'{') {
                return None;
            }
            if depth == 0 {
                start = k;
            }
            depth += 1;
            continue;
        }
        if c == Cmd::RightBrace as u32 {
            if tok.chr() != u32::from(b'}') {
                return None;
            }
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                out.push((start, k + 1));
            }
            continue;
        }
        if depth == 0 {
            out.push((k, k + 1));
        }
    }
    (depth == 0).then_some(out)
}

/// `\tl_range:nnn {t} {i} {j}` for `0 < i`, `0 < j` (the items of `t`
/// from `i` to `j`, with the spaces between them).
fn range<'a>(t: &'a [Token], items: &[(usize, usize)], i: usize, j: usize) -> &'a [Token] {
    let n = items.len();
    let (s, e) = ((i - 1).min(n), j.min(n));
    if e <= s {
        return &[];
    }
    &t[items[s].0..items[e - 1].1]
}

fn macro_meaning(body: &[Token]) -> Meaning {
    let mut t = Vec::with_capacity(body.len() + 1);
    t.push(Token::END_MATCH);
    t.extend_from_slice(body);
    Meaning {
        cmd: Cmd::Call,
        chr: 0,
        mac: Some(Rc::new(Macro::new(false, Rc::from(t)))),
    }
}

/// The `\count` register of integer variable `name`.
fn count_register(e: &Engine, name: &[u8]) -> Option<u32> {
    let m = e.eqtb.meaning(e.hash.lookup(name)?);
    (m.cmd == Cmd::AssignInt && m.chr >= REG_OFFSET).then(|| m.chr - REG_OFFSET)
}

fn run(e: &mut Engine, args: &[TokenList]) -> bool {
    if e.eqtb.int(ip::GLOBALDEFS) != 0 || e.after_token.0 != 0 {
        return why("globaldefs or afterassignment");
    }
    if !DEPS.with(|d| d.borrow_mut().check(e)) {
        return why("dependencies");
    }
    let (a, b) = (&args[0][..], &args[1][..]);
    let (Some(ia), Some(ib)) = (items(e, a), items(e, b)) else {
        return why("arguments");
    };
    let lookup = |n: &[u8]| e.hash.lookup(n);
    let (Some(prefix), Some(suffix), Some(empty)) = (
        lookup(b"l__datatool_prefix_tl"),
        lookup(b"l__datatool_suffix_tl"),
        lookup(b"c_empty_tl"),
    ) else {
        return why("variables");
    };
    let (Some(prefix_int), Some(suffix_int)) = (
        count_register(e, b"l__datatool_prefix_int"),
        count_register(e, b"l__datatool_suffix_int"),
    ) else {
        return why("integer variables");
    };
    let Some(mut f) = e.native_following_subst() else {
        return why("input");
    };
    let mut i = 0;
    let (Some(yes), Some(no)) = (
        deps::read_arg(e, &mut f, &mut i),
        deps::read_arg(e, &mut f, &mut i),
    ) else {
        return why("branches");
    };
    if f.count(e, i).is_none() {
        return why("branches inside a parameter");
    }
    // What the code finds: whether it returns true, the suffix it finds,
    // whether it sets the integers and subtracts.
    let (p, s) = (ib.len(), ia.len());
    let mut ints = false;
    let mut sub = false;
    let mut found: Option<&[Token]> = None;
    let result = if a == b {
        true
    } else {
        ints = true;
        if s > p {
            if range(a, &ia, 1, p) == b {
                found = Some(range(a, &ia, p + 1, s));
                true
            } else {
                sub = true;
                if range(a, &ia, s - p + 1, s) == b {
                    found = Some(range(a, &ia, 1, s - p));
                    true
                } else {
                    false
                }
            }
        } else {
            false
        }
    };
    // Commit.
    e.native_consume(&f, i);
    let em = e.eqtb.meaning(empty).clone();
    e.eq_define(Loc::Cs(prefix), Val::Meaning(em.clone()));
    e.eq_define(Loc::Cs(suffix), Val::Meaning(em));
    if ints {
        e.eq_define(Loc::Count(prefix_int), Val::Int(p as i64));
        e.eq_define(Loc::Count(suffix_int), Val::Int(s as i64));
        if sub {
            e.eq_define(Loc::Count(suffix_int), Val::Int((s - p) as i64));
        }
    }
    if result {
        e.eq_define(Loc::Cs(prefix), Val::Meaning(macro_meaning(b)));
        if let Some(rest) = found {
            e.eq_define(Loc::Cs(suffix), Val::Meaning(macro_meaning(rest)));
        }
    }
    e.native_insert(if result { yes } else { no });
    if super::debug() {
        eprintln!("[native] __datatool_if_starts_or_ends_with:nnTF native");
    }
    true
}
