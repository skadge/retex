//! The OpenType `MATH` table (OpenType specification, "MATH — The
//! Mathematical Typesetting Table").
//!
//! Only what font loading needs is read so far: the `MathConstants`
//! subtable, the italic corrections of `MathGlyphInfo` (luaotfload uses
//! them as the characters' italic corrections, whatever the request) and
//! the `minConnectorOverlap` of `MathVariants`. Top accent attachments,
//! math kerns and the variant and assembly tables come with math
//! typesetting (M3).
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
        Ok(MathTable {
            constants,
            min_connector_overlap,
            italics,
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

/// Reads `MathItalicsCorrectionInfo` from the `MathGlyphInfo` table at
/// `off`.
fn parse_italics(data: &[u8], off: usize) -> Result<Vec<(u16, i16)>, Error> {
    let ic = Reader::at(data, off)?.u16()? as usize;
    if ic == 0 {
        return Ok(Vec::new());
    }
    let base = off + ic;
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
}
