//! The OpenType `MATH` table (OpenType specification, "MATH — The
//! Mathematical Typesetting Table").
//!
//! Read: the `MathConstants` subtable, the italic corrections, top
//! accent attachments and math kerns of `MathGlyphInfo` (luaotfload uses
//! the italic corrections whatever the request) and the glyph
//! constructions of `MathVariants` (size variants and assemblies).
//!
//! luaotfload exposes the constants in the font's `MathConstants` table
//! under the names in [`CONSTANT_NAMES`], plus three that are not in the
//! table: `MinConnectorOverlap` (from `MathVariants`), `SpaceBeforeScript`
//! (equal to `SpaceAfterScript`) and the fraction delimiter sizes, which
//! luaotfload sets to 1.01 em and 2.4 em whatever the font (observed with
//! Latin Modern Math and Libertinus Math).

use crate::Error;
use crate::layout::common::Coverage;
use crate::reader::Reader;

/// The `MathConstants` fields in table order, with luaotfload's names.
/// The first two and the last are percentages; the others are design
/// units.
pub const CONSTANT_NAMES: [&str; 56] = [
    "ScriptPercentScaleDown",
    "ScriptScriptPercentScaleDown",
    "DelimitedSubFormulaMinHeight",
    "DisplayOperatorMinHeight",
    "MathLeading",
    "AxisHeight",
    "AccentBaseHeight",
    "FlattenedAccentBaseHeight",
    "SubscriptShiftDown",
    "SubscriptTopMax",
    "SubscriptBaselineDropMin",
    "SuperscriptShiftUp",
    "SuperscriptShiftUpCramped",
    "SuperscriptBottomMin",
    "SuperscriptBaselineDropMax",
    "SubSuperscriptGapMin",
    "SuperscriptBottomMaxWithSubscript",
    "SpaceAfterScript",
    "UpperLimitGapMin",
    "UpperLimitBaselineRiseMin",
    "LowerLimitGapMin",
    "LowerLimitBaselineDropMin",
    "StackTopShiftUp",
    "StackTopDisplayStyleShiftUp",
    "StackBottomShiftDown",
    "StackBottomDisplayStyleShiftDown",
    "StackGapMin",
    "StackDisplayStyleGapMin",
    "StretchStackTopShiftUp",
    "StretchStackBottomShiftDown",
    "StretchStackGapAboveMin",
    "StretchStackGapBelowMin",
    "FractionNumeratorShiftUp",
    "FractionNumeratorDisplayStyleShiftUp",
    "FractionDenominatorShiftDown",
    "FractionDenominatorDisplayStyleShiftDown",
    "FractionNumeratorGapMin",
    "FractionNumeratorDisplayStyleGapMin",
    "FractionRuleThickness",
    "FractionDenominatorGapMin",
    "FractionDenominatorDisplayStyleGapMin",
    "SkewedFractionHorizontalGap",
    "SkewedFractionVerticalGap",
    "OverbarVerticalGap",
    "OverbarRuleThickness",
    "OverbarExtraAscender",
    "UnderbarVerticalGap",
    "UnderbarRuleThickness",
    "UnderbarExtraDescender",
    "RadicalVerticalGap",
    "RadicalDisplayStyleVerticalGap",
    "RadicalRuleThickness",
    "RadicalExtraAscender",
    "RadicalKernBeforeDegree",
    "RadicalKernAfterDegree",
    "RadicalDegreeBottomRaisePercent",
];

/// Whether constant `i` of [`CONSTANT_NAMES`] is a percentage (unscaled).
pub fn is_percent(i: usize) -> bool {
    matches!(i, 0 | 1 | 55)
}

/// The parsed `MATH` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MathTable {
    /// The constants, in the order of [`CONSTANT_NAMES`] (design units or
    /// percent). Device tables are ignored.
    pub constants: [i16; 56],
    /// `MathVariants.minConnectorOverlap` (design units), 0 without
    /// variants.
    pub min_connector_overlap: u16,
    /// Italic corrections (design units) by glyph id, sorted.
    pub italics: Vec<(u16, i16)>,
    /// Top accent attachment points (design units) by glyph id, sorted.
    pub top_accents: Vec<(u16, i16)>,
    /// Math kerns (`MathKernInfo`) by glyph id, sorted.
    pub kerns: Vec<(u16, GlyphKerns)>,
    /// Vertical glyph constructions by glyph id, sorted.
    pub vertical: Vec<(u16, GlyphConstruction)>,
    /// Horizontal glyph constructions by glyph id, sorted.
    pub horizontal: Vec<(u16, GlyphConstruction)>,
}

impl MathTable {
    /// Parses a `MATH` table.
    pub fn parse(data: &[u8]) -> Result<MathTable, Error> {
        let mut r = Reader::new(data);
        let major = r.u16()?;
        let _minor = r.u16()?;
        if major != 1 {
            return Err(Error::Unsupported("MATH table version"));
        }
        let constants_off = r.u16()? as usize;
        let glyph_info_off = r.u16()? as usize;
        let variants_off = r.u16()? as usize;
        let mut constants = [0i16; 56];
        if constants_off != 0 {
            let mut c = Reader::at(data, constants_off)?;
            constants[0] = c.i16()?;
            constants[1] = c.i16()?;
            constants[2] = c.u16()? as i16;
            constants[3] = c.u16()? as i16;
            for v in &mut constants[4..55] {
                // MathValueRecord: value and device table offset.
                *v = c.i16()?;
                c.skip(2)?;
            }
            constants[55] = c.i16()?;
        }
        let min_connector_overlap = if variants_off != 0 {
            Reader::at(data, variants_off)?.u16()?
        } else {
            0
        };
        let italics = if glyph_info_off != 0 {
            parse_italics(data, glyph_info_off).unwrap_or_default()
        } else {
            Vec::new()
        };
        let top_accents = if glyph_info_off != 0 {
            parse_top_accents(data, glyph_info_off).unwrap_or_default()
        } else {
            Vec::new()
        };
        let kerns = if glyph_info_off != 0 {
            parse_kerns(data, glyph_info_off).unwrap_or_default()
        } else {
            Vec::new()
        };
        let (vertical, horizontal) = if variants_off != 0 {
            parse_variants(data, variants_off).unwrap_or_default()
        } else {
            (Vec::new(), Vec::new())
        };
        Ok(MathTable {
            constants,
            min_connector_overlap,
            italics,
            top_accents,
            kerns,
            vertical,
            horizontal,
        })
    }

    /// The italic correction of glyph `g` (design units), if any.
    pub fn italic(&self, g: u16) -> Option<i16> {
        self.italics
            .binary_search_by_key(&g, |&(x, _)| x)
            .ok()
            .map(|i| self.italics[i].1)
    }

    /// The value of constant `name` (luaotfload's name) in design units,
    /// or percent; `None` for unknown names.
    pub fn constant(&self, name: &str) -> Option<i32> {
        CONSTANT_NAMES
            .iter()
            .position(|&n| n == name)
            .map(|i| i32::from(self.constants[i]))
    }
}

/// A `MathKern` table: the kern (design units) for heights in ranges
/// whose limits are `heights`, sorted; `values` has one more entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MathKern {
    /// The correction heights, lowest first.
    pub heights: Vec<i16>,
    /// The kerns: below the first height, between consecutive heights,
    /// and from the last height up.
    pub values: Vec<i16>,
}

impl MathKern {
    /// The kern at height `h`: the value of the range holding `h`, a
    /// range including its lower limit (OpenType specification).
    pub fn at(&self, h: i32) -> i16 {
        let i = self
            .heights
            .iter()
            .take_while(|&&x| h >= i32::from(x))
            .count();
        self.values
            .get(i)
            .or(self.values.last())
            .copied()
            .unwrap_or(0)
    }
}

/// The math kerns of a glyph's four corners (`MathKernInfoRecord`), in
/// the order of [`KERN_CORNERS`].
pub type GlyphKerns = [Option<MathKern>; 4];

/// The corners of [`GlyphKerns`], with luaotfload's names.
pub const KERN_CORNERS: [&str; 4] = ["top_right", "top_left", "bottom_right", "bottom_left"];

/// One part of a glyph assembly (`GlyphPart`), in design units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlyphPart {
    /// The glyph.
    pub glyph: u16,
    /// Length of the connector at the start of the part.
    pub start: u16,
    /// Length of the connector at the end of the part.
    pub end: u16,
    /// The full advance of the part.
    pub full: u16,
    /// Whether the part can be repeated.
    pub extender: bool,
}

/// A `MathGlyphConstruction`: size variants and an optional assembly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlyphConstruction {
    /// Variant glyphs with their advance in the direction of growth,
    /// smallest first.
    pub variants: Vec<(u16, u16)>,
    /// The parts of the extensible assembly, bottom (or left) first.
    pub assembly: Option<Vec<GlyphPart>>,
    /// The italic correction of the assembly (design units).
    pub assembly_italic: i16,
}

impl MathTable {
    /// The top accent attachment of glyph `g` (design units), if any.
    pub fn top_accent(&self, g: u16) -> Option<i16> {
        self.top_accents
            .binary_search_by_key(&g, |&(x, _)| x)
            .ok()
            .map(|i| self.top_accents[i].1)
    }

    /// The math kerns of glyph `g`, if any.
    pub fn kerns(&self, g: u16) -> Option<&GlyphKerns> {
        self.kerns
            .binary_search_by_key(&g, |(x, _)| *x)
            .ok()
            .map(|i| &self.kerns[i].1)
    }

    /// The vertical construction of glyph `g`, if any.
    pub fn vertical(&self, g: u16) -> Option<&GlyphConstruction> {
        self.vertical
            .binary_search_by_key(&g, |(x, _)| *x)
            .ok()
            .map(|i| &self.vertical[i].1)
    }

    /// The horizontal construction of glyph `g`, if any.
    pub fn horizontal(&self, g: u16) -> Option<&GlyphConstruction> {
        self.horizontal
            .binary_search_by_key(&g, |(x, _)| *x)
            .ok()
            .map(|i| &self.horizontal[i].1)
    }
}

/// Reads a coverage-indexed array of `MathValueRecord`s at `base`
/// (coverage offset, count, records), as in `MathItalicsCorrectionInfo`
/// and `MathTopAccentAttachment`.
fn parse_value_records(data: &[u8], base: usize) -> Result<Vec<(u16, i16)>, Error> {
    let mut r = Reader::at(data, base)?;
    let cov = Coverage::parse(data, base + r.u16()? as usize)?;
    let n = r.u16()? as usize;
    let mut values = Vec::with_capacity(n.min(data.len() / 4));
    for _ in 0..n {
        values.push(r.i16()?);
        r.skip(2)?;
    }
    let mut out: Vec<(u16, i16)> = cov.glyphs().into_iter().zip(values).collect();
    out.sort_unstable_by_key(|&(g, _)| g);
    Ok(out)
}

/// Reads `MathTopAccentAttachment` from the `MathGlyphInfo` table at `off`.
fn parse_top_accents(data: &[u8], off: usize) -> Result<Vec<(u16, i16)>, Error> {
    let mut r = Reader::at(data, off)?;
    r.skip(2)?;
    let ta = r.u16()? as usize;
    if ta == 0 {
        return Ok(Vec::new());
    }
    parse_value_records(data, off + ta)
}

/// Reads one `MathGlyphConstruction` at `off`.
fn parse_construction(data: &[u8], off: usize) -> Result<GlyphConstruction, Error> {
    let mut r = Reader::at(data, off)?;
    let assembly_off = r.u16()? as usize;
    let n = r.u16()? as usize;
    let mut variants = Vec::with_capacity(n.min(data.len() / 4));
    for _ in 0..n {
        variants.push((r.u16()?, r.u16()?));
    }
    let mut assembly = None;
    let mut assembly_italic = 0;
    if assembly_off != 0 {
        let mut a = Reader::at(data, off + assembly_off)?;
        assembly_italic = a.i16()?;
        a.skip(2)?;
        let np = a.u16()? as usize;
        let mut parts = Vec::with_capacity(np.min(data.len() / 10));
        for _ in 0..np {
            parts.push(GlyphPart {
                glyph: a.u16()?,
                start: a.u16()?,
                end: a.u16()?,
                full: a.u16()?,
                extender: a.u16()? & 1 != 0,
            });
        }
        assembly = Some(parts);
    }
    Ok(GlyphConstruction {
        variants,
        assembly,
        assembly_italic,
    })
}

type Constructions = Vec<(u16, GlyphConstruction)>;

/// Reads the vertical and horizontal constructions of `MathVariants` at
/// `off`.
fn parse_variants(data: &[u8], off: usize) -> Result<(Constructions, Constructions), Error> {
    let mut r = Reader::at(data, off)?;
    r.skip(2)?;
    let vcov = r.u16()? as usize;
    let hcov = r.u16()? as usize;
    let nv = r.u16()? as usize;
    let nh = r.u16()? as usize;
    let read = |cov: usize, n: usize, r: &mut Reader<'_>| -> Result<Constructions, Error> {
        let mut offs = Vec::with_capacity(n.min(data.len() / 2));
        for _ in 0..n {
            offs.push(r.u16()? as usize);
        }
        if cov == 0 {
            return Ok(Vec::new());
        }
        let glyphs = Coverage::parse(data, off + cov)?.glyphs();
        let mut out = Vec::with_capacity(offs.len());
        for (g, o) in glyphs.into_iter().zip(offs) {
            if o != 0 {
                out.push((g, parse_construction(data, off + o)?));
            }
        }
        out.sort_by_key(|(g, _)| *g);
        Ok(out)
    };
    let v = read(vcov, nv, &mut r)?;
    let h = read(hcov, nh, &mut r)?;
    Ok((v, h))
}

/// Reads `MathItalicsCorrectionInfo` from the `MathGlyphInfo` table at
/// `off`.
fn parse_italics(data: &[u8], off: usize) -> Result<Vec<(u16, i16)>, Error> {
    let ic = Reader::at(data, off)?.u16()? as usize;
    if ic == 0 {
        return Ok(Vec::new());
    }
    parse_value_records(data, off + ic)
}

/// Reads `MathKernInfo` from the `MathGlyphInfo` table at `off`.
fn parse_kerns(data: &[u8], off: usize) -> Result<Vec<(u16, GlyphKerns)>, Error> {
    let mut r = Reader::at(data, off)?;
    r.skip(6)?;
    let ki = r.u16()? as usize;
    if ki == 0 {
        return Ok(Vec::new());
    }
    let base = off + ki;
    let mut r = Reader::at(data, base)?;
    let glyphs = Coverage::parse(data, base + r.u16()? as usize)?.glyphs();
    let n = r.u16()? as usize;
    let mut out = Vec::with_capacity(n.min(glyphs.len()));
    for g in glyphs.into_iter().take(n) {
        let mut corners: GlyphKerns = Default::default();
        for c in &mut corners {
            let o = r.u16()? as usize;
            if o != 0 {
                *c = Some(parse_kern(data, base + o)?);
            }
        }
        out.push((g, corners));
    }
    out.sort_by_key(|(g, _)| *g);
    Ok(out)
}

/// Reads one `MathKern` table at `off`.
fn parse_kern(data: &[u8], off: usize) -> Result<MathKern, Error> {
    let mut r = Reader::at(data, off)?;
    let n = r.u16()? as usize;
    let mut heights = Vec::with_capacity(n.min(data.len() / 4));
    for _ in 0..n {
        heights.push(r.i16()?);
        r.skip(2)?;
    }
    let mut values = Vec::with_capacity(n + 1);
    for _ in 0..=n {
        values.push(r.i16()?);
        r.skip(2)?;
    }
    Ok(MathKern { heights, values })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_constants() {
        let mut d = vec![0u8, 1, 0, 0, 0, 10, 0, 0, 0, 0];
        // Constants at offset 10.
        d.extend_from_slice(&80i16.to_be_bytes());
        d.extend_from_slice(&60i16.to_be_bytes());
        d.extend_from_slice(&1500u16.to_be_bytes());
        d.extend_from_slice(&1250u16.to_be_bytes());
        for i in 0..51i16 {
            d.extend_from_slice(&(i * 10 - 100).to_be_bytes());
            d.extend_from_slice(&[0, 0]);
        }
        d.extend_from_slice(&50i16.to_be_bytes());
        let m = MathTable::parse(&d).unwrap();
        assert_eq!(m.constant("ScriptPercentScaleDown"), Some(80));
        assert_eq!(m.constant("DisplayOperatorMinHeight"), Some(1250));
        assert_eq!(m.constant("MathLeading"), Some(-100));
        assert_eq!(m.constant("AxisHeight"), Some(-90));
        assert_eq!(m.constant("RadicalKernAfterDegree"), Some(400));
        assert_eq!(m.constant("RadicalDegreeBottomRaisePercent"), Some(50));
        assert_eq!(m.constant("nonsense"), None);
        assert_eq!(m.min_connector_overlap, 0);
        assert!(MathTable::parse(&d[..20]).is_err());
    }

    #[test]
    fn kern_at_heights() {
        let k = MathKern {
            heights: vec![100, 300],
            values: vec![-10, -20, -30],
        };
        assert_eq!(k.at(-50), -10);
        assert_eq!(k.at(100), -20);
        assert_eq!(k.at(299), -20);
        assert_eq!(k.at(300), -30);
        let single = MathKern {
            heights: vec![],
            values: vec![-200],
        };
        assert_eq!(single.at(12345), -200);
    }
}
