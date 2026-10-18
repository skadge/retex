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
use std::rc::Rc;

use super::Native;
use super::deps::{self, Deps};
use crate::Engine;
use crate::cmd::Cmd;
use crate::eqtb::{Loc, Meaning, Val};
use crate::hash::CsId;
use crate::primitives_gen::assign_int as ip;
use crate::token::{Macro, Token, TokenList};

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
    decline::<()>(reason).is_some()
}

fn decline<T>(reason: &str) -> Option<T> {
    if super::debug() {
        eprintln!("[native] XC@col@rlet declines ({reason})");
    }
    None
}

/// The assignments of a plain `\colorlet`.
struct Plan {
    name: Vec<u8>,
    meaning: Meaning,
    global: bool,
    color_cs: CsId,
    xglobal: CsId,
    empty: Meaning,
}

fn run(e: &mut Engine, args: &[TokenList]) -> bool {
    if !args[0].is_empty() || !args[2].is_empty() {
        return why("type or model");
    }
    match plan(e, &args[1], &args[3]) {
        Some(p) => {
            commit(e, p);
            true
        }
        None => false,
    }
}

/// What `\XC@col@rlet[]{name}[]{color}` would do, or `None` to decline.
fn plan(e: &Engine, name: &[Token], color: &[Token]) -> Option<Plan> {
    if e.eqtb.int(ip::GLOBALDEFS) != 0 || e.after_token.0 != 0 {
        return None;
    }
    if !DEPS.with(|d| d.borrow_mut().check(e)) {
        return decline("dependencies");
    }
    let lookup = |n: &[u8]| e.hash.lookup(n);
    let (Some(tracing), Some(globalcolors), Some(xglobal), Some(empty), Some(global)) = (
        lookup(b"XC@tracing"),
        lookup(b"ifglobalcolors"),
        lookup(b"xglobal@"),
        lookup(b"@empty"),
        lookup(b"global"),
    ) else {
        return None;
    };
    // \XC@tracing: at most 1 (\XC@logdef is silent).
    match deps::plain_body(e, tracing).and_then(deps::sanitized) {
        Some(t) if t == b"0" || t == b"1" => {}
        _ => return decline("tracing"),
    }
    let gm = e.eqtb.meaning(globalcolors);
    let global_colors = match (gm.cmd, gm.chr) {
        (Cmd::IfTest, 14) => true,
        (Cmd::IfTest, 15) => false,
        _ => return decline("ifglobalcolors"),
    };
    let xm = e.eqtb.meaning(xglobal);
    let xglobal_is_global = if xm.same_as(e.eqtb.meaning(empty)) {
        false
    } else if xm.same_as(e.eqtb.meaning(global)) && xm.cmd == Cmd::Prefix && xm.chr == 4 {
        true
    } else {
        return decline("xglobal@");
    };
    // The name and the colour, \edef'd and sanitized.
    let text = |t: &[Token]| deps::edef(e, t).and_then(|t| deps::sanitized(&t));
    let (Some(name), Some(color)) = (text(name), text(color)) else {
        return decline("expansion");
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
        return decline("not a plain colour name");
    }
    // \@ifundefinedcolor: \color@<colour> must exist and not be \relax.
    let mut cname = b"\\color@".to_vec();
    cname.extend_from_slice(&color);
    let Some(ccs) = lookup(&cname) else {
        return decline("undefined colour");
    };
    let relax = lookup(b"relax").map(|r| e.eqtb.meaning(r).clone());
    let cm = e.eqtb.meaning(ccs).clone();
    if relax.is_none_or(|r| deps::absent(&cm, &r)) {
        return decline("undefined colour");
    }
    let mut nname = b"\\color@".to_vec();
    nname.extend_from_slice(&name);
    Some(Plan {
        name: nname,
        meaning: cm,
        global: global_colors || xglobal_is_global,
        color_cs: ccs,
        xglobal,
        empty: e.eqtb.meaning(empty).clone(),
    })
}

fn commit(e: &mut Engine, p: Plan) {
    let ncs = e.hash.lookup_or_insert(&p.name);
    e.define(p.global, Loc::Cs(ncs), Val::Meaning(p.meaning));
    e.eq_define(Loc::Cs(p.xglobal), Val::Meaning(p.empty));
    e.last_cs_name = p.color_cs;
    if super::debug() {
        eprintln!("[native] XC@col@rlet native");
    }
}

// ----- \colorlet ----------------------------------------------------------

/// `\colorlet` (`\@testopt{\XC@colorlet}{}`): with no optional argument
/// in either place, two `\@testopt`s and the plain case of
/// `\XC@col@rlet`. Besides the colour, the `\@ifnextchar`s leave
/// `\reserved@a`, `\reserved@b`, `\reserved@c`, `\reserved@d` and
/// `\@let@token` defined (locally), as they are after the second one.
pub(super) const COLORLET: Native = Native {
    name: "colorlet",
    fingerprints: &[(7, 0xc495_819f_bf62_55be)],
    executes: true,
    run: run_colorlet,
};

const COLORLET_NAMES: &[&str] = &[
    "XC@colorlet",
    "XC@col@rlet",
    "@testopt",
    "kernel@ifnextchar",
    "@ifnextchar",
    "@ifnch",
    "@xifnch",
    "@sptoken",
];

const COLORLET_KNOWN: &[u64] = &[0xfd71_5e94_25fd_0a12];

thread_local! {
    static COLORLET_DEPS: RefCell<Deps> =
        RefCell::new(Deps::new("colorlet", COLORLET_NAMES, COLORLET_KNOWN));
}

fn is_space(t: Token) -> bool {
    !t.is_cs() && t.cmd_code() == Cmd::Spacer as u32 && t.chr() == u32::from(b' ')
}

/// Whether `t` is a token `\@ifnextchar[` would take for `[`.
fn is_bracket(e: &Engine, t: Token) -> bool {
    let bracket = |cmd: u32, chr: u32| cmd == Cmd::OtherChar as u32 && chr == u32::from(b'[');
    if t.is_cs() {
        let m = e.eqtb.meaning(t.cs_id());
        m.mac.is_none() && bracket(m.cmd as u32, m.chr)
    } else {
        bracket(t.cmd_code(), t.chr())
    }
}

/// An undelimited argument at `toks[*i..]` (after spaces): its tokens.
fn read_arg<'a>(e: &Engine, toks: &'a [Token], i: &mut usize) -> Option<&'a [Token]> {
    while *i < toks.len() && is_space(toks[*i]) {
        *i += 1;
    }
    let t = *toks.get(*i)?;
    if !t.is_cs() && t.cmd_code() == Cmd::Spacer as u32 {
        return None; // a space token other than character 32
    }
    let par = e.hash.lookup(b"par").map(Token::cs);
    let ok = |t: Token| Some(t) != par && (t.is_cs() || t.cmd_code() != Cmd::CarRet as u32);
    if !t.is_cs() && t.cmd_code() == Cmd::LeftBrace as u32 {
        let start = *i + 1;
        let mut depth = 0;
        loop {
            let k = *toks.get(*i)?;
            if !ok(k) {
                return None;
            }
            if !k.is_cs() {
                let c = k.cmd_code();
                if c == Cmd::LeftBrace as u32 {
                    depth += 1;
                } else if c == Cmd::RightBrace as u32 {
                    depth -= 1;
                    if depth == 0 {
                        *i += 1;
                        return Some(&toks[start..*i - 1]);
                    }
                }
            }
            *i += 1;
        }
    }
    if (!t.is_cs() && t.cmd_code() == Cmd::RightBrace as u32) || !ok(t) {
        return None;
    }
    *i += 1;
    Some(&toks[*i - 1..*i])
}

fn skip_spaces(toks: &[Token], i: &mut usize) {
    while *i < toks.len() && is_space(toks[*i]) {
        *i += 1;
    }
}

fn run_colorlet(e: &mut Engine, _args: &[TokenList]) -> bool {
    if !COLORLET_DEPS.with(|d| d.borrow_mut().check(e)) {
        return why("colorlet dependencies");
    }
    let Some((toks, origin)) = e.native_following_subst() else {
        return why("arguments not in a token list");
    };
    let toks = &toks[..];
    let mut i = 0;
    // The first \@ifnextchar[: spaces, then not `[`.
    skip_spaces(toks, &mut i);
    if toks.get(i).is_none_or(|&t| is_bracket(e, t)) {
        return why("type");
    }
    let Some(name) = read_arg(e, toks, &mut i) else {
        return why("arguments");
    };
    skip_spaces(toks, &mut i);
    let Some(&next) = toks.get(i) else {
        return why("arguments");
    };
    if !next.is_cs() && next.cmd_code() == Cmd::Spacer as u32 {
        return why("arguments");
    }
    if is_bracket(e, next) {
        return why("model");
    }
    let Some(color) = read_arg(e, toks, &mut i) else {
        return why("arguments");
    };
    let (name, color) = (name.to_vec(), color.to_vec());
    let Some(skip) = Engine::native_subst_count(toks, &origin, i) else {
        return why("arguments end inside a parameter");
    };
    let Some(p) = plan(e, &name, &color) else {
        return false;
    };
    let lookup = |n: &[u8]| e.hash.lookup(n);
    let (Some(ra), Some(rb), Some(rc), Some(rd), Some(lt), Some(rlet)) = (
        lookup(b"reserved@a"),
        lookup(b"reserved@b"),
        lookup(b"reserved@c"),
        lookup(b"reserved@d"),
        lookup(b"@let@token"),
        lookup(b"XC@col@rlet"),
    ) else {
        return false;
    };
    // The meaning \futurelet gives \@let@token.
    let next_meaning = if next.is_cs() {
        e.eqtb.meaning(next.cs_id()).clone()
    } else {
        Meaning::prim(next.cmd(), next.chr())
    };
    e.native_skip(skip);
    let other = |c: u8| Token::other(u32::from(c));
    let mut a = vec![Token::END_MATCH, Token::cs(rlet), other(b'['), other(b']')];
    a.push(Token::LEFT_BRACE);
    a.extend_from_slice(&name);
    a.push(Token::RIGHT_BRACE);
    let mut b = a.clone();
    b.extend([
        other(b'['),
        Token::LEFT_BRACE,
        Token::RIGHT_BRACE,
        other(b']'),
    ]);
    let mac = |t: Vec<Token>| Meaning {
        cmd: Cmd::Call,
        chr: 0,
        mac: Some(Rc::new(Macro::new(false, Rc::from(t)))),
    };
    let bm = mac(b);
    let bracket = Meaning::prim(Cmd::OtherChar, u32::from(b'['));
    e.eq_define(Loc::Cs(rd), Val::Meaning(bracket));
    e.eq_define(Loc::Cs(ra), Val::Meaning(mac(a)));
    e.eq_define(Loc::Cs(rb), Val::Meaning(bm.clone()));
    e.eq_define(Loc::Cs(lt), Val::Meaning(next_meaning));
    e.eq_define(Loc::Cs(rc), Val::Meaning(bm));
    commit(e, p);
    true
}
