//! HarfBuzz shaping, through HarfRust, for `mode=harf` fonts.
//!
//! luaotfload's `mode=harf` shapes with HarfBuzz (luahbtex). retex uses it
//! for the runs its own shaper does not handle as HarfBuzz does: text in
//! complex scripts (Arabic, Hebrew, the Indic scripts, …) and right-to-left
//! text. The result is converted to node-list items as luaotfload does
//! (observed with lualatex on Noto Sans Arabic and Devanagari):
//!
//! * The glyphs are in logical order (HarfBuzz gives right-to-left text
//!   in visual order).
//! * A glyph's character code is its character in the font's `cmap`, or
//!   `0x120000` plus its glyph id (see [`HARF_PRIVATE_BASE`]).
//! * Where HarfBuzz's advance differs from the glyph's own, a font kern of
//!   the difference follows the glyph (in right-to-left text it comes
//!   before it, in logical order).
//! * Offsets are HarfBuzz's, scaled; in right-to-left text the horizontal
//!   one is negated, as LuaTeX applies it towards the left there.

use std::path::Path;

use harfrust::{Buffer, Direction, Feature, Font, Language, Script, ShapeOptions, ShaperFont, Tag};

use crate::request::{FeatureValue, FontRequest};
use crate::shape::{ShapedGlyph, ShapedItem};
use crate::texfont::TexFont;

/// The character codes of glyphs without a `cmap` entry in `mode=harf`:
/// this plus the glyph id (observed: `0x1203EE` for glyph 1006).
pub const HARF_PRIVATE_BASE: u32 = 0x120000;

/// [`HARF_PRIVATE_BASE`] in fonts of colour bitmaps (see [`crate::cbdt`]):
/// observed, `0x130959` for glyph 2393 of Noto Color Emoji.
pub const HARF_BITMAP_PRIVATE_BASE: u32 = 0x130000;

/// A font file ready for HarfBuzz shaping with a request's settings.
pub struct HarfFace {
    font: Font,
    features: Vec<Feature>,
    script: Option<Script>,
    language: Option<Language>,
    /// In a colour bitmap font (see [`crate::cbdt`]), which glyphs have an
    /// image.
    images: Option<Vec<bool>>,
}

impl std::fmt::Debug for HarfFace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HarfFace").finish_non_exhaustive()
    }
}

/// The ISO 15924 script of an OpenType script tag (`arab`, `dev2`).
fn script_of(tag: &str) -> Option<Script> {
    let iso = match tag {
        "dflt" | "DFLT" => return None,
        "dev2" => "Deva",
        "bng2" => "Beng",
        "gur2" => "Guru",
        "gjr2" => "Gujr",
        "ory2" => "Orya",
        "tml2" => "Taml",
        "tel2" => "Telu",
        "knd2" => "Knda",
        "mlm2" => "Mlym",
        "mym2" => "Mymr",
        "kana" => "Kana",
        "hani" => "Hani",
        _ => tag,
    };
    let mut t = [b' '; 4];
    for (i, b) in iso.bytes().take(4).enumerate() {
        t[i] = if i == 0 {
            b.to_ascii_uppercase()
        } else {
            b.to_ascii_lowercase()
        };
    }
    Script::from_iso15924_tag(Tag::new(&t))
}

/// Characters of the joining scripts (Arabic, Syriac, Thaana, N'Ko and
/// Arabic presentation forms), which retex shapes with HarfBuzz in node
/// mode too: luaotfload joins their letters there as HarfBuzz does
/// (observed with Noto Sans Arabic, marks included). Hebrew is not among
/// them: in node mode its marks keep their order.
pub fn joining_script(text: &[u32]) -> bool {
    text.iter()
        .any(|&c| matches!(c, 0x0600..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF))
}

/// Characters of scripts that need HarfBuzz's shaping (or its
/// right-to-left handling): from Hebrew (U+0590) on, except general
/// punctuation, symbols, Latin, Greek and Cyrillic extensions and
/// compatibility ligatures.
pub fn needs_harfbuzz(text: &[u32]) -> bool {
    text.iter().any(|&c| {
        matches!(c, 0x0590..=0x1CFF | 0xA800..=0xABFF | 0xD7B0..=0xD7FF | 0xFB1D..=0xFDFF
            | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x11000..=0x11FFF)
    })
}

impl HarfFace {
    /// Reads font number `index` of `path` for `request`.
    pub fn new(path: &Path, index: u32, request: &FontRequest) -> Option<HarfFace> {
        let data = std::fs::read(path).ok()?;
        let font = Font::new(data, index)?;
        let mut features = Vec::new();
        for (k, v) in &request.features {
            if k.len() != 4 || !k.bytes().all(|b| b.is_ascii_alphanumeric()) || k == "tlig" {
                continue;
            }
            let value = match v {
                FeatureValue::Bool(b) => u32::from(*b),
                FeatureValue::Value(s) => match s.parse() {
                    Ok(n) => n,
                    Err(_) => continue,
                },
            };
            let mut t = [b' '; 4];
            t.copy_from_slice(k.as_bytes());
            features.push(Feature::new(Tag::new(&t), value, ..));
        }
        let script = request.script.as_deref().and_then(script_of);
        // The OpenType language system as given (HarfBuzz's private-use
        // BCP 47 form).
        let language = request
            .language
            .as_deref()
            .filter(|l| !l.eq_ignore_ascii_case("dflt"))
            .and_then(|l| Language::new(format!("x-hbot{}", l.to_ascii_uppercase())));
        Some(HarfFace {
            font,
            features,
            script,
            language,
            images: None,
        })
    }

    /// This face for a colour bitmap font whose glyphs have the image
    /// boxes `bboxes` (`None` for glyphs without an image).
    pub fn with_images(mut self, bboxes: Option<&Vec<Option<[i16; 4]>>>) -> HarfFace {
        self.images = bboxes.map(|b| b.iter().map(Option::is_some).collect());
        self
    }

    /// Shapes `text` (`rtl`: right to left) into items in logical order.
    pub fn shape(&self, tex: &TexFont, text: &[u32], rtl: bool) -> Vec<ShapedItem> {
        let shaper = ShaperFont::new(&self.font);
        let mut buf = Buffer::new();
        for (i, &c) in text.iter().enumerate() {
            buf.push(c, i as u32);
        }
        match self.script {
            Some(s) => buf.set_script(Some(s)),
            None => buf.guess_segment_properties(),
        }
        buf.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        if let Some(l) = &self.language {
            buf.set_language(Some(l.clone()));
        }
        let options = ShapeOptions::new().features(&self.features);
        if harfrust::shape(&shaper, &mut buf, options).is_err() {
            return Vec::new();
        }
        let infos = buf.glyph_infos();
        let positions = buf.glyph_positions();
        let mut order: Vec<usize> = (0..infos.len()).collect();
        if rtl {
            order.reverse();
        }
        // The text of each cluster, for the first glyph of a ligature.
        let mut starts: Vec<usize> = infos.iter().map(|i| i.cluster as usize).collect();
        starts.sort_unstable();
        starts.dedup();
        let cluster_end = |c: usize| {
            starts
                .iter()
                .find(|&&s| s > c)
                .copied()
                .unwrap_or(text.len())
        };
        let mut out = Vec::with_capacity(infos.len() * 2);
        let mut seen = std::collections::HashSet::new();
        for i in order {
            let info = &infos[i];
            let pos = &positions[i];
            let gid = u16::try_from(info.glyph_id).unwrap_or(0);
            let cluster = info.cluster as usize;
            // Observed with Noto Color Emoji: a glyph without an image (a
            // zero width joiner's, or .notdef for a character missing from
            // the font) becomes its character, which retex then puts in
            // the null font, without width.
            if let Some(im) = &self.images
                && !im.get(usize::from(gid)).copied().unwrap_or(false)
            {
                // The k-th glyph of a cluster stands for its k-th
                // character (HarfBuzz puts a joiner in the cluster of the
                // character before it).
                let k = infos
                    .iter()
                    .take(i)
                    .filter(|g| g.cluster as usize == cluster)
                    .count();
                let at = (cluster + k).min(cluster_end(cluster).max(cluster + 1) - 1);
                out.push(ShapedItem::Glyph(ShapedGlyph {
                    code: text.get(at).copied().unwrap_or(0),
                    glyph: None,
                    components: Vec::new(),
                    x_offset: 0,
                    y_offset: 0,
                    cluster,
                    injection: None,
                }));
                continue;
            }
            let nominal = shaper.glyph_h_advance(harfrust::GlyphId::new(info.glyph_id));
            let kern = tex.scale(f64::from(pos.x_advance - nominal));
            let end = cluster_end(cluster).min(text.len());
            let components = if seen.insert(cluster) && end > cluster + 1 {
                text[cluster..end].to_vec()
            } else {
                Vec::new()
            };
            let x = tex.scale(f64::from(pos.x_offset));
            let glyph = ShapedItem::Glyph(ShapedGlyph {
                code: tex
                    .code_of_glyph(gid)
                    .unwrap_or(HARF_PRIVATE_BASE + u32::from(gid)),
                glyph: Some(gid),
                components,
                x_offset: if rtl { -x } else { x },
                y_offset: tex.scale(f64::from(pos.y_offset)),
                cluster,
                injection: None,
            });
            if rtl && kern != 0 {
                out.push(ShapedItem::Kern(kern));
            }
            out.push(glyph);
            if !rtl && kern != 0 {
                out.push(ShapedItem::Kern(kern));
            }
        }
        out
    }
}
