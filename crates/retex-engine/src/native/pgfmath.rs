//! A native `\pgfmathparse` for a common subset of expressions.
//!
//! The subset: decimal numbers, the units `pt`, `in`, `pc`, `cm`, `mm`,
//! `bp`, `dd`, `cc`, `nd`, `nc`, `sp`, `em`, `ex`, `px`, dimension and
//! count registers (`\pgf@x`, `\count@`, also `2\pgf@x`), the operators
//! `+ - * / ^` (integer powers), unary `+`/`-` and parentheses. Anything
//! else (functions, comparisons, macros in the expression, scientific or
//! octal/hexadecimal numbers, braces, the fpu library, other definitions of
//! pgfmath's macros, …) declines, and the TeX code runs.
//!
//! The parser follows pgfmath's own (`pgfmathparser.code.tex`) step by
//! step: the same operand and operator stacks, the same precedence rules,
//! the same table lookups (`\pgfmath@token@unit@…`, `\pgfmath@operator@…`)
//! and, for the arithmetic, the same TeX assignments ([`super::pgfdim`]).
//! So `\pgfmathresult` has exactly the digits the TeX code produces.
//!
//! What a `\pgfmathparse` leaves behind, and what this implementation
//! sets: `\pgfmathresult` (local), `\ifpgfmathunitsdeclared` and
//! `\ifpgfmathmathunitsdeclared` (global), `\pgfmathloop@temp` (global,
//! after an integer power), `\lastnamedcs`, and `\ignorespaces` after the
//! argument. Everything else happens inside its group. The slow path also
//! runs `\selectfont` inside the group; it only runs natively when that
//! `\selectfont` would change nothing outside the group (the font is
//! already the current LaTeX font, no pending size or encoding update, an
//! empty `selectfont` hook).
//!
//! Every macro the TeX code would run is checked against the known
//! definitions (fingerprints of three groups of macros, cached by
//! definition identity), and each call checks the state that varies
//! (`\ifpgfmathfloat`, `\protect`, the font macros, …). In the preamble,
//! LaTeX's `\hook_use:n` initializes hooks, so the slow path only runs
//! natively in the document body.
//!
//! `RETEX_NATIVE_DEBUG=1` also prints the fingerprints of the dependency
//! groups (to add a pgf version) and, for each call, whether it ran
//! natively or why it declined.

use std::cell::RefCell;
use std::rc::Rc;

use super::Native;
use super::pgfdim::{self, Decline, R, Unit};
use crate::Engine;
use crate::cmd::Cmd;
use crate::eqtb::{Loc, Meaning, Val};
use crate::hash::CsId;
use crate::input::{Level, TokKind};
use crate::primitives_gen::assign_dimen as dp;
use crate::primitives_gen::assign_int as ip;
use crate::scan::REG_OFFSET;
use crate::token::{Macro, Token, TokenList};

/// `\pgfmathparse` of pgf 3.1.11a (LaTeX).
pub const PARSE: Native = Native {
    name: "pgfmathparse",
    fingerprints: &[(16, 0xe789_8456_7026_5736)],
    executes: true,
    run: run_parse,
};

// ----- dependencies ------------------------------------------------------

/// Macros of the fast path (the expression is a plain number).
const FAST: &[&str] = &[
    "pgfmathparse@",
    "pgfmath@catcodes",
    "pgfmath@quickparsefalse",
    "pgfmathunitsdeclaredfalse",
    "pgfmathmathunitsdeclaredfalse",
    "pgfmath@protected@edef",
    "restore@protect",
    "pgfmathparse@trynumber@loop",
    "pgfmathparse@trynumber@loop@",
    "pgf@let@space@token",
    "bgroup",
    "pgfmath@parse@stop",
    "pgfmathparse@trynumber@token",
    "pgfmath@token@numeric@.",
    "pgfmath@token@numeric@0",
    "pgfmath@token@numeric@1",
    "pgfmath@token@numeric@2",
    "pgfmath@token@numeric@3",
    "pgfmath@token@numeric@4",
    "pgfmath@token@numeric@5",
    "pgfmath@token@numeric@6",
    "pgfmath@token@numeric@7",
    "pgfmath@token@numeric@8",
    "pgfmath@token@numeric@9",
    "pgfmathparse@expression@is@number",
    "pgfmath@smuggleone",
    "iffalse",
    "iftrue",
];

/// Macros of the parser and of the arithmetic functions.
const SLOW: &[&str] = &[
    "pgfmathparse@@",
    "pgfmath@selectfont",
    "pgfmath@stack@operation",
    "pgfmath@stack@operand",
    "pgfmath@stack@empty",
    "pgfmath@empty",
    "pgfmath@bgroup@strip",
    "pgfmath@bgroup@strip@",
    "pgfmath@bgroup@@strip",
    "pgfmath@bgroup@@@strip",
    "pgfmath@bgroup@@@@strip",
    "pgfmath@bgroup@pgfmath@",
    "pgfmath@parse@@operand",
    "pgfmath@parse@ifbgroup",
    "pgfmath@parse@@ifbgroup",
    "pgfmath@parse@@@ifbgroup",
    "pgfmath@parse@@@@ifbgroup",
    "pgfmath@sptoken",
    "pgfmath@parse@@operand@",
    "pgfmath@char@plus",
    "pgfmath@char@minus",
    "pgfmath@stack@push@operation",
    "pgfmath@stack@push",
    "pgfmath@operation@(@prefix",
    "pgfmath@parse@prefix@operator",
    "pgfmath@char@quote",
    "pgfmath@char@exclamation",
    "pgfmath@parse@number",
    "pgfmath@parse@number@",
    "pgfmath@parse@@number",
    "pgfmath@egroup@token",
    "pgfmath@egroup",
    "pgfmath@dimen@",
    "pgfmath@dimen@@",
    "pgfmath@dimen",
    "pgfmath@count",
    "pgfmathunitsdeclaredtrue",
    "pgfmath@tonumber",
    "Pgf@geT",
    "pgfmath@char@period",
    "pgfmath@char@zero",
    "pgfmath@parse@operator",
    "pgfmath@parse@operator@",
    "pgfmath@parse@@operator",
    "pgfmath@parse@@operator@",
    "pgfmath@parse@@operator@@",
    "pgfmath@parse@@@operator",
    "pgfmath@operation@process",
    "pgfmath@operation@@process",
    "pgfmath@text@@",
    "pgfmath@char@leftbracket",
    "pgfmath@parse@operand",
    "pgfmath@operator@@@process",
    "pgfmath@stack@pop@operation",
    "pgfmath@stack@pop",
    "pgfmath@stack@@pop",
    "pgfmath@stack@pop@operand",
    "pgfmath@stack@push@operand",
    "pgfmath@operator@@@@process",
    "pgfmath@function@@@process",
    "pgfmath@function@@@@process",
    "pgfmath@operator@neg",
    "pgfmath@operation@neg@precedence",
    "pgfmath@operation@neg@arity",
    "pgfmath@operation@)@precedence",
    "pgfmath@operation@@@precedence",
    "pgfmath@operation@)@postfix",
    "pgfmath@token@specials@)",
    "pgfmath@token@specials@@",
    "pgfmathadd@",
    "pgfmathsubtract@",
    "pgfmathmultiply@",
    "pgfmathdivide@",
    "pgfmathpow@",
    "pgfmathneg@",
    "pgfmath@startgroup@",
    "pgfmathreciprocal@",
    "pgfmathreciprocal@@",
    "pgfmathdivide@@",
    "pgfmath@divide@periodtrue",
    "pgfmath@divide@periodfalse",
    "pgfmath@small@number",
    "pgfmathdivide@advance@last@digit",
    "pgfmath@tonumber@notrailingzero",
    "Pgf@geT@NO@TRAILING@ZERO",
    "pgfmathdivide@dimenbyten",
    "pgfmathdivide@@dimenbyten",
    "pgfmath@returnone",
    "pgfmath@x",
    "pgfmath@y",
    "pgfmath@xa",
    "pgfmath@xb",
    "pgfmath@ya",
    "c@pgfmath@counta",
    "c@pgfmath@countb",
    "pgfmath@tempcnta",
    "pgfmath@tempcntb",
    "pgfmathloop",
    "repeatpgfmathloop",
    "pgfmath@parse@end",
];

/// The binary operators and `(` of the subset, as stack entries.
const OPS: &[&str] = &["+", "-", "*", "/", "^", "("];

/// What `\selectfont` runs (LaTeX 2025 and later).
const FONT: &[&str] = &[
    "selectfont ",
    "curr@fontshape",
    "pickup@font",
    "UseHook",
    "hook_use:n",
    "__hook selectfont",
    "__hook_toplevel selectfont",
    "__hook_next selectfont",
    "use_i:nn",
    "use_none:n",
    "if_cs_exist:w",
    "cs:w",
    "cs_end:",
    "fi:",
    "@forced@seriesfalse",
];

/// The known combined fingerprints of each group.
const FAST_OK: &[u64] = &[0x186b_fc2b_dc27_6b81];
const SLOW_OK: &[u64] = &[0x5ad4_8ed5_2d53_a3d7];
const FONT_OK: &[u64] = &[0x983c_00c6_ea54_f492, FONT_RAGGED];

/// The `selectfont` hook with ragged2e's code in it (beamer): it then also
/// runs `\@raggedtwoe@everyselectfont`, which is `\relax` or sets
/// `\spaceskip` (locally, inside `\pgfmathparse`'s group). Its macros are
/// checked by a further group ([`RAGGED`]).
const FONT_RAGGED: u64 = 0x823c_261e_cf2b_cd21;

/// What ragged2e's hook code runs.
const RAGGED_NAMES: &[&str] = &[
    "@raggedtwoe@everyselectfont",
    "@raggedtwoe@everyselectfont@active",
    "if@raggedtwoe@spaceskip",
    "spaceskip",
    "fontdimen",
    "font",
    "thr@@",
    "tw@",
    "z@",
    "ifdim",
    "else",
    "fi",
    "relax",
];

/// `\@raggedtwoe@everyselectfont` is `\relax` or the active code.
const RAGGED_OK: &[u64] = &[0xcd97_13c2_b85a_57eb, 0x6a4c_7fbe_2f8b_6a95];

/// Control sequences checked on each call (not fingerprinted).
#[derive(Clone, Copy)]
#[repr(usize)]
enum M {
    Relax,
    IfFalse,
    IfTrue,
    IfFloat,
    IfOctal,
    PostParse,
    Protect,
    SizeUpdate,
    EncUpdate,
    LineSpread,
    BaselineStretch,
    DelayedAdjust,
    Empty,
    FontName,
    Encoding,
    Family,
    Series,
    Shape,
    Size,
    PgfX,
    PgfmathX,
    PgfmathDimen,
    PgfmathCount,
    UnitsDeclared,
    MathUnitsDeclared,
    Result,
    LoopTemp,
    IgnoreSpaces,
    Specials,
    The,
}

const MISC: &[&str] = &[
    "relax",
    "iffalse",
    "iftrue",
    "ifpgfmathfloat",
    "ifpgfmath@octalparsing",
    "pgfmathpostparse",
    "protect",
    "size@update",
    "enc@update",
    "f@linespread",
    "baselinestretch",
    "delayed@f@adjustment",
    "@empty",
    "font@name",
    "f@encoding",
    "f@family",
    "f@series",
    "f@shape",
    "f@size",
    "pgf@x",
    "pgfmath@x",
    "pgfmath@dimen",
    "pgfmath@count",
    "ifpgfmathunitsdeclared",
    "ifpgfmathmathunitsdeclared",
    "pgfmathresult",
    "pgfmathloop@temp",
    "ignorespaces",
    "pgfmath@token@specials@@",
    "the",
];

/// The names of a group.
fn group_names(g: usize) -> Vec<Vec<u8>> {
    let base: &[&str] = match g {
        0 => FAST,
        1 => SLOW,
        _ => FONT,
    };
    let mut v: Vec<Vec<u8>> = base.iter().map(|s| s.as_bytes().to_vec()).collect();
    if g == 1 {
        let lasts = ["+", "-", "*", "/", "^", "(", "neg"];
        let ops = ["+", "-", "*", "/", "^", ")", "@"];
        for o in OPS {
            for what in ["prefix", "postfix", "precedence", "arity", "name"] {
                v.push(format!("pgfmath@operation@{o}@{what}").into_bytes());
            }
            v.push(format!("pgfmath@operator@{o}").into_bytes());
            v.push(format!("pgfmath@token@specials@{o}").into_bytes());
        }
        for c in [")", "@"] {
            v.push(format!("pgfmath@operator@{c}").into_bytes());
        }
        for l in lasts {
            for o in ops {
                v.push(format!("pgfmath@token@group@{l}{o}").into_bytes());
            }
        }
    }
    v
}

struct Group {
    names: Vec<Vec<u8>>,
    ids: Vec<CsId>,
    snap: Vec<Meaning>,
    ok: bool,
    fp: u64,
}

struct State {
    groups: Vec<Group>,
    misc: Vec<CsId>,
    ragged: super::deps::Deps,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Whether a meaning counts as absent for pgfmath's `\ifx\csname…\endcsname
/// \relax` tests.
fn absent(m: &Meaning, relax: &Meaning) -> bool {
    m.cmd == Cmd::UndefinedCs || (m.cmd == relax.cmd && m.chr == relax.chr && m.mac.is_none())
}

fn is_register(m: &Meaning) -> bool {
    matches!(m.cmd, Cmd::AssignDimen | Cmd::AssignInt | Cmd::AssignToks) && m.chr >= REG_OFFSET
}

fn group_fingerprint(e: &Engine, ids: &[CsId], relax: &Meaning) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    for &id in ids {
        let m = e.eqtb.meaning(id);
        if absent(m, relax) {
            eat(0xAA);
        } else if let Some(mac) = &m.mac {
            eat(m.cmd as u8);
            for b in e.macro_fingerprint(mac).to_le_bytes() {
                eat(b);
            }
        } else if is_register(m) {
            eat(m.cmd as u8);
            eat(0xEE);
        } else {
            eat(m.cmd as u8);
            for b in m.chr.to_le_bytes() {
                eat(b);
            }
        }
        eat(0x55);
    }
    h
}

impl State {
    fn new(e: &mut Engine) -> State {
        let groups = (0..3)
            .map(|g| {
                let names = group_names(g);
                Group {
                    ids: names.iter().map(|n| e.hash.lookup_or_insert(n)).collect(),
                    names,
                    snap: Vec::new(),
                    ok: false,
                    fp: 0,
                }
            })
            .collect();
        let misc = MISC
            .iter()
            .map(|n| e.hash.lookup_or_insert(n.as_bytes()))
            .collect();
        State {
            groups,
            misc,
            ragged: super::deps::Deps::new("pgfmath ragged2e", RAGGED_NAMES, RAGGED_OK),
        }
    }

    /// Whether group `g` has its known definitions.
    fn check(&mut self, e: &Engine, g: usize) -> bool {
        let gr = &mut self.groups[g];
        if gr.snap.len() == gr.ids.len()
            && gr
                .ids
                .iter()
                .zip(&gr.snap)
                .all(|(&id, m)| e.eqtb.meaning(id).same_as(m))
        {
            return gr.ok;
        }
        let relax = e.eqtb.meaning(self.misc[M::Relax as usize]).clone();
        let fp = group_fingerprint(e, &gr.ids, &relax);
        let known = match g {
            0 => FAST_OK,
            1 => SLOW_OK,
            _ => FONT_OK,
        };
        gr.ok = known.contains(&fp);
        gr.fp = fp;
        if super::debug() {
            let changed = gr
                .ids
                .iter()
                .zip(&gr.snap)
                .position(|(&id, m)| !e.eqtb.meaning(id).same_as(m));
            if let Some(k) = changed {
                let m = e.eqtb.meaning(gr.ids[k]);
                let mut body = String::new();
                if let Some(mac) = &m.mac {
                    for t in mac.tokens.iter() {
                        if t.is_cs() {
                            body.push('\\');
                            body.push_str(&String::from_utf8_lossy(e.hash.name(t.cs_id())));
                            body.push(' ');
                        } else {
                            body.push(char::from_u32(t.chr()).unwrap_or('?'));
                        }
                    }
                }
                eprintln!(
                    "[native] pgfmath: \\{} changed: {:?} {body}",
                    String::from_utf8_lossy(&gr.names[k]),
                    m.cmd
                );
            }
            eprintln!(
                "[native] pgfmath dependency group {g}: 0x{fp:016x} {}",
                if gr.ok { "matched" } else { "no match" }
            );
        }
        gr.snap = gr
            .ids
            .iter()
            .map(|&id| e.eqtb.meaning(id).clone())
            .collect();
        gr.ok
    }
}

// ----- the argument --------------------------------------------------------

/// The braced argument following `\pgfmathparse`, already tokenized in
/// token lists, and how to consume it.
struct Arg {
    tokens: Vec<Token>,
    /// Number of exhausted levels to pop.
    pops: usize,
    /// The new `loc` of the level holding the closing brace.
    loc: usize,
}

fn collect_arg(e: &Engine) -> Option<Arg> {
    let stack = &e.input.stack;
    let mut tokens = Vec::new();
    let mut depth = 0usize;
    let mut started = false;
    for (pops, level) in stack.iter().rev().enumerate() {
        let Level::Tokens(t) = level else {
            return None;
        };
        if matches!(t.kind, TokKind::UTemplate | TokKind::VTemplate) {
            return None;
        }
        let mut loc = t.loc;
        while loc < t.list.len() {
            let tok = t.list[loc];
            loc += 1;
            let mut push = |tok: Token, tokens: &mut Vec<Token>| -> Option<bool> {
                if tok.is_cs() {
                    if !started {
                        return None;
                    }
                    tokens.push(tok);
                    return Some(false);
                }
                match tok.cmd() {
                    Cmd::LeftBrace => {
                        if started {
                            return None; // braces inside: not in the subset
                        }
                        started = true;
                        depth += 1;
                        Some(false)
                    }
                    Cmd::RightBrace => {
                        if !started {
                            return None;
                        }
                        depth -= 1;
                        Some(depth == 0)
                    }
                    Cmd::Spacer if !started => Some(false),
                    _ if !started => None,
                    _ => {
                        tokens.push(tok);
                        Some(false)
                    }
                }
            };
            let done = if !tok.is_cs() && tok.cmd() == Cmd::CarRet {
                // out_param: the macro parameter.
                let p = e
                    .input
                    .param_stack
                    .get(t.param_start + tok.chr() as usize - 1)?;
                let mut done = false;
                for &pt in p.iter() {
                    if done {
                        return None;
                    }
                    done = push(pt, &mut tokens)?;
                }
                done
            } else {
                push(tok, &mut tokens)?
            };
            if done {
                return Some(Arg { tokens, pops, loc });
            }
        }
    }
    None
}

// ----- tokens of the expression ---------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tk {
    /// A character (ASCII) and its category.
    Ch(u8, u8),
    /// A dimension register: value, name.
    Dimen(i32, CsId),
    /// A count register: value, name.
    Count(i32, CsId),
    /// One of the `@` appended by `\pgfmathparse@@`.
    End,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Open,
    Neg,
}

impl Op {
    fn precedence(self) -> i32 {
        match self {
            Op::Add | Op::Sub | Op::Neg => 500,
            Op::Mul | Op::Div => 700,
            Op::Pow => 900,
            Op::Open => 5,
        }
    }
}

struct Parser<'a> {
    e: &'a Engine,
    relax: &'a Meaning,
    s: Vec<Tk>,
    i: usize,
    pending: Option<Tk>,
    token: Tk,
    next: Tk,
    number: Vec<u8>,
    octal: bool,
    ops: Vec<Op>,
    vals: Vec<Vec<u8>>,
    result: Option<Vec<u8>>,
    units: bool,
    loops: u32,
    pow_used: bool,
    font: u32,
    name: Vec<u8>,
}

fn is_numeric(c: u8) -> bool {
    c == b'.' || c.is_ascii_digit()
}

impl Parser<'_> {
    fn fetch(&mut self) -> R<Tk> {
        if let Some(t) = self.pending.take() {
            return Ok(t);
        }
        let t = *self.s.get(self.i).ok_or(Decline)?;
        self.i += 1;
        Ok(t)
    }

    /// `\string` of an expression token, appended to `out`.
    fn string(&self, t: Tk, out: &mut Vec<u8>) {
        match t {
            Tk::Ch(c, _) => out.push(c),
            Tk::End => out.push(b'@'),
            Tk::Dimen(_, cs) | Tk::Count(_, cs) => {
                out.push(b'\\');
                out.extend_from_slice(self.e.hash.name(cs));
            }
        }
    }

    /// Whether `\csname <prefix><parts>\endcsname` is defined (not
    /// `\relax`).
    fn table(&mut self, prefix: &str, mid: &[u8], parts: &[Tk], suffix: &str) -> bool {
        let mut name = std::mem::take(&mut self.name);
        name.clear();
        name.extend_from_slice(prefix.as_bytes());
        name.extend_from_slice(mid);
        for &t in parts {
            self.string(t, &mut name);
        }
        name.extend_from_slice(suffix.as_bytes());
        let r = match self.e.hash.lookup(&name) {
            None => false,
            Some(id) => !absent(self.e.eqtb.meaning(id), self.relax),
        };
        self.name = name;
        r
    }

    /// `\pgfmath@parse@@operand`.
    fn operand(&mut self) -> R<()> {
        loop {
            let t = self.fetch()?;
            match t {
                Tk::Ch(b'+', 12) => continue,
                Tk::Ch(b'-', 12) => {
                    self.ops.push(Op::Neg);
                    continue;
                }
                Tk::Ch(b'(', 12) => {
                    self.ops.push(Op::Open);
                    continue;
                }
                _ => {}
            }
            if self.table("pgfmath@operation@", b"", &[t], "@prefix") {
                return Err(Decline); // another prefix operator
            }
            if self.table("pgfmath@token@functional@", b"", &[t], "") {
                return Err(Decline); // a function
            }
            self.number.clear();
            self.octal = matches!(t, Tk::Ch(b'0', _));
            self.next = t;
            return self.parse_number();
        }
    }

    fn push_val(&mut self, v: Vec<u8>) {
        self.result = Some(v.clone());
        self.vals.push(v);
    }

    /// `\pgfmath@parse@number` and `\pgfmath@parse@@number`.
    fn parse_number(&mut self) -> R<()> {
        loop {
            let x = self.fetch()?;
            self.token = self.next;
            self.next = x;
            let token = self.token;
            match token {
                Tk::Dimen(v, _) | Tk::Count(v, _) => {
                    if self.table("pgfmath@token@dimexpr@", b"", &[token], "")
                        || self.table("pgfmath@token@box@", b"", &[token], "")
                    {
                        return Err(Decline);
                    }
                    if let Tk::Dimen(..) = token {
                        self.units = true;
                        let d = pgfdim::scan_factor(&self.number, v)?;
                        self.push_val(pgfdim::print(d));
                        return self.parse_operator();
                    }
                    self.number = v.to_string().into_bytes();
                    if matches!(self.next, Tk::Dimen(..) | Tk::Count(..)) {
                        continue;
                    }
                    let n = self.number.clone();
                    self.push_val(n);
                    return self.parse_operator();
                }
                Tk::Ch(c, _) if is_numeric(c) => {
                    self.number.push(c);
                    if c == b'.' {
                        self.octal = false;
                    }
                }
                _ => {
                    let next = self.next;
                    if self.table("pgfmath@token@unit@", b"", &[token, next], "") {
                        let unit = match (token, next) {
                            (Tk::Ch(a, _), Tk::Ch(b, _)) => match (a, b) {
                                (b'e', b'm') => Unit::Internal(self.e.quad(self.font)),
                                (b'e', b'x') => Unit::Internal(self.e.x_height(self.font)),
                                (b'p', b'x') => Unit::Internal(self.e.eqtb.dimen(dp::PXDIMEN)),
                                _ => Unit::from_name(a, b).ok_or(Decline)?,
                            },
                            _ => return Err(Decline),
                        };
                        self.units = true;
                        let d = pgfdim::scan_unit(&self.number, unit)?;
                        self.push_val(pgfdim::print(d));
                        return self.parse_two_operator();
                    }
                    if self.table("pgfmath@token@unit@", b"", &[token], "")
                        || self.table("pgfmath@token@exponent@", b"", &[token], "")
                    {
                        return Err(Decline);
                    }
                    let number = std::mem::take(&mut self.number);
                    let base = self.table("pgfmath@base@", &number, &[token], "");
                    self.number = number;
                    if base || self.table("pgfmath@token@mathunit@", b"", &[token, next], "") {
                        return Err(Decline);
                    }
                    if self.number.is_empty() || (self.octal && self.number != b"0") {
                        return Err(Decline);
                    }
                    let n = self.number.clone();
                    self.push_val(n);
                    return self.operator();
                }
            }
        }
    }

    /// `\pgfmath@parse@operator`: one more token.
    fn parse_operator(&mut self) -> R<()> {
        let x = self.fetch()?;
        self.token = self.next;
        self.next = x;
        self.operator()
    }

    /// `\pgfmath@parse@@operator`: two new tokens.
    fn parse_two_operator(&mut self) -> R<()> {
        self.token = self.fetch()?;
        self.next = self.fetch()?;
        self.operator()
    }

    /// `\pgfmath@parse@@@operator`.
    fn operator(&mut self) -> R<()> {
        let (token, next) = (self.token, self.next);
        if self.table("pgfmath@operator@", b"", &[token, next], "")
            || !self.table("pgfmath@operator@", b"", &[token], "")
        {
            return Err(Decline);
        }
        let op = match token {
            Tk::End => None,
            Tk::Ch(b')', 12) => None,
            Tk::Ch(c, _) => Some(match c {
                b'+' => Op::Add,
                b'-' => Op::Sub,
                b'*' => Op::Mul,
                b'/' => Op::Div,
                b'^' => Op::Pow,
                _ => return Err(Decline),
            }),
            _ => return Err(Decline),
        };
        let precedence = match (op, token) {
            (Some(o), _) => o.precedence(),
            (None, Tk::End) => 0,
            _ => 4,
        };
        // \pgfmath@operation@process.
        while let Some(&top) = self.ops.last() {
            if precedence > top.precedence() {
                break;
            }
            self.ops.pop();
            let a = self.vals.pop().ok_or(Decline)?;
            let r = match top {
                Op::Neg => pgfdim::neg(&a)?,
                Op::Open => a,
                _ => {
                    let b = self.vals.pop().ok_or(Decline)?;
                    match top {
                        Op::Add => pgfdim::add(&b, &a)?,
                        Op::Sub => pgfdim::subtract(&b, &a)?,
                        Op::Mul => pgfdim::multiply(&b, &a)?,
                        Op::Div => pgfdim::divide(&b, &a)?,
                        _ => {
                            self.pow_used = true;
                            let (r, loops) = pgfdim::pow(&b, &a)?;
                            if loops > 0 {
                                self.loops = loops;
                            }
                            r
                        }
                    }
                }
            };
            self.push_val(r);
            if top == Op::Open && op.is_none() && token != Tk::End {
                break; // the group `()` is closed
            }
        }
        match op {
            Some(o) => {
                self.ops.push(o);
                self.pending = Some(next);
                self.operand()
            }
            None if token == Tk::End => Ok(()),
            None => self.parse_operator(),
        }
    }
}

// ----- the implementation ----------------------------------------------------

fn same(e: &Engine, a: CsId, b: CsId) -> bool {
    e.eqtb.meaning(a).same_as(e.eqtb.meaning(b))
}

/// `\ifx` of two control sequences.
fn ifx(e: &Engine, a: CsId, b: CsId) -> bool {
    let (x, y) = (e.eqtb.meaning(a), e.eqtb.meaning(b));
    if x.cmd != y.cmd {
        return false;
    }
    match (&x.mac, &y.mac) {
        (Some(p), Some(q)) => Rc::ptr_eq(p, q) || **p == **q,
        (None, None) => x.chr == y.chr,
        _ => false,
    }
}

/// The body of a parameterless, unprotected macro.
fn plain_body(e: &Engine, cs: CsId) -> Option<&[Token]> {
    let m = e.eqtb.meaning(cs);
    if m.cmd != Cmd::Call {
        return None;
    }
    let mac = m.mac.as_ref()?;
    if mac.protected || mac.tokens.first() != Some(&Token::END_MATCH) {
        return None;
    }
    Some(&mac.tokens[1..])
}

/// The font `\selectfont` would select, if it changes nothing outside the
/// group of `\pgfmathparse` but `\font@name` (its `\xdef`): the font and,
/// if `\font@name` changes, its new value.
fn selectfont_font(e: &Engine, misc: &[CsId]) -> Option<(u32, Option<CsId>)> {
    let id = |m: M| misc[m as usize];
    let relax = id(M::Relax);
    if !same(e, id(M::Protect), relax)
        || !same(e, id(M::SizeUpdate), relax)
        || !same(e, id(M::EncUpdate), relax)
        || !ifx(e, id(M::LineSpread), id(M::BaselineStretch))
        || !ifx(e, id(M::DelayedAdjust), id(M::Empty))
    {
        return None;
    }
    let mut name: Vec<u8> = Vec::new();
    for (k, m) in [M::Encoding, M::Family, M::Series, M::Shape, M::Size]
        .into_iter()
        .enumerate()
    {
        if k > 0 {
            name.push(b'/');
        }
        for &t in plain_body(e, id(m))? {
            if t.is_cs() {
                return None;
            }
            crate::utf8x::push(&mut name, t.chr());
        }
    }
    let x = e.hash.lookup(&name)?;
    let m = e.eqtb.meaning(x);
    if m.cmd != Cmd::SetFont {
        return None; // \pickup@font would load a font
    }
    let changed = plain_body(e, id(M::FontName)) != Some(&[Token::cs(x)][..]);
    Some((m.chr, changed.then_some(x)))
}

/// The tokens of the expression, as parser tokens (without spaces); `None`
/// outside the subset.
/// `\pgfmath@protected@edef` of the expression, for what it contains in
/// practice: macros without parameters (expanded) and `\the` of a register.
/// `None` for anything else expandable.
fn expand_arg(e: &Engine, tokens: &[Token], misc: &[CsId]) -> Option<Vec<Token>> {
    let the = e.eqtb.meaning(misc[M::The as usize]);
    let protect = misc[M::Protect as usize];
    let mut out = Vec::with_capacity(tokens.len());
    // A stack of token slices still to read.
    let mut stack: Vec<(TokenList, usize)> = Vec::new();
    let mut budget = 1000;
    let mut pos = 0;
    loop {
        let t = if let Some((list, k)) = stack.last_mut() {
            if *k == list.len() {
                stack.pop();
                continue;
            }
            *k += 1;
            list[*k - 1]
        } else if pos < tokens.len() {
            pos += 1;
            tokens[pos - 1]
        } else {
            break;
        };
        if !t.is_cs() {
            out.push(t);
            continue;
        }
        let cs = t.cs_id();
        let m = e.eqtb.meaning(cs);
        if !m.cmd.is_expandable() {
            if cs == protect {
                return None;
            }
            out.push(t);
            continue;
        }
        budget -= 1;
        if budget == 0 {
            return None;
        }
        if matches!(m.cmd, Cmd::Call | Cmd::LongCall) {
            let mac = m.mac.as_ref()?;
            if mac.protected {
                out.push(t);
                continue;
            }
            if mac.tokens.first() != Some(&Token::END_MATCH) || stack.len() > 100 {
                return None;
            }
            let body: TokenList = Rc::from(&mac.tokens[1..]);
            stack.push((body, 0));
            continue;
        }
        if m.cmd == the.cmd && m.chr == the.chr {
            // \the of a register: its digits (not expanded further).
            let r = match stack.last_mut() {
                Some((list, k)) if *k < list.len() => {
                    *k += 1;
                    list[*k - 1]
                }
                Some(_) => return None,
                None if pos < tokens.len() => {
                    pos += 1;
                    tokens[pos - 1]
                }
                None => return None,
            };
            if !r.is_cs() {
                return None;
            }
            let rm = e.eqtb.meaning(r.cs_id());
            if rm.chr < REG_OFFSET {
                return None;
            }
            let i = (rm.chr - REG_OFFSET) as usize;
            let text = match rm.cmd {
                Cmd::AssignDimen => {
                    let mut v = pgfdim::print(e.eqtb.dimen[i].val);
                    v.extend_from_slice(b"pt");
                    v
                }
                Cmd::AssignInt => e.eqtb.count[i].val.to_string().into_bytes(),
                _ => return None,
            };
            out.extend(text.into_iter().map(|c| Token::other(u32::from(c))));
            continue;
        }
        return None;
    }
    Some(out)
}

fn lex(e: &Engine, tokens: &[Token], scratch: (u32, u32)) -> Option<Vec<Tk>> {
    let mut s = Vec::with_capacity(tokens.len() + 5);
    for &t in tokens {
        if t.is_cs() {
            let cs = t.cs_id();
            let m = e.eqtb.meaning(cs);
            if m.chr < REG_OFFSET {
                return None;
            }
            let r = m.chr - REG_OFFSET;
            match m.cmd {
                Cmd::AssignDimen if r != scratch.0 => {
                    s.push(Tk::Dimen(e.eqtb.dimen[r as usize].val, cs));
                }
                Cmd::AssignInt if r != scratch.1 => {
                    s.push(Tk::Count(e.eqtb.count[r as usize].val, cs));
                }
                _ => return None,
            }
            continue;
        }
        let (c, cat) = (t.chr(), t.cmd_code() as u8);
        if c > 0x7F {
            return None;
        }
        let c = c as u8;
        let ok = match cat {
            10 => c == b' ',
            11 => c.is_ascii_alphabetic(),
            12 => c.is_ascii_alphanumeric() || b".+-*/^()".contains(&c),
            7 => c == b'^',
            _ => false,
        };
        if !ok {
            return None;
        }
        if cat != 10 {
            s.push(Tk::Ch(c, cat));
        }
    }
    s.extend([Tk::End; 4]);
    Some(s)
}

fn run_parse(e: &mut Engine, _args: &[TokenList]) -> bool {
    if e.eqtb.int(ip::GLOBALDEFS) != 0
        || e.after_token.0 != 0
        || e.eqtb.int(ip::ESCAPECHAR) != i32::from(b'\\')
    {
        return false;
    }
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        if st.is_none() {
            *st = Some(State::new(e));
        }
        let st = st.as_mut().unwrap();
        if !st.check(e, 0) {
            return false;
        }
        let misc = st.misc.clone();
        let id = |m: M| misc[m as usize];
        if !same(e, id(M::IfFloat), id(M::IfFalse)) {
            return false;
        }
        let Some(mut arg) = collect_arg(e) else {
            return false;
        };
        let Some(expanded) = expand_arg(e, &arg.tokens, &misc) else {
            if super::debug() {
                eprintln!("[native] pgfmath declines (expansion)");
            }
            return false;
        };
        arg.tokens = expanded;
        // The fast path: digits and points only.
        let fast = arg.tokens.iter().all(|t| {
            !t.is_cs()
                && matches!(t.cmd_code(), 11 | 12)
                && t.chr() < 0x80
                && is_numeric(t.chr() as u8)
        });
        let outcome = if fast {
            let last = arg.tokens.last().map(|t| {
                e.hash
                    .lookup(format!("pgfmath@token@numeric@{}", t.chr() as u8 as char).as_bytes())
                    .unwrap_or(crate::hash::NO_CS)
            });
            Some((arg.tokens.clone(), false, 0, last, None))
        } else {
            slow(e, st, &misc, &arg.tokens).map(|(r, units, loops, font_name)| {
                let r = r.into_iter().map(|c| Token::other(u32::from(c))).collect();
                (r, units, loops, Some(id(M::Specials)), font_name)
            })
        };
        if super::debug() {
            let mut text = String::new();
            for t in &arg.tokens {
                if t.is_cs() {
                    text.push('\\');
                    text.push_str(&String::from_utf8_lossy(e.hash.name(t.cs_id())));
                    text.push(' ');
                } else {
                    text.push(char::from_u32(t.chr()).unwrap_or('?'));
                }
            }
            let what = if outcome.is_some() {
                "native"
            } else {
                "declined"
            };
            eprintln!("[native] pgfmath {what}: {text}");
        }
        let Some((result, units, loops, last_cs, font_name)) = outcome else {
            return false;
        };
        // Commit: consume the argument, then the assignments.
        for _ in 0..arg.pops {
            e.end_token_list();
        }
        if let Some(Level::Tokens(t)) = e.input.stack.last_mut() {
            t.loc = arg.loc;
        }
        let truth = |b: bool| {
            e.eqtb
                .meaning(id(if b { M::IfTrue } else { M::IfFalse }))
                .clone()
        };
        let (u, f) = (truth(units), truth(false));
        e.geq_define(Loc::Cs(id(M::UnitsDeclared)), Val::Meaning(u));
        e.geq_define(Loc::Cs(id(M::MathUnitsDeclared)), Val::Meaning(f));
        if loops > 0 {
            let body = std::iter::once(Token::END_MATCH)
                .chain(
                    (loops + 1)
                        .to_string()
                        .bytes()
                        .map(|c| Token::other(u32::from(c))),
                )
                .collect::<Vec<_>>();
            e.geq_define(Loc::Cs(id(M::LoopTemp)), macro_val(body));
        }
        if let Some(x) = font_name {
            e.geq_define(
                Loc::Cs(id(M::FontName)),
                macro_val(vec![Token::END_MATCH, Token::cs(x)]),
            );
        }
        let mut body = vec![Token::END_MATCH];
        body.extend(result);
        e.eq_define(Loc::Cs(id(M::Result)), macro_val(body));
        if let Some(cs) = last_cs {
            e.last_cs_name = cs;
        }
        e.native_insert(vec![Token::cs(id(M::IgnoreSpaces))]);
        true
    })
}

fn why<T>(reason: &str) -> Option<T> {
    if super::debug() {
        eprintln!("[native] pgfmath declines ({reason})");
    }
    None
}

fn macro_val(tokens: Vec<Token>) -> Val {
    Val::Meaning(Meaning {
        cmd: Cmd::Call,
        chr: 0,
        mac: Some(Rc::new(Macro::new(false, Rc::from(tokens)))),
    })
}

/// The slow path: result digits, units flag, `\pgfmathloop` iterations,
/// new `\font@name`.
type Slow = (Vec<u8>, bool, u32, Option<CsId>);

fn slow(e: &Engine, st: &mut State, misc: &[CsId], tokens: &[Token]) -> Option<Slow> {
    let id = |m: M| misc[m as usize];
    if !st.check(e, 1)
        || !st.check(e, 2)
        || (st.groups[2].fp == FONT_RAGGED && !st.ragged.check(e))
        || !same(e, id(M::IfOctal), id(M::IfTrue))
        || !same(e, id(M::PostParse), id(M::Relax))
    {
        return why("dependencies");
    }
    let Some((font, font_name)) = selectfont_font(e, misc) else {
        return why("selectfont");
    };
    let reg = |m: M| e.eqtb.meaning(id(m)).chr.wrapping_sub(REG_OFFSET);
    let Some(s) = lex(e, tokens, (reg(M::PgfmathDimen), reg(M::PgfmathCount))) else {
        return why("tokens");
    };
    // The first token that is not a digit or point must not be "numeric"
    // either (\pgfmathparse@trynumber@loop).
    let relax = e.eqtb.meaning(id(M::Relax)).clone();
    let mut p = Parser {
        e,
        relax: &relax,
        s,
        i: 0,
        pending: None,
        token: Tk::End,
        next: Tk::End,
        number: Vec::new(),
        octal: false,
        ops: Vec::new(),
        vals: Vec::new(),
        result: None,
        units: false,
        loops: 0,
        pow_used: false,
        font,
        name: Vec::new(),
    };
    if let Some(&t) = tokens
        .iter()
        .find(|t| t.is_cs() || !is_numeric(t.chr() as u8))
    {
        let first = p.s.iter().copied().find(|&k| match k {
            Tk::Ch(c, _) => !is_numeric(c),
            _ => true,
        });
        if !t.is_cs() && t.cmd_code() == 10 {
            // a space: no table lookup
        } else if let Some(k) = first
            && p.table("pgfmath@token@numeric@", b"", &[k], "")
        {
            return None;
        }
    }
    if p.s
        .iter()
        .any(|t| matches!(t, Tk::Ch(c, 11) if c.is_ascii_digit()))
    {
        return None; // digits of category letter
    }
    if p.operand().is_err() {
        return why("parse");
    }
    if p.pow_used && !same(e, id(M::PgfX), id(M::PgfmathX)) {
        return None;
    }
    Some((p.result?, p.units, p.loops, font_name))
}
