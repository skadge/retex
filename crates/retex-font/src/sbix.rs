//! Colour bitmap glyphs: the `sbix` table (OpenType specification,
//! "sbix"), as in Apple's emoji fonts.
//!
//! Each strike holds, for some size in pixels per em, an image per glyph
//! placed at an offset from the glyph's origin. Only PNG images are read
//! (and `dupe` records, which repeat another glyph's image), from the
//! strike with the most pixels per em, as LuaTeX's HarfBuzz renderer
//! takes them (observed: of strikes of 32 and 128 pixels per em, a
//! 20 pt glyph is drawn from the 128-pixel image).

use crate::Error;
use crate::reader::Reader;
use crate::sfnt::{TableDirectory, Tag};

/// A glyph's PNG image and where it goes, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SbixGlyph {
    /// From the origin to the image's left edge.
    pub origin_x: i16,
    /// From the baseline up to the image's bottom edge.
    pub origin_y: i16,
    /// The image's width (from the PNG header).
    pub width: u32,
    /// The image's height (from the PNG header).
    pub height: u32,
    /// The PNG data: its offset in `sbix`.
    offset: u32,
    /// The PNG data's length.
    len: u32,
}

/// The images of a font's glyphs: one strike.
#[derive(Debug, Clone, Default)]
pub struct Sbix {
    /// Pixels per em of the strike.
    pub ppem: u16,
    /// By glyph id.
    glyphs: Vec<Option<SbixGlyph>>,
}

/// The size of a PNG image from its header, if `data` is one.
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || &data[..8] != b"\x89PNG\r\n\x1a\n" || &data[12..16] != b"IHDR" {
        return None;
    }
    let be = |i: usize| u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
    Some((be(16), be(20)))
}

/// A glyph's record in a strike: its origin, graphic type, and the start
/// and end of its data in the table.
type Record = (i16, i16, [u8; 4], usize, usize);

impl Sbix {
    /// Reads the images of font `index` in file `data`, if it has `sbix`,
    /// with the position of `sbix` in `data`.
    pub fn load(
        data: &[u8],
        index: u32,
        num_glyphs: u16,
    ) -> Result<Option<(Sbix, std::ops::Range<usize>)>, Error> {
        let dir = TableDirectory::parse(data, index)?;
        let Some(sbix) = dir.table(data, Tag::new("sbix"))? else {
            return Ok(None);
        };
        let start = sbix.as_ptr() as usize - data.as_ptr() as usize;
        Ok(Self::parse(sbix, num_glyphs)?.map(|b| (b, start..start + sbix.len())))
    }

    /// Reads table `sbix`; `None` if it has no strike or no PNG image in
    /// its largest one.
    pub fn parse(sbix: &[u8], num_glyphs: u16) -> Result<Option<Self>, Error> {
        let mut r = Reader::new(sbix);
        r.skip(4)?;
        let num_strikes = r.u32()?;
        let mut best: Option<(u16, usize)> = None;
        for _ in 0..num_strikes {
            let at = r.u32()? as usize;
            let ppem = Reader::at(sbix, at)?.u16()?;
            if best.is_none_or(|(p, _)| ppem > p) {
                best = Some((ppem, at));
            }
        }
        let Some((ppem, strike)) = best else {
            return Ok(None);
        };
        let n = usize::from(num_glyphs);
        let mut s = Reader::at(sbix, strike + 4)?;
        let mut offsets = Vec::with_capacity(n + 1);
        for _ in 0..=n {
            offsets.push(strike + s.u32()? as usize);
        }
        // A glyph's record: origin, graphic type and data range.
        let record = |g: usize| -> Result<Option<Record>, Error> {
            let (start, end) = (offsets[g], offsets[g + 1]);
            if end < start + 8 {
                return Ok(None);
            }
            if end > sbix.len() {
                return Err(Error::Malformed("sbix glyph beyond the table"));
            }
            let mut d = Reader::at(sbix, start)?;
            let x = d.u16()? as i16;
            let y = d.u16()? as i16;
            let tag = d.u32()?.to_be_bytes();
            Ok(Some((x, y, tag, start + 8, end)))
        };
        let mut glyphs = vec![None; n];
        let mut any = false;
        for (g, slot) in glyphs.iter_mut().enumerate() {
            let Some((x, y, mut tag, mut from, mut to)) = record(g)? else {
                continue;
            };
            // A duplicate: another glyph's image, at this glyph's origin.
            if &tag == b"dupe" && to >= from + 2 {
                let other = usize::from(u16::from_be_bytes([sbix[from], sbix[from + 1]]));
                match (other < n).then(|| record(other)).transpose()?.flatten() {
                    Some((_, _, t, f, e)) => (tag, from, to) = (t, f, e),
                    None => continue,
                }
            }
            if &tag != b"png " {
                continue;
            }
            let Some((width, height)) = png_size(&sbix[from..to]) else {
                continue;
            };
            *slot = Some(SbixGlyph {
                origin_x: x,
                origin_y: y,
                width,
                height,
                offset: from as u32,
                len: (to - from) as u32,
            });
            any = true;
        }
        Ok(any.then_some(Sbix { ppem, glyphs }))
    }

    /// Glyph `gid`'s image, if it has one.
    pub fn glyph(&self, gid: u16) -> Option<&SbixGlyph> {
        self.glyphs.get(usize::from(gid))?.as_ref()
    }

    /// The PNG data of glyph `gid` in table `sbix`.
    pub fn png<'a>(&self, sbix: &'a [u8], gid: u16) -> Option<&'a [u8]> {
        let g = self.glyph(gid)?;
        sbix.get(g.offset as usize..(g.offset + g.len) as usize)
    }

    /// The images' boxes in font units (`[xmin, ymin, xmax, ymax]`, the
    /// pixels scaled to `units_per_em` and rounded), by glyph id
    /// (observed: a 96-pixel image 16 pixels below the baseline in a
    /// strike of 128 pixels per em has a height of 0.625 em and a depth
    /// of 0.125 em).
    pub fn bboxes(&self, units_per_em: u16) -> Vec<Option<[i16; 4]>> {
        let s = f64::from(units_per_em) / f64::from(self.ppem.max(1));
        let u = |px: i64| (px as f64 * s).round().clamp(-32768.0, 32767.0) as i16;
        self.glyphs
            .iter()
            .map(|g| {
                g.map(|g| {
                    let (x, y) = (i64::from(g.origin_x), i64::from(g.origin_y));
                    [
                        u(x),
                        u(y),
                        u(x + i64::from(g.width)),
                        u(y + i64::from(g.height)),
                    ]
                })
            })
            .collect()
    }
}

/// The images of a colour bitmap font, from `CBLC`/`CBDT` or `sbix`.
#[derive(Debug, Clone)]
pub enum GlyphImages {
    /// `CBLC` and `CBDT`.
    Cbdt(crate::cbdt::ColorBitmaps),
    /// `sbix`.
    Sbix(Sbix),
}

impl GlyphImages {
    /// Reads the images of font `index` in file `data`, `CBDT`'s if it
    /// has both, with the position of their table in `data`.
    pub fn load(
        data: &[u8],
        index: u32,
        num_glyphs: u16,
    ) -> Result<Option<(GlyphImages, std::ops::Range<usize>)>, Error> {
        if let Some((b, at)) = crate::cbdt::ColorBitmaps::load(data, index, num_glyphs)? {
            return Ok(Some((GlyphImages::Cbdt(b), at)));
        }
        Ok(Sbix::load(data, index, num_glyphs)?.map(|(s, at)| (GlyphImages::Sbix(s), at)))
    }

    /// The PNG data of glyph `gid` in `table` (the table `load` found).
    pub fn png<'a>(&self, table: &'a [u8], gid: u16) -> Option<&'a [u8]> {
        match self {
            GlyphImages::Cbdt(b) => b.png(table, gid),
            GlyphImages::Sbix(s) => s.png(table, gid),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        p.extend_from_slice(&w.to_be_bytes());
        p.extend_from_slice(&h.to_be_bytes());
        p.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        p
    }

    /// Strikes of 32 and 128 pixels per em for glyphs 0 to 3: glyph 1 an
    /// image in both, glyph 2 a `dupe` of glyph 1 in the larger, glyph 3 a
    /// JPEG.
    fn table() -> Vec<u8> {
        let strike = |ppem: u16, glyphs: &[Vec<u8>]| {
            let mut s = ppem.to_be_bytes().to_vec();
            s.extend_from_slice(&72u16.to_be_bytes());
            let mut at = 4 + 4 * (glyphs.len() as u32 + 1);
            let mut data = Vec::new();
            for g in glyphs {
                s.extend_from_slice(&at.to_be_bytes());
                at += g.len() as u32;
                data.extend_from_slice(g);
            }
            s.extend_from_slice(&at.to_be_bytes());
            s.extend(data);
            s
        };
        let rec = |x: i16, y: i16, tag: &[u8; 4], data: &[u8]| {
            let mut r = x.to_be_bytes().to_vec();
            r.extend_from_slice(&y.to_be_bytes());
            r.extend_from_slice(tag);
            r.extend_from_slice(data);
            r
        };
        let small = strike(
            32,
            &[vec![], rec(0, 0, b"png ", &png(32, 32)), vec![], vec![]],
        );
        let big = strike(
            128,
            &[
                vec![],
                rec(8, -16, b"png ", &png(128, 96)),
                rec(0, 0, b"dupe", &[0, 1]),
                rec(0, 0, b"jpg ", b"JFIF"),
            ],
        );
        let mut t = vec![0, 1, 0, 1, 0, 0, 0, 2];
        let first = 16u32;
        t.extend_from_slice(&first.to_be_bytes());
        t.extend_from_slice(&(first + small.len() as u32).to_be_bytes());
        t.extend(small);
        t.extend(big);
        t
    }

    #[test]
    fn the_largest_strike_and_its_png_images() {
        let t = table();
        let s = Sbix::parse(&t, 4).unwrap().unwrap();
        assert_eq!(s.ppem, 128);
        let g = s.glyph(1).unwrap();
        assert_eq!(
            (g.origin_x, g.origin_y, g.width, g.height),
            (8, -16, 128, 96)
        );
        assert_eq!(s.png(&t, 1).map(<[u8]>::len), Some(33));
        // The duplicate has glyph 1's image at its own origin.
        assert_eq!(s.png(&t, 2), s.png(&t, 1));
        assert!(s.glyph(0).is_none() && s.glyph(3).is_none());
        let b = s.bboxes(1000);
        assert_eq!(b[1], Some([63, -125, 1063, 625]));
        assert_eq!(b[2], Some([0, 0, 1000, 750]));
    }

    #[test]
    fn truncated_tables_are_errors() {
        let t = table();
        assert!(Sbix::parse(&t[..12], 4).is_err());
        assert!(Sbix::parse(&t[..t.len() - 10], 4).is_err());
    }
}
