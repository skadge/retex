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
//! * **Position.** `position = p` puts a feature before the lookup that is
//!   then number `p` of the font: seven of luaotfload, the font's `GSUB`
//!   lookups that a feature uses, and the features added before. 0 is the
//!   same as 1, a negative number or one past the end the same as none.
//!   `prepend` is position 1, unless there is a `position`. So of two
//!   features that are prepended, the second runs first, also in one
//!   `dataset`. (retex applies `tlig` before all of them.)
//! * **Files.** Loading a font in node or base mode adds to its file the
//!   features defined since the file's previous font. Fonts loaded before
//!   do not change. A feature defined again after a font of the file is
//!   loaded does not replace the earlier one there: both apply.
//! * **Scripts.** `features = { latn = { dflt = true } }` limits a feature
//!   to requests of the script and language, compared as written, where
//!   `*` stands for any.
//! * **Missing characters.** With `nocheck`, characters that the font
//!   lacks are substituted, and can be the result of a substitution. The
//!   `.notdef` glyph then follows those that are left.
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
use crate::shape::GlyphOrMissing as G;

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
    Single(HashMap<G, G>),
    Alternate(HashMap<G, Vec<G>>),
    Multiple(HashMap<G, Vec<G>>),
    /// By first glyph: the other components and the result, longest
    /// first.
    Ligature(HashMap<G, Vec<(Vec<G>, G)>>),
}

/// A chain rule resolved against a font.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rule {
    pub before: Vec<HashSet<G>>,
    pub current: Vec<HashSet<G>>,
    pub after: Vec<HashSet<G>>,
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

/// Scripts and, for each, languages, as in `features`; `*` is any.
pub type AddedSystems = Vec<(String, Vec<String>)>;

/// A feature added to a font file, or one of the steps of its `dataset`.
#[derive(Debug, Clone, PartialEq)]
pub struct AddedStep {
    /// The name that switches it on.
    pub name: String,
    /// Its place among the font's lookups (`position`, or 1 for
    /// `prepend`); `None` for the end.
    pub position: Option<i64>,
    /// The scripts and, for each, the languages it is for, `*` being any
    /// (`features`); `None` for all.
    pub systems: Option<AddedSystems>,
    /// Whether it also applies to characters that the font lacks
    /// (`nocheck`).
    pub nocheck: bool,
    /// What it does.
    pub feature: AddedFeature,
}

impl AddedStep {
    /// Which alternate `request` asks of this step, if it applies to its
    /// script and language and the request turns it on.
    pub(crate) fn on(&self, request: &FontRequest) -> Option<u16> {
        let asked = |tag: &Option<String>| tag.clone().unwrap_or_else(|| "dflt".to_owned());
        let (script, language) = (asked(&request.script), asked(&request.language));
        let is = |tag: &str, asked: &str| tag == "*" || tag == asked;
        let applies = self.systems.as_ref().is_none_or(|systems| {
            systems
                .iter()
                .any(|(s, ls)| is(s, &script) && ls.iter().any(|l| is(l, &language)))
        });
        applies.then(|| added_on(request, &self.name)).flatten()
    }
}

/// The number of lookups that luaotfload has before a font's own (those of
/// `tlig` and `trep`, among others), which positions count (observed).
const BUILTIN_BEFORE: usize = 7;

/// A lookup of a font, or a feature added to it.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Font(u16),
    Added(AddedStep),
}

/// The features added to a font file, among the font's `GSUB` lookups.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AddedSteps(Vec<Item>);

impl AddedSteps {
    /// The lookups of `font` that a feature uses, in the order of its list.
    pub(crate) fn new(font: &OpenTypeFont) -> AddedSteps {
        let mut used: Vec<u16> = font
            .gsub
            .iter()
            .flat_map(|t| &t.features)
            .flat_map(|f| f.lookups.iter().copied())
            .collect();
        used.sort_unstable();
        used.dedup();
        let builtin = std::iter::repeat_n(0, BUILTIN_BEFORE);
        AddedSteps(builtin.chain(used).map(Item::Font).collect())
    }

    /// Adds a step at its position in the list, which the earlier ones are
    /// part of.
    pub(crate) fn add(&mut self, step: AddedStep) {
        let end = self.0.len();
        let at = step
            .position
            .and_then(|p| usize::try_from(p).ok())
            .map_or(end, |p| p.saturating_sub(1).min(end));
        self.0.insert(at, Item::Added(step));
    }

    /// The steps in the order they apply, each with the `GSUB` lookup of
    /// the font it runs before (`u16::MAX`: after all).
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u16, &AddedStep)> {
        self.0.iter().enumerate().filter_map(|(k, item)| {
            let Item::Added(step) = item else {
                return None;
            };
            let next = self.0[k..].iter().find_map(|i| match i {
                Item::Font(l) => Some(*l),
                Item::Added(_) => None,
            });
            Some((next.unwrap_or(u16::MAX), step))
        })
    }
}

/// The added substitution features a font request turns on, resolved
/// against the font, in the order they apply, each with the `GSUB` lookup
/// it runs before.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AddedGsub(pub(crate) Vec<(u16, Compiled)>, bool);

impl AddedGsub {
    /// Whether a feature is a chained substitution (whose rules can see
    /// the text around a run).
    pub(crate) fn uses_context(&self) -> bool {
        self.0
            .iter()
            .any(|(_, c)| matches!(c, Compiled::Chain { .. }))
    }

    /// Whether a feature also applies to characters that the font lacks.
    pub(crate) fn substitutes_missing(&self) -> bool {
        self.1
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
    /// Whether characters that the font lacks are kept.
    nocheck: bool,
}

impl<'a> Resolver<'a> {
    fn new(font: &'a OpenTypeFont) -> Resolver<'a> {
        let mut names = HashMap::new();
        for g in 0..font.num_glyphs {
            if let Some(n) = font.glyph_name(g) {
                names.entry(n).or_insert(g);
            }
        }
        Resolver {
            font,
            names,
            nocheck: false,
        }
    }

    fn glyph(&self, k: &GlyphKey) -> Option<G> {
        let char = |c: u32| {
            let missing = self.nocheck.then_some(G::Missing(c));
            self.font.cmap.glyph(c).map(G::Glyph).or(missing)
        };
        match k {
            GlyphKey::Char(c) => char(*c),
            GlyphKey::Name(n) => {
                let named = self.names.get(n.as_str()).copied().map(G::Glyph);
                let mut chars = n.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => self
                        .font
                        .cmap
                        .glyph(u32::from(c))
                        .map(G::Glyph)
                        .or(named)
                        .or_else(|| char(u32::from(c))),
                    _ => named,
                }
            }
        }
    }

    fn glyphs(&self, ks: &[GlyphKey]) -> Vec<G> {
        ks.iter().filter_map(|k| self.glyph(k)).collect()
    }

    fn set(&self, ks: &[GlyphKey]) -> HashSet<G> {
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
                let mut map: HashMap<G, Vec<(Vec<G>, G)>> = HashMap::new();
                for (res, comps) in v {
                    let Some(res) = self.glyph(res) else { continue };
                    let Some(glyphs) = comps
                        .iter()
                        .map(|k| self.glyph(k))
                        .collect::<Option<Vec<G>>>()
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

/// The added substitution features of `steps` that `request` turns on,
/// resolved against `font`; `None` when there are none (and always in base
/// and HarfBuzz modes).
pub(crate) fn compile(
    steps: &AddedSteps,
    font: &OpenTypeFont,
    request: &FontRequest,
) -> Option<std::sync::Arc<AddedGsub>> {
    if request.mode != crate::request::Mode::Node {
        return None;
    }
    let mut out = Vec::new();
    let mut resolver = None;
    let mut missing = false;
    for (before, step) in steps.iter() {
        if matches!(step.feature, AddedFeature::Kern(_)) {
            continue;
        }
        let Some(alt) = step.on(request) else {
            continue;
        };
        let r = resolver.get_or_insert_with(|| Resolver::new(font));
        r.nocheck = step.nocheck;
        missing |= step.nocheck;
        let compiled = match &step.feature {
            AddedFeature::Kern(_) => continue,
            AddedFeature::Lookup(l) => Compiled::Lookup(r.lookup(l), alt),
            AddedFeature::Chain { lookups, rules } => Compiled::Chain {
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
            },
        };
        out.push((before, compiled));
    }
    (!out.is_empty()).then(|| std::sync::Arc::new(AddedGsub(out, missing)))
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
        let g = self.glyph_or_missing(i);
        match l {
            Lookup::Single(m) => {
                if let Some(&s) = m.get(&g) {
                    self.set_glyph_or_missing(i, s);
                }
            }
            Lookup::Alternate(m) => {
                // A single alternate is taken whatever the index.
                let pick = |a: &Vec<G>| match a.as_slice() {
                    [one] => Some(*one),
                    a => a.get(usize::from(alt)).copied(),
                };
                if let Some(s) = m.get(&g).and_then(pick) {
                    self.set_glyph_or_missing(i, s);
                }
            }
            Lookup::Multiple(m) => {
                if let Some(seq) = m.get(&g) {
                    self.multiple(i, seq);
                }
            }
            Lookup::Ligature(m) => {
                let Some(ligs) = self.keyed_or_missing(i).and_then(|g| m.get(&g)) else {
                    return 0;
                };
                for (rest, res) in ligs {
                    let mut positions = vec![i];
                    for &c in rest {
                        let last = *positions.last().expect("first position");
                        match self.next_in(last, 0, None).filter(|&k| k < limit) {
                            Some(k) if self.keyed_or_missing(k) == Some(c) => positions.push(k),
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
        let is =
            |k: usize, set: &HashSet<G>| self.keyed_or_missing(k).is_some_and(|g| set.contains(&g));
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
