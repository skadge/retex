//! Edge structures: pictures and their objects (`mp.w`).
//!
//! A picture is an edge header (`Ext::Edges`) whose `list` is a dummy
//! token node heading the list of graphical objects: fill, stroked and
//! text nodes (`Ext::Gr`), start clip and start bounds nodes
//! (`Ext::Path`) and the matching stop nodes. The header begins like a
//! dash node: `dash_list(h)` is its link, and `dash_y(h)` its `dash_y`.

use crate::Mp;
use crate::codes::*;
use crate::knot::KnotId;
use crate::mp::{X_CODE, Y_CODE};
use crate::node::{Dash, EdgeHeader, Ext, GrObj, NodeId, Str};
use crate::number::Number;

/// The globals of this part of `mp.w`.
#[derive(Clone, Debug, Default)]
pub struct State {}

/// `mp_no_model`.
pub const NO_MODEL: i32 = 1;
/// `mp_grey_model`.
pub const GREY_MODEL: i32 = 3;
/// `mp_rgb_model`.
pub const RGB_MODEL: i32 = 5;
/// `mp_cmyk_model`.
pub const CMYK_MODEL: i32 = 7;
/// `mp_uninitialized_model`.
pub const UNINITIALIZED_MODEL: i32 = 9;

/// `bbtype`: the bounding box is valid for all `truecorners` values.
pub const NO_BOUNDS: i32 = 0;
/// `bbtype`: the bounding box is for `truecorners` ≤ 0.
pub const BOUNDS_SET: i32 = 1;
/// `bbtype`: the bounding box is for `truecorners` > 0.
pub const BOUNDS_UNSET: i32 = 2;

/// A dash pattern as exported (`mp_dash_object`): the lengths of the
/// dashes and gaps in turn, and the offset.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DashObject {
    /// On and off lengths, alternating, starting with a dash.
    pub dashes: Vec<f64>,
    /// The offset of the pattern.
    pub offset: f64,
}

impl Mp {
    /// The graphical object fields of a new object: zero numbers.
    fn new_gr_obj(&self) -> GrObj {
        let z = self.math.zero();
        GrObj {
            color_model: 0,
            red: z,
            green: z,
            blue: z,
            black: z,
            pre_script: None,
            post_script: None,
            path_p: KnotId::NULL,
            pen_p: KnotId::NULL,
            ljoin: 0,
            miterlim: z,
            lcap: 0,
            dash_p: NodeId::NULL,
            dash_scale: z,
            text_p: None,
            font_n: 0,
            width: z,
            height: z,
            depth: z,
            tx: z,
            ty: z,
            txx: z,
            txy: z,
            tyx: z,
            tyy: z,
        }
    }

    /// `clear_color`.
    fn clear_color(g: &mut GrObj, z: Number) {
        g.red = z;
        g.green = z;
        g.blue = z;
        g.black = z;
        g.color_model = UNINITIALIZED_MODEL;
    }

    /// Sets the `ljoin` and `miterlim` fields of a new object.
    fn set_ljoin_miterlim(&self, g: &mut GrObj) {
        let unity = self.math.c.unity_t;
        let lj = self.internal_value(LINEJOIN);
        g.ljoin = if lj.greater(unity) {
            2
        } else if lj.positive() {
            1
        } else {
            0
        };
        let ml = self.internal_value(MITERLIMIT);
        g.miterlim = if ml.less(unity) { unity } else { ml };
    }

    /// `mp_new_fill_node`: a fill node for cyclic path `p`, black.
    pub fn new_fill_node(&mut self, p: KnotId) -> NodeId {
        let mut g = self.new_gr_obj();
        g.path_p = p;
        g.pen_p = KnotId::NULL;
        Self::clear_color(&mut g, self.math.zero());
        g.color_model = UNINITIALIZED_MODEL;
        g.pre_script = None;
        g.post_script = None;
        self.set_ljoin_miterlim(&mut g);
        self.new_node(FILL_NODE_TYPE, 0, Ext::Gr(Box::new(g)))
    }

    /// `mp_free_fill_node`.
    pub fn free_fill_node(&mut self, p: NodeId) {
        let (path, pen) = (self.gr(p).path_p, self.gr(p).pen_p);
        self.toss_knot_list(path);
        if !pen.is_null() {
            self.toss_knot_list(pen);
        }
        self.free_node(p);
    }

    /// `mp_new_stroked_node`: a stroked node for path `p`, with no pen yet.
    pub fn new_stroked_node(&mut self, p: KnotId) -> NodeId {
        let mut g = self.new_gr_obj();
        g.path_p = p;
        g.pen_p = KnotId::NULL;
        g.dash_p = NodeId::NULL;
        g.dash_scale = self.math.c.unity_t;
        Self::clear_color(&mut g, self.math.zero());
        g.pre_script = None;
        g.post_script = None;
        self.set_ljoin_miterlim(&mut g);
        let unity = self.math.c.unity_t;
        let lc = self.internal_value(LINECAP);
        g.lcap = if lc.greater(unity) {
            2
        } else if lc.positive() {
            1
        } else {
            0
        };
        self.new_node(STROKED_NODE_TYPE, 0, Ext::Gr(Box::new(g)))
    }

    /// `mp_free_stroked_node`: frees `p`, returning its dash pattern (an
    /// edge header to dereference) or null.
    pub fn free_stroked_node(&mut self, p: NodeId) -> NodeId {
        let (path, pen, e) = {
            let g = self.gr(p);
            (g.path_p, g.pen_p, g.dash_p)
        };
        self.toss_knot_list(path);
        if !pen.is_null() {
            self.toss_knot_list(pen);
        }
        self.free_node(p);
        e
    }

    /// `mp_sqrt_det`: the square root of `|ad-bc|`, scaled to compensate
    /// for `take_fraction`.
    pub fn sqrt_det(&mut self, a: Number, b: Number, c: Number, d: Number) -> Number {
        let (mut a, mut b, mut c, mut d) = (a, b, c, d);
        let mut maxabs = a.abs();
        for t in [b.abs(), c.abs(), d.abs()] {
            if t.greater(maxabs) {
                maxabs = t;
            }
        }
        let mut s: i32 = 64;
        while maxabs.less(self.math.c.fraction_one_t) && s > 1 {
            a = a.double();
            b = b.double();
            c = c.double();
            d = d.double();
            maxabs = maxabs.double();
            s /= 2;
        }
        let r1 = self.math.take_fraction(a, d);
        let r2 = self.math.take_fraction(b, c);
        let r1 = (r1 - r2).abs();
        let r = self.math.sqrt(r1);
        let ret = self.checked(r);
        ret.multiply_int(s)
    }

    /// `mp_get_pen_scale`: the scale factor of pen `p` (zero for none).
    pub fn get_pen_scale(&mut self, p: KnotId) -> Number {
        if p.is_null() {
            return self.math.zero();
        }
        let k = self.k(p).clone();
        let a = k.left_x - k.x_coord;
        let b = k.right_x - k.x_coord;
        let c = k.left_y - k.y_coord;
        let d = k.right_y - k.y_coord;
        self.sqrt_det(a, b, c, d)
    }

    /// `mp_new_text_node`: a text node for font `f` and string `s`.
    pub fn new_text_node(&mut self, f: &[u8], s: Str) -> NodeId {
        let mut g = self.new_gr_obj();
        g.text_p = Some(s);
        g.font_n = self.find_font(f);
        Self::clear_color(&mut g, self.math.zero());
        g.pre_script = None;
        g.post_script = None;
        g.txx = self.math.c.unity_t;
        g.tyy = self.math.c.unity_t;
        let t = self.new_node(TEXT_NODE_TYPE, 0, Ext::Gr(Box::new(g)));
        self.set_text_box(t);
        t
    }

    /// `mp_free_text_node`.
    pub fn free_text_node(&mut self, p: NodeId) {
        self.free_node(p);
    }

    /// `mp_new_bounds_node`: a node of type `c` (start or stop, clip or
    /// bounds) where `p` is the clipping or `setbounds` path.
    pub fn new_bounds_node(&mut self, p: KnotId, c: u16) -> NodeId {
        match c {
            START_CLIP_NODE_TYPE | START_BOUNDS_NODE_TYPE => self.new_node(c, 0, Ext::Path(p)),
            STOP_CLIP_NODE_TYPE | STOP_BOUNDS_NODE_TYPE => self.new_node(c, 0, Ext::None),
            _ => panic!("new_bounds_node of type {c}"),
        }
    }

    /// `mp_free_start_clip_node`.
    pub fn free_start_clip_node(&mut self, p: NodeId) {
        let k = self.path_p(p);
        self.toss_knot_list(k);
        self.free_node(p);
    }

    /// `mp_free_start_bounds_node`.
    pub fn free_start_bounds_node(&mut self, p: NodeId) {
        let k = self.path_p(p);
        self.toss_knot_list(k);
        self.free_node(p);
    }

    /// `mp_free_stop_clip_node`.
    pub fn free_stop_clip_node(&mut self, p: NodeId) {
        self.free_node(p);
    }

    /// `mp_free_stop_bounds_node`.
    pub fn free_stop_bounds_node(&mut self, p: NodeId) {
        self.free_node(p);
    }

    /// `mp_get_dash_node`.
    pub fn get_dash_node(&mut self) -> NodeId {
        let z = self.math.zero();
        self.new_node(
            DASH_NODE_TYPE,
            0,
            Ext::Dash(Box::new(Dash {
                start_x: z,
                stop_x: z,
                dash_y: z,
                dash_info: NodeId::NULL,
            })),
        )
    }

    /// `dash_list`: the first dash node of an edge header.
    pub fn dash_list(&self, h: NodeId) -> NodeId {
        self.link(h)
    }

    /// `set_dash_list`.
    pub fn set_dash_list(&mut self, h: NodeId, d: NodeId) {
        self.set_link(h, d);
    }

    /// `edge_list`: the dummy node heading the object list of `h`.
    pub fn edge_list(&self, h: NodeId) -> NodeId {
        self.eh(h).list
    }

    /// `bblast`.
    pub fn bblast(&self, h: NodeId) -> NodeId {
        self.eh(h).bblast
    }

    /// `obj_tail`.
    pub fn obj_tail(&self, h: NodeId) -> NodeId {
        self.eh(h).obj_tail
    }

    /// `edge_ref_count`.
    pub fn edge_ref_count(&self, h: NodeId) -> i32 {
        self.eh(h).ref_count
    }

    /// `mp_init_bbox`: initializes the bounding box information of `h`.
    pub fn init_bbox(&mut self, h: NodeId) {
        let inf = self.math.c.inf_t;
        let e = self.ehm(h);
        e.bblast = e.list;
        e.bbtype = NO_BOUNDS;
        e.minx = inf;
        e.miny = inf;
        e.maxx = -inf;
        e.maxy = -inf;
    }

    /// `mp_get_edge_header_node`.
    pub fn get_edge_header_node(&mut self) -> NodeId {
        let z = self.math.zero();
        let list = self.get_token_node();
        self.new_node(
            EDGE_HEADER_NODE_TYPE,
            0,
            Ext::Edges(Box::new((
                Dash {
                    start_x: z,
                    stop_x: z,
                    dash_y: z,
                    dash_info: NodeId::NULL,
                },
                EdgeHeader {
                    minx: z,
                    miny: z,
                    maxx: z,
                    maxy: z,
                    bblast: NodeId::NULL,
                    bbtype: 0,
                    list,
                    obj_tail: NodeId::NULL,
                    ref_count: 0,
                },
            ))),
        )
    }

    /// `mp_init_edges`: initializes an edge header to an empty picture.
    pub fn init_edges(&mut self, h: NodeId) {
        let nd = self.null_dash;
        self.set_dash_list(h, nd);
        let l = self.edge_list(h);
        self.ehm(h).obj_tail = l;
        self.set_link(l, NodeId::NULL);
        self.ehm(h).ref_count = 0;
        self.init_bbox(h);
    }

    /// `add_edge_ref`.
    pub fn add_edge_ref(&mut self, h: NodeId) {
        self.ehm(h).ref_count += 1;
    }

    /// `delete_edge_ref`.
    pub fn delete_edge_ref(&mut self, h: NodeId) {
        if self.edge_ref_count(h) == 0 {
            self.toss_edges(h);
        } else {
            self.ehm(h).ref_count -= 1;
        }
    }

    /// `mp_toss_edges`: frees an edge structure.
    pub fn toss_edges(&mut self, h: NodeId) {
        self.flush_dash_list(h);
        let mut q = self.link(self.edge_list(h));
        while !q.is_null() {
            let p = q;
            q = self.link(q);
            let r = self.toss_gr_object(p);
            if !r.is_null() {
                self.delete_edge_ref(r);
            }
        }
        let l = self.edge_list(h);
        self.free_token_node(l);
        self.free_node(h);
    }

    /// `mp_flush_dash_list`.
    pub fn flush_dash_list(&mut self, h: NodeId) {
        let mut q = self.dash_list(h);
        while q != self.null_dash {
            let p = q;
            q = self.link(q);
            self.free_node(p);
        }
        let nd = self.null_dash;
        self.set_dash_list(h, nd);
    }

    /// `mp_toss_gr_object`: frees a graphical object, returning an edge
    /// structure that needs to be dereferenced, or null.
    pub fn toss_gr_object(&mut self, p: NodeId) -> NodeId {
        let mut e = NodeId::NULL;
        match self.ty(p) {
            FILL_NODE_TYPE => self.free_fill_node(p),
            STROKED_NODE_TYPE => e = self.free_stroked_node(p),
            TEXT_NODE_TYPE => self.free_text_node(p),
            START_CLIP_NODE_TYPE => self.free_start_clip_node(p),
            START_BOUNDS_NODE_TYPE => self.free_start_bounds_node(p),
            STOP_CLIP_NODE_TYPE => self.free_stop_clip_node(p),
            STOP_BOUNDS_NODE_TYPE => self.free_stop_bounds_node(p),
            _ => {}
        }
        e
    }

    /// `mp_private_edges`: a private copy of the edge structure `h`.
    pub fn private_edges(&mut self, h: NodeId) -> NodeId {
        assert_eq!(self.ty(h), EDGE_HEADER_NODE_TYPE);
        if self.edge_ref_count(h) == 0 {
            return h;
        }
        self.ehm(h).ref_count -= 1;
        let first = self.link(self.edge_list(h));
        let hh = self.copy_objects(first, NodeId::NULL);
        // Copy the dash list from `h` to `hh`.
        let mut pp = hh;
        let mut p = self.dash_list(h);
        while p != self.null_dash {
            let d = self.get_dash_node();
            self.set_link(pp, d);
            pp = d;
            let (sx, ex) = (self.start_x(p), self.stop_x(p));
            self.set_start_x(pp, sx);
            self.set_stop_x(pp, ex);
            p = self.link(p);
        }
        let nd = self.null_dash;
        self.set_link(pp, nd);
        let dy = self.dash_y(h);
        self.set_dash_y(hh, dy);
        // Copy the bounding box information from `h` to `hh` and make
        // `bblast(hh)` point into the new object list.
        let e = self.eh(h).clone();
        {
            let ee = self.ehm(hh);
            ee.minx = e.minx;
            ee.miny = e.miny;
            ee.maxx = e.maxx;
            ee.maxy = e.maxy;
            ee.bbtype = e.bbtype;
        }
        let mut p = e.list;
        let mut pp = self.edge_list(hh);
        while p != e.bblast {
            if p.is_null() {
                self.confusion("bblast");
            }
            p = self.link(p);
            pp = self.link(pp);
        }
        self.ehm(hh).bblast = pp;
        hh
    }

    /// `mp_export_dashes`: the dash pattern of stroked node `q` with pen
    /// scale `w`, or `None` if it has none.
    pub fn export_dashes(&mut self, q: NodeId, w: Number) -> Option<DashObject> {
        let h = self.gr(q).dash_p;
        if h.is_null() || self.dash_list(h) == self.null_dash {
            return None;
        }
        let mut p = self.dash_list(h);
        let pen = self.gr(q).pen_p;
        let mut scf = self.get_pen_scale(pen);
        if scf.is_zero() {
            if w.is_zero() {
                scf = self.gr(q).dash_scale;
            } else {
                return None;
            }
        } else {
            let ret = self.math.make_scaled(w, scf);
            let ds = self.gr(q).dash_scale;
            scf = self.math.take_scaled(ret, ds);
        }
        let nd = self.null_dash;
        let v = self.start_x(p) + self.dash_y(h);
        self.set_start_x(nd, v);
        let mut dashes = Vec::new();
        while p != nd {
            let arg1 = self.stop_x(p) - self.start_x(p);
            let ret = self.math.take_scaled(arg1, scf);
            dashes.push(ret.to_double());
            let arg1 = self.start_x(self.link(p)) - self.stop_x(p);
            let ret = self.math.take_scaled(arg1, scf);
            dashes.push(ret.to_double());
            p = self.link(p);
        }
        let dashoff = self.dash_offset(h);
        let ret = self.math.take_scaled(dashoff, scf);
        Some(DashObject {
            dashes,
            offset: ret.to_double(),
        })
    }

    /// `copy_pen`: `mp_make_pen(mp_copy_path(p), false)`.
    pub(crate) fn copy_pen(&mut self, p: KnotId) -> KnotId {
        let h = self.copy_path(p);
        if h.is_null() {
            return h;
        }
        let mut q = h;
        loop {
            let p = q;
            q = self.next_knot(q);
            self.km(q).prev = p;
            if q == h {
                break;
            }
        }
        h
    }

    /// `mp_copy_objects`: a new edge structure with copies of the objects
    /// from `p` up to but not including `q` (null: to the end). It still
    /// needs `init_bbox`.
    pub fn copy_objects(&mut self, mut p: NodeId, q: NodeId) -> NodeId {
        let hh = self.get_edge_header_node();
        let nd = self.null_dash;
        self.set_dash_list(hh, nd);
        self.ehm(hh).ref_count = 0;
        let mut pp = self.edge_list(hh);
        while p != q {
            let mut n = self.n(p).clone();
            n.link = NodeId::NULL;
            let t = self.nodes.alloc(n);
            self.set_link(pp, t);
            pp = t;
            // Fix anything in `pp` that should differ from `p`.
            match self.ty(p) {
                START_CLIP_NODE_TYPE | START_BOUNDS_NODE_TYPE => {
                    let k = self.copy_path(self.path_p(p));
                    self.set_path_p(pp, k);
                }
                FILL_NODE_TYPE => {
                    let k = self.copy_path(self.path_p(p));
                    self.set_path_p(pp, k);
                    let pen = self.gr(p).pen_p;
                    if !pen.is_null() {
                        let k = self.copy_pen(pen);
                        self.grm(pp).pen_p = k;
                    }
                }
                STROKED_NODE_TYPE => {
                    let k = self.copy_path(self.path_p(p));
                    self.set_path_p(pp, k);
                    let k = self.copy_pen(self.gr(p).pen_p);
                    self.grm(pp).pen_p = k;
                    let d = self.gr(pp).dash_p;
                    if !d.is_null() {
                        self.add_edge_ref(d);
                    }
                }
                _ => {}
            }
            p = self.link(p);
        }
        self.ehm(hh).obj_tail = pp;
        self.set_link(pp, NodeId::NULL);
        hh
    }

    /// `mp_skip_1component`: the object after the picture component that
    /// starts at `p`.
    pub fn skip_1component(&mut self, mut p: NodeId) -> NodeId {
        let mut lev = 0;
        loop {
            if is_start_or_stop(self.ty(p)) {
                if is_stop(self.ty(p)) {
                    lev -= 1;
                } else {
                    lev += 1;
                }
            }
            p = self.link(p);
            if lev == 0 {
                return p;
            }
        }
    }

    /// `mp_print_edges`: prints an edge structure in symbolic form.
    pub fn print_edges(&mut self, h: NodeId, s: &str, nuline: bool) {
        self.print_diagnostic("Edge structure", s, nuline);
        let mut p = self.edge_list(h);
        while !self.link(p).is_null() {
            p = self.link(p);
            self.print_ln();
            match self.ty(p) {
                FILL_NODE_TYPE => {
                    self.print("Filled contour ");
                    self.print_obj_color(p);
                    self.print_char(b':');
                    self.print_ln();
                    self.pr_path(self.path_p(p));
                    self.print_ln();
                    let pen = self.gr(p).pen_p;
                    if !pen.is_null() {
                        self.print_join_type(p);
                        self.print(" with pen");
                        self.print_ln();
                        self.pr_pen(pen);
                    }
                }
                STROKED_NODE_TYPE => {
                    self.print("Filled pen stroke ");
                    self.print_obj_color(p);
                    self.print_char(b':');
                    self.print_ln();
                    self.pr_path(self.path_p(p));
                    if !self.gr(p).dash_p.is_null() {
                        self.print_nl("dashed (");
                        self.print_dash_pattern(p);
                    }
                    self.print_ln();
                    // Print join and cap types for stroked node `p`.
                    match self.gr(p).lcap {
                        0 => self.print("butt"),
                        1 => self.print("round"),
                        2 => self.print("square"),
                        _ => self.print("??"),
                    }
                    self.print(" ends, ");
                    self.print_join_type(p);
                    self.print(" with pen");
                    self.print_ln();
                    let pen = self.gr(p).pen_p;
                    if pen.is_null() {
                        self.print("???");
                    } else {
                        self.pr_pen(pen);
                    }
                }
                TEXT_NODE_TYPE => {
                    let g = self.gr(p).clone();
                    self.print_char(b'"');
                    self.print_str(g.text_p.as_deref().unwrap_or(b""));
                    self.print("\" infont \"");
                    let f = self.font_name(g.font_n);
                    self.print_bytes(&f);
                    self.print_char(b'"');
                    self.print_ln();
                    self.print_obj_color(p);
                    self.print("transformed ");
                    self.print_char(b'(');
                    self.print_number(g.tx);
                    self.print_char(b',');
                    self.print_number(g.ty);
                    self.print_char(b',');
                    self.print_number(g.txx);
                    self.print_char(b',');
                    self.print_number(g.txy);
                    self.print_char(b',');
                    self.print_number(g.tyx);
                    self.print_char(b',');
                    self.print_number(g.tyy);
                    self.print_char(b')');
                }
                START_CLIP_NODE_TYPE => {
                    self.print("clipping path:");
                    self.print_ln();
                    self.pr_path(self.path_p(p));
                }
                STOP_CLIP_NODE_TYPE => self.print("stop clipping"),
                START_BOUNDS_NODE_TYPE => {
                    self.print("setbounds path:");
                    self.print_ln();
                    self.pr_path(self.path_p(p));
                }
                STOP_BOUNDS_NODE_TYPE => self.print("end of setbounds"),
                _ => self.print("[unknown object type!]"),
            }
        }
        self.print_nl("End edges");
        if p != self.obj_tail(h) {
            self.print("?");
        }
        self.end_diagnostic(true);
    }

    /// Prints the join type of graphical object `p`.
    fn print_join_type(&mut self, p: NodeId) {
        match self.gr(p).ljoin {
            0 => {
                self.print("mitered joins limited ");
                let m = self.gr(p).miterlim;
                self.print_number(m);
            }
            1 => self.print("round joins"),
            2 => self.print("beveled joins"),
            _ => self.print("?? joins"),
        }
    }

    /// Finishes printing the dash pattern that stroked node `p` refers to.
    fn print_dash_pattern(&mut self, p: NodeId) {
        let pen = self.gr(p).pen_p;
        let ok_to_dash = pen == self.next_knot(pen);
        let scf = if !ok_to_dash {
            self.math.c.unity_t
        } else {
            self.gr(p).dash_scale
        };
        let hhd = self.gr(p).dash_p;
        let mut ppd = self.dash_list(hhd);
        let nd = self.null_dash;
        if ppd == nd || self.dash_y(hhd).negative() {
            self.print(" ??");
        } else {
            let v = self.start_x(ppd) + self.dash_y(hhd);
            self.set_start_x(nd, v);
            while ppd != nd {
                self.print("on ");
                let arg1 = self.stop_x(ppd) - self.start_x(ppd);
                let ret = self.math.take_scaled(arg1, scf);
                self.print_number(ret);
                self.print(" off ");
                let arg1 = self.start_x(self.link(ppd)) - self.stop_x(ppd);
                let ret = self.math.take_scaled(arg1, scf);
                self.print_number(ret);
                ppd = self.link(ppd);
                if ppd != nd {
                    self.print_char(b' ');
                }
            }
            self.print(") shifted ");
            let dashoff = self.dash_offset(hhd);
            let ret = self.math.take_scaled(dashoff, scf);
            self.print_number(-ret);
            if !ok_to_dash || self.dash_y(hhd).is_zero() {
                self.print(" (this will be ignored)");
            }
        }
    }

    /// `mp_print_obj_color`: prints the color of `p` if it isn't black.
    pub fn print_obj_color(&mut self, p: NodeId) {
        let g = self.gr(p).clone();
        // `cyan`, `magenta`, `yellow` and `grey` are `red`, `green`,
        // `blue` and `red`.
        if g.color_model == GREY_MODEL {
            if g.red.positive() {
                self.print("greyed ");
                self.print_char(b'(');
                self.print_number(g.red);
                self.print_char(b')');
            }
        } else if g.color_model == CMYK_MODEL {
            if g.red.positive() || g.green.positive() || g.blue.positive() || g.black.positive() {
                self.print("processcolored ");
                self.print_char(b'(');
                self.print_number(g.red);
                self.print_char(b',');
                self.print_number(g.green);
                self.print_char(b',');
                self.print_number(g.blue);
                self.print_char(b',');
                self.print_number(g.black);
                self.print_char(b')');
            }
        } else if g.color_model == RGB_MODEL
            && (g.red.positive() || g.green.positive() || g.blue.positive())
        {
            self.print("colored ");
            self.print_char(b'(');
            self.print_number(g.red);
            self.print_char(b',');
            self.print_number(g.green);
            self.print_char(b',');
            self.print_number(g.blue);
            self.print_char(b')');
        }
    }

    /// `mp_dash_offset`: the offset of the dash pattern `h`.
    pub fn dash_offset(&mut self, h: NodeId) -> Number {
        if self.dash_list(h) == self.null_dash || self.dash_y(h).negative() {
            self.confusion("dash0");
        }
        let dy = self.dash_y(h);
        if dy.is_zero() {
            self.math.zero()
        } else {
            let mut x = self.start_x(self.dash_list(h));
            x = x.modulo(dy);
            x = -x;
            if x.negative() {
                x = x + dy;
            }
            x
        }
    }

    /// Complains that a dash pattern is too complicated.
    fn dash_pattern_error(&mut self, help: &[&str]) {
        self.back_error(
            "Picture is too complicated to use as a dash pattern",
            help,
            true,
        );
        self.get_x_next();
    }

    /// `mp_make_dashes`: initializes the dash list of `h`; returns `h`, or
    /// null (after dereferencing `h`) if it is not a valid dash pattern.
    pub fn make_dashes(&mut self, h: NodeId) -> NodeId {
        if self.dash_list(h) != self.null_dash {
            return h;
        }
        let found = 'found: {
            let mut y0 = self.math.zero();
            let mut p0 = NodeId::NULL;
            let mut p = self.link(self.edge_list(h));
            while !p.is_null() {
                if self.ty(p) != STROKED_NODE_TYPE {
                    self.dash_pattern_error(&[
                        "When you say `dashed p', picture p should not contain any",
                        "text, filled regions, or clipping paths.  This time it did",
                        "so I'll just make it a solid line instead.",
                    ]);
                    break 'found false;
                }
                let pp = self.path_p(p);
                if p0.is_null() {
                    p0 = p;
                    y0 = self.k(pp).y_coord;
                }
                // Make `d` point to a new dash node created from stroke `p`
                // and path `pp`.
                let (g, g0) = (self.gr(p), self.gr(p0));
                if !g.red.equal(g0.red)
                    || !g.black.equal(g0.black)
                    || !g.green.equal(g0.green)
                    || !g.blue.equal(g0.blue)
                {
                    self.dash_pattern_error(&[
                        "When you say `dashed p', everything in picture p should",
                        "be the same color.  I can't handle your color changes",
                        "so I'll just make it a solid line instead.",
                    ]);
                    break 'found false;
                }
                let mut rr = pp;
                if self.next_knot(pp) != pp {
                    loop {
                        let qq = rr;
                        rr = self.next_knot(rr);
                        if !self.check_retrace(pp, qq, rr) {
                            break 'found false;
                        }
                        if self.k(rr).right_type == ENDPOINT {
                            break;
                        }
                    }
                }
                let d = self.get_dash_node();
                let info = if self.gr(p).dash_p.is_null() {
                    NodeId::NULL
                } else {
                    p
                };
                self.set_dash_info(d, info);
                let (px, rx) = (self.k(pp).x_coord, self.k(rr).x_coord);
                if px.less(rx) {
                    self.set_start_x(d, px);
                    self.set_stop_x(d, rx);
                } else {
                    self.set_start_x(d, rx);
                    self.set_stop_x(d, px);
                }
                // Insert `d` into the dash list.
                let nd = self.null_dash;
                let v = self.stop_x(d);
                self.set_start_x(nd, v);
                let mut dd = h;
                while self.start_x(self.link(dd)).less(self.stop_x(d)) {
                    dd = self.link(dd);
                }
                if dd != h && self.stop_x(dd).greater(self.start_x(d)) {
                    self.x_retrace_error();
                    break 'found false;
                }
                let l = self.link(dd);
                self.set_link(d, l);
                self.set_link(dd, d);
                p = self.link(p);
            }
            if self.dash_list(h) == self.null_dash {
                break 'found false;
            }
            self.split_dashed_dashes(h);
            // Set `dash_y(h)` and merge the first and last dashes if
            // necessary.
            let nd = self.null_dash;
            let mut d = self.dash_list(h);
            while self.link(d) != nd {
                d = self.link(d);
            }
            let dd = self.dash_list(h);
            let v = self.stop_x(d) - self.start_x(dd);
            self.set_dash_y(h, v);
            let absval = y0.abs();
            if absval.greater(self.dash_y(h)) {
                self.set_dash_y(h, absval);
            } else if d != dd {
                let l = self.link(dd);
                self.set_dash_list(h, l);
                let v = self.stop_x(dd) + self.dash_y(h);
                self.set_stop_x(d, v);
                self.free_node(dd);
            }
            true
        };
        if found {
            return h;
        }
        // Flush the dash list, recycle `h` and return null.
        self.flush_dash_list(h);
        self.delete_edge_ref(h);
        NodeId::NULL
    }

    /// Checks for retracing between knots `qq` and `rr` of path `pp`;
    /// false (after the error) if there is a problem.
    fn check_retrace(&mut self, pp: KnotId, qq: KnotId, rr: KnotId) -> bool {
        let x0 = self.k(qq).x_coord;
        let x1 = self.k(qq).right_x;
        let x2 = self.k(rr).left_x;
        let x3 = self.k(rr).x_coord;
        if (x0.greater(x1) || x1.greater(x2) || x2.greater(x3))
            && (x0.less(x1) || x1.less(x2) || x2.less(x3))
        {
            let test = self.math.ab_vs_cd(x2 - x1, x2 - x1, x1 - x0, x3 - x2);
            if test.positive() {
                self.x_retrace_error();
                return false;
            }
        }
        let px = self.k(pp).x_coord;
        if (px.greater(x0) || x0.greater(x3)) && (px.less(x0) || x0.less(x3)) {
            self.x_retrace_error();
            return false;
        }
        true
    }

    /// Scans `dash_list(h)` and deals with any dashes that are themselves
    /// dashed.
    fn split_dashed_dashes(&mut self, h: NodeId) {
        let nd = self.null_dash;
        let mut d = h;
        while self.link(d) != nd {
            let ds = self.dash_info(self.link(d));
            if ds.is_null() {
                d = self.link(d);
                continue;
            }
            let hh = self.gr(ds).dash_p;
            let hsf = self.gr(ds).dash_scale;
            if hh.is_null() {
                self.confusion("dash1");
            }
            if self.dash_y(hh).is_zero() {
                d = self.link(d);
                continue;
            }
            if self.dash_list(hh).is_null() {
                self.confusion("dash1");
            }
            // Replace `mp_link(d)` by a dashed version as determined by
            // edge header `hh` and scale factor `hsf`.
            let dln = self.link(d);
            let mut dd = self.dash_list(hh);
            let dashoff = self.dash_offset(hh);
            let r1 = self.math.take_scaled(hsf, self.start_x(dd));
            let r2 = self.math.take_scaled(hsf, dashoff);
            let r1 = r1 + r2;
            let mut xoff = self.start_x(dln) - r1;
            let r1 = self.math.take_scaled(hsf, self.start_x(dd));
            let r2 = self.math.take_scaled(hsf, self.dash_y(hh));
            self.set_start_x(nd, r1 + r2);
            let v = self.start_x(nd);
            self.set_stop_x(nd, v);
            // Advance `dd` until finding the first dash that overlaps
            // `dln` when offset by `xoff`.
            let mut r1 = self.math.take_scaled(hsf, self.stop_x(dd)) + xoff;
            while r1.less(self.start_x(dln)) {
                dd = self.link(dd);
                r1 = self.math.take_scaled(hsf, self.stop_x(dd)) + xoff;
            }
            while self.start_x(dln).lessequal(self.stop_x(dln)) {
                // If `dd` has fallen off the end, back up to the beginning
                // and fix `xoff`.
                if dd == nd {
                    dd = self.dash_list(hh);
                    let ret = self.math.take_scaled(hsf, self.dash_y(hh));
                    xoff = xoff + ret;
                }
                // Insert a dash between `d` and `dln` for the overlap with
                // the offset version of `dd`.
                let r1 = self.math.take_scaled(hsf, self.start_x(dd)) + xoff;
                if r1.lessequal(self.stop_x(dln)) {
                    let n = self.get_dash_node();
                    self.set_link(d, n);
                    d = n;
                    self.set_link(d, dln);
                    let r1 = self.math.take_scaled(hsf, self.start_x(dd)) + xoff;
                    let v = if self.start_x(dln).greater(r1) {
                        self.start_x(dln)
                    } else {
                        r1
                    };
                    self.set_start_x(d, v);
                    let r1 = self.math.take_scaled(hsf, self.stop_x(dd)) + xoff;
                    let v = if self.stop_x(dln).less(r1) {
                        self.stop_x(dln)
                    } else {
                        r1
                    };
                    self.set_stop_x(d, v);
                }
                dd = self.link(dd);
                let r1 = self.math.take_scaled(hsf, self.start_x(dd));
                self.set_start_x(dln, xoff + r1);
            }
            let l = self.link(dln);
            self.set_link(d, l);
            self.free_node(dln);
        }
    }

    /// `mp_x_retrace_error`.
    pub fn x_retrace_error(&mut self) {
        self.dash_pattern_error(&[
            "When you say `dashed p', every path in p should be monotone",
            "in x and there must be no overlapping.  This failed",
            "so I'll just make it a solid line instead.",
        ]);
    }

    /// `mp_adjust_bbox`: enlarges the bounding box of `h` to include
    /// `bbmin`..`bbmax`.
    pub fn adjust_bbox(&mut self, h: NodeId) {
        let (mn, mx) = (self.bbmin, self.bbmax);
        let e = self.ehm(h);
        if mn[X_CODE].less(e.minx) {
            e.minx = mn[X_CODE];
        }
        if mn[Y_CODE].less(e.miny) {
            e.miny = mn[Y_CODE];
        }
        if mx[X_CODE].greater(e.maxx) {
            e.maxx = mx[X_CODE];
        }
        if mx[Y_CODE].greater(e.maxy) {
            e.maxy = mx[Y_CODE];
        }
    }

    /// `mp_box_ends`: updates the bounding box of `h` for the squared-off
    /// ends of the non-cyclic path `p` stroked with pen `pp`.
    pub fn box_ends(&mut self, mut p: KnotId, pp: KnotId, h: NodeId) {
        if self.k(p).right_type == ENDPOINT {
            return;
        }
        let mut q = self.next_knot(p);
        loop {
            // Make `(dx,dy)` the final direction for the path segment from
            // `q` to `p`. (`mp.w` first looks at the control points, then
            // overwrites the result with the direction from `q`.)
            let (pk, qk) = (self.k(p).clone(), self.k(q).clone());
            let mut dx = pk.x_coord - qk.x_coord;
            let mut dy = pk.y_coord - qk.y_coord;
            let mut d = self.math.pyth_add(dx, dy);
            if d.positive() {
                // Normalize the direction `(dx,dy)` and find the pen offset
                // `(xx,yy)`.
                dx = self.math.make_fraction(dx, d);
                dy = self.math.make_fraction(dy, d);
                self.find_offset(-dy, dx, pp);
                let (xx, yy) = (self.cur_x, self.cur_y);
                for i in 1..=2 {
                    // Use `(dx,dy)` to generate a vertex of the square end
                    // cap and update the bounding box to accommodate it.
                    self.find_offset(dx, dy, pp);
                    let r1 = self.math.take_fraction(xx - self.cur_x, dx);
                    let r2 = self.math.take_fraction(yy - self.cur_y, dy);
                    d = r1 + r2;
                    if (d.negative() && i == 1) || (d.positive() && i == 2) {
                        self.confusion("box_ends");
                    }
                    let r1 = self.math.take_fraction(d, dx);
                    let z = pk.x_coord + self.cur_x + r1;
                    let e = self.ehm(h);
                    if z.less(e.minx) {
                        e.minx = z;
                    }
                    if z.greater(e.maxx) {
                        e.maxx = z;
                    }
                    let r1 = self.math.take_fraction(d, dy);
                    let z = pk.y_coord + self.cur_y + r1;
                    let e = self.ehm(h);
                    if z.less(e.miny) {
                        e.miny = z;
                    }
                    if z.greater(e.maxy) {
                        e.maxy = z;
                    }
                    dx = -dx;
                    dy = -dy;
                }
            }
            if self.k(p).right_type == ENDPOINT {
                return;
            }
            // Advance `p` to the end of the path and make `q` the previous
            // knot.
            loop {
                q = p;
                p = self.next_knot(p);
                if self.k(p).right_type == ENDPOINT {
                    break;
                }
            }
        }
    }

    /// Adds the bounding box of pen `pen` to `bbmin`..`bbmax`.
    fn add_pen_bbox(&mut self, pen: KnotId) {
        let (x0a, y0a) = (self.bbmin[X_CODE], self.bbmin[Y_CODE]);
        let (x1a, y1a) = (self.bbmax[X_CODE], self.bbmax[Y_CODE]);
        self.pen_bbox(pen);
        self.bbmin[X_CODE] = self.bbmin[X_CODE] + x0a;
        self.bbmin[Y_CODE] = self.bbmin[Y_CODE] + y0a;
        self.bbmax[X_CODE] = self.bbmax[X_CODE] + x1a;
        self.bbmax[Y_CODE] = self.bbmax[Y_CODE] + y1a;
    }

    /// `mp_set_bbox`: brings the bounding box of `h` up to date; a call
    /// that is not `top_level` stops at the stop clip node that ends the
    /// current clipping.
    pub fn set_bbox(&mut self, h: NodeId, top_level: bool) {
        // Wipe out any existing bounding box information if `bbtype(h)` is
        // incompatible with `internal[mp_true_corners]`.
        match self.eh(h).bbtype {
            BOUNDS_SET => {
                if self.internal_value(TRUE_CORNERS).positive() {
                    self.init_bbox(h);
                }
            }
            BOUNDS_UNSET => {
                if self.internal_value(TRUE_CORNERS).nonpositive() {
                    self.init_bbox(h);
                }
            }
            _ => {}
        }
        while !self.link(self.bblast(h)).is_null() {
            let mut p = self.link(self.bblast(h));
            self.ehm(h).bblast = p;
            match self.ty(p) {
                STOP_CLIP_NODE_TYPE => {
                    if top_level {
                        self.confusion("bbox");
                    } else {
                        return;
                    }
                }
                FILL_NODE_TYPE => {
                    self.path_bbox(self.path_p(p));
                    let pen = self.gr(p).pen_p;
                    if !pen.is_null() {
                        self.add_pen_bbox(pen);
                    }
                    self.adjust_bbox(h);
                }
                START_BOUNDS_NODE_TYPE => {
                    if self.internal_value(TRUE_CORNERS).positive() {
                        self.ehm(h).bbtype = BOUNDS_UNSET;
                    } else {
                        self.ehm(h).bbtype = BOUNDS_SET;
                        self.path_bbox(self.path_p(p));
                        self.adjust_bbox(h);
                        // Scan to the matching stop bounds node and update
                        // `p` and `bblast(h)`.
                        let mut lev = 1;
                        while lev != 0 {
                            if self.link(p).is_null() {
                                self.confusion("bbox2");
                            }
                            p = self.link(p);
                            if self.ty(p) == START_BOUNDS_NODE_TYPE {
                                lev += 1;
                            } else if self.ty(p) == STOP_BOUNDS_NODE_TYPE {
                                lev -= 1;
                            }
                        }
                        self.ehm(h).bblast = p;
                    }
                }
                STOP_BOUNDS_NODE_TYPE => {
                    if self.internal_value(TRUE_CORNERS).nonpositive() {
                        self.confusion("bbox2");
                    }
                }
                STROKED_NODE_TYPE => {
                    let path = self.path_p(p);
                    self.path_bbox(path);
                    let pen = self.gr(p).pen_p;
                    self.add_pen_bbox(pen);
                    self.adjust_bbox(h);
                    if self.k(path).left_type == ENDPOINT && self.gr(p).lcap == 2 {
                        self.box_ends(path, pen, h);
                    }
                }
                TEXT_NODE_TYPE => {
                    let g = self.gr(p).clone();
                    let arg1 = -g.depth;
                    let x1a = self.math.take_scaled(g.txx, g.width);
                    let y0a = self.math.take_scaled(g.txy, arg1);
                    let y1a = self.math.take_scaled(g.txy, g.height);
                    let mut minx = g.tx;
                    let mut maxx = minx;
                    if y0a.less(y1a) {
                        minx = minx + y0a;
                        maxx = maxx + y1a;
                    } else {
                        minx = minx + y1a;
                        maxx = maxx + y0a;
                    }
                    if x1a.negative() {
                        minx = minx + x1a;
                    } else {
                        maxx = maxx + x1a;
                    }
                    let x1a = self.math.take_scaled(g.tyx, g.width);
                    let arg1 = -g.depth;
                    let y0a = self.math.take_scaled(g.tyy, arg1);
                    let y1a = self.math.take_scaled(g.tyy, g.height);
                    let mut miny = g.ty;
                    let mut maxy = miny;
                    if y0a.less(y1a) {
                        miny = miny + y0a;
                        maxy = maxy + y1a;
                    } else {
                        miny = miny + y1a;
                        maxy = maxy + y0a;
                    }
                    if x1a.negative() {
                        miny = miny + x1a;
                    } else {
                        maxy = maxy + x1a;
                    }
                    self.bbmin = [minx, miny];
                    self.bbmax = [maxx, maxy];
                    self.adjust_bbox(h);
                }
                START_CLIP_NODE_TYPE => {
                    self.path_bbox(self.path_p(p));
                    let (x0a, y0a) = (self.bbmin[X_CODE], self.bbmin[Y_CODE]);
                    let (x1a, y1a) = (self.bbmax[X_CODE], self.bbmax[Y_CODE]);
                    let e = self.eh(h);
                    let (sminx, sminy, smaxx, smaxy) = (e.minx, e.miny, e.maxx, e.maxy);
                    // Reinitialize the bounding box in header `h` and call
                    // `set_bbox` recursively starting at `mp_link(p)`.
                    let inf = self.math.c.inf_t;
                    let e = self.ehm(h);
                    e.minx = inf;
                    e.miny = inf;
                    e.maxx = -inf;
                    e.maxy = -inf;
                    self.set_bbox(h, false);
                    // Clip the bounding box in `h` to the rectangle given
                    // by `x0a`, `x1a`, `y0a`, `y1a`.
                    let e = self.ehm(h);
                    if e.minx.less(x0a) {
                        e.minx = x0a;
                    }
                    if e.miny.less(y0a) {
                        e.miny = y0a;
                    }
                    if e.maxx.greater(x1a) {
                        e.maxx = x1a;
                    }
                    if e.maxy.greater(y1a) {
                        e.maxy = y1a;
                    }
                    self.bbmin = [sminx, sminy];
                    self.bbmax = [smaxx, smaxy];
                    self.adjust_bbox(h);
                }
                _ => {}
            }
        }
        if !top_level {
            self.confusion("bbox");
        }
    }

    // ------------------------------------------------------------------
    // Placeholders for the fonts part of `mp.w` (not ported yet).

    /// `mp_find_font`: the number of font `f`, loading it if needed.
    fn find_font(&mut self, f: &[u8]) -> i32 {
        let _ = f;
        todo!("find_font")
    }

    /// `font_name[f]`.
    fn font_name(&self, f: i32) -> Vec<u8> {
        let _ = f;
        todo!("font_name")
    }
}

/// `has_color`: whether a graphical object has color fields.
pub fn has_color(ty: u16) -> bool {
    ty < START_CLIP_NODE_TYPE
}

/// `has_pen`: whether a graphical object has a `mp_pen_p` field.
pub fn has_pen(ty: u16) -> bool {
    ty < TEXT_NODE_TYPE
}

/// `is_start_or_stop`.
pub fn is_start_or_stop(ty: u16) -> bool {
    ty >= START_CLIP_NODE_TYPE
}

/// `is_stop`.
pub fn is_stop(ty: u16) -> bool {
    ty >= STOP_CLIP_NODE_TYPE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp::LOG_ONLY;
    use crate::number::Mode;

    fn new_mp(mode: Mode) -> Mp {
        let mut mp = Mp::new(mode);
        mp.null_dash = mp.get_dash_node();
        mp.log_opened = true;
        mp.selector = LOG_ONLY;
        mp
    }

    /// A number given as MetaPost prints it.
    fn num(mp: &Mp, x: f64) -> Number {
        match mp.math.mode {
            Mode::Scaled => mp.math.from_scaled((x * 65536.0).round() as i32),
            Mode::Double => mp.math.from_double(x),
        }
    }

    /// An explicit path: each knot is `[x, y, left_x, left_y, right_x,
    /// right_y]`.
    fn path(mp: &mut Mp, cyclic: bool, ks: &[[f64; 6]]) -> KnotId {
        let ids: Vec<KnotId> = ks.iter().map(|_| mp.new_knot()).collect();
        for (i, k) in ks.iter().enumerate() {
            let v: Vec<Number> = k.iter().map(|&x| num(mp, x)).collect();
            let next = ids[(i + 1) % ids.len()];
            let kn = mp.km(ids[i]);
            kn.x_coord = v[0];
            kn.y_coord = v[1];
            kn.left_x = v[2];
            kn.left_y = v[3];
            kn.right_x = v[4];
            kn.right_y = v[5];
            kn.left_type = EXPLICIT;
            kn.right_type = EXPLICIT;
            kn.next = next;
        }
        if !cyclic {
            mp.km(ids[0]).left_type = ENDPOINT;
            mp.km(ids[ids.len() - 1]).right_type = ENDPOINT;
        }
        ids[0]
    }

    /// A polygonal path through `pts`, with straight segments.
    fn poly(mp: &mut Mp, cyclic: bool, pts: &[(f64, f64)]) -> KnotId {
        let n = pts.len();
        let ks: Vec<[f64; 6]> = (0..n)
            .map(|i| {
                let (x, y) = pts[i];
                let (px, py) = pts[(i + n - 1) % n];
                let (nx, ny) = pts[(i + 1) % n];
                [
                    x,
                    y,
                    x + (px - x) / 3.0,
                    y + (py - y) / 3.0,
                    x + (nx - x) / 3.0,
                    y + (ny - y) / 3.0,
                ]
            })
            .collect();
        path(mp, cyclic, &ks)
    }

    /// `pencircle scaled d`.
    fn pencircle(mp: &mut Mp, d: f64) -> KnotId {
        let h = mp.new_knot();
        let d = num(mp, d);
        let k = mp.km(h);
        k.left_x = d;
        k.right_y = d;
        k.next = h;
        k.prev = h;
        h
    }

    fn new_pic(mp: &mut Mp) -> NodeId {
        let h = mp.get_edge_header_node();
        mp.init_edges(h);
        h
    }

    fn append(mp: &mut Mp, h: NodeId, p: NodeId) {
        let t = mp.obj_tail(h);
        mp.set_link(t, p);
        mp.ehm(h).obj_tail = p;
    }

    fn stroke(mp: &mut Mp, h: NodeId, k: KnotId, pen: KnotId) -> NodeId {
        let p = mp.new_stroked_node(k);
        mp.grm(p).pen_p = pen;
        append(mp, h, p);
        p
    }

    fn corners(mp: &mut Mp, h: NodeId) -> String {
        mp.set_bbox(h, true);
        let e = mp.eh(h);
        format!(
            "({},{}) ({},{})",
            e.minx.to_string_mp(),
            e.miny.to_string_mp(),
            e.maxx.to_string_mp(),
            e.maxy.to_string_mp()
        )
    }

    /// What `print_edges` printed, without the diagnostic's first line.
    fn shown(mp: &mut Mp, h: NodeId) -> String {
        mp.log_out.clear();
        mp.print_edges(h, "", false);
        let s = String::from_utf8(mp.log_out.clone()).unwrap();
        s.split_once('\n').unwrap().1.to_string()
    }

    /// The dash list of `h` as `[start,stop]` pairs.
    fn dashes(mp: &Mp, h: NodeId) -> Vec<(String, String)> {
        let mut v = Vec::new();
        let mut d = mp.dash_list(h);
        while d != mp.null_dash {
            v.push((mp.start_x(d).to_string_mp(), mp.stop_x(d).to_string_mp()));
            d = mp.link(d);
        }
        v
    }

    fn text_node(mp: &mut Mp, wd: f64, ht: f64, dp: f64, t: [f64; 6]) -> NodeId {
        let mut g = mp.new_gr_obj();
        g.text_p = Some(Str::from(&b"Ag"[..]));
        g.width = num(mp, wd);
        g.height = num(mp, ht);
        g.depth = num(mp, dp);
        g.tx = num(mp, t[0]);
        g.ty = num(mp, t[1]);
        g.txx = num(mp, t[2]);
        g.txy = num(mp, t[3]);
        g.tyx = num(mp, t[4]);
        g.tyy = num(mp, t[5]);
        mp.new_node(TEXT_NODE_TYPE, 0, Ext::Gr(Box::new(g)))
    }

    #[test]
    fn text_bbox() {
        // `"Ag" infont "cmr10"`, transformed; observed with mpost 2.11.
        let mut mp = new_mp(Mode::Scaled);
        let (wd, ht, dp) = (12.45334, 6.8078, 1.93718);
        for (t, want) in [
            (
                [0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
                "(0,-1.93718) (12.45334,6.8078)",
            ),
            (
                [5.0, -3.0, 1.73206, -1.0, 1.0, 1.73206],
                "(-1.8078,-6.3553) (28.50705,21.24483)",
            ),
            (
                [0.0, 0.0, -1.0, 0.5, 0.0, 1.0],
                "(-13.42194,-1.93718) (3.4039,6.8078)",
            ),
        ] {
            let h = new_pic(&mut mp);
            let p = text_node(&mut mp, wd, ht, dp, t);
            append(&mut mp, h, p);
            assert_eq!(corners(&mut mp, h), want);
            assert_eq!(mp.bblast(h), p);
        }
    }

    /// `dashpattern(on 3 off 2 on 1 off 4)`.
    fn pattern_d(mp: &mut Mp) -> NodeId {
        let h = new_pic(mp);
        let pen = pencircle(mp, 0.0);
        let k = path(
            mp,
            false,
            &[
                [0.0, 10.0, 0.0, 10.0, 1.0, 10.0],
                [3.0, 10.0, 2.0, 10.0, 3.0, 10.0],
            ],
        );
        stroke(mp, h, k, pen);
        let pen = pencircle(mp, 0.0);
        let k = path(
            mp,
            false,
            &[
                [5.0, 10.0, 5.0, 10.0, 5.33333, 10.0],
                [6.0, 10.0, 5.66667, 10.0, 6.0, 10.0],
            ],
        );
        stroke(mp, h, k, pen);
        h
    }

    #[test]
    fn simple_dashes() {
        // Observed with mpost 2.11: `addto P doublepath (0,0)--(100,0)
        // dashed dashpattern(on 3 off 2 on 1 off 4) withpen pencircle
        // scaled 2` shows `dashed (on 3 off 2 on 1 off 4) shifted 0`.
        let mut mp = new_mp(Mode::Scaled);
        let d = pattern_d(&mut mp);
        assert_eq!(mp.make_dashes(d), d);
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(dashes(&mp, d), vec![s("0", "3"), s("5", "6")]);
        assert_eq!(mp.dash_y(d).to_string_mp(), "10");
        let off = mp.dash_offset(d);
        assert!(off.is_zero());

        let pic = new_pic(&mut mp);
        let pen = pencircle(&mut mp, 2.0);
        let k = poly(&mut mp, false, &[(0.0, 0.0), (100.0, 0.0)]);
        let q = stroke(&mut mp, pic, k, pen);
        mp.grm(q).dash_p = d;
        mp.log_out.clear();
        mp.print_dash_pattern(q);
        assert_eq!(
            String::from_utf8(mp.log_out.clone()).unwrap(),
            "on 3 off 2 on 1 off 4) shifted 0"
        );
        let w = mp.get_pen_scale(pen);
        assert_eq!(w.to_string_mp(), "2");
        let e = mp.export_dashes(q, w).unwrap();
        assert_eq!(e.dashes, vec![3.0, 2.0, 1.0, 4.0]);
        assert_eq!(e.offset, 0.0);
    }

    fn nested_dashes(mode: Mode) {
        // `E = dashpattern(on 6 off 4); F = image(draw (0,0)--(20,0)
        // dashed E scaled 0.5);` then `dashed F` with `pencircle`:
        // observed with mpost 2.11 (both number systems), `dashed (on 3
        // off 2 on 3 off 2 on 3 off 2 on 3 off 2) shifted -15`.
        let mut mp = new_mp(mode);
        let e = new_pic(&mut mp);
        let pen = pencircle(&mut mp, 0.0);
        let k = path(
            &mut mp,
            false,
            &[
                [0.0, 10.0, 0.0, 10.0, 2.0, 10.0],
                [6.0, 10.0, 4.0, 10.0, 6.0, 10.0],
            ],
        );
        stroke(&mut mp, e, k, pen);
        assert_eq!(mp.make_dashes(e), e);
        let f = new_pic(&mut mp);
        let pen = pencircle(&mut mp, 0.5);
        let k = poly(&mut mp, false, &[(0.0, 0.0), (20.0, 0.0)]);
        let s = stroke(&mut mp, f, k, pen);
        mp.grm(s).dash_p = e;
        mp.grm(s).dash_scale = num(&mp, 0.5);
        mp.add_edge_ref(e);
        assert_eq!(mp.make_dashes(f), f);
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            dashes(&mp, f),
            vec![s("5", "8"), s("10", "13"), s("15", "18"), s("20", "23")]
        );
        assert_eq!(mp.dash_y(f).to_string_mp(), "20");

        let pic = new_pic(&mut mp);
        let pen = pencircle(&mut mp, 1.0);
        let k = poly(&mut mp, false, &[(0.0, 0.0), (100.0, 0.0)]);
        let q = stroke(&mut mp, pic, k, pen);
        mp.grm(q).dash_p = f;
        mp.log_out.clear();
        mp.print_dash_pattern(q);
        assert_eq!(
            String::from_utf8(mp.log_out.clone()).unwrap(),
            "on 3 off 2 on 3 off 2 on 3 off 2 on 3 off 2) shifted -15"
        );
        let w = mp.get_pen_scale(pen);
        let x = mp.export_dashes(q, w).unwrap();
        assert_eq!(x.dashes, vec![3.0, 2.0, 3.0, 2.0, 3.0, 2.0, 3.0, 2.0]);
        assert_eq!(x.offset, 15.0);
        // Tossing the picture dereferences `F` once.
        mp.add_edge_ref(f);
        mp.toss_edges(pic);
        assert_eq!(mp.edge_ref_count(f), 0);
    }

    #[test]
    fn nested_dashes_scaled() {
        nested_dashes(Mode::Scaled);
    }

    #[test]
    fn nested_dashes_double() {
        nested_dashes(Mode::Double);
    }

    #[test]
    fn bad_dash_patterns() {
        let mut mp = new_mp(Mode::Scaled);
        // Not monotone in x.
        let h = new_pic(&mut mp);
        let pen = pencircle(&mut mp, 0.0);
        let k = poly(&mut mp, false, &[(0.0, 0.0), (10.0, 0.0), (5.0, 0.0)]);
        stroke(&mut mp, h, k, pen);
        assert!(mp.make_dashes(h).is_null());
        let log = String::from_utf8(mp.log_out.clone()).unwrap();
        assert!(log.contains("! Picture is too complicated to use as a dash pattern."));
        assert!(log.contains("in x and there must be no overlapping.  This failed"));
        // Overlapping dashes.
        mp.log_out.clear();
        let h = new_pic(&mut mp);
        for (a, b) in [(0.0, 4.0), (3.0, 6.0)] {
            let pen = pencircle(&mut mp, 0.0);
            let k = poly(&mut mp, false, &[(a, 0.0), (b, 0.0)]);
            stroke(&mut mp, h, k, pen);
        }
        assert!(mp.make_dashes(h).is_null());
        let log = String::from_utf8(mp.log_out.clone()).unwrap();
        assert!(log.contains("in x and there must be no overlapping.  This failed"));
        // A filled region.
        mp.log_out.clear();
        let h = new_pic(&mut mp);
        let k = poly(&mut mp, true, &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)]);
        let p = mp.new_fill_node(k);
        append(&mut mp, h, p);
        assert!(mp.make_dashes(h).is_null());
        let log = String::from_utf8(mp.log_out.clone()).unwrap();
        assert!(log.contains("text, filled regions, or clipping paths.  This time it did"));
        // Two colors.
        mp.log_out.clear();
        let h = new_pic(&mut mp);
        for (a, b) in [(0.0, 1.0), (3.0, 6.0)] {
            let pen = pencircle(&mut mp, 0.0);
            let k = poly(&mut mp, false, &[(a, 0.0), (b, 0.0)]);
            stroke(&mut mp, h, k, pen);
        }
        let last = mp.obj_tail(h);
        mp.grm(last).red = mp.math.c.unity_t;
        assert!(mp.make_dashes(h).is_null());
        let log = String::from_utf8(mp.log_out.clone()).unwrap();
        assert!(log.contains("be the same color.  I can't handle your color changes"));
        // An empty picture: no error.
        mp.log_out.clear();
        let h = new_pic(&mut mp);
        assert!(mp.make_dashes(h).is_null());
        assert!(mp.log_out.is_empty());
    }

    /// The contour of `addto F contour (0,0)..(10,5)..(3,8)..cycle`, as
    /// mpost 2.11 shows it.
    fn contour(mp: &mut Mp) -> KnotId {
        path(
            mp,
            true,
            &[
                [0.0, 0.0, -1.9823, 2.8085, 3.71507, -5.26347],
                [10.0, 5.0, 11.95618, -1.17958, 9.10947, 7.81323],
                [3.0, 8.0, 5.87007, 9.06372, -0.416, 6.73395],
            ],
        )
    }

    const CONTOUR: &str = "\
(0,0)..controls (3.71507,-5.26347) and (11.95618,-1.17958)
 ..(10,5)..controls (9.10947,7.81323) and (5.87007,9.06372)
 ..(3,8)..controls (-0.416,6.73395) and (-1.9823,2.8085)
 ..cycle
";

    const TRIANGLE: &str = "\
(0,0)..controls (0.33333,0) and (0.66667,0)
 ..(1,0)..controls (0.66667,0.33333) and (0.33333,0.66667)
 ..(0,1)..controls (0,0.66667) and (0,0.33333)
 ..cycle
";

    #[test]
    fn print_colored_fills() {
        // Observed with mpost 2.11 (`show K` of five filled triangles).
        let mut mp = new_mp(Mode::Scaled);
        let h = new_pic(&mut mp);
        let colors: [(i32, [f64; 4]); 5] = [
            (RGB_MODEL, [0.2, 0.3, 0.4, 0.0]),
            (GREY_MODEL, [0.5, 0.0, 0.0, 0.0]),
            (CMYK_MODEL, [0.1, 0.0, 0.0, 0.9]),
            (RGB_MODEL, [0.0; 4]),
            (UNINITIALIZED_MODEL, [0.0; 4]),
        ];
        for (model, c) in colors {
            let k = poly(&mut mp, true, &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)]);
            let p = mp.new_fill_node(k);
            let c: Vec<Number> = c.iter().map(|&x| num(&mp, x)).collect();
            let g = mp.grm(p);
            g.color_model = model;
            g.red = c[0];
            g.green = c[1];
            g.blue = c[2];
            g.black = c[3];
            append(&mut mp, h, p);
        }
        let want = format!(
            "Filled contour colored (0.2,0.3,0.4):\n{TRIANGLE}\n\
             Filled contour greyed (0.5):\n{TRIANGLE}\n\
             Filled contour processcolored (0.1,0,0,0.9):\n{TRIANGLE}\n\
             Filled contour :\n{TRIANGLE}\n\
             Filled contour :\n{TRIANGLE}End edges\n\n"
        );
        assert_eq!(shown(&mut mp, h), want);
    }

    /// `C=F; clip C to (5,-5)--(15,-5)--(15,30)--cycle; addto C also F`.
    fn clipped(mp: &mut Mp) -> NodeId {
        let h = new_pic(mp);
        let k = path(
            mp,
            true,
            &[
                [5.0, -5.0, 8.33333, 6.66667, 8.33333, -5.0],
                [15.0, -5.0, 11.66667, -5.0, 15.0, 6.66667],
                [15.0, 30.0, 15.0, 18.33333, 11.66667, 18.33333],
            ],
        );
        let p = mp.new_bounds_node(k, START_CLIP_NODE_TYPE);
        append(mp, h, p);
        let k = contour(mp);
        let p = mp.new_fill_node(k);
        append(mp, h, p);
        let p = mp.new_bounds_node(KnotId::NULL, STOP_CLIP_NODE_TYPE);
        append(mp, h, p);
        let k = contour(mp);
        let p = mp.new_fill_node(k);
        append(mp, h, p);
        h
    }

    fn clipped_shown() -> String {
        format!(
            "clipping path:
(5,-5)..controls (8.33333,-5) and (11.66667,-5)
 ..(15,-5)..controls (15,6.66667) and (15,18.33333)
 ..(15,30)..controls (11.66667,18.33333) and (8.33333,6.66667)
 ..cycle
Filled contour :
{CONTOUR}
stop clipping
Filled contour :
{CONTOUR}End edges\n\n"
        )
    }

    #[test]
    fn print_clipped_picture() {
        // Observed with mpost 2.11.
        let mut mp = new_mp(Mode::Scaled);
        let h = clipped(&mut mp);
        assert_eq!(shown(&mut mp, h), clipped_shown());
    }

    #[test]
    fn copies() {
        let mut mp = new_mp(Mode::Scaled);
        let h = clipped(&mut mp);
        let first = mp.link(mp.edge_list(h));
        let third = mp.link(mp.link(first));
        // One component: the clipping, through its stop node.
        assert_eq!(mp.skip_1component(first), mp.link(third));
        assert_eq!(mp.skip_1component(mp.link(first)), third);
        // A private copy, made when `h` is shared.
        mp.ehm(h).bblast = mp.link(first);
        assert_eq!(mp.private_edges(h), h);
        mp.add_edge_ref(h);
        let hh = mp.private_edges(h);
        assert_ne!(hh, h);
        assert_eq!(mp.edge_ref_count(h), 0);
        assert_eq!(mp.edge_ref_count(hh), 0);
        assert_eq!(shown(&mut mp, hh), clipped_shown());
        let f = mp.link(mp.edge_list(hh));
        assert_ne!(f, first);
        assert_ne!(mp.path_p(f), mp.path_p(first));
        assert_eq!(mp.bblast(hh), mp.link(f));
        assert_eq!(mp.dash_list(hh), mp.null_dash);
        // A partial copy: the clipping only.
        let c = mp.copy_objects(first, mp.link(third));
        mp.init_bbox(c);
        let mut n = 0;
        let mut p = mp.link(mp.edge_list(c));
        while !p.is_null() {
            n += 1;
            p = mp.link(p);
        }
        assert_eq!(n, 3);
        assert_eq!(mp.ty(mp.obj_tail(c)), STOP_CLIP_NODE_TYPE);
        // A dash list is copied too.
        let d = pattern_d(&mut mp);
        mp.make_dashes(d);
        mp.add_edge_ref(d);
        let dd = mp.private_edges(d);
        assert_eq!(dashes(&mp, dd), dashes(&mp, d));
        assert_eq!(mp.dash_y(dd).to_string_mp(), "10");
        mp.toss_edges(dd);
        mp.toss_edges(c);
        mp.toss_edges(hh);
        mp.toss_edges(h);
    }

    #[test]
    fn new_objects() {
        let mut mp = new_mp(Mode::Scaled);
        let unity = mp.math.c.unity_t;
        mp.set_internal(LINEJOIN, unity.double());
        mp.set_internal(LINECAP, unity);
        mp.set_internal(MITERLIMIT, unity.multiply_int(10));
        let p = mp.new_stroked_node(KnotId::NULL);
        let g = mp.gr(p);
        assert_eq!((g.ljoin, g.lcap), (2, 1));
        assert_eq!(g.miterlim.to_string_mp(), "10");
        assert_eq!(g.dash_scale, unity);
        assert_eq!(g.color_model, UNINITIALIZED_MODEL);
        mp.set_internal(MITERLIMIT, unity.half());
        let p = mp.new_fill_node(KnotId::NULL);
        assert_eq!(mp.gr(p).miterlim, unity);
        assert!(has_color(TEXT_NODE_TYPE) && !has_color(START_CLIP_NODE_TYPE));
        assert!(has_pen(STROKED_NODE_TYPE) && !has_pen(TEXT_NODE_TYPE));
        assert!(is_stop(STOP_BOUNDS_NODE_TYPE) && !is_stop(START_BOUNDS_NODE_TYPE));
    }

    #[test]
    fn pen_scale() {
        let mut mp = new_mp(Mode::Scaled);
        for (d, want) in [(1.0, "1"), (2.0, "2"), (0.5, "0.5"), (0.0, "0")] {
            let pen = pencircle(&mut mp, d);
            assert_eq!(mp.get_pen_scale(pen).to_string_mp(), want);
        }
        assert!(mp.get_pen_scale(KnotId::NULL).is_zero());
        let mut mp = new_mp(Mode::Double);
        let pen = pencircle(&mut mp, 3.0);
        assert_eq!(mp.get_pen_scale(pen).to_string_mp(), "3");
    }

    // The bounding boxes below are those observed with mpost 2.11 for
    // `llcorner` and `urcorner`.

    #[test]
    #[ignore = "needs arc.rs (path_bbox) and pens.rs (pen_bbox)"]
    fn stroke_and_fill_bboxes() {
        let mut mp = new_mp(Mode::Scaled);
        // `doublepath (0,0)..(20,10) withpen pencircle scaled 2`.
        let h = new_pic(&mut mp);
        let pen = pencircle(&mut mp, 2.0);
        let k = poly(&mut mp, false, &[(0.0, 0.0), (20.0, 10.0)]);
        stroke(&mut mp, h, k, pen);
        assert_eq!(corners(&mut mp, h), "(-1,-1) (21,11)");
        // `contour (0,0)..(10,5)..(3,8)..cycle`.
        let h = new_pic(&mut mp);
        let k = contour(&mut mp);
        let p = mp.new_fill_node(k);
        append(&mut mp, h, p);
        assert_eq!(corners(&mut mp, h), "(-0.87183,-2.4191) (10.296,8.37639)");
        // `contour (0,0)--(10,0)--(10,10)--cycle withpen pensquare scaled
        // 2`.
        let h = new_pic(&mut mp);
        let k = poly(&mut mp, true, &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
        let p = mp.new_fill_node(k);
        let sq = poly(
            &mut mp,
            true,
            &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)],
        );
        let mut q = sq;
        loop {
            let n = mp.next_knot(q);
            mp.km(n).prev = q;
            q = n;
            if q == sq {
                break;
            }
        }
        mp.grm(p).pen_p = sq;
        append(&mut mp, h, p);
        assert_eq!(corners(&mut mp, h), "(-1,-1) (11,11)");
        // A round and a squared stroke with `pencircle scaled 4`.
        let h = new_pic(&mut mp);
        let pen = pencircle(&mut mp, 4.0);
        let k = poly(&mut mp, false, &[(0.0, 0.0), (10.0, 5.0)]);
        stroke(&mut mp, h, k, pen);
        let pen = pencircle(&mut mp, 4.0);
        let k = poly(&mut mp, false, &[(20.0, 0.0), (30.0, 0.0)]);
        let s = stroke(&mut mp, h, k, pen);
        mp.grm(s).lcap = 2;
        assert_eq!(corners(&mut mp, h), "(-2,-2) (32,7)");
    }

    #[test]
    #[ignore = "needs arc.rs (path_bbox) and pens.rs (pen_bbox)"]
    fn clip_and_bounds_bboxes() {
        let mut mp = new_mp(Mode::Scaled);
        let h = clipped(&mut mp);
        assert_eq!(corners(&mut mp, h), "(-0.87183,-2.4191) (10.296,8.37639)");
        // `C=P; addto C also F; clip C to (5,-5)--(15,-5)--(15,30)--
        // (5,30)--cycle`.
        let h = new_pic(&mut mp);
        let k = poly(
            &mut mp,
            true,
            &[(5.0, -5.0), (15.0, -5.0), (15.0, 30.0), (5.0, 30.0)],
        );
        let p = mp.new_bounds_node(k, START_CLIP_NODE_TYPE);
        append(&mut mp, h, p);
        let pen = pencircle(&mut mp, 2.0);
        let k = poly(&mut mp, false, &[(0.0, 0.0), (20.0, 10.0)]);
        stroke(&mut mp, h, k, pen);
        let k = contour(&mut mp);
        let p = mp.new_fill_node(k);
        append(&mut mp, h, p);
        let p = mp.new_bounds_node(KnotId::NULL, STOP_CLIP_NODE_TYPE);
        append(&mut mp, h, p);
        assert_eq!(corners(&mut mp, h), "(5,-2.4191) (15,11)");
        // `B=P; setbounds B to (1,1)--(2,1)--(2,2)--cycle; addto B also
        // F`, with `truecorners` 0 and 1.
        let h = new_pic(&mut mp);
        let k = poly(&mut mp, true, &[(1.0, 1.0), (2.0, 1.0), (2.0, 2.0)]);
        let p = mp.new_bounds_node(k, START_BOUNDS_NODE_TYPE);
        append(&mut mp, h, p);
        let pen = pencircle(&mut mp, 2.0);
        let k = poly(&mut mp, false, &[(0.0, 0.0), (20.0, 10.0)]);
        stroke(&mut mp, h, k, pen);
        let p = mp.new_bounds_node(KnotId::NULL, STOP_BOUNDS_NODE_TYPE);
        append(&mut mp, h, p);
        let k = contour(&mut mp);
        let p = mp.new_fill_node(k);
        append(&mut mp, h, p);
        assert_eq!(corners(&mut mp, h), "(-0.87183,-2.4191) (10.296,8.37639)");
        assert_eq!(mp.eh(h).bbtype, BOUNDS_SET);
        let unity = mp.math.c.unity_t;
        mp.set_internal(TRUE_CORNERS, unity);
        assert_eq!(corners(&mut mp, h), "(-1,-2.4191) (21,11)");
        assert_eq!(mp.eh(h).bbtype, BOUNDS_UNSET);
    }

    #[test]
    #[ignore = "needs pens.rs (pr_pen)"]
    fn print_dashed_stroke() {
        // Observed with mpost 2.11.
        let mut mp = new_mp(Mode::Scaled);
        let unity = mp.math.c.unity_t;
        mp.set_internal(LINEJOIN, unity);
        mp.set_internal(LINECAP, unity);
        let d = pattern_d(&mut mp);
        mp.make_dashes(d);
        let h = new_pic(&mut mp);
        let pen = pencircle(&mut mp, 2.0);
        let k = path(
            &mut mp,
            false,
            &[
                [0.0, 0.0, 0.0, 0.0, 33.33333, 0.0],
                [100.0, 0.0, 66.66667, 0.0, 100.0, 0.0],
            ],
        );
        let q = stroke(&mut mp, h, k, pen);
        mp.grm(q).dash_p = d;
        assert_eq!(
            shown(&mut mp, h),
            "Filled pen stroke :
(0,0)..controls (33.33333,0) and (66.66667,0)
 ..(100,0)
dashed (on 3 off 2 on 1 off 4) shifted 0
round ends, round joins with pen
pencircle transformed (0,0,2,0,0,2)
End edges\n\n"
        );
    }
}
