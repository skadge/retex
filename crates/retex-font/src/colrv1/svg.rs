//! A paint graph as an SVG document, to draw a version 1 colour glyph in
//! colour (LuaTeX draws its base glyph; this goes beyond it).
//!
//! The document follows the conventions of OpenType's SVG glyphs (font
//! units, y downwards, the glyph's origin at the origin). The graph is
//! drawn in a group that turns y upwards again, in font units:
//!
//! * glyph paints clip to the glyph's outline (`clipPath`), and the fills
//!   inside them are rectangles covering the clipped region;
//! * solid colours and linear and radial gradients become SVG fills and
//!   gradients (`userSpaceOnUse`, the extend mode as `spreadMethod`); the
//!   colour stops are mapped to the interval from 0 to 1, the gradient's
//!   geometry moved to match;
//! * sweep gradients, which SVG lacks, are drawn as wedges of 1°, each
//!   in the colour at its middle;
//! * transforms become `transform` attributes;
//! * compositions become isolated groups: the separable and
//!   non-separable blend modes as `mix-blend-mode`, the Porter-Duff
//!   modes with alpha masks (`mask-type="alpha"`), an inverted alpha
//!   drawn as white with the mask's shape in black. `PLUS` is drawn as
//!   source over backdrop.
//!
//! The text colour (palette index 0xFFFF) is black. Variations of
//! variable fonts are ignored (the default instance is drawn).

use std::fmt::Write as _;

use super::{Affine, MAX_DEPTH, PaintGraphs, offset24, transform_box};
use crate::Error;
use crate::reader::Reader;

/// A number for an attribute: at most 4 decimals, without trailing zeros.
fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// An sRGB colour and its opacity.
type Rgba = ([f64; 3], f64);

/// A colour stop: offset and colour.
type Stop = (f64, Rgba);

/// The inverse of `m`, if it has one.
fn invert(m: &Affine) -> Option<Affine> {
    let det = m[0] * m[3] - m[2] * m[1];
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    Some([
        m[3] / det,
        -m[1] / det,
        -m[2] / det,
        m[0] / det,
        (m[2] * m[5] - m[3] * m[4]) / det,
        (m[1] * m[4] - m[0] * m[5]) / det,
    ])
}

/// Box `b` grown by 1% of its size and one unit on each side, so that
/// rectangles filling it cover the edges of what clips them.
fn grown(b: [f64; 4]) -> [f64; 4] {
    let m = 0.01 * (b[2] - b[0]).max(b[3] - b[1]) + 1.0;
    [b[0] - m, b[1] - m, b[2] + m, b[3] + m]
}

/// `t` as the extend mode `extend` (0 pad, 1 repeat, 2 reflect) maps it
/// into the colour line's interval from `a` to `b`.
fn extended(t: f64, a: f64, b: f64, extend: u8) -> f64 {
    let w = b - a;
    if w <= 0.0 {
        return a;
    }
    match extend {
        1 => a + (t - a).rem_euclid(w),
        2 => {
            let k = ((t - a) / w).rem_euclid(2.0);
            a + if k > 1.0 { 2.0 - k } else { k } * w
        }
        _ => t.clamp(a, b),
    }
}

/// The colour of colour line `stops` (sorted) at `t` (inside them).
fn colour_at(stops: &[Stop], t: f64) -> Rgba {
    let Some(i) = stops.iter().position(|s| s.0 >= t) else {
        return stops.last().map_or(([0.0; 3], 1.0), |s| s.1);
    };
    if i == 0 || stops[i].0 <= stops[i - 1].0 {
        return stops[i].1;
    }
    let (s0, s1) = (stops[i - 1], stops[i]);
    let f = (t - s0.0) / (s1.0 - s0.0);
    let mix = |a: f64, b: f64| a + f * (b - a);
    (
        [
            mix(s0.1.0[0], s1.1.0[0]),
            mix(s0.1.0[1], s1.1.0[1]),
            mix(s0.1.0[2], s1.1.0[2]),
        ],
        mix(s0.1.1, s1.1.1),
    )
}

/// A colour as `#rrggbb`.
fn hex(c: [f64; 3]) -> String {
    let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

/// The SVG `mix-blend-mode` of composite modes 13 to 27.
fn blend_mode(mode: u8) -> Option<&'static str> {
    Some(match mode {
        13 => "screen",
        14 => "overlay",
        15 => "darken",
        16 => "lighten",
        17 => "color-dodge",
        18 => "color-burn",
        19 => "hard-light",
        20 => "soft-light",
        21 => "difference",
        22 => "exclusion",
        23 => "multiply",
        24 => "hue",
        25 => "saturation",
        26 => "color",
        27 => "luminosity",
        _ => return None,
    })
}

struct Writer<'a> {
    graphs: &'a PaintGraphs,
    outline: &'a dyn Fn(u16) -> Option<String>,
    bbox: &'a dyn Fn(u16) -> Option<[f64; 4]>,
    defs: String,
    ids: u32,
}

impl Writer<'_> {
    fn id(&mut self) -> String {
        self.ids += 1;
        format!("p{}", self.ids)
    }

    fn colour(&self, index: u16, alpha: f64) -> Rgba {
        let [r, g, b, a] = match index {
            0xFFFF => [0, 0, 0, 255],
            i => self
                .graphs
                .palette
                .get(usize::from(i))
                .copied()
                .unwrap_or([0, 0, 0, 255]),
        };
        let c = |v: u8| f64::from(v) / 255.0;
        ([c(r), c(g), c(b)], c(a) * alpha.clamp(0.0, 1.0))
    }

    /// The extend mode and the stops, sorted, of the colour line at `at`
    /// (with variation indices if `var`).
    fn colour_line(&self, at: usize, var: bool) -> Result<(u8, Vec<Stop>), Error> {
        let mut r = Reader::at(&self.graphs.data, at)?;
        let extend = r.u8()?;
        let n = r.u16()?;
        let mut stops = Vec::with_capacity(usize::from(n));
        for _ in 0..n {
            let offset = f64::from(r.u16()? as i16) / 16384.0;
            let index = r.u16()?;
            let alpha = f64::from(r.u16()? as i16) / 16384.0;
            if var {
                r.skip(4)?;
            }
            stops.push((offset, self.colour(index, alpha)));
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok((extend, stops))
    }

    /// A rectangle covering `region`, filled with `fill` (an attribute
    /// value) at opacity `alpha`.
    fn rect(&self, region: [f64; 4], fill: &str, alpha: f64, out: &mut String) {
        let r = grown(region);
        let _ = write!(
            out,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{fill}\"",
            num(r[0]),
            num(r[1]),
            num(r[2] - r[0]),
            num(r[3] - r[1])
        );
        if alpha < 1.0 {
            let _ = write!(out, " fill-opacity=\"{}\"", num(alpha));
        }
        out.push_str("/>");
    }

    /// The `<stop>` elements of `stops`, their offsets mapped from the
    /// interval from `a` to `b` to the one from 0 to 1.
    fn stop_elements(stops: &[Stop], a: f64, b: f64) -> String {
        let mut s = String::new();
        for &(o, (c, alpha)) in stops {
            let _ = write!(
                s,
                "<stop offset=\"{}\" stop-color=\"{}\"",
                num((o - a) / (b - a)),
                hex(c)
            );
            if alpha < 1.0 {
                let _ = write!(s, " stop-opacity=\"{}\"", num(alpha));
            }
            s.push_str("/>");
        }
        s
    }

    fn spread(extend: u8) -> &'static str {
        match extend {
            1 => "repeat",
            2 => "reflect",
            _ => "pad",
        }
    }

    /// Fills `region` with gradient `def` (its opening tag up to the
    /// stops) of `stops` from `a` to `b`, or with the one colour of a
    /// colour line without length.
    fn gradient(
        &mut self,
        def: &str,
        element: &str,
        stops: &[Stop],
        region: [f64; 4],
        out: &mut String,
    ) {
        let (a, b) = (stops[0].0, stops[stops.len() - 1].0);
        if b - a < 1e-9 {
            let (c, alpha) = stops[stops.len() - 1].1;
            return self.rect(region, &hex(c), alpha, out);
        }
        let id = self.id();
        let _ = write!(
            self.defs,
            "<{element} id=\"{id}\" gradientUnits=\"userSpaceOnUse\" {def}>{}</{element}>",
            Self::stop_elements(stops, a, b)
        );
        self.rect(region, &format!("url(#{id})"), 1.0, out);
    }

    /// Writes the paint at `at` into `out`, `region` (in the paint's
    /// coordinates) covering what it may draw.
    fn paint(
        &mut self,
        at: usize,
        region: [f64; 4],
        depth: u32,
        out: &mut String,
    ) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Ok(());
        }
        let graphs = self.graphs;
        let mut r = Reader::at(&graphs.data, at)?;
        let format = r.u8()?;
        let fw = |r: &mut Reader<'_>| -> Result<f64, Error> { Ok(f64::from(r.u16()? as i16)) };
        let uw = |r: &mut Reader<'_>| -> Result<f64, Error> { Ok(f64::from(r.u16()?)) };
        let f2 =
            |r: &mut Reader<'_>| -> Result<f64, Error> { Ok(f64::from(r.u16()? as i16) / 16384.0) };
        match format {
            1 => {
                let n = usize::from(r.u8()?);
                let first = r.u32()? as usize;
                for k in first..first.saturating_add(n) {
                    if let Some(&p) = graphs.layers.get(k) {
                        self.paint(p, region, depth + 1, out)?;
                    }
                }
            }
            2 | 3 => {
                let index = r.u16()?;
                let alpha = f2(&mut r)?;
                let (c, alpha) = self.colour(index, alpha);
                self.rect(region, &hex(c), alpha, out);
            }
            4 | 5 => {
                let (extend, stops) = self.colour_line(offset24(&mut r, at)?, format == 5)?;
                let p: Vec<f64> = (0..6).map(|_| fw(&mut r)).collect::<Result<_, _>>()?;
                if stops.is_empty() {
                    return Ok(());
                }
                // The gradient runs from p0 along p0p1, its lines of equal
                // colour parallel to p0p2: from p0 to p1 projected on the
                // normal of p0p2.
                let (dx, dy) = (p[2] - p[0], p[3] - p[1]);
                let (nx, ny) = (-(p[5] - p[1]), p[4] - p[0]);
                let nn = nx * nx + ny * ny;
                if nn < 1e-9 || dx * dx + dy * dy < 1e-9 {
                    return Ok(());
                }
                let k = (dx * nx + dy * ny) / nn;
                let (ex, ey) = (k * nx, k * ny);
                if ex * ex + ey * ey < 1e-9 {
                    return Ok(());
                }
                let (a, b) = (stops[0].0, stops[stops.len() - 1].0);
                let def = format!(
                    "x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" spreadMethod=\"{}\"",
                    num(p[0] + a * ex),
                    num(p[1] + a * ey),
                    num(p[0] + b * ex),
                    num(p[1] + b * ey),
                    Self::spread(extend)
                );
                self.gradient(&def, "linearGradient", &stops, region, out);
            }
            6 | 7 => {
                let (extend, stops) = self.colour_line(offset24(&mut r, at)?, format == 7)?;
                let (x0, y0, r0) = (fw(&mut r)?, fw(&mut r)?, uw(&mut r)?);
                let (x1, y1, r1) = (fw(&mut r)?, fw(&mut r)?, uw(&mut r)?);
                if stops.is_empty() {
                    return Ok(());
                }
                let (a, b) = (stops[0].0, stops[stops.len() - 1].0);
                let at = |t: f64| (x0 + t * (x1 - x0), y0 + t * (y1 - y0), r0 + t * (r1 - r0));
                let (fx, fy, fr) = at(a);
                let (cx, cy, cr) = at(b);
                let def = format!(
                    "cx=\"{}\" cy=\"{}\" r=\"{}\" fx=\"{}\" fy=\"{}\" fr=\"{}\" spreadMethod=\"{}\"",
                    num(cx),
                    num(cy),
                    num(cr.max(0.0)),
                    num(fx),
                    num(fy),
                    num(fr.max(0.0)),
                    Self::spread(extend)
                );
                self.gradient(&def, "radialGradient", &stops, region, out);
            }
            8 | 9 => {
                let (extend, stops) = self.colour_line(offset24(&mut r, at)?, format == 9)?;
                let (cx, cy) = (fw(&mut r)?, fw(&mut r)?);
                let start = f2(&mut r)? * 180.0;
                let end = f2(&mut r)? * 180.0;
                if stops.is_empty() || (end - start).abs() < 1e-9 {
                    return Ok(());
                }
                self.sweep(cx, cy, start, end, extend, &stops, region, out);
            }
            10 => {
                let child = offset24(&mut r, at)?;
                let gid = r.u16()?;
                let (Some(d), Some(b)) = ((self.outline)(gid), (self.bbox)(gid)) else {
                    return Ok(());
                };
                let id = self.id();
                let _ = write!(
                    self.defs,
                    "<clipPath id=\"{id}\"><path d=\"{d}\"/></clipPath>"
                );
                let _ = write!(out, "<g clip-path=\"url(#{id})\">");
                self.paint(child, b, depth + 1, out)?;
                out.push_str("</g>");
            }
            11 => {
                let gid = r.u16()?;
                if let Some(p) = graphs.base(gid) {
                    self.clipped(gid, p, Some(region), depth + 1, out)?;
                }
            }
            12..=31 => {
                let (child, t) = graphs.transform(format, &mut r, at)?;
                let Some(inv) = invert(&t) else {
                    return Ok(());
                };
                let _ = write!(
                    out,
                    "<g transform=\"matrix({} {} {} {} {} {})\">",
                    t[0], t[1], t[2], t[3], t[4], t[5]
                );
                self.paint(child, transform_box(&inv, region), depth + 1, out)?;
                out.push_str("</g>");
            }
            32 => {
                let source = offset24(&mut r, at)?;
                let mode = r.u8()?;
                let backdrop = offset24(&mut r, at)?;
                let mut s = String::new();
                self.paint(source, region, depth + 1, &mut s)?;
                let mut b = String::new();
                self.paint(backdrop, region, depth + 1, &mut b)?;
                self.composite(&s, mode, &b, region, out);
            }
            _ => {}
        }
        Ok(())
    }

    /// Paint `at` of base glyph `gid`, inside the glyph's clip box if it
    /// has one; `region` covers what it may draw (the clip box if
    /// `None`).
    fn clipped(
        &mut self,
        gid: u16,
        at: usize,
        region: Option<[f64; 4]>,
        depth: u32,
        out: &mut String,
    ) -> Result<(), Error> {
        let Some(c) = self.graphs.clip(gid) else {
            return match region {
                Some(r) => self.paint(at, r, depth, out),
                None => Ok(()),
            };
        };
        let id = self.id();
        let _ = write!(
            self.defs,
            "<clipPath id=\"{id}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>",
            num(c[0]),
            num(c[1]),
            num(c[2] - c[0]),
            num(c[3] - c[1])
        );
        let _ = write!(out, "<g clip-path=\"url(#{id})\">");
        self.paint(at, c, depth, out)?;
        out.push_str("</g>");
        Ok(())
    }

    /// A sweep gradient around (`cx`, `cy`) from angle `start` to `end`
    /// (degrees, counter-clockwise), as wedges of 1°.
    #[allow(clippy::too_many_arguments)]
    fn sweep(
        &mut self,
        cx: f64,
        cy: f64,
        start: f64,
        end: f64,
        extend: u8,
        stops: &[Stop],
        region: [f64; 4],
        out: &mut String,
    ) {
        let g = grown(region);
        let far = [(g[0], g[1]), (g[2], g[1]), (g[0], g[3]), (g[2], g[3])]
            .iter()
            .map(|&(x, y)| (x - cx).hypot(y - cy))
            .fold(0.0, f64::max);
        // A wedge's outer edge is a chord: the radius grows to keep the
        // region inside it.
        let radius = far / (0.5f64.to_radians()).cos() + 1.0;
        let (a, b) = (stops[0].0, stops[stops.len() - 1].0);
        // Neighbouring wedges overlap a little where that cannot show
        // (opaque colours), against the seams of antialiasing.
        let opaque = stops.iter().all(|s| s.1.1 >= 1.0);
        let overlap = if opaque { 0.3 } else { 0.0 };
        out.push_str("<g>");
        for i in 0..360 {
            let mid = f64::from(i) + 0.5;
            let t = extended((mid - start) / (end - start), a, b, extend);
            let (c, alpha) = colour_at(stops, t);
            let p = |deg: f64| {
                let r = deg.to_radians();
                (cx + radius * r.cos(), cy + radius * r.sin())
            };
            let (p0, p1) = (p(f64::from(i)), p(f64::from(i + 1) + overlap));
            let _ = write!(
                out,
                "<path d=\"M{} {}L{} {}L{} {}Z\" fill=\"{}\"",
                num(cx),
                num(cy),
                num(p0.0),
                num(p0.1),
                num(p1.0),
                num(p1.1),
                hex(c)
            );
            if alpha < 1.0 {
                let _ = write!(out, " fill-opacity=\"{}\"", num(alpha));
            }
            out.push_str("/>");
        }
        out.push_str("</g>");
    }

    /// An alpha mask of `content`, its id.
    fn alpha_mask(&mut self, content: &str, region: [f64; 4]) -> String {
        let id = self.id();
        let r = grown(region);
        let _ = write!(
            self.defs,
            "<mask id=\"{id}\" mask-type=\"alpha\" maskUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\">{content}</mask>",
            num(r[0]),
            num(r[1]),
            num(r[2] - r[0]),
            num(r[3] - r[1])
        );
        id
    }

    /// A mask of the inverse of `content`'s alpha, its id: white, and
    /// black through the alpha mask of `content`.
    fn inverse_mask(&mut self, content: &str, region: [f64; 4]) -> String {
        let alpha = self.alpha_mask(content, region);
        let mut inner = String::new();
        self.rect(region, "#ffffff", 1.0, &mut inner);
        let _ = write!(inner, "<g mask=\"url(#{alpha})\">");
        self.rect(region, "#000000", 1.0, &mut inner);
        inner.push_str("</g>");
        let id = self.id();
        let r = grown(region);
        let _ = write!(
            self.defs,
            "<mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\">{inner}</mask>",
            num(r[0]),
            num(r[1]),
            num(r[2] - r[0]),
            num(r[3] - r[1])
        );
        id
    }

    /// Source `s` composed onto backdrop `b` with composite mode `mode`.
    fn composite(&mut self, s: &str, mode: u8, b: &str, region: [f64; 4], out: &mut String) {
        let masked = |m: &str, c: &str| format!("<g mask=\"url(#{m})\">{c}</g>");
        let body = match mode {
            0 => String::new(),
            1 => s.to_owned(),
            2 => b.to_owned(),
            4 => format!("{s}{b}"),
            5 => masked(&self.alpha_mask(b, region), s),
            6 => masked(&self.alpha_mask(s, region), b),
            7 => masked(&self.inverse_mask(b, region), s),
            8 => masked(&self.inverse_mask(s, region), b),
            9 => masked(&self.alpha_mask(b, region), &format!("{b}{s}")),
            10 => masked(&self.alpha_mask(s, region), &format!("{s}{b}")),
            11 => {
                let a = masked(&self.inverse_mask(b, region), s);
                a + &masked(&self.inverse_mask(s, region), b)
            }
            m => match blend_mode(m) {
                Some(name) => format!("{b}<g style=\"mix-blend-mode:{name}\">{s}</g>"),
                // 3 (source over), 12 (plus) and unknown modes.
                None => format!("{b}{s}"),
            },
        };
        let _ = write!(out, "<g style=\"isolation:isolate\">{body}</g>");
    }
}

impl PaintGraphs {
    /// Glyph `gid`'s paint graph as an SVG document (see the module
    /// [`svg`](self)), if it has one that draws something; `outline`
    /// gives an outline glyph's path data (`d`, font units, y upwards)
    /// and `bbox` its box.
    pub fn svg(
        &self,
        gid: u16,
        outline: &dyn Fn(u16) -> Option<String>,
        bbox: &dyn Fn(u16) -> Option<[f64; 4]>,
    ) -> Option<String> {
        let at = self.base(gid)?;
        let region = match self.clip(gid) {
            Some(c) => c,
            None => self.paint(at, &super::IDENTITY, bbox, 0).ok().flatten()?,
        };
        let mut w = Writer {
            graphs: self,
            outline,
            bbox,
            defs: String::new(),
            ids: 0,
        };
        let mut body = String::new();
        w.clipped(gid, at, Some(region), 0, &mut body).ok()?;
        Some(format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><defs>{}</defs><g transform=\"scale(1 -1)\">{body}</g></svg>",
            w.defs
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colrv1::around;

    #[test]
    fn extend_modes() {
        assert_eq!(extended(1.5, 0.0, 1.0, 0), 1.0);
        assert_eq!(extended(1.25, 0.0, 1.0, 1), 0.25);
        assert_eq!(extended(1.25, 0.0, 1.0, 2), 0.75);
        assert_eq!(extended(-0.25, 0.0, 1.0, 2), 0.25);
    }

    #[test]
    fn colours_between_stops() {
        let stops = [(0.0, ([1.0, 0.0, 0.0], 1.0)), (1.0, ([0.0, 0.0, 1.0], 0.5))];
        assert_eq!(colour_at(&stops, 0.5), ([0.5, 0.0, 0.5], 0.75));
        assert_eq!(colour_at(&stops, 0.0).0, [1.0, 0.0, 0.0]);
        assert_eq!(colour_at(&stops, 1.0).0, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn inverses() {
        let m = around([0.0, 1.0, -1.0, 0.0, 0.0, 0.0], 10.0, 20.0);
        let i = invert(&m).unwrap();
        let p = transform_box(&i, transform_box(&m, [1.0, 2.0, 3.0, 5.0]));
        for (a, b) in p.iter().zip([1.0, 2.0, 3.0, 5.0]) {
            assert!((a - b).abs() < 1e-9);
        }
        assert!(invert(&[0.0, 0.0, 0.0, 0.0, 1.0, 1.0]).is_none());
    }
}
