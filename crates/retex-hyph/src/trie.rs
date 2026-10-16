//! The pattern automaton: how patterns are stored and matched.
//!
//! ## Semantics
//!
//! TeX82 matches patterns with a packed trie (§920–§923, §944–§966); LuaTeX
//! uses a "finite state hash" in the style of libhnj (LuaTeX manual,
//! *Applying hyphenation*). For patterns loaded in one go both compute
//! Liang's function: the values of every pattern occurring in `.word.`,
//! combined by maxima. They differ when patterns are added in several calls
//! (several `\patterns` or `lang.patterns` for one language, e.g. babel's
//! `\babelpatterns`), which LuaTeX allows at any time. Black-box tests with
//! `luatex` 1.22 (targeted cases plus random sequences of calls) show that
//! LuaTeX then behaves like the following model, which this module
//! implements:
//!
//! * A *pattern table* maps letter strings to values; a later definition
//!   replaces an earlier one (this is what `lang.patterns(l)` lists and what
//!   a format dump keeps).
//! * Each call builds a complete Aho–Corasick automaton over the whole
//!   table as it is after the call (old and new patterns, latest values).
//! * All these automata share one root. A root transition, once set, is
//!   never changed: the root of a later automaton only contributes the
//!   transitions for letters that no earlier automaton had at its first
//!   level. Fallbacks to the root use the shared root.
//! * Matching runs over `.word.`: on a letter without transition it
//!   follows fallbacks, and after each letter it applies the output of the
//!   state reached (its own values merged with those of its fallbacks).
//!
//! So a word is matched, from each point where the matcher is at the root,
//! in the automaton that first claimed the next letter. Consequences: a
//! pattern redefined in a later call keeps its old values in words entered
//! through an old first letter; a pattern added later is only found in
//! words entered through a first letter that is new in that call (but then
//! together with all patterns); after a format load LuaTeX re-reads the
//! table in one call, so these effects disappear.
//!
//! Within one call this is the classic Aho–Corasick automaton, and the
//! result is exactly Liang's.
//!
//! The model reproduces every targeted experiment, the `random` reference
//! suite (60 cumulative calls over a four-letter alphabet), and about
//! 25 000 further random word and call combinations, without a single
//! difference.
//!
//! Only the states of an automaton that can be reached from its newly
//! claimed root letters (through transitions and fallbacks) are kept.
//!
//! ## Packed layout
//!
//! Little-endian `u32` words, readable in place from a memory-mapped
//! buffer: 128 symbols for code points below 128; `n_other`; `n_other`
//! pairs (code point, symbol) sorted by code point; `n_states`; per state
//! (base, check, fail, out); `n_ops`; the ops. Letters are mapped to dense
//! symbols `1..=K` (0 for letters in no pattern). State `s` has a
//! transition on symbol `c` to `t = base[s] + c` iff `check[t] == s` (a
//! double array). `out` is 0 or 1 + the index of the first op of the
//! state's output; an op packs the distance of a gap from the end
//! of the state's string (bits 8–30), the value (bits 0–7), and a "last"
//! flag (bit 31).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::words::le;

/// `check` value of a free slot, of the root, and of states without an
/// incoming transition.
const NO_PARENT: u32 = u32::MAX;
/// Flag marking the last op of an output.
const LAST: u32 = 1 << 31;

/// One state of the automaton under construction.
#[derive(Clone, Debug, Default)]
struct State {
    /// Transitions, by letter.
    children: BTreeMap<u32, u32>,
    fail: u32,
    /// Output: its own values merged with its fallback's output, as
    /// (distance from the end, value) pairs for the non-zero values, sorted
    /// by distance.
    ops: Vec<(u32, u8)>,
}

/// The incremental automaton (see the module docs). State 0 is the shared
/// root.
#[derive(Clone, Debug)]
pub(crate) struct Automaton {
    states: Vec<State>,
}

impl Default for Automaton {
    fn default() -> Self {
        Automaton {
            states: vec![State::default()],
        }
    }
}

impl Automaton {
    /// Adds the automaton of one call, built over `table`: the whole
    /// pattern table after the call, as (letters, values) pairs.
    pub(crate) fn add_call<'a>(&mut self, table: impl IntoIterator<Item = (&'a [u32], &'a [u8])>) {
        // The call's complete trie (local ids; 0 is the local root).
        let mut nodes: Vec<State> = vec![State::default()];
        let mut own: Vec<Option<&[u8]>> = vec![None];
        let mut depth: Vec<u32> = vec![0];
        for (letters, values) in table {
            if letters.is_empty() {
                continue;
            }
            let mut n = 0usize;
            for &c in letters {
                n = match nodes[n].children.get(&c) {
                    Some(&m) => m as usize,
                    None => {
                        nodes.push(State::default());
                        own.push(None);
                        depth.push(depth[n] + 1);
                        let m = nodes.len() - 1;
                        nodes[n].children.insert(c, m as u32);
                        m
                    }
                };
            }
            own[n] = Some(values);
        }
        // Fallbacks and merged outputs, breadth first.
        let mut queue: VecDeque<usize> = VecDeque::from([0]);
        while let Some(u) = queue.pop_front() {
            let children: Vec<(u32, u32)> =
                nodes[u].children.iter().map(|(&c, &v)| (c, v)).collect();
            for (c, v) in children {
                let v = v as usize;
                let fail = if u == 0 {
                    0
                } else {
                    let mut f = nodes[u].fail as usize;
                    loop {
                        if let Some(&t) = nodes[f].children.get(&c) {
                            break t as usize;
                        }
                        if f == 0 {
                            break 0;
                        }
                        f = nodes[f].fail as usize;
                    }
                };
                let mut ops: BTreeMap<u32, u8> = nodes[fail].ops.iter().copied().collect();
                if let Some(values) = own[v] {
                    let len = depth[v];
                    for (g, &val) in values.iter().enumerate().take(len as usize + 1) {
                        if val > 0 {
                            let e = ops.entry(len - g as u32).or_insert(0);
                            *e = (*e).max(val);
                        }
                    }
                }
                nodes[v].fail = fail as u32;
                nodes[v].ops = ops.into_iter().collect();
                queue.push_back(v);
            }
        }
        // The root letters this call claims, and what they reach.
        let claimed: Vec<(u32, usize)> = nodes[0]
            .children
            .iter()
            .filter(|(c, _)| !self.states[0].children.contains_key(c))
            .map(|(&c, &v)| (c, v as usize))
            .collect();
        if claimed.is_empty() {
            return;
        }
        let mut keep = vec![false; nodes.len()];
        let mut stack: Vec<usize> = claimed.iter().map(|&(_, v)| v).collect();
        while let Some(u) = stack.pop() {
            if u == 0 || keep[u] {
                continue;
            }
            keep[u] = true;
            stack.extend(nodes[u].children.values().map(|&v| v as usize));
            stack.push(nodes[u].fail as usize);
        }
        // Copy the kept states, renumbered; the local root is the shared one.
        let mut map = vec![0u32; nodes.len()];
        for (u, &k) in keep.iter().enumerate() {
            if k {
                map[u] = self.states.len() as u32;
                self.states.push(State::default());
            }
        }
        for (u, node) in nodes.iter().enumerate() {
            if !keep[u] {
                continue;
            }
            let st = &mut self.states[map[u] as usize];
            st.fail = map[node.fail as usize];
            st.ops = node.ops.clone();
            st.children = node
                .children
                .iter()
                .map(|(&c, &v)| (c, map[v as usize]))
                .collect();
        }
        for (c, v) in claimed {
            self.states[0].children.insert(c, map[v]);
        }
    }

    /// Packs the automaton (see the module docs).
    pub(crate) fn pack(&self) -> PackedTrie {
        // Alphabet.
        let mut alphabet = BTreeSet::new();
        for st in &self.states {
            alphabet.extend(st.children.keys().copied());
        }
        let sym_of: BTreeMap<u32, u32> = alphabet
            .iter()
            .enumerate()
            .map(|(i, &c)| (c, i as u32 + 1))
            .collect();

        // Slots: breadth first from the root, then the unreachable
        // subtrees (first-level states of later calls).
        let n = self.states.len();
        let mut has_parent = vec![false; n];
        has_parent[0] = true;
        for st in &self.states {
            for &c in st.children.values() {
                has_parent[c as usize] = true;
            }
        }
        let mut slot = vec![u32::MAX; n];
        let mut base: Vec<u32> = vec![0];
        let mut check: Vec<u32> = vec![NO_PARENT];
        let mut free: BTreeSet<u32> = BTreeSet::new();
        let grow =
            |check: &mut Vec<u32>, base: &mut Vec<u32>, free: &mut BTreeSet<u32>, top: u32| {
                while check.len() as u32 <= top {
                    free.insert(check.len() as u32);
                    check.push(NO_PARENT);
                    base.push(0);
                }
            };
        slot[0] = 0;
        let mut queue: VecDeque<u32> = VecDeque::from([0]);
        let mut extra_roots = (0..n as u32).filter(|&i| !has_parent[i as usize]);
        loop {
            let Some(id) = queue.pop_front().or_else(|| {
                let r = extra_roots.next()?;
                let t = free.iter().next().copied().unwrap_or(check.len() as u32);
                grow(&mut check, &mut base, &mut free, t);
                free.remove(&t);
                slot[r as usize] = t;
                Some(r)
            }) else {
                break;
            };
            let st = &self.states[id as usize];
            let s = slot[id as usize];
            if st.children.is_empty() {
                continue;
            }
            let syms: Vec<(u32, u32)> = st
                .children
                .iter()
                .map(|(c, &child)| (sym_of[c], child))
                .collect();
            let first = syms[0].0;
            let fits = |b: u32, check: &Vec<u32>, free: &BTreeSet<u32>| {
                syms.iter().all(|&(c, _)| {
                    let t = b + c;
                    t >= check.len() as u32 || free.contains(&t)
                })
            };
            let mut chosen = None;
            for &t in free.range(first..) {
                if fits(t - first, &check, &free) {
                    chosen = Some(t - first);
                    break;
                }
            }
            let b = chosen.unwrap_or((check.len() as u32).saturating_sub(first).max(1));
            grow(&mut check, &mut base, &mut free, b + syms[syms.len() - 1].0);
            base[s as usize] = b;
            for &(c, child) in &syms {
                let t = b + c;
                check[t as usize] = s;
                free.remove(&t);
                slot[child as usize] = t;
                queue.push_back(child);
            }
        }

        // Outputs.
        let mut ops_all: Vec<u32> = Vec::new();
        let mut out = vec![0u32; check.len()];
        let mut fail = vec![0u32; check.len()];
        for (id, st) in self.states.iter().enumerate() {
            let s = slot[id] as usize;
            if s >= check.len() {
                continue;
            }
            fail[s] = slot[st.fail as usize];
            let ops = &st.ops;
            if !ops.is_empty() {
                out[s] = ops_all.len() as u32 + 1;
                for (i, &(d, v)) in ops.iter().enumerate() {
                    let last = if i + 1 == ops.len() { LAST } else { 0 };
                    ops_all.push(last | (d << 8) | u32::from(v));
                }
            }
        }

        // Serialize.
        let mut w: Vec<u32> =
            Vec::with_capacity(130 + 2 * sym_of.len() + 4 * check.len() + ops_all.len());
        let mut ascii = [0u32; 128];
        let mut other = Vec::new();
        for (&c, &sym) in &sym_of {
            if c < 128 {
                ascii[c as usize] = sym;
            } else {
                other.push((c, sym));
            }
        }
        w.extend_from_slice(&ascii);
        w.push(other.len() as u32);
        for (c, sym) in other {
            w.push(c);
            w.push(sym);
        }
        w.push(check.len() as u32);
        for i in 0..check.len() {
            w.push(base[i]);
            w.push(check[i]);
            w.push(fail[i]);
            w.push(out[i]);
        }
        w.push(ops_all.len() as u32);
        w.extend_from_slice(&ops_all);
        PackedTrie {
            bytes: w.iter().flat_map(|x| x.to_le_bytes()).collect(),
        }
    }
}

/// Builds the automaton of a single call (what LuaTeX has after loading a
/// format) and packs it.
pub(crate) fn build_single<'p>(
    patterns: impl IntoIterator<Item = (&'p [u32], &'p [u8])>,
) -> PackedTrie {
    let mut a = Automaton::default();
    a.add_call(patterns);
    a.pack()
}

/// A packed automaton in an owned buffer.
#[derive(Clone, Debug, Default)]
pub(crate) struct PackedTrie {
    pub(crate) bytes: Vec<u8>,
}

impl PackedTrie {
    /// A view of the automaton.
    pub(crate) fn view(&self) -> TrieRef<'_> {
        TrieRef::new(&self.bytes).unwrap_or_else(TrieRef::empty)
    }
}

/// A packed automaton, read in place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TrieRef<'a> {
    bytes: &'a [u8],
    other_off: usize,
    n_other: usize,
    states_off: usize,
    n_states: u32,
    ops_off: usize,
    n_ops: usize,
}

impl<'a> TrieRef<'a> {
    /// An automaton that matches nothing.
    pub(crate) fn empty() -> TrieRef<'a> {
        TrieRef {
            bytes: &[],
            other_off: 0,
            n_other: 0,
            states_off: 0,
            n_states: 0,
            ops_off: 0,
            n_ops: 0,
        }
    }

    /// Interprets `bytes` as a packed automaton, checking that the declared
    /// sizes fit. Returns `None` if they do not.
    pub(crate) fn new(bytes: &'a [u8]) -> Option<TrieRef<'a>> {
        let words = bytes.len() / 4;
        let other_off = 129usize;
        if words < other_off {
            return None;
        }
        let n_other = le(bytes, 128) as usize;
        let n_states_at = other_off.checked_add(n_other.checked_mul(2)?)?;
        if n_states_at >= words {
            return None;
        }
        let n_states = le(bytes, n_states_at);
        let states_off = n_states_at + 1;
        let n_ops_at = states_off.checked_add((n_states as usize).checked_mul(4)?)?;
        if n_ops_at >= words {
            return None;
        }
        let n_ops = le(bytes, n_ops_at) as usize;
        let ops_off = n_ops_at + 1;
        if ops_off.checked_add(n_ops)? > words {
            return None;
        }
        Some(TrieRef {
            bytes,
            other_off,
            n_other,
            states_off,
            n_states,
            ops_off,
            n_ops,
        })
    }

    /// The symbol of code point `c` (0 if no pattern contains it).
    #[inline]
    pub(crate) fn symbol(&self, c: u32) -> u32 {
        if c < 128 {
            return le(self.bytes, c as usize);
        }
        let (mut lo, mut hi) = (0usize, self.n_other);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let k = le(self.bytes, self.other_off + 2 * mid);
            match k.cmp(&c) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return le(self.bytes, self.other_off + 2 * mid + 1),
            }
        }
        0
    }

    /// Runs the automaton over `syms` and raises `h` to the values found.
    /// `h[j]` is the value of the gap before `syms[j]`; `h` must have
    /// `syms.len() + 1` entries.
    #[inline]
    pub(crate) fn apply(&self, syms: &[u32], h: &mut [u8]) {
        if self.n_states == 0 {
            return;
        }
        // The state records: 16 bytes each (base, check, fail, out).
        let recs = self
            .bytes
            .get(self.states_off * 4..(self.states_off + 4 * self.n_states as usize) * 4)
            .unwrap_or(&[]);
        let rec = |s: u32| -> [u32; 4] {
            match recs
                .get(s as usize * 16..)
                .and_then(<[u8]>::first_chunk::<16>)
            {
                Some(r) => [
                    u32::from_le_bytes([r[0], r[1], r[2], r[3]]),
                    u32::from_le_bytes([r[4], r[5], r[6], r[7]]),
                    u32::from_le_bytes([r[8], r[9], r[10], r[11]]),
                    u32::from_le_bytes([r[12], r[13], r[14], r[15]]),
                ],
                None => [0, u32::MAX, 0, 0],
            }
        };
        // In a valid automaton every fallback is shallower, so the number
        // of fallbacks taken never exceeds the number of transitions; the
        // budget only protects against corrupt data.
        let mut budget = syms.len();
        let mut cur = rec(0);
        let mut s = 0u32;
        for (j, &c) in syms.iter().enumerate() {
            loop {
                if c != 0 {
                    let t = cur[0].wrapping_add(c);
                    let next = rec(t);
                    if next[1] == s {
                        s = t;
                        cur = next;
                        break;
                    }
                }
                if s == 0 || budget == 0 {
                    s = 0;
                    cur = rec(0);
                    break;
                }
                budget -= 1;
                s = cur[2];
                cur = rec(s);
            }
            if cur[3] != 0 {
                self.apply_ops(cur[3] as usize - 1, j + 1, h);
            }
        }
    }

    #[inline]
    fn apply_ops(&self, mut k: usize, end: usize, h: &mut [u8]) {
        while k < self.n_ops {
            let op = le(self.bytes, self.ops_off + k);
            let d = ((op & !LAST) >> 8) as usize;
            let v = (op & 0xff) as u8;
            if let Some(slot) = end.checked_sub(d).and_then(|i| h.get_mut(i))
                && *slot < v
            {
                *slot = v;
            }
            if op & LAST != 0 {
                break;
            }
            k += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pattern::parse_pattern;

    fn single(pats: &[&str]) -> PackedTrie {
        let parsed: Vec<_> = pats.iter().map(|p| parse_pattern(p)).collect();
        build_single(
            parsed
                .iter()
                .map(|p| (p.letters.as_slice(), p.values.as_slice())),
        )
    }

    fn values(t: &PackedTrie, word: &str) -> Vec<u8> {
        let v = t.view();
        let syms: Vec<u32> = format!(".{word}.")
            .chars()
            .map(|c| v.symbol(c as u32))
            .collect();
        let mut h = vec![0; syms.len() + 1];
        v.apply(&syms, &mut h);
        h
    }

    #[test]
    fn liang_example() {
        // The TeXbook, appendix H: "hyphenation" with the patterns
        // hy3ph he2n hena4 hen5at 1na n2at 1tio 2io o2n.
        let t = single(&[
            "hy3ph", "he2n", "hena4", "hen5at", "1na", "n2at", "1tio", "2io", "o2n",
        ]);
        let h = values(&t, "hyphenation");
        // Gaps before . h y p h e n a t i o n . — odd values give
        // hy-phen-ation.
        assert_eq!(&h[..13], &[0, 0, 0, 3, 0, 0, 2, 5, 4, 2, 0, 2, 0]);
    }

    #[test]
    fn suffix_outputs_are_merged() {
        let t = single(&["ab1cd", "b2c", "1d"]);
        assert_eq!(&values(&t, "abcd")[..6], &[0, 0, 0, 2, 1, 0]);
    }

    #[test]
    fn empty_and_corrupt() {
        let t = single(&[]);
        assert_eq!(values(&t, "abc"), vec![0; 6]);
        assert!(TrieRef::new(&[1, 2, 3]).is_none());
        let full = single(&["a1b", "b1c", "ab2c"]);
        for cut in 0..full.bytes.len() {
            if let Some(v) = TrieRef::new(&full.bytes[..cut]) {
                let mut h = [0u8; 8];
                v.apply(&[1, 2, 3, 1, 2, 3, 1], &mut h);
            }
        }
        // Self-referencing fallbacks must not loop forever.
        let mut bytes = full.bytes.clone();
        let n_states_at = 129 + 2 * le(&bytes, 128) as usize;
        for s in 0..le(&bytes, n_states_at) as usize {
            let i = (n_states_at + 1 + 4 * s + 2) * 4;
            bytes[i..i + 4].copy_from_slice(&(s as u32).to_le_bytes());
        }
        let v = TrieRef::new(&bytes).unwrap();
        let mut h = [0u8; 9];
        v.apply(&[1, 2, 3, 3, 3, 2, 1, 9], &mut h);
    }

    #[test]
    fn non_ascii_symbols() {
        let t = single(&["ä1ß", "1𝔄"]);
        let h = values(&t, "äß𝔄");
        assert_eq!(&h[..6], &[0, 0, 1, 1, 0, 0]);
    }
}
