//! Features added with luaotfload's `fonts.handlers.otf.addfeature`.
//!
//! A document defines a feature from Lua with a name, a type and its
//! data, and switches it on in font requests like any OpenType feature
//! (`+name`). The data name glyphs as glyph names (`f_f_i`), as
//! characters (`"ſ"`, a string of one character) or as character codes
//! (`0xFB03`); a name the font does not have leaves out the entry, or
//! the glyph from a sequence or set (observed: a string such as
//! `"0x0020"` names no glyph). Each font resolves the names against its
//! own glyphs.
//!
//! Behaviour observed with lualatex (luaotfload 3.29) in node mode:
//!
//! * **Order.** The added features run after all lookups of the font's
//!   own `GSUB` features (an added substitution of `f_f` sees `liga`'s
//!   ligature, one of `one` sees `onum`'s `one.tosf`), in the order in
//!   which they were defined, whatever the order of the request. Added
//!   kerns sum with the font's `GPOS` kerns (see [`crate::FontLoader`]).
//! * **Switching.** Only the feature's own name switches it: `-liga`
//!   leaves an added ligature feature on. A feature named like one that
//!   luaotfload turns on by default (`clig`) is on by default.
//! * **Substitution** (`type = "substitution"`): one glyph by another.
//!   **Alternate**: a glyph by one of a list (or a single glyph); `+name`
//!   and `name=1` take the first, `name=2` the second, an index past the
//!   end none, except that a single alternate is taken whatever the
//!   index. **Multiple**: a glyph by a sequence (or a single glyph);
//!   the glyphs it inserts are not substituted again.
//! * **Ligature**: `[result] = { components }` (or a string of
//!   space-separated components); the longest ligature that matches is
//!   formed, whatever the order of the data.
//! * **Chained substitution** (`chainsubstitution`): `data.rules`, tried
//!   in order at each glyph, each with `before`, `current` and `after`
//!   (lists of glyph sets) and `lookups`, the index into the feature's
//!   `lookups` (substitution, alternate, multiple or ligature) of the
//!   lookup to apply at each position of `current` (`nil` for none). An
//!   empty set matches nothing. Interword spaces count as the glyph
//!   `space`. A lookup applies at its position like a nested `GSUB`
//!   lookup; a ligature there may take glyphs beyond `current`. A rule
//!   whose `current` has several positions but only one lookup replaces
//!   the whole of `current` instead: the glyphs at the other positions
//!   are dropped, and a ligature at the lookup's position only takes
//!   glyphs of `current`.
//! * **Base mode** applies added ligatures and single substitutions
//!   through TeX's ligature and character tables; retex applies the
//!   added substitution features in node mode only.

use std::collections::{HashMap, HashSet};

use crate::font::OpenTypeFont;
use crate::loader::{GlyphKey, KernPair};
use crate::request::{FeatureValue, FontRequest};

/// A feature defined with `fonts.handlers.otf.addfeature`.
#[derive(Debug, Clone, PartialEq)]
pub enum AddedFeature {
    /// `type = "kern"`: pairs of glyphs and their kern in font units.
    Kern(Vec<KernPair>),
    /// A substitution feature with a single lookup.
    Lookup(AddedLookup),
    /// `type = "chainsubstitution"`: nested lookups and the rules that
    /// apply them.
    Chain {
        /// The lookups the rules refer to (index 0 is the data's `1`).
        lookups: Vec<AddedLookup>,
        /// The rules, in order.
        rules: Vec<ChainRule>,
    },
}

/// The substitutions of an added lookup, by glyph.
#[derive(Debug, Clone, PartialEq)]
pub enum AddedLookup {
    /// One glyph by another.
    Substitution(Vec<(GlyphKey, GlyphKey)>),
    /// One glyph by one of its alternates.
    Alternate(Vec<(GlyphKey, Vec<GlyphKey>)>),
    /// One glyph by a sequence.
    Multiple(Vec<(GlyphKey, Vec<GlyphKey>)>),
    /// A sequence (the components) by one glyph (the result), as
    /// `(result, components)`.
    Ligature(Vec<(GlyphKey, Vec<GlyphKey>)>),
}

/// A rule of a chained substitution.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChainRule {
    /// Glyph sets before `current`, in text order.
    pub before: Vec<Vec<GlyphKey>>,
    /// Glyph sets of the glyphs substituted.
    pub current: Vec<Vec<GlyphKey>>,
    /// Glyph sets after `current`.
    pub after: Vec<Vec<GlyphKey>>,
    /// For each position of `current`, the index of the lookup to apply
    /// there (0-based), if any.
    pub lookups: Vec<Option<usize>>,
}

/// An added lookup resolved against a font: glyph ids.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Lookup {
    Single(HashMap<u16, u16>),
    Alternate(HashMap<u16, Vec<u16>>),
    Multiple(HashMap<u16, Vec<u16>>),
    /// By first glyph: the other components and the result, longest
    /// first.
    Ligature(HashMap<u16, Vec<(Vec<u16>, u16)>>),
}

/// A chain rule resolved against a font.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rule {
    pub before: Vec<HashSet<u16>>,
    pub current: Vec<HashSet<u16>>,
    pub after: Vec<HashSet<u16>>,
    pub lookups: Vec<Option<usize>>,
}

/// An added substitution feature resolved against a font, with the
/// alternate to take.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Compiled {
    Lookup(Lookup, u16),
    Chain {
        lookups: Vec<Lookup>,
        rules: Vec<Rule>,
        alt: u16,
    },
}

/// The added substitution features a font request turns on, resolved
/// against the font, in the order they apply.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AddedGsub(pub(crate) Vec<Compiled>);

impl AddedGsub {
    /// Whether a feature is a chained substitution (whose rules can see
    /// the text around a run).
    pub(crate) fn uses_context(&self) -> bool {
        self.0.iter().any(|c| matches!(c, Compiled::Chain { .. }))
    }
}

/// Which alternate `request` asks of added feature `name`, if it turns
/// it on: `+name` and `name=1` the first (0), `name=2` the second.
fn added_on(request: &FontRequest, name: &str) -> Option<u16> {
    match request.feature(name) {
        Some(FeatureValue::Value(v)) => Some(v.trim().parse::<u16>().map_or(0, |n| n.max(1) - 1)),
        _ => crate::shape::feature_on(request, name),
    }
}

/// Glyph lookup by name, built once per font.
struct Resolver<'a> {
    font: &'a OpenTypeFont,
    names: HashMap<&'a str, u16>,
}

impl<'a> Resolver<'a> {
    fn new(font: &'a OpenTypeFont) -> Resolver<'a> {
        let mut names = HashMap::new();
        for g in 0..font.num_glyphs {
            if let Some(n) = font.glyph_name(g) {
                names.entry(n).or_insert(g);
            }
        }
        Resolver { font, names }
    }

    fn glyph(&self, k: &GlyphKey) -> Option<u16> {
        match k {
            GlyphKey::Char(c) => self.font.cmap.glyph(*c),
            GlyphKey::Name(n) => {
                let mut chars = n.chars();
                let by_char = match (chars.next(), chars.next()) {
                    (Some(c), None) => self.font.cmap.glyph(u32::from(c)),
                    _ => None,
                };
                by_char.or_else(|| self.names.get(n.as_str()).copied())
            }
        }
    }

    fn glyphs(&self, ks: &[GlyphKey]) -> Vec<u16> {
        ks.iter().filter_map(|k| self.glyph(k)).collect()
    }

    fn set(&self, ks: &[GlyphKey]) -> HashSet<u16> {
        ks.iter().filter_map(|k| self.glyph(k)).collect()
    }

    fn lookup(&self, l: &AddedLookup) -> Lookup {
        match l {
            AddedLookup::Substitution(v) => Lookup::Single(
                v.iter()
                    .filter_map(|(a, b)| Some((self.glyph(a)?, self.glyph(b)?)))
                    .collect(),
            ),
            AddedLookup::Alternate(v) | AddedLookup::Multiple(v) => {
                let map = v
                    .iter()
                    .filter_map(|(a, bs)| {
                        let seq = self.glyphs(bs);
                        Some((self.glyph(a)?, seq)).filter(|(_, s)| !s.is_empty())
                    })
                    .collect();
                if matches!(l, AddedLookup::Alternate(_)) {
                    Lookup::Alternate(map)
                } else {
                    Lookup::Multiple(map)
                }
            }
            AddedLookup::Ligature(v) => {
                let mut map: HashMap<u16, Vec<(Vec<u16>, u16)>> = HashMap::new();
                for (res, comps) in v {
                    let Some(res) = self.glyph(res) else { continue };
                    let Some(glyphs) = comps
                        .iter()
                        .map(|k| self.glyph(k))
                        .collect::<Option<Vec<u16>>>()
                    else {
                        continue;
                    };
                    let Some((&first, rest)) = glyphs.split_first() else {
                        continue;
                    };
                    map.entry(first).or_default().push((rest.to_vec(), res));
                }
                for ligs in map.values_mut() {
                    // Longest first; among equals, the data's order.
                    ligs.sort_by_key(|(rest, _)| std::cmp::Reverse(rest.len()));
                }
                Lookup::Ligature(map)
            }
        }
    }
}

/// The added substitution features of `features` (by name, in order of
/// definition) that `request` turns on, resolved against `font`; `None`
/// when there are none (and always in base and HarfBuzz modes).
pub(crate) fn compile(
    features: &[(String, AddedFeature)],
    font: &OpenTypeFont,
    request: &FontRequest,
) -> Option<std::sync::Arc<AddedGsub>> {
    if request.mode != crate::request::Mode::Node {
        return None;
    }
    let mut out = Vec::new();
    let mut resolver = None;
    for (name, f) in features {
        if matches!(f, AddedFeature::Kern(_)) {
            continue;
        }
        let Some(alt) = added_on(request, name) else {
            continue;
        };
        let r = resolver.get_or_insert_with(|| Resolver::new(font));
        match f {
            AddedFeature::Kern(_) => {}
            AddedFeature::Lookup(l) => out.push(Compiled::Lookup(r.lookup(l), alt)),
            AddedFeature::Chain { lookups, rules } => out.push(Compiled::Chain {
                lookups: lookups.iter().map(|l| r.lookup(l)).collect(),
                rules: rules
                    .iter()
                    .map(|rule| Rule {
                        before: rule.before.iter().map(|s| r.set(s)).collect(),
                        current: rule.current.iter().map(|s| r.set(s)).collect(),
                        after: rule.after.iter().map(|s| r.set(s)).collect(),
                        lookups: rule.lookups.clone(),
                    })
                    .filter(|rule| !rule.current.is_empty())
                    .collect(),
                alt,
            }),
        }
    }
    (!out.is_empty()).then(|| std::sync::Arc::new(AddedGsub(out)))
}

impl crate::shape::Run<'_> {
    /// Applies an added substitution feature to the slots being shaped,
    /// from left to right.
    pub(crate) fn apply_added(&mut self, c: &Compiled) {
        let mut i = self.lo;
        while i < self.hi {
            let len = self.slots.len();
            let next = match c {
                Compiled::Lookup(l, alt) => {
                    let consumed = self.added_at(l, *alt, i, self.hi);
                    // The glyphs a multiple substitution inserts are not
                    // substituted again.
                    i + 1 + (self.slots.len() + consumed).saturating_sub(len)
                }
                Compiled::Chain {
                    lookups,
                    rules,
                    alt,
                } => self.chain_at(lookups, rules, *alt, i).unwrap_or(i + 1),
            };
            self.hi = (self.hi + self.slots.len()).saturating_sub(len);
            i = next;
        }
    }

    /// Applies lookup `l` at slot `i`, a ligature taking glyphs before
    /// slot `limit` only. Returns the number of glyphs a ligature took
    /// after the first (0 otherwise).
    fn added_at(&mut self, l: &Lookup, alt: u16, i: usize, limit: usize) -> usize {
        let Some(g) = self.slots[i].glyph else {
            return 0;
        };
        match l {
            Lookup::Single(m) => {
                if let Some(&s) = m.get(&g) {
                    self.set_glyph(i, s);
                }
            }
            Lookup::Alternate(m) => {
                // A single alternate is taken whatever the index.
                let pick = |a: &Vec<u16>| match a.as_slice() {
                    [one] => Some(*one),
                    a => a.get(usize::from(alt)).copied(),
                };
                if let Some(s) = m.get(&g).and_then(pick) {
                    self.set_glyph(i, s);
                }
            }
            Lookup::Multiple(m) => {
                if let Some(seq) = m.get(&g) {
                    self.multiple(i, seq);
                }
            }
            Lookup::Ligature(m) => {
                let Some(ligs) = self.keyed(i).and_then(|g| m.get(&g)) else {
                    return 0;
                };
                for (rest, res) in ligs {
                    let mut positions = vec![i];
                    for &c in rest {
                        let last = *positions.last().expect("first position");
                        match self.next_in(last, 0, None).filter(|&k| k < limit) {
                            Some(k) if self.keyed(k) == Some(c) => positions.push(k),
                            _ => break,
                        }
                    }
                    if positions.len() == rest.len() + 1 {
                        return self.ligature(&positions, *res);
                    }
                }
            }
        }
        0
    }

    /// Tries the rules of a chained substitution at slot `i`; for the
    /// first that matches, applies its lookups and returns the slot after
    /// the glyphs that replace `current`.
    fn chain_at(
        &mut self,
        lookups: &[Lookup],
        rules: &[Rule],
        alt: u16,
        i: usize,
    ) -> Option<usize> {
        let rule = rules.iter().find(|r| self.chain_matches(r, i))?;
        let n = rule.current.len();
        // The lookups that apply, by position in `current`.
        let active: Vec<(usize, &Lookup)> = rule
            .lookups
            .iter()
            .take(n)
            .enumerate()
            .filter_map(|(k, li)| Some((k, lookups.get((*li)?)?)))
            .collect();
        // The glyphs of `current` are adjacent: added lookups skip none.
        if let [(k, l)] = active.as_slice()
            && n > 1
        {
            // One lookup for several glyphs: they become what the lookup
            // makes of the glyph at its position.
            let (k, l) = (*k, *l);
            let cluster = self.slots[i].cluster;
            self.slots.drain(i..i + k);
            let left = n - k;
            let len = self.slots.len();
            let consumed = self.added_at(l, alt, i, i + left);
            let produced = (self.slots.len() + consumed + 1).saturating_sub(len);
            let rest = left - 1 - consumed;
            let at = i + produced;
            self.slots.drain(at..(at + rest).min(self.slots.len()));
            // The result stands for the characters of all of `current`
            // (a discretionary inside them goes with it).
            for s in &mut self.slots[i..at] {
                s.cluster = cluster;
            }
            return Some(at);
        }
        let mut delta: isize = 0;
        for (k, l) in active {
            let p = (i + k).checked_add_signed(delta)?;
            if p >= self.hi.saturating_add_signed(delta) || p >= self.slots.len() {
                break;
            }
            let len = self.slots.len();
            let hi = self.hi.saturating_add_signed(delta);
            self.added_at(l, alt, p, hi);
            delta += self.slots.len() as isize - len as isize;
        }
        Some((i + n).saturating_add_signed(delta).max(i + 1))
    }

    /// Whether `rule` matches with its first `current` glyph at slot `i`.
    fn chain_matches(&self, rule: &Rule, i: usize) -> bool {
        let is = |k: usize, set: &HashSet<u16>| self.keyed(k).is_some_and(|g| set.contains(&g));
        let Some((first, rest)) = rule.current.split_first() else {
            return false;
        };
        if !is(i, first) {
            return false;
        }
        let mut last = i;
        for set in rest {
            match self.next_in(last, 0, None) {
                Some(k) if is(k, set) => last = k,
                _ => return false,
            }
        }
        for set in &rule.after {
            match self.next(last, 0, None) {
                Some(k) if is(k, set) => last = k,
                _ => return false,
            }
        }
        let mut first = i;
        for set in rule.before.iter().rev() {
            match self.prev(first, 0, None) {
                Some(k) if is(k, set) => first = k,
                _ => return false,
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(req: &str, name: &str) -> Option<u16> {
        added_on(&FontRequest::parse(req).unwrap(), name)
    }

    #[test]
    fn alternate_index() {
        // `+name` and `name=1` take the first alternate, `name=2` the
        // second.
        assert_eq!(on("x:mode=node;+alts", "alts"), Some(0));
        assert_eq!(on("x:mode=node;alts=1", "alts"), Some(0));
        assert_eq!(on("x:mode=node;alts=2", "alts"), Some(1));
        assert_eq!(on("x:mode=node;-alts", "alts"), None);
        assert_eq!(on("x:mode=node", "alts"), None);
        // A name luaotfload turns on by default is on.
        assert_eq!(on("x:mode=node", "clig"), Some(0));
    }
}
