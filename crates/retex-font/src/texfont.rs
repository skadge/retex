//! The TeX font that luaotfload builds from an OpenType font.
//!
//! In LuaTeX, a font is a table of characters indexed by character code,
//! each with a width, height, depth and italic correction in scaled
//! points, plus the font parameters `\fontdimen1`–`\fontdimen7`. For
//! OpenType fonts luaotfload builds this table; [`TexFont::new`] builds the
//! same one. The rules below were established by black-box comparison with
//! `luatex` (see `tests/gen/metrics.tex` and `tests/metrics.rs`):
//!
//! * **Character codes.** Every code point of the Unicode `cmap` is a
//!   character. Glyphs that no code point maps to get consecutive codes in
//!   Unicode plane 15 (private use), starting at U+F0000, in glyph-id
//!   order (`.notdef`, glyph 0, gets U+F0000).
//! * **Scaling.** With `f = size / unitsPerEm` (as `f64`), a value of `v`
//!   font units becomes `round(v · f)`, rounding halves up.
//! * **Width** is the advance width (`hmtx`).
//! * **Height and depth** come from the glyph's bounding box: `max(yMax,
//!   0)` and `max(−yMin, 0)`, with the box rounded to integers first
//!   ([`round_bbox`]). For CFF outlines the box is the box of all
//!   outline points *including off-curve control points*; for TrueType it
//!   is the box stored in `glyf`.
//! * **Italic correction** is the `MATH` table's italic correction when
//!   the glyph has one (any request, not only `script=math`). Otherwise it
//!   is zero unless the font has a nonzero italic
//!   angle (and the `itlc` feature, on by default, is not disabled). Then
//!   it is `max(xMax − advance + 20, 0)` font units.
//! * **Parameters.** `\fontdimen1` (slant) is `−tan(italicAngle)` (an
//!   unscaled factor, so `0.25` is 16384 sp); `\fontdimen2` (space) is the
//!   advance of U+0020; `\fontdimen3` and `\fontdimen4` (stretch and
//!   shrink) are a half and a third of it, or zero for a monospaced font
//!   (`post` `isFixedPitch` set, or PANOSE proportion 9); `\fontdimen5`
//!   (x-height) is the `OS/2` `sxHeight`, or the height of `x` when that
//!   is zero; `\fontdimen6` (quad) is the em (the size); `\fontdimen7`
//!   (extra space) is a third of the space, or zero when monospaced.
//!   Fractions are taken before rounding.
//! * **`\fontdimen8`** is the cap height (`OS/2` `sCapHeight`), as with
//!   XeTeX; so OpenType fonts have 8 parameters.
//! * **Math fonts.** With `script=math` and a `MATH` table, the font gets
//!   luaotfload's `MathConstants` ([`MathValue`]); the option
//!   `mathfontdimen=xetex` then sets `\fontdimen10`–`65` to the 56
//!   constants in table order (XeTeX's layout), `mathfontdimen=tex2` sets
//!   `\fontdimen8`–`22` to the TeX symbol font parameters (σ8–σ22) and
//!   `mathfontdimen=tex3` sets `\fontdimen9`–`13` to the big operator
//!   spacings (ξ9–ξ13), each derived from the constants as listed in
//!   [`TEX2_PARAMS`] and [`TEX3_PARAMS`]. The last `mathfontdimen` wins.
//! * **Size.** A size given with `scaled` (negative in TeX's convention)
//!   multiplies the design size from the `GPOS` `size` feature, or 10pt if
//!   there is none.
//! * **Design size** as seen by TeX is 0, so `\fontname` always ends with
//!   ` at <size>`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use crate::cff::Cff;
use crate::font::OpenTypeFont;
use crate::layout::GsubSubtable;
use crate::request::{FeatureValue, FontRequest};
use crate::{Error, Tag};

/// A math constant as luaotfload reports it (in the font's
/// `MathConstants` table and through `luaotfload.aux.get_math_dimension`):
/// percentages are integers, lengths unrounded scaled points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MathValue {
    /// A percentage (`ScriptPercentScaleDown` and the like).
    Percent(i32),
    /// A length in scaled points, not rounded.
    Scaled(f64),
}

impl MathValue {
    /// The value as TeX reads it into a dimension or integer.
    pub fn to_sp(self) -> i32 {
        match self {
            MathValue::Percent(p) => p,
            MathValue::Scaled(v) => round_sp(v),
        }
    }
}

/// `mathfontdimen=tex2`: the constant behind `\fontdimen8`–`22` (σ8–σ22:
/// num1–3, denom1–2, sup1–3, sub1–2, sup_drop, sub_drop, delim1–2,
/// axis_height). Observed with Latin Modern Math and Libertinus Math.
pub const TEX2_PARAMS: [&str; 15] = [
    "FractionNumeratorDisplayStyleShiftUp",
    "FractionNumeratorShiftUp",
    "StackTopShiftUp",
    "FractionDenominatorDisplayStyleShiftDown",
    "FractionDenominatorShiftDown",
    "SuperscriptShiftUp",
    "SuperscriptShiftUp",
    "SuperscriptShiftUpCramped",
    "SubscriptShiftDown",
    "SubscriptShiftDown",
    "SuperscriptBaselineDropMax",
    "SubscriptBaselineDropMin",
    "FractionDelimiterDisplayStyleSize",
    "FractionDelimiterSize",
    "AxisHeight",
];

/// `mathfontdimen=tex3`: the constants behind `\fontdimen9`–`12`
/// (big_op_spacing1–4); `\fontdimen13` (big_op_spacing5) is 0 and
/// `\fontdimen8` keeps the cap height.
pub const TEX3_PARAMS: [&str; 4] = [
    "UpperLimitGapMin",
    "LowerLimitGapMin",
    "UpperLimitBaselineRiseMin",
    "LowerLimitBaselineDropMin",
];

/// First code assigned to unencoded glyphs.
pub const PRIVATE_BASE: u32 = 0xF0000;

/// Metrics of one character, in scaled points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CharMetrics {
    /// Width (`\fontcharwd`).
    pub width: i32,
    /// Height (`\fontcharht`).
    pub height: i32,
    /// Depth (`\fontchardp`).
    pub depth: i32,
    /// Italic correction (`\fontcharic`).
    pub italic: i32,
    /// Glyph id in the font file.
    pub glyph: u16,
}

/// Height, depth and italic correction of a glyph, computed on first use
/// (interpreting every CFF charstring up front would dominate load time).
#[derive(Clone)]
struct VerticalMetrics {
    /// The outlines, while some glyph is not computed yet.
    cff: Option<Arc<Cff>>,
    /// `[height, depth, italic]` per glyph.
    cells: Vec<OnceLock<[i32; 3]>>,
    /// Advance widths in font units (for the italic correction).
    advances: Vec<u16>,
    /// Scale factor from font units to scaled points.
    factor: f64,
    /// Whether italic corrections are computed.
    italics: bool,
    /// Italic corrections from the `MATH` table (glyph id, font units).
    math_italics: Vec<(u16, i16)>,
    /// The horizontal extension (`extend=`), which italic corrections
    /// get too.
    extend: f64,
    /// Whether heights and depths keep their sign (mode=harf, observed:
    /// a degree sign above the baseline has a negative depth, an
    /// underscore below it a negative height); otherwise they are at
    /// least 0.
    signed: bool,
}

impl VerticalMetrics {
    fn metrics_of_bbox(&self, g: usize, bbox: Option<[f64; 4]>) -> [i32; 3] {
        let scale = |v: f64| round_sp(v * self.factor);
        let adv = f64::from(self.advances.get(g).copied().unwrap_or(0));
        let [_, ymin, xmax, ymax] = bbox.unwrap_or([0.0; 4]).map(round_bbox);
        let math = self
            .math_italics
            .binary_search_by_key(&(g as u16), |&(x, _)| x)
            .ok()
            .map(|i| self.math_italics[i].1);
        let italic = if let Some(m) = math {
            round_sp(f64::from(m) * self.factor * self.extend)
        } else if self.italics {
            round_sp((xmax - adv + 20.0).max(0.0) * self.factor * self.extend)
        } else {
            0
        };
        if self.signed {
            return [scale(ymax), scale(-ymin), italic];
        }
        [scale(ymax.max(0.0)), scale((-ymin).max(0.0)), italic]
    }

    /// Height, depth and italic correction of glyph `g` in scaled
    /// points, unrounded (luaotfload's values, which `metrics_of_bbox`
    /// rounds).
    fn unrounded(&self, g: usize, bbox: Option<[f64; 4]>) -> [f64; 3] {
        let adv = f64::from(self.advances.get(g).copied().unwrap_or(0));
        let [_, ymin, xmax, ymax] = bbox.unwrap_or([0.0; 4]).map(round_bbox);
        let math = self
            .math_italics
            .binary_search_by_key(&(g as u16), |&(x, _)| x)
            .ok()
            .map(|i| self.math_italics[i].1);
        let italic = if let Some(m) = math {
            f64::from(m)
        } else if self.italics {
            (xmax - adv + 20.0).max(0.0)
        } else {
            0.0
        };
        [
            ymax.max(0.0) * self.factor,
            (-ymin).max(0.0) * self.factor,
            italic * self.factor * self.extend,
        ]
    }

    fn get(&self, g: u16) -> [i32; 3] {
        let Some(cell) = self.cells.get(g as usize) else {
            return [0; 3];
        };
        *cell.get_or_init(|| {
            // An outline that cannot be interpreted counts as empty.
            let bbox = self.cff.as_ref().and_then(|c| c.cached_control_box(g));
            self.metrics_of_bbox(g as usize, bbox)
        })
    }
}

/// A loaded TeX font: what LuaTeX's font table would contain after
/// luaotfload's `define_font`.
#[derive(Clone)]
pub struct TexFont {
    /// The font name, i.e. the request as given to `\font` (`\fontname`).
    pub name: String,
    /// The PostScript name of the font.
    pub psname: String,
    /// The font file.
    pub path: PathBuf,
    /// The size in scaled points (`\fontdimen6`).
    pub size: i32,
    /// The unrounded size used for scaling (differs from `size` for
    /// `scaled` requests).
    pub size_f64: f64,
    /// The design size LuaTeX records (always 0 for luaotfload fonts).
    pub design_size: i32,
    /// Units per em of the font file.
    pub units_per_em: u16,
    /// `\fontdimen1`, `\fontdimen2`, … (index 0 is `\fontdimen1`).
    pub params: Vec<i32>,
    /// luaotfload's `MathConstants`, for `script=math` requests of fonts
    /// with a `MATH` table, in its order (see [`crate::math`]).
    pub math: Option<Vec<(&'static str, MathValue)>>,
    /// The fontloader's unrounded parameters (`fonts.hashes.parameters`),
    /// in the order of [`LOADER_PARAMS`].
    pub loader_params: [f64; LOADER_PARAMS.len()],
    /// Characters sorted by code, with their glyph ids.
    chars: Vec<(u32, u16)>,
    /// Direct lookup of `chars` for codes below [`LOW_CODES`] (`NO_GLYPH`
    /// if absent): text characters are looked up for every glyph drawn.
    low: Box<[u16]>,
    /// Widths by glyph id.
    widths: Vec<i32>,
    /// Heights, depths and italic corrections by glyph id.
    vertical: VerticalMetrics,
    /// The character code of each glyph id (`u32::MAX` if none).
    glyph_codes: Vec<u32>,
    /// Unicode text of characters whose text differs from their code
    /// (ligatures, unencoded glyphs), for the PDF `ToUnicode` map.
    tounicode: HashMap<u32, Vec<u32>>,
}

/// The names of [`TexFont::loader_params`]: font units times the scale
/// factor, unrounded (`slant` is per point, times 65536). `8` is
/// `\fontdimen8`. Observed in `fonts.hashes.parameters`: the ascender and
/// descender are the OS/2 typographic ones, and `\fontdimen8` is the cap
/// height of OS/2 version 2 and later, else the ascender.
pub const LOADER_PARAMS: [&str; 10] = [
    "slant",
    "space",
    "space_stretch",
    "space_shrink",
    "x_height",
    "quad",
    "extra_space",
    "8",
    "ascender",
    "descender",
];

/// Rounds a bounding box coordinate (font units) as luaotfload does: to
/// three decimals, then to an integer with halves rounded up. CFF
/// outlines with fractional coordinates (FontForge writes 16.16 values
/// such as 694.4999847) give integral boxes: 694.4999847 → 694.5 → 695,
/// −98.3 → −98, −16.50003 → −16. Established on all glyphs of the Linux
/// Libertine and Biolinum fonts.
pub fn round_bbox(v: f64) -> f64 {
    let r3 = (v * 1000.0).round() / 1000.0;
    (r3 + 0.5).floor()
}

/// Rounds a scaled value to an integer the way LuaTeX does when it reads
/// a Lua number into a dimension field (halves round up).
pub fn round_sp(x: f64) -> i32 {
    let r = (x + 0.5).floor();
    if r >= f64::from(i32::MAX) {
        i32::MAX
    } else if r <= f64::from(i32::MIN) {
        i32::MIN
    } else {
        r as i32
    }
}

/// The design size of `font` in scaled points as a float: from the `size`
/// feature (decipoints), else 10pt.
pub fn design_size(font: &OpenTypeFont) -> f64 {
    font.gpos
        .as_ref()
        .and_then(|g| g.features.iter().find_map(|f| f.size_params))
        .map(|p| f64::from(p[0]) * 6553.6)
        .unwrap_or(655360.0)
}

/// Resolves the size TeX passes to `define_font`: positive values are an
/// `at` size; negative values `-s` mean `scaled s` (relative to the design
/// size). Returns the unrounded size: luaotfload scales the metrics with
/// it, while TeX's quad (`\fontdimen6`) is its rounded value.
pub fn resolve_size_f64(font: &OpenTypeFont, tex_size: i32) -> f64 {
    if tex_size >= 0 {
        f64::from(tex_size)
    } else {
        design_size(font) * (f64::from(-tex_size) / 1000.0)
    }
}

/// [`resolve_size_f64`], rounded to scaled points.
pub fn resolve_size(font: &OpenTypeFont, tex_size: i32) -> i32 {
    round_sp(resolve_size_f64(font, tex_size))
}

/// Codes looked up directly (Latin, Greek, Cyrillic, punctuation, ...).
const LOW_CODES: usize = 0x3000;
const NO_GLYPH: u16 = u16::MAX;

/// The direct lookup table for codes below [`LOW_CODES`].
fn low_table(chars: &[(u32, u16)]) -> Box<[u16]> {
    let mut t = vec![NO_GLYPH; LOW_CODES];
    for &(c, g) in chars {
        if let Some(slot) = t.get_mut(c as usize) {
            *slot = g;
        }
    }
    t.into_boxed_slice()
}

impl TexFont {
    /// Builds the TeX font for `font` loaded by `request` from `path` at
    /// `tex_size` (scaled points, or `-s` for `scaled s`).
    pub fn new(
        font: &OpenTypeFont,
        request: &FontRequest,
        path: PathBuf,
        tex_size: i32,
    ) -> Result<TexFont, Error> {
        let size_f = resolve_size_f64(font, tex_size);
        let size = round_sp(size_f);
        let upem = font.units_per_em();
        let f = size_f / f64::from(upem);
        let scale = |v: f64| round_sp(v * f);
        let italic_angle = font
            .post
            .as_ref()
            .map(|p| p.italic_angle_degrees())
            .unwrap_or(0.0);
        let itlc = !matches!(request.feature("itlc"), Some(FeatureValue::Bool(false)));
        let italics = itlc && italic_angle != 0.0;

        let n = font.num_glyphs as usize;
        let mut glyph_codes = vec![u32::MAX; n];
        let mut chars: Vec<(u32, u16)> = Vec::with_capacity(n + 16);
        for &(c, g) in &font.cmap.mappings {
            if (g as usize) < n {
                chars.push((c, g));
                if glyph_codes[g as usize] == u32::MAX {
                    glyph_codes[g as usize] = c;
                }
            }
        }
        // Glyphs without a character get private codes: one after the
        // other, or in mode=harf the glyph id above 0x120000 (0x130000 in
        // a colour bitmap font, observed with Noto Color Emoji).
        let harf = request.mode == crate::request::Mode::Harf;
        let harf_base = match font.bitmap_bboxes {
            Some(_) => crate::harf::HARF_BITMAP_PRIVATE_BASE,
            None => crate::harf::HARF_PRIVATE_BASE,
        };
        let mut next = PRIVATE_BASE;
        for (g, code) in glyph_codes.iter_mut().enumerate() {
            if *code == u32::MAX {
                *code = if harf {
                    harf_base + g as u32
                } else {
                    next += 1;
                    next - 1
                };
                chars.push((*code, g as u16));
            }
        }
        chars.sort_unstable_by_key(|&(c, _)| c);
        if request.mode == crate::request::Mode::Base {
            apply_base_substitutions(font, request, &mut chars);
        }

        // Observed (luaotfload's extend=): widths, italic corrections and
        // the space and quad parameters are scaled, before rounding;
        // heights, depths and kerns are not.
        let extend = request
            .number_option("extend")
            .filter(|e| *e > 0.0)
            .unwrap_or(1.0);
        let widths: Vec<i32> = (0..n)
            .map(|g| round_sp(font.advance_exact(g as u16) * f * extend))
            .collect();
        let vertical = VerticalMetrics {
            cff: font.cff.clone(),
            cells: (0..n).map(|_| OnceLock::new()).collect(),
            advances: (0..n).map(|g| font.advance(g as u16)).collect(),
            factor: f,
            italics,
            math_italics: font
                .math
                .as_ref()
                .map(|m| m.italics.clone())
                .unwrap_or_default(),
            extend,
            signed: harf,
        };
        // Colour bitmap glyphs in mode=harf: the image's box, as HarfBuzz
        // gives it (observed with Noto Color Emoji: the height and depth
        // of a 128-pixel image 101 pixels above the baseline in a strike
        // of 109 pixels per em, in rounded font units). In node mode
        // LuaTeX cannot use such a font.
        let bitmaps = font.bitmap_bboxes.as_ref().filter(|_| harf);
        // Colour glyphs (`COLR`) in mode=harf: the box of their layers
        // together, the base glyph being empty (observed with Twemoji
        // Mozilla: U+1F600's height and depth are its layers' highest and
        // lowest points). In node mode, the base glyph's box.
        if harf && let Some(colr) = &font.color_layers {
            for g in 0..n {
                let Some(layers) = colr.layers(g as u16) else {
                    continue;
                };
                let b = layers
                    .iter()
                    .filter_map(|&(l, _)| font.glyph_bbox(l).ok().flatten())
                    .reduce(|a, b| {
                        [
                            a[0].min(b[0]),
                            a[1].min(b[1]),
                            a[2].max(b[2]),
                            a[3].max(b[3]),
                        ]
                    });
                let _ = vertical.cells[g].set(vertical.metrics_of_bbox(g, b));
            }
        }
        // Colour glyphs of `COLR` version 1 in mode=harf: the box of their
        // paint graph (see `crate::colrv1`; observed: a glyph painting a
        // half-height layer is half as high as its full-height base
        // glyph), each outline's box taken from its left side bearing, as
        // HarfBuzz takes it (observed with a font whose bearings and
        // outlines disagree). Glyphs with version 0 layers keep theirs.
        if harf && let Some(graphs) = &font.paint_graphs {
            let outline = |l: u16| {
                let b = font.glyph_bbox(l).ok().flatten()?;
                let lsb = font
                    .hmtx
                    .lsbs
                    .get(usize::from(l))
                    .map_or(b[0], |&x| f64::from(x));
                Some([lsb, b[1], lsb + b[2] - b[0], b[3]])
            };
            for g in graphs.base_glyphs() {
                let g = usize::from(g);
                if g < n
                    && vertical.cells[g].get().is_none()
                    && let Some(b) = graphs.bbox(g as u16, &outline)
                {
                    let _ = vertical.cells[g].set(vertical.metrics_of_bbox(g, Some(b)));
                }
            }
        }
        // `sbix` images in a font with outlines, in mode=harf: the image's
        // box, as for colour bitmap fonts (observed: a 96-pixel image 16
        // pixels below the baseline in a strike of 128 pixels per em is
        // 0.625 em high and 0.125 em deep). Glyphs without an image keep
        // their outline's box.
        if harf && let Some(images) = &font.image_bboxes {
            for (g, b) in images.iter().enumerate().take(n) {
                if let Some(b) = b
                    && vertical.cells[g].get().is_none()
                {
                    let b = b.map(f64::from);
                    let _ = vertical.cells[g].set(vertical.metrics_of_bbox(g, Some(b)));
                }
            }
        }
        if font.cff.is_none() {
            // TrueType boxes are stored in `glyf`: no need to wait.
            for g in 0..n {
                if vertical.cells[g].get().is_some() {
                    continue;
                }
                let b = match bitmaps {
                    Some(b) => b.get(g).copied().flatten().map(|b| b.map(f64::from)),
                    None => font.glyph_bbox(g as u16).ok().flatten(),
                };
                let v = vertical.metrics_of_bbox(g, b);
                let _ = vertical.cells[g].set(v);
            }
        }

        let space = font
            .cmap
            .glyph(0x20)
            .map(|g| font.advance_exact(g))
            .unwrap_or(f64::from(upem) / 2.0)
            * f;
        let x_height_units = x_height_units(
            font.os2.map_or(0, |o| o.x_height),
            || {
                font.cmap
                    .glyph(u32::from('x'))
                    .and_then(|g| font.glyph_bbox(g).ok().flatten())
                    .map(|b| b[3])
            },
            font.os2.map_or(0, |o| o.typo_ascender),
        );
        let slant = -(italic_angle.to_radians().tan());
        // Without a cap height (OS/2 before version 2) the fontloader
        // takes the ascender.
        let ascender = font.os2.map_or(0, |o| o.typo_ascender);
        let cap_height = match font.os2 {
            Some(o) if o.version >= 2 => o.cap_height,
            _ => ascender,
        };
        // Monospaced fonts get rigid spaces and no extra space.
        let mono = font.post.as_ref().is_some_and(|p| p.is_fixed_pitch)
            || font.os2.is_some_and(|o| o.panose_proportion == 9);
        let flex = if mono { 0.0 } else { 1.0 };
        let mut params = vec![
            round_sp(slant * 65536.0),
            round_sp(space * extend),
            round_sp(flex * space / 2.0 * extend),
            round_sp(flex * space / 3.0 * extend),
            scale(x_height_units),
            if extend == 1.0 {
                size
            } else {
                round_sp(f64::from(upem) * f * extend)
            },
            round_sp(flex * space / 3.0 * extend),
            scale(f64::from(cap_height)),
        ];
        let loader_params = [
            // + 0.0: upright fonts have a slant of 0, not -0.
            slant * 65536.0 + 0.0,
            space * extend,
            flex * space / 2.0 * extend,
            flex * space / 3.0 * extend,
            x_height_units * f,
            f64::from(upem) * f * extend,
            flex * space / 3.0 * extend,
            f64::from(cap_height) * f,
            f64::from(ascender) * f,
            -f64::from(font.os2.map_or(0, |o| o.typo_descender)) * f,
        ];
        let math = match (&font.math, request.script.as_deref()) {
            (Some(m), Some("math")) => Some(math_constants(m, f, size_f)),
            _ => None,
        };
        if let Some(m) = &math {
            let get = |n: &str| {
                m.iter()
                    .find(|(k, _)| *k == n)
                    .map_or(0, |(_, v)| v.to_sp())
            };
            let mode = request
                .features
                .iter()
                .rev()
                .find(|(k, _)| k == "mathfontdimen")
                .map(|(_, v)| v);
            match mode {
                Some(FeatureValue::Value(v)) if v == "xetex" => {
                    params.resize(65, 0);
                    for (i, n) in crate::math::CONSTANT_NAMES.iter().enumerate() {
                        params[9 + i] = get(n);
                    }
                }
                Some(FeatureValue::Value(v)) if v == "tex2" => {
                    params.resize(22, 0);
                    for (i, n) in TEX2_PARAMS.iter().enumerate() {
                        params[7 + i] = get(n);
                    }
                }
                Some(FeatureValue::Value(v)) if v == "tex3" => {
                    params.resize(13, 0);
                    for (i, n) in TEX3_PARAMS.iter().enumerate() {
                        params[8 + i] = get(n);
                    }
                }
                _ => {}
            }
        }

        let tounicode = build_tounicode(font, &glyph_codes);
        Ok(TexFont {
            name: request.raw.clone(),
            psname: font.postscript_name(),
            path,
            size,
            size_f64: size_f,
            design_size: 0,
            units_per_em: upem,
            params,
            math,
            loader_params,
            low: low_table(&chars),
            chars,
            widths,
            vertical,
            glyph_codes,
            tounicode,
        })
    }

    /// The math constant `name`, if the font has math constants.
    pub fn math_constant(&self, name: &str) -> Option<MathValue> {
        self.math
            .as_ref()?
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| *v)
    }

    /// Whether `other` maps every character to the same glyph (fonts of
    /// one file that differ only in the size or in math parameters).
    pub fn same_glyph_mapping(&self, other: &TexFont) -> bool {
        self.chars == other.chars
    }

    /// The glyph id of character `code`.
    pub fn glyph(&self, code: u32) -> Option<u16> {
        if let Some(&g) = self.low.get(code as usize) {
            return (g != NO_GLYPH).then_some(g);
        }
        self.chars
            .binary_search_by_key(&code, |&(c, _)| c)
            .ok()
            .map(|i| self.chars[i].1)
    }

    /// The metrics of glyph `g`.
    pub fn glyph_metrics(&self, g: u16) -> CharMetrics {
        let [height, depth, italic] = self.vertical.get(g);
        CharMetrics {
            width: self.widths.get(g as usize).copied().unwrap_or(0),
            height,
            depth,
            italic,
            glyph: g,
        }
    }

    /// The metrics of character `code`.
    pub fn char(&self, code: u32) -> Option<CharMetrics> {
        self.glyph(code).map(|g| self.glyph_metrics(g))
    }

    /// Whether the font has character `code`.
    pub fn has_char(&self, code: u32) -> bool {
        self.glyph(code).is_some()
    }

    /// The number of characters.
    pub fn num_chars(&self) -> usize {
        self.chars.len()
    }

    /// All characters with their metrics, sorted by code.
    pub fn chars(&self) -> impl Iterator<Item = (u32, CharMetrics)> + '_ {
        self.chars.iter().map(|&(c, g)| (c, self.glyph_metrics(g)))
    }

    /// The width, height, depth and italic correction of glyph `gid` in
    /// scaled points, unrounded, as luaotfload's font tables have them;
    /// `bbox` is the glyph's box in font units, if it has one.
    pub fn unrounded_metrics(&self, gid: u16, bbox: Option<[f64; 4]>) -> [f64; 4] {
        let g = gid as usize;
        let adv = f64::from(self.vertical.advances.get(g).copied().unwrap_or(0));
        let [h, d, i] = self.vertical.unrounded(g, bbox);
        [adv * self.vertical.factor * self.vertical.extend, h, d, i]
    }

    /// The glyph that character `code` stands for in the font, before the
    /// substitutions of base mode: the inverse of
    /// [`TexFont::code_of_glyph`].
    pub fn original_glyph(&self, code: u32) -> Option<u16> {
        let own = |g: u16| self.code_of_glyph(g) == Some(code);
        self.glyph(code).filter(|&g| own(g)).or_else(|| {
            let g = self.glyph_codes.iter().position(|&c| c == code)?;
            u16::try_from(g).ok()
        })
    }

    /// The character code of glyph `gid` (its first Unicode code point,
    /// or its private-use code).
    pub fn code_of_glyph(&self, gid: u16) -> Option<u32> {
        self.glyph_codes
            .get(gid as usize)
            .copied()
            .filter(|&c| c != u32::MAX)
    }

    /// `\fontdimen n` (from 1).
    pub fn param(&self, n: usize) -> Option<i32> {
        n.checked_sub(1).and_then(|i| self.params.get(i)).copied()
    }

    /// The Unicode text of character `code` for text extraction: the
    /// components of a ligature, the base character of an unencoded
    /// variant, or the code itself.
    pub fn tounicode(&self, code: u32) -> Vec<u32> {
        if let Some(v) = self.tounicode.get(&code) {
            return v.clone();
        }
        if code < PRIVATE_BASE {
            vec![code]
        } else {
            Vec::new()
        }
    }

    /// Scales a value in font units to scaled points.
    pub fn scale(&self, units: f64) -> i32 {
        round_sp(units * (self.size_f64 / f64::from(self.units_per_em)))
    }
}

impl std::fmt::Debug for TexFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TexFont")
            .field("name", &self.name)
            .field("psname", &self.psname)
            .field("path", &self.path)
            .field("size", &self.size)
            .field("params", &self.params)
            .field("chars", &self.chars.len())
            .finish_non_exhaustive()
    }
}

impl PartialEq for TexFont {
    /// Fonts are equal when everything visible from TeX and the PDF side
    /// is equal (lazily computed metrics are forced).
    fn eq(&self, other: &TexFont) -> bool {
        self.name == other.name
            && self.psname == other.psname
            && self.path == other.path
            && self.size == other.size
            && self.size_f64.to_bits() == other.size_f64.to_bits()
            && self.design_size == other.design_size
            && self.units_per_em == other.units_per_em
            && self.params == other.params
            && self.math == other.math
            && self.glyph_codes == other.glyph_codes
            && self.tounicode == other.tounicode
            && self.chars().eq(other.chars())
    }
}

/// Text for ligature glyphs (from the components of `GSUB` ligature
/// substitutions) and for unencoded glyphs named `base.suffix` where
/// `base` is the name of an encoded glyph.
/// One part of an extensible math character (luaotfload's
/// `vert_variants`/`horiz_variants` entries), in unrounded scaled points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MathPart {
    /// The character code of the part's glyph.
    pub code: u32,
    /// Start connector length.
    pub start: f64,
    /// End connector length.
    pub end: f64,
    /// Full advance.
    pub advance: f64,
    /// Whether the part is repeatable.
    pub extender: bool,
}

/// The math data of a character as luaotfload presents it: the next
/// larger variant (`next`), the top accent attachment and, on the
/// largest variant, the parts of the extensible version.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MathChar {
    /// The next larger variant.
    pub next: Option<u32>,
    /// The top accent attachment point (scaled points, unrounded).
    pub top_accent: Option<f64>,
    /// Vertical extensible parts, bottom first.
    pub vert: Option<Vec<MathPart>>,
    /// Horizontal extensible parts, left first.
    pub horiz: Option<Vec<MathPart>>,
    /// The math kerns of the four corners (top right, top left, bottom
    /// right, bottom left), if the glyph has any.
    pub kerns: Option<Box<[Option<MathKern>; 4]>>,
    /// The italic correction of the glyph's vertical assembly (scaled
    /// points, unrounded), if not 0. Observed: it stays with the glyph
    /// the construction belongs to, not with its last variant.
    pub vert_italic: Option<f64>,
}

/// A math kern table, scaled (unrounded): `values[i]` applies from
/// `heights[i - 1]` (included) to `heights[i]`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MathKern {
    /// The correction heights, lowest first.
    pub heights: Vec<f64>,
    /// The kerns, one more than the heights.
    pub values: Vec<f64>,
}

impl TexFont {
    /// The math data of the characters of a `script=math` font with a
    /// `MATH` table (empty otherwise). As observed in luaotfload's font
    /// tables: the size variants of a glyph other than the glyph itself
    /// are chained through `next`, the assembly is attached to the last
    /// variant (or to the character when there are none), and values are
    /// scaled but not rounded. A character whose glyph a base mode
    /// substitution replaced (`+ssty=0`) keeps the variants and assembly of
    /// its original glyph when the substitute has none (observed: `(` of
    /// LeteSansMath and `/` of STIX Two Math), while its accent and kerns
    /// are those of the substitute.
    pub fn math_chars(&self, font: &OpenTypeFont) -> HashMap<u32, MathChar> {
        let mut out: HashMap<u32, MathChar> = HashMap::new();
        let Some(m) = &font.math else {
            return out;
        };
        if self.math.is_none() {
            return out;
        }
        let f = self.size_f64 / f64::from(self.units_per_em);
        let code_of = |g: u16| -> Option<u32> {
            self.glyph_codes
                .get(g as usize)
                .copied()
                .filter(|&c| c != u32::MAX)
        };
        // The glyphs of the private codes before substitution.
        let private: HashMap<u32, u16> = self
            .glyph_codes
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c != u32::MAX && c >= PRIVATE_BASE)
            .map(|(g, &c)| (c, g as u16))
            .collect();
        let original = |code: u32| {
            font.cmap
                .glyph(code)
                .or_else(|| private.get(&code).copied())
        };
        let mut shared: Vec<(u32, u32, bool)> = Vec::new();
        for &(code, g) in &self.chars {
            // Observed: an attachment point of 0 is left out, and so is a
            // corner whose only kern is 0.
            if let Some(v) = m.top_accent(g).filter(|&v| v != 0) {
                out.entry(code).or_default().top_accent = Some(f64::from(v) * f);
            }
            let has_kern = |k: &crate::math::MathKern| {
                !k.heights.is_empty() || k.values.iter().any(|&v| v != 0)
            };
            if let Some(k) = m.kerns(g)
                && k.iter().flatten().any(has_kern)
            {
                let scaled = k.clone().map(|c| {
                    c.filter(has_kern).map(|c| MathKern {
                        heights: c.heights.iter().map(|&h| f64::from(h) * f).collect(),
                        values: c.values.iter().map(|&v| f64::from(v) * f).collect(),
                    })
                });
                out.entry(code).or_default().kerns = Some(Box::new(scaled));
            }
            for vertical in [true, false] {
                let construction = |g: u16| {
                    if vertical {
                        m.vertical(g)
                    } else {
                        m.horizontal(g)
                    }
                };
                let Some((con, g)) = construction(g).map(|c| (c, g)).or_else(|| {
                    let o = original(code).filter(|&o| o != g)?;
                    construction(o).map(|c| (c, o))
                }) else {
                    continue;
                };
                // Observed (`/` and `\u{2212}` of New Computer Modern Math):
                // the substitute's own character gets them too.
                if self.glyph(code) != Some(g)
                    && let Some(own) = self.glyph(code).and_then(code_of)
                    && own != code
                {
                    shared.push((code, own, vertical));
                }
                let mut cur = code;
                for &(vg, _) in &con.variants {
                    if vg == g {
                        continue;
                    }
                    let Some(vc) = code_of(vg) else {
                        continue;
                    };
                    // (Libertinus Math has a variant twice.)
                    if vc == cur {
                        continue;
                    }
                    // Characters can share their variants (`|` and `∣`):
                    // the assembly still goes to the last one.
                    out.entry(cur).or_default().next.get_or_insert(vc);
                    cur = vc;
                }
                if vertical && con.assembly_italic != 0 {
                    out.entry(code).or_default().vert_italic =
                        Some(f64::from(con.assembly_italic) * f);
                }
                if let Some(asm) = &con.assembly {
                    let parts: Vec<MathPart> = asm
                        .iter()
                        .filter_map(|p| {
                            Some(MathPart {
                                code: code_of(p.glyph)?,
                                start: f64::from(p.start) * f,
                                end: f64::from(p.end) * f,
                                advance: f64::from(p.full) * f,
                                extender: p.extender,
                            })
                        })
                        .collect();
                    let e = out.entry(cur).or_default();
                    let slot = if vertical { &mut e.vert } else { &mut e.horiz };
                    if slot.is_none() {
                        *slot = Some(parts);
                    }
                }
            }
        }
        for (code, own, vertical) in shared {
            let Some(from) = out.get(&code).cloned() else {
                continue;
            };
            let to = out.entry(own).or_default();
            to.next = to.next.or(from.next);
            if vertical {
                to.vert = to.vert.take().or(from.vert);
                to.vert_italic = to.vert_italic.or(from.vert_italic);
            } else {
                to.horiz = to.horiz.take().or(from.horiz);
            }
        }
        out
    }
}

/// Base mode: single and alternate substitutions of the enabled features
/// change the glyph of a character (e.g. `+ssty=0` gives the script
/// forms of a math font).
fn apply_base_substitutions(font: &OpenTypeFont, request: &FontRequest, chars: &mut [(u32, u16)]) {
    // `tlig`'s single substitutions come first (see `Shaper`).
    if crate::shape::feature_on(request, "tlig").is_some() {
        let glyph = |chars: &[(u32, u16)], c: u32| {
            chars
                .binary_search_by_key(&c, |&(k, _)| k)
                .ok()
                .map(|i| chars[i].1)
        };
        for &(from, to) in crate::shape::TLIG_SINGLES {
            if let (Ok(i), Some(g)) = (
                chars.binary_search_by_key(&from, |&(k, _)| k),
                glyph(chars, to),
            ) {
                chars[i].1 = g;
            }
        }
    }
    let Some(gsub) = &font.gsub else {
        return;
    };
    let lookups = crate::shape::select(gsub, font, request);
    for (li, alt) in lookups {
        let Some(lookup) = gsub.lookups.get(li as usize) else {
            continue;
        };
        for (_, g) in chars.iter_mut() {
            for st in &lookup.subtables {
                let new = match st {
                    GsubSubtable::SingleDelta { coverage, delta } => coverage
                        .get(*g)
                        .map(|_| (i32::from(*g) + i32::from(*delta)).rem_euclid(65536) as u16),
                    GsubSubtable::SingleList {
                        coverage,
                        substitutes,
                    } => coverage
                        .get(*g)
                        .and_then(|k| substitutes.get(k as usize).copied()),
                    GsubSubtable::Alternate {
                        coverage,
                        alternates,
                    } => coverage
                        .get(*g)
                        .and_then(|k| alternates.get(k as usize))
                        .and_then(|set| set.get(alt as usize).copied()),
                    _ => None,
                };
                if let Some(n) = new {
                    *g = n;
                    break;
                }
            }
        }
    }
}

fn build_tounicode(font: &OpenTypeFont, glyph_codes: &[u32]) -> HashMap<u32, Vec<u32>> {
    let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
    let code = |g: u16| glyph_codes.get(g as usize).copied().unwrap_or(u32::MAX);
    if let Some(gsub) = &font.gsub {
        // Ligatures of the standard ligature features only.
        let mut lookups: Vec<u16> = Vec::new();
        for f in &gsub.features {
            if [Tag(*b"liga"), Tag(*b"dlig"), Tag(*b"rlig"), Tag(*b"clig")].contains(&f.tag) {
                lookups.extend(&f.lookups);
            }
        }
        lookups.sort_unstable();
        lookups.dedup();
        for li in lookups {
            let Some(l) = gsub.lookups.get(li as usize) else {
                continue;
            };
            for st in &l.subtables {
                if let GsubSubtable::Ligature { coverage, sets } = st {
                    for (first, set) in coverage.glyphs().into_iter().zip(sets) {
                        for lig in set {
                            // A ligature with a character of its own (the
                            // dashes and quotes of TeX's ligatures) is that
                            // character, as for LuaTeX; those of the
                            // presentation forms (ﬁ, ﬃ), of the private use
                            // area (Linux Libertine's Th at U+E049) and
                            // unencoded ones are their letters.
                            let lc = code(lig.glyph);
                            let own = lc < PRIVATE_BASE
                                && !(0xFB00..=0xFB4F).contains(&lc)
                                && !(0xE000..=0xF8FF).contains(&lc);
                            if lc == u32::MAX || own || out.contains_key(&lc) {
                                continue;
                            }
                            let mut text = Vec::new();
                            for g in std::iter::once(first).chain(lig.components.iter().copied()) {
                                let c = code(g);
                                match out.get(&c) {
                                    Some(t) => text.extend(t),
                                    None if c < PRIVATE_BASE => text.push(c),
                                    None => {}
                                }
                            }
                            out.insert(lc, text);
                        }
                    }
                }
            }
        }
    }
    // Unencoded variants, and variants encoded in the private use area
    // (Erewhon's small capitals at U+F761 and on, after Adobe's expert
    // fonts): map `name.suffix` to the code of `name`, as LuaTeX does
    // (observed: small capitals extract as capitals).
    let pua = |c: u32| (0xE000..=0xF8FF).contains(&c);
    let mut wanted: Vec<(&str, u32)> = Vec::new();
    for (g, &c) in glyph_codes.iter().enumerate() {
        if (c >= PRIVATE_BASE || pua(c))
            && !out.contains_key(&c)
            && let Some(n) = font.glyph_name(g as u16)
            && let Some((base, _)) = n.split_once('.')
        {
            wanted.push((base, c));
        }
    }
    if !wanted.is_empty() {
        let bases: std::collections::HashSet<&str> = wanted.iter().map(|&(b, _)| b).collect();
        let mut found: HashMap<&str, u32> = HashMap::new();
        for (g, &c) in glyph_codes.iter().enumerate() {
            if c < PRIVATE_BASE
                && !pua(c)
                && let Some(n) = font.glyph_name(g as u16)
                && bases.contains(n)
            {
                found.entry(n).or_insert(c);
            }
        }
        for (base, c) in wanted {
            if let Some(&bc) = found.get(base) {
                out.insert(c, vec![bc]);
            }
        }
    }
    // Other such characters: what their glyph names say (`f_f_i`,
    // `uni219F_slash`, `uni2032.st`), as for LuaTeX (observed).
    let mut wanted: Vec<(&str, u32)> = Vec::new();
    for (g, &c) in glyph_codes.iter().enumerate() {
        if ((PRIVATE_BASE..u32::MAX).contains(&c) || pua(c))
            && !out.contains_key(&c)
            && let Some(n) = font.glyph_name(g as u16)
            && let Some(base) = n.split('.').next().filter(|b| !b.is_empty())
        {
            wanted.push((base, c));
        }
    }
    let parts: std::collections::HashSet<&str> =
        wanted.iter().flat_map(|(b, _)| b.split('_')).collect();
    let mut found: HashMap<&str, u32> = HashMap::new();
    if !parts.is_empty() {
        for (g, &c) in glyph_codes.iter().enumerate() {
            if c < PRIVATE_BASE
                && !pua(c)
                && let Some(n) = font.glyph_name(g as u16)
                && parts.contains(n)
            {
                found.entry(n).or_insert(c);
            }
        }
    }
    for (base, c) in wanted {
        let mut text = Vec::new();
        for part in base.split('_') {
            if let Some(&u) = found.get(part) {
                text.push(u);
            } else if let Some(us) = uni_name(part) {
                text.extend(us);
            } else {
                // Observed: `uni0415_acutecomb`, whose second name no
                // glyph has, is U+0415.
                break;
            }
        }
        if !matches!(text.as_slice(), [] | [0x20])
            && !text.iter().any(|&u| pua(u) || u >= PRIVATE_BASE)
        {
            out.insert(c, text);
        }
    }
    // Observed: these are their letters in every font.
    for (c, text) in COMPATIBILITY_LIGATURES {
        if glyph_codes.contains(&c) {
            out.insert(c, text.chars().map(u32::from).collect());
        }
    }
    out
}

/// Ligatures of the compatibility blocks that extract as their letters.
const COMPATIBILITY_LIGATURES: [(u32, &str); 7] = [
    (0x132, "IJ"),
    (0x133, "ij"),
    (0xFB00, "ff"),
    (0xFB01, "fi"),
    (0xFB02, "fl"),
    (0xFB03, "ffi"),
    (0xFB04, "ffl"),
];

/// The characters of a glyph name `uniXXXX…` (groups of four digits; the
/// digits left over do not count) or `uXXXXX` (Adobe Glyph List
/// specification).
fn uni_name(name: &str) -> Option<Vec<u32>> {
    let hex = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
            .then(|| u32::from_str_radix(s, 16).ok())
            .flatten()
            .filter(|&u| char::from_u32(u).is_some())
    };
    if let Some(digits) = name.strip_prefix("uni") {
        let groups = digits.as_bytes().chunks_exact(4);
        let text: Option<Vec<u32>> = groups
            .map(|g| std::str::from_utf8(g).ok().and_then(hex))
            .collect();
        return text.filter(|t| !t.is_empty());
    }
    let digits = name.strip_prefix('u')?;
    (4..=6)
        .contains(&digits.len())
        .then(|| hex(digits).map(|u| vec![u]))
        .flatten()
}

// ---------------------------------------------------------------------
// Serialization

const MAGIC: &[u8; 8] = b"RTXFONT8";

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

struct Cursor<'a>(&'a [u8]);

impl Cursor<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], Error> {
        if self.0.len() < n {
            return Err(Error::Truncated);
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32, Error> {
        Ok(self.u32()? as i32)
    }
    fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn str(&mut self) -> Result<String, Error> {
        let n = self.u32()? as usize;
        let b = self.take(n)?;
        String::from_utf8(b.to_vec()).map_err(|_| Error::Malformed("invalid UTF-8 in cache"))
    }
}

impl TexFont {
    /// Serializes the font to a compact little-endian binary form, for a
    /// font cache.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.chars.len() * 22);
        out.extend_from_slice(MAGIC);
        put_str(&mut out, &self.name);
        put_str(&mut out, &self.psname);
        put_str(&mut out, &self.path.to_string_lossy());
        for v in [self.size, self.design_size, i32::from(self.units_per_em)] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.size_f64.to_bits().to_le_bytes());
        out.extend_from_slice(&(self.params.len() as u32).to_le_bytes());
        for p in &self.params {
            out.extend_from_slice(&p.to_le_bytes());
        }
        for p in &self.loader_params {
            out.extend_from_slice(&p.to_bits().to_le_bytes());
        }
        match &self.math {
            None => out.extend_from_slice(&u32::MAX.to_le_bytes()),
            Some(m) => {
                out.extend_from_slice(&(m.len() as u32).to_le_bytes());
                for (k, v) in m {
                    put_str(&mut out, k);
                    let (tag, bits) = match v {
                        MathValue::Percent(p) => (0u32, *p as u64),
                        MathValue::Scaled(x) => (1u32, x.to_bits()),
                    };
                    out.extend_from_slice(&tag.to_le_bytes());
                    out.extend_from_slice(&bits.to_le_bytes());
                }
            }
        }
        out.extend_from_slice(&(self.chars.len() as u32).to_le_bytes());
        for &(c, g) in &self.chars {
            out.extend_from_slice(&c.to_le_bytes());
            out.extend_from_slice(&g.to_le_bytes());
        }
        out.extend_from_slice(&(self.widths.len() as u32).to_le_bytes());
        for g in 0..self.widths.len() {
            let m = self.glyph_metrics(g as u16);
            for v in [m.width, m.height, m.depth, m.italic] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out.extend_from_slice(&(self.glyph_codes.len() as u32).to_le_bytes());
        for c in &self.glyph_codes {
            out.extend_from_slice(&c.to_le_bytes());
        }
        let mut tu: Vec<_> = self.tounicode.iter().collect();
        tu.sort();
        out.extend_from_slice(&(tu.len() as u32).to_le_bytes());
        for (c, v) in tu {
            out.extend_from_slice(&c.to_le_bytes());
            out.extend_from_slice(&(v.len() as u32).to_le_bytes());
            for u in v {
                out.extend_from_slice(&u.to_le_bytes());
            }
        }
        out
    }

    /// Reads a font written by [`TexFont::to_bytes`].
    pub fn from_bytes(data: &[u8]) -> Result<TexFont, Error> {
        let mut r = Cursor(data);
        if r.take(8)? != MAGIC {
            return Err(Error::Malformed("not a retex font cache"));
        }
        let name = r.str()?;
        let psname = r.str()?;
        let path = PathBuf::from(r.str()?);
        let size = r.i32()?;
        let design_size = r.i32()?;
        let units_per_em = u16::try_from(r.i32()?).map_err(|_| Error::Malformed("bad upem"))?;
        let lo = u64::from(r.u32()?);
        let hi = u64::from(r.u32()?);
        let size_f64 = f64::from_bits(lo | (hi << 32));
        let n = r.u32()? as usize;
        let mut params = Vec::with_capacity(n.min(256));
        for _ in 0..n {
            params.push(r.i32()?);
        }
        let mut loader_params = [0.0; LOADER_PARAMS.len()];
        for p in &mut loader_params {
            let lo = u64::from(r.u32()?);
            let hi = u64::from(r.u32()?);
            *p = f64::from_bits(lo | (hi << 32));
        }
        let n = r.u32()?;
        let math = if n == u32::MAX {
            None
        } else {
            let mut m = Vec::new();
            for _ in 0..n {
                let k = r.str()?;
                let name = math_name(&k).ok_or(Error::Malformed("bad math constant in cache"))?;
                let tag = r.u32()?;
                let lo = u64::from(r.u32()?);
                let hi = u64::from(r.u32()?);
                let bits = lo | (hi << 32);
                m.push((
                    name,
                    if tag == 0 {
                        MathValue::Percent(bits as i32)
                    } else {
                        MathValue::Scaled(f64::from_bits(bits))
                    },
                ));
            }
            Some(m)
        };
        let n = r.u32()? as usize;
        let mut chars = Vec::with_capacity(n.min(data.len() / 6));
        for _ in 0..n {
            chars.push((r.u32()?, r.u16()?));
        }
        let n = r.u32()? as usize;
        let mut widths = Vec::with_capacity(n.min(data.len() / 16));
        let mut cells = Vec::with_capacity(n.min(data.len() / 16));
        for _ in 0..n {
            widths.push(r.i32()?);
            let v = [r.i32()?, r.i32()?, r.i32()?];
            cells.push(OnceLock::from(v));
        }
        if chars.iter().any(|&(_, g)| g as usize >= n) {
            return Err(Error::Malformed("glyph id out of range in cache"));
        }
        let vertical = VerticalMetrics {
            cff: None,
            cells,
            advances: Vec::new(),
            factor: 0.0,
            italics: false,
            math_italics: Vec::new(),
            extend: 1.0,
            signed: false,
        };
        let n = r.u32()? as usize;
        let mut glyph_codes = Vec::with_capacity(n.min(data.len() / 4));
        for _ in 0..n {
            glyph_codes.push(r.u32()?);
        }
        let n = r.u32()? as usize;
        let mut tounicode = HashMap::new();
        for _ in 0..n {
            let c = r.u32()?;
            let m = r.u32()? as usize;
            let mut v = Vec::with_capacity(m.min(64));
            for _ in 0..m {
                v.push(r.u32()?);
            }
            tounicode.insert(c, v);
        }
        Ok(TexFont {
            name,
            psname,
            path,
            size,
            size_f64,
            design_size,
            units_per_em,
            params,
            math,
            loader_params,
            low: low_table(&chars),
            chars,
            widths,
            vertical,
            glyph_codes,
            tounicode,
        })
    }
}

/// The names luaotfload adds to the `MATH` table constants.
const EXTRA_MATH_NAMES: [&str; 4] = [
    "MinConnectorOverlap",
    "SpaceBeforeScript",
    "FractionDelimiterSize",
    "FractionDelimiterDisplayStyleSize",
];

/// The static name equal to `k`, for math constants read from a cache.
fn math_name(k: &str) -> Option<&'static str> {
    crate::math::CONSTANT_NAMES
        .iter()
        .chain(&EXTRA_MATH_NAMES)
        .find(|&&n| n == k)
        .copied()
}

/// luaotfload's `MathConstants` for `m` scaled by `f` (scaled points per
/// font unit) at size `size` (scaled points).
fn math_constants(m: &crate::math::MathTable, f: f64, size: f64) -> Vec<(&'static str, MathValue)> {
    let mut out: Vec<(&'static str, MathValue)> = crate::math::CONSTANT_NAMES
        .iter()
        .enumerate()
        .map(|(i, &n)| {
            let v = m.constants[i];
            let v = if crate::math::is_percent(i) {
                MathValue::Percent(i32::from(v))
            } else {
                MathValue::Scaled(f64::from(v) * f)
            };
            (n, v)
        })
        .collect();
    let after = out
        .iter()
        .find(|(k, _)| *k == "SpaceAfterScript")
        .map_or(MathValue::Scaled(0.0), |(_, v)| *v);
    out.push((
        "MinConnectorOverlap",
        MathValue::Scaled(f64::from(m.min_connector_overlap) * f),
    ));
    out.push(("SpaceBeforeScript", after));
    out.push(("FractionDelimiterSize", MathValue::Scaled(1.01 * size)));
    out.push((
        "FractionDelimiterDisplayStyleSize",
        MathValue::Scaled(2.4 * size),
    ));
    out
}

/// The x-height (`\fontdimen5`) in font units: the OS/2 x-height, else
/// the top of the `x`, else (a font of symbols, without an `x`) half the
/// typographic ascender, as in LuaTeX. fontspec's `Scale=MatchLowercase`
/// divides by it.
fn x_height_units(os2: i16, x_top: impl FnOnce() -> Option<f64>, typo_ascender: i16) -> f64 {
    if os2 > 0 {
        return f64::from(os2);
    }
    x_top().unwrap_or(f64::from(typo_ascender) / 2.0)
}

#[cfg(test)]
mod x_height_tests {
    #[test]
    fn x_height_falls_back_to_half_the_ascender() {
        // Values from LuaTeX, with fonts whose OS/2 tables were changed.
        assert_eq!(super::x_height_units(940, || Some(1000.0), 1420), 940.0);
        assert_eq!(super::x_height_units(0, || Some(940.0), 1500), 940.0);
        assert_eq!(super::x_height_units(0, || None, 960), 480.0);
        assert_eq!(super::x_height_units(0, || None, 701), 350.5);
    }
}
