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
//! * Clusters are HarfBuzz's "monotone characters" ones (cluster level 1):
//!   marks keep clusters of their own, so that `उन्हें` has the clusters
//!   `उ`, `न्`, `ह` and `ें` (observed in what box displays show for each
//!   glyph and in the `ActualText` spans of the PDF file), while glyphs
//!   reordered or decomposed by the shaper share one (`द्धि`).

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
    /// Whether the request is for `mode=node`.
    node_mode: bool,
    /// Whether the synthetic feature `tlig` is on.
    tlig: bool,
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

/// Thai and Lao: the glyphs of a sara am (U+0E33, U+0EB3), which the
/// shaper decomposes into a nikhahit and a sara aa, share the cluster of
/// the consonant before it and of the marks between (as HarfBuzz gives
/// them, observed in luaotfload's `ActualText` spans: `กำ` is one cluster;
/// HarfRust leaves the consonant out).
fn sara_am_clusters(text: &[u32], mut clusters: Vec<usize>) -> Vec<usize> {
    let mark = |c: u32| {
        matches!(c, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x0EB1 | 0x0EB4..=0x0EBC
            | 0x0EC8..=0x0ECD)
    };
    for (i, &c) in text.iter().enumerate() {
        if c != 0x0E33 && c != 0x0EB3 {
            continue;
        }
        let mut j = i;
        while j > 0 && mark(text[j - 1]) {
            j -= 1;
        }
        let Some(base) = j.checked_sub(1) else {
            continue;
        };
        for k in clusters.iter_mut().filter(|k| (base..=i).contains(*k)) {
            *k = base;
        }
    }
    clusters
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
        matches!(c, 0x0590..=0x1CFF | 0x302E..=0x302F | 0xA800..=0xABFF | 0xD7B0..=0xD7FF | 0xFB1D..=0xFDFF
            | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x11000..=0x11FFF)
    })
}

/// Whether the request names a script that is none of those of
/// [`needs_harfbuzz`]'s exceptions: HarfBuzz then shapes all the text by
/// the rules of that script (observed: with `script=arab`, Amiri's `fi` is
/// no ligature in mode=harf).
pub fn complex_script(request: &FontRequest) -> bool {
    request
        .script
        .as_deref()
        .is_some_and(|s| !matches!(s, "latn" | "grek" | "cyrl" | "dflt" | "DFLT" | "math"))
}

impl HarfFace {
    /// Reads font number `index` of the font file `data` for `request`,
    /// at the location `variations` (axis tags and user values) of a
    /// variable font.
    pub fn new(
        data: &[u8],
        index: u32,
        request: &FontRequest,
        variations: &[(String, f64)],
    ) -> Option<HarfFace> {
        let mut font = Font::new(data.to_vec(), index)?;
        if !variations.is_empty() {
            font = font
                .instance_builder()
                .variations(variations.iter().map(|(t, v)| {
                    let mut b = [b' '; 4];
                    for (i, c) in t.bytes().take(4).enumerate() {
                        b[i] = c;
                    }
                    harfrust::font::Variation::new(Tag::new(&b), *v as f32)
                }))
                .build();
        }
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
        // Observed: contextual alternates are off in Hangul unless asked
        // for (Noto Serif CJK would widen the spaces).
        let calt = Tag::new(b"calt");
        if request.script.as_deref() == Some("hang") && features.iter().all(|f| f.tag != calt) {
            features.push(Feature::new(calt, 0, ..));
        }
        // The OpenType language system as given, and the first Indic
        // shaping tags (`deva`, not `dev2`) as given, so that HarfBuzz
        // shapes such text the way of those tags (observed with
        // `script=deva`: a consonant and its vowel sign are one cluster,
        // with `dev2` they are two), in HarfBuzz's private-use BCP 47 form.
        let old_indic = request.script.as_deref().filter(|s| {
            matches!(
                *s,
                "deva" | "beng" | "guru" | "gujr" | "orya" | "taml" | "telu" | "knda" | "mlym"
            )
        });
        let subtags: Vec<String> = old_indic
            .map(|s| format!("hbsc{s}"))
            .into_iter()
            .chain(
                request
                    .language
                    .as_deref()
                    .filter(|l| !l.eq_ignore_ascii_case("dflt"))
                    .map(|l| format!("hbot{}", l.to_ascii_uppercase())),
            )
            .collect();
        let language = if subtags.is_empty() {
            None
        } else {
            Language::new(format!("x-{}", subtags.join("-")))
        };
        Some(HarfFace {
            font,
            features,
            script,
            language,
            images: None,
            node_mode: request.mode == crate::request::Mode::Node,
            tlig: crate::shape::feature_on(request, "tlig").is_some(),
        })
    }

    /// This face for a colour bitmap font whose glyphs have the image
    /// boxes `bboxes` (`None` for glyphs without an image).
    pub fn with_images(mut self, bboxes: Option<&Vec<Option<[i16; 4]>>>) -> HarfFace {
        self.images = bboxes.map(|b| b.iter().map(Option::is_some).collect());
        self
    }

    /// Whether the script of `text` (the font request's, else that of the
    /// first letter) is one of the joining scripts.
    fn is_joining(&self, text: &[u32]) -> bool {
        match self.script {
            Some(_) => self.has_script(&["Arab", "Syrc", "Thaa", "Nkoo"]),
            None => text
                .iter()
                .filter_map(|&c| char::from_u32(c))
                .find(|c| c.is_alphabetic())
                .is_none_or(|c| joining_script(&[c as u32])),
        }
    }

    /// Whether the script of the font request is one of `tags`.
    fn has_script(&self, tags: &[&str]) -> bool {
        self.script
            .is_some_and(|s| tags.iter().any(|t| t.parse() == Ok(s)))
    }

    /// Sets the script of `buf`: the font request's. Observed: in
    /// mode=harf, a request without a script gets HarfBuzz's default shaper,
    /// whatever the text.
    fn set_script(&self, buf: &mut Buffer) {
        match self.script {
            None if self.node_mode => buf.guess_segment_properties(),
            s => buf.set_script(s.or(Script::from_iso15924_tag(Tag::new(b"Zyyy")))),
        }
    }

    /// The width of the space between `before` and `after`, where a feature
    /// can replace its glyph (observed in Noto Serif CJK next to old Hangul:
    /// 0.31 em for 0.25 em).
    pub fn space_width(&self, tex: &TexFont, before: &[u32], after: &[u32]) -> Option<i32> {
        let shaper = ShaperFont::new(&self.font);
        let mut buf = Buffer::new();
        for (i, &c) in before.iter().chain(&[0x20]).chain(after).enumerate() {
            buf.push(c, i as u32);
        }
        self.set_script(&mut buf);
        buf.set_direction(Direction::LeftToRight);
        if let Some(l) = &self.language {
            buf.set_language(Some(l.clone()));
        }
        buf.set_cluster_level(harfrust::ClusterLevel::MonotoneCharacters);
        let options = ShapeOptions::new().features(&self.features);
        if harfrust::shape(&shaper, &mut buf, options).is_err() {
            return None;
        }
        let glyph = buf
            .glyph_infos()
            .iter()
            .find(|i| i.cluster as usize == before.len())
            .map(|i| i.glyph_id)?;
        let width = shaper.glyph_h_advance(harfrust::GlyphId::new(glyph));
        Some(tex.scale(f64::from(width)))
    }

    /// Shapes `text` (`rtl`: right to left) into items in logical order.
    pub fn shape(&self, tex: &TexFont, text: &[u32], rtl: bool) -> Vec<ShapedItem> {
        // Observed: mode=node joins letters in the order of the text, also
        // in a left-to-right paragraph.
        let ltr_offsets = !rtl;
        let rtl = rtl || (self.node_mode && self.is_joining(text));
        let shaper = ShaperFont::new(&self.font);
        let mut buf = Buffer::new();
        if self.tlig {
            for (c, i) in crate::shape::tlig_text(text, |c| tex.char(c).is_some()) {
                buf.push(c, i as u32);
            }
        } else {
            for (i, &c) in text.iter().enumerate() {
                buf.push(c, i as u32);
            }
        }
        self.set_script(&mut buf);
        buf.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        if let Some(l) = &self.language {
            buf.set_language(Some(l.clone()));
        }
        buf.set_cluster_level(harfrust::ClusterLevel::MonotoneCharacters);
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
        let mut clusters: Vec<usize> = infos.iter().map(|i| i.cluster as usize).collect();
        if self.has_script(&["Thai", "Laoo"]) {
            clusters = sara_am_clusters(text, clusters);
        }
        // The text of each cluster, for the first glyph of a ligature.
        let mut starts: Vec<usize> = clusters.clone();
        starts.sort_unstable();
        starts.dedup();
        let cluster_end = |c: usize| {
            starts
                .iter()
                .find(|&&s| s > c)
                .copied()
                .unwrap_or(text.len())
        };
        // The character that glyph `i` stands for: the k-th glyph of a
        // cluster is its k-th character's (HarfBuzz puts a joiner or a mark
        // in the cluster of the character before it).
        let character = |i: usize| {
            let c = clusters[i];
            let before = if rtl {
                &clusters[i + 1..]
            } else {
                &clusters[..i]
            };
            let k = before.iter().filter(|&&d| d == c).count();
            let end = cluster_end(c).max(c + 1).min(text.len());
            let mut chars = text.get(c..end).unwrap_or(&[]).to_vec();
            if let Some(marks) = chars.get_mut(1..) {
                crate::normalize::sort_marks(marks);
            }
            chars.get(k).or(chars.last()).copied().unwrap_or(0)
        };
        let mut out = Vec::with_capacity(infos.len() * 2);
        let mut seen = std::collections::HashSet::new();
        let mut base_width = 0;
        for i in order {
            let info = &infos[i];
            let pos = &positions[i];
            let gid = u16::try_from(info.glyph_id).unwrap_or(0);
            let cluster = clusters[i];
            // Observed with Noto Color Emoji: a glyph without an image (a
            // zero width joiner's, or .notdef for a character missing from
            // the font) becomes its character, which retex then puts in
            // the null font, without width.
            if let Some(im) = &self.images
                && !im.get(usize::from(gid)).copied().unwrap_or(false)
            {
                out.push(ShapedItem::Glyph(ShapedGlyph {
                    code: character(i),
                    glyph: None,
                    components: Vec::new(),
                    parts: Vec::new(),
                    x_offset: 0,
                    y_offset: 0,
                    cluster,
                    injection: None,
                    unsafe_to_break: info.unsafe_to_break(),
                }));
                continue;
            }
            // Observed: a character missing from the font stays, for TeX to
            // report, before .notdef, whose width counts in mode=node even
            // for a mark.
            let missing = self.node_mode && gid == 0;
            if gid == 0 {
                out.push(ShapedItem::Glyph(ShapedGlyph {
                    code: character(i),
                    glyph: None,
                    components: Vec::new(),
                    parts: Vec::new(),
                    x_offset: 0,
                    y_offset: 0,
                    cluster,
                    injection: None,
                    unsafe_to_break: info.unsafe_to_break(),
                }));
            }
            let nominal = shaper.glyph_h_advance(harfrust::GlyphId::new(info.glyph_id));
            let kern = if missing {
                0
            } else {
                tex.scale(f64::from(pos.x_advance - nominal))
            };
            let end = cluster_end(cluster).min(text.len());
            let components = if seen.insert(cluster) && end > cluster + 1 {
                text[cluster..end].to_vec()
            } else {
                Vec::new()
            };
            let x = tex.scale(f64::from(pos.x_offset));
            let x_offset = if !ltr_offsets {
                -x
            } else if !rtl {
                x
            } else if pos.x_advance == 0 {
                // A mark: its offset counts from the far edge of its base.
                if pos.x_offset == 0 || missing {
                    0
                } else {
                    tex.scale(f64::from(pos.x_offset - base_width))
                }
            } else {
                // The kern before the glyph has moved it.
                base_width = pos.x_advance;
                x - kern
            };
            let glyph = ShapedItem::Glyph(ShapedGlyph {
                code: tex
                    .code_of_glyph(gid)
                    .unwrap_or(HARF_PRIVATE_BASE + u32::from(gid)),
                glyph: Some(gid),
                components,
                parts: Vec::new(),
                x_offset,
                y_offset: tex.scale(f64::from(pos.y_offset)),
                cluster,
                injection: None,
                unsafe_to_break: info.unsafe_to_break(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{is_tlig_ligature, tlig_text};

    #[test]
    fn tlig_keeps_the_positions_of_the_text() {
        let text: Vec<u32> = "\"a---b--''".chars().map(u32::from).collect();
        let expected = [
            (0x201D, 0),
            (u32::from('a'), 1),
            (0x2014, 2),
            (u32::from('b'), 5),
            (0x2013, 6),
            (0x201D, 8),
        ];
        assert_eq!(tlig_text(&text, |_| true), expected);
        let same: Vec<(u32, usize)> = text.iter().copied().zip(0..).collect();
        assert_eq!(tlig_text(&text, |_| false), same);
        assert!(is_tlig_ligature(0x2014) && !is_tlig_ligature(u32::from('a')));
    }

    #[test]
    fn scripts_shaped_by_harfbuzz() {
        let complex = |r: &str| complex_script(&FontRequest::parse(r).unwrap());
        assert!(complex("file:Amiri-Regular.ttf:mode=harf;script=arab"));
        assert!(!complex("file:Amiri-Regular.ttf:mode=harf;script=latn"));
        assert!(!complex("file:Amiri-Regular.ttf:mode=harf"));
    }
}
