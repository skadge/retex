//! The paint graphs of `COLR` version 1 (OpenType specification, "COLR",
//! version 1): gradients, transforms and compositions of glyph outlines.
//!
//! LuaTeX's HarfBuzz renderer does not draw them: a version 1 colour
//! glyph is drawn as its base glyph. In mode=harf its height and depth
//! are those of the paint graph's box, as HarfBuzz gives it (observed with
//! TeX Live 2025's lualatex): the glyph's clip box if the font has one,
//! otherwise the union of the boxes of the outlines it paints, each box's
//! corners transformed as the graph transforms them, the result rounded
//! down to font units. Fills (solid colours, gradients) add nothing.
//!
//! Outside the compatibility mode, retex draws them in colour, through
//! an SVG document of the graph ([`svg`]).

use crate::Error;
use crate::reader::Reader;

mod svg;

/// An affine transform `[xx, yx, xy, yy, dx, dy]`: a point `(x, y)` goes
/// to `(xx·x + xy·y + dx, yx·x + yy·y + dy)`.
type Affine = [f64; 6];

const IDENTITY: Affine = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m` after `t`: `t` applies first.
fn compose(m: &Affine, t: &Affine) -> Affine {
    [
        m[0] * t[0] + m[2] * t[1],
        m[1] * t[0] + m[3] * t[1],
        m[0] * t[2] + m[2] * t[3],
        m[1] * t[2] + m[3] * t[3],
        m[0] * t[4] + m[2] * t[5] + m[4],
        m[1] * t[4] + m[3] * t[5] + m[5],
    ]
}

/// `t` around the point `(cx, cy)`.
fn around(t: Affine, cx: f64, cy: f64) -> Affine {
    let to = [1.0, 0.0, 0.0, 1.0, cx, cy];
    let back = [1.0, 0.0, 0.0, 1.0, -cx, -cy];
    compose(&compose(&to, &t), &back)
}

/// The box of box `b`'s corners transformed by `m`.
fn transform_box(m: &Affine, b: [f64; 4]) -> [f64; 4] {
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for (x, y) in [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])] {
        let (tx, ty) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        out = [
            out[0].min(tx),
            out[1].min(ty),
            out[2].max(tx),
            out[3].max(ty),
        ];
    }
    out
}

fn union(a: Option<[f64; 4]>, b: Option<[f64; 4]>) -> Option<[f64; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
        (a, b) => a.or(b),
    }
}

/// How deeply paints may nest (a `PaintColrGlyph` cycle stops here).
const MAX_DEPTH: u32 = 64;

/// The version 1 part of a `COLR` table.
#[derive(Debug, Clone)]
pub struct PaintGraphs {
    data: Vec<u8>,
    /// Base glyphs and the positions of their paints, sorted.
    bases: Vec<(u16, usize)>,
    /// The positions of the layer list's paints.
    layers: Vec<usize>,
    /// Clip boxes: first and last glyph, box.
    clips: Vec<(u16, u16, [f64; 4])>,
    /// The first palette of `CPAL` (see [`PaintGraphs::with_palette`]).
    palette: Vec<[u8; 4]>,
}

/// Reads an `Offset24` and adds it to `base`.
fn offset24(r: &mut Reader<'_>, base: usize) -> Result<usize, Error> {
    let hi = usize::from(r.u8()?);
    let lo = usize::from(r.u16()?);
    Ok(base + (hi << 16 | lo))
}

impl PaintGraphs {
    /// Reads the base glyph list, layer list and clip list of a `COLR`
    /// table of version 1; `None` for version 0 or without base glyphs.
    pub fn parse(colr: &[u8]) -> Result<Option<Self>, Error> {
        let mut r = Reader::new(colr);
        if r.u16()? == 0 {
            return Ok(None);
        }
        r.skip(12)?;
        let base_list = r.u32()? as usize;
        let layer_list = r.u32()? as usize;
        let clip_list = r.u32()? as usize;
        if base_list == 0 {
            return Ok(None);
        }
        let mut b = Reader::at(colr, base_list)?;
        let n = b.u32()?;
        let mut bases = Vec::with_capacity((n as usize).min(colr.len() / 6));
        for _ in 0..n {
            let gid = b.u16()?;
            let at = base_list + b.u32()? as usize;
            bases.push((gid, at));
        }
        bases.sort_unstable_by_key(|b| b.0);
        let mut layers = Vec::new();
        if layer_list != 0 {
            let mut l = Reader::at(colr, layer_list)?;
            let n = l.u32()?;
            layers.reserve((n as usize).min(colr.len() / 4));
            for _ in 0..n {
                layers.push(layer_list + l.u32()? as usize);
            }
        }
        let mut clips = Vec::new();
        if clip_list != 0 {
            let mut c = Reader::at(colr, clip_list)?;
            let _format = c.u8()?;
            let n = c.u32()?;
            for _ in 0..n {
                let first = c.u16()?;
                let last = c.u16()?;
                let at = offset24(&mut c, clip_list)?;
                let mut b = Reader::at(colr, at)?;
                let _format = b.u8()?;
                let mut v = [0.0; 4];
                for x in &mut v {
                    *x = f64::from(b.u16()? as i16);
                }
                clips.push((first, last, v));
            }
        }
        Ok((!bases.is_empty()).then(|| PaintGraphs {
            data: colr.to_vec(),
            bases,
            layers,
            clips,
            palette: Vec::new(),
        }))
    }

    /// The same, with the first palette of table `CPAL` (without it, or
    /// if it cannot be read, every colour is black).
    pub fn with_palette(mut self, cpal: Option<&[u8]>) -> Self {
        self.palette = cpal
            .and_then(|c| crate::colr::first_palette(c).ok())
            .unwrap_or_default();
        self
    }

    /// The glyphs with a paint graph.
    pub fn base_glyphs(&self) -> impl Iterator<Item = u16> + '_ {
        self.bases.iter().map(|b| b.0)
    }

    /// Whether glyph `gid` has a paint graph.
    pub fn has_graph(&self, gid: u16) -> bool {
        self.base(gid).is_some()
    }

    fn base(&self, gid: u16) -> Option<usize> {
        let i = self.bases.binary_search_by_key(&gid, |b| b.0).ok()?;
        Some(self.bases[i].1)
    }

    fn clip(&self, gid: u16) -> Option<[f64; 4]> {
        self.clips
            .iter()
            .find(|c| (c.0..=c.1).contains(&gid))
            .map(|c| c.2)
    }

    /// The box of glyph `gid`'s paint graph in font units, rounded down
    /// (see the module's documentation), if it has one; `outline` gives
    /// the box of an outline glyph.
    pub fn bbox(&self, gid: u16, outline: &dyn Fn(u16) -> Option<[f64; 4]>) -> Option<[f64; 4]> {
        let b = match self.clip(gid) {
            Some(c) => Some(c),
            None => self
                .paint(self.base(gid)?, &IDENTITY, outline, 0)
                .ok()
                .flatten(),
        };
        // Rounded down after the rounding errors of the transforms (a skew
        // of 45° moves by tan(π/4) = 0.9999999999999999).
        b.map(|b| b.map(|v| ((v * 1e6).round() / 1e6).floor()))
    }

    /// The child and transform of a transform paint of format `format`
    /// (12 to 31), its fields read from `r` (the paint is at `at`).
    fn transform(
        &self,
        format: u8,
        r: &mut Reader<'_>,
        at: usize,
    ) -> Result<(usize, Affine), Error> {
        let d = &self.data;
        let f2 =
            |r: &mut Reader<'_>| -> Result<f64, Error> { Ok(f64::from(r.u16()? as i16) / 16384.0) };
        let fw = |r: &mut Reader<'_>| -> Result<f64, Error> { Ok(f64::from(r.u16()? as i16)) };
        let child = offset24(r, at)?;
        let t = match format {
            12 | 13 => {
                let mut a = Reader::at(d, offset24(r, at)?)?;
                let mut v = [0.0; 6];
                for x in &mut v {
                    *x = f64::from(a.u32()? as i32) / 65536.0;
                }
                v
            }
            14 | 15 => [1.0, 0.0, 0.0, 1.0, fw(r)?, fw(r)?],
            16 | 17 => {
                let (sx, sy) = (f2(r)?, f2(r)?);
                [sx, 0.0, 0.0, sy, 0.0, 0.0]
            }
            18 | 19 => {
                let (sx, sy) = (f2(r)?, f2(r)?);
                around([sx, 0.0, 0.0, sy, 0.0, 0.0], fw(r)?, fw(r)?)
            }
            20 | 21 => {
                let s = f2(r)?;
                [s, 0.0, 0.0, s, 0.0, 0.0]
            }
            22 | 23 => {
                let s = f2(r)?;
                around([s, 0.0, 0.0, s, 0.0, 0.0], fw(r)?, fw(r)?)
            }
            // Angles in half turns, counter-clockwise (observed:
            // a box rotated by 0.25 around its centre).
            24..=27 => {
                let a = f2(r)? * std::f64::consts::PI;
                let rot = [a.cos(), a.sin(), -a.sin(), a.cos(), 0.0, 0.0];
                if format >= 26 {
                    around(rot, fw(r)?, fw(r)?)
                } else {
                    rot
                }
            }
            // Skews: y grows by tan(ySkew)·x (observed); x by
            // -tan(xSkew)·y, as the specification has it.
            _ => {
                let x = (f2(r)? * std::f64::consts::PI).tan();
                let y = (f2(r)? * std::f64::consts::PI).tan();
                let skew = [1.0, y, -x, 1.0, 0.0, 0.0];
                if format >= 30 {
                    around(skew, fw(r)?, fw(r)?)
                } else {
                    skew
                }
            }
        };
        Ok((child, t))
    }

    /// The box of the paint at `at` under transform `m`.
    fn paint(
        &self,
        at: usize,
        m: &Affine,
        outline: &dyn Fn(u16) -> Option<[f64; 4]>,
        depth: u32,
    ) -> Result<Option<[f64; 4]>, Error> {
        if depth > MAX_DEPTH {
            return Ok(None);
        }
        let d = &self.data;
        let mut r = Reader::at(d, at)?;
        let format = r.u8()?;
        // Formats with a child paint and a transform of it (the variable
        // formats, one more, have the same fields first).
        let t = match format {
            1 => {
                let n = usize::from(r.u8()?);
                let first = r.u32()? as usize;
                let mut b = None;
                for k in first..first.saturating_add(n) {
                    if let Some(&p) = self.layers.get(k) {
                        b = union(b, self.paint(p, m, outline, depth + 1)?);
                    }
                }
                return Ok(b);
            }
            10 => {
                let _fill = offset24(&mut r, at)?;
                let gid = r.u16()?;
                return Ok(outline(gid).map(|b| transform_box(m, b)));
            }
            11 => {
                let gid = r.u16()?;
                if let Some(c) = self.clip(gid) {
                    return Ok(Some(transform_box(m, c)));
                }
                return match self.base(gid) {
                    Some(p) => self.paint(p, m, outline, depth + 1),
                    None => Ok(None),
                };
            }
            32 | 33 => {
                let source = offset24(&mut r, at)?;
                let _mode = r.u8()?;
                let backdrop = offset24(&mut r, at)?;
                let a = self.paint(source, m, outline, depth + 1)?;
                return Ok(union(a, self.paint(backdrop, m, outline, depth + 1)?));
            }
            12..=31 => self.transform(format, &mut r, at)?,
            // Fills: no box of their own.
            _ => return Ok(None),
        };
        let (child, t) = t;
        self.paint(child, &compose(m, &t), outline, depth + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `COLR` version 1 table: glyph 1 paints glyph 5 translated by
    /// (0, -200) in a solid colour, glyph 2 has a clip box, glyph 3 paints
    /// glyph 1's graph scaled by 0.5 around (400, 175), glyph 4 is a layer
    /// list of glyphs 5 and 6.
    fn table() -> Vec<u8> {
        let mut t = vec![0, 1, 0, 0];
        t.extend_from_slice(&[0; 10]); // v0 offsets and count
        let header = 34;
        // Paints, placed after the lists.
        let solid = vec![2, 0, 0, 0x40, 0];
        let glyph = |gid: u16| {
            let mut p = vec![10, 0, 0, 6];
            p.extend_from_slice(&gid.to_be_bytes());
            p
        };
        let mut paints: Vec<Vec<u8>> = Vec::new();
        // 0: translate(glyph 5)
        let mut tr = vec![14, 0, 0, 8];
        tr.extend_from_slice(&0i16.to_be_bytes());
        tr.extend_from_slice(&(-200i16).to_be_bytes());
        tr.extend(glyph(5));
        tr.extend(solid.clone());
        paints.push(tr);
        // 1: glyph 6 (glyph 2's paint, clipped)
        let mut g6 = glyph(6);
        g6.extend(solid.clone());
        paints.push(g6);
        // 2: scale around centre of PaintColrGlyph(1)
        let mut sc = vec![22, 0, 0, 10];
        sc.extend_from_slice(&8192i16.to_be_bytes());
        sc.extend_from_slice(&400i16.to_be_bytes());
        sc.extend_from_slice(&175i16.to_be_bytes());
        sc.extend_from_slice(&[11, 0, 1]);
        paints.push(sc);
        // 3: colr layers 0 and 1
        paints.push(vec![1, 2, 0, 0, 0, 0]);
        // 4, 5: the layers
        for g in [5u16, 6] {
            let mut p = glyph(g);
            p.extend(solid.clone());
            paints.push(p);
        }
        let base_list = header;
        let base_len = 4 + 6 * 6;
        let layer_list = base_list + base_len;
        let layer_len = 4 + 4 * 2;
        let clip_list = layer_list + layer_len;
        let clip_len = 1 + 4 + 7 + 9;
        let mut at = clip_list + clip_len;
        let mut pos = Vec::new();
        for p in &paints {
            pos.push(at);
            at += p.len();
        }
        for v in [base_list, layer_list, clip_list, 0, 0] {
            t.extend_from_slice(&(v as u32).to_be_bytes());
        }
        assert_eq!(t.len(), header);
        // Base glyph list: glyphs 1 to 4, and 8 and 9 with glyph 2's
        // paint; offsets from the list.
        t.extend_from_slice(&6u32.to_be_bytes());
        for (g, p) in [(1u16, 0usize), (2, 1), (3, 2), (4, 3), (8, 1), (9, 1)] {
            t.extend_from_slice(&g.to_be_bytes());
            t.extend_from_slice(&((pos[p] - base_list) as u32).to_be_bytes());
        }
        t.extend_from_slice(&2u32.to_be_bytes());
        for p in [4, 5] {
            t.extend_from_slice(&((pos[p] - layer_list) as u32).to_be_bytes());
        }
        // Clip list: glyph 2, box (0, -300, 800, 900).
        t.extend_from_slice(&[1, 0, 0, 0, 1, 0, 2, 0, 2, 0, 0, 12]);
        t.push(1);
        for v in [0i16, -300, 800, 900] {
            t.extend_from_slice(&v.to_be_bytes());
        }
        assert_eq!(t.len(), clip_list + clip_len);
        for p in paints {
            t.extend(p);
        }
        t
    }

    fn outline(gid: u16) -> Option<[f64; 4]> {
        match gid {
            5 => Some([100.0, 350.0, 700.0, 700.0]),
            6 => Some([100.0, 0.0, 700.0, 350.0]),
            _ => None,
        }
    }

    #[test]
    fn boxes_of_paint_graphs() {
        let g = PaintGraphs::parse(&table()).unwrap().unwrap();
        assert_eq!(g.base_glyphs().collect::<Vec<_>>(), [1, 2, 3, 4, 8, 9]);
        assert_eq!(g.bbox(1, &outline), Some([100.0, 150.0, 700.0, 500.0]));
        assert_eq!(g.bbox(2, &outline), Some([0.0, -300.0, 800.0, 900.0]));
        // Glyph 1's box (150 to 500) halved around y = 175.
        assert_eq!(g.bbox(3, &outline), Some([250.0, 162.0, 550.0, 337.0]));
        assert_eq!(g.bbox(4, &outline), Some([100.0, 0.0, 700.0, 700.0]));
        assert_eq!(g.bbox(7, &outline), None);
    }

    #[test]
    fn rotations_and_rounding_down() {
        // A box rotated by 45° around its centre (observed: 510 and -161).
        let m = around(
            {
                let a = std::f64::consts::FRAC_PI_4;
                [a.cos(), a.sin(), -a.sin(), a.cos(), 0.0, 0.0]
            },
            400.0,
            175.0,
        );
        let b = transform_box(&m, [100.0, 0.0, 700.0, 350.0]).map(f64::floor);
        assert_eq!((b[1], b[3]), (-161.0, 510.0));
    }

    #[test]
    fn truncated_tables_are_errors() {
        let t = table();
        assert!(PaintGraphs::parse(&t[..40]).is_err());
    }
}
