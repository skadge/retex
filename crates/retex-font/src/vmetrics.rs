//! Vertical metrics: the `vhea`, `vmtx` and `VORG` tables.
//!
//! TeX typesets horizontally only, so font loading does not need them;
//! luatexja reads them from luaotfload's glyph descriptions (`tsb` and
//! `vheight`) to set Japanese text vertically. They are parsed on demand
//! from the font file (OpenType specification, "vhea", "vmtx", "VORG").

use crate::Error;
use crate::reader::Reader;
use crate::sfnt::{TableDirectory, Tag};

/// The vertical metrics of a font.
#[derive(Debug, Clone, Default)]
pub struct VerticalMetrics {
    /// `vhea` vertical typographic ascender (half the em in CJK fonts).
    pub ascender: i16,
    /// `vhea` vertical typographic descender.
    pub descender: i16,
    /// `vhea` line gap.
    pub line_gap: i16,
    /// `vhea` maximum advance height.
    pub advance_height_max: u16,
    /// `vhea` minimum top side bearing.
    pub min_top_side_bearing: i16,
    /// `vhea` minimum bottom side bearing.
    pub min_bottom_side_bearing: i16,
    /// `vhea` maximum extent.
    pub y_max_extent: i16,
    /// `vhea` version (16.16).
    pub version: u32,
    /// The number of glyphs with an advance height in `vmtx` (the others
    /// repeat the last one).
    pub num_long: u16,
    /// Advance heights, one per glyph (`vmtx`).
    pub advances: Vec<u16>,
    /// Top side bearings, one per glyph (`vmtx`).
    pub top_side_bearings: Vec<i16>,
    /// `VORG`: the default vertical origin and the glyphs with another.
    pub vorg: Option<(i16, Vec<(u16, i16)>)>,
}

impl VerticalMetrics {
    /// Reads the vertical metrics of font `index` in the file `data`, if
    /// it has `vhea` and `vmtx`.
    pub fn parse(data: &[u8], index: u32, num_glyphs: u16) -> Result<Option<Self>, Error> {
        let dir = TableDirectory::parse(data, index)?;
        let (Some(vhea), Some(vmtx)) = (
            dir.table(data, Tag::new("vhea"))?,
            dir.table(data, Tag::new("vmtx"))?,
        ) else {
            return Ok(None);
        };
        let mut r = Reader::new(vhea);
        let version = r.u32()?;
        let ascender = r.i16()?;
        let descender = r.i16()?;
        let line_gap = r.i16()?;
        let advance_height_max = r.u16()?;
        let min_top_side_bearing = r.i16()?;
        let min_bottom_side_bearing = r.i16()?;
        let y_max_extent = r.i16()?;
        r.seek(34)?;
        let long = r.u16()?;
        let n = num_glyphs as usize;
        let m = (long as usize).min(n);
        let mut r = Reader::new(vmtx);
        let mut advances = Vec::with_capacity(n);
        let mut top_side_bearings = Vec::with_capacity(n);
        for _ in 0..m {
            advances.push(r.u16()?);
            top_side_bearings.push(r.i16()?);
        }
        let last = advances.last().copied().unwrap_or(0);
        for _ in m..n {
            advances.push(last);
            top_side_bearings.push(r.i16().unwrap_or(0));
        }
        let vorg = match dir.table(data, Tag::new("VORG"))? {
            Some(t) => {
                let mut r = Reader::new(t);
                r.skip(4)?;
                let default = r.i16()?;
                let count = r.u16()?;
                let mut entries = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    entries.push((r.u16()?, r.i16()?));
                }
                Some((default, entries))
            }
            None => None,
        };
        Ok(Some(VerticalMetrics {
            ascender,
            descender,
            line_gap,
            advance_height_max,
            min_top_side_bearing,
            min_bottom_side_bearing,
            y_max_extent,
            version,
            num_long: long,
            advances,
            top_side_bearings,
            vorg,
        }))
    }

    /// The default advance height: the vertical ascender minus the
    /// descender (as luaotfload's `defaultvheight`, observed with Harano
    /// Aji: 1000).
    pub fn default_advance(&self) -> i32 {
        i32::from(self.ascender) - i32::from(self.descender)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_vertical_tables() {
        // A table directory without tables.
        let data = [0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(VerticalMetrics::parse(&data, 0, 1).unwrap().is_none());
    }
}
