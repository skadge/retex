//! Node-mode shaping: what luaotfload's node processor does to a run of
//! glyphs in one font.
//!
//! The shaper applies the `GSUB` lookups of the enabled features to the
//! glyph sequence, then the `GPOS` lookups, and returns glyphs (with the
//! components of ligatures) and font kerns. Behaviour established by
//! black-box comparison with `luatex` (see `tests/gen/shaping.tex`):
//!
//! * **Default features** (script `dflt`, language `dflt`): `abvm`, `blwm`,
//!   `calt`, `ccmp`, `clig`, `curs`, `dist`, `kern`, `liga`, `locl`,
//!   `mark`, `mkmk`, `rclt`, `rlig` (plus `itlc`, which only affects the
//!   metrics). A request's `+tag`/`-tag` switch features on or off.
//! * **Language systems** (`script=`, `language=`): one script and
//!   language for both `GSUB` and `GPOS`, with no fallback per table (see
//!   [`language_system`]): a language only `GSUB` has is not kerned.
//! * **Lookup order.** Lookups run in the order of the font's lookup list,
//!   each over the whole run, as the OpenType model prescribes.
//! * **`tlig`** is synthetic (no font has it): first the ligatures
//!   ` `` `→“, `''`→”, `--`→–, `---`→—, ``!` ``→¡, ``?` ``→¿, `,,`→„,
//!   `<<`→«, `>>`→» (longest match first; components are the input
//!   characters), then the single substitutions `` ` ``→‘, `'`→’, `"`→”.
//!   They run before the font's own lookups, and only when the target
//!   glyph exists.
//! * **Kerns.** A pair adjustment of the first glyph's advance becomes a
//!   font kern after it, `round(value · size / unitsPerEm)` with halves
//!   rounded up (so −41.5 sp becomes −41 sp). A pair whose adjustment is
//!   zero does not stop the lookup: later subtables may still kern it.
//! * **Marks** (`mark`, `mkmk`) get glyph offsets. For mark-to-base the
//!   offset is `round((baseAnchor − markAnchor − advances) · size /
//!   unitsPerEm)`, where `advances` are the font-unit advances (and
//!   kerns) from the base up to the mark; a mark attached to another mark
//!   adds that mark's (already rounded) offset. Mark-to-mark only attaches
//!   to a preceding mark of the same base.
//! * **Normalization.** The run is first normalized to NFC within the
//!   font's repertoire (see [`crate::normalize`]). A character still
//!   missing from the font is followed by the `.notdef` glyph.
//! * **Character codes** of substituted glyphs are the codes of the
//!   [`TexFont`]: their Unicode value, or their private-use code.
//! * **Duplicates.** luaotfload keys the lookups by character, a glyph
//!   that several characters map to by the lowest of them, and only
//!   single substitutions and adjustments also list the others. So a
//!   character that is not its glyph's first (Inter's U+2019, whose glyph
//!   U+02BC also has; U+2206 beside U+0394) is not kerned, on either side
//!   of a pair, nor matched by ligatures, contexts or mark attachment,
//!   though its glyph is: lualatex does not kern `’s` or `A’` in Inter, but
//!   kerns `ʼs` and `Aʼ`, in node and base mode. `tlig`'s `'` is U+2019
//!   too. `mode=harf` kerns them (HarfBuzz sees glyphs).
//!
//! The API takes a run of characters. LuaTeX hyphenates before shaping, so
//! luaotfload also sees discretionaries; [`ShapeInput`] is designed so that
//! they can be added as a further variant.

use crate::font::OpenTypeFont;
use crate::layout::common::{
    Context, ContextRule, Coverage, IGNORE_BASE_GLYPHS, IGNORE_LIGATURES, IGNORE_MARKS,
    LookupRecord, MARK_ATTACHMENT_TYPE, normalized_tag,
};
use crate::layout::{Gdef, GposSubtable, GsubSubtable, LayoutTable, ValueRecord};
use crate::request::{FeatureValue, FontRequest};
use crate::sfnt::Tag;
use crate::texfont::TexFont;

/// Features luaotfload enables by default in node mode.
pub const DEFAULT_FEATURES: &[&str] = &[
    "abvm", "blwm", "calt", "ccmp", "clig", "curs", "dist", "itlc", "kern", "liga", "locl", "mark",
    "mkmk", "rclt", "rlig",
];

/// The `tlig` ligatures: input characters and result.
const TLIG_LIGATURES: &[(&[u32], u32)] = &[
    (&[0x2D, 0x2D, 0x2D], 0x2014),
    (&[0x2D, 0x2D], 0x2013),
    (&[0x60, 0x60], 0x201C),
    (&[0x27, 0x27], 0x201D),
    (&[0x21, 0x60], 0xA1),
    (&[0x3F, 0x60], 0xBF),
    (&[0x2C, 0x2C], 0x201E),
    (&[0x3C, 0x3C], 0xAB),
    (&[0x3E, 0x3E], 0xBB),
];

/// The `tlig` single substitutions.
pub(crate) const TLIG_SINGLES: &[(u32, u32)] = &[(0x60, 0x2018), (0x27, 0x2019), (0x22, 0x201D)];

/// Whether character `c` is the result of one of the `tlig` ligatures.
pub fn is_tlig_ligature(c: u32) -> bool {
    TLIG_LIGATURES.iter().any(|&(_, res)| res == c)
}

/// The characters of `text` after `tlig`, each with its position in
/// `text`, for text that HarfBuzz shapes; `has` tells whether the font has
/// a character.
pub(crate) fn tlig_text(text: &[u32], has: impl Fn(u32) -> bool) -> Vec<(u32, usize)> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let ligature = TLIG_LIGATURES
            .iter()
            .find(|(seq, res)| text[i..].starts_with(seq) && has(*res));
        if let Some((seq, res)) = ligature {
            out.push((*res, i));
            i += seq.len();
            continue;
        }
        let c = TLIG_SINGLES
            .iter()
            .find(|(from, to)| *from == text[i] && has(*to))
            .map_or(text[i], |&(_, to)| to);
        out.push((c, i));
        i += 1;
    }
    out
}

/// One element of the input to [`Shaper::shape_items`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShapeInput {
    /// A character.
    Char(u32),
}

/// A glyph in the shaped output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapedGlyph {
    /// The character code (as in the [`TexFont`]).
    pub code: u32,
    /// The glyph id, or `None` for a character missing from the font
    /// (passed through unchanged).
    pub glyph: Option<u16>,
    /// For ligatures: the input characters it replaces (flattened).
    pub components: Vec<u32>,
    /// For a ligature made from another ligature (`ﬀ` and `i` giving
    /// `ﬃ`): the number of characters of each input of the substitution
    /// that made it. Empty when each input is one character.
    pub parts: Vec<usize>,
    /// Horizontal offset in scaled points (mark positioning).
    pub x_offset: i32,
    /// Vertical offset in scaled points (mark positioning).
    pub y_offset: i32,
    /// Index of the first input character this glyph comes from (for a
    /// ligature, its first component). When normalization changes the
    /// length of the input, this indexes the normalized text instead.
    pub cluster: usize,
    /// For a glyph with a single adjustment and a kern after it: the
    /// kerns before and after it in scaled points, which luaotfload
    /// records as the glyph's `injections` (`leftkern`, `rightkern`).
    pub injection: Option<(i32, i32)>,
    /// HarfBuzz's flag that breaking the text right before this glyph
    /// would change the shaping (`HB_GLYPH_FLAG_UNSAFE_TO_BREAK`); always
    /// false for retex's own shaper.
    pub unsafe_to_break: bool,
}

/// An element of the shaped output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShapedItem {
    /// A glyph node.
    Glyph(ShapedGlyph),
    /// A font kern, in scaled points.
    Kern(i32),
}

/// The lookups selected for a font request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shaper {
    /// Whether the synthetic `tlig` feature is on.
    pub tlig: bool,
    /// Whether the font is in `mode=base`, where `tlig`'s single
    /// substitutions are part of the character table instead.
    pub base: bool,
    /// Whether the lookups see glyphs by character, so that duplicate
    /// characters are not kerned (node and base modes; HarfBuzz sees
    /// glyphs, see the module documentation).
    pub by_code: bool,
    /// `GSUB` lookups to apply, in order, with the alternate index to use
    /// for alternate substitutions (0 = first).
    pub gsub_lookups: Vec<(u16, u16)>,
    /// `GPOS` lookups to apply, in order.
    pub gpos_lookups: Vec<u16>,
    /// Whether some of these lookups are contextual, so that text around a
    /// run (across spaces) can matter (see [`Shaper::shape_in_context`]).
    pub uses_context: bool,
    /// Kerns of features added with luaotfload's
    /// `fonts.handlers.otf.addfeature` (see [`crate::FontLoader`]), in
    /// font units, by glyph pair: added to the `GPOS` kerns in node mode;
    /// in base mode, kerns of pairs the font does not kern (observed).
    pub added_kerns: Option<std::sync::Arc<std::collections::HashMap<(u16, u16), i32>>>,
    /// The substitution features added with `addfeature` that the
    /// request turns on, applied after the font's `GSUB` lookups in node
    /// mode (see [`crate::added`]).
    pub added_gsub: Option<std::sync::Arc<crate::added::AddedGsub>>,
    /// The font's variation sequences (`(base, selector) → glyph`), if
    /// its `cmap` has them (format 14).
    pub variations: Option<std::sync::Arc<std::collections::HashMap<(u32, u32), u16>>>,
    /// Whether the request turns `normalize` off: observed, the text is
    /// then neither composed nor are characters replaced (U+FA10 stays).
    pub no_normalize: bool,
    /// Results of [`shape`](Shaper::shape) by character sequence: running
    /// text repeats words constantly.
    pub cache: ShapeCache,
}

/// A cache of shaping results (cloning gives an empty cache; caches never
/// affect equality).
#[derive(Default)]
pub struct ShapeCache(std::sync::Mutex<CacheData>);

/// What [`ShapeCache`] holds.
#[derive(Default)]
struct CacheData {
    shapes: std::collections::HashMap<Vec<u32>, Vec<ShapedItem>, QuickHash>,
    kerns: std::collections::HashMap<(u16, u16), i32, QuickHash>,
}

/// A fast multiply-rotate hash for the cache keys (character codes and
/// glyph pairs); SipHash's collision resistance is not needed here.
#[derive(Default, Clone, Copy)]
struct QuickHasher(u64);

impl std::hash::Hasher for QuickHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.write_u64(u64::from_le_bytes([
                c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7],
            ]));
        }
        let mut last = bytes.len() as u64;
        for (i, &b) in chunks.remainder().iter().enumerate() {
            last ^= u64::from(b) << (8 * (i + 1));
        }
        self.write_u64(last);
    }
    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }
    #[inline]
    fn write_u16(&mut self, n: u16) {
        self.write_u64(u64::from(n));
    }
    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }
}

type QuickHash = std::hash::BuildHasherDefault<QuickHasher>;

impl Clone for ShapeCache {
    fn clone(&self) -> Self {
        ShapeCache::default()
    }
}

impl PartialEq for ShapeCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for ShapeCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShapeCache")
    }
}

/// Longest character sequence whose shaping is cached.
const CACHE_MAX_LEN: usize = 48;
/// Number of cached sequences after which the cache is cleared.
const CACHE_MAX_ENTRIES: usize = 20_000;

/// Whether feature `tag` is on for `request`.
pub(crate) fn feature_on(request: &FontRequest, tag: &str) -> Option<u16> {
    match request.feature(tag) {
        Some(FeatureValue::Bool(true)) => Some(0),
        Some(FeatureValue::Bool(false)) => None,
        // Observed with `ssty`: `=0` selects the first alternate, `=1` the
        // second, and an index past the last one substitutes nothing.
        Some(FeatureValue::Value(v)) => Some(v.parse::<u16>().unwrap_or(0)),
        None => DEFAULT_FEATURES.contains(&tag).then_some(0),
    }
}

fn script_tag(s: Option<&str>) -> Tag {
    match s {
        None | Some("dflt") => Tag(*b"DFLT"),
        Some(s) => Tag::new(s),
    }
}

fn lang_tag(s: Option<&str>) -> Tag {
    match s {
        None | Some("dflt") => Tag(*b"dflt"),
        Some(s) => Tag::new(&s.to_ascii_uppercase()),
    }
}

/// The script and language whose features luaotfload applies for
/// `request` in `font` (node and base modes), normalized as
/// [`normalized_tag`]. Observed with lualatex:
///
/// * The request's script counts when some language system of it, in
///   `GSUB` or `GPOS`, enables a feature with lookups; otherwise the
///   script is `dflt`. Then the language counts when the script has it
///   in either table, else it is `dflt`.
/// * Each table then uses exactly that language system, with no fallback
///   of its own: a language only in `GSUB` (the variable EB Garamond's
///   and Domitian's `DEU`, Libertinus Sans's `FIN`) gets no `GPOS`
///   lookups, so no kerning, and a script only in `GPOS` (Roboto Slab's
///   `latn`) no `GSUB` lookups, so no ligatures. HarfBuzz, and the
///   OpenType specification, use the default language system of each
///   table instead; [`select`] does that in `mode=harf`.
/// * Tags compare in lowercase without spaces, so ETbb's ` VIT` is `VIT`.
pub(crate) fn language_system(font: &OpenTypeFont, request: &FontRequest) -> (String, String) {
    let script = normalized_tag(request.script.as_deref().unwrap_or("dflt"));
    let lang = normalized_tag(request.language.as_deref().unwrap_or("dflt"));
    let has = |s: &str, l: Option<&str>| {
        font.gsub.as_ref().is_some_and(|t| t.has_lang_sys(s, l))
            || font.gpos.as_ref().is_some_and(|t| t.has_lang_sys(s, l))
    };
    let script = if has(&script, None) {
        script
    } else {
        "dflt".to_string()
    };
    let lang = if has(&script, Some(&lang)) {
        lang
    } else {
        "dflt".to_string()
    };
    (script, lang)
}

/// The lookups of the features enabled by `request` in table `t` of
/// `font`, with the alternate index for each, sorted by lookup index.
pub(crate) fn select<S>(
    t: &LayoutTable<S>,
    font: &OpenTypeFont,
    request: &FontRequest,
) -> Vec<(u16, u16)> {
    let merged;
    let ls = if request.mode == crate::request::Mode::Harf {
        let script = script_tag(request.script.as_deref());
        let lang = lang_tag(request.language.as_deref());
        match t.lang_sys(script, lang) {
            Some(ls) => ls,
            None => return Vec::new(),
        }
    } else {
        let (script, lang) = language_system(font, request);
        match t.lang_systems(&script, &lang).as_slice() {
            [] => return Vec::new(),
            [ls] => ls,
            [first, others @ ..] => {
                let mut all = (*first).clone();
                for other in others {
                    all.required = all.required.or(other.required);
                    all.features.extend(&other.features);
                }
                merged = all;
                &merged
            }
        }
    };
    let mut out: Vec<(u16, u16)> = Vec::new();
    for &fi in ls.required.iter().chain(&ls.features) {
        let Some(f) = t.features.get(fi as usize) else {
            continue;
        };
        let required = ls.required == Some(fi);
        let alt = if required {
            Some(0)
        } else {
            feature_on(request, &f.tag.as_str())
        };
        if let Some(alt) = alt {
            for &l in &f.lookups {
                if (l as usize) < t.lookups.len() && !out.iter().any(|&(x, _)| x == l) {
                    out.push((l, alt));
                }
            }
        }
    }
    out.sort_unstable();
    out
}

/// What an added feature substitutes or is substituted by: a glyph, or a
/// character that the font lacks (see [`crate::added`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum GlyphOrMissing {
    Glyph(u16),
    Missing(u32),
}

impl From<u16> for GlyphOrMissing {
    fn from(g: u16) -> GlyphOrMissing {
        GlyphOrMissing::Glyph(g)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Slot {
    pub(crate) glyph: Option<u16>,
    code: u32,
    components: Vec<u32>,
    /// See [`ShapedGlyph::parts`].
    parts: Vec<usize>,
    /// Advance adjustment (font units) after this glyph.
    kern: i32,
    /// A kern (font units) before this glyph (see [`Run::adjust_single`]).
    pre_kern: i32,
    /// Whether a single adjustment applies.
    single: bool,
    /// Offsets in scaled points.
    x_off: i32,
    y_off: i32,
    /// Input index of the first character (see [`ShapedGlyph::cluster`]).
    pub(crate) cluster: usize,
    /// The glyph pair kerning sees on the right of a pair, when not
    /// `glyph`: in `mode=base`, the character's own glyph.
    kern_glyph: Option<u16>,
    /// Whether `kern` stays at the end of the run (it cancels the space
    /// glyph of a hidden character).
    keeps_kern: bool,
    /// Whether the character is not its glyph's first (a duplicate), so
    /// that only single substitutions and adjustments see the glyph.
    unkeyed: bool,
}

pub(crate) struct Run<'a> {
    tex: &'a TexFont,
    gdef: Option<&'a Gdef>,
    pub(crate) slots: Vec<Slot>,
    /// The slots being shaped are `lo..hi`; the others are context, seen
    /// only by backtrack and lookahead sequences.
    pub(crate) lo: usize,
    pub(crate) hi: usize,
}

const MAX_NESTING: usize = 8;

impl Shaper {
    /// Selects the lookups for `request` in `font`.
    pub fn new(font: &OpenTypeFont, request: &FontRequest) -> Shaper {
        let mut s = Shaper::new_without_context(font, request);
        s.uses_context = s.gsub_lookups.iter().any(|&(li, _)| {
            lookup_kind(font.gsub.as_ref(), li).is_some_and(|k| matches!(k, 5 | 6 | 8))
        }) || s
            .gpos_lookups
            .iter()
            .any(|&li| lookup_kind(font.gpos.as_ref(), li).is_some_and(|k| matches!(k, 7 | 8)));
        s
    }

    fn new_without_context(font: &OpenTypeFont, request: &FontRequest) -> Shaper {
        Shaper {
            uses_context: false,
            added_kerns: None,
            added_gsub: None,
            tlig: feature_on(request, "tlig").is_some(),
            base: request.mode == crate::request::Mode::Base,
            by_code: request.mode != crate::request::Mode::Harf,
            gsub_lookups: font
                .gsub
                .as_ref()
                .map(|t| select(t, font, request))
                .unwrap_or_default(),
            gpos_lookups: font
                .gpos
                .as_ref()
                .map(|t| {
                    select(t, font, request)
                        .into_iter()
                        .map(|(l, _)| l)
                        .collect()
                })
                .unwrap_or_default(),
            variations: font
                .cmap
                .has_variations
                .then(|| std::sync::Arc::new(font.cmap.variations.clone())),
            no_normalize: matches!(
                request.feature("normalize"),
                Some(FeatureValue::Bool(false))
            ),
            cache: ShapeCache::default(),
        }
    }

    /// Shapes a run of characters.
    pub fn shape(&self, font: &OpenTypeFont, tex: &TexFont, text: &[u32]) -> Vec<ShapedItem> {
        let cacheable = text.len() <= CACHE_MAX_LEN;
        if cacheable
            && let Ok(c) = self.cache.0.lock()
            && let Some(hit) = c.shapes.get(text)
        {
            return hit.clone();
        }
        let input: Vec<ShapeInput> = text.iter().map(|&c| ShapeInput::Char(c)).collect();
        let out = self.shape_items(font, tex, &input);
        if cacheable && let Ok(mut c) = self.cache.0.lock() {
            if c.shapes.len() >= CACHE_MAX_ENTRIES {
                c.shapes.clear();
            }
            c.shapes.insert(text.to_vec(), out.clone());
        }
        out
    }

    /// The font kern (scaled points) that the `GPOS` lookups put between
    /// glyphs `left` and `right` when they are adjacent; 0 if none.
    pub fn pair_kern(&self, font: &OpenTypeFont, tex: &TexFont, left: u16, right: u16) -> i32 {
        if let Ok(c) = self.cache.0.lock()
            && let Some(&k) = c.kerns.get(&(left, right))
        {
            return k;
        }
        let k = self.pair_kern_uncached(font, tex, left, right);
        if let Ok(mut c) = self.cache.0.lock() {
            if c.kerns.len() >= CACHE_MAX_ENTRIES {
                c.kerns.clear();
            }
            c.kerns.insert((left, right), k);
        }
        k
    }

    /// The ligatures of the `GSUB` lookups that this shaper applies: the
    /// components and the ligature glyph.
    pub(crate) fn ligatures(&self, font: &OpenTypeFont) -> Vec<(Vec<u16>, u16)> {
        let mut out = Vec::new();
        let lookups = font.gsub.iter().flat_map(|gsub| {
            self.gsub_lookups
                .iter()
                .filter_map(|&(li, _)| gsub.lookups.get(li as usize))
        });
        for st in lookups.flat_map(|l| &l.subtables) {
            let GsubSubtable::Ligature { coverage, sets } = st else {
                continue;
            };
            for (first, set) in coverage.glyphs().into_iter().zip(sets) {
                out.extend(set.iter().map(|l| {
                    let components = std::iter::once(first).chain(l.components.iter().copied());
                    (components.collect(), l.glyph)
                }));
            }
        }
        out
    }

    /// The pairs of glyphs that the `GPOS` lookups or the added kerns can
    /// kern: a pair may still have no kern.
    pub(crate) fn kern_candidates(
        &self,
        font: &OpenTypeFont,
    ) -> std::collections::BTreeSet<(u16, u16)> {
        let mut out = std::collections::BTreeSet::new();
        if let Some(k) = &self.added_kerns {
            out.extend(k.keys().copied());
        }
        let lookups = font.gpos.iter().flat_map(|gpos| {
            self.gpos_lookups
                .iter()
                .filter_map(|&li| gpos.lookups.get(li as usize))
        });
        for st in lookups.flat_map(|l| &l.subtables) {
            match st {
                GposSubtable::PairGlyphs {
                    coverage,
                    sets,
                    pairs,
                } => {
                    for (left, &(start, len)) in coverage.glyphs().into_iter().zip(sets) {
                        let set = pairs
                            .iter()
                            .skip(start as usize)
                            .take(len as usize)
                            .filter(|(_, v1, v2)| !(v1.is_zero() && v2.is_zero()));
                        out.extend(set.map(|&(right, ..)| (left, right)));
                    }
                }
                GposSubtable::PairClasses {
                    coverage,
                    class1,
                    class2,
                    class2_count,
                    values,
                } => {
                    let count = usize::from(*class2_count);
                    let mut rights = vec![Vec::new(); count];
                    for g in 0..font.num_glyphs {
                        if let Some(r) = rights.get_mut(usize::from(class2.get(g))) {
                            r.push(g);
                        }
                    }
                    for left in coverage.glyphs() {
                        let row = values
                            .iter()
                            .skip(usize::from(class1.get(left)) * count)
                            .zip(&rights);
                        for ((v1, v2), rights) in row {
                            if !(v1.is_zero() && v2.is_zero()) {
                                out.extend(rights.iter().map(|&right| (left, right)));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn pair_kern_uncached(&self, font: &OpenTypeFont, tex: &TexFont, left: u16, right: u16) -> i32 {
        tex.scale(f64::from(self.pair_kern_units(font, tex, left, right)))
    }

    /// [`Shaper::pair_kern`] in font units.
    pub(crate) fn pair_kern_units(
        &self,
        font: &OpenTypeFont,
        tex: &TexFont,
        left: u16,
        right: u16,
    ) -> i32 {
        let added = self
            .added_kerns
            .as_ref()
            .and_then(|k| k.get(&(left, right)))
            .copied()
            .unwrap_or(0);
        let Some(gpos) = &font.gpos else {
            return added;
        };
        let slot = |g: u16, cluster: usize| Slot {
            glyph: Some(g),
            code: tex.code_of_glyph(g).unwrap_or(0),
            components: Vec::new(),
            parts: Vec::new(),
            kern: 0,
            pre_kern: 0,
            single: false,
            x_off: 0,
            y_off: 0,
            cluster,
            kern_glyph: None,
            keeps_kern: false,
            unkeyed: false,
        };
        let mut run = Run {
            tex,
            gdef: font.gdef.as_ref(),
            slots: vec![slot(left, 0), slot(right, 1)],
            lo: 0,
            hi: 2,
        };
        for &li in &self.gpos_lookups {
            run.apply_gpos_lookup(gpos, li, 0);
        }
        let own = run.slots[0].kern + run.slots[1].pre_kern;
        if self.base && own != 0 {
            own
        } else {
            own + added
        }
    }

    /// Shapes `text` as part of the longer text `before`, `text`, `after`:
    /// contextual lookups see the characters around it (luaotfload's node
    /// mode shapes across interword spaces, which count as U+0020), but
    /// only `text` is substituted and positioned.
    pub fn shape_in_context(
        &self,
        font: &OpenTypeFont,
        tex: &TexFont,
        before: &[u32],
        text: &[u32],
        after: &[u32],
    ) -> Vec<ShapedItem> {
        let marks = [before, text, after]
            .iter()
            .any(|t| self.has_marks(font, tex, t));
        self.shape_marked(font, tex, before, text, after, marks)
    }

    /// Shapes `text` in context like [`Shaper::shape_in_context`], where
    /// `marks` says whether the whole list the text is part of holds a
    /// combining mark of the font (see [`Shaper::has_marks`]).
    pub fn shape_marked(
        &self,
        font: &OpenTypeFont,
        tex: &TexFont,
        before: &[u32],
        text: &[u32],
        after: &[u32],
        marks: bool,
    ) -> Vec<ShapedItem> {
        let (before, after) = if self.uses_context {
            (before, after)
        } else {
            (&[][..], &[][..])
        };
        const MARK: u32 = u32::MAX;
        let key: Vec<u32> = [u32::from(marks)]
            .iter()
            .chain(before)
            .chain(&[MARK])
            .chain(text)
            .chain(&[MARK])
            .chain(after)
            .copied()
            .collect();
        let cacheable = key.len() <= CACHE_MAX_LEN;
        if cacheable
            && let Ok(c) = self.cache.0.lock()
            && let Some(hit) = c.shapes.get(&key)
        {
            return hit.clone();
        }
        let out = self.shape_chars(font, tex, before, text, after, marks);
        if cacheable && let Ok(mut c) = self.cache.0.lock() {
            if c.shapes.len() >= CACHE_MAX_ENTRIES {
                c.shapes.clear();
            }
            c.shapes.insert(key, out.clone());
        }
        out
    }

    /// Shapes a run of input items.
    pub fn shape_items(
        &self,
        font: &OpenTypeFont,
        tex: &TexFont,
        input: &[ShapeInput],
    ) -> Vec<ShapedItem> {
        let chars: Vec<u32> = input
            .iter()
            .map(|i| match *i {
                ShapeInput::Char(c) => c,
            })
            .collect();
        let marks = self.has_marks(font, tex, &chars);
        self.shape_chars(font, tex, &[], &chars, &[], marks)
    }

    fn shape_chars(
        &self,
        font: &OpenTypeFont,
        tex: &TexFont,
        before: &[u32],
        text: &[u32],
        after: &[u32],
        marks: bool,
    ) -> Vec<ShapedItem> {
        let (before, (text, sources), after) = if self.base {
            (before.to_vec(), (text.to_vec(), None), after.to_vec())
        } else {
            let (b, t, a) = self.node_mode_text(tex, before, text, after, marks);
            (b.0, t, a.0)
        };
        let first = before.len();
        let end = first + text.len();
        let chars: Vec<u32> = before.iter().chain(&text).chain(&after).copied().collect();
        let slot = |code: u32, glyph: Option<u16>, cluster: usize| Slot {
            glyph,
            code,
            components: Vec::new(),
            parts: Vec::new(),
            kern: 0,
            pre_kern: 0,
            single: false,
            x_off: 0,
            y_off: 0,
            cluster,
            kern_glyph: None,
            keeps_kern: false,
            unkeyed: false,
        };
        let late_notdef = self
            .added_gsub
            .as_ref()
            .is_some_and(|a| a.substitutes_missing());
        let mut slots = Vec::with_capacity(chars.len());
        for (i, c) in chars.into_iter().enumerate() {
            if c == HIDDEN {
                // A space glyph whose advance a kern cancels.
                let g = tex.glyph(0x20);
                let mut sl = slot(0x20, g, i);
                sl.kern = -g.map_or(0, |g| tex.advance(g));
                sl.keeps_kern = true;
                slots.push(sl);
                continue;
            }
            let g = tex.glyph(c);
            slots.push(slot(c, g, i));
            // In node mode, a missing character is followed by the font's
            // .notdef glyph (TeX drops the missing character itself).
            // (With an added feature that substitutes missing characters, it
            // comes after those that are left.)
            if g.is_none()
                && !self.base
                && !late_notdef
                && let Some(n) = tex.code_of_glyph(0)
            {
                slots.push(slot(n, Some(0), i));
            }
        }
        let n = slots.len();
        let mut run = Run {
            tex,
            gdef: font.gdef.as_ref(),
            slots,
            lo: 0,
            hi: n,
        };
        if self.tlig {
            run.tlig(self.base);
        }
        for slot in run.slots.iter_mut().filter(|_| self.by_code) {
            let Some(g) = slot.glyph else { continue };
            // The character the lookups know the glyph by: in base mode, a
            // character `tlig` substitutes in the character table is known
            // by its target, one other lookups substitute by its glyph.
            let key = if self.base && font.cmap.glyph(slot.code) != Some(g) {
                TLIG_SINGLES
                    .iter()
                    .find(|&&(from, to)| {
                        self.tlig && from == slot.code && font.cmap.glyph(to) == Some(g)
                    })
                    .map(|&(_, to)| to)
            } else {
                Some(slot.code)
            };
            slot.unkeyed = key.is_some_and(|k| tex.code_of_glyph(g).is_some_and(|c| c != k));
        }
        if self.base {
            // The character table holds the base-mode substitutions
            // (`smcp`, `tlig`'s quotes, …): a character's kerns are those
            // of its substituted glyph, with the characters whose own glyph
            // follows (observed: `'s` is kerned as `’s`, but there is no
            // kern between `s` and `'`, nor between `C` and `a` with
            // `smcp`).
            for slot in &mut run.slots {
                if slot.components.is_empty()
                    && let Some(g) = font.cmap.glyph(slot.code)
                    && Some(g) != slot.glyph
                {
                    slot.kern_glyph = Some(g);
                }
            }
        }
        // The slots being shaped: those of the characters of `text`.
        run.lo = run
            .slots
            .iter()
            .position(|s| s.cluster >= first)
            .unwrap_or(run.slots.len());
        run.hi = run
            .slots
            .iter()
            .position(|s| s.cluster >= end)
            .unwrap_or(run.slots.len());
        // The added features, each before one of the font's lookups or
        // after them all.
        let mut added = self.added_gsub.iter().flat_map(|a| &a.0).peekable();
        if let Some(gsub) = &font.gsub {
            for &(li, alt) in &self.gsub_lookups {
                while let Some((_, c)) = added.next_if(|(before, _)| *before <= li) {
                    run.apply_added(c);
                }
                run.apply_gsub_lookup(gsub, li, alt, 0);
            }
        }
        for (_, c) in added {
            run.apply_added(c);
        }
        if late_notdef && let Some(n) = tex.code_of_glyph(0) {
            let mut i = run.lo;
            while i < run.hi {
                if run.slots[i].glyph.is_none() {
                    i += 1;
                    let cluster = run.slots[i - 1].cluster;
                    run.slots.insert(i, slot(n, Some(0), cluster));
                    run.hi += 1;
                }
                i += 1;
            }
        }
        if let Some(gpos) = &font.gpos {
            for &li in &self.gpos_lookups {
                run.apply_gpos_lookup(gpos, li, 0);
            }
        }
        if let Some(k) = &self.added_kerns {
            run.add_kerns(k, self.base);
        }
        let (lo, hi) = (run.lo, run.hi);
        run.slots.truncate(hi);
        run.slots.drain(..lo);
        for s in &mut run.slots {
            s.cluster -= first;
            if let Some(src) = &sources {
                s.cluster = src.get(s.cluster).copied().unwrap_or(s.cluster);
            }
        }
        run.output()
    }
}

/// Stands, in the text being shaped, for a default ignorable character
/// that becomes a space glyph and a kern cancelling it (a value no
/// character has).
const HIDDEN: u32 = 0xFFFF_FFFF;

impl Shaper {
    /// Whether `text` holds a combining mark: a character with a nonzero
    /// combining class, in the font or not, or one whose glyph has GDEF
    /// class mark. luaotfload normalizes a list only if it holds one
    /// (observed: Harano Aji composes `か` and U+3099, and `A` and U+030A,
    /// which it does not have, though its GDEF has neither as a mark).
    pub fn has_marks(&self, font: &OpenTypeFont, tex: &TexFont, text: &[u32]) -> bool {
        let classes = font
            .gdef
            .as_ref()
            .map(|d| &d.glyph_class)
            .filter(|c| !matches!(c, crate::layout::common::ClassDef::Empty));
        text.iter().any(|&c| {
            c >= 0x300
                && (crate::normalize::combining_class(c) != 0
                    || tex
                        .glyph(c)
                        .is_some_and(|g| classes.is_some_and(|cl| cl.get(g) == 3)))
        })
    }

    /// Whether node mode shapes other characters than `text` (see
    /// [`Shaper::has_marks`] for `marks`).
    pub fn changes_text(&self, tex: &TexFont, text: &[u32], marks: bool) -> bool {
        !self.base && self.node_mode_text(tex, &[], text, &[], marks).1.0 != text
    }

    /// The text luaotfload's node mode shapes for `before`, `text` and
    /// `after` (observed): default ignorable characters are hidden, a few
    /// characters are replaced (see [`crate::normalize::replacement`]),
    /// and the text is normalized (see [`crate::normalize`]) if `marks`
    /// (see [`Shaper::has_marks`]). With each text, where its characters
    /// come from in the input when variation selectors were dropped (and
    /// nothing was normalized), so that glyphs keep their nodes.
    #[allow(clippy::type_complexity)]
    fn node_mode_text(
        &self,
        tex: &TexFont,
        before: &[u32],
        text: &[u32],
        after: &[u32],
        marks: bool,
    ) -> (
        (Vec<u32>, Option<Vec<usize>>),
        (Vec<u32>, Option<Vec<usize>>),
        (Vec<u32>, Option<Vec<usize>>),
    ) {
        let has = |c: u32| tex.has_char(c);
        let width = |c: u32| tex.char(c).map(|m| m.width);
        let map = |t: &[u32]| {
            let mut out: Vec<u32> = Vec::with_capacity(t.len());
            let mut src: Vec<usize> = Vec::with_capacity(t.len());
            let mut dropped = false;
            for (i, &c) in t.iter().enumerate() {
                let len = out.len();
                // Observed: in a font with variation sequences, a
                // selector goes, turning the character before it into its
                // variant if the font has one.
                // The variant goes through the replacements too (observed:
                // a compatibility ideograph becomes its unified form).
                if let Some(vars) = &self.variations
                    && ((0xFE00..=0xFE0F).contains(&c) || (0xE0100..=0xE01EF).contains(&c))
                {
                    if let Some(&last) = out.last()
                        && let Some(code) = vars.get(&(last, c)).and_then(|&g| tex.code_of_glyph(g))
                    {
                        out.pop();
                        let from = src.pop().unwrap_or(i);
                        match crate::normalize::replacement(code, has, width)
                            .filter(|_| !self.no_normalize)
                        {
                            Some(r) => out.extend(r),
                            None => out.push(code),
                        }
                        src.resize(out.len(), from);
                    }
                    dropped = true;
                    continue;
                }
                if c < 0x300 {
                    out.push(c);
                } else if crate::normalize::is_hidden(c) && has(0x20) {
                    out.push(HIDDEN);
                } else if let Some(r) =
                    crate::normalize::replacement(c, has, width).filter(|_| !self.no_normalize)
                {
                    out.extend(r);
                } else {
                    out.push(c);
                }
                src.resize(out.len().max(len), i);
            }
            if marks && !self.no_normalize {
                let n = crate::normalize::normalize(&out, |c| c == HIDDEN || has(c));
                let keep = dropped && n == out;
                (n, keep.then_some(src))
            } else {
                (out, dropped.then_some(src))
            }
        };
        (map(before), map(text), map(after))
    }
}

/// The type of lookup `li` of `table`, if it exists.
fn lookup_kind<S>(table: Option<&LayoutTable<S>>, li: u16) -> Option<u16> {
    table?.lookups.get(usize::from(li)).map(|l| l.kind)
}

impl Run<'_> {
    fn output(self) -> Vec<ShapedItem> {
        let mut out = Vec::with_capacity(self.slots.len() + 4);
        let n = self.slots.len();
        for (i, s) in self.slots.into_iter().enumerate() {
            let (kern, keep) = (s.kern, s.keeps_kern);
            if s.pre_kern != 0 {
                out.push(ShapedItem::Kern(self.tex.scale(f64::from(s.pre_kern))));
            }
            out.push(ShapedItem::Glyph(ShapedGlyph {
                code: s.code,
                glyph: s.glyph,
                components: s.components,
                parts: s.parts,
                x_offset: s.x_off,
                y_offset: s.y_off,
                cluster: s.cluster,
                unsafe_to_break: false,
                injection: (s.single && kern != 0).then(|| {
                    (
                        self.tex.scale(f64::from(s.pre_kern)),
                        self.tex.scale(f64::from(kern)),
                    )
                }),
            }));
            if kern != 0 && (i + 1 < n || keep) {
                out.push(ShapedItem::Kern(self.tex.scale(f64::from(kern))));
            }
        }
        out
    }

    pub(crate) fn set_glyph(&mut self, i: usize, g: u16) {
        let code = self.tex.code_of_glyph(g).unwrap_or(self.slots[i].code);
        let s = &mut self.slots[i];
        s.glyph = Some(g);
        s.code = code;
        s.unkeyed = false;
    }

    /// Like [`Run::set_glyph`], also for a character that the font lacks.
    pub(crate) fn set_glyph_or_missing(&mut self, i: usize, g: GlyphOrMissing) {
        match g {
            GlyphOrMissing::Glyph(g) => self.set_glyph(i, g),
            GlyphOrMissing::Missing(c) => {
                let s = &mut self.slots[i];
                s.glyph = None;
                s.code = c;
                s.unkeyed = false;
            }
        }
    }

    /// The glyph of slot `i`, or its character if the font lacks it.
    pub(crate) fn glyph_or_missing(&self, i: usize) -> GlyphOrMissing {
        let s = &self.slots[i];
        s.glyph
            .map_or(GlyphOrMissing::Missing(s.code), GlyphOrMissing::Glyph)
    }

    /// Like [`Run::keyed`], also for a character that the font lacks.
    pub(crate) fn keyed_or_missing(&self, i: usize) -> Option<GlyphOrMissing> {
        (!self.slots[i].unkeyed).then(|| self.glyph_or_missing(i))
    }

    /// The glyph of slot `k` as the lookups other than single
    /// substitutions and adjustments see it: none for a duplicate
    /// character (see the module documentation).
    pub(crate) fn keyed(&self, k: usize) -> Option<u16> {
        let s = &self.slots[k];
        s.glyph.filter(|_| !s.unkeyed)
    }

    /// The glyph of slot `j` as pair kerning sees it on the right of a
    /// pair: in base mode, the character's own glyph (none when the
    /// character is a duplicate).
    fn right_glyph(&self, j: usize) -> Option<u16> {
        let s = &self.slots[j];
        match s.kern_glyph {
            Some(g) => (self.tex.code_of_glyph(g) == Some(s.code)).then_some(g),
            None => self.keyed(j),
        }
    }

    fn component_codes(&self, i: usize) -> Vec<u32> {
        let s = &self.slots[i];
        if s.components.is_empty() {
            vec![s.code]
        } else {
            s.components.clone()
        }
    }

    /// Applies `tlig`. In `mode=base` the single substitutions are made in
    /// the character table, so the characters keep their codes, and the
    /// ligatures of substituted characters (` `` `, `''`, ``!` ``, ``?` ``)
    /// are not formed: LuaTeX shows two ‘ for ` `` ` there (observed with
    /// newtxtext's `TeXGyreTermesX` fonts), while `--` still makes –.
    fn tlig(&mut self, base: bool) {
        let has = |c: u32| self.tex.char(c).map(|m| m.glyph);
        let substituted = |c: u32| {
            base && TLIG_SINGLES
                .iter()
                .any(|&(from, to)| from == c && has(to).is_some())
        };
        let mut i = 0;
        while i < self.slots.len() {
            let mut matched = false;
            for &(seq, res) in TLIG_LIGATURES {
                let Some(g) = has(res) else { continue };
                if seq.iter().any(|&c| substituted(c)) {
                    continue;
                }
                let end = i + seq.len();
                if end <= self.slots.len()
                    && self.slots[i..end]
                        .iter()
                        .zip(seq)
                        .all(|(s, &c)| s.code == c && s.components.is_empty())
                {
                    let comps: Vec<u32> = (i..end).flat_map(|k| self.component_codes(k)).collect();
                    self.slots.drain(i + 1..end);
                    self.set_glyph(i, g);
                    self.slots[i].code = res;
                    self.slots[i].components = comps;
                    matched = true;
                    break;
                }
            }
            let _ = matched;
            i += 1;
        }
        if base {
            return;
        }
        for i in 0..self.slots.len() {
            if !self.slots[i].components.is_empty() {
                continue;
            }
            let c = self.slots[i].code;
            if let Some(&(_, res)) = TLIG_SINGLES.iter().find(|(from, _)| *from == c)
                && let Some(g) = has(res)
            {
                self.set_glyph(i, g);
                self.slots[i].code = res;
            }
        }
    }

    /// Whether glyph `g` is skipped by a lookup with `flag`.
    fn skipped(&self, g: Option<u16>, flag: u16, mark_set: Option<u16>) -> bool {
        // Most lookups skip nothing.
        const SKIPS: u16 =
            IGNORE_BASE_GLYPHS | IGNORE_LIGATURES | IGNORE_MARKS | MARK_ATTACHMENT_TYPE;
        if flag & SKIPS == 0 && mark_set.is_none() {
            return false;
        }
        let Some(g) = g else { return false };
        let Some(gdef) = self.gdef else { return false };
        let class = gdef.glyph_class.get(g);
        match class {
            1 if flag & IGNORE_BASE_GLYPHS != 0 => true,
            2 if flag & IGNORE_LIGATURES != 0 => true,
            3 => {
                if flag & IGNORE_MARKS != 0 {
                    return true;
                }
                if let Some(set) = mark_set {
                    return gdef
                        .mark_sets
                        .get(set as usize)
                        .is_none_or(|c| c.get(g).is_none());
                }
                let t = (flag & MARK_ATTACHMENT_TYPE) >> 8;
                t != 0 && gdef.mark_attach_class.get(g) != t
            }
            _ => false,
        }
    }

    /// The next non-skipped position after `i`.
    pub(crate) fn next(&self, i: usize, flag: u16, ms: Option<u16>) -> Option<usize> {
        (i + 1..self.slots.len()).find(|&k| !self.skipped(self.slots[k].glyph, flag, ms))
    }

    /// The next non-skipped position after `i` among the slots being shaped
    /// (for input sequences, which cannot extend into the context).
    pub(crate) fn next_in(&self, i: usize, flag: u16, ms: Option<u16>) -> Option<usize> {
        self.next(i, flag, ms).filter(|&k| k < self.hi)
    }

    /// The previous non-skipped position before `i`.
    pub(crate) fn prev(&self, i: usize, flag: u16, ms: Option<u16>) -> Option<usize> {
        (0..i)
            .rev()
            .find(|&k| !self.skipped(self.slots[k].glyph, flag, ms))
    }

    fn apply_gsub_lookup(
        &mut self,
        gsub: &LayoutTable<GsubSubtable>,
        li: u16,
        alt: u16,
        depth: usize,
    ) {
        let Some(lookup) = gsub.lookups.get(li as usize) else {
            return;
        };
        if lookup.kind == 8 {
            let mut i = self.hi;
            while i > self.lo {
                i -= 1;
                self.gsub_at(gsub, li, alt, i, depth);
            }
            return;
        }
        let mut i = self.lo;
        while i < self.hi {
            let len_before = self.slots.len();
            let consumed = self.gsub_at(gsub, li, alt, i, depth);
            // Multiple substitutions grow the buffer (skip the new glyphs),
            // ligatures shrink it.
            let len_after = self.slots.len();
            self.hi = (self.hi + len_after).saturating_sub(len_before);
            i += 1 + (len_after + consumed).saturating_sub(len_before);
        }
    }

    /// Applies lookup `li` at position `i`. Returns the number of glyphs
    /// consumed by a ligature (0 otherwise).
    fn gsub_at(
        &mut self,
        gsub: &LayoutTable<GsubSubtable>,
        li: u16,
        alt: u16,
        i: usize,
        depth: usize,
    ) -> usize {
        let Some(lookup) = gsub.lookups.get(li as usize) else {
            return 0;
        };
        let (flag, ms) = (lookup.flag, lookup.mark_filtering_set);
        let Some(g) = self.slots[i].glyph else {
            return 0;
        };
        if self.skipped(Some(g), flag, ms) {
            return 0;
        }
        let key = self.keyed(i);
        for st in &lookup.subtables {
            match st {
                GsubSubtable::SingleDelta { coverage, delta } => {
                    if coverage.get(g).is_some() {
                        self.set_glyph(i, g.wrapping_add(*delta as u16));
                        return 0;
                    }
                }
                GsubSubtable::SingleList {
                    coverage,
                    substitutes,
                } => {
                    if let Some(&s) = coverage.get(g).and_then(|k| substitutes.get(k as usize)) {
                        self.set_glyph(i, s);
                        return 0;
                    }
                }
                GsubSubtable::Multiple {
                    coverage,
                    sequences,
                } => {
                    if let Some(seq) = coverage.get(g).and_then(|k| sequences.get(k as usize)) {
                        self.multiple(i, seq);
                        return 0;
                    }
                }
                GsubSubtable::Alternate {
                    coverage,
                    alternates,
                } => {
                    if let Some(set) = coverage.get(g).and_then(|k| alternates.get(k as usize))
                        && let Some(&a) = set.get(alt as usize)
                    {
                        self.set_glyph(i, a);
                        return 0;
                    }
                }
                GsubSubtable::Ligature { coverage, sets } => {
                    let Some(set) = key
                        .and_then(|g| coverage.get(g))
                        .and_then(|k| sets.get(k as usize))
                    else {
                        continue;
                    };
                    for lig in set {
                        let mut positions = vec![i];
                        let mut ok = true;
                        let mut cur = i;
                        for &c in &lig.components {
                            match self.next_in(cur, flag, ms) {
                                Some(k) if self.keyed(k) == Some(c) => {
                                    positions.push(k);
                                    cur = k;
                                }
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if !ok {
                            continue;
                        }
                        return self.ligature(&positions, lig.glyph);
                    }
                }
                GsubSubtable::Context(ctx) => {
                    if depth < MAX_NESTING
                        && let Some((positions, records)) = self.match_context(ctx, i, flag, ms)
                    {
                        for r in records {
                            if let Some(&p) = positions.get(r.sequence_index as usize)
                                && p < self.slots.len()
                            {
                                self.gsub_at(gsub, r.lookup_index, alt, p, depth + 1);
                            }
                        }
                        return 0;
                    }
                }
                GsubSubtable::ReverseChain {
                    coverage,
                    backtrack,
                    lookahead,
                    substitutes,
                } => {
                    if let Some(k) = key.and_then(|g| coverage.get(g))
                        && self.match_coverages_back(i, backtrack, flag, ms)
                        && self
                            .match_coverages_ahead(i, lookahead, flag, ms, false)
                            .is_some()
                        && let Some(&s) = substitutes.get(k as usize)
                    {
                        self.set_glyph(i, s);
                        return 0;
                    }
                }
                GsubSubtable::Unsupported(_) => {}
            }
        }
        0
    }

    /// Replaces the glyph at `i` by the sequence `seq` (removes it when
    /// `seq` is empty).
    pub(crate) fn multiple(&mut self, i: usize, seq: &[impl Into<GlyphOrMissing> + Copy]) {
        if seq.is_empty() {
            self.slots.remove(i);
            return;
        }
        let template = self.slots[i].clone();
        for (k, &ng) in seq.iter().enumerate() {
            if k > 0 {
                self.slots.insert(i + k, template.clone());
            }
            self.set_glyph_or_missing(i + k, ng.into());
        }
    }

    /// Forms ligature `glyph` from the glyphs at `positions` (ascending;
    /// the first one's slot keeps it). Returns the number of glyphs
    /// removed.
    pub(crate) fn ligature(
        &mut self,
        positions: &[usize],
        glyph: impl Into<GlyphOrMissing>,
    ) -> usize {
        let i = positions[0];
        let comps: Vec<u32> = positions
            .iter()
            .flat_map(|&k| self.component_codes(k))
            .collect();
        let parts: Vec<usize> = positions
            .iter()
            .map(|&k| self.slots[k].components.len().max(1))
            .collect();
        for &k in positions[1..].iter().rev() {
            self.slots.remove(k);
        }
        self.set_glyph_or_missing(i, glyph.into());
        self.slots[i].components = comps;
        self.slots[i].parts = if parts.iter().all(|&n| n == 1) {
            Vec::new()
        } else {
            parts
        };
        positions.len() - 1
    }

    fn match_coverages_back(
        &self,
        i: usize,
        covs: &[Coverage],
        flag: u16,
        ms: Option<u16>,
    ) -> bool {
        let mut cur = i;
        for c in covs {
            match self.prev(cur, flag, ms) {
                Some(k) if self.keyed(k).is_some_and(|g| c.get(g).is_some()) => cur = k,
                _ => return false,
            }
        }
        true
    }

    /// Matches coverages after `i`; returns the matched positions. An
    /// `input` sequence stays within the slots being shaped.
    fn match_coverages_ahead(
        &self,
        i: usize,
        covs: &[Coverage],
        flag: u16,
        ms: Option<u16>,
        input: bool,
    ) -> Option<Vec<usize>> {
        let mut cur = i;
        let mut out = Vec::with_capacity(covs.len());
        for c in covs {
            let next = if input {
                self.next_in(cur, flag, ms)
            } else {
                self.next(cur, flag, ms)
            };
            match next {
                Some(k) if self.keyed(k).is_some_and(|g| c.get(g).is_some()) => {
                    out.push(k);
                    cur = k;
                }
                _ => return None,
            }
        }
        Some(out)
    }

    /// Matches a contextual subtable at `i`; returns the input positions
    /// and the lookups to apply.
    fn match_context<'c>(
        &self,
        ctx: &'c Context,
        i: usize,
        flag: u16,
        ms: Option<u16>,
    ) -> Option<(Vec<usize>, &'c [LookupRecord])> {
        let g = self.keyed(i)?;
        match ctx {
            Context::Coverages {
                backtrack,
                input,
                lookahead,
                lookups,
            } => {
                let first = input.first()?;
                first.get(g)?;
                let mut positions = vec![i];
                positions.extend(self.match_coverages_ahead(i, &input[1..], flag, ms, true)?);
                let last = *positions.last()?;
                if !self.match_coverages_back(i, backtrack, flag, ms) {
                    return None;
                }
                self.match_coverages_ahead(last, lookahead, flag, ms, false)?;
                Some((positions, lookups))
            }
            Context::Glyphs {
                coverage,
                rule_sets,
            } => {
                let set = rule_sets.get(coverage.get(g)? as usize)?;
                let val = |k: usize| self.keyed(k).map(u32::from);
                self.match_rules(set, i, flag, ms, &val, &val, &val)
            }
            Context::Classes {
                coverage,
                backtrack,
                input,
                lookahead,
                rule_sets,
            } => {
                coverage.get(g)?;
                let set = rule_sets.get(input.get(g) as usize)?;
                let cls = |cd: &crate::layout::ClassDef, k: usize| {
                    self.keyed(k).map(|g| u32::from(cd.get(g)))
                };
                self.match_rules(
                    set,
                    i,
                    flag,
                    ms,
                    &|k| cls(backtrack, k),
                    &|k| cls(input, k),
                    &|k| cls(lookahead, k),
                )
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn match_rules<'c>(
        &self,
        rules: &'c [ContextRule],
        i: usize,
        flag: u16,
        ms: Option<u16>,
        back_val: &dyn Fn(usize) -> Option<u32>,
        in_val: &dyn Fn(usize) -> Option<u32>,
        ahead_val: &dyn Fn(usize) -> Option<u32>,
    ) -> Option<(Vec<usize>, &'c [LookupRecord])> {
        'rules: for r in rules {
            let mut positions = vec![i];
            let mut cur = i;
            for &v in &r.input {
                match self.next_in(cur, flag, ms) {
                    Some(k) if in_val(k) == Some(u32::from(v)) => {
                        positions.push(k);
                        cur = k;
                    }
                    _ => continue 'rules,
                }
            }
            for &v in &r.lookahead {
                match self.next(cur, flag, ms) {
                    Some(k) if ahead_val(k) == Some(u32::from(v)) => cur = k,
                    _ => continue 'rules,
                }
            }
            let mut cur = i;
            for &v in &r.backtrack {
                match self.prev(cur, flag, ms) {
                    Some(k) if back_val(k) == Some(u32::from(v)) => cur = k,
                    _ => continue 'rules,
                }
            }
            return Some((positions, &r.lookups));
        }
        None
    }

    /// Adds the kerns of added features (see [`Shaper::added_kerns`]) to
    /// the adjacent glyphs of the slots being shaped: observed, they sum
    /// with the font's own kerns (before the second glyph, see
    /// [`Run::adjust_pair`]) into one font kern, or in base mode only
    /// kern pairs the font does not kern.
    fn add_kerns(&mut self, kerns: &std::collections::HashMap<(u16, u16), i32>, base: bool) {
        for i in self.lo..self.hi.saturating_sub(1) {
            let right = &self.slots[i + 1];
            let (Some(l), Some(r)) = (self.slots[i].glyph, right.kern_glyph.or(right.glyph)) else {
                continue;
            };
            let own = self.slots[i].kern + right.pre_kern;
            if let Some(&k) = kerns.get(&(l, r))
                && !(base && own != 0)
            {
                self.slots[i + 1].pre_kern += k;
            }
        }
    }

    fn apply_gpos_lookup(&mut self, gpos: &LayoutTable<GposSubtable>, li: u16, depth: usize) {
        for i in self.lo..self.hi {
            self.gpos_at(gpos, li, i, depth);
        }
    }

    /// A single adjustment: observed (Harano Aji's `palt` in lualatex's
    /// node mode), the horizontal placement is a kern before the glyph,
    /// not an offset, and the advance is a kern after it less that
    /// placement, kept at the end of the run.
    fn adjust_single(&mut self, i: usize, v: &ValueRecord) {
        let s = &mut self.slots[i];
        let (dx, adv) = (i32::from(v.x_placement), i32::from(v.x_advance));
        s.pre_kern += dx;
        s.kern += adv - dx;
        s.single = true;
        if adv != dx {
            s.keeps_kern = true;
        }
        s.y_off += self.tex.scale(f64::from(v.y_placement));
    }

    /// A pair adjustment: observed, the first glyph's advance is a kern
    /// before the second glyph (luaotfload's `leftkern` of the second),
    /// after any marks between them.
    fn adjust_pair(&mut self, i: usize, j: usize, v1: &ValueRecord, v2: &ValueRecord) {
        self.slots[j].pre_kern += i32::from(v1.x_advance);
        let v1 = ValueRecord {
            x_advance: 0,
            ..*v1
        };
        self.adjust(i, &v1);
        self.adjust(j, v2);
    }

    fn adjust(&mut self, i: usize, v: &ValueRecord) {
        let s = &mut self.slots[i];
        s.kern += i32::from(v.x_advance);
        s.x_off += self.tex.scale(f64::from(v.x_placement));
        s.y_off += self.tex.scale(f64::from(v.y_placement));
    }

    fn gpos_at(&mut self, gpos: &LayoutTable<GposSubtable>, li: u16, i: usize, depth: usize) {
        let Some(lookup) = gpos.lookups.get(li as usize) else {
            return;
        };
        let (flag, ms) = (lookup.flag, lookup.mark_filtering_set);
        let Some(g) = self.slots[i].glyph else {
            return;
        };
        if self.skipped(Some(g), flag, ms) {
            return;
        }
        let key = self.keyed(i);
        for st in &lookup.subtables {
            match st {
                GposSubtable::Single { coverage, values } => {
                    if let Some(k) = coverage.get(g) {
                        let v = if values.len() == 1 {
                            values[0]
                        } else {
                            values.get(k as usize).copied().unwrap_or_default()
                        };
                        self.adjust_single(i, &v);
                        return;
                    }
                }
                GposSubtable::PairGlyphs {
                    coverage,
                    sets,
                    pairs,
                } => {
                    let Some(&(start, len)) = key
                        .and_then(|g| coverage.get(g))
                        .and_then(|k| sets.get(k as usize))
                    else {
                        continue;
                    };
                    let set = pairs
                        .get(start as usize..(start as usize).saturating_add(len as usize))
                        .unwrap_or(&[]);
                    let Some(j) = self.next(i, flag, ms) else {
                        return;
                    };
                    let Some(g2) = self.right_glyph(j) else {
                        return;
                    };
                    let found = match set.binary_search_by_key(&g2, |e| e.0) {
                        Ok(k) => Some(set[k]),
                        Err(_) => set.iter().find(|e| e.0 == g2).copied(),
                    };
                    // A zero adjustment counts as no match, so that later
                    // subtables can kern the pair (as luaotfload does).
                    if let Some((_, v1, v2)) = found
                        && !(v1.is_zero() && v2.is_zero())
                    {
                        self.adjust_pair(i, j, &v1, &v2);
                        return;
                    }
                }
                GposSubtable::PairClasses {
                    coverage,
                    class1,
                    class2,
                    class2_count,
                    values,
                } => {
                    let Some(g) = key.filter(|&g| coverage.get(g).is_some()) else {
                        continue;
                    };
                    let Some(j) = self.next(i, flag, ms) else {
                        return;
                    };
                    let Some(g2) = self.right_glyph(j) else {
                        return;
                    };
                    let idx =
                        class1.get(g) as usize * *class2_count as usize + class2.get(g2) as usize;
                    if let Some(&(v1, v2)) = values.get(idx)
                        && !(v1.is_zero() && v2.is_zero())
                    {
                        self.adjust_pair(i, j, &v1, &v2);
                        return;
                    }
                }
                GposSubtable::MarkToBase {
                    marks,
                    bases,
                    mark_records,
                    base_anchors,
                } => {
                    let Some(mr) = key
                        .and_then(|g| marks.get(g))
                        .and_then(|k| mark_records.get(k as usize))
                    else {
                        continue;
                    };
                    // The base is the previous non-mark glyph (for
                    // mark-to-mark, lookup type 6, the previous glyph).
                    let is_mark = |k: usize| {
                        self.slots[k]
                            .glyph
                            .is_some_and(|g| self.gdef.is_some_and(|d| d.glyph_class.get(g) == 3))
                    };
                    let base = if lookup.kind == 6 {
                        // The previous mark, with only marks in between
                        // (both marks belong to the same base).
                        self.prev(i, flag, ms)
                            .filter(|&k| is_mark(k) && (k + 1..i).all(is_mark))
                    } else {
                        (0..i).rev().find(|&k| {
                            self.slots[k].glyph.is_some_and(|bg| {
                                self.gdef.is_none_or(|d| d.glyph_class.get(bg) != 3)
                            })
                        })
                    };
                    let Some(b) = base else { continue };
                    let Some(bg) = self.keyed(b) else {
                        continue;
                    };
                    let Some(ba) = bases
                        .get(bg)
                        .and_then(|k| base_anchors.get(k as usize))
                        .and_then(|row| row.get(mr.class as usize).copied().flatten())
                    else {
                        continue;
                    };
                    self.attach(i, b, (ba.x, ba.y), (mr.anchor.x, mr.anchor.y));
                    return;
                }
                GposSubtable::MarkToLigature {
                    marks,
                    ligatures,
                    mark_records,
                    lig_anchors,
                } => {
                    let Some(mr) = key
                        .and_then(|g| marks.get(g))
                        .and_then(|k| mark_records.get(k as usize))
                    else {
                        continue;
                    };
                    let Some(b) = (0..i).rev().find(|&k| {
                        self.slots[k]
                            .glyph
                            .is_some_and(|bg| self.gdef.is_none_or(|d| d.glyph_class.get(bg) != 3))
                    }) else {
                        continue;
                    };
                    let Some(bg) = self.keyed(b) else {
                        continue;
                    };
                    // Attach to the last component that has an anchor.
                    let Some(ba) = ligatures
                        .get(bg)
                        .and_then(|k| lig_anchors.get(k as usize))
                        .and_then(|comps| {
                            comps
                                .iter()
                                .rev()
                                .find_map(|row| row.get(mr.class as usize).copied().flatten())
                        })
                    else {
                        continue;
                    };
                    self.attach(i, b, (ba.x, ba.y), (mr.anchor.x, mr.anchor.y));
                    return;
                }
                GposSubtable::Context(ctx) => {
                    if depth < MAX_NESTING
                        && let Some((positions, records)) = self.match_context(ctx, i, flag, ms)
                    {
                        for r in records {
                            if let Some(&p) = positions.get(r.sequence_index as usize) {
                                self.gpos_at(gpos, r.lookup_index, p, depth + 1);
                            }
                        }
                        return;
                    }
                }
                GposSubtable::Cursive { .. } | GposSubtable::Unsupported(_) => {}
            }
        }
    }

    /// Positions mark `m` on base `b`: the mark's anchor goes to the
    /// base's anchor. The offset is relative to the mark's own position,
    /// which follows the advances of the glyphs from `b` to `m`.
    fn attach(&mut self, m: usize, b: usize, base: (i16, i16), mark: (i16, i16)) {
        // Advances from the base to the mark, in font units.
        let mut advance = 0i32;
        for k in b..m {
            if let Some(g) = self.slots[k].glyph {
                advance += self.tex.advance(g);
            }
            advance += self.slots[k].kern;
        }
        let dx = self
            .tex
            .scale(f64::from(base.0) - f64::from(mark.0) - f64::from(advance));
        let dy = self.tex.scale(f64::from(base.1) - f64::from(mark.1));
        // The base's own offset (a mark attached to a mark) is added in
        // scaled points.
        let (bx, by) = (self.slots[b].x_off, self.slots[b].y_off);
        let s = &mut self.slots[m];
        s.x_off = bx + dx;
        s.y_off = by + dy;
    }
}
