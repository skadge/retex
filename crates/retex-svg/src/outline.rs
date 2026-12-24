//! Glyph outlines as SVG path data: TrueType `glyf` glyphs and Type 1
//! charstrings (CFF glyphs come from `retex-font`).

use std::fmt::Write as _;

use retex_font::cff::charstring::OutlineSink;
use retex_pdf_reader::matrix;

/// Path data being built, in glyph units.
#[derive(Default)]
pub struct PathData {
    /// The `d` attribute.
    pub d: String,
    open: bool,
}

/// A number with at most two decimals, no trailing zeros.
pub fn n2(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

impl PathData {
    fn close(&mut self) {
        if self.open {
            self.d.push('Z');
            self.open = false;
        }
    }

    /// Closes the last contour.
    pub fn finish(mut self) -> String {
        self.close();
        self.d
    }
}

impl OutlineSink for PathData {
    fn move_to(&mut self, x: f64, y: f64) {
        self.close();
        let _ = write!(self.d, "M{} {}", n2(x), n2(y));
        self.open = true;
    }

    fn line_to(&mut self, x: f64, y: f64) {
        let _ = write!(self.d, "L{} {}", n2(x), n2(y));
    }

    fn curve_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64) {
        let _ = write!(
            self.d,
            "C{} {} {} {} {} {}",
            n2(x1),
            n2(y1),
            n2(x2),
            n2(y2),
            n2(x),
            n2(y)
        );
    }
}

/// A TrueType font program: its `glyf` outlines.
pub struct TrueType {
    data: Vec<u8>,
    loca: Vec<u32>,
    glyf: (usize, usize),
    /// Units per em.
    pub upem: f64,
    /// The `cmap` subtables: (platform, encoding) and code to glyph.
    pub cmaps: Vec<((u16, u16), std::collections::HashMap<u32, u16>)>,
}

fn u16_at(d: &[u8], i: usize) -> Option<u16> {
    d.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn i16_at(d: &[u8], i: usize) -> Option<i16> {
    u16_at(d, i).map(|v| v as i16)
}

fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

impl TrueType {
    /// Reads a TrueType font file (the first font of a collection).
    pub fn parse(data: Vec<u8>) -> Option<TrueType> {
        Self::parse_font(data, 0)
    }

    /// Reads font `index` of a TrueType font file or collection.
    pub fn parse_font(data: Vec<u8>, index: u32) -> Option<TrueType> {
        let mut dir = 0usize;
        if data.starts_with(b"ttcf") {
            dir = u32_at(&data, 12 + 4 * index as usize)? as usize;
        }
        let n = u16_at(&data, dir + 4)? as usize;
        let mut tables = std::collections::HashMap::new();
        for t in 0..n {
            let rec = dir + 12 + 16 * t;
            let tag: [u8; 4] = data.get(rec..rec + 4)?.try_into().ok()?;
            let off = u32_at(&data, rec + 8)? as usize;
            let len = u32_at(&data, rec + 12)? as usize;
            tables.insert(tag, (off, len));
        }
        let (head, _) = *tables.get(b"head")?;
        let upem = f64::from(u16_at(&data, head + 18)?.max(1));
        let long = i16_at(&data, head + 50)? != 0;
        let (maxp, _) = *tables.get(b"maxp")?;
        let num_glyphs = u16_at(&data, maxp + 4)? as usize;
        let (loca_off, _) = *tables.get(b"loca")?;
        let mut loca = Vec::with_capacity(num_glyphs + 1);
        for g in 0..=num_glyphs {
            loca.push(if long {
                u32_at(&data, loca_off + 4 * g)?
            } else {
                u32::from(u16_at(&data, loca_off + 2 * g)?) * 2
            });
        }
        let glyf = *tables.get(b"glyf")?;
        let mut cmaps = Vec::new();
        if let Some(&(cmap, _)) = tables.get(b"cmap") {
            let count = u16_at(&data, cmap + 2).unwrap_or(0) as usize;
            for i in 0..count {
                let rec = cmap + 4 + 8 * i;
                let (Some(p), Some(e), Some(off)) = (
                    u16_at(&data, rec),
                    u16_at(&data, rec + 2),
                    u32_at(&data, rec + 4),
                ) else {
                    continue;
                };
                if let Some(m) = read_cmap(&data, cmap + off as usize) {
                    cmaps.push(((p, e), m));
                }
            }
        }
        Some(TrueType {
            data,
            loca,
            glyf,
            upem,
            cmaps,
        })
    }

    /// The outline of glyph `gid`, in font units.
    pub fn outline(&self, gid: u16) -> String {
        let mut p = PathData::default();
        self.draw(gid, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &mut p, 0);
        p.finish()
    }

    fn glyph(&self, gid: u16) -> Option<&[u8]> {
        let a = *self.loca.get(gid as usize)? as usize;
        let b = *self.loca.get(gid as usize + 1)? as usize;
        if b <= a {
            return None;
        }
        let (off, len) = self.glyf;
        if b > len {
            return None;
        }
        self.data.get(off + a..off + b)
    }

    fn draw(&self, gid: u16, m: [f64; 6], out: &mut PathData, depth: u32) -> Option<()> {
        if depth > 8 {
            return None;
        }
        let g = self.glyph(gid)?;
        let contours = i16_at(g, 0)?;
        let tx = |x: f64, y: f64| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        if contours >= 0 {
            let nc = contours as usize;
            let mut ends = Vec::with_capacity(nc);
            for i in 0..nc {
                ends.push(u16_at(g, 10 + 2 * i)? as usize);
            }
            let npts = ends.last().map_or(0, |e| e + 1);
            let ins = u16_at(g, 10 + 2 * nc)? as usize;
            let mut i = 12 + 2 * nc + ins;
            let mut flags = Vec::with_capacity(npts);
            while flags.len() < npts {
                let f = *g.get(i)?;
                i += 1;
                flags.push(f);
                if f & 8 != 0 {
                    let r = *g.get(i)?;
                    i += 1;
                    for _ in 0..r {
                        flags.push(f);
                    }
                }
            }
            flags.truncate(npts);
            let mut coord = |short: u8, same: u8| -> Option<Vec<f64>> {
                let mut v = Vec::with_capacity(npts);
                let mut cur = 0i32;
                for &f in &flags {
                    if f & short != 0 {
                        let d = i32::from(*g.get(i)?);
                        i += 1;
                        cur += if f & same != 0 { d } else { -d };
                    } else if f & same == 0 {
                        cur += i32::from(i16_at(g, i)?);
                        i += 2;
                    }
                    v.push(f64::from(cur));
                }
                Some(v)
            };
            let xs = coord(2, 16)?;
            let ys = coord(4, 32)?;
            let mut start = 0;
            for &end in &ends {
                // Ends that decrease leave points without coordinates.
                if end >= npts {
                    return None;
                }
                let pts: Vec<(f64, f64, bool)> = (start..=end)
                    .map(|k| {
                        let (x, y) = tx(xs[k], ys[k]);
                        (x, y, flags[k] & 1 != 0)
                    })
                    .collect();
                start = end + 1;
                quad_contour(&pts, out);
            }
        } else {
            // A composite glyph.
            let mut i = 10;
            loop {
                let flags = u16_at(g, i)?;
                let comp = u16_at(g, i + 2)?;
                i += 4;
                let (dx, dy) = if flags & 1 != 0 {
                    let r = (f64::from(i16_at(g, i)?), f64::from(i16_at(g, i + 2)?));
                    i += 4;
                    r
                } else {
                    let r = (f64::from(*g.get(i)? as i8), f64::from(*g.get(i + 1)? as i8));
                    i += 2;
                    r
                };
                let f2 = |j: usize| i16_at(g, j).map(|v| f64::from(v) / 16384.0);
                let (a, b, c, d) = if flags & 8 != 0 {
                    let s = f2(i)?;
                    i += 2;
                    (s, 0.0, 0.0, s)
                } else if flags & 0x40 != 0 {
                    let r = (f2(i)?, 0.0, 0.0, f2(i + 2)?);
                    i += 4;
                    r
                } else if flags & 0x80 != 0 {
                    let r = (f2(i)?, f2(i + 2)?, f2(i + 4)?, f2(i + 6)?);
                    i += 8;
                    r
                } else {
                    (1.0, 0.0, 0.0, 1.0)
                };
                // Offsets as x and y (ARGS_ARE_XY_VALUES); point matching
                // is rare and drawn unshifted.
                let (dx, dy) = if flags & 2 != 0 { (dx, dy) } else { (0.0, 0.0) };
                let local = [a, b, c, d, dx, dy];
                let combined = matrix::concat(local, m);
                self.draw(comp, combined, out, depth + 1);
                if flags & 0x20 == 0 {
                    break;
                }
            }
        }
        Some(())
    }
}

/// A contour of on-curve and off-curve points as quadratic curves.
fn quad_contour(pts: &[(f64, f64, bool)], out: &mut PathData) {
    if pts.is_empty() {
        return;
    }
    let n = pts.len();
    // Start at an on-curve point, or between two off-curve points.
    let first_on = pts.iter().position(|p| p.2);
    let (sx, sy, rot) = match first_on {
        Some(k) => (pts[k].0, pts[k].1, k),
        None => (
            (pts[0].0 + pts[n - 1].0) / 2.0,
            (pts[0].1 + pts[n - 1].1) / 2.0,
            0,
        ),
    };
    out.move_to(sx, sy);
    let (mut cx, mut cy) = (sx, sy);
    let mut ctrl: Option<(f64, f64)> = None;
    let quad = |out: &mut PathData, cx: f64, cy: f64, qx: f64, qy: f64, x: f64, y: f64| {
        out.curve_to(
            cx + 2.0 / 3.0 * (qx - cx),
            cy + 2.0 / 3.0 * (qy - cy),
            x + 2.0 / 3.0 * (qx - x),
            y + 2.0 / 3.0 * (qy - y),
            x,
            y,
        );
    };
    let start = if first_on.is_some() { 1 } else { 0 };
    for k in start..=n {
        let p = if k == n {
            (sx, sy, true)
        } else {
            pts[(rot + k) % n]
        };
        match (ctrl, p.2) {
            (None, true) => {
                out.line_to(p.0, p.1);
                (cx, cy) = (p.0, p.1);
            }
            (None, false) => ctrl = Some((p.0, p.1)),
            (Some((qx, qy)), true) => {
                quad(out, cx, cy, qx, qy, p.0, p.1);
                (cx, cy) = (p.0, p.1);
                ctrl = None;
            }
            (Some((qx, qy)), false) => {
                let (mx, my) = ((qx + p.0) / 2.0, (qy + p.1) / 2.0);
                quad(out, cx, cy, qx, qy, mx, my);
                (cx, cy) = (mx, my);
                ctrl = Some((p.0, p.1));
            }
        }
    }
}

fn read_cmap(d: &[u8], off: usize) -> Option<std::collections::HashMap<u32, u16>> {
    let mut m = std::collections::HashMap::new();
    match u16_at(d, off)? {
        0 => {
            for c in 0..256u32 {
                m.insert(c, u16::from(*d.get(off + 6 + c as usize)?));
            }
        }
        4 => {
            let segs = u16_at(d, off + 6)? as usize / 2;
            let ends = off + 14;
            let starts = ends + 2 * segs + 2;
            let deltas = starts + 2 * segs;
            let ranges = deltas + 2 * segs;
            for s in 0..segs {
                let end = u16_at(d, ends + 2 * s)?;
                let start = u16_at(d, starts + 2 * s)?;
                let delta = u16_at(d, deltas + 2 * s)?;
                let ro = u16_at(d, ranges + 2 * s)?;
                if start > end {
                    continue;
                }
                for c in start..=end {
                    let g = if ro == 0 {
                        c.wrapping_add(delta)
                    } else {
                        let at = ranges + 2 * s + ro as usize + 2 * (c - start) as usize;
                        match u16_at(d, at) {
                            Some(0) | None => 0,
                            Some(v) => v.wrapping_add(delta),
                        }
                    };
                    if g != 0 {
                        m.insert(u32::from(c), g);
                    }
                    if c == u16::MAX {
                        break;
                    }
                }
            }
        }
        6 => {
            let first = u32::from(u16_at(d, off + 6)?);
            let count = u16_at(d, off + 8)? as usize;
            for i in 0..count {
                m.insert(first + i as u32, u16_at(d, off + 10 + 2 * i)?);
            }
        }
        12 => {
            let groups = u32_at(d, off + 12)? as usize;
            for i in 0..groups.min(1 << 16) {
                let g = off + 16 + 12 * i;
                let (s, e, start) = (u32_at(d, g)?, u32_at(d, g + 4)?, u32_at(d, g + 8)?);
                for (k, c) in (s..=e.min(s.saturating_add(65535))).enumerate() {
                    m.insert(c, (start + k as u32) as u16);
                }
            }
        }
        _ => return None,
    }
    Some(m)
}

/// Draws the Type 1 charstring `cs` (decrypted), with the font's `subrs`
/// and charstrings by name (for `seac`).
pub fn type1_outline(
    cs: &[u8],
    subrs: &[Vec<u8>],
    glyphs: &std::collections::HashMap<String, Vec<u8>>,
) -> String {
    let mut st = T1State::default();
    let mut p = PathData::default();
    st.run(cs, subrs, glyphs, &mut p, 0);
    p.finish()
}

#[derive(Default)]
struct T1State {
    stack: Vec<f64>,
    ps: Vec<f64>,
    x: f64,
    y: f64,
    sbx: f64,
    flex: Option<Vec<(f64, f64)>>,
    done: bool,
}

impl T1State {
    fn run(
        &mut self,
        cs: &[u8],
        subrs: &[Vec<u8>],
        glyphs: &std::collections::HashMap<String, Vec<u8>>,
        p: &mut PathData,
        depth: u32,
    ) {
        if depth > 10 {
            return;
        }
        let mut i = 0;
        while i < cs.len() && !self.done {
            let v = cs[i];
            i += 1;
            match v {
                32..=246 => self.stack.push(f64::from(i32::from(v) - 139)),
                247..=250 => {
                    let w = cs.get(i).copied().unwrap_or(0);
                    i += 1;
                    self.stack
                        .push(f64::from((i32::from(v) - 247) * 256 + i32::from(w) + 108));
                }
                251..=254 => {
                    let w = cs.get(i).copied().unwrap_or(0);
                    i += 1;
                    self.stack
                        .push(f64::from(-(i32::from(v) - 251) * 256 - i32::from(w) - 108));
                }
                255 => {
                    let b = cs.get(i..i + 4).unwrap_or(&[0, 0, 0, 0]);
                    i += 4;
                    self.stack
                        .push(f64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])));
                }
                12 => {
                    let w = cs.get(i).copied().unwrap_or(0);
                    i += 1;
                    self.escape(w, subrs, glyphs, p, depth);
                }
                _ => self.op(v, subrs, glyphs, p, depth),
            }
        }
    }

    fn arg(&self, k: usize) -> f64 {
        self.stack.get(k).copied().unwrap_or(0.0)
    }

    fn moveto(&mut self, dx: f64, dy: f64, p: &mut PathData) {
        self.x += dx;
        self.y += dy;
        match &mut self.flex {
            Some(points) => points.push((self.x, self.y)),
            None => p.move_to(self.x, self.y),
        }
    }

    fn lineto(&mut self, dx: f64, dy: f64, p: &mut PathData) {
        self.x += dx;
        self.y += dy;
        p.line_to(self.x, self.y);
    }

    fn curveto(&mut self, d: [f64; 6], p: &mut PathData) {
        let (x1, y1) = (self.x + d[0], self.y + d[1]);
        let (x2, y2) = (x1 + d[2], y1 + d[3]);
        let (x3, y3) = (x2 + d[4], y2 + d[5]);
        p.curve_to(x1, y1, x2, y2, x3, y3);
        (self.x, self.y) = (x3, y3);
    }

    fn op(
        &mut self,
        v: u8,
        subrs: &[Vec<u8>],
        glyphs: &std::collections::HashMap<String, Vec<u8>>,
        p: &mut PathData,
        depth: u32,
    ) {
        let args = self.stack.clone();
        let a = |k: usize| args.get(k).copied().unwrap_or(0.0);
        match v {
            13 => {
                // hsbw
                self.sbx = a(0);
                self.x = a(0);
                self.y = 0.0;
            }
            9 => p.close(),
            21 => {
                let (dx, dy) = (a(0), a(1));
                self.moveto(dx, dy, p);
            }
            22 => {
                let dx = a(0);
                self.moveto(dx, 0.0, p);
            }
            4 => {
                let dy = a(0);
                self.moveto(0.0, dy, p);
            }
            5 => {
                let (dx, dy) = (a(0), a(1));
                self.lineto(dx, dy, p);
            }
            6 => {
                let dx = a(0);
                self.lineto(dx, 0.0, p);
            }
            7 => {
                let dy = a(0);
                self.lineto(0.0, dy, p);
            }
            8 => {
                let d = [a(0), a(1), a(2), a(3), a(4), a(5)];
                self.curveto(d, p);
            }
            30 => {
                let d = [0.0, a(0), a(1), a(2), a(3), 0.0];
                self.curveto(d, p);
            }
            31 => {
                let d = [a(0), 0.0, a(1), a(2), 0.0, a(3)];
                self.curveto(d, p);
            }
            10 => {
                // callsubr
                let n = self.stack.pop().unwrap_or(0.0) as usize;
                if let Some(s) = subrs.get(n) {
                    let s = s.clone();
                    self.run(&s, subrs, glyphs, p, depth + 1);
                }
                return;
            }
            11 => return,
            14 => {
                self.done = true;
            }
            1 | 3 => {}
            _ => {}
        }
        self.stack.clear();
    }

    fn escape(
        &mut self,
        w: u8,
        subrs: &[Vec<u8>],
        glyphs: &std::collections::HashMap<String, Vec<u8>>,
        p: &mut PathData,
        depth: u32,
    ) {
        match w {
            7 => {
                // sbw
                self.sbx = self.arg(0);
                self.x = self.arg(0);
                self.y = self.arg(1);
            }
            12 => {
                // div
                let b = self.stack.pop().unwrap_or(1.0);
                let a = self.stack.pop().unwrap_or(0.0);
                self.stack.push(if b == 0.0 { 0.0 } else { a / b });
                return;
            }
            16 => {
                // callothersubr
                let n = self.stack.pop().unwrap_or(0.0) as i32;
                let k = self.stack.pop().unwrap_or(0.0).max(0.0) as usize;
                let at = self.stack.len().saturating_sub(k);
                let mut args: Vec<f64> = self.stack.split_off(at);
                match n {
                    1 => self.flex = Some(Vec::new()),
                    0 => {
                        // End of flex: seven points, the reference point
                        // first; two curves.
                        if let Some(pts) = self.flex.take()
                            && pts.len() >= 7
                        {
                            p.curve_to(pts[1].0, pts[1].1, pts[2].0, pts[2].1, pts[3].0, pts[3].1);
                            p.curve_to(pts[4].0, pts[4].1, pts[5].0, pts[5].1, pts[6].0, pts[6].1);
                            (self.x, self.y) = pts[6];
                        }
                        // flex leaves the end point for `pop pop
                        // setcurrentpoint`.
                        args = vec![self.x, self.y];
                    }
                    3 => args = vec![3.0],
                    _ => {}
                }
                args.reverse();
                self.ps = args;
                return;
            }
            17 => {
                // pop
                let v = self.ps.pop().unwrap_or(0.0);
                self.stack.push(v);
                return;
            }
            33 => {
                // setcurrentpoint
                self.x = self.arg(0);
                self.y = self.arg(1);
            }
            6 => {
                // seac: the base and accent glyphs by standard code.
                let (asb, adx, ady, bchar, achar) = (
                    self.arg(0),
                    self.arg(1),
                    self.arg(2),
                    self.arg(3),
                    self.arg(4),
                );
                let name = |c: f64| retex_pdf::type1::standard_encoding_name(c as usize);
                if let Some(base) = name(bchar).and_then(|n| glyphs.get(n)) {
                    let mut st = T1State::default();
                    let base = base.clone();
                    st.run(&base, subrs, glyphs, p, depth + 1);
                }
                if let Some(acc) = name(achar).and_then(|n| glyphs.get(n)) {
                    let mut sub = PathData::default();
                    let mut st = T1State::default();
                    let acc = acc.clone();
                    st.run(&acc, subrs, glyphs, &mut sub, depth + 1);
                    // The accent's origin goes to (sbx + adx - asb, ady).
                    let shifted = shift_path(&sub.finish(), self.sbx + adx - asb, ady);
                    p.close();
                    p.d.push_str(&shifted);
                }
                self.done = true;
            }
            0..=2 => {}
            _ => {}
        }
        self.stack.clear();
    }
}

/// `d` with every point moved by `(dx, dy)`.
fn shift_path(d: &str, dx: f64, dy: f64) -> String {
    let mut out = String::with_capacity(d.len());
    let mut num = String::new();
    let mut idx = 0;
    let flush = |num: &mut String, idx: &mut usize, out: &mut String| {
        if num.is_empty() {
            return;
        }
        let v: f64 = num.parse().unwrap_or(0.0);
        let v = if idx.is_multiple_of(2) {
            v + dx
        } else {
            v + dy
        };
        if !out.ends_with(|c: char| c.is_ascii_alphabetic()) {
            out.push(' ');
        }
        out.push_str(&n2(v));
        *idx += 1;
        num.clear();
    };
    for c in d.chars() {
        if c.is_ascii_alphabetic() {
            flush(&mut num, &mut idx, &mut out);
            out.push(c);
            idx = 0;
        } else if c == ' ' {
            flush(&mut num, &mut idx, &mut out);
        } else if c == '-' && !num.is_empty() {
            flush(&mut num, &mut idx, &mut out);
            num.push(c);
        } else {
            num.push(c);
        }
    }
    flush(&mut num, &mut idx, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadratic_contours() {
        let mut p = PathData::default();
        quad_contour(
            &[(0.0, 0.0, true), (10.0, 0.0, false), (10.0, 10.0, true)],
            &mut p,
        );
        assert_eq!(p.finish(), "M0 0C6.67 0 10 3.33 10 10L0 0Z");
    }

    /// A glyph whose contours end at the points 9 and 0: only one point
    /// has coordinates.
    #[test]
    fn contour_ends_that_decrease() {
        let glyph = [
            0, 2, 0, 0, 0, 0, 0, 0, 0, 0, // two contours, bounding box
            0, 9, 0, 0, 0, 0,    // contour ends, no instructions
            0x31, // on the curve, both coordinates 0
        ];
        let tt = TrueType {
            loca: vec![0, glyph.len() as u32],
            glyf: (0, glyph.len()),
            data: glyph.to_vec(),
            upem: 1000.0,
            cmaps: Vec::new(),
        };
        assert_eq!(tt.outline(0), "");
    }

    #[test]
    fn type1_charstring() {
        // 50 0 hsbw 0 100 rmoveto 100 hlineto closepath endchar
        let enc = |v: i32| -> Vec<u8> { vec![(v + 139) as u8] };
        let mut cs = Vec::new();
        cs.extend(enc(50));
        cs.extend(enc(0));
        cs.push(13);
        cs.extend(enc(0));
        cs.extend(enc(100));
        cs.push(21);
        cs.extend(enc(100));
        cs.push(6);
        cs.push(9);
        cs.push(14);
        let d = type1_outline(&cs, &[], &Default::default());
        assert_eq!(d, "M50 100L150 100Z");
    }

    #[test]
    fn shifting() {
        assert_eq!(shift_path("M1 2L3 -4Z", 10.0, 1.0), "M11 3L13 -3Z");
    }
}
