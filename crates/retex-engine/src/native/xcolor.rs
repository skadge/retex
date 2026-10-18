//! xcolor's `\colorlet` (xcolor.sty v3.02), for its most frequent form:
//! `\colorlet{<name>}{<color>}` where `<color>` names an existing colour
//! (no colour expression, no model, no type). Beamer re-sets its colours
//! this way tens of thousands of times in a deck.
//!
//! `\colorlet` parses its optional arguments and calls
//! `\XC@col@rlet[#1]#2[#3]#4`, whose TeX code, in this case:
//! - in a group, `\edef`s and sanitizes the name and the colour
//!   (`\XC@edef`), finds with `\XC@info` that the colour is a plain name
//!   (no `>`, `:`, `!`, no leading `-`, not `.`), logs nothing
//!   (`\XC@logdef`, `\XC@tracing` at most 1), checks that the colour is
//!   defined (`\@ifundefinedcolor`), and defines `\@@tmp` as
//!   `\XC@let@cc{\color@<name>}{\color@<colour>}`, prefixed with
//!   `\global` if `\ifglobalcolors` or `\xglobal@` is `\global`;
//! - after the group, runs `\@@tmp` (a `\let` of the two `\csname`s) and
//!   `\xglobal@stop` (`\let\xglobal@\@empty`).
//!
//! The native implementation makes those two assignments and sets
//! `\lastnamedcs` to the colour's macro, as the last `\csname` does. It
//! declines (changing nothing) for every other form, for names that do not
//! expand to plain text with [`deps::edef`], for an undefined colour
//! (xcolor's error or warning), when tracing colours, with `\globaldefs`
//! or a pending `\afterassignment`, and when one of the macros the TeX code
//! runs has a different definition.

use std::cell::RefCell;

use super::Native;
use super::deps::{self, Deps};
use crate::Engine;
use crate::cmd::Cmd;
use crate::eqtb::{Loc, Val};
use crate::primitives_gen::assign_int as ip;
use crate::token::TokenList;

/// `\XC@col@rlet`.
pub(super) const COL_RLET: Native = Native {
    name: "XC@col@rlet",
    fingerprints: &[(120, 0xa186_489d_731c_f3fe)],
    executes: true,
    run,
};

const NAMES: &[&str] = &[
    "XC@edef",
    "XC@sdef",
    "XC@info",
    "XC@logdef",
    "XC@c@l@rlet",
    "@ifundefinedcolor",
    "@ifundefined",
    "@ifundefin@d@i",
    "XC@let@cc",
    "XC@let@Nc",
    "xglobal@stop",
    "@onelevel@sanitize",
    "strip@prefix",
    "aftergroupdef",
    "in@",
    "@car",
    "@backslashchar",
    "@empty",
    "@secondoffive",
    "XC@@tstfalse",
    "XC@@tsttrue",
    "c@lor@error",
    "@ne",
    "@firstoftwo",
    "@secondoftwo",
    "begingroup",
    "endgroup",
    "edef",
    "def",
    "let",
    "ifx",
    "ifnum",
    "in@true",
    "in@false",
    "if",
    "else",
    "fi",
    "relax",
    "expandafter",
    "noexpand",
    "csname",
    "endcsname",
    "ifcsname",
    "lastnamedcs",
    "string",
    "meaning",
    "catcode",
    "global",
    "extractcolorspec",
];

const KNOWN: &[u64] = &[0x0ea0_408a_a021_2562];

thread_local! {
    static DEPS: RefCell<Deps> = RefCell::new(Deps::new("xcolor", NAMES, KNOWN));
}

fn why(reason: &str) -> bool {
    if super::debug() {
        eprintln!("[native] XC@col@rlet declines ({reason})");
    }
    false
}

fn run(e: &mut Engine, args: &[TokenList]) -> bool {
    if e.eqtb.int(ip::GLOBALDEFS) != 0 || e.after_token.0 != 0 {
        return false;
    }
    if !args[0].is_empty() || !args[2].is_empty() {
        return why("type or model");
    }
    if !DEPS.with(|d| d.borrow_mut().check(e)) {
        return why("dependencies");
    }
    let lookup = |n: &[u8]| e.hash.lookup(n);
    let (Some(tracing), Some(globalcolors), Some(xglobal), Some(empty), Some(global)) = (
        lookup(b"XC@tracing"),
        lookup(b"ifglobalcolors"),
        lookup(b"xglobal@"),
        lookup(b"@empty"),
        lookup(b"global"),
    ) else {
        return false;
    };
    // \XC@tracing: at most 1 (\XC@logdef is silent).
    match deps::plain_body(e, tracing).and_then(deps::sanitized) {
        Some(t) if t == b"0" || t == b"1" => {}
        _ => return why("tracing"),
    }
    let gm = e.eqtb.meaning(globalcolors);
    let global_colors = match (gm.cmd, gm.chr) {
        (Cmd::IfTest, 14) => true,
        (Cmd::IfTest, 15) => false,
        _ => return why("ifglobalcolors"),
    };
    let xm = e.eqtb.meaning(xglobal);
    let xglobal_is_global = if xm.same_as(e.eqtb.meaning(empty)) {
        false
    } else if xm.same_as(e.eqtb.meaning(global)) && xm.cmd == Cmd::Prefix && xm.chr == 4 {
        true
    } else {
        return why("xglobal@");
    };
    // The name and the colour, \edef'd and sanitized.
    let text = |k: usize| deps::edef(e, &args[k]).and_then(|t| deps::sanitized(&t));
    let (Some(name), Some(color)) = (text(1), text(3)) else {
        return why("expansion");
    };
    // \XC@info: a plain colour name.
    if color.is_empty()
        || color[0] == b'-'
        || color.iter().any(|c| b">:!/".contains(c))
        || color == b"."
        || color[0] == b' '
    {
        if super::debug() {
            eprintln!(
                "[native] XC@col@rlet: [{}] [{}]",
                String::from_utf8_lossy(&name),
                String::from_utf8_lossy(&color)
            );
        }
        return why("not a plain colour name");
    }
    // \@ifundefinedcolor: \color@<colour> must exist and not be \relax.
    let mut cname = b"\\color@".to_vec();
    cname.extend_from_slice(&color);
    let Some(ccs) = lookup(&cname) else {
        return why("undefined colour");
    };
    let relax = lookup(b"relax").map(|r| e.eqtb.meaning(r).clone());
    let cm = e.eqtb.meaning(ccs).clone();
    if relax.is_none_or(|r| deps::absent(&cm, &r)) {
        return why("undefined colour");
    }
    let mut nname = b"\\color@".to_vec();
    nname.extend_from_slice(&name);
    // Commit.
    let ncs = e.hash.lookup_or_insert(&nname);
    let global = global_colors || xglobal_is_global;
    e.define(global, Loc::Cs(ncs), Val::Meaning(cm));
    let em = e.eqtb.meaning(empty).clone();
    e.eq_define(Loc::Cs(xglobal), Val::Meaning(em));
    e.last_cs_name = ccs;
    if super::debug() {
        eprintln!("[native] XC@col@rlet native");
    }
    true
}
