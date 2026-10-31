//! Colour bitmap glyphs: the `CBLC` and `CBDT` tables (OpenType
//! specification, "CBLC", "CBDT"), as in Noto Color Emoji.
//!
//! Such a font has no outlines: each glyph is a PNG image in a strike of
//! some size in pixels per em. Only PNG images (formats 17, 18 and 19) are
//! read, from the strike with the most pixels per em.

use crate::Error;
use crate::reader::Reader;
use crate::sfnt::{TableDirectory, Tag};

/// Where a glyph's PNG image is and its metrics, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitmapGlyph {
    /// The image's width.
    pub width: u8,
    /// The image's height.
    pub height: u8,
    /// From the origin to the image's left edge.
    pub bearing_x: i8,
    /// From the baseline up to the image's top edge.
    pub bearing_y: i8,
    /// The horizontal advance.
    pub advance: u8,
    /// The PNG data: its offset in `CBDT`.
    offset: u32,
    /// The PNG data's length.
    len: u32,
}

/// The colour bitmaps of a font: one strike.
#[derive(Debug, Clone, Default)]
pub struct ColorBitmaps {
    /// Pixels per em of the strike.
    pub ppem: u16,
    /// By glyph id.
    glyphs: Vec<Option<BitmapGlyph>>,
}

/// Small or big glyph metrics: height, width, bearings, advance.
fn metrics(r: &mut Reader<'_>, big: bool) -> Result<(u8, u8, i8, i8, u8), Error> {
    let height = r.u8()?;
    let width = r.u8()?;
    let bearing_x = r.u8()? as i8;
    let bearing_y = r.u8()? as i8;
    let advance = r.u8()?;
    if big {
        r.skip(3)?;
    }
    Ok((height, width, bearing_x, bearing_y, advance))
}

impl ColorBitmaps {
    /// Reads the colour bitmaps of font `index` in file `data`, if it has
    /// `CBLC` and `CBDT`, with the position of `CBDT` in `data`.
    pub fn load(
        data: &[u8],
        index: u32,
        num_glyphs: u16,
    ) -> Result<Option<(ColorBitmaps, std::ops::Range<usize>)>, Error> {
        let dir = TableDirectory::parse(data, index)?;
        let (Some(cblc), Some(cbdt)) = (
            dir.table(data, Tag::new("CBLC"))?,
            dir.table(data, Tag::new("CBDT"))?,
        ) else {
            return Ok(None);
        };
        let start = cbdt.as_ptr() as usize - data.as_ptr() as usize;
        Ok(Self::parse(cblc, cbdt, num_glyphs)?.map(|b| (b, start..start + cbdt.len())))
    }

    /// Reads tables `CBLC` and `CBDT`; `None` if there is no strike.
    pub fn parse(cblc: &[u8], cbdt: &[u8], num_glyphs: u16) -> Result<Option<Self>, Error> {
        let mut r = Reader::new(cblc);
        r.skip(4)?;
        let num_sizes = r.u32()?;
        // The strike with the most pixels per em.
        let mut best: Option<(u16, usize)> = None;
        for i in 0..num_sizes as usize {
            let at = 8 + i * 48;
            let mut s = Reader::at(cblc, at + 45)?;
            let ppem = u16::from(s.u8()?);
            if best.is_none_or(|(p, _)| ppem > p) {
                best = Some((ppem, at));
            }
        }
        let Some((ppem, at)) = best else {
            return Ok(None);
        };
        let mut s = Reader::at(cblc, at)?;
        let array = s.u32()? as usize;
        s.skip(4)?;
        let count = s.u32()?;
        let mut glyphs = vec![None; usize::from(num_glyphs)];
        for k in 0..count as usize {
            let mut a = Reader::at(cblc, array + k * 8)?;
            let first = a.u16()?;
            let last = a.u16()?;
            let sub = array + a.u32()? as usize;
            let mut h = Reader::at(cblc, sub)?;
            let index_format = h.u16()?;
            let image_format = h.u16()?;
            let base = h.u32()? as usize;
            if !matches!(image_format, 17..=19) || last < first {
                continue;
            }
            // (glyph, offset and length in CBDT, metrics from the index)
            let mut found: Vec<(u16, usize, usize)> = Vec::new();
            let mut index_metrics = None;
            match index_format {
                1 | 3 => {
                    let n = usize::from(last - first) + 1;
                    let mut offs = Vec::with_capacity(n + 1);
                    for _ in 0..=n {
                        offs.push(if index_format == 1 {
                            h.u32()? as usize
                        } else {
                            usize::from(h.u16()?)
                        });
                    }
                    for (i, w) in offs.windows(2).enumerate() {
                        if w[1] > w[0] {
                            found.push((first + i as u16, base + w[0], w[1] - w[0]));
                        }
                    }
                }
                2 | 5 => {
                    let size = h.u32()? as usize;
                    index_metrics = Some(metrics(&mut h, true)?);
                    let ids: Vec<u16> = if index_format == 2 {
                        (first..=last).collect()
                    } else {
                        let n = h.u32()?;
                        (0..n).map(|_| h.u16()).collect::<Result<_, _>>()?
                    };
                    for (i, g) in ids.into_iter().enumerate() {
                        found.push((g, base + i * size, size));
                    }
                }
                4 => {
                    let n = h.u32()? as usize;
                    let mut prev: Option<(u16, usize)> = None;
                    for _ in 0..=n {
                        let g = h.u16()?;
                        let off = usize::from(h.u16()?);
                        if let Some((pg, po)) = prev
                            && off > po
                        {
                            found.push((pg, base + po, off - po));
                        }
                        prev = Some((g, off));
                    }
                }
                _ => continue,
            }
            for (g, off, len) in found {
                let Some(slot) = glyphs.get_mut(usize::from(g)) else {
                    continue;
                };
                let mut d = Reader::at(cbdt, off)?;
                let m = match image_format {
                    17 => metrics(&mut d, false)?,
                    18 => metrics(&mut d, true)?,
                    _ => match index_metrics {
                        Some(m) => m,
                        None => continue,
                    },
                };
                let data_len = d.u32()?;
                let png = d.pos();
                if png + data_len as usize > (off + len).min(cbdt.len()) {
                    return Err(Error::Malformed("CBDT image beyond its glyph"));
                }
                let (height, width, bearing_x, bearing_y, advance) = m;
                *slot = Some(BitmapGlyph {
                    width,
                    height,
                    bearing_x,
                    bearing_y,
                    advance,
                    offset: png as u32,
                    len: data_len,
                });
            }
        }
        Ok(Some(ColorBitmaps { ppem, glyphs }))
    }

    /// Glyph `gid`'s image, if it has one.
    pub fn glyph(&self, gid: u16) -> Option<&BitmapGlyph> {
        self.glyphs.get(usize::from(gid))?.as_ref()
    }

    /// The PNG data of glyph `gid` in table `cbdt`.
    pub fn png<'a>(&self, cbdt: &'a [u8], gid: u16) -> Option<&'a [u8]> {
        let g = self.glyph(gid)?;
        cbdt.get(g.offset as usize..(g.offset + g.len) as usize)
    }

    /// The images' boxes in font units (`[xmin, ymin, xmax, ymax]`, the
    /// pixels scaled to `units_per_em` and rounded), by glyph id.
    pub fn bboxes(&self, units_per_em: u16) -> Vec<Option<[i16; 4]>> {
        let s = f64::from(units_per_em) / f64::from(self.ppem.max(1));
        let u = |px: i32| (f64::from(px) * s).round() as i16;
        self.glyphs
            .iter()
            .map(|g| {
                g.map(|g| {
                    let (x, y) = (i32::from(g.bearing_x), i32::from(g.bearing_y));
                    [
                        u(x),
                        u(y - i32::from(g.height)),
                        u(x + i32::from(g.width)),
                        u(y),
                    ]
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strike of 100 ppem with glyphs 1 and 2 (index format 1, image
    /// format 17).
    fn tables() -> (Vec<u8>, Vec<u8>) {
        let mut cbdt = vec![0, 3, 0, 0];
        let mut offs = Vec::new();
        for (h, w, by, png) in [(20u8, 10u8, 15i8, &b"PNG1"[..]), (8, 8, 8, b"P2")] {
            offs.push(cbdt.len() as u32 - 4);
            cbdt.extend_from_slice(&[h, w, 1, by as u8, 12]);
            cbdt.extend_from_slice(&(png.len() as u32).to_be_bytes());
            cbdt.extend_from_slice(png);
        }
        offs.push(cbdt.len() as u32 - 4);
        let mut cblc = vec![0, 3, 0, 0, 0, 0, 0, 1];
        let array = 8 + 48;
        let mut size = vec![0u8; 48];
        size[0..4].copy_from_slice(&(array as u32).to_be_bytes());
        size[8..12].copy_from_slice(&1u32.to_be_bytes());
        size[44] = 100;
        size[45] = 100;
        size[46] = 32;
        cblc.extend_from_slice(&size);
        cblc.extend_from_slice(&[0, 1, 0, 2, 0, 0, 0, 8]);
        cblc.extend_from_slice(&[0, 1, 0, 17, 0, 0, 0, 4]);
        for o in offs {
            cblc.extend_from_slice(&o.to_be_bytes());
        }
        (cblc, cbdt)
    }

    #[test]
    fn reads_png_glyphs() {
        let (cblc, cbdt) = tables();
        let b = ColorBitmaps::parse(&cblc, &cbdt, 3).unwrap().unwrap();
        assert_eq!(b.ppem, 100);
        assert!(b.glyph(0).is_none());
        let g = b.glyph(1).unwrap();
        assert_eq!(
            (g.width, g.height, g.bearing_x, g.bearing_y, g.advance),
            (10, 20, 1, 15, 12)
        );
        assert_eq!(b.png(&cbdt, 1), Some(&b"PNG1"[..]));
        assert_eq!(b.png(&cbdt, 2), Some(&b"P2"[..]));
        assert_eq!(b.bboxes(1000)[1], Some([10, -50, 110, 150]));
    }

    #[test]
    fn truncated_tables_are_errors() {
        let (cblc, cbdt) = tables();
        assert!(ColorBitmaps::parse(&cblc[..60], &cbdt, 3).is_err());
        assert!(ColorBitmaps::parse(&cblc, &cbdt[..10], 3).is_err());
    }
}
