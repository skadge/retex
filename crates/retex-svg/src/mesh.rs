//! Gouraud-shaded triangle meshes: free-form (shading type 4) and
//! lattice-form (type 5) meshes of the PDF specification (ISO 32000-1,
//! 8.7.4.5.5 and 8.7.4.5.6). SVG has no such paint: each triangle is
//! drawn as small flat triangles, as many as its colours need, the
//! colour of each sampled at its centre.
//!
//! The stream holds vertices, each a flag (type 4 only), two coordinates
//! and the colour components (one parametric value `t` when the shading
//! has a function), packed as unsigned integers of `BitsPerFlag`,
//! `BitsPerCoordinate` and `BitsPerComponent` bits mapped linearly
//! through the `Decode` ranges; each vertex starts at a byte boundary.
//! In a type 4 mesh, flag 0 starts a new triangle (two more vertices
//! follow, their flags ignored), flag 1 makes a triangle of the previous
//! triangle's second and third vertices and the new one, flag 2 of its
//! first and third. A type 5 mesh is rows of `VerticesPerRow` vertices,
//! each pair of neighbouring rows making two triangles per column.

use std::fmt::Write as _;

/// How the vertices of a mesh are packed.
pub struct Layout {
    /// Shading type: 4 (free form) or 5 (lattice).
    pub kind: i64,
    /// `BitsPerCoordinate`.
    pub coord_bits: u32,
    /// `BitsPerComponent`.
    pub comp_bits: u32,
    /// `BitsPerFlag` (type 4).
    pub flag_bits: u32,
    /// `Decode`: x, y and each component's range.
    pub decode: Vec<f64>,
    /// The number of colour components of a vertex (1 with a function).
    pub comps: usize,
    /// `VerticesPerRow` (type 5).
    pub per_row: usize,
}

/// A vertex: its position in shading space, and its colour components.
pub type Vertex = ([f64; 2], Vec<f64>);

/// The most flat triangles a mesh is drawn with.
const MAX_PIECES: usize = 40_000;

/// Reads bits from the most significant on.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn read(&mut self, n: u32) -> Option<u64> {
        let mut v = 0u64;
        for _ in 0..n {
            let byte = *self.data.get(self.pos / 8)?;
            v = v << 1 | u64::from(byte >> (7 - self.pos % 8) & 1);
            self.pos += 1;
        }
        Some(v)
    }

    fn align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }
}

impl Layout {
    /// A value of `bits` bits mapped to the range `k` of `Decode`.
    fn decode(&self, v: u64, bits: u32, k: usize) -> f64 {
        let lo = self.decode.get(2 * k).copied().unwrap_or(0.0);
        let hi = self.decode.get(2 * k + 1).copied().unwrap_or(1.0);
        let max = ((1u128 << bits) - 1) as f64;
        lo + v as f64 * (hi - lo) / max
    }

    fn valid(&self) -> bool {
        let ok = |b: u32| (1..=32).contains(&b);
        ok(self.coord_bits)
            && ok(self.comp_bits)
            && self.comp_bits <= 16
            && (self.kind == 5 || ok(self.flag_bits))
            && self.decode.len() >= 4 + 2 * self.comps
            && self.comps > 0
    }

    /// The next vertex and its flag, `None` at the end of the data.
    fn vertex(&self, r: &mut Bits) -> Option<(u64, Vertex)> {
        let flag = if self.kind == 4 {
            r.read(self.flag_bits)?
        } else {
            0
        };
        let x = self.decode(r.read(self.coord_bits)?, self.coord_bits, 0);
        let y = self.decode(r.read(self.coord_bits)?, self.coord_bits, 1);
        let mut c = Vec::with_capacity(self.comps);
        for k in 0..self.comps {
            c.push(self.decode(r.read(self.comp_bits)?, self.comp_bits, k + 2));
        }
        r.align();
        Some((flag, ([x, y], c)))
    }
}

/// The triangles of the mesh `data` (empty if its layout is invalid).
pub fn triangles(data: &[u8], layout: &Layout) -> Vec<[Vertex; 3]> {
    let mut out = Vec::new();
    if !layout.valid() {
        return out;
    }
    let mut r = Bits { data, pos: 0 };
    if layout.kind == 5 {
        let w = layout.per_row;
        if w < 2 {
            return out;
        }
        let mut prev: Vec<Vertex> = Vec::new();
        'rows: loop {
            let mut row = Vec::with_capacity(w);
            for _ in 0..w {
                match layout.vertex(&mut r) {
                    Some((_, v)) => row.push(v),
                    None => break 'rows,
                }
            }
            if !prev.is_empty() {
                for j in 0..w - 1 {
                    let (a, b) = (&prev[j], &prev[j + 1]);
                    let (c, d) = (&row[j], &row[j + 1]);
                    out.push([a.clone(), b.clone(), c.clone()]);
                    out.push([b.clone(), d.clone(), c.clone()]);
                }
            }
            prev = row;
        }
        return out;
    }
    while let Some((flag, v)) = layout.vertex(&mut r) {
        let tri = match (flag, out.last()) {
            (1, Some([_, b, c])) => [b.clone(), c.clone(), v],
            (2, Some([a, _, c])) => [a.clone(), c.clone(), v],
            _ => {
                let Some((_, v1)) = layout.vertex(&mut r) else {
                    break;
                };
                let Some((_, v2)) = layout.vertex(&mut r) else {
                    break;
                };
                [v, v1, v2]
            }
        };
        out.push(tri);
    }
    out
}

/// The triangles as SVG paths of flat colours (`color`: components to
/// sRGB), in shading space.
pub fn paths(tris: &[[Vertex; 3]], color: &dyn Fn(&[f64]) -> [f64; 3]) -> String {
    // Pieces per edge, from how much the colour changes across each
    // triangle (steps of about 5/255), within the budget.
    let mut steps: Vec<f64> = tris
        .iter()
        .map(|t| {
            let c = [color(&t[0].1), color(&t[1].1), color(&t[2].1)];
            let d = (0..3)
                .map(|k| {
                    let (lo, hi) = c
                        .iter()
                        .fold((1.0f64, 0.0f64), |(lo, hi), c| (lo.min(c[k]), hi.max(c[k])));
                    hi - lo
                })
                .fold(0.0, f64::max);
            (d * 255.0 / 5.0).ceil().clamp(1.0, 16.0)
        })
        .collect();
    let total: f64 = steps.iter().map(|s| s * s).sum();
    if total > MAX_PIECES as f64 {
        let k = (MAX_PIECES as f64 / total).sqrt();
        for s in &mut steps {
            *s = (*s * k).floor().max(1.0);
        }
    }
    let mut out = String::new();
    let mut comps = Vec::new();
    for (t, &s) in tris.iter().zip(&steps) {
        let s = s as usize;
        let at = |i: f64, j: f64| {
            let (u, v) = (i / s as f64, j / s as f64);
            let p =
                |k: usize| t[0].0[k] + u * (t[1].0[k] - t[0].0[k]) + v * (t[2].0[k] - t[0].0[k]);
            (p(0), p(1))
        };
        let mut piece = |pts: [(f64, f64); 3], centre: (f64, f64), out: &mut String| {
            let (u, v) = (centre.0 / s as f64, centre.1 / s as f64);
            comps.clear();
            for k in 0..t[0].1.len() {
                let c0 = t[0].1[k];
                let c1 = t[1].1.get(k).copied().unwrap_or(c0);
                let c2 = t[2].1.get(k).copied().unwrap_or(c0);
                comps.push(c0 + u * (c1 - c0) + v * (c2 - c0));
            }
            let _ = writeln!(
                out,
                "<path d=\"M{} {}L{} {}L{} {}Z\" fill=\"{}\"/>",
                crate::n(pts[0].0),
                crate::n(pts[0].1),
                crate::n(pts[1].0),
                crate::n(pts[1].1),
                crate::n(pts[2].0),
                crate::n(pts[2].1),
                crate::color::hex(color(&comps))
            );
        };
        for i in 0..s {
            for j in 0..s - i {
                let (fi, fj) = (i as f64, j as f64);
                piece(
                    [at(fi, fj), at(fi + 1.0, fj), at(fi, fj + 1.0)],
                    (fi + 1.0 / 3.0, fj + 1.0 / 3.0),
                    &mut out,
                );
                if i + j + 1 < s {
                    piece(
                        [at(fi + 1.0, fj), at(fi + 1.0, fj + 1.0), at(fi, fj + 1.0)],
                        (fi + 2.0 / 3.0, fj + 2.0 / 3.0),
                        &mut out,
                    );
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(kind: i64) -> Layout {
        Layout {
            kind,
            coord_bits: 8,
            comp_bits: 8,
            flag_bits: 8,
            decode: vec![0.0, 255.0, 0.0, 255.0, 0.0, 1.0],
            comps: 1,
            per_row: 2,
        }
    }

    #[test]
    fn free_form() {
        // A triangle, then one more on its last edge (flag 1) and one on
        // the first and third vertices of that one (flag 2).
        let data = [
            0, 0, 0, 0, 0, 10, 0, 255, 0, 0, 10, 0, //
            1, 10, 10, 255, //
            2, 20, 20, 0,
        ];
        let t = triangles(&data, &layout(4));
        assert_eq!(t.len(), 3);
        assert_eq!(t[0][1].0, [10.0, 0.0]);
        assert_eq!(t[0][1].1, vec![1.0]);
        assert_eq!(t[1][0].0, [10.0, 0.0]);
        assert_eq!(t[1][2].0, [10.0, 10.0]);
        assert_eq!(t[2][0].0, [10.0, 0.0]);
        assert_eq!(t[2][1].0, [10.0, 10.0]);
        assert_eq!(t[2][2].0, [20.0, 20.0]);
    }

    #[test]
    fn lattice() {
        // Two rows of two vertices: one square, two triangles; a third,
        // incomplete row is left out.
        let data = [0, 0, 0, 10, 0, 255, 0, 10, 0, 10, 10, 255, 5];
        let t = triangles(&data, &layout(5));
        assert_eq!(t.len(), 2);
        assert_eq!(t[1][1].0, [10.0, 10.0]);
    }

    #[test]
    fn flat_pieces() {
        let t = triangles(&[0, 0, 0, 0, 0, 10, 0, 255, 0, 0, 10, 0], &layout(4));
        // From black to white: many pieces; a flat colour: one.
        let grey = |c: &[f64]| [c[0]; 3];
        let svg = paths(&t, &grey);
        assert_eq!(svg.matches("<path").count(), 16 * 16);
        let flat = paths(&t, &|_| [0.5; 3]);
        assert_eq!(flat.matches("<path").count(), 1);
        assert!(flat.contains("fill=\"#808080\""), "{flat}");
        assert!(triangles(&[1, 2], &layout(4)).is_empty());
    }
}
