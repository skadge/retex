//! Page content streams, generated the way LuaTeX's backend generates them.
//!
//! The engine describes a page as a sequence of positioned items (glyphs,
//! rules, literals). [`Content`] turns them into PDF operators with the same
//! state machine, the same operator choice and the same rounding as LuaTeX,
//! so that the content streams are byte-identical. Everything here was
//! established by black-box tests: shipping out boxes with known positions
//! in `lualatex` and reading the uncompressed PDF.
//!
//! # Coordinates
//!
//! Positions are given in scaled points, with the origin at the lower-left
//! corner of the page and *y* pointing up (the PDF orientation, in TeX
//! units). For a TeX position (*h*, *v*) measured from the top-left corner,
//! *x* = *h* and *y* = page height − *v*, computed exactly in sp. The
//! shipped-out box's reference point is at *h* = 1in + `\hoffset`,
//! *v* = 1in + `\voffset` + box height, where 1in is 4736286 sp (the value
//! TeX scans for `1in`, not the rounded 4736287): positions obtained with
//! `\savepos`/`\lastxpos`/`\lastypos` confirm this to the scaled point.
//!
//! # Where LuaTeX rounds
//!
//! Let *d* be `\pdfvariable decimaldigits` (3 in LuaLaTeX) and
//! 1 bp = 7227·65536/7200 sp. All rounding is to the nearest value.
//!
//! * **Absolute positions** (`Tm` operands, `cm` targets) are the exact
//!   rational value of the sp position in bp, rounded to *d* decimals.
//! * **Relative moves** (`cm` operands) are differences of two such rounded
//!   positions, so they never accumulate error: LuaTeX tracks the current
//!   origin of the coordinate system in rounded units.
//! * **Font sizes** in `Tf` are the size in bp rounded to *d* + 2 decimals
//!   (at most 6). That rounded size is also what LuaTeX uses to compute
//!   text positioning, since it is what the PDF viewer will use. For an
//!   OpenType font with *u* ≠ 1000 units per em, the size is the exact
//!   size in bp times 1000/*u*, rounded the same way (Inter, 2048 units,
//!   at 5.5pt: `2.67551 Tf`), and widths and adjustments are in font units.
//! * **Glyph advances** for positioning are the font's own advance widths
//!   (`hmtx`), not the `/W` widths: Inter's "H" (1522 units, `/W` 1522.1)
//!   set 60 times at 7.005pt needs no adjustment in LuaTeX's output.
//! * **Rule dimensions** are rounded independently of the position.
//! * **`TJ` adjustments** are integers in thousandths of the font size
//!   (also before the first glyph after a `Tm`, at tiny sizes). A
//!   glyph inside a text line is placed relative to where the viewer will put
//!   it after the previous glyph: the start of the line (the rounded `Tm`
//!   position) plus the advance widths and adjustments so far, in exact
//!   rational arithmetic with the rounded font size. The distance *q* from
//!   there to the exact TeX position, in thousandths of the font size, is
//!   converted to an adjustment by truncating *q* + 0.05·sign(*q*): moves of
//!   less than 0.95 units are dropped, and the error does not accumulate,
//!   because the next glyph is again measured against its exact position.
//!   The adjustment is printed with the opposite sign (`TJ` moves left for
//!   positive numbers).
//!
//! # Text state machine
//!
//! The writer is in one of three states: *page* (outside `BT`/`ET`), *text*
//! (inside `BT`/`ET`) or *array* (inside the `[ … ]` operand of a `TJ`).
//!
//! * A glyph in page state emits `BT` (after resetting the origin, see
//!   below), then `/F<n> <size> Tf` and `1 0 0 1 x y Tm`. After a font
//!   change (a different PDF font or size), `Tf` and `Tm` are emitted again.
//!   A glyph whose rounded *y* differs from the current line starts a new
//!   `Tm`; otherwise it is appended to the `TJ` array, preceded by an
//!   adjustment when needed. Consecutive glyphs without adjustment share a
//!   hex string: `[<003E0032>-333<0071>]TJ`. One-byte codes (Type 1
//!   fonts) go in literal strings instead, printable ASCII as is and the
//!   other bytes, `(`, `)` and `\` as octal escapes: `[(\050Con)31(ten)]TJ`.
//! * Rules end the text object (`ET`) and are drawn as `q`, an optional
//!   `1 0 0 1 x y cm`, then `0 0 w h re f`, then `Q`. Rules at most 1 bp
//!   high are stroked as horizontal lines (`[] 0 d 0 J h w 0 0 m w 0 l S`,
//!   positioned at the vertical centre); otherwise rules at most 1 bp wide
//!   are stroked as vertical lines. Rules with a non-positive width or total
//!   height produce nothing.
//! * Literals depend on their mode, see [`LiteralMode`].
//! * **Stroked glyphs** (a font table's `mode` and `width`, luaotfload's
//!   `embolden=`): when the font is set (`Tf`), `<w> w` and `<mode> Tr`
//!   come first, each when the new font's value or the current one is not
//!   0, so `0 w` and `0 Tr` follow a stroked font. The text object ends
//!   with `0 w` and `0 Tr` as well when they are not 0. The width is the
//!   integer `width` divided by 1000 and by 72/72.27, written with three
//!   decimals (`1.004 w` for 1000), at most 5000 and at least 0; the
//!   mode is limited to 0 to 3.
//! * **Expanded glyphs** (font expansion) are drawn with a horizontally
//!   scaled text matrix `a 0 0 1 x y Tm`, *a* = 1 + factor/10⁶ written with
//!   three decimals. A change of *a* starts a new `Tm`. Inside such a line
//!   the advances and `TJ` adjustments are scaled by *a*.
//!
//! # The origin
//!
//! An `origin`-mode literal moves the coordinate origin to the current
//! position with `1 0 0 1 dx dy cm` (relative to the previous origin) so the
//! literal's code is drawn there. LuaTeX does not move it back right away:
//! subsequent rules and literals are positioned relative to the moved
//! origin, and the origin is only reset (with the inverse `cm`) when a text
//! object begins. `\pdfextension save`, `restore` and `setmatrix` are
//! origin-mode literals `q`, `Q` and `a b c d 0 0 cm`.

use crate::num::{
    BP_DEN, DecimalDigits, Sp, pow10, sp_to_bp_times_den, sp_to_scaled_bp, write_fixed,
};
use crate::object::write_hex16;

/// The modes of `\pdfextension literal` and of `pdf_literal` whatsits.
///
/// The numbering of [`LiteralMode::from_index`] is the `mode` field of
/// `pdf_literal` whatsit nodes in LuaTeX's Lua API.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LiteralMode {
    /// The default mode (`\pdfextension literal{…}`): ends the text object
    /// and moves the origin to the current position first.
    Origin,
    /// `\pdfextension literal page{…}`: ends the text object; the origin is
    /// not changed.
    Page,
    /// `\pdfextension literal direct{…}`: written as is, inside the text
    /// object if one is open (the `TJ` array is closed and the next glyph
    /// starts with a new `Tm`).
    Direct,
    /// `\pdfextension literal raw{…}`: like [`LiteralMode::Direct`].
    /// (LuaTeX refuses a glyph right after a raw literal inside text; this
    /// backend starts a new `Tm` instead.)
    Raw,
    /// `\pdfextension literal text{…}`: ensures a text object is open (with
    /// `BT`, after resetting the origin) and writes the literal inside it.
    Text,
    /// Mode 5 of `pdf_literal` whatsits: ends the text object, resets the
    /// origin, then writes the literal.
    Font,
}

impl LiteralMode {
    /// The mode for a `pdf_literal` whatsit's `mode` value, `None` for an
    /// invalid value (LuaTeX: "bad literal mode").
    pub fn from_index(i: i64) -> Option<LiteralMode> {
        Some(match i {
            0 => LiteralMode::Origin,
            1 => LiteralMode::Page,
            2 => LiteralMode::Direct,
            3 => LiteralMode::Raw,
            4 => LiteralMode::Text,
            5 => LiteralMode::Font,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Page,
    Text,
    Array,
}

/// Image resource numbers with this bit set name colour bitmap glyphs
/// drawn as images (`/Ig<n>`), apart from the engine's images (`/Im<n>`).
pub const GLYPH_IMAGE: u32 = 1 << 31;

/// The resource name of image `n` (without the slash).
pub fn image_name(n: u32) -> String {
    if n & GLYPH_IMAGE != 0 {
        format!("Ig{}", n & !GLYPH_IMAGE)
    } else {
        format!("Im{n}")
    }
}

/// Builder for one page content stream.
#[derive(Debug)]
pub struct Content {
    buf: Vec<u8>,
    digits: u32,
    size_digits: u32,
    /// 10^digits
    l: i128,
    /// 1000 × 10^size_digits
    g: i128,
    state: State,
    /// The closing delimiter of the string open in the `TJ` array: `>`
    /// for a hex string (two-byte codes), `)` for a literal string
    /// (one-byte codes).
    open: Option<u8>,
    /// Current origin in units of 10^-digits bp.
    origin: (i64, i64),
    /// Current font: (resource number, size in units of 10^-size_digits bp).
    font: Option<(u32, i64)>,
    /// The TeX font of the last glyph: when it changes, the font is set
    /// again even if its PDF font and size are the same (observed).
    tex_font: Option<u32>,
    need_tm: bool,
    /// Rounded y of the current text line.
    line_y: i64,
    /// Horizontal position of the viewer's text cursor, in units of
    /// 1/(10·1000·l·g) bp (glyph widths come in tenths of a unit, and are
    /// scaled by the expansion in thousandths).
    cur: i128,
    /// Horizontal scale of the current text line, in thousandths.
    scale: i64,
    /// Horizontal scale for the next glyphs (font expansion), in
    /// thousandths.
    next_scale: i64,
    /// Slant of the current text line, in thousandths.
    slant: i64,
    /// Slant (`SlantFont`) and horizontal extension (`ExtendFont`) of the
    /// font of the next glyphs, in thousandths.
    next_slant: i64,
    next_extend: i64,
    /// Text rendering mode (`Tr`) and line width (`w`, LuaTeX's integer
    /// `width`) set in the text object, and those of the font of the next
    /// glyphs.
    stroke: (i64, i64),
    next_stroke: (i64, i64),
    /// Whether the open `TJ` array is a vertical run (see
    /// [`Content::glyph_vertical`]), at x `line_x`.
    vertical_run: bool,
    line_x: i64,
    /// pdfTeX's text positioning: `TJ` adjustments rounded to the nearest
    /// unit, and a font change within a line continuing the line.
    pdftex: bool,
    /// pdfTeX's pen (see [`PdftexPen`]), for text in an unscaled font.
    pen: PdftexPen,
    /// The TeX width (sp) of the next glyph, for pdfTeX's pen.
    tex_width: Option<Sp>,
}

/// Where pdfTeX takes the text cursor to be, in whole scaled points, which
/// decides its `TJ` adjustments. Observed (probing pdftex with kerns of
/// every size between glyphs, at many font sizes):
///
/// * the font's size is taken as `N` sp, the TeX size plus the difference
///   to the `Tf` size (4 decimals of bp) truncated towards zero; a unit of
///   a `TJ` array is `N/1000` sp;
/// * a line starts with a `Td` by the move from the pen at the previous
///   line's start (from the origin after `BT`), rounded; the pen (x and
///   y) is the glyph's position minus what that move leaves, truncated
///   towards zero;
/// * before a glyph, the adjustment is the distance from the pen to the
///   glyph in units, rounded; the pen is then the glyph's position minus
///   what is left, truncated towards zero;
/// * a glyph moves the pen by its TeX width plus the difference to its
///   `/Widths` width (`N/1000` sp a unit), truncated towards zero.
#[derive(Clone, Copy, Debug, Default)]
struct PdftexPen {
    /// The pen, in sp.
    x: i64,
    /// The pen (x and y) at the start of the current line, and that start
    /// as written (scaled bp), if the text object has one.
    line: Option<((i64, i64), (i64, i64))>,
    /// Whether the text matrix is the identity (no `Tm` with a scale or a
    /// slant in the text object), so that lines go on with `Td`.
    plain: bool,
}

impl Content {
    /// Starts an empty content stream.
    pub fn new(digits: DecimalDigits) -> Self {
        let size_digits = digits.font_size_digits();
        Content {
            buf: Vec::new(),
            digits: digits.get(),
            size_digits,
            l: pow10(digits.get()),
            g: 1000 * pow10(size_digits),
            state: State::Page,
            open: None,
            origin: (0, 0),
            font: None,
            tex_font: None,
            need_tm: true,
            line_y: 0,
            cur: 0,
            scale: 1000,
            next_scale: 1000,
            slant: 0,
            next_slant: 0,
            next_extend: 1000,
            stroke: (0, 0),
            next_stroke: (0, 0),
            vertical_run: false,
            line_x: 0,
            pdftex: digits.is_pdftex(),
            pen: PdftexPen::default(),
            tex_width: None,
        }
    }

    /// Sets the TeX width (sp) of the next glyph, which pdfTeX's text
    /// positioning uses (see [`PdftexPen`]).
    pub fn set_tex_width(&mut self, w: Sp) {
        self.tex_width = Some(w);
    }

    /// Sets the expansion factor (millionths of the width) of the glyphs
    /// placed next; 0 for normal glyphs.
    pub fn set_expansion(&mut self, ef: i32) {
        self.next_scale = (1_000_000 + i64::from(ef) + 500).div_euclid(1000);
    }

    /// Sets the slant and horizontal extension (thousandths) of the font
    /// of the glyphs placed next (map file `SlantFont` and `ExtendFont`).
    pub fn set_font_effects(&mut self, slant: i64, extend: i64) {
        self.next_slant = slant;
        self.next_extend = extend;
    }

    /// Sets the text rendering mode and stroke width of the font of the
    /// glyphs placed next (a font table's `mode` and `width`; `width` is
    /// in LuaTeX's units, 1000 giving `1.004 w`).
    pub fn set_font_stroke(&mut self, mode: i64, width: i64) {
        self.next_stroke = (mode.clamp(0, 3), width.clamp(0, 5000));
    }

    /// Emits `w` and `Tr` for a font change to stroke state `to` (see the
    /// module documentation).
    fn stroke_to(&mut self, to: (i64, i64)) {
        let (mode, width) = to;
        if width != 0 || self.stroke.1 != 0 {
            if width == 0 {
                self.buf.extend_from_slice(b"0 w\n");
            } else {
                // Observed: three decimals, also with other
                // `decimaldigits`; 400 gives 0.401 (0.4015 in binary
                // floating point is below the half).
                let v = width as f64 / 1000.0 / (72.0 / 72.27);
                self.buf.extend_from_slice(format!("{v:.3} w\n").as_bytes());
            }
        }
        if mode != 0 || self.stroke.0 != 0 {
            self.buf
                .extend_from_slice(format!("{mode} Tr\n").as_bytes());
        }
        self.stroke = to;
    }

    fn scaled(&self, sp: Sp) -> i64 {
        sp_to_scaled_bp(sp as i64, self.digits)
    }

    fn num(&mut self, v: i64) {
        write_fixed(&mut self.buf, v, self.digits);
    }

    fn close_array(&mut self) {
        if self.state == State::Array {
            if let Some(c) = self.open.take() {
                self.buf.push(c);
            }
            self.buf.extend_from_slice(b"]TJ\n");
            self.state = State::Text;
        }
    }

    fn end_text(&mut self) {
        self.close_array();
        if self.state == State::Text {
            if self.stroke != (0, 0) {
                self.stroke_to((0, 0));
            }
            self.buf.extend_from_slice(b"ET\n");
            self.state = State::Page;
        }
    }

    fn reset_origin(&mut self) {
        if self.origin != (0, 0) {
            let (x, y) = self.origin;
            self.buf.extend_from_slice(b"1 0 0 1 ");
            self.num(-x);
            self.buf.push(b' ');
            self.num(-y);
            self.buf.extend_from_slice(b" cm\n");
            self.origin = (0, 0);
        }
    }

    /// Emits `1 0 0 1 dx dy cm` to move the origin to the rounded position
    /// (`x`, `y`), unless it is already there.
    fn move_origin(&mut self, x: Sp, y: Sp) {
        let target = (self.scaled(x), self.scaled(y));
        self.cm_to(target);
        self.origin = target;
    }

    /// Emits a relative `cm` from the current origin to `target` (rounded
    /// units) if they differ. Does not update the origin.
    fn cm_to(&mut self, target: (i64, i64)) {
        let dx = target.0 - self.origin.0;
        let dy = target.1 - self.origin.1;
        if (dx, dy) != (0, 0) {
            self.buf.extend_from_slice(b"1 0 0 1 ");
            self.num(dx);
            self.buf.push(b' ');
            self.num(dy);
            self.buf.extend_from_slice(b" cm\n");
        }
    }

    fn begin_text(&mut self) {
        if self.state == State::Page {
            self.reset_origin();
            self.buf.extend_from_slice(b"BT\n");
            self.state = State::Text;
            self.font = None;
            self.need_tm = true;
            self.pen = PdftexPen {
                plain: true,
                ..PdftexPen::default()
            };
        }
    }

    /// Notes that the next glyphs come from TeX font `f`: a different TeX
    /// font gets its own `Tf` and `Tm`, also when it shares the PDF font
    /// of the previous one (babel's fonts for each language, of one file).
    pub fn use_tex_font(&mut self, f: u32) {
        if self.tex_font != Some(f) {
            self.tex_font = Some(f);
            self.font = None;
        }
    }

    /// Places glyph `cid` of the PDF font with resource number `res`
    /// (`/F<res>`), at size `size` (sp), with its left edge on the baseline
    /// at (`x`, `y`). `width10` is the glyph's advance in tenths of a unit
    /// of the font's `/W` array: the font's own (`hmtx`) advance, which
    /// LuaTeX uses for positioning even where `/W` differs. For a font with `units_per_em` other than
    /// 1000, the `Tf` size is `size` × 1000/`units_per_em` (and the `/W`
    /// units are font units).
    #[allow(clippy::too_many_arguments)]
    pub fn glyph(
        &mut self,
        res: u32,
        size: Sp,
        units_per_em: u16,
        cid: u16,
        width10: i32,
        x: Sp,
        y: Sp,
    ) {
        self.glyph_code(res, size, units_per_em, cid, 2, width10, x, y);
    }

    /// Like [`glyph`](Self::glyph) for a simple font: one byte per
    /// character code, with `width` in tenths of a unit (LuaTeX writes the
    /// `/Widths` of Type 1 fonts with one decimal).
    pub fn glyph8(&mut self, res: u32, size: Sp, code: u8, width: i32, x: Sp, y: Sp) {
        self.glyph_code(res, size, 1000, u16::from(code), 1, width, x, y);
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph_code(
        &mut self,
        res: u32,
        size: Sp,
        units_per_em: u16,
        cid: u16,
        bytes: u8,
        width: i32,
        x: Sp,
        y: Sp,
    ) {
        let s = if units_per_em == 1000 || units_per_em == 0 {
            sp_to_scaled_bp(size as i64, self.size_digits)
        } else {
            // The exact size in bp times 1000/units_per_em, rounded.
            crate::num::round_div(
                size as i128 * 7200 * pow10(self.size_digits) * 1000,
                BP_DEN * i128::from(units_per_em),
            ) as i64
        };
        self.begin_text();
        // pdfTeX continues a line after a font change: `Tf`, then the next
        // `TJ` array from where the text ended (observed: `[(1;)]TJ/F43
        // 9.9626 Tf [-334(\134directlua)]TJ`), where LuaTeX starts it
        // again with `Tm`.
        let mut continuing = false;
        if self.font != Some((res, s)) {
            continuing =
                self.pdftex && matches!(self.state, State::Array | State::Text) && !self.need_tm;
            self.close_array();
            self.stroke_to(self.next_stroke);
            self.buf.extend_from_slice(format!("/F{res} ").as_bytes());
            write_fixed(&mut self.buf, s, self.size_digits);
            self.buf.extend_from_slice(b" Tf\n");
            self.font = Some((res, s));
            self.need_tm = !continuing;
        }
        let ns = if self.next_extend == 1000 {
            self.next_scale
        } else {
            (self.next_scale * self.next_extend + 500).div_euclid(1000)
        };
        let ys = self.scaled(y);
        // pdfTeX's pen (see `PdftexPen`) for unscaled, unslanted text; its
        // unit `n_sp`/1000 sp.
        let pen_mode = self.pdftex
            && (units_per_em == 1000 || units_per_em == 0)
            && self.next_slant == 0
            && s > 0;
        let n_sp = {
            let d = 7200 * pow10(self.size_digits);
            size as i128 + (s as i128 * BP_DEN - size as i128 * d) / d
        };
        // A unit of the line's `TJ` array is `unit`/10⁶ sp: `n_sp`/1000 sp
        // times the horizontal scale of an expanded font.
        let unit = n_sp * ns as i128;
        // pdfTeX: a line whose array was closed (by a literal, or a font
        // change) goes on.
        let continuing = continuing || (self.pdftex && self.state == State::Text && !self.need_tm);
        // pdfTeX starts the line again (`Td`) for a move of more than
        // 32767 thousandths of the font size, which a `TJ` number does
        // not take (observed: a 32766.7-unit kern is `-32767`, a
        // 32767.5-unit one a `Td`).
        let far = self.pdftex
            && (self.state == State::Array || continuing)
            && if pen_mode {
                (i64::from(x) - self.pen.x).unsigned_abs() as i128 * 1_000_000 > 32767 * unit
            } else {
                self.beyond_tj(x, s)
            };
        if (self.state != State::Array && !continuing)
            || far
            || ys != self.line_y
            || s <= 0
            || ns != self.scale
            || self.next_slant != self.slant
            || self.vertical_run
        {
            self.need_tm = true;
        }
        let m = ns as i128;
        if self.need_tm {
            self.close_array();
            let xs = self.scaled(x);
            // sp per scaled bp is BP_DEN / d.
            let d = 7200 * pow10(self.digits);
            if pen_mode && self.pen.plain && ns == 1000 {
                // pdfTeX: `Td` by the move from the pen at the previous
                // line's start (the origin after `BT`), rounded (observed:
                // `4.704`, where the rounded positions differ by 4.705);
                // the pen is where that leaves it, truncated as below.
                let (sx, sy) = self.pen.line.map_or((0, 0), |l| l.0);
                let (dx, dy) = (
                    sp_to_scaled_bp(i64::from(x) - sx, self.digits),
                    sp_to_scaled_bp(i64::from(y) - sy, self.digits),
                );
                self.num(dx);
                self.buf.push(b' ');
                self.num(dy);
                self.buf.extend_from_slice(b" Td [");
                let left = |v: Sp, start: i64, moved: i64| {
                    let e = ((i64::from(v) - start) as i128 * d - moved as i128 * BP_DEN) / d;
                    i64::from(v) - e as i64
                };
                self.pen.x = left(x, sx, dx);
                self.pen.line = Some(((self.pen.x, left(y, sy, dy)), (xs, ys)));
            } else {
                if ns == 1000 && self.next_slant == 0 {
                    self.buf.extend_from_slice(b"1 0 0 1 ");
                } else {
                    write_fixed(&mut self.buf, ns, 3);
                    self.buf.extend_from_slice(b" 0 ");
                    write_fixed(&mut self.buf, self.next_slant, 3);
                    self.buf.extend_from_slice(b" 1 ");
                }
                self.num(xs);
                self.buf.push(b' ');
                self.num(ys);
                self.buf.extend_from_slice(b" Tm [");
                if self.pdftex {
                    let left = |v: Sp, moved: i64| {
                        let e = (i128::from(v) * d - moved as i128 * BP_DEN) / d;
                        i64::from(v) - e as i64
                    };
                    self.pen.x = left(x, xs);
                    self.pen.line = Some(((self.pen.x, left(y, ys)), (xs, ys)));
                    self.pen.plain = ns == 1000 && self.next_slant == 0;
                }
            }
            self.state = State::Array;
            self.line_y = ys;
            self.scale = ns;
            self.slant = self.next_slant;
            self.cur = xs as i128 * self.g * 10_000;
            self.need_tm = false;
            self.vertical_run = false;
        }
        if self.state == State::Text {
            // The line goes on in the new font (pdfTeX).
            self.buf.push(b'[');
            self.state = State::Array;
        }
        // Also right after `Tm`: at tiny sizes the rounding of the `Tm`
        // position can exceed 0.95 units (observed: Latin Modern at 0.2pt
        // and Inter at 0.33pt start lines with `[-2<0054…`).
        let t = if pen_mode {
            let dx = (i64::from(x) - self.pen.x) as i128 * 1_000_000;
            let q = (2 * dx.abs() + unit) / (2 * unit);
            let t = if dx < 0 { -q } else { q };
            // What is left, truncated towards zero.
            self.pen.x = i64::from(x) - ((dx - t * unit) / 1_000_000) as i64;
            t
        } else {
            self.adjustment(x, s)
        };
        if t != 0 {
            if let Some(c) = self.open.take() {
                self.buf.push(c);
            }
            self.buf.extend_from_slice((-t).to_string().as_bytes());
            self.cur += t * s as i128 * self.l * m * 10;
        }
        let close = if bytes == 1 { b')' } else { b'>' };
        if self.open != Some(close) {
            if let Some(c) = self.open.take() {
                self.buf.push(c);
            }
            self.buf.push(if bytes == 1 { b'(' } else { b'<' });
            self.open = Some(close);
        }
        if bytes == 1 {
            // LuaTeX writes printable ASCII as is, except the delimiters
            // and the backslash, and every other byte as an octal escape.
            // pdfTeX writes 127 as it is too (observed: OT1's dieresis
            // in `V\x7farmland`).
            match cid as u8 {
                c @ 33..=126 if !matches!(c, b'(' | b')' | b'\\') => self.buf.push(c),
                127 if self.pdftex => self.buf.push(127),
                c => self.buf.extend_from_slice(format!("\\{c:03o}").as_bytes()),
            }
        } else {
            write_hex16(&mut self.buf, cid);
        }
        self.cur += width as i128 * s as i128 * self.l * m;
        let tex = self.tex_width.take();
        if pen_mode {
            // `width` is in tenths of a unit.
            let pdf = width as i128 * n_sp;
            let tex = tex.map_or_else(|| crate::num::round_div(pdf, 10_000), i128::from);
            self.pen.x += if ns == 1000 {
                (tex + (pdf - tex * 10_000) / 10_000) as i64
            } else {
                // An expanded glyph (observed at factors 0.96 to 1.04): its
                // expanded TeX width, plus the difference between its
                // unexpanded widths rounded (not truncated).
                let expanded = crate::num::round_div(tex * ns as i128, 1000);
                (expanded + crate::num::round_div(pdf - tex * 10_000, 10_000)) as i64
            };
        }
    }

    /// Places glyph `cid` of a vertical writing font (`Identity-V`, see
    /// [`FontSpec::vertical`](crate::FontSpec::vertical)) at (`x`, `y`),
    /// where LuaTeX would place it in a horizontal font. Observed: glyphs
    /// at the same `x` go into one `TJ` array, each advancing 1 em
    /// downwards, with adjustments towards the next glyph's `y` in
    /// thousandths of the size, positive upwards as LuaTeX counts them
    /// (in the PDF they move the other way).
    pub fn glyph_vertical(
        &mut self,
        res: u32,
        size: Sp,
        units_per_em: u16,
        cid: u16,
        x: Sp,
        y: Sp,
    ) {
        let s = if units_per_em == 1000 || units_per_em == 0 {
            sp_to_scaled_bp(size as i64, self.size_digits)
        } else {
            crate::num::round_div(
                size as i128 * 7200 * pow10(self.size_digits) * 1000,
                BP_DEN * i128::from(units_per_em),
            ) as i64
        };
        self.begin_text();
        if self.font != Some((res, s)) {
            self.close_array();
            self.stroke_to(self.next_stroke);
            self.buf.extend_from_slice(format!("/F{res} ").as_bytes());
            write_fixed(&mut self.buf, s, self.size_digits);
            self.buf.extend_from_slice(b" Tf\n");
            self.font = Some((res, s));
            self.need_tm = true;
        }
        let xs = self.scaled(x);
        if self.state != State::Array || !self.vertical_run || xs != self.line_x || s <= 0 {
            self.need_tm = true;
        }
        if self.need_tm {
            self.close_array();
            let ys = self.scaled(y);
            self.buf.extend_from_slice(b"1 0 0 1 ");
            self.num(xs);
            self.buf.push(b' ');
            self.num(ys);
            self.buf.extend_from_slice(b" Tm [");
            self.state = State::Array;
            self.line_x = xs;
            self.line_y = i64::MIN;
            self.scale = 1000;
            self.slant = 0;
            self.cur = ys as i128 * self.g * 10_000;
            self.need_tm = false;
            self.vertical_run = true;
        }
        let num = sp_to_bp_times_den(y as i64, self.l * self.g * 1000) * 10 - self.cur * BP_DEN;
        let den = s as i128 * self.l * 1000 * BP_DEN * 10;
        let mag = crate::num::div(20 * num.abs() + den, 20 * den);
        let t = if num < 0 { -mag } else { mag };
        if t != 0 {
            if let Some(c) = self.open.take() {
                self.buf.push(c);
            }
            self.buf.extend_from_slice(t.to_string().as_bytes());
            self.cur += t * s as i128 * self.l * 1000 * 10;
        }
        if self.open != Some(b'>') {
            if let Some(c) = self.open.take() {
                self.buf.push(c);
            }
            self.buf.push(b'<');
            self.open = Some(b'>');
        }
        write_hex16(&mut self.buf, cid);
        self.cur -= 10_000 * s as i128 * self.l * 1000;
    }

    /// The `TJ` adjustment (in thousandths of the font size, positive to the
    /// right) that brings the text cursor closest to `x` by LuaTeX's rule,
    /// or pdfTeX's.
    fn adjustment(&self, x: Sp, s: i64) -> i128 {
        // q = (target - cur) / (s·l·m), with target = x·7200·l·g·10000 /
        // BP_DEN and m the horizontal scale in thousandths.
        let num = sp_to_bp_times_den(x as i64, self.l * self.g * 1000) * 10 - self.cur * BP_DEN;
        let den = s as i128 * self.l * self.scale as i128 * BP_DEN * 10;
        let mag = if self.pdftex {
            // pdfTeX: q rounded to the nearest unit.
            crate::num::div(2 * num.abs() + den, 2 * den)
        } else {
            // LuaTeX: trunc(q + 0.05·sign(q))
            crate::num::div(20 * num.abs() + den, 20 * den)
        };
        if num < 0 { -mag } else { mag }
    }

    /// Whether the move to `x` is more than 32767 thousandths of the font
    /// size `s` (pdfTeX's limit for a `TJ` number).
    fn beyond_tj(&self, x: Sp, s: i64) -> bool {
        if s <= 0 {
            return false;
        }
        let num = sp_to_bp_times_den(x as i64, self.l * self.g * 1000) * 10 - self.cur * BP_DEN;
        let den = s as i128 * self.l * self.scale as i128 * BP_DEN * 10;
        num.abs() > 32767 * den
    }

    /// Draws a rule with lower-left corner (`x`, `y`), width `w` and total
    /// height (height + depth) `h`.
    pub fn rule(&mut self, x: Sp, y: Sp, w: Sp, h: Sp) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.end_text();
        let thin = |d: Sp| (d as i128) * 7200 <= BP_DEN;
        // Half dimensions are rounded up in sp.
        let half = |d: Sp| (d as i64 + 1) / 2;
        let (px, py, op) = if thin(h) {
            (x as i64, y as i64 + half(h), Shape::HLine)
        } else if thin(w) {
            (x as i64 + half(w), y as i64, Shape::VLine)
        } else {
            (x as i64, y as i64, Shape::Rect)
        };
        let target = (
            sp_to_scaled_bp(px, self.digits),
            sp_to_scaled_bp(py, self.digits),
        );
        let ws = self.scaled(w);
        let hs = self.scaled(h);
        self.buf.extend_from_slice(b"q\n");
        self.cm_to(target);
        match op {
            Shape::Rect => {
                self.buf.extend_from_slice(b"0 0 ");
                self.num(ws);
                self.buf.push(b' ');
                self.num(hs);
                self.buf.extend_from_slice(b" re f\n");
            }
            Shape::HLine => {
                self.buf.extend_from_slice(b"[] 0 d 0 J ");
                self.num(hs);
                self.buf.extend_from_slice(b" w 0 0 m ");
                self.num(ws);
                self.buf.extend_from_slice(b" 0 l S\n");
            }
            Shape::VLine => {
                self.buf.extend_from_slice(b"[] 0 d 0 J ");
                self.num(ws);
                self.buf.extend_from_slice(b" w 0 0 m 0 ");
                self.num(hs);
                self.buf.extend_from_slice(b" l S\n");
            }
        }
        self.buf.extend_from_slice(b"Q\n");
    }

    /// Writes a literal at position (`x`, `y`) (used by
    /// [`LiteralMode::Origin`] only).
    pub fn literal(&mut self, mode: LiteralMode, x: Sp, y: Sp, data: &[u8]) {
        self.print(mode, x, y, data);
        self.buf.push(b'\n');
    }

    /// Writes `data` as [`literal`](Self::literal) does, without the
    /// newline after it (`pdf.print`).
    pub fn print(&mut self, mode: LiteralMode, x: Sp, y: Sp, data: &[u8]) {
        match mode {
            LiteralMode::Origin => {
                self.end_text();
                self.move_origin(x, y);
            }
            LiteralMode::Page => self.end_text(),
            LiteralMode::Direct | LiteralMode::Raw => {
                if self.state != State::Page {
                    self.close_array();
                    // pdfTeX goes on with the line after a literal inside
                    // text (colour: `1 0 0 rg 1 0 0 RG [-333(1)]TJ`),
                    // LuaTeX starts it again with `Tm`.
                    if !self.pdftex {
                        self.need_tm = true;
                    }
                }
            }
            LiteralMode::Text => {
                self.begin_text();
                self.close_array();
                self.need_tm = true;
            }
            LiteralMode::Font => {
                self.end_text();
                self.reset_origin();
            }
        }
        self.buf.extend_from_slice(data);
    }

    /// Draws image XObject `/Im<n>` with its lower-left corner at
    /// (`x`, `y`), `w` wide and `h` tall: `q w 0 0 h x y cm /Im<n> Do Q`,
    /// with (x, y) relative to the current origin.
    pub fn image(&mut self, n: u32, x: Sp, y: Sp, w: Sp, h: Sp) {
        self.end_text();
        let (tx, ty) = (self.scaled(x), self.scaled(y));
        let (dx, dy) = (tx - self.origin.0, ty - self.origin.1);
        // LuaTeX writes the image's size with one more decimal digit.
        let fine = self.digits + 1;
        let (ws, hs) = (
            sp_to_scaled_bp(w as i64, fine),
            sp_to_scaled_bp(h as i64, fine),
        );
        self.buf.extend_from_slice(b"q\n");
        write_fixed(&mut self.buf, ws, fine);
        self.buf.extend_from_slice(b" 0 0 ");
        write_fixed(&mut self.buf, hs, fine);
        self.buf.push(b' ');
        self.num(dx);
        self.buf.push(b' ');
        self.num(dy);
        self.buf
            .extend_from_slice(format!(" cm\n/{} Do\nQ\n", image_name(n)).as_bytes());
    }

    /// Draws form XObject `/Im<n>` (an included PDF page; `/Ig<n>` for a
    /// colour glyph, see [`GLYPH_IMAGE`]) with the matrix
    /// `m` (`[a b c d e f]`, `e` and `f` in bp relative to (`x`, `y`)), as
    /// computed by [`crate::import::form_matrix`]. LuaTeX writes `a`–`d`
    /// with 6 decimals and the translation like other positions.
    pub fn form(&mut self, n: u32, x: Sp, y: Sp, m: [f64; 6]) {
        let (prefix, k) = if n & GLYPH_IMAGE != 0 {
            ("Ig", n & !GLYPH_IMAGE)
        } else {
            ("Im", n)
        };
        // Observed: LuaTeX rounds the page's position plus its box offset
        // once, so the remainder of the position's rounding goes into the
        // translation (a /CropBox at 51.0228 gives -51.022 or -51.023
        // depending on where the figure is, also inside graphicx's
        // scaling, where the remainder is not scaled).
        self.end_text();
        // The offset is in scaled points first (a /CropBox at 81.5885
        // gives -81.588 at a whole position, not -81.589).
        let digits = self.digits;
        let at = |v: Sp, t: f64| {
            let t_sp = (t * crate::num::BP_DEN as f64 / 7200.0).round() as i64;
            crate::num::sp_to_scaled_bp(i64::from(v) + t_sp, digits)
        };
        let (dx, dy) = (at(x, m[4]) - self.origin.0, at(y, m[5]) - self.origin.1);
        self.buf.extend_from_slice(b"q\n");
        for v in &m[..4] {
            write_fixed(&mut self.buf, (v * 1e6).round() as i64, 6);
            self.buf.push(b' ');
        }
        self.num(dx);
        self.buf.push(b' ');
        self.num(dy);
        self.buf
            .extend_from_slice(format!(" cm\n/{prefix}{k} Do\nQ\n").as_bytes());
    }

    /// Draws XObject `/<prefix><n>` with matrix `m` (whose translation is
    /// added to (`x`, `y`)): `q a b c d x y cm /<prefix><n> Do Q`.
    pub fn xobject(&mut self, prefix: &str, n: u32, x: Sp, y: Sp, m: [f64; 6]) {
        self.end_text();
        let unit = self.l as f64;
        let tx = self.scaled(x) + (m[4] * unit).round() as i64;
        let ty = self.scaled(y) + (m[5] * unit).round() as i64;
        let (dx, dy) = (tx - self.origin.0, ty - self.origin.1);
        self.buf.extend_from_slice(b"q\n");
        for v in &m[..4] {
            write_fixed(&mut self.buf, (v * 1e6).round() as i64, 6);
            self.buf.push(b' ');
        }
        self.num(dx);
        self.buf.push(b' ');
        self.num(dy);
        self.buf
            .extend_from_slice(format!(" cm\n/{prefix}{n} Do\nQ\n").as_bytes());
    }

    /// `\pdfextension save` at (`x`, `y`): an origin-mode literal `q`.
    pub fn save(&mut self, x: Sp, y: Sp) {
        self.literal(LiteralMode::Origin, x, y, b"q");
    }

    /// `\pdfextension restore` at (`x`, `y`): an origin-mode literal `Q`.
    ///
    /// As in LuaTeX, the backend's notion of the origin is not restored, so
    /// a `restore` must happen at the position of its `save`.
    pub fn restore(&mut self, x: Sp, y: Sp) {
        self.literal(LiteralMode::Origin, x, y, b"Q");
    }

    /// `\pdfextension setmatrix{a b c d}` at (`x`, `y`): an origin-mode
    /// literal `a b c d 0 0 cm`, which applies the matrix around the current
    /// point. `matrix` is written verbatim.
    pub fn set_matrix(&mut self, x: Sp, y: Sp, matrix: &str) {
        let mut data = matrix.as_bytes().to_vec();
        data.extend_from_slice(b" 0 0 cm");
        self.literal(LiteralMode::Origin, x, y, &data);
    }

    /// Ends the page: closes any open text object and returns the stream
    /// data.
    pub fn finish(mut self) -> Vec<u8> {
        self.end_text();
        self.buf
    }
}

#[derive(Clone, Copy)]
enum Shape {
    Rect,
    HLine,
    VLine,
}

#[cfg(test)]
mod tests {
    use super::*;

    const PT: Sp = 65536;

    #[test]
    fn expanded_glyphs_scale_the_text_matrix() {
        let mut c = Content::new(DecimalDigits::LUALATEX);
        c.set_expansion(20_000);
        a(&mut c, 72 * PT, 700 * PT);
        // 7.5pt wide, expanded by 2%: the next glyph follows without a
        // TJ adjustment.
        a(&mut c, 72 * PT + 7 * PT + 42598, 700 * PT);
        c.set_expansion(-11_000);
        a(&mut c, 90 * PT, 700 * PT);
        c.set_expansion(0);
        a(&mut c, 100 * PT, 700 * PT);
        let t = text(c);
        assert!(
            t.contains("1.02 0 0 1 71.731 697.385 Tm [<001B001B>]TJ\n"),
            "{t}"
        );
        assert!(t.contains("\n0.989 0 0 1 "), "{t}");
        assert!(
            t.contains("\n1 0 0 1 99.626 697.385 Tm [<001B>]TJ\n"),
            "{t}"
        );
    }

    #[test]
    fn stroked_fonts_set_line_width_and_rendering_mode() {
        // As LuaTeX writes them (font tables with mode and width): each
        // font change to or from a stroked font sets both, a text object
        // ends with them reset, and an unchanged font sets nothing.
        let mut c = Content::new(DecimalDigits::LUALATEX);
        let glyph = |c: &mut Content, f: u32, stroke: (i64, i64), x: Sp| {
            c.set_font_stroke(stroke.0, stroke.1);
            c.use_tex_font(f);
            a(c, x, 700 * PT);
        };
        glyph(&mut c, 1, (0, 0), 0);
        glyph(&mut c, 2, (2, 1000), 10 * PT);
        glyph(&mut c, 2, (2, 1000), 20 * PT);
        glyph(&mut c, 3, (2, 1000), 30 * PT);
        glyph(&mut c, 4, (2, 0), 40 * PT);
        glyph(&mut c, 1, (0, 0), 50 * PT);
        glyph(&mut c, 5, (9, 10_000), 60 * PT);
        glyph(&mut c, 6, (-1, 400), 70 * PT);
        glyph(&mut c, 7, (1, -5), 80 * PT);
        c.rule(0, 0, PT, PT);
        glyph(&mut c, 7, (1, 230), 90 * PT);
        let t = text(c);
        let ops: Vec<&str> = t
            .lines()
            .filter(|l| l.ends_with(" w") || l.ends_with(" Tr") || *l == "ET")
            .collect();
        assert_eq!(
            ops,
            [
                "1.004 w", "2 Tr", // font 2
                "1.004 w", "2 Tr", // font 3: set again
                "0 w", "2 Tr", // font 4
                "0 Tr", // font 1
                "5.019 w", "3 Tr", // font 5: at most 5000 and 3
                "0.401 w", "0 Tr", // font 6
                "0 w", "1 Tr", // font 7
                "0 Tr", "ET", // the rule
                "0.231 w", "1 Tr", "0 w", "0 Tr", "ET",
            ],
            "{t}"
        );
    }

    fn text(c: Content) -> String {
        String::from_utf8(c.finish()).unwrap()
    }

    #[test]
    fn form_offset_rounded_with_the_position() {
        // A /CropBox at x = 51.0228 drawn at 133.76836 bp and at
        // 133.97101 bp: the sums 82.74556 and 82.94821 are rounded, so the
        // offset relative to the rounded positions is 51.022 and 51.023.
        for (x, want) in [(8_799_518, "82.746"), (8_812_849, "82.948")] {
            let mut c = Content::new(DecimalDigits::LUALATEX);
            c.form(1, x, 0, [1.0, 0.0, 0.0, 1.0, -51.0228, 0.0]);
            let t = text(c);
            assert!(t.contains(&format!("1 0 0 1 {want} 0 cm\n/Im1 Do")), "{t}");
        }
    }

    /// The 'A' of lmroman10-regular: CID 27, 750 units (7.5pt at 10pt).
    fn a(c: &mut Content, x: Sp, y: Sp) {
        c.glyph(15, 10 * PT, 1000, 0x1b, 7500, x, y);
    }

    #[test]
    fn font_units_for_2048_units_per_em() {
        // Inter (2048 units per em), "H" (advance 1522) at 459081sp, 60
        // times, then one more after a kern of 1000sp: LuaTeX writes the
        // scaled size and adjusts only for the kern.
        let mut c = Content::new(DecimalDigits::LUALATEX);
        let w = 341173; // the TeX width of "H"
        for i in 0..60 {
            c.glyph(52, 459081, 2048, 0xa1, 15220, i * w, 0);
        }
        c.glyph(52, 459081, 2048, 0xa1, 15220, 60 * w + 1000, 0);
        let s = String::from_utf8(c.finish()).unwrap();
        assert!(
            s.starts_with("BT\n/F52 3.40764 Tf\n1 0 0 1 0 0 Tm [<00A1"),
            "{s}"
        );
        assert!(s.ends_with("00A1>-4<00A1>]TJ\nET\n"), "{s}");
    }

    #[test]
    fn one_byte_codes_in_literal_strings() {
        // As LuaTeX writes cmr10's codes 31..41, 92 and 127.
        let mut c = Content::new(DecimalDigits::LUALATEX);
        let mut x = 0;
        for code in (31..=41).chain([92, 127]) {
            c.glyph8(15, 655360, code, 5000, x, 0);
            x += 327680;
        }
        let s = String::from_utf8(c.finish()).unwrap();
        assert_eq!(
            s,
            "BT\n/F15 9.96264 Tf\n1 0 0 1 0 0 Tm \
             [(\\037\\040!\"#$%&'\\050\\051\\134\\177)]TJ\nET\n"
        );
    }

    #[test]
    fn adjustment_right_after_tm() {
        // At 0.2pt a unit is 0.0002bp, less than the rounding of the `Tm`
        // position (0.0005bp).
        let mut c = Content::new(DecimalDigits::LUALATEX);
        c.glyph(15, 13107, 1000, 0x1b, 7500, 20, 0);
        let s = String::from_utf8(c.finish()).unwrap();
        assert_eq!(s, "BT\n/F15 0.19925 Tf\n1 0 0 1 0 0 Tm [-1<001B>]TJ\nET\n");
    }

    #[test]
    fn hello_world_line() {
        // Positions from lualatex's m0.pdf, obtained through the Lua API.
        let glyphs: &[(u16, i32, Sp)] = &[
            (0x3e, 750, 9782558),
            (0x32, 444, 10274078),
            (0x48, 278, 10565058),
            (0x48, 278, 10747248),
            (0x51, 500, 10929438),
            (0x71, 1028, 11475353),
            (0x51, 500, 12094668),
            (0x60, 392, 12422348),
            (0x48, 278, 12679249),
            (0x2f, 556, 12861439),
        ];
        let mut c = Content::new(DecimalDigits::LUALATEX);
        for &(cid, w, x) in glyphs {
            c.glyph(15, 655360, 1000, cid, w * 10, x, 46515936);
        }
        c.glyph(15, 655360, 1000, 0x52, 5000, 19940638, 9160416);
        assert_eq!(
            text(c),
            "BT\n/F15 9.96264 Tf\n1 0 0 1 148.712 707.125 Tm \
             [<003E0032004800480051>-333<0071>83<005100600048002F>]TJ\n\
             1 0 0 1 303.133 139.255 Tm [<0052>]TJ\nET\n"
        );
    }

    /// Kerns between two A's at 10pt, from `A\kern<k>sp A` in lualatex.
    #[test]
    fn tj_adjustment_threshold() {
        let cases: &[(Sp, &str)] = &[
            (556, "[<001B001B>]"),
            (609, "[<001B001B>]"),
            (642, "[<001B>-1<001B>]"),
            (2557, "[<001B>-3<001B>]"),
            (2643, "[<001B>-4<001B>]"),
            (-405, "[<001B001B>]"),
            (-1266, "[<001B>1<001B>]"),
            (-1302, "[<001B>2<001B>]"),
            (-30 * PT, "[<001B>3000<001B>]"),
        ];
        for &(k, expect) in cases {
            let mut c = Content::new(DecimalDigits::LUALATEX);
            a(&mut c, 72 * PT, 700 * PT);
            a(&mut c, 72 * PT + 491520 + k, 700 * PT);
            let s = text(c);
            assert!(s.contains(expect), "kern {k}: {s}");
        }
    }

    /// pdfTeX's rounding, from `a\kern<k>sp a` in plain pdfTeX 1.40.28
    /// (cmr10, `a` 500 units wide): adjustments to the nearest unit, and
    /// the font size with 4 decimals.
    #[test]
    fn pdftex_rounds_adjustments_to_the_nearest_unit() {
        let cases: &[(Sp, &str)] = &[
            (300, "[(aa)]"),
            (350, "[(a)-1(a)]"),
            (950, "[(a)-1(a)]"),
            (1000, "[(a)-2(a)]"),
            (-300, "[(aa)]"),
            (-350, "[(a)1(a)]"),
            (-1650, "[(a)3(a)]"),
        ];
        for &(k, expect) in cases {
            let mut c = Content::new(DecimalDigits::pdftex(3));
            c.glyph8(1, 655360, b'a', 5000, 72 * PT, 700 * PT);
            c.glyph8(1, 655360, b'a', 5000, 72 * PT + 327680 + k, 700 * PT);
            let s = text(c);
            assert!(s.contains("/F1 9.9626 Tf"), "{s}");
            assert!(s.contains(expect), "kern {k}: {s}");
        }
    }

    /// pdfTeX goes on with the line after a font change: `Tf`, then the
    /// next array from where the text ended, its first move measured in
    /// the new font (observed: `[(1;)]TJ/F43 9.9626 Tf [-334(...)]TJ`);
    /// LuaTeX starts it again with `Tm`.
    #[test]
    fn pdftex_continues_the_line_after_a_font_change() {
        let run = |digits: DecimalDigits| {
            let mut c = Content::new(digits);
            c.glyph8(1, 655360, b'a', 5000, 72 * PT, 700 * PT);
            c.glyph8(2, 655360, b'b', 5000, 72 * PT + 327680 + 218453, 700 * PT);
            text(c)
        };
        let pdftex = run(DecimalDigits::pdftex(3));
        assert!(
            pdftex.contains("[(a)]TJ\n/F2 9.9626 Tf\n[-333(b)]TJ"),
            "{pdftex}"
        );
        assert_eq!(pdftex.matches(" Td").count(), 1, "{pdftex}");
        let luatex = run(DecimalDigits::LUALATEX);
        assert_eq!(luatex.matches(" Tm").count(), 2, "{luatex}");
    }

    /// pdfTeX goes on with the line after a colour literal inside text
    /// (observed: `1 0 0 rg 1 0 0 RG\n [-333(1)]TJ`); LuaTeX starts it
    /// again with `Tm`.
    #[test]
    fn pdftex_continues_the_line_after_a_colour() {
        let run = |digits: DecimalDigits| {
            let mut c = Content::new(digits);
            c.glyph8(1, 655360, b'a', 5000, 72 * PT, 700 * PT);
            c.literal(LiteralMode::Direct, 0, 0, b"1 0 0 rg 1 0 0 RG");
            c.glyph8(1, 655360, b'b', 5000, 72 * PT + 327680 + 218453, 700 * PT);
            text(c)
        };
        let pdftex = run(DecimalDigits::pdftex(3));
        assert!(
            pdftex.contains("1 0 0 rg 1 0 0 RG\n[-333(b)]TJ"),
            "{pdftex}"
        );
        assert_eq!(pdftex.matches(" Td").count(), 1, "{pdftex}");
        assert_eq!(run(DecimalDigits::LUALATEX).matches(" Tm").count(), 2);
    }

    /// pdfTeX's largest `TJ` number: from `a\kern<k>sp a` in plain
    /// pdfTeX, 21474000 sp (32766.7 units) is `-32767`, 21474500 sp
    /// (32767.5 units) starts the line again.
    #[test]
    fn pdftex_starts_the_line_again_beyond_32767_units() {
        for (k, tms) in [(21474000, 1), (21474500, 2)] {
            let mut c = Content::new(DecimalDigits::pdftex(3));
            c.glyph8(1, 655360, b'a', 5000, 72 * PT, 700 * PT);
            c.glyph8(1, 655360, b'a', 5000, 72 * PT + 327680 + k, 700 * PT);
            let s = text(c);
            assert_eq!(s.matches(" Td").count(), tms, "kern {k}: {s}");
            if tms == 1 {
                assert!(s.contains("(a)-32767(a)"), "{s}");
            }
        }
    }

    /// pdfTeX's pen (observed with `o\kern<k>sp o` in Times at 10pt, at
    /// 1in): `o` (TeX width 327680 sp, 500 units of 655.358 sp) moves it
    /// by 327679 sp, so the half unit after it is reached at k = 327, not
    /// 328; after `a` (290976 sp, 444 units), at k = 330.
    #[test]
    fn pdftex_pen_follows_its_widths() {
        let run = |code: u8, width: i32, tex: Sp, k: Sp| {
            let mut c = Content::new(DecimalDigits::pdftex(3));
            c.set_tex_width(tex);
            c.glyph8(1, 655360, code, width, 4736286, 700 * PT);
            c.set_tex_width(tex);
            c.glyph8(1, 655360, code, width, 4736286 + tex + k, 700 * PT);
            text(c)
        };
        assert!(run(b'o', 5000, 327680, 326).contains("[(oo)]"));
        assert!(run(b'o', 5000, 327680, 327).contains("[(o)-1(o)]"));
        assert!(run(b'a', 4440, 290976, 329).contains("[(aa)]"));
        assert!(run(b'a', 4440, 290976, 330).contains("[(a)-1(a)]"));
    }

    /// pdfTeX's pen in an expanded line (observed with `a\kern<k>sp a` in
    /// Times at 10pt stretched to 1.02, at 1in): `a` is 296796 sp wide
    /// expanded and moves the pen 3 sp more (its widths differ by 2.95 sp,
    /// rounded), so a correction comes at k = 338.
    #[test]
    fn pdftex_pen_in_an_expanded_line() {
        let run = |k: Sp| {
            let mut c = Content::new(DecimalDigits::pdftex(3));
            c.set_expansion(20_000);
            c.set_tex_width(290976);
            c.glyph8(1, 655360, b'a', 4440, 4736286, 700 * PT);
            c.set_expansion(20_000);
            c.set_tex_width(290976);
            c.glyph8(1, 655360, b'a', 4440, 4736286 + 296796 + k, 700 * PT);
            text(c)
        };
        assert!(
            run(337).contains("1.02 0 0 1 72 697.385 Tm [(aa)]"),
            "{}",
            run(337)
        );
        assert!(run(338).contains("[(a)-1(a)]"), "{}", run(338));
    }

    /// pdfTeX's pen after a correction keeps what is left truncated
    /// towards zero (observed: after `o\kern<g>sp o`, a 310-unit gap, the
    /// next half unit is at g + k = 203486 for g up to 203156 and 203487
    /// from 203169 on).
    #[test]
    fn pdftex_pen_after_a_correction() {
        let run = |g: Sp, k: Sp| {
            let mut c = Content::new(DecimalDigits::pdftex(3));
            for x in [4736286, 4736286 + 327680 + g, 4736286 + 2 * 327680 + g + k] {
                c.set_tex_width(327680);
                c.glyph8(1, 655360, b'o', 5000, x, 700 * PT);
            }
            text(c)
        };
        for (g, k) in [(203000, 486), (203156, 330), (203169, 318), (203468, 19)] {
            assert!(run(g, k).contains(")-1(o)]"), "{g} {k}: {}", run(g, k));
            assert!(
                !run(g, k - 1).contains(")-1(o)]"),
                "{g} {k}: {}",
                run(g, k - 1)
            );
        }
    }

    /// At 100pt the threshold of 0.95 units is visible exactly: 6224 sp is
    /// 0.94971 units, 6226 sp is 0.95001 units.
    #[test]
    fn tj_threshold_is_point_95() {
        for (k, expect) in [(6224, "[<001B001B>]"), (6226, "[<001B>-1<001B>]")] {
            let mut c = Content::new(DecimalDigits::LUALATEX);
            c.glyph(15, 100 * PT, 1000, 0x1b, 7500, 72 * PT, 700 * PT);
            c.glyph(
                15,
                100 * PT,
                1000,
                0x1b,
                7500,
                72 * PT + 75 * PT + k,
                700 * PT,
            );
            assert!(text(c).contains(expect), "kern {k}");
        }
    }

    #[test]
    fn vertical_moves_and_font_changes() {
        let mut c = Content::new(DecimalDigits::LUALATEX);
        a(&mut c, 72 * PT, 700 * PT);
        // 1sp higher rounds to the same y: stays on the line.
        a(&mut c, 79 * PT + 32768, 700 * PT + 1);
        a(&mut c, 87 * PT, 701 * PT);
        c.glyph(17, 10 * PT, 1000, 0x1b, 7500, 95 * PT, 701 * PT);
        assert_eq!(
            text(c),
            "BT\n/F15 9.96264 Tf\n1 0 0 1 71.731 697.385 Tm [<001B001B>]TJ\n\
             1 0 0 1 86.675 698.381 Tm [<001B>]TJ\n/F17 9.96264 Tf\n\
             1 0 0 1 94.645 698.381 Tm [<001B>]TJ\nET\n"
        );
    }

    #[test]
    fn tex_font_changes_set_the_font_again() {
        let mut c = Content::new(DecimalDigits::LUALATEX);
        c.use_tex_font(1);
        a(&mut c, 72 * PT, 700 * PT);
        // Another TeX font with the same PDF font and size: Tf and Tm
        // again, not a kern in the same TJ (as LuaTeX).
        c.use_tex_font(2);
        a(&mut c, 79 * PT + 32768, 700 * PT);
        c.use_tex_font(2);
        a(&mut c, 87 * PT, 700 * PT);
        assert_eq!(
            text(c),
            "BT\n/F15 9.96264 Tf\n1 0 0 1 71.731 697.385 Tm [<001B>]TJ\n\
             /F15 9.96264 Tf\n1 0 0 1 79.203 697.385 Tm [<001B001B>]TJ\nET\n"
        );
    }

    #[test]
    fn rules() {
        let mut c = Content::new(DecimalDigits::LUALATEX);
        // From lualatex: \vrule width 3022303sp, height+depth 6176432sp.
        c.rule(9074054, 9478475, 3022303, 6176432);
        // Thin rules become strokes.
        c.rule(1000000, 25214400, 500000, 65780);
        c.rule(1000000, 25214400, 65500, 500000);
        c.rule(1000000, 25214400, 500000, 65800);
        c.rule(0, 0, 0, 5);
        c.rule(0, 0, 5, -1);
        assert_eq!(
            text(c),
            "q\n1 0 0 1 137.942 144.09 cm\n0 0 45.944 93.893 re f\nQ\n\
             q\n1 0 0 1 15.202 383.804 cm\n[] 0 d 0 J 1 w 0 0 m 7.601 0 l S\nQ\n\
             q\n1 0 0 1 15.7 383.304 cm\n[] 0 d 0 J 0.996 w 0 0 m 0 7.601 l S\nQ\n\
             q\n1 0 0 1 15.202 383.304 cm\n0 0 7.601 1 re f\nQ\n"
        );
    }

    #[test]
    fn origin_literals() {
        // A\pdfextension literal{M0}A\kern3pt A
        let mut c = Content::new(DecimalDigits::LUALATEX);
        a(&mut c, 72 * PT, 700 * PT);
        c.literal(LiteralMode::Origin, 79 * PT + 32768, 700 * PT, b"M0");
        a(&mut c, 79 * PT + 32768, 700 * PT);
        a(&mut c, 90 * PT, 700 * PT);
        assert_eq!(
            text(c),
            "BT\n/F15 9.96264 Tf\n1 0 0 1 71.731 697.385 Tm [<001B>]TJ\nET\n\
             1 0 0 1 79.203 697.385 cm\nM0\n1 0 0 1 -79.203 -697.385 cm\nBT\n\
             /F15 9.96264 Tf\n1 0 0 1 79.203 697.385 Tm [<001B>-300<001B>]TJ\nET\n"
        );
    }

    #[test]
    fn rules_after_origin_literal_are_relative() {
        let mut c = Content::new(DecimalDigits::LUALATEX);
        c.rule(72 * PT, 700 * PT, 2 * PT, 2 * PT);
        c.literal(LiteralMode::Origin, 79 * PT, 702 * PT, b"R0");
        c.rule(79 * PT, 700 * PT, 2 * PT, 2 * PT);
        assert_eq!(
            text(c),
            "q\n1 0 0 1 71.731 697.385 cm\n0 0 1.993 1.993 re f\nQ\n\
             1 0 0 1 78.705 699.377 cm\nR0\n\
             q\n1 0 0 1 0 -1.992 cm\n0 0 1.993 1.993 re f\nQ\n"
        );
    }

    #[test]
    fn other_literal_modes() {
        let mut c = Content::new(DecimalDigits::LUALATEX);
        a(&mut c, 72 * PT, 700 * PT);
        c.literal(LiteralMode::Direct, 0, 0, b"D1");
        a(&mut c, 79 * PT + 32768, 697 * PT);
        c.literal(LiteralMode::Page, 0, 0, b"P1");
        c.literal(LiteralMode::Text, 0, 0, b"X1");
        a(&mut c, 72 * PT, 700 * PT);
        assert_eq!(
            text(c),
            "BT\n/F15 9.96264 Tf\n1 0 0 1 71.731 697.385 Tm [<001B>]TJ\nD1\n\
             1 0 0 1 79.203 694.396 Tm [<001B>]TJ\nET\nP1\nBT\nX1\n\
             /F15 9.96264 Tf\n1 0 0 1 71.731 697.385 Tm [<001B>]TJ\nET\n"
        );
    }

    #[test]
    fn save_restore_setmatrix() {
        // \kern5pt\pdfextension save\kern5pt\vrule width 2pt\kern 5pt
        // \pdfextension setmatrix{1 0 0 1}\kern5pt\pdfextension restore\kern5pt A
        let y = 700 * PT;
        let mut c = Content::new(DecimalDigits::LUALATEX);
        c.save(77 * PT, y);
        c.rule(82 * PT, 700 * PT - 2 * PT, 2 * PT, 715 * PT / 100);
        c.set_matrix(89 * PT, y, "1 0 0 1");
        c.restore(94 * PT, y);
        a(&mut c, 99 * PT, y);
        let s = text(c);
        assert!(
            s.starts_with("1 0 0 1 76.712 697.385 cm\nq\nq\n1 0 0 1 4.982 -1.993 cm\n"),
            "{s}"
        );
        assert!(
            s.contains(
                "1 0 0 1 11.955 0 cm\n1 0 0 1 0 0 cm\n1 0 0 1 4.982 0 cm\nQ\n\
                            1 0 0 1 -93.649 -697.385 cm\nBT\n"
            ),
            "{s}"
        );
    }

    #[test]
    fn decimal_digits_five() {
        let mut c = Content::new(DecimalDigits::new(5));
        // 10.37pt font at 72.1234pt.
        c.glyph(16, 679608, 1000, 0x1b, 7500, 4726679, 45912411);
        let s = text(c);
        assert!(
            s.contains("/F16 10.331253 Tf\n1 0 0 1 71.85395 697.95048 Tm"),
            "{s}"
        );
    }
}
