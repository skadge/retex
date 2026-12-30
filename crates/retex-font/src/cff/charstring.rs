//! A Type 2 charstring interpreter (Adobe Technical Note #5177).
//!
//! The interpreter turns a glyph program into outline commands sent to an
//! [`OutlineSink`]. Numbers are kept as `f64`, which represents the 16.16
//! fixed-point and integer operands of Type 2 exactly, so sums of
//! coordinates are exact.
//!
//! Supported: all path construction operators (including the flex family),
//! hints (stems are counted to size the hint masks), local and global
//! subroutines, the arithmetic/storage operators and the deprecated `seac`
//! form of `endchar` (appendix C: an accented character made of two glyphs
//! named by their codes in Standard Encoding), whose glyphs
//! [`Context::standard_glyph`] finds.

use super::Index;
use crate::Error;
use crate::work::Work;

/// Receives outline commands. Coordinates are in font units.
pub trait OutlineSink {
    /// Starts a new contour at `(x, y)`.
    fn move_to(&mut self, x: f64, y: f64);
    /// Draws a straight line to `(x, y)`.
    fn line_to(&mut self, x: f64, y: f64);
    /// Draws a cubic Bézier curve with control points `(x1, y1)`,
    /// `(x2, y2)` to `(x, y)`.
    fn curve_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64);
}

/// Bounding boxes of an outline.
///
/// * `control` is the box of all on-curve and off-curve points of the
///   drawn segments (a contour's start point counts once it is drawn
///   from). This is the box that luaotfload reports as a glyph's
///   `boundingbox`, and hence what TeX sees as height and depth.
/// * `exact` is the tight box of the outline: segment end points and the
///   extrema of the curves.
///
/// Each box is `[xmin, ymin, xmax, ymax]`, or `None` for an empty glyph.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BBoxes {
    /// The control-point box.
    pub control: Option<[f64; 4]>,
    /// The exact box.
    pub exact: Option<[f64; 4]>,
    cur: (f64, f64),
}

fn extend(b: &mut Option<[f64; 4]>, x: f64, y: f64) {
    match b {
        None => *b = Some([x, y, x, y]),
        Some(b) => {
            b[0] = b[0].min(x);
            b[1] = b[1].min(y);
            b[2] = b[2].max(x);
            b[3] = b[3].max(y);
        }
    }
}

/// Parameter values in (0, 1) where the derivative of a cubic Bézier
/// coordinate vanishes.
fn cubic_extrema(p0: f64, p1: f64, p2: f64, p3: f64) -> [Option<f64>; 2] {
    // Derivative / 3: a t^2 + b t + c.
    let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
    let b = 2.0 * (p0 - 2.0 * p1 + p2);
    let c = p1 - p0;
    let inside = |t: f64| (t > 0.0 && t < 1.0).then_some(t);
    if a.abs() < 1e-12 {
        if b.abs() < 1e-12 {
            return [None, None];
        }
        return [inside(-c / b), None];
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return [None, None];
    }
    let s = disc.sqrt();
    [inside((-b + s) / (2.0 * a)), inside((-b - s) / (2.0 * a))]
}

fn cubic_at(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3
}

impl OutlineSink for BBoxes {
    fn move_to(&mut self, x: f64, y: f64) {
        self.cur = (x, y);
    }

    fn line_to(&mut self, x: f64, y: f64) {
        let (x0, y0) = self.cur;
        for b in [&mut self.control, &mut self.exact] {
            extend(b, x0, y0);
            extend(b, x, y);
        }
        self.cur = (x, y);
    }

    fn curve_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64) {
        let (x0, y0) = self.cur;
        for (px, py) in [(x0, y0), (x1, y1), (x2, y2), (x, y)] {
            extend(&mut self.control, px, py);
        }
        extend(&mut self.exact, x0, y0);
        extend(&mut self.exact, x, y);
        for t in cubic_extrema(x0, x1, x2, x).into_iter().flatten() {
            let px = cubic_at(x0, x1, x2, x, t);
            if let Some(b) = &mut self.exact {
                b[0] = b[0].min(px);
                b[2] = b[2].max(px);
            }
        }
        for t in cubic_extrema(y0, y1, y2, y).into_iter().flatten() {
            let py = cubic_at(y0, y1, y2, y, t);
            if let Some(b) = &mut self.exact {
                b[1] = b[1].min(py);
                b[3] = b[3].max(py);
            }
        }
        self.cur = (x, y);
    }
}

/// An [`OutlineSink`] computing only the control box (see [`BBoxes`]);
/// cheaper than [`BBoxes`] because it skips the curve extrema.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlBox {
    /// `[xmin, ymin, xmax, ymax]`; meaningful only when `empty` is false.
    pub bbox: [f64; 4],
    /// Whether no segment was drawn.
    pub empty: bool,
    cur: (f64, f64),
}

impl Default for ControlBox {
    fn default() -> Self {
        ControlBox {
            bbox: [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            empty: true,
            cur: (0.0, 0.0),
        }
    }
}

impl ControlBox {
    #[inline]
    fn add(&mut self, x: f64, y: f64) {
        let b = &mut self.bbox;
        b[0] = b[0].min(x);
        b[1] = b[1].min(y);
        b[2] = b[2].max(x);
        b[3] = b[3].max(y);
    }

    /// The box, or `None` for an empty outline.
    pub fn get(&self) -> Option<[f64; 4]> {
        (!self.empty).then_some(self.bbox)
    }
}

impl OutlineSink for ControlBox {
    fn move_to(&mut self, x: f64, y: f64) {
        self.cur = (x, y);
    }

    fn line_to(&mut self, x: f64, y: f64) {
        self.add(self.cur.0, self.cur.1);
        self.add(x, y);
        self.empty = false;
        self.cur = (x, y);
    }

    fn curve_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64) {
        self.add(self.cur.0, self.cur.1);
        self.add(x1, y1);
        self.add(x2, y2);
        self.add(x, y);
        self.empty = false;
        self.cur = (x, y);
    }
}

/// An [`OutlineSink`] that ignores everything (used to run a charstring
/// only for its width or to validate it).
#[derive(Debug, Default)]
pub struct NullSink;

impl OutlineSink for NullSink {
    fn move_to(&mut self, _: f64, _: f64) {}
    fn line_to(&mut self, _: f64, _: f64) {}
    fn curve_to(&mut self, _: f64, _: f64, _: f64, _: f64, _: f64, _: f64) {}
}

/// Everything a charstring needs besides its own bytes.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    /// The CFF data the subroutine INDEXes point into.
    pub data: &'a [u8],
    /// Global subroutines.
    pub global_subrs: &'a Index,
    /// Local subroutines of the glyph's Private DICT.
    pub local_subrs: &'a Index,
    /// `defaultWidthX` of the glyph's Private DICT.
    pub default_width_x: f64,
    /// `nominalWidthX` of the glyph's Private DICT.
    pub nominal_width_x: f64,
    /// The charstring of the glyph of a code in Standard Encoding, for
    /// accented characters.
    pub standard_glyph: &'a dyn Fn(usize) -> Option<&'a [u8]>,
}

/// The subroutine number bias for an INDEX of `count` subroutines.
pub fn subr_bias(count: usize) -> i32 {
    if count < 1240 {
        107
    } else if count < 33900 {
        1131
    } else {
        32768
    }
}

const MAX_STACK: usize = 48;
const MAX_DEPTH: usize = 10;

/// The argument stack: a fixed array, so interpreting allocates nothing.
struct Stack {
    v: [f64; MAX_STACK],
    n: usize,
}

impl Stack {
    fn push(&mut self, x: f64) -> bool {
        match self.v.get_mut(self.n) {
            Some(slot) => {
                *slot = x;
                self.n += 1;
                true
            }
            None => false,
        }
    }

    fn pop(&mut self) -> Option<f64> {
        self.n = self.n.checked_sub(1)?;
        Some(self.v[self.n])
    }

    fn clear(&mut self) {
        self.n = 0;
    }

    fn remove_first(&mut self) -> f64 {
        let first = self.v[0];
        self.v.copy_within(1..self.n, 0);
        self.n -= 1;
        first
    }
}

impl std::ops::Deref for Stack {
    type Target = [f64];
    fn deref(&self) -> &[f64] {
        &self.v[..self.n]
    }
}

impl std::ops::DerefMut for Stack {
    fn deref_mut(&mut self) -> &mut [f64] {
        &mut self.v[..self.n]
    }
}

struct Interp<'a, 'c, 's, S: OutlineSink + ?Sized> {
    ctx: &'c Context<'a>,
    sink: &'s mut S,
    stack: Stack,
    transient: [f64; 32],
    x: f64,
    y: f64,
    nstems: usize,
    width: Option<f64>,
    open: bool,
    done: bool,
    /// Whether this is a glyph of an accented character.
    component: bool,
    seed: u32,
    work: Work,
}

/// Interprets `charstring`, sending its outline to `sink`. Returns the
/// glyph's advance width as encoded in the charstring.
pub fn interpret<S: OutlineSink + ?Sized>(
    ctx: &Context<'_>,
    charstring: &[u8],
    sink: &mut S,
) -> Result<f64, Error> {
    let mut it = Interp {
        ctx,
        sink,
        stack: Stack {
            v: [0.0; MAX_STACK],
            n: 0,
        },
        transient: [0.0; 32],
        x: 0.0,
        y: 0.0,
        nstems: 0,
        width: None,
        open: false,
        done: false,
        component: false,
        seed: 1,
        work: Work::glyph(),
    };
    it.run(charstring, 0)?;
    Ok(it.width.unwrap_or(ctx.default_width_x))
}

impl<S: OutlineSink + ?Sized> Interp<'_, '_, '_, S> {
    fn push(&mut self, v: f64) -> Result<(), Error> {
        if self.stack.push(v) {
            Ok(())
        } else {
            Err(Error::Malformed("charstring stack overflow"))
        }
    }

    fn pop(&mut self) -> Result<f64, Error> {
        self.stack
            .pop()
            .ok_or(Error::Malformed("charstring stack underflow"))
    }

    /// Takes the optional width argument before a stack-clearing operator
    /// that expects `expected` arguments (or pairs when `pairs`).
    fn take_width(&mut self, odd_means_width: bool, expected: usize) {
        if self.width.is_some() {
            return;
        }
        let has = if odd_means_width {
            self.stack.len() % 2 == 1
        } else {
            self.stack.len() > expected
        };
        if has {
            let w = self.stack.remove_first();
            self.width = Some(self.ctx.nominal_width_x + w);
        } else {
            self.width = Some(self.ctx.default_width_x);
        }
    }

    fn move_to(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
        self.open = true;
        self.sink.move_to(self.x, self.y);
    }

    fn line(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
        self.sink.line_to(self.x, self.y);
    }

    fn curve(&mut self, d: [f64; 6]) {
        let x1 = self.x + d[0];
        let y1 = self.y + d[1];
        let x2 = x1 + d[2];
        let y2 = y1 + d[3];
        self.x = x2 + d[4];
        self.y = y2 + d[5];
        self.sink.curve_to(x1, y1, x2, y2, self.x, self.y);
    }

    fn arg(&self, i: usize) -> Result<f64, Error> {
        self.stack
            .get(i)
            .copied()
            .ok_or(Error::Malformed("charstring stack underflow"))
    }

    fn stems(&mut self) {
        self.take_width(true, 0);
        self.nstems += self.stack.len() / 2;
        self.stack.clear();
    }

    fn run(&mut self, code: &[u8], depth: usize) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(Error::Malformed("charstring subroutine nesting too deep"));
        }
        self.work.charge(code.len())?;
        let mut i = 0;
        while i < code.len() && !self.done {
            let b0 = code[i];
            i += 1;
            match b0 {
                32..=246 => self.push(f64::from(i32::from(b0) - 139))?,
                247..=250 => {
                    let b1 = i32::from(*code.get(i).ok_or_else(crate::reader::truncated)?);
                    i += 1;
                    self.push(f64::from((i32::from(b0) - 247) * 256 + b1 + 108))?;
                }
                251..=254 => {
                    let b1 = i32::from(*code.get(i).ok_or_else(crate::reader::truncated)?);
                    i += 1;
                    self.push(f64::from(-(i32::from(b0) - 251) * 256 - b1 - 108))?;
                }
                28 => {
                    let b = code.get(i..i + 2).ok_or_else(crate::reader::truncated)?;
                    i += 2;
                    self.push(f64::from(i16::from_be_bytes([b[0], b[1]])))?;
                }
                255 => {
                    let b = code.get(i..i + 4).ok_or_else(crate::reader::truncated)?;
                    i += 4;
                    let v = i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                    self.push(f64::from(v) / 65536.0)?;
                }
                1 | 3 | 18 | 23 => self.stems(),
                19 | 20 => {
                    // hintmask / cntrmask: pending arguments are vstems.
                    self.stems();
                    i += self.nstems.div_ceil(8);
                }
                21 => {
                    self.take_width(false, 2);
                    let (dx, dy) = (self.arg(0)?, self.arg(1)?);
                    self.stack.clear();
                    self.move_to(dx, dy);
                }
                22 => {
                    self.take_width(false, 1);
                    let dx = self.arg(0)?;
                    self.stack.clear();
                    self.move_to(dx, 0.0);
                }
                4 => {
                    self.take_width(false, 1);
                    let dy = self.arg(0)?;
                    self.stack.clear();
                    self.move_to(0.0, dy);
                }
                5 => {
                    let mut k = 0;
                    while k + 1 < self.stack.len() {
                        self.line(self.stack[k], self.stack[k + 1]);
                        k += 2;
                    }
                    self.stack.clear();
                }
                6 | 7 => {
                    let mut horiz = b0 == 6;
                    for k in 0..self.stack.len() {
                        let d = self.stack[k];
                        if horiz {
                            self.line(d, 0.0);
                        } else {
                            self.line(0.0, d);
                        }
                        horiz = !horiz;
                    }
                    self.stack.clear();
                }
                8 => {
                    let mut k = 0;
                    while k + 5 < self.stack.len() {
                        let d = self.six(k);
                        self.curve(d);
                        k += 6;
                    }
                    self.stack.clear();
                }
                24 => {
                    // rcurveline
                    let n = self.stack.len();
                    let mut k = 0;
                    while k + 6 <= n.saturating_sub(2) {
                        let d = self.six(k);
                        self.curve(d);
                        k += 6;
                    }
                    if k + 1 < n {
                        self.line(self.stack[k], self.stack[k + 1]);
                    }
                    self.stack.clear();
                }
                25 => {
                    // rlinecurve
                    let n = self.stack.len();
                    let mut k = 0;
                    while k + 1 < n.saturating_sub(6) {
                        self.line(self.stack[k], self.stack[k + 1]);
                        k += 2;
                    }
                    if k + 5 < n {
                        let d = self.six(k);
                        self.curve(d);
                    }
                    self.stack.clear();
                }
                26 => {
                    // vvcurveto: dx1? {dya dxb dyb dyc}+
                    let mut k = 0;
                    let mut dx1 = 0.0;
                    if self.stack.len() % 4 == 1 {
                        dx1 = self.stack[0];
                        k = 1;
                    }
                    while k + 3 < self.stack.len() {
                        let s = &self.stack;
                        let d = [dx1, s[k], s[k + 1], s[k + 2], 0.0, s[k + 3]];
                        self.curve(d);
                        dx1 = 0.0;
                        k += 4;
                    }
                    self.stack.clear();
                }
                27 => {
                    // hhcurveto: dy1? {dxa dxb dyb dxc}+
                    let mut k = 0;
                    let mut dy1 = 0.0;
                    if self.stack.len() % 4 == 1 {
                        dy1 = self.stack[0];
                        k = 1;
                    }
                    while k + 3 < self.stack.len() {
                        let s = &self.stack;
                        let d = [s[k], dy1, s[k + 1], s[k + 2], s[k + 3], 0.0];
                        self.curve(d);
                        dy1 = 0.0;
                        k += 4;
                    }
                    self.stack.clear();
                }
                30 | 31 => {
                    // vhcurveto / hvcurveto, alternating start direction.
                    let mut horiz = b0 == 31;
                    let n = self.stack.len();
                    let mut k = 0;
                    while k + 3 < n {
                        let s = &self.stack;
                        let last = k + 4 == n - 1;
                        let extra = if last { s[k + 4] } else { 0.0 };
                        let d = if horiz {
                            [s[k], 0.0, s[k + 1], s[k + 2], extra, s[k + 3]]
                        } else {
                            [0.0, s[k], s[k + 1], s[k + 2], s[k + 3], extra]
                        };
                        self.curve(d);
                        horiz = !horiz;
                        k += if last { 5 } else { 4 };
                    }
                    self.stack.clear();
                }
                10 | 29 => {
                    let idx = self.pop()? as i32;
                    let subrs = if b0 == 10 {
                        self.ctx.local_subrs
                    } else {
                        self.ctx.global_subrs
                    };
                    let n = idx + subr_bias(subrs.len());
                    let sub = usize::try_from(n)
                        .ok()
                        .and_then(|n| subrs.get(self.ctx.data, n))
                        .ok_or(Error::Malformed("invalid subroutine number"))?;
                    self.run(sub, depth + 1)?;
                }
                11 => return Ok(()),
                14 => {
                    let accented = self.stack.len() >= 4;
                    self.take_width(false, if accented { 4 } else { 0 });
                    if accented {
                        self.accented()?;
                    }
                    self.stack.clear();
                    self.open = false;
                    self.done = true;
                }
                12 => {
                    let b1 = *code.get(i).ok_or_else(crate::reader::truncated)?;
                    i += 1;
                    self.escape(b1)?;
                }
                _ => return Err(Error::Malformed("reserved charstring operator")),
            }
        }
        Ok(())
    }

    /// `adx ady bchar achar endchar`: the glyph of code `bchar`, and that
    /// of `achar` with its origin at (`adx`, `ady`).
    fn accented(&mut self) -> Result<(), Error> {
        if self.component {
            return Err(Error::Malformed("an accented character of accented ones"));
        }
        let k = self.stack.len() - 4;
        let (adx, ady) = (self.stack[k], self.stack[k + 1]);
        let (base, accent) = (self.stack[k + 2], self.stack[k + 3]);
        for (code, x, y) in [(base, 0.0, 0.0), (accent, adx, ady)] {
            let glyph = (self.ctx.standard_glyph)(code as usize)
                .ok_or(Error::Malformed("no glyph for an accented character"))?;
            self.stack.clear();
            (self.x, self.y) = (x, y);
            (self.nstems, self.open, self.done) = (0, false, false);
            // (The glyph's own width, if it has one, is not the
            // character's.)
            let width = self.width.take();
            self.component = true;
            self.run(glyph, 0)?;
            self.component = false;
            self.width = width;
        }
        Ok(())
    }

    fn six(&self, k: usize) -> [f64; 6] {
        let s = &self.stack;
        [s[k], s[k + 1], s[k + 2], s[k + 3], s[k + 4], s[k + 5]]
    }

    fn escape(&mut self, b1: u8) -> Result<(), Error> {
        match b1 {
            35 => {
                // flex: 12 args + fd
                let s: Vec<f64> = (0..12).map(|k| self.arg(k)).collect::<Result<_, _>>()?;
                self.curve([s[0], s[1], s[2], s[3], s[4], s[5]]);
                self.curve([s[6], s[7], s[8], s[9], s[10], s[11]]);
                self.stack.clear();
            }
            34 => {
                // hflex: dx1 dx2 dy2 dx3 dx4 dx5 dx6
                let s: Vec<f64> = (0..7).map(|k| self.arg(k)).collect::<Result<_, _>>()?;
                let y0 = self.y;
                self.curve([s[0], 0.0, s[1], s[2], s[3], 0.0]);
                let back = y0 - self.y;
                self.curve([s[4], 0.0, s[5], back, s[6], 0.0]);
                self.stack.clear();
            }
            36 => {
                // hflex1: dx1 dy1 dx2 dy2 dx3 dx4 dx5 dy5 dx6
                let s: Vec<f64> = (0..9).map(|k| self.arg(k)).collect::<Result<_, _>>()?;
                let y0 = self.y;
                self.curve([s[0], s[1], s[2], s[3], s[4], 0.0]);
                let dy6 = y0 - (self.y + s[7]);
                self.curve([s[5], 0.0, s[6], s[7], s[8], dy6]);
                self.stack.clear();
            }
            37 => {
                // flex1: dx1 dy1 dx2 dy2 dx3 dy3 dx4 dy4 dx5 dy5 d6
                let s: Vec<f64> = (0..11).map(|k| self.arg(k)).collect::<Result<_, _>>()?;
                let dx: f64 = s[0] + s[2] + s[4] + s[6] + s[8];
                let dy: f64 = s[1] + s[3] + s[5] + s[7] + s[9];
                let (dx6, dy6) = if dx.abs() > dy.abs() {
                    (s[10], -dy)
                } else {
                    (-dx, s[10])
                };
                self.curve([s[0], s[1], s[2], s[3], s[4], s[5]]);
                self.curve([s[6], s[7], s[8], s[9], dx6, dy6]);
                self.stack.clear();
            }
            3 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(f64::from(u8::from(a != 0.0 && b != 0.0)))?;
            }
            4 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(f64::from(u8::from(a != 0.0 || b != 0.0)))?;
            }
            5 => {
                let a = self.pop()?;
                self.push(f64::from(u8::from(a == 0.0)))?;
            }
            9 => {
                let a = self.pop()?;
                self.push(a.abs())?;
            }
            10 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(a + b)?;
            }
            11 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(a - b)?;
            }
            12 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(if b == 0.0 { 0.0 } else { a / b })?;
            }
            14 => {
                let a = self.pop()?;
                self.push(-a)?;
            }
            15 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(f64::from(u8::from(a == b)))?;
            }
            18 => {
                self.pop()?;
            }
            20 => {
                let (i, v) = (self.pop()?, self.pop()?);
                if let Some(slot) = self.transient.get_mut(i as usize) {
                    *slot = v;
                }
            }
            21 => {
                let i = self.pop()?;
                let v = self.transient.get(i as usize).copied().unwrap_or(0.0);
                self.push(v)?;
            }
            22 => {
                let (v2, v1, s2, s1) = (self.pop()?, self.pop()?, self.pop()?, self.pop()?);
                self.push(if v1 <= v2 { s1 } else { s2 })?;
            }
            23 => {
                // random: a deterministic pseudo-random number in (0, 1].
                self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                self.push(f64::from((self.seed >> 16) & 0x7fff).max(1.0) / 32768.0)?;
            }
            24 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(a * b)?;
            }
            26 => {
                let a = self.pop()?;
                self.push(a.max(0.0).sqrt())?;
            }
            27 => {
                let a = self.pop()?;
                self.push(a)?;
                self.push(a)?;
            }
            28 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(b)?;
                self.push(a)?;
            }
            29 => {
                let i = self.pop()?;
                let n = self.stack.len();
                let v = if i < 0.0 || n == 0 {
                    self.stack.last().copied().unwrap_or(0.0)
                } else {
                    let i = i as usize;
                    if i >= n {
                        return Err(Error::Malformed("index out of range"));
                    }
                    self.stack[n - 1 - i]
                };
                self.push(v)?;
            }
            30 => {
                let j = self.pop()? as i64;
                let n = self.pop()? as i64;
                let len = self.stack.len() as i64;
                if n <= 0 || n > len {
                    return Err(Error::Malformed("roll out of range"));
                }
                let start = (len - n) as usize;
                let slice = &mut self.stack[start..];
                let shift = j.rem_euclid(n) as usize;
                slice.rotate_right(shift);
            }
            _ => {
                // Hint-replacement and reserved operators: clear the stack.
                self.stack.clear();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(code: &[u8]) -> (BBoxes, f64) {
        let empty = Index::default();
        let ctx = Context {
            data: &[],
            global_subrs: &empty,
            local_subrs: &empty,
            default_width_x: 500.0,
            nominal_width_x: 100.0,
            standard_glyph: &|_| None,
        };
        let mut b = BBoxes::default();
        let w = interpret(&ctx, code, &mut b).unwrap();
        (b, w)
    }

    fn n(v: i32) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(28);
        out.extend_from_slice(&(v as i16).to_be_bytes());
        out
    }

    #[test]
    fn box_and_width() {
        // width 50, rmoveto 10 20, rlineto 100 0 0 200, endchar
        let mut c = Vec::new();
        for v in [50, 10, 20] {
            c.extend(n(v));
        }
        c.push(21);
        for v in [100, 0, 0, 200] {
            c.extend(n(v));
        }
        c.push(5);
        c.push(14);
        let (b, w) = run(&c);
        assert_eq!(w, 150.0);
        assert_eq!(b.control, Some([10.0, 20.0, 110.0, 220.0]));
        assert_eq!(b.exact, Some([10.0, 20.0, 110.0, 220.0]));
    }

    #[test]
    fn curve_exact_vs_control() {
        // rmoveto 0 0, rrcurveto 0 100 100 0 0 -100 (a bump)
        let mut c = Vec::new();
        for v in [0, 0] {
            c.extend(n(v));
        }
        c.push(21);
        for v in [0, 100, 100, 0, 0, -100] {
            c.extend(n(v));
        }
        c.push(8);
        c.push(14);
        let (b, w) = run(&c);
        assert_eq!(w, 500.0);
        assert_eq!(b.control, Some([0.0, 0.0, 100.0, 100.0]));
        assert_eq!(b.exact, Some([0.0, 0.0, 100.0, 75.0]));
    }

    /// `endchar` with four operands: the base glyph, and the accent moved.
    #[test]
    fn accented_characters() {
        // A box of 100 by 100 at (0, 0), its own width 7.
        let mut glyph = Vec::new();
        for v in [7, 0, 0] {
            glyph.extend(n(v));
        }
        glyph.push(21);
        for v in [100, 0, 0, 100] {
            glyph.extend(n(v));
        }
        glyph.extend([5, 14]);
        let accented = |codes: [i32; 2], width: &[i32]| {
            let mut c = Vec::new();
            for v in width.iter().chain(&[30, 200]).chain(&codes) {
                c.extend(n(*v));
            }
            c.push(14);
            c
        };
        // (Code 1 is an accented character itself.)
        let own = accented([101, 194], &[]);
        let empty = Index::default();
        let ctx = Context {
            data: &[],
            global_subrs: &empty,
            local_subrs: &empty,
            default_width_x: 500.0,
            nominal_width_x: 100.0,
            standard_glyph: &|code| match code {
                101 | 194 => Some(&glyph),
                1 => Some(&own),
                _ => None,
            },
        };
        for (width, expected) in [(&[][..], 500.0), (&[50][..], 150.0)] {
            let mut b = BBoxes::default();
            let c = accented([101, 194], width);
            assert_eq!(interpret(&ctx, &c, &mut b).unwrap(), expected);
            assert_eq!(b.control, Some([0.0, 0.0, 130.0, 300.0]));
        }
        assert!(interpret(&ctx, &accented([101, 5], &[]), &mut NullSink).is_err());
        assert!(interpret(&ctx, &accented([1, 194], &[]), &mut NullSink).is_err());
    }

    /// Subroutine k calls subroutine k + 1 twenty times, up to subroutine 9.
    #[test]
    fn nested_subroutines_are_limited() {
        let subrs: Vec<Vec<u8>> = (0..9u8).map(|k| [33 + k, 10].repeat(20)).collect();
        let subrs: Vec<&[u8]> = subrs.iter().map(Vec::as_slice).chain([&[11][..]]).collect();
        let mut data = Vec::new();
        crate::cff::write_index(&mut data, &subrs);
        let ctx = Context {
            data: &data,
            global_subrs: &Index::default(),
            local_subrs: &Index::parse(&data, 0).unwrap(),
            default_width_x: 0.0,
            nominal_width_x: 0.0,
            standard_glyph: &|_| None,
        };
        // The last levels alone are within the limit.
        assert!(interpret(&ctx, &[32 + 7, 10, 14], &mut NullSink).is_ok());
        assert!(interpret(&ctx, &[32, 10, 14], &mut NullSink).is_err());
    }

    #[test]
    fn malformed_does_not_panic() {
        for c in [
            &[8u8][..],
            &[12],
            &[28, 1],
            &[10],
            &[255, 0, 0],
            &[12, 35],
            &[19],
        ] {
            let empty = Index::default();
            let ctx = Context {
                data: &[],
                global_subrs: &empty,
                local_subrs: &empty,
                default_width_x: 0.0,
                nominal_width_x: 0.0,
                standard_glyph: &|_| None,
            };
            let _ = interpret(&ctx, c, &mut NullSink);
        }
    }
}
