//! Colour layers: the `COLR` table, version 0, and its palette, `CPAL`
//! (OpenType specification, "COLR", "CPAL"), as in Twemoji Mozilla.
//!
//! A colour glyph is a list of layers: ordinary glyphs of the same font,
//! drawn one over the other at the glyph's position, each filled with a
//! colour of the palette. Only the first palette is read, and version 1's
//! paint graphs (gradients) are not.

use crate::Error;
use crate::reader::Reader;
use crate::sfnt::{TableDirectory, Tag};

/// A layer: its glyph and its colour (red, green, blue, alpha); `None`
/// for the text colour (palette index 0xFFFF).
pub type Layer = (u16, Option<[u8; 4]>);

/// The colour layers of a font's glyphs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColorLayers {
    /// The base glyphs with layers, sorted, with the range of their
    /// layers in `layers`.
    bases: Vec<(u16, std::ops::Range<usize>)>,
    layers: Vec<Layer>,
}

impl ColorLayers {
    /// Reads the colour layers of font `index` in file `data`, if it has
    /// `COLR` (version 0 records) and `CPAL`.
    pub fn load(data: &[u8], index: u32) -> Result<Option<ColorLayers>, Error> {
        let dir = TableDirectory::parse(data, index)?;
        let (Some(colr), Some(cpal)) = (
            dir.table(data, Tag::new("COLR"))?,
            dir.table(data, Tag::new("CPAL"))?,
        ) else {
            return Ok(None);
        };
        Self::parse(colr, cpal)
    }

    /// Reads tables `COLR` and `CPAL`; `None` if there is no base glyph
    /// with layers.
    pub fn parse(colr: &[u8], cpal: &[u8]) -> Result<Option<Self>, Error> {
        let palette = first_palette(cpal)?;
        let mut r = Reader::new(colr);
        let _version = r.u16()?;
        let num_bases = r.u16()? as usize;
        let bases_at = r.u32()? as usize;
        let layers_at = r.u32()? as usize;
        let num_layers = r.u16()? as usize;
        let mut layers = Vec::with_capacity(num_layers);
        let mut r = Reader::new(colr);
        r.seek(layers_at)?;
        for _ in 0..num_layers {
            let gid = r.u16()?;
            let index = r.u16()?;
            let colour = if index == 0xFFFF {
                None
            } else {
                Some(
                    palette
                        .get(index as usize)
                        .copied()
                        .unwrap_or([0, 0, 0, 255]),
                )
            };
            layers.push((gid, colour));
        }
        let mut bases = Vec::with_capacity(num_bases);
        let mut r = Reader::new(colr);
        r.seek(bases_at)?;
        for _ in 0..num_bases {
            let gid = r.u16()?;
            let first = r.u16()? as usize;
            let n = r.u16()? as usize;
            if n > 0 && first + n <= layers.len() {
                bases.push((gid, first..first + n));
            }
        }
        if bases.is_empty() {
            return Ok(None);
        }
        bases.sort_by_key(|b| b.0);
        Ok(Some(ColorLayers { bases, layers }))
    }

    /// The layers of glyph `gid`, bottom first, if it is a colour glyph.
    pub fn layers(&self, gid: u16) -> Option<&[Layer]> {
        let i = self.bases.binary_search_by_key(&gid, |b| b.0).ok()?;
        Some(&self.layers[self.bases[i].1.clone()])
    }
}

/// The colours of the first palette of a `CPAL` table, as red, green,
/// blue and alpha (the table stores blue, green, red, alpha).
pub(crate) fn first_palette(cpal: &[u8]) -> Result<Vec<[u8; 4]>, Error> {
    let mut r = Reader::new(cpal);
    let _version = r.u16()?;
    let entries = r.u16()? as usize;
    let _palettes = r.u16()?;
    let _records = r.u16()?;
    let records_at = r.u32()? as usize;
    let first = r.u16()? as usize;
    let mut r = Reader::new(cpal);
    r.seek(records_at + 4 * first)?;
    let mut colours = Vec::with_capacity(entries);
    for _ in 0..entries {
        let (b, g, red, a) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?);
        colours.push([red, g, b, a]);
    }
    Ok(colours)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `COLR` table with base glyph 5 of two layers (glyphs 7 and 8,
    /// colours 1 and the text colour) and a `CPAL` of two colours.
    fn tables() -> (Vec<u8>, Vec<u8>) {
        let mut colr = Vec::new();
        for v in [0u16, 1] {
            colr.extend_from_slice(&v.to_be_bytes());
        }
        colr.extend_from_slice(&14u32.to_be_bytes());
        colr.extend_from_slice(&20u32.to_be_bytes());
        colr.extend_from_slice(&2u16.to_be_bytes());
        for v in [5u16, 0, 2, 7, 1, 8, 0xFFFF] {
            colr.extend_from_slice(&v.to_be_bytes());
        }
        let mut cpal = Vec::new();
        for v in [0u16, 2, 1, 2] {
            cpal.extend_from_slice(&v.to_be_bytes());
        }
        cpal.extend_from_slice(&14u32.to_be_bytes());
        cpal.extend_from_slice(&0u16.to_be_bytes());
        cpal.extend_from_slice(&[0, 0, 0, 255, 0x4D, 0xCC, 0xFF, 0x99]);
        (colr, cpal)
    }

    #[test]
    fn layers_and_colours() {
        let (colr, cpal) = tables();
        let c = ColorLayers::parse(&colr, &cpal).unwrap().unwrap();
        assert_eq!(
            c.layers(5),
            Some(&[(7, Some([0xFF, 0xCC, 0x4D, 0x99])), (8, None)][..])
        );
        assert_eq!(c.layers(6), None);
    }
}
