//! Shipping pictures out (`mp.w`, "Shipping pictures out"): the figures as
//! mplib exports them (`mp_edge_object` and the graphic objects of
//! `psout.w`), `mp_gr_export`, `mp_gr_import` and `mp_ship_out`.
//!
//! The library model is luamplib's: `shipout` exports the picture into a
//! [`Figure`] and appends it to the figures of the current result; no
//! PostScript, SVG or PNG is written. The numbers are `f64`, converted
//! with `number_to_double` as `mp.w` does. The doc comments name the Lua
//! fields of LuaTeX's `mplib` that each value becomes (`fig:objects()`,
//! `fig:boundingbox()`, ...).

use crate::Mp;
use crate::codes::*;
use crate::edges::{CMYK_MODEL, DashObject, GREY_MODEL, RGB_MODEL, UNINITIALIZED_MODEL};
use crate::knot::KnotId;
use crate::mp::NEW_STRING;
use crate::node::{NodeId, Str};

/// The globals of this part of `mp.w`.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// `total_shipped`: the number of `ship_out` operations completed.
    pub total_shipped: i32,
}

/// A knot of an exported path or pen (`mp_gr_knot_data`). In Lua, a
/// table of the path or pen array.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GrKnot {
    /// `x_coord`.
    pub x_coord: f64,
    /// `y_coord`.
    pub y_coord: f64,
    /// `left_x`: the precontrol point.
    pub left_x: f64,
    /// `left_y`.
    pub left_y: f64,
    /// `right_x`: the postcontrol point.
    pub right_x: f64,
    /// `right_y`.
    pub right_y: f64,
    /// `left_type`: the Lua field is `"endpoint"` when this is
    /// [`ENDPOINT`] and absent otherwise. LuaTeX shows no types for the
    /// knots of pens.
    pub left_type: u16,
    /// `right_type`: as [`GrKnot::left_type`].
    pub right_type: u16,
    /// `originator` (not visible in Lua; `mp_export_knot` leaves it
    /// zero).
    pub originator: u8,
}

/// An exported path or pen: its knots in order, the last one linked back
/// to the first (a path is open when the first knot's `left_type` is
/// [`ENDPOINT`]). In Lua, the array of knot tables `path`, `htap`, `pen`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GrPath {
    /// The knots.
    pub knots: Vec<GrKnot>,
}

impl GrPath {
    /// Whether the path is a cycle (no endpoint).
    pub fn is_cycle(&self) -> bool {
        self.knots.first().is_some_and(|k| k.left_type != ENDPOINT)
    }

    /// `pen_is_elliptical`: whether this pen is a (transformed) ellipse,
    /// a single knot; the Lua `pen` table then has `type="elliptical"`.
    pub fn is_elliptical(&self) -> bool {
        self.knots.len() == 1
    }
}

/// The color of an object (`mp_color` and `color_model`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    /// `color_model`: `mp_no_model`, `mp_grey_model`, `mp_rgb_model` or
    /// `mp_cmyk_model` (an uninitialized color takes `defaultcolormodel`
    /// at the shipout).
    pub model: u8,
    /// `a_val`: grey, red or cyan.
    pub a: f64,
    /// `b_val`: green or magenta.
    pub b: f64,
    /// `c_val`: blue or yellow.
    pub c: f64,
    /// `d_val`: black.
    pub d: f64,
}

impl Color {
    /// The Lua `color` array: no values without a model, one for grey,
    /// three for RGB, four for CMYK.
    pub fn values(&self) -> Vec<f64> {
        match self.model as i32 {
            GREY_MODEL => vec![self.a],
            RGB_MODEL => vec![self.a, self.b, self.c],
            CMYK_MODEL => vec![self.a, self.b, self.c, self.d],
            _ => Vec::new(),
        }
    }
}

/// A filled contour (`mp_fill_object`); Lua type `"fill"`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FillObject {
    /// `path`: the contour, or with a polygonal pen the envelope.
    pub path: GrPath,
    /// `htap`: with a polygonal pen, the envelope of the reversed path.
    pub htap: Option<GrPath>,
    /// `pen`.
    pub pen: Option<GrPath>,
    /// `color`.
    pub color: Color,
    /// `linejoin`.
    pub ljoin: u8,
    /// `miterlimit`.
    pub miterlim: f64,
    /// `prescript`.
    pub pre_script: Option<Vec<u8>>,
    /// `postscript`.
    pub post_script: Option<Vec<u8>>,
}

/// A stroked path (`mp_stroked_object`); Lua type `"outline"`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StrokedObject {
    /// `path`: the path, or with a polygonal pen the envelope to fill.
    pub path: GrPath,
    /// `pen`.
    pub pen: Option<GrPath>,
    /// `color`.
    pub color: Color,
    /// `linejoin`.
    pub ljoin: u8,
    /// `linecap`.
    pub lcap: u8,
    /// `miterlimit`.
    pub miterlim: f64,
    /// `dash`: `{dashes = {on, off, ...}, offset = ...}`.
    pub dash: Option<DashObject>,
    /// `prescript`.
    pub pre_script: Option<Vec<u8>>,
    /// `postscript`.
    pub post_script: Option<Vec<u8>>,
}

/// A typeset string (`mp_text_object`); Lua type `"text"`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextObject {
    /// `text`.
    pub text: Vec<u8>,
    /// `font_n`: the internal font number (not visible in Lua).
    pub font_n: i32,
    /// `font`: the font's TFM name.
    pub font_name: Vec<u8>,
    /// `dsize`: the design size, in PostScript points.
    pub font_dsize: f64,
    /// `color`.
    pub color: Color,
    /// `width`.
    pub width: f64,
    /// `height`.
    pub height: f64,
    /// `depth`.
    pub depth: f64,
    /// `transform[1]`.
    pub tx: f64,
    /// `transform[2]`.
    pub ty: f64,
    /// `transform[3]`.
    pub txx: f64,
    /// `transform[5]`.
    pub txy: f64,
    /// `transform[4]`.
    pub tyx: f64,
    /// `transform[6]`.
    pub tyy: f64,
    /// `prescript`.
    pub pre_script: Option<Vec<u8>>,
    /// `postscript`.
    pub post_script: Option<Vec<u8>>,
}

impl TextObject {
    /// The Lua `transform` array: `{tx, ty, txx, tyx, txy, tyy}`.
    pub fn transform(&self) -> [f64; 6] {
        [self.tx, self.ty, self.txx, self.tyx, self.txy, self.tyy]
    }
}

/// A graphic object of a figure (`mp_graphic_object` and its variants).
#[derive(Clone, Debug, PartialEq)]
pub enum GrObject {
    /// `mp_fill_code`.
    Fill(FillObject),
    /// `mp_stroked_code`.
    Outline(StrokedObject),
    /// `mp_text_code`.
    Text(TextObject),
    /// `mp_start_clip_code` (`mp_clip_object`): the clipping path, Lua
    /// field `path`.
    StartClip(GrPath),
    /// `mp_start_bounds_code` (`mp_bounds_object`): the `setbounds` path,
    /// Lua field `path`.
    StartBounds(GrPath),
    /// `mp_stop_clip_code`.
    StopClip,
    /// `mp_stop_bounds_code`.
    StopBounds,
    /// `mp_special_code` (`mp_special_object`): the string of a
    /// `special` command, Lua field `prescript`.
    Special(Vec<u8>),
}

impl GrObject {
    /// `gr_type`: the object code (1 to 8).
    pub fn code(&self) -> i32 {
        match self {
            GrObject::Fill(_) => 1,
            GrObject::Outline(_) => 2,
            GrObject::Text(_) => 3,
            GrObject::StartClip(_) => 4,
            GrObject::StartBounds(_) => 5,
            GrObject::StopClip => 6,
            GrObject::StopBounds => 7,
            GrObject::Special(_) => 8,
        }
    }

    /// The Lua `type` field.
    pub fn type_name(&self) -> &'static str {
        match self {
            GrObject::Fill(_) => "fill",
            GrObject::Outline(_) => "outline",
            GrObject::Text(_) => "text",
            GrObject::StartClip(_) => "start_clip",
            GrObject::StartBounds(_) => "start_bounds",
            GrObject::StopClip => "stop_clip",
            GrObject::StopBounds => "stop_bounds",
            GrObject::Special(_) => "special",
        }
    }

    /// `mplib.pen_info(obj)`: the characteristics of the pen of a fill or
    /// outline object that has one ([`pen_info`]).
    pub fn pen_info(&self, fused: bool) -> Option<PenInfo> {
        match self {
            GrObject::Fill(f) => f.pen.as_ref().map(|p| pen_info(&f.path, p, fused)),
            GrObject::Outline(s) => s.pen.as_ref().map(|p| pen_info(&s.path, p, fused)),
            _ => None,
        }
    }
}

/// What `mplib.pen_info` returns: the pen as a transformed circle of
/// diameter `width`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PenInfo {
    /// `width`.
    pub width: f64,
    /// `sx`.
    pub sx: f64,
    /// `rx`.
    pub rx: f64,
    /// `ry`.
    pub ry: f64,
    /// `sy`.
    pub sy: f64,
    /// `tx`.
    pub tx: f64,
    /// `ty`.
    pub ty: f64,
}

/// `aspect_bound` of `psout.w`.
const ASPECT_BOUND: f64 = 10.0 / 65536.0;

/// `mp_gr_coord_rangeOK` (`psout.w`): whether the `x` (or else `y`)
/// coordinates of path `h` stay within a range of `dz`.
fn coord_range_ok(h: &GrPath, x: bool, dz: f64) -> bool {
    let n = h.knots.len();
    if n == 0 {
        return true;
    }
    let c = |k: &GrKnot| {
        if x {
            (k.x_coord, k.left_x, k.right_x)
        } else {
            (k.y_coord, k.left_y, k.right_y)
        }
    };
    let mut zlo = c(&h.knots[0]).0;
    let mut zhi = zlo;
    // Make `zlo..zhi` include `z`; false if `zhi-zlo>dz`.
    let mut take = |z: f64| {
        if z < zlo {
            zlo = z;
        } else if z > zhi {
            zhi = z;
        }
        zhi - zlo <= dz
    };
    let mut i = 0;
    while h.knots[i].right_type != ENDPOINT {
        if !take(c(&h.knots[i]).2) {
            return false;
        }
        i = (i + 1) % n;
        let (z, l, _) = c(&h.knots[i]);
        if !take(l) || !take(z) {
            return false;
        }
        if i == 0 {
            break;
        }
    }
    true
}

/// `mplib.pen_info`: the pen's first knot as the center of an ellipse,
/// the image of a circle of diameter `width` under `[sx rx ry sy]`.
///
/// LuaTeX's computation is not in the allowed sources; this one was
/// derived from `psout.w` (the stroke width and transformation of
/// `mp_gr_fix_graphics_state` and `mp_gr_stroke_ellipse`) and checked on
/// LuaTeX's results: the width is the pen's horizontal extent `wx` or its
/// vertical one `wy`: `wy` if the path keeps within `wx` horizontally,
/// `wx` if it keeps within `wy` vertically (unless the other is more than
/// 6553.6 times larger), the larger one if both or neither; a scale
/// smaller than 0.0001 in magnitude becomes 0.0001.
///
/// With `fused` ([`crate::number::Math::fused`]), `a*a+b*b` is computed
/// with a fused multiply-add, as in LuaTeX binaries built for x86-64 with
/// FMA contraction (Debian's and Ubuntu's).
pub fn pen_info(path: &GrPath, pen: &GrPath, fused: bool) -> PenInfo {
    let Some(p) = pen.knots.first() else {
        return PenInfo::default();
    };
    let norm = |a: f64, b: f64| {
        if fused {
            a.mul_add(a, b * b).sqrt()
        } else {
            (a * a + b * b).sqrt()
        }
    };
    // Set `wx` and `wy` to the width and height of the pen's bounding box.
    let (wx, wy) = if p.right_x == p.x_coord && p.left_y == p.y_coord {
        ((p.left_x - p.x_coord).abs(), (p.right_y - p.y_coord).abs())
    } else {
        (
            norm(p.left_x - p.x_coord, p.right_x - p.x_coord),
            norm(p.left_y - p.y_coord, p.right_y - p.y_coord),
        )
    };
    let (mut tx, mut ty) = (1.0, 1.0);
    if coord_range_ok(path, true, wx) {
        ty = ASPECT_BOUND;
    }
    if coord_range_ok(path, false, wy) {
        tx = ASPECT_BOUND;
    }
    let width = if wy / ty >= wx / tx { wy } else { wx };
    let mut txx = p.left_x - p.x_coord;
    let mut tyx = p.left_y - p.y_coord;
    let mut txy = p.right_x - p.x_coord;
    let mut tyy = p.right_y - p.y_coord;
    if width == 0.0 {
        txx = 1.0;
        tyy = 1.0;
    } else {
        txx /= width;
        tyx /= width;
        txy /= width;
        tyy /= width;
    }
    let floor = |v: f64| if v.abs() < 0.0001 { 0.0001 } else { v };
    PenInfo {
        width,
        sx: floor(txx),
        rx: tyx,
        ry: txy,
        sy: floor(tyy),
        tx: p.x_coord,
        ty: p.y_coord,
    }
}

/// A figure shipped out (`mp_edge_object`); in Lua, an entry of the
/// result's `fig` array.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Figure {
    /// `fig:objects()`.
    pub objects: Vec<GrObject>,
    /// `fig:filename()`: the file name the PostScript output would have
    /// had in stand-alone mode.
    pub filename: String,
    /// `fig:boundingbox()[1]`.
    pub minx: f64,
    /// `fig:boundingbox()[2]`.
    pub miny: f64,
    /// `fig:boundingbox()[3]`.
    pub maxx: f64,
    /// `fig:boundingbox()[4]`.
    pub maxy: f64,
    /// `fig:width()`: `charwd`.
    pub width: f64,
    /// `fig:height()`: `charht`.
    pub height: f64,
    /// `fig:depth()`: `chardp`.
    pub depth: f64,
    /// `fig:italcorr()`: `charic`.
    pub ital_corr: f64,
    /// `fig:charcode()`: `charcode`, rounded.
    pub charcode: i32,
}

impl Figure {
    /// `fig:boundingbox()`: `{llx, lly, urx, ury}` (`minx > maxx` for an
    /// empty picture).
    pub fn boundingbox(&self) -> [f64; 4] {
        [self.minx, self.miny, self.maxx, self.maxy]
    }
}

/// `mp_xstrdup` of a MetaPost string: up to its first null byte.
fn c_str(s: &[u8]) -> Vec<u8> {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    s[..n].to_vec()
}

/// A bounding box coordinate as `mp_gr_export` exports it: zero when
/// tiny.
fn snap(v: f64) -> f64 {
    if v.abs() < 0.00001 { 0.0 } else { v }
}

impl Mp {
    /// `mp_export_knot`: knot `p` as doubles.
    ///
    /// (In `mp.w`, both types are copied through the `info` member of the
    /// union that holds them.)
    pub fn export_knot(&self, p: KnotId) -> GrKnot {
        let k = self.k(p);
        GrKnot {
            x_coord: k.x_coord.to_double(),
            y_coord: k.y_coord.to_double(),
            left_x: k.left_x.to_double(),
            left_y: k.left_y.to_double(),
            right_x: k.right_x.to_double(),
            right_y: k.right_y.to_double(),
            left_type: k.left_type,
            right_type: k.right_type,
            originator: 0,
        }
    }

    /// `mp_export_path`: a copy of path `p` as doubles.
    pub fn export_path(&self, p: KnotId) -> GrPath {
        let mut knots = vec![self.export_knot(p)];
        let mut pp = self.next_knot(p);
        while pp != p {
            knots.push(self.export_knot(pp));
            pp = self.next_knot(pp);
        }
        GrPath { knots }
    }

    /// `mp_export_knot_list`.
    pub fn export_knot_list(&self, p: KnotId) -> Option<GrPath> {
        if p.is_null() {
            None
        } else {
            Some(self.export_path(p))
        }
    }

    /// `mp_import_knot`: knot `p` as a new knot, not linked.
    pub fn import_knot(&mut self, p: &GrKnot) -> KnotId {
        let q = self.new_knot();
        let m = &self.math;
        let (x, y) = (m.from_double(p.x_coord), m.from_double(p.y_coord));
        let (lx, ly) = (m.from_double(p.left_x), m.from_double(p.left_y));
        let (rx, ry) = (m.from_double(p.right_x), m.from_double(p.right_y));
        let k = self.km(q);
        k.x_coord = x;
        k.y_coord = y;
        k.left_x = lx;
        k.left_y = ly;
        k.right_x = rx;
        k.right_y = ry;
        k.left_type = p.left_type;
        k.right_type = p.right_type;
        q
    }

    /// `mp_import_path` (and `mp_import_knot_list`): an exported path as
    /// a cyclic knot list.
    pub fn import_knot_list(&mut self, p: &GrPath) -> KnotId {
        let Some((first, rest)) = p.knots.split_first() else {
            return KnotId::NULL;
        };
        let q = self.import_knot(first);
        let mut qq = q;
        for k in rest {
            let n = self.import_knot(k);
            self.km(qq).next = n;
            qq = n;
        }
        self.km(qq).next = q;
        q
    }

    /// `export_color`: the color of object `p`, black in the
    /// `defaultcolormodel` if it is uninitialized.
    fn export_color(&self, p: NodeId) -> Color {
        let g = self.gr(p);
        if g.color_model == UNINITIALIZED_MODEL {
            let model = self.internal_value(DEFAULT_COLOR_MODEL).to_scaled() / 65536;
            let unity = self.math.c.unity_t.to_scaled();
            let black = if model == CMYK_MODEL { unity } else { 0 };
            Color {
                model: model as u8,
                a: 0.0,
                b: 0.0,
                c: 0.0,
                d: black as f64 / 65536.0,
            }
        } else {
            Color {
                model: g.color_model as u8,
                a: g.red.to_double(),
                b: g.green.to_double(),
                c: g.blue.to_double(),
                d: g.black.to_double(),
            }
        }
    }

    /// `export_scripts`: the prescript and postscript of object `p`.
    fn export_scripts(&self, p: NodeId) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        let g = self.gr(p);
        let f = |s: &Option<Str>| s.as_ref().map(|s| c_str(s));
        (f(&g.pre_script), f(&g.post_script))
    }

    /// `mp_gr_export`: edge structure `h` as a figure.
    pub fn gr_export(&mut self, h: NodeId) -> Figure {
        self.set_bbox(h, true);
        let e = self.eh(h);
        let (minx, miny, maxx, maxy) = (e.minx, e.miny, e.maxx, e.maxy);
        let filename = self.get_output_file_name();
        let mut hh = Figure {
            objects: Vec::new(),
            filename,
            minx: snap(minx.to_double()),
            miny: snap(miny.to_double()),
            maxx: snap(maxx.to_double()),
            maxy: snap(maxy.to_double()),
            charcode: self.internal_value(CHAR_CODE).round_unscaled(),
            width: self.internal_value(CHAR_WD).to_double(),
            height: self.internal_value(CHAR_HT).to_double(),
            depth: self.internal_value(CHAR_DP).to_double(),
            ital_corr: self.internal_value(CHAR_IC).to_double(),
        };
        // Export pending specials.
        let mut p = self.link(self.spec_head);
        while !p.is_null() {
            let s = self.value_str(p).unwrap_or_else(|| (&b""[..]).into());
            hh.objects.push(GrObject::Special(c_str(&s)));
            p = self.link(p);
        }
        let l = self.link(self.spec_head);
        self.flush_token_list(l);
        self.set_link(self.spec_head, NodeId::NULL);
        self.last_pending = self.spec_head;
        let mut p = self.link(self.edge_list(h));
        while !p.is_null() {
            let hq = match self.ty(p) {
                FILL_NODE_TYPE => GrObject::Fill(self.export_fill(p)),
                STROKED_NODE_TYPE => GrObject::Outline(self.export_stroked(p)),
                TEXT_NODE_TYPE => GrObject::Text(self.export_text(p)),
                START_CLIP_NODE_TYPE => {
                    GrObject::StartClip(self.export_knot_list(self.path_p(p)).unwrap_or_default())
                }
                START_BOUNDS_NODE_TYPE => {
                    GrObject::StartBounds(self.export_knot_list(self.path_p(p)).unwrap_or_default())
                }
                STOP_CLIP_NODE_TYPE => GrObject::StopClip,
                _ => GrObject::StopBounds,
            };
            hh.objects.push(hq);
            p = self.link(p);
        }
        hh
    }

    /// The fill node case of `mp_gr_export`.
    fn export_fill(&mut self, p: NodeId) -> FillObject {
        let g = self.gr(p);
        let (pen_p, path_p, ljoin, miterlim) = (g.pen_p, g.path_p, g.ljoin, g.miterlim);
        let pen = self.export_knot_list(pen_p);
        let _ = self.get_pen_scale(pen_p); // "whats the point ?"
        let mut htap = None;
        let path = if pen_p.is_null() || self.pen_is_elliptical(pen_p) {
            self.export_knot_list(path_p)
        } else {
            let pc = self.copy_path(path_p);
            let pp = self.make_envelope(pc, pen_p, ljoin as u16, 0, miterlim);
            let path = self.export_knot_list(pp);
            self.toss_knot_list(pp);
            let pc = self.htap_ypoc(path_p);
            let pp = self.make_envelope(pc, pen_p, ljoin as u16, 0, miterlim);
            htap = self.export_knot_list(pp);
            self.toss_knot_list(pp);
            path
        };
        let (pre_script, post_script) = self.export_scripts(p);
        FillObject {
            path: path.unwrap_or_default(),
            htap,
            pen,
            color: self.export_color(p),
            ljoin,
            miterlim: miterlim.to_double(),
            pre_script,
            post_script,
        }
    }

    /// The stroked node case of `mp_gr_export`.
    fn export_stroked(&mut self, p: NodeId) -> StrokedObject {
        let g = self.gr(p);
        let (pen_p, path_p, ljoin, lcap, miterlim) =
            (g.pen_p, g.path_p, g.ljoin, g.lcap, g.miterlim);
        let pen = self.export_knot_list(pen_p);
        let d_width = self.get_pen_scale(pen_p);
        let path = if self.pen_is_elliptical(pen_p) {
            self.export_knot_list(path_p)
        } else {
            let mut pc = self.copy_path(path_p);
            let mut t = lcap as u16;
            if self.k(pc).left_type != ENDPOINT {
                let (x, y) = (self.k(pc).x_coord, self.k(pc).y_coord);
                let r = self.insert_knot(pc, x, y);
                self.km(r).left_type = ENDPOINT;
                self.km(pc).right_type = ENDPOINT;
                pc = self.next_knot(pc);
                t = 1;
            }
            let pc = self.make_envelope(pc, pen_p, ljoin as u16, t, miterlim);
            let path = self.export_knot_list(pc);
            self.toss_knot_list(pc);
            path
        };
        let (pre_script, post_script) = self.export_scripts(p);
        StrokedObject {
            path: path.unwrap_or_default(),
            pen,
            color: self.export_color(p),
            ljoin,
            lcap,
            miterlim: miterlim.to_double(),
            dash: self.export_dashes(p, d_width),
            pre_script,
            post_script,
        }
    }

    /// The text node case of `mp_gr_export`.
    fn export_text(&mut self, p: NodeId) -> TextObject {
        let g = self.gr(p).clone();
        let f = g.font_n;
        let (pre_script, post_script) = self.export_scripts(p);
        TextObject {
            text: g.text_p.as_deref().unwrap_or_default().to_vec(),
            font_n: f,
            font_name: c_str(&self.font_name(f)),
            font_dsize: self.font_dsize(f) as f64 / 65536.0,
            color: self.export_color(p),
            width: g.width.to_double(),
            height: g.height.to_double(),
            depth: g.depth.to_double(),
            tx: g.tx.to_double(),
            ty: g.ty.to_double(),
            txx: g.txx.to_double(),
            txy: g.txy.to_double(),
            tyx: g.tyx.to_double(),
            tyy: g.tyy.to_double(),
            pre_script,
            post_script,
        }
    }

    /// `mp_gr_import`: an exported picture as an edge structure. It is
    /// only used for `glyph`, and only imports the fills without pen.
    pub fn gr_import(&mut self, hh: Figure) -> NodeId {
        let h = self.get_edge_header_node();
        self.init_edges(h);
        let ph = self.edge_list(h);
        let mut pt = ph;
        let m = &self.math;
        let bb = [
            m.from_double(hh.minx),
            m.from_double(hh.miny),
            m.from_double(hh.maxx),
            m.from_double(hh.maxy),
        ];
        let e = self.ehm(h);
        (e.minx, e.miny, e.maxx, e.maxy) = (bb[0], bb[1], bb[2], bb[3]);
        for p in &hh.objects {
            if let GrObject::Fill(f) = p
                && f.pen.is_none()
            {
                let pn = self.new_fill_node(KnotId::NULL);
                let k = self.import_knot_list(&f.path);
                self.grm(pn).path_p = k;
                self.grm(pn).color_model = GREY_MODEL;
                let turns = self.turn_cycles(k);
                if turns.negative() {
                    self.grm(pn).red = self.math.c.unity_t;
                    self.set_link(pt, pn);
                    pt = pn;
                } else {
                    self.grm(pn).red = self.math.zero();
                    let l = self.link(ph);
                    self.set_link(pn, l);
                    self.set_link(ph, pn);
                    if ph == pt {
                        pt = pn;
                    }
                }
            }
        }
        h
    }

    /// `mp_ship_out`: outputs edge structure `h`.
    pub fn ship_out(&mut self, h: NodeId) {
        let c = self.internal_value(CHAR_CODE).round_unscaled();
        // Begin the progress report for the output of picture `c`.
        if self.term_offset as i64 > self.max_print_line as i64 - 6 {
            self.print_ln();
        } else if self.term_offset > 0 || self.file_offset > 0 {
            self.print_char(b' ');
        }
        self.print_char(b'[');
        if c >= 0 {
            self.print_int(c as i64);
        }
        self.shipout_backend(h);
        // End progress report.
        self.print_char(b']');
        self.export.total_shipped += 1;
        if self.internal_value(TRACING_OUTPUT).positive() {
            self.print_edges(h, " (just shipped out)", true);
        }
    }

    /// `mplib_shipout_backend`: exports `h` and appends it to the
    /// figures of the result.
    fn shipout_backend(&mut self, h: NodeId) {
        let hh = self.gr_export(h);
        self.shipped.push(hh);
    }

    /// `@<Explain what output files were written@>`, in the library.
    pub fn explain_output_files(&mut self) {
        let n = self.export.total_shipped;
        if n > 0 {
            self.print_nl("");
            self.print_int(n as i64);
            self.print(" figure");
            if n > 1 {
                self.print_char(b's');
            }
            self.print(" created.");
        }
    }

    /// `mp_append_to_template`: internal `c` in a file name template.
    fn append_to_template(&mut self, ff: usize, c: u16, rounding: bool) {
        let it = &self.internal[c as usize];
        if it.ty == STRING_TYPE {
            let s = it.s.clone().unwrap_or_else(|| (&b""[..]).into());
            self.print_str(&c_str(&s));
        } else if it.ty == KNOWN {
            if rounding {
                let cc = self.internal_value(c).round_unscaled();
                // `print_with_leading_zeroes`.
                let g = self.cur_string.len();
                self.print_int(cc as i64);
                let g = self.cur_string.len() - g;
                if ff > g {
                    self.cur_string.truncate(self.cur_string.len() - g);
                    for _ in g..ff {
                        self.print_char(b'0');
                    }
                    self.print_int(cc as i64);
                }
            } else {
                let v = self.internal_value(c);
                self.print_number(v);
            }
        }
    }

    /// `mp_set_output_file_name`: sets `name_of_file` to the output file
    /// name of picture `c` (from `outputtemplate`); returns the extension.
    pub fn set_output_file_name(&mut self, c: i32) -> String {
        if self.job_name.is_none() {
            self.open_log_file();
        }
        let Some(ftemplate) = self.internal[OUTPUT_TEMPLATE as usize].s.clone() else {
            let s = if c < 0 {
                ".ps".to_string()
            } else {
                format!(".{c}")
            };
            self.pack_job_name(&s);
            return self.name_of_file.clone();
        };
        let saved_char_code = self.internal_value(CHAR_CODE);
        let v = self.math.c.unity_t.multiply_int(c);
        self.set_internal(CHAR_CODE, v);
        if self.internal[JOB_NAME as usize].s.is_none() {
            if self.job_name.is_none() {
                self.job_name = Some("mpout".into());
            }
            self.fix_up_job_name();
        }
        let old_setting = self.selector;
        self.selector = NEW_STRING;
        let mut n: Vec<u8> = Vec::new();
        let mut i = 0;
        let len = ftemplate.len();
        while i < len {
            let mut f: usize = 0;
            if ftemplate[i] == b'%' {
                loop {
                    i += 1;
                    if i >= len {
                        break;
                    }
                    match ftemplate[i] {
                        b'j' => self.append_to_template(f, JOB_NAME, true),
                        b'c' => {
                            if self.internal_value(CHAR_CODE).negative() {
                                self.print("ps");
                            } else {
                                self.append_to_template(f, CHAR_CODE, true);
                            }
                        }
                        b'o' => self.append_to_template(f, OUTPUT_FORMAT, true),
                        b'd' => self.append_to_template(f, DAY, true),
                        b'm' => self.append_to_template(f, MONTH, true),
                        b'y' => self.append_to_template(f, YEAR, true),
                        b'H' => self.append_to_template(f, HOUR, true),
                        b'M' => self.append_to_template(f, MINUTE, true),
                        b'{' => self.template_lookup(&ftemplate, &mut i, f),
                        d @ b'0'..=b'9' => {
                            if f < 10 {
                                f = f * 10 + (d - b'0') as usize;
                            }
                            continue;
                        }
                        b'%' => self.print_char(b'%'),
                        x => {
                            let err = format!(
                                "requested format ({}) in outputtemplate is unknown.",
                                x as char
                            );
                            self.warn(&err);
                            self.print_char(x);
                        }
                    }
                    break;
                }
            } else {
                if ftemplate[i] == b'.' && n.is_empty() {
                    n = self.make_string().to_vec();
                }
                self.print_char(ftemplate[i]);
            }
            i += 1;
        }
        let mut s = self.make_string().to_vec();
        self.set_internal(CHAR_CODE, saved_char_code);
        self.selector = old_setting;
        if n.is_empty() {
            n = std::mem::take(&mut s);
        }
        let ss = String::from_utf8_lossy(&s).into_owned();
        let nn = String::from_utf8_lossy(&n).into_owned();
        self.pack_file_name(&nn, "", &ss);
        ss
    }

    /// The `%{name}` case of `mp_set_output_file_name`: the internal
    /// named between the braces, `i` at the `{`.
    fn template_lookup(&mut self, ftemplate: &[u8], i: &mut usize, f: usize) {
        let len = ftemplate.len();
        let mut l = 0;
        let frst = *i + 1;
        while *i < len {
            *i += 1;
            if *i < len && ftemplate[*i] == b'}' {
                break;
            }
            l += 1;
        }
        if l == 0 {
            return;
        }
        let id = ftemplate[frst..(frst + l).min(len)].to_vec();
        let p = self.syms.lookup(&id, false);
        let ids = String::from_utf8_lossy(&id).into_owned();
        if p.is_null() {
            let err = format!("requested identifier ({ids}) in outputtemplate not found.");
            self.warn(&err);
        } else if self.eq_type(p) == INTERNAL_QUANTITY {
            if self.equiv(p) == OUTPUT_TEMPLATE as i32 {
                self.warn("The appearance of outputtemplate inside outputtemplate is ignored.");
            } else {
                let q = self.equiv(p) as u16;
                self.append_to_template(f, q, false);
            }
        } else {
            let err = format!("requested identifier ({ids}) in outputtemplate is not an internal.");
            self.warn(&err);
        }
    }

    /// `mp_get_output_file_name`: the output file name of the current
    /// picture.
    pub fn get_output_file_name(&mut self) -> String {
        let saved_name = self.name_of_file.clone();
        let c = self.internal_value(CHAR_CODE).round_unscaled();
        let _ = self.set_output_file_name(c);
        let f = self.name_of_file.clone();
        self.pack_file_name(&saved_name, "", "");
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::number::Mode;

    fn knot(x: f64, y: f64) -> GrKnot {
        GrKnot {
            x_coord: x,
            y_coord: y,
            left_x: x,
            left_y: y,
            right_x: x,
            right_y: y,
            left_type: EXPLICIT,
            right_type: EXPLICIT,
            originator: 0,
        }
    }

    fn fill(pts: &[(f64, f64)]) -> GrObject {
        GrObject::Fill(FillObject {
            path: GrPath {
                knots: pts.iter().map(|&(x, y)| knot(x, y)).collect(),
            },
            ..FillObject::default()
        })
    }

    /// `mp_gr_import` (for `glyph`): counterclockwise fills go to the front
    /// in black, clockwise ones to the end in white; the rest is left out.
    #[test]
    fn import_fills() {
        let mut mp = Mp::new(Mode::Scaled);
        let ccw = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)];
        let cw = [(0.0, 0.0), (1.0, 1.0), (1.0, 0.0)];
        let fig = Figure {
            objects: vec![
                fill(&ccw),
                GrObject::StopClip,
                fill(&cw),
                GrObject::Special(b"s".to_vec()),
            ],
            minx: 0.0,
            miny: 0.0,
            maxx: 1.0,
            maxy: 1.5,
            ..Figure::default()
        };
        let h = mp.gr_import(fig);
        assert_eq!(mp.eh(h).maxy.to_double(), 1.5);
        let first = mp.link(mp.edge_list(h));
        let second = mp.link(first);
        assert!(mp.link(second).is_null());
        assert_eq!(mp.gr(first).red.to_double(), 0.0);
        assert_eq!(mp.gr(second).red.to_double(), 1.0);
        assert_eq!(mp.gr(second).color_model, GREY_MODEL);
        let k = mp.path_p(first);
        assert_eq!(mp.export_path(k).knots[1].x_coord, 1.0);
        assert_eq!(mp.export_path(k).knots[1].y_coord, 0.0);
    }
}
