//! Compilation of pattern trees into instructions for the matching machine.
//!
//! The instruction set is the parsing machine of Medeiros and Ierusalimschy
//! (*A Parsing Machine for PEGs*, 2008), which the LPeg paper builds on: a
//! backtracking machine whose stack holds choice points and return
//! addresses. Ordered choice pushes a choice point, `Commit` drops it,
//! repetitions reuse one choice point through `PartialCommit`, and
//! predicates restore the position with `BackCommit` or fail twice.
//!
//! Optimizations that keep the backtrack stack small, which matter because
//! the stack has a limit that scripts can hit (`lpeg.setmaxstack`):
//!
//! * a choice whose first alternative can only fail on its first character,
//!   or whose alternatives start with disjoint characters, needs no choice
//!   point: a test instruction picks the alternative;
//! * otherwise a test of the first character still skips pushing a choice
//!   point when the first alternative cannot match;
//! * repetitions of single characters become `Span`;
//! * a call followed by a return becomes a jump (tail call).

use std::rc::Rc;

use mlua::Lua;

use crate::LpErr;
use crate::tree::{self, Cap, CharSet, FirstCtx, Grammar, Node, too_deep_at};

/// Largest program the compiler produces.
const MAX_CODE: usize = 1 << 26;

/// One machine instruction. Targets are instruction indices.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Inst {
    /// Consume one character.
    Any,
    /// Consume `n` characters.
    AnyN(u32),
    /// Consume the given character.
    Char(u8),
    /// Consume a character of set `n`.
    Set(u32),
    /// Consume literal `n`.
    Str(u32),
    /// Consume as many characters of set `n` as possible.
    Span(u32),
    /// Jump unless a character is available.
    TestAny(u32),
    /// Jump unless the next character is the given one.
    TestChar(u8, u32),
    /// Jump unless the next character is in set `n`.
    TestSet(u32, u32),
    /// Move back `n` characters (fail if impossible).
    Behind(u32),
    /// Return from a rule.
    Ret,
    /// Successful end of the match.
    End,
    /// Push a choice point resuming at the target.
    Choice(u32),
    /// Jump.
    Jmp(u32),
    /// Call a rule.
    Call(u32),
    /// Drop the top choice point and jump.
    Commit(u32),
    /// Update the top choice point to the current state and jump.
    PartialCommit(u32),
    /// Pop the top choice point, restoring its position, and jump.
    BackCommit(u32),
    /// Drop the top choice point and fail.
    FailTwice,
    /// Fail.
    Fail,
    /// Open capture with definition `n`.
    OpenCap(u32),
    /// Close the innermost open capture.
    CloseCap,
    /// A capture of definition `n` over the last `len` characters.
    FullCap(u32, u32),
    /// Close the innermost match-time capture and run its function.
    CloseRunTime,
}

/// A compiled pattern.
pub(crate) struct Program {
    pub code: Vec<Inst>,
    pub sets: Vec<CharSet>,
    pub strs: Vec<Rc<[u8]>>,
    pub caps: Vec<Cap>,
}

struct GramCtx {
    addr: Vec<u32>,
    calls: Vec<(usize, u32)>,
}

struct Gen<'a> {
    lua: &'a Lua,
    code: Vec<Inst>,
    sets: Vec<CharSet>,
    strs: Vec<Rc<[u8]>>,
    caps: Vec<Cap>,
    grams: Vec<GramCtx>,
    firsts: Vec<FirstCtx>,
}

/// Compiles a pattern tree.
pub(crate) fn compile(lua: &Lua, p: &Node) -> Result<Program, LpErr> {
    let mut g = Gen {
        lua,
        code: Vec::new(),
        sets: Vec::new(),
        strs: Vec::new(),
        caps: Vec::new(),
        grams: Vec::new(),
        firsts: vec![FirstCtx::new(None)],
    };
    g.emit_node(p, 0)?;
    g.emit(Inst::End)?;
    let mut code = g.code;
    optimize(&mut code);
    Ok(Program {
        code,
        sets: g.sets,
        strs: g.strs,
        caps: g.caps,
    })
}

fn target(i: &Inst) -> Option<u32> {
    match *i {
        Inst::TestAny(t)
        | Inst::TestChar(_, t)
        | Inst::TestSet(_, t)
        | Inst::Choice(t)
        | Inst::Jmp(t)
        | Inst::Call(t)
        | Inst::Commit(t)
        | Inst::PartialCommit(t)
        | Inst::BackCommit(t) => Some(t),
        _ => None,
    }
}

fn set_target(i: &mut Inst, t: u32) {
    match i {
        Inst::TestAny(x)
        | Inst::TestChar(_, x)
        | Inst::TestSet(_, x)
        | Inst::Choice(x)
        | Inst::Jmp(x)
        | Inst::Call(x)
        | Inst::Commit(x)
        | Inst::PartialCommit(x)
        | Inst::BackCommit(x) => *x = t,
        _ => {}
    }
}

/// Jump threading and tail calls.
fn optimize(code: &mut [Inst]) {
    let final_target = |code: &[Inst], mut t: u32| {
        for _ in 0..100 {
            match code[t as usize] {
                Inst::Jmp(u) if u != t => t = u,
                _ => break,
            }
        }
        t
    };
    for pc in 0..code.len() {
        if let Some(t) = target(&code[pc]) {
            let f = final_target(code, t);
            set_target(&mut code[pc], f);
            if let Inst::Jmp(_) = code[pc]
                && let Inst::Ret = code[f as usize]
            {
                code[pc] = Inst::Ret;
            }
        }
    }
    for pc in 0..code.len().saturating_sub(1) {
        if let (Inst::Call(t), Inst::Ret) = (code[pc], code[pc + 1]) {
            code[pc] = Inst::Jmp(t);
        }
    }
}

impl Gen<'_> {
    fn here(&self) -> u32 {
        self.code.len() as u32
    }

    fn emit(&mut self, i: Inst) -> Result<usize, LpErr> {
        if self.code.len() >= MAX_CODE {
            return Err(LpErr::Msg("pattern too big".into()));
        }
        self.code.push(i);
        Ok(self.code.len() - 1)
    }

    fn patch_here(&mut self, at: usize) {
        let h = self.here();
        set_target(&mut self.code[at], h);
    }

    fn set_index(&mut self, s: CharSet) -> u32 {
        if let Some(i) = self.sets.iter().position(|x| *x == s) {
            return i as u32;
        }
        self.sets.push(s);
        (self.sets.len() - 1) as u32
    }

    /// Emits a test that jumps (to a target patched later) unless the next
    /// character is in `s`.
    fn emit_test(&mut self, s: CharSet) -> Result<usize, LpErr> {
        let i = if s.is_full() {
            Inst::TestAny(0)
        } else if let Some(c) = s.single_char() {
            Inst::TestChar(c, 0)
        } else {
            Inst::TestSet(self.set_index(s), 0)
        };
        self.emit(i)
    }

    /// [`tree::headfail`] in the grammar being compiled.
    fn headfail(&self, p: &Node) -> bool {
        let g = self.firsts.last().and_then(|c| c.grammar.as_deref());
        tree::headfail_in(p, g, 0)
    }

    fn first(&mut self, p: &Node) -> Result<(CharSet, bool), LpErr> {
        let mut ctx = self.firsts.pop().unwrap_or_else(|| FirstCtx::new(None));
        let r = tree::first(p, CharSet::FULL, &mut ctx, 0);
        self.firsts.push(ctx);
        r.map(|(s, e)| (s, e != tree::NEEDS_CHAR))
    }

    fn gen_set(&mut self, s: CharSet) -> Result<(), LpErr> {
        let i = if s.is_full() {
            Inst::Any
        } else if s == CharSet::EMPTY {
            Inst::Fail
        } else if let Some(c) = s.single_char() {
            Inst::Char(c)
        } else {
            Inst::Set(self.set_index(s))
        };
        self.emit(i)?;
        Ok(())
    }

    fn emit_node(&mut self, p: &Node, depth: u32) -> Result<(), LpErr> {
        if too_deep_at(depth) {
            return Err(LpErr::Msg("pattern too complex".into()));
        }
        match p {
            Node::True => {}
            Node::False => {
                self.emit(Inst::Fail)?;
            }
            Node::Any(1) => {
                self.emit(Inst::Any)?;
            }
            Node::Any(n) => {
                self.emit(Inst::AnyN(*n))?;
            }
            Node::Set(s) => self.gen_set(*s)?,
            Node::Str(s) => {
                self.strs.push(s.clone());
                let i = (self.strs.len() - 1) as u32;
                self.emit(Inst::Str(i))?;
            }
            Node::Seq(..) => {
                let mut items = Vec::new();
                tree::flatten_seq(p, &mut items);
                for it in items {
                    self.emit_node(it, depth + 1)?;
                }
            }
            Node::Choice(..) => self.gen_choice(p, depth)?,
            Node::Rep(b) => {
                if let Some(s) = tree::as_charset(b) {
                    let i = self.set_index(s);
                    self.emit(Inst::Span(i))?;
                } else if self.headfail(b) {
                    let (f, _) = self.first(b)?;
                    let top = self.here();
                    let t = self.emit_test(f)?;
                    self.emit_node(b, depth + 1)?;
                    self.emit(Inst::Jmp(top))?;
                    self.patch_here(t);
                } else {
                    // As a choice: a body that needs a character in its
                    // first set is not run on another (observed: its
                    // match-time captures are not called, as in LPeg).
                    let (f, empty) = self.first(b)?;
                    let test = !empty && !f.is_full();
                    let top = self.here();
                    let t = if test { Some(self.emit_test(f)?) } else { None };
                    let c = self.emit(Inst::Choice(0))?;
                    let body = self.here();
                    self.emit_node(b, depth + 1)?;
                    if test {
                        self.emit(Inst::Commit(top))?;
                    } else {
                        self.emit(Inst::PartialCommit(body))?;
                    }
                    self.patch_here(c);
                    if let Some(t) = t {
                        self.patch_here(t);
                    }
                }
            }
            Node::RepMax(b, n) => {
                let n = *n;
                if n as usize > MAX_CODE {
                    return Err(LpErr::Msg("pattern too big".into()));
                }
                if self.headfail(b) {
                    let (f, _) = self.first(b)?;
                    let mut tests = Vec::new();
                    for _ in 0..n {
                        tests.push(self.emit_test(f)?);
                        self.emit_node(b, depth + 1)?;
                    }
                    for t in tests {
                        self.patch_here(t);
                    }
                } else if let (f, false) = self.first(b)?
                    && !f.is_full()
                {
                    // Each iteration as a choice with a test (see Rep).
                    let mut ends = Vec::new();
                    for _ in 0..n {
                        ends.push(self.emit_test(f)?);
                        ends.push(self.emit(Inst::Choice(0))?);
                        self.emit_node(b, depth + 1)?;
                        let next = self.here() + 1;
                        self.emit(Inst::Commit(next))?;
                    }
                    for e in ends {
                        self.patch_here(e);
                    }
                } else {
                    let c = self.emit(Inst::Choice(0))?;
                    for k in 0..n {
                        self.emit_node(b, depth + 1)?;
                        let next = self.here() + 1;
                        if k + 1 < n {
                            self.emit(Inst::PartialCommit(next))?;
                        } else {
                            self.emit(Inst::Commit(next))?;
                        }
                    }
                    self.patch_here(c);
                }
            }
            Node::Not(b) => {
                if let Some(s) = tree::as_charset(b) {
                    let t = self.emit_test(s)?;
                    self.emit(Inst::Fail)?;
                    self.patch_here(t);
                } else {
                    // A pattern that cannot match without consuming input
                    // fails on a character outside its first set: the
                    // predicate then succeeds without running it (observed:
                    // its match-time captures are not called, as in LPeg).
                    let (f, empty) = self.first(b)?;
                    let t = if !empty && !f.is_full() {
                        Some(self.emit_test(f)?)
                    } else {
                        None
                    };
                    let c = self.emit(Inst::Choice(0))?;
                    self.emit_node(b, depth + 1)?;
                    self.emit(Inst::FailTwice)?;
                    self.patch_here(c);
                    if let Some(t) = t {
                        self.patch_here(t);
                    }
                }
            }
            Node::And(b) => {
                let c = self.emit(Inst::Choice(0))?;
                self.emit_node(b, depth + 1)?;
                let bc = self.emit(Inst::BackCommit(0))?;
                self.patch_here(c);
                self.emit(Inst::Fail)?;
                self.patch_here(bc);
            }
            Node::Behind(b, n) => {
                let c = self.emit(Inst::Choice(0))?;
                self.emit(Inst::Behind(*n))?;
                self.emit_node(b, depth + 1)?;
                let bc = self.emit(Inst::BackCommit(0))?;
                self.patch_here(c);
                self.emit(Inst::Fail)?;
                self.patch_here(bc);
            }
            Node::Capture(cap, b) => {
                self.caps.push(cap.clone());
                let def = (self.caps.len() - 1) as u32;
                match cap {
                    Cap::RunTime(_) => {
                        self.emit(Inst::OpenCap(def))?;
                        self.emit_node(b, depth + 1)?;
                        self.emit(Inst::CloseRunTime)?;
                    }
                    _ => {
                        let fixed = if tree::has_local_captures(b, 0) {
                            None
                        } else {
                            tree::fixed_len(b, None, &mut Vec::new(), 0)?
                        };
                        match fixed {
                            Some(len) => {
                                self.emit_node(b, depth + 1)?;
                                self.emit(Inst::FullCap(def, len))?;
                            }
                            None => {
                                self.emit(Inst::OpenCap(def))?;
                                self.emit_node(b, depth + 1)?;
                                self.emit(Inst::CloseCap)?;
                            }
                        }
                    }
                }
            }
            Node::Open(k) => {
                let name = crate::rule_name(self.lua, k);
                return Err(LpErr::Msg(format!("rule '{name}' used outside a grammar")));
            }
            Node::Call(i) => {
                let at = self.emit(Inst::Call(0))?;
                if let Some(g) = self.grams.last_mut() {
                    g.calls.push((at, *i));
                }
            }
            Node::Grammar(g) => self.gen_grammar(g, depth)?,
        }
        Ok(())
    }

    fn gen_choice(&mut self, p: &Node, depth: u32) -> Result<(), LpErr> {
        let mut alts = Vec::new();
        tree::flatten_choice(p, &mut alts);
        let n = alts.len();
        let mut firsts = Vec::with_capacity(n);
        for a in &alts {
            firsts.push(self.first(a)?);
        }
        // First sets of the remaining alternatives, from each index on.
        let mut rest = vec![(CharSet::EMPTY, false); n + 1];
        for k in (0..n).rev() {
            rest[k] = (
                rest[k + 1].0.union(&firsts[k].0),
                rest[k + 1].1 || firsts[k].1,
            );
        }
        let mut ends = Vec::new();
        for (k, a) in alts.iter().enumerate() {
            if k + 1 == n {
                self.emit_node(a, depth + 1)?;
                break;
            }
            let (f1, e1) = firsts[k];
            let (f2, e2) = rest[k + 1];
            if !e1 && (self.headfail(a) || (!e2 && f1.disjoint(&f2))) {
                let t = self.emit_test(f1)?;
                self.emit_node(a, depth + 1)?;
                ends.push(self.emit(Inst::Jmp(0))?);
                self.patch_here(t);
            } else if !e1 {
                let t = self.emit_test(f1)?;
                let c = self.emit(Inst::Choice(0))?;
                self.emit_node(a, depth + 1)?;
                ends.push(self.emit(Inst::Commit(0))?);
                self.patch_here(t);
                self.patch_here(c);
            } else {
                let c = self.emit(Inst::Choice(0))?;
                self.emit_node(a, depth + 1)?;
                ends.push(self.emit(Inst::Commit(0))?);
                self.patch_here(c);
            }
        }
        for e in ends {
            self.patch_here(e);
        }
        Ok(())
    }

    fn gen_grammar(&mut self, g: &Rc<Grammar>, depth: u32) -> Result<(), LpErr> {
        self.grams.push(GramCtx {
            addr: vec![0; g.rules.len()],
            calls: Vec::new(),
        });
        self.firsts.push(FirstCtx::new(Some(g.clone())));
        let call = self.emit(Inst::Call(0))?;
        let jmp = self.emit(Inst::Jmp(0))?;
        for (i, r) in g.rules.iter().enumerate() {
            let h = self.here();
            if let Some(ctx) = self.grams.last_mut() {
                ctx.addr[i] = h;
            }
            self.emit_node(&r.body, depth + 1)?;
            self.emit(Inst::Ret)?;
        }
        self.patch_here(jmp);
        self.firsts.pop();
        let ctx = self.grams.pop().unwrap_or(GramCtx {
            addr: vec![0],
            calls: Vec::new(),
        });
        set_target(&mut self.code[call], ctx.addr[0]);
        for (at, rule) in ctx.calls {
            set_target(&mut self.code[at], ctx.addr[rule as usize]);
        }
        Ok(())
    }
}
