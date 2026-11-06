//! Pattern trees and their static analyses.
//!
//! A pattern is an immutable tree of [`Node`]s shared through `Rc`, so
//! combining patterns never copies their operands. Sequences and choices
//! are binary nodes; scripts build long chains of them (`p = p * x` in a
//! loop), so every analysis walks those spines iteratively and recurses only
//! into the other node kinds. That recursion is bounded by [`MAX_DEPTH`] and by a
//! limit on stack usage.
//!
//! The analyses follow the definitions of the LPeg paper (Ierusalimschy,
//! *A Text Pattern-Matching Tool based on Parsing Expression Grammars*,
//! 2009): whether a pattern can succeed without consuming input
//! ([`nullable`]), whether it can fail ([`nofail`]), whether it can only fail
//! on its first character ([`headfail`]), the set of characters that can
//! start a match ([`first`]) and the length of the strings it matches when
//! that length is fixed ([`fixed_len`]).

use std::collections::HashMap;
use std::rc::Rc;

use mlua::Value;

use crate::LpErr;

/// Maximum nesting of non-sequence, non-choice nodes (plus rule calls)
/// that the recursive algorithms accept. The stack guard
/// ([`crate::stack_ok`]) usually stops them earlier.
pub(crate) const MAX_DEPTH: u32 = 10_000;

/// Whether a recursive algorithm at nesting `depth` must give up.
pub(crate) fn too_deep_at(depth: u32) -> bool {
    depth > MAX_DEPTH || !crate::stack_ok()
}

/// Maximum number of rules in a grammar.
pub(crate) const MAX_RULES: usize = 1000;

/// Maximum length of a look-behind pattern.
pub(crate) const MAX_BEHIND: u32 = 255;

/// A shared pattern tree.
pub(crate) type P = Rc<Node>;

/// A set of bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct CharSet(pub [u64; 4]);

impl CharSet {
    pub const EMPTY: CharSet = CharSet([0; 4]);
    pub const FULL: CharSet = CharSet([u64::MAX; 4]);

    pub fn single(c: u8) -> CharSet {
        let mut s = CharSet::EMPTY;
        s.insert(c);
        s
    }

    pub fn range(lo: u8, hi: u8) -> CharSet {
        let mut s = CharSet::EMPTY;
        for c in lo..=hi {
            s.insert(c);
        }
        s
    }

    #[inline(always)]
    pub fn has(&self, c: u8) -> bool {
        (self.0[(c >> 6) as usize] >> (c & 63)) & 1 != 0
    }

    pub fn insert(&mut self, c: u8) {
        self.0[(c >> 6) as usize] |= 1 << (c & 63);
    }

    pub fn union(&self, o: &CharSet) -> CharSet {
        let mut r = *self;
        for i in 0..4 {
            r.0[i] |= o.0[i];
        }
        r
    }

    pub fn minus(&self, o: &CharSet) -> CharSet {
        let mut r = *self;
        for i in 0..4 {
            r.0[i] &= !o.0[i];
        }
        r
    }

    pub fn intersect(&self, o: &CharSet) -> CharSet {
        let mut r = *self;
        for i in 0..4 {
            r.0[i] &= o.0[i];
        }
        r
    }

    pub fn complement(&self) -> CharSet {
        CharSet::FULL.minus(self)
    }

    pub fn disjoint(&self, o: &CharSet) -> bool {
        (0..4).all(|i| self.0[i] & o.0[i] == 0)
    }

    pub fn count(&self) -> u32 {
        self.0.iter().map(|w| w.count_ones()).sum()
    }

    pub fn is_full(&self) -> bool {
        *self == CharSet::FULL
    }

    /// The only element, if the set has exactly one.
    pub fn single_char(&self) -> Option<u8> {
        if self.count() != 1 {
            return None;
        }
        (0..=255u8).find(|&c| self.has(c))
    }
}

/// Capture kinds, with their data.
#[derive(Clone)]
pub(crate) enum Cap {
    /// `lpeg.C`: the matched substring, then the nested values.
    Simple,
    /// `lpeg.Cp`.
    Position,
    /// `lpeg.Cc` with at least one value.
    Const(Rc<[Value]>),
    /// `lpeg.Carg(n)`, 1-based.
    Arg(u32),
    /// `lpeg.Cb(key)`.
    Back(Value),
    /// `lpeg.Cg`, anonymous (`None`) or named.
    Group(Option<Value>),
    /// `lpeg.Ct`.
    Table,
    /// `lpeg.Cs`.
    Subst,
    /// `lpeg.Cf` with its function.
    Fold(Value),
    /// `patt / n`.
    Num(u32),
    /// `patt / "string"`.
    Str(Rc<[u8]>),
    /// `patt / table`.
    Query(Value),
    /// `patt / function`.
    Func(Value),
    /// `lpeg.Cmt` with its function (evaluated during the match).
    RunTime(Value),
}

/// A pattern tree node.
pub(crate) enum Node {
    /// Always succeeds without consuming input.
    True,
    /// Always fails.
    False,
    /// Exactly `n >= 1` characters.
    Any(u32),
    /// One character of the set.
    Set(CharSet),
    /// A literal of at least two bytes.
    Str(Rc<[u8]>),
    /// `a * b`.
    Seq(P, P),
    /// `a + b` (ordered choice).
    Choice(P, P),
    /// `p^0` (possessive).
    Rep(P),
    /// `p^-n` with `n >= 1`.
    RepMax(P, u32),
    /// `-p`.
    Not(P),
    /// `#p`.
    And(P),
    /// `lpeg.B(p)`, with the fixed length of `p`.
    Behind(P, u32),
    /// A capture around a pattern.
    Capture(Cap, P),
    /// `lpeg.V(key)` not yet bound to a grammar.
    Open(Value),
    /// A call to rule `n` of the innermost enclosing grammar.
    Call(u32),
    /// A closed grammar.
    Grammar(Rc<Grammar>),
}

/// A grammar: rule 0 is the initial rule.
pub(crate) struct Grammar {
    pub rules: Vec<Rule>,
    /// Whether each rule can match the empty string.
    pub nullable: Vec<bool>,
}

/// A grammar rule.
pub(crate) struct Rule {
    /// Display form of the key for error messages.
    pub name: String,
    pub body: P,
}

fn too_deep() -> LpErr {
    LpErr::Msg("pattern too complex".into())
}

/// Appends the operands of a chain of sequences (in order) to `out`.
pub(crate) fn flatten_seq<'a>(p: &'a Node, out: &mut Vec<&'a Node>) {
    let mut stack = vec![p];
    while let Some(n) = stack.pop() {
        if let Node::Seq(a, b) = n {
            stack.push(b);
            stack.push(a);
        } else {
            out.push(n);
        }
    }
}

/// Appends the alternatives of a chain of choices (in order) to `out`.
pub(crate) fn flatten_choice<'a>(p: &'a Node, out: &mut Vec<&'a Node>) {
    let mut stack = vec![p];
    while let Some(n) = stack.pop() {
        if let Node::Choice(a, b) = n {
            stack.push(b);
            stack.push(a);
        } else {
            out.push(n);
        }
    }
}

// ---------------------------------------------------------------------
// Constructors with the algebraic simplifications LPeg documents.

/// The set matched by a single-character pattern.
pub(crate) fn as_charset(p: &Node) -> Option<CharSet> {
    match p {
        Node::Set(s) => Some(*s),
        Node::Any(1) => Some(CharSet::FULL),
        _ => None,
    }
}

/// `a * b`.
pub(crate) fn seq(a: P, b: P) -> P {
    match (&*a, &*b) {
        (Node::False, _) => a,
        (Node::True, _) => b,
        (_, Node::True) => a,
        _ => Rc::new(Node::Seq(a, b)),
    }
}

/// `a + b`. When `a` cannot fail, `b` is unreachable and LPeg drops it
/// (observable through `lpeg.B` and grammar checks).
pub(crate) fn choice(a: P, b: P) -> P {
    if let (Some(x), Some(y)) = (as_charset(&a), as_charset(&b)) {
        return set_node(x.union(&y));
    }
    if nofail(&a, 0) {
        return a;
    }
    match (&*a, &*b) {
        (Node::False, _) => b,
        (_, Node::False) => a,
        _ => Rc::new(Node::Choice(a, b)),
    }
}

/// A one-character pattern. An empty set stays a (failing) set: unlike
/// `false`, it has length 1 for `lpeg.B`.
pub(crate) fn set_node(s: CharSet) -> P {
    if s.is_full() {
        Rc::new(Node::Any(1))
    } else {
        Rc::new(Node::Set(s))
    }
}

/// `a - b`.
pub(crate) fn diff(a: P, b: P) -> P {
    if let (Some(x), Some(y)) = (as_charset(&a), as_charset(&b)) {
        return set_node(x.minus(&y));
    }
    seq(Rc::new(Node::Not(b)), a)
}

/// The pattern for `lpeg.P(n)`.
pub(crate) fn any_n(n: i64) -> P {
    if n == 0 {
        Rc::new(Node::True)
    } else if n > 0 {
        Rc::new(Node::Any(n as u32))
    } else {
        let m = n.unsigned_abs().min(u32::MAX as u64) as u32;
        Rc::new(Node::Not(Rc::new(Node::Any(m))))
    }
}

/// The pattern for a literal string.
pub(crate) fn literal(s: &[u8]) -> P {
    match s.len() {
        0 => Rc::new(Node::True),
        1 => Rc::new(Node::Set(CharSet::single(s[0]))),
        _ => Rc::new(Node::Str(s.into())),
    }
}

/// `p^n`: at least `n` repetitions when `n >= 0`, at most `-n` otherwise.
pub(crate) fn repeat(p: P, n: i64) -> Result<P, LpErr> {
    if n >= 0 {
        if nullable(&p, &[], 0)? {
            return Err(LpErr::Msg("loop body may accept empty string".into()));
        }
        let mut r = Rc::new(Node::Rep(p.clone()));
        // The sequence as it is, not simplified as `*` simplifies it
        // (observed: lpeg.B(P(false)^1) has no fixed length in LPeg).
        for _ in 0..n {
            r = Rc::new(Node::Seq(p.clone(), r));
        }
        Ok(r)
    } else {
        let m = n.unsigned_abs().min(u32::MAX as u64) as u32;
        Ok(Rc::new(Node::RepMax(p, m)))
    }
}

// ---------------------------------------------------------------------
// Analyses.

/// Whether `p` can succeed without consuming input. `rules` gives the
/// answer for calls into the enclosing grammar. Open references count as
/// non-nullable (they are checked again when their grammar is built).
pub(crate) fn nullable(p: &Node, rules: &[bool], depth: u32) -> Result<bool, LpErr> {
    if too_deep_at(depth) {
        return Err(too_deep());
    }
    Ok(match p {
        Node::True => true,
        Node::False | Node::Any(_) | Node::Set(_) | Node::Str(_) => false,
        Node::Seq(..) => {
            let mut items = Vec::new();
            flatten_seq(p, &mut items);
            for it in items {
                if !nullable(it, rules, depth + 1)? {
                    return Ok(false);
                }
            }
            true
        }
        Node::Choice(..) => {
            let mut items = Vec::new();
            flatten_choice(p, &mut items);
            for it in items {
                if nullable(it, rules, depth + 1)? {
                    return Ok(true);
                }
            }
            false
        }
        Node::Rep(_) | Node::RepMax(..) | Node::Not(_) | Node::And(_) | Node::Behind(..) => true,
        Node::Capture(_, b) => nullable(b, rules, depth + 1)?,
        Node::Open(_) => false,
        Node::Call(i) => rules.get(*i as usize).copied().unwrap_or(false),
        Node::Grammar(g) => g.nullable[0],
    })
}

/// Whether `p` can never fail (conservatively, outside of grammars).
pub(crate) fn nofail(p: &Node, depth: u32) -> bool {
    nofail_in(p, None, &mut Vec::new(), depth)
}

/// Whether `p` can never fail; calls refer to rules of `g`.
fn nofail_in(p: &Node, g: Option<&Grammar>, visiting: &mut Vec<u32>, depth: u32) -> bool {
    if too_deep_at(depth) {
        return false;
    }
    match p {
        Node::True | Node::Rep(_) | Node::RepMax(..) => true,
        Node::Seq(..) => {
            let mut items = Vec::new();
            flatten_seq(p, &mut items);
            items.iter().all(|it| nofail_in(it, g, visiting, depth + 1))
        }
        Node::Choice(..) => {
            let mut items = Vec::new();
            flatten_choice(p, &mut items);
            items.iter().any(|it| nofail_in(it, g, visiting, depth + 1))
        }
        Node::And(b) => nofail_in(b, g, visiting, depth + 1),
        Node::Capture(Cap::RunTime(_), _) => false,
        Node::Capture(_, b) => nofail_in(b, g, visiting, depth + 1),
        Node::Call(i) => {
            let Some(g) = g else { return false };
            if visiting.contains(i) {
                return false;
            }
            visiting.push(*i);
            let r = nofail_in(&g.rules[*i as usize].body, Some(g), visiting, depth + 1);
            visiting.pop();
            r
        }
        Node::Grammar(gr) => nofail_in(&gr.rules[0].body, Some(gr), &mut Vec::new(), depth + 1),
        _ => false,
    }
}

/// Whether `p` can fail only on its first character (so that a test of
/// that character decides failure).
/// Calls refer to the rules of `g` (a call is as its
/// rule, as in LPeg 1.0.1, where `a = V"b" * V"a" + ""` with `b = 1`
/// recurses in constant stack).
pub(crate) fn headfail_in(p: &Node, g: Option<&Grammar>, depth: u32) -> bool {
    headfail_rules(p, g, &mut Vec::new(), depth)
}

fn headfail_rules(p: &Node, g: Option<&Grammar>, visiting: &mut Vec<u32>, depth: u32) -> bool {
    if too_deep_at(depth) {
        return false;
    }
    match p {
        Node::Call(i) => {
            let Some(g) = g else { return false };
            if visiting.contains(i) {
                return false;
            }
            visiting.push(*i);
            let r = headfail_rules(&g.rules[*i as usize].body, Some(g), visiting, depth + 1);
            visiting.pop();
            r
        }
        Node::Set(_) | Node::Any(1) => true,
        Node::Str(s) => s.len() == 1,
        Node::Seq(..) => {
            let mut items = Vec::new();
            flatten_seq(p, &mut items);
            headfail_rules(items[0], g, visiting, depth + 1)
                && items[1..]
                    .iter()
                    .all(|it| nofail_in(it, g, &mut Vec::new(), depth + 1))
        }
        Node::Choice(..) => {
            let mut items = Vec::new();
            flatten_choice(p, &mut items);
            items
                .iter()
                .all(|it| headfail_rules(it, g, visiting, depth + 1))
        }
        Node::Capture(Cap::RunTime(_), _) => false,
        Node::Capture(_, b) => headfail_rules(b, g, visiting, depth + 1),
        _ => false,
    }
}

/// How a pattern may succeed, for [`first`].
pub(crate) const NEEDS_CHAR: u8 = 0;
/// It may succeed without consuming input.
pub(crate) const MAY_BE_EMPTY: u8 = 1;
/// It may run a match-time capture without consuming input (with
/// [`MAY_BE_EMPTY`] or alone): no test of the character may come before it.
pub(crate) const RUNS_CODE: u8 = 2;

/// The first-character set of `p` when `follow` holds the characters that
/// may follow it: `(set, how)`. If `how` is [`NEEDS_CHAR`], `p` succeeds
/// only on a character in `set`; otherwise the set also holds what
/// `follow` lets through, and `how` says why it cannot decide (the rules
/// observed in LPeg 1.0.1, whose tests skip match-time captures).
pub(crate) fn first(
    p: &Node,
    follow: CharSet,
    ctx: &mut FirstCtx,
    depth: u32,
) -> Result<(CharSet, u8), LpErr> {
    if too_deep_at(depth) {
        return Err(too_deep());
    }
    Ok(match p {
        Node::True | Node::Behind(..) => (follow, MAY_BE_EMPTY),
        Node::False => (CharSet::EMPTY, NEEDS_CHAR),
        Node::Any(_) => (CharSet::FULL, NEEDS_CHAR),
        Node::Set(s) => (*s, NEEDS_CHAR),
        Node::Str(s) => (CharSet::single(s[0]), NEEDS_CHAR),
        Node::Seq(..) => {
            let mut items = Vec::new();
            flatten_seq(p, &mut items);
            seq_first(&items, follow, ctx, depth + 1)?
        }
        Node::Choice(..) => {
            let mut items = Vec::new();
            flatten_choice(p, &mut items);
            let mut acc = (CharSet::EMPTY, NEEDS_CHAR);
            for it in items {
                let (s, e) = first(it, follow, ctx, depth + 1)?;
                acc = (acc.0.union(&s), acc.1 | e);
            }
            acc
        }
        Node::Rep(b) | Node::RepMax(b, _) => {
            let (s, e) = first(b, follow, ctx, depth + 1)?;
            (s.union(&follow), MAY_BE_EMPTY | (e & RUNS_CODE))
        }
        Node::Not(b) => match as_charset(b) {
            Some(s) => (s.complement(), MAY_BE_EMPTY),
            None => {
                let (_, e) = first(b, CharSet::FULL, ctx, depth + 1)?;
                (follow, MAY_BE_EMPTY | (e & RUNS_CODE))
            }
        },
        Node::And(b) => {
            let (s, e) = first(b, follow, ctx, depth + 1)?;
            (s.intersect(&follow), e)
        }
        Node::Capture(Cap::RunTime(_), b) => {
            let (s, e) = first(b, CharSet::FULL, ctx, depth + 1)?;
            if e == NEEDS_CHAR {
                (s, NEEDS_CHAR)
            } else {
                (CharSet::FULL, RUNS_CODE)
            }
        }
        Node::Capture(_, b) => first(b, follow, ctx, depth + 1)?,
        Node::Open(_) => (CharSet::FULL, MAY_BE_EMPTY | RUNS_CODE),
        Node::Call(i) => ctx.rule_first(*i, follow, depth)?,
        Node::Grammar(g) => {
            let mut sub = FirstCtx::new(Some(g.clone()));
            first(&g.rules[0].body, follow, &mut sub, depth + 1)?
        }
    })
}

/// [`first`] of the sequence `items`.
fn seq_first(
    items: &[&Node],
    follow: CharSet,
    ctx: &mut FirstCtx,
    depth: u32,
) -> Result<(CharSet, u8), LpErr> {
    let Some((head, rest)) = items.split_first() else {
        return Ok((follow, MAY_BE_EMPTY));
    };
    if rest.is_empty() {
        return first(head, follow, ctx, depth);
    }
    // The rest first: an and-predicate at the head intersects with its
    // first set even if its pattern needs a character.
    let (s2, e2) = seq_first(rest, follow, ctx, depth + 1)?;
    let (s1, e1) = first(head, s2, ctx, depth)?;
    Ok(if e1 == NEEDS_CHAR {
        (s1, NEEDS_CHAR)
    } else if (e1 | e2) & RUNS_CODE != 0 {
        (s1, RUNS_CODE | e2)
    } else {
        (s1, e2)
    })
}

/// A rule's [`first`] for one follow set (None while being computed).
type FirstMemo = (CharSet, Option<(CharSet, u8)>);

/// Grammar context and memo for [`first`].
pub(crate) struct FirstCtx {
    pub(crate) grammar: Option<Rc<Grammar>>,
    memo: Vec<Vec<FirstMemo>>,
}

impl FirstCtx {
    pub fn new(grammar: Option<Rc<Grammar>>) -> FirstCtx {
        let n = grammar.as_ref().map_or(0, |g| g.rules.len());
        FirstCtx {
            grammar,
            memo: vec![Vec::new(); n],
        }
    }

    fn rule_first(&mut self, i: u32, follow: CharSet, depth: u32) -> Result<(CharSet, u8), LpErr> {
        let i = i as usize;
        let Some(g) = self.grammar.clone() else {
            return Ok((CharSet::FULL, MAY_BE_EMPTY | RUNS_CODE));
        };
        let Some(memo) = self.memo.get(i) else {
            return Ok((CharSet::FULL, MAY_BE_EMPTY | RUNS_CODE));
        };
        match memo.iter().find(|(f, _)| *f == follow) {
            Some((_, Some(r))) => return Ok(*r),
            // Being computed (a rule reached again without input
            // consumed): undecided.
            Some((_, None)) => return Ok((CharSet::FULL, MAY_BE_EMPTY | RUNS_CODE)),
            None => {}
        }
        self.memo[i].push((follow, None));
        let r = first(&g.rules[i].body, follow, self, depth + 1);
        if let Some(slot) = self.memo[i].iter_mut().find(|(f, _)| *f == follow) {
            slot.1 = r.as_ref().ok().copied();
        }
        r
    }
}

/// The length of every string `p` matches, if it is fixed.
pub(crate) fn fixed_len(
    p: &Node,
    g: Option<&Grammar>,
    visiting: &mut Vec<u32>,
    depth: u32,
) -> Result<Option<u32>, LpErr> {
    if too_deep_at(depth) {
        return Err(too_deep());
    }
    Ok(match p {
        Node::True | Node::False | Node::Not(_) | Node::And(_) | Node::Behind(..) => Some(0),
        Node::Any(n) => Some(*n),
        Node::Set(_) => Some(1),
        Node::Str(s) => Some(s.len() as u32),
        Node::Seq(..) => {
            let mut items = Vec::new();
            flatten_seq(p, &mut items);
            let mut total: u32 = 0;
            for it in items {
                match fixed_len(it, g, visiting, depth + 1)? {
                    Some(n) => total = total.saturating_add(n),
                    None => return Ok(None),
                }
            }
            Some(total)
        }
        Node::Choice(..) => {
            let mut items = Vec::new();
            flatten_choice(p, &mut items);
            let mut len = None;
            for it in items {
                let Some(n) = fixed_len(it, g, visiting, depth + 1)? else {
                    return Ok(None);
                };
                if len.is_some_and(|l| l != n) {
                    return Ok(None);
                }
                len = Some(n);
            }
            len
        }
        // `p^-n` is a nest of optional `p`s: fixed only if `p` matches
        // the empty string.
        Node::RepMax(b, _) => match fixed_len(b, g, visiting, depth + 1)? {
            Some(0) => Some(0),
            _ => None,
        },
        Node::Rep(_) | Node::Open(_) => None,
        Node::Capture(Cap::RunTime(_), _) => None,
        Node::Capture(_, b) => fixed_len(b, g, visiting, depth + 1)?,
        Node::Call(i) => {
            let Some(g) = g else { return Ok(None) };
            if visiting.contains(i) {
                return Ok(None);
            }
            visiting.push(*i);
            let r = fixed_len(&g.rules[*i as usize].body, Some(g), visiting, depth + 1)?;
            visiting.pop();
            r
        }
        Node::Grammar(gr) => fixed_len(&gr.rules[0].body, Some(gr), &mut Vec::new(), depth + 1)?,
    })
}

/// Whether `p` contains captures (following calls).
pub(crate) fn has_captures(
    p: &Node,
    g: Option<&Grammar>,
    visiting: &mut Vec<u32>,
    depth: u32,
) -> Result<bool, LpErr> {
    if too_deep_at(depth) {
        return Err(too_deep());
    }
    Ok(match p {
        Node::Capture(..) => true,
        Node::Seq(..) | Node::Choice(..) => {
            let mut items = Vec::new();
            if matches!(p, Node::Seq(..)) {
                flatten_seq(p, &mut items);
            } else {
                flatten_choice(p, &mut items);
            }
            for it in items {
                if has_captures(it, g, visiting, depth + 1)? {
                    return Ok(true);
                }
            }
            false
        }
        Node::Rep(b) | Node::RepMax(b, _) | Node::Not(b) | Node::And(b) | Node::Behind(b, _) => {
            has_captures(b, g, visiting, depth + 1)?
        }
        Node::Call(i) => {
            let Some(g) = g else { return Ok(false) };
            if visiting.contains(i) {
                return Ok(false);
            }
            visiting.push(*i);
            let r = has_captures(&g.rules[*i as usize].body, Some(g), visiting, depth + 1)?;
            visiting.pop();
            r
        }
        // The rules the initial rule reaches (observed: a capture in a rule
        // no other rule calls does not count for lpeg.B).
        Node::Grammar(gr) => has_captures(&gr.rules[0].body, Some(gr), &mut vec![0], depth + 1)?,
        _ => false,
    })
}

/// Whether `p` contains capture nodes, without following calls (for the
/// code generator, which only needs local information).
pub(crate) fn has_local_captures(p: &Node, depth: u32) -> bool {
    if too_deep_at(depth) {
        return true;
    }
    match p {
        Node::Capture(..) => true,
        Node::Seq(..) | Node::Choice(..) => {
            let mut items = Vec::new();
            if matches!(p, Node::Seq(..)) {
                flatten_seq(p, &mut items);
            } else {
                flatten_choice(p, &mut items);
            }
            items.iter().any(|it| has_local_captures(it, depth + 1))
        }
        Node::Rep(b) | Node::RepMax(b, _) | Node::Not(b) | Node::And(b) | Node::Behind(b, _) => {
            has_local_captures(b, depth + 1)
        }
        // Calls may reach captures; be conservative.
        Node::Call(_) | Node::Grammar(_) | Node::Open(_) => true,
        _ => false,
    }
}

// ---------------------------------------------------------------------
// Grammars.

/// Errors found while closing a grammar.
pub(crate) enum GrammarErr {
    Undefined(Value),
    LeftRec(u32),
    EmptyLoop(u32),
    Other(LpErr),
}

impl From<LpErr> for GrammarErr {
    fn from(e: LpErr) -> Self {
        GrammarErr::Other(e)
    }
}

/// Replaces open references by calls, given the rule keys. Shared
/// subtrees stay shared.
pub(crate) fn resolve(
    p: &P,
    keys: &[Value],
    memo: &mut HashMap<*const Node, P>,
    depth: u32,
) -> Result<P, GrammarErr> {
    if too_deep_at(depth) {
        return Err(too_deep().into());
    }
    let ptr = Rc::as_ptr(p);
    if let Some(r) = memo.get(&ptr) {
        return Ok(r.clone());
    }
    let r = match &**p {
        Node::Open(k) => match keys.iter().position(|x| key_eq(x, k)) {
            Some(i) => Rc::new(Node::Call(i as u32)),
            None => return Err(GrammarErr::Undefined(k.clone())),
        },
        Node::Seq(..) | Node::Choice(..) => {
            let is_seq = matches!(&**p, Node::Seq(..));
            // Rebuild the chain from its operands (right-nested).
            let mut ops: Vec<P> = Vec::new();
            let mut stack: Vec<&P> = vec![p];
            while let Some(n) = stack.pop() {
                match (&**n, is_seq) {
                    (Node::Seq(a, b), true) | (Node::Choice(a, b), false) => {
                        stack.push(b);
                        stack.push(a);
                    }
                    _ => ops.push(n.clone()),
                }
            }
            let mut changed = false;
            let mut new_ops = Vec::with_capacity(ops.len());
            for o in &ops {
                let r = resolve(o, keys, memo, depth + 1)?;
                changed |= !Rc::ptr_eq(&r, o);
                new_ops.push(r);
            }
            if !changed {
                p.clone()
            } else {
                let mut it = new_ops.into_iter().rev();
                let mut acc = it.next().unwrap_or_else(|| Rc::new(Node::True));
                for o in it {
                    acc = Rc::new(if is_seq {
                        Node::Seq(o, acc)
                    } else {
                        Node::Choice(o, acc)
                    });
                }
                acc
            }
        }
        Node::Rep(b) => rebuild1(p, b, keys, memo, depth, Node::Rep)?,
        Node::RepMax(b, n) => {
            let n = *n;
            rebuild1(p, b, keys, memo, depth, move |x| Node::RepMax(x, n))?
        }
        Node::Not(b) => rebuild1(p, b, keys, memo, depth, Node::Not)?,
        Node::And(b) => rebuild1(p, b, keys, memo, depth, Node::And)?,
        Node::Behind(b, n) => {
            let n = *n;
            rebuild1(p, b, keys, memo, depth, move |x| Node::Behind(x, n))?
        }
        Node::Capture(c, b) => {
            let c = c.clone();
            rebuild1(p, b, keys, memo, depth, move |x| Node::Capture(c, x))?
        }
        _ => p.clone(),
    };
    memo.insert(ptr, r.clone());
    Ok(r)
}

fn rebuild1(
    p: &P,
    b: &P,
    keys: &[Value],
    memo: &mut HashMap<*const Node, P>,
    depth: u32,
    f: impl FnOnce(P) -> Node,
) -> Result<P, GrammarErr> {
    let r = resolve(b, keys, memo, depth + 1)?;
    Ok(if Rc::ptr_eq(&r, b) {
        p.clone()
    } else {
        Rc::new(f(r))
    })
}

/// Raw equality of table keys (floats with integral values are the same
/// key as the integer).
pub(crate) fn key_eq(a: &Value, b: &Value) -> bool {
    a == b
}

/// Computes which rules are nullable (least fixed point).
pub(crate) fn rules_nullable(rules: &[Rule]) -> Result<Vec<bool>, LpErr> {
    let mut v = vec![false; rules.len()];
    loop {
        let mut changed = false;
        for (i, r) in rules.iter().enumerate() {
            if !v[i] && nullable(&r.body, &v, 0)? {
                v[i] = true;
                changed = true;
            }
        }
        if !changed {
            return Ok(v);
        }
    }
}

/// Checks the rules for left recursion, in rule order.
pub(crate) fn check_left_recursion(g: &Grammar) -> Result<(), GrammarErr> {
    let mut done: Vec<Option<bool>> = vec![None; g.rules.len()];
    for i in 0..g.rules.len() {
        if done[i].is_none() {
            let mut path = vec![i as u32];
            let n = verify(&g.rules[i].body, g, &mut path, &mut done, 0)?;
            done[i] = Some(n);
        }
    }
    Ok(())
}

/// Walks the parts of `p` reachable without consuming input; returns
/// whether `p` is nullable.
fn verify(
    p: &Node,
    g: &Grammar,
    path: &mut Vec<u32>,
    done: &mut [Option<bool>],
    depth: u32,
) -> Result<bool, GrammarErr> {
    if too_deep_at(depth) {
        return Err(too_deep().into());
    }
    Ok(match p {
        Node::True => true,
        Node::False | Node::Any(_) | Node::Set(_) | Node::Str(_) | Node::Open(_) => false,
        Node::Seq(..) => {
            let mut items = Vec::new();
            flatten_seq(p, &mut items);
            for it in items {
                if !verify(it, g, path, done, depth + 1)? {
                    return Ok(false);
                }
            }
            true
        }
        Node::Choice(..) => {
            let mut items = Vec::new();
            flatten_choice(p, &mut items);
            let mut any = false;
            for it in items {
                any |= verify(it, g, path, done, depth + 1)?;
            }
            any
        }
        Node::Rep(b) | Node::RepMax(b, _) | Node::Not(b) | Node::And(b) | Node::Behind(b, _) => {
            verify(b, g, path, done, depth + 1)?;
            true
        }
        Node::Capture(_, b) => verify(b, g, path, done, depth + 1)?,
        Node::Call(i) => {
            let iu = *i as usize;
            if let Some(j) = path.iter().position(|r| r == i) {
                // The rule named is the one at position 1000 of the chain
                // of rules entered from the rule verified, the cycle
                // repeated (what LPeg 1.0.1 reports, observed with cycles
                // of 1 to 12 rules after paths of 0 to 4).
                const AT: usize = 1000;
                let at = if AT < path.len() {
                    AT
                } else {
                    j + (AT - j) % (path.len() - j)
                };
                return Err(GrammarErr::LeftRec(path[at]));
            }
            if let Some(n) = done[iu] {
                return Ok(n);
            }
            path.push(*i);
            let n = verify(&g.rules[iu].body, g, path, done, depth + 1)?;
            path.pop();
            done[iu] = Some(n);
            n
        }
        Node::Grammar(gr) => gr.nullable[0],
    })
}

/// Checks the loops of the rules reachable from the initial rule.
pub(crate) fn check_loops(g: &Grammar) -> Result<(), GrammarErr> {
    let mut seen = vec![false; g.rules.len()];
    let mut order = vec![0u32];
    seen[0] = true;
    let mut k = 0;
    while k < order.len() {
        let i = order[k];
        k += 1;
        let body = &g.rules[i as usize].body;
        let mut calls = Vec::new();
        if loops_ok(body, &g.nullable, &mut calls, 0)?.is_some() {
            return Err(GrammarErr::EmptyLoop(i));
        }
        for c in calls {
            if !seen[c as usize] {
                seen[c as usize] = true;
                order.push(c);
            }
        }
    }
    Ok(())
}

/// Returns `Some(())` if `p` has a loop whose body is nullable; collects the
/// rules it calls.
fn loops_ok(
    p: &Node,
    nullable_rules: &[bool],
    calls: &mut Vec<u32>,
    depth: u32,
) -> Result<Option<()>, LpErr> {
    if too_deep_at(depth) {
        return Err(too_deep());
    }
    match p {
        Node::Seq(..) | Node::Choice(..) => {
            let mut items = Vec::new();
            if matches!(p, Node::Seq(..)) {
                flatten_seq(p, &mut items);
            } else {
                flatten_choice(p, &mut items);
            }
            for it in items {
                if loops_ok(it, nullable_rules, calls, depth + 1)?.is_some() {
                    return Ok(Some(()));
                }
            }
            Ok(None)
        }
        Node::Rep(b) => {
            if nullable(b, nullable_rules, 0)? {
                return Ok(Some(()));
            }
            loops_ok(b, nullable_rules, calls, depth + 1)
        }
        Node::RepMax(b, _)
        | Node::Not(b)
        | Node::And(b)
        | Node::Behind(b, _)
        | Node::Capture(_, b) => loops_ok(b, nullable_rules, calls, depth + 1),
        Node::Call(i) => {
            calls.push(*i);
            Ok(None)
        }
        _ => Ok(None),
    }
}
