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

use super::deps::{self, Deps};
use super::{Following, Native};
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

/// An undelimited argument at token `*i` of `f` (after spaces): its
/// tokens.
fn read_arg(e: &Engine, f: &mut Following, i: &mut usize) -> Option<Vec<Token>> {
    skip_spaces(e, f, i);
    let t = f.get(e, *i)?;
    if !t.is_cs() && t.cmd_code() == Cmd::Spacer as u32 {
        return None; // a space token other than character 32
    }
    let par = e.hash.lookup(b"par").map(Token::cs);
    let ok = |t: Token| Some(t) != par && (t.is_cs() || t.cmd_code() != Cmd::CarRet as u32);
    if !t.is_cs() && t.cmd_code() == Cmd::LeftBrace as u32 {
        let mut out = Vec::new();
        let mut depth = 0;
        loop {
            let k = f.get(e, *i)?;
            *i += 1;
            if !ok(k) {
                return None;
            }
            if !k.is_cs() {
                let c = k.cmd_code();
                if c == Cmd::LeftBrace as u32 {
                    depth += 1;
                    if depth == 1 {
                        continue;
                    }
                } else if c == Cmd::RightBrace as u32 {
                    depth -= 1;
                    if depth == 0 {
                        return Some(out);
                    }
                }
            }
            out.push(k);
        }
    }
    if (!t.is_cs() && t.cmd_code() == Cmd::RightBrace as u32) || !ok(t) {
        return None;
    }
    *i += 1;
    Some(vec![t])
}

fn skip_spaces(e: &Engine, f: &mut Following, i: &mut usize) {
    while f.get(e, *i).is_some_and(is_space) {
        *i += 1;
    }
}

fn run_colorlet(e: &mut Engine, _args: &[TokenList]) -> bool {
    if !COLORLET_DEPS.with(|d| d.borrow_mut().check(e)) {
        return why("colorlet dependencies");
    }
    let Some(mut f) = e.native_following_subst() else {
        return why("arguments not in a token list");
    };
    let mut i = 0;
    // The first \@ifnextchar[: spaces, then not `[`.
    skip_spaces(e, &mut f, &mut i);
    if f.get(e, i).is_none_or(|t| is_bracket(e, t)) {
        return why("type");
    }
    let Some(name) = read_arg(e, &mut f, &mut i) else {
        return why("arguments");
    };
    skip_spaces(e, &mut f, &mut i);
    let Some(next) = f.get(e, i) else {
        return why("arguments");
    };
    if !next.is_cs() && next.cmd_code() == Cmd::Spacer as u32 {
        return why("arguments");
    }
    if is_bracket(e, next) {
        return why("model");
    }
    let Some(color) = read_arg(e, &mut f, &mut i) else {
        return why("arguments");
    };
    if f.count(e, i).is_none() {
        return why("arguments end inside a parameter");
    }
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
    e.native_consume(&f, i);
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

// ----- \color ---------------------------------------------------------------

/// `\color` (robust: the code is in `\color␣`), for `\color{<name>}` with
/// a defined xcolor colour and no blending, masking or target model:
/// `\@ifnextchar[`, then `\@declaredcolor`, which sets `\XC@@tmp`,
/// `\ifXC@@tst`, `\XC@current@color` and `\current@color`, and
/// `\XC@display`, which lets `\color@.` and checks the type and the
/// tracing level. The rest of `\XC@display`, `\XC@mcolor\set@color
/// \XC@ecolor\ignorespaces`, is put back into the input for TeX to run.
pub(super) const COLOR: Native = Native {
    name: "color ",
    fingerprints: &[(5, 0xf351_72e5_c3fe_f9be)],
    executes: true,
    run: run_color,
};

const COLOR_NAMES: &[&str] = &[
    "@ifnextchar",
    "@ifnch",
    "@xifnch",
    "@sptoken",
    "@declaredcolor",
    "XC@declaredc@lor",
    "XC@display",
    "XC@type",
    "XC@typ@",
    "xcolor@",
    "XC@let@Nc",
    "XC@let@cN",
    "@gobbletwo",
];

const COLOR_KNOWN: &[u64] = &[0x71be_5271_de16_1bee];

thread_local! {
    static COLOR_DEPS: RefCell<Deps> = RefCell::new(Deps::new("color", COLOR_NAMES, COLOR_KNOWN));
}

/// Defines what `\@ifnextchar[{a}{b}` leaves when the next token is `next`
/// and not `[`.
fn ifnextchar_state(e: &mut Engine, next: Token, a: Vec<Token>, b: Vec<Token>) -> Option<()> {
    let lookup = |n: &[u8]| e.hash.lookup(n);
    let (ra, rb, rc, rd, lt) = (
        lookup(b"reserved@a")?,
        lookup(b"reserved@b")?,
        lookup(b"reserved@c")?,
        lookup(b"reserved@d")?,
        lookup(b"@let@token")?,
    );
    let next_meaning = if next.is_cs() {
        e.eqtb.meaning(next.cs_id()).clone()
    } else {
        Meaning::prim(next.cmd(), next.chr())
    };
    let mac = |mut t: Vec<Token>| {
        t.insert(0, Token::END_MATCH);
        Meaning {
            cmd: Cmd::Call,
            chr: 0,
            mac: Some(Rc::new(Macro::new(false, Rc::from(t)))),
        }
    };
    let bm = mac(b);
    let bracket = Meaning::prim(Cmd::OtherChar, u32::from(b'['));
    e.eq_define(Loc::Cs(rd), Val::Meaning(bracket));
    e.eq_define(Loc::Cs(ra), Val::Meaning(mac(a)));
    e.eq_define(Loc::Cs(rb), Val::Meaning(bm.clone()));
    e.eq_define(Loc::Cs(lt), Val::Meaning(next_meaning));
    e.eq_define(Loc::Cs(rc), Val::Meaning(bm));
    Some(())
}

/// The type `\XC@type` gives a colour macro: 2 to 4 for xcolor's
/// `\xcolor@{<cls>}{<drv>}{<mod>}{<clr>}` (4: empty class and driver
/// text, 3: empty class, 2: else); `None` otherwise.
fn xcolor_type(e: &Engine, m: &Meaning, xcolor_at: CsId) -> Option<(u8, Vec<Token>)> {
    if m.cmd != Cmd::Call {
        return None;
    }
    let mac = m.mac.as_ref()?;
    let body = mac.tokens.strip_prefix(&[Token::END_MATCH])?;
    let (&first, rest) = body.split_first()?;
    if first != Token::cs(xcolor_at) {
        return None;
    }
    // Four braced groups, nothing else.
    let mut groups: Vec<&[Token]> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let t = rest[i];
        if t.is_cs() || t.cmd_code() != Cmd::LeftBrace as u32 {
            return None;
        }
        let start = i + 1;
        let mut depth = 0;
        loop {
            let k = *rest.get(i)?;
            if !k.is_cs() {
                if k.cmd_code() == Cmd::LeftBrace as u32 {
                    depth += 1;
                } else if k.cmd_code() == Cmd::RightBrace as u32 {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            i += 1;
        }
        groups.push(&rest[start..i]);
        i += 1;
    }
    if groups.len() != 4 {
        return None;
    }
    // \XC@typ@ compares the first tokens of the class and the driver text
    // with `$`.
    let dollar = |g: &[Token]| g.iter().any(|t| !t.is_cs() && t.chr() == u32::from(b'$'));
    if dollar(groups[0]) || dollar(groups[1]) {
        return None;
    }
    let _ = e;
    let ty = if !groups[0].is_empty() {
        2
    } else if !groups[1].is_empty() {
        3
    } else {
        4
    };
    Some((ty, groups[1].to_vec()))
}

/// Whether `\XC@bcolor` does nothing: `\relax`, or a macro whose body is
/// only `\pgfsys@color@reset`, itself empty (pgf with a PDF driver).
fn bcolor_is_noop(e: &Engine) -> bool {
    let lookup = |n: &[u8]| e.hash.lookup(n);
    let (Some(b), Some(relax)) = (lookup(b"XC@bcolor"), lookup(b"relax")) else {
        return false;
    };
    let m = e.eqtb.meaning(b);
    if m.mac.is_none() && m.cmd == Cmd::Relax && m.same_as(e.eqtb.meaning(relax)) {
        return true;
    }
    let Some(reset) = lookup(b"pgfsys@color@reset") else {
        return false;
    };
    let unprotected = |cs| {
        e.eqtb
            .meaning(cs)
            .mac
            .as_ref()
            .is_some_and(|m| !m.protected)
    };
    unprotected(b)
        && unprotected(reset)
        && deps::plain_body(e, b) == Some(&[Token::cs(reset)][..])
        && deps::plain_body(e, reset).is_some_and(<[Token]>::is_empty)
}

fn run_color(e: &mut Engine, _args: &[TokenList]) -> bool {
    if e.eqtb.int(ip::GLOBALDEFS) != 0 || e.after_token.0 != 0 {
        return false;
    }
    if !COLOR_DEPS.with(|d| d.borrow_mut().check(e)) || !DEPS.with(|d| d.borrow_mut().check(e)) {
        return why("color dependencies");
    }
    let Some(mut f) = e.native_following_subst() else {
        return why("color: arguments not in a token list");
    };
    let mut i = 0;
    skip_spaces(e, &mut f, &mut i);
    let Some(next) = f.get(e, i) else {
        return why("color: arguments");
    };
    if is_bracket(e, next) || (!next.is_cs() && next.cmd_code() == Cmd::Spacer as u32) {
        return why("color: model");
    }
    let Some(arg) = read_arg(e, &mut f, &mut i) else {
        return why("color: arguments");
    };
    if f.count(e, i).is_none() {
        return why("color: arguments end inside a parameter");
    }
    if !bcolor_is_noop(e) {
        return why("color: \\XC@bcolor");
    }
    // The flags that send \@declaredcolor to \XC@split.
    let lookup = |n: &[u8]| e.hash.lookup(n);
    for flag in [&b"ifblendcolors"[..], b"ifmaskcolors", b"ifconvertcolorsU"] {
        let m = lookup(flag).map(|id| e.eqtb.meaning(id));
        if !m.is_some_and(|m| m.cmd == Cmd::IfTest && m.chr == 15) {
            return why("color: blend, mask or convert");
        }
    }
    let (Some(tracing), Some(xcolor_at)) = (lookup(b"XC@tracing"), lookup(b"xcolor@")) else {
        return false;
    };
    match deps::plain_body(e, tracing).and_then(deps::sanitized) {
        Some(t) if t == b"0" || t == b"1" || t == b"2" => {}
        _ => return why("color: tracing"),
    }
    // \XC@edef\XC@@tmp{#1}.
    let Some(name) = deps::edef(e, &arg).and_then(|t| deps::sanitized(&t)) else {
        return why("color: expansion");
    };
    let mut cname = b"\\color@".to_vec();
    cname.extend_from_slice(&name);
    let Some(ccs) = lookup(&cname) else {
        return why("color: undefined");
    };
    let cm = e.eqtb.meaning(ccs).clone();
    let Some((_, drv)) = xcolor_type(e, &cm, xcolor_at) else {
        if super::debug() {
            eprintln!(
                "[native] color: {} is {:?}",
                String::from_utf8_lossy(&name),
                cm.cmd
            );
        }
        return why("color: not an xcolor colour");
    };
    // \edef\current@color{\XC@current@color}: the driver text.
    let Some(current) = deps::edef(e, &drv) else {
        return why("color: driver text");
    };
    let (Some(tmp), Some(tst), Some(iffalse), Some(cur), Some(curcolor), Some(dot)) = (
        lookup(b"XC@@tmp"),
        lookup(b"ifXC@@tst"),
        lookup(b"iffalse"),
        lookup(b"XC@current@color"),
        lookup(b"current@color"),
        lookup(b"\\color@."),
    ) else {
        return why("color: control sequences");
    };
    let (Some(undeclared), Some(declared)) =
        (lookup(b"@undeclaredcolor"), lookup(b"@declaredcolor"))
    else {
        return false;
    };
    let tail: Vec<Token> = [
        &b"XC@mcolor"[..],
        b"set@color",
        b"XC@ecolor",
        b"ignorespaces",
    ]
    .iter()
    .filter_map(|n| lookup(n).map(Token::cs))
    .collect();
    if tail.len() != 4 {
        return false;
    }
    // Commit.
    e.native_consume(&f, i);
    if ifnextchar_state(
        e,
        next,
        vec![Token::cs(undeclared)],
        vec![Token::cs(declared)],
    )
    .is_none()
    {
        // The control sequences were looked up above; this cannot fail
        // after the commit started.
        return true;
    }
    let mac = |t: Vec<Token>| Meaning {
        cmd: Cmd::Call,
        chr: 0,
        mac: Some(Rc::new(Macro::new(
            false,
            Rc::from(
                std::iter::once(Token::END_MATCH)
                    .chain(t)
                    .collect::<Vec<_>>(),
            ),
        ))),
    };
    let text: Vec<Token> = name
        .iter()
        .map(|&c| {
            if c == b' ' {
                Token::SPACE
            } else {
                Token::other(u32::from(c))
            }
        })
        .collect();
    e.eq_define(Loc::Cs(tmp), Val::Meaning(mac(text)));
    let f = e.eqtb.meaning(iffalse).clone();
    e.eq_define(Loc::Cs(tst), Val::Meaning(f));
    e.eq_define(Loc::Cs(cur), Val::Meaning(cm.clone()));
    e.eq_define(Loc::Cs(curcolor), Val::Meaning(mac(current)));
    e.eq_define(Loc::Cs(dot), Val::Meaning(cm));
    e.last_cs_name = dot;
    e.native_insert(tail);
    if super::debug() {
        eprintln!("[native] color native");
    }
    true
}
