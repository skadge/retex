//! The current expression and capsules: stashing and unstashing,
//! printing, flushing and recycling values (`mp.w`, "Introduction to the
//! parsing routines").

use crate::Mp;
use crate::codes::*;
use crate::deps::Value;
use crate::knot::KnotId;
use crate::mp::*;
use crate::node::{Data, NodeId, Str};
use crate::number::Number;

/// Whether `t` is one of the `unknown_types`.
pub fn is_unknown_type(t: u16) -> bool {
    matches!(
        t,
        UNKNOWN_BOOLEAN | UNKNOWN_STRING | UNKNOWN_PEN | UNKNOWN_PICTURE | UNKNOWN_PATH
    )
}

/// Whether a value of type `t` is kept in a capsule node of its own
/// (`cur_exp` points to it).
fn in_capsule(t: u16) -> bool {
    is_unknown_type(t)
        || matches!(
            t,
            TRANSFORM_TYPE
                | COLOR_TYPE
                | PAIR_TYPE
                | DEPENDENT
                | PROTO_DEPENDENT
                | INDEPENDENT
                | CMYKCOLOR_TYPE
        )
}

/// `mp_print_type`'s names.
pub fn type_string(t: u16) -> String {
    match t {
        UNDEFINED => "undefined",
        VACUOUS => "vacuous",
        BOOLEAN_TYPE => "boolean",
        UNKNOWN_BOOLEAN => "unknown boolean",
        STRING_TYPE => "string",
        UNKNOWN_STRING => "unknown string",
        PEN_TYPE => "pen",
        UNKNOWN_PEN => "unknown pen",
        PATH_TYPE => "path",
        UNKNOWN_PATH => "unknown path",
        PICTURE_TYPE => "picture",
        UNKNOWN_PICTURE => "unknown picture",
        TRANSFORM_TYPE => "transform",
        COLOR_TYPE => "color",
        CMYKCOLOR_TYPE => "cmykcolor",
        PAIR_TYPE => "pair",
        KNOWN => "known numeric",
        DEPENDENT => "dependent",
        PROTO_DEPENDENT => "proto-dependent",
        NUMERIC_TYPE => "numeric",
        INDEPENDENT => "independent",
        TOKEN_LIST => "token list",
        STRUCTURED => "mp_structured",
        UNSUFFIXED_MACRO => "unsuffixed macro",
        SUFFIXED_MACRO => "suffixed macro",
        SYMBOL_NODE => "symbol node",
        TOKEN_NODE_TYPE => "token node",
        VALUE_NODE_TYPE => "value node",
        ATTR_NODE_TYPE => "attribute node",
        SUBSCR_NODE_TYPE => "subscript node",
        PAIR_NODE_TYPE => "pair node",
        TRANSFORM_NODE_TYPE => "transform node",
        COLOR_NODE_TYPE => "color node",
        CMYKCOLOR_NODE_TYPE => "cmykcolor node",
        FILL_NODE_TYPE => "fill node",
        STROKED_NODE_TYPE => "stroked node",
        TEXT_NODE_TYPE => "text node",
        START_CLIP_NODE_TYPE => "start clip node",
        START_BOUNDS_NODE_TYPE => "start bounds node",
        STOP_CLIP_NODE_TYPE => "stop clip node",
        STOP_BOUNDS_NODE_TYPE => "stop bounds node",
        DASH_NODE_TYPE => "dash node",
        DEP_NODE_TYPE => "dependency node",
        IF_NODE_TYPE => "if node",
        EDGE_HEADER_NODE_TYPE => "edge header node",
        _ => return format!("<unknown type {t}>"),
    }
    .to_string()
}

impl Mp {
    /// A fresh value (`memset` and `new_number`).
    pub(crate) fn new_value(&self) -> Value {
        Value {
            ty: 0,
            data: Data {
                n: self.math.zero(),
                ..Data::default()
            },
        }
    }

    /// `mp_print_type`.
    pub(crate) fn print_type(&mut self, t: u16) {
        if t <= EDGE_HEADER_NODE_TYPE {
            let s = type_string(t);
            self.print(&s);
        } else {
            self.print("unknown");
        }
    }

    /// `mp_make_string`: the string printed since `NEW_STRING` began.
    pub(crate) fn make_string(&mut self) -> Str {
        std::mem::take(&mut self.cur_string).into()
    }

    // ------------------------------------------------------------------
    // The current expression.

    /// `cur_exp_value_boolean`.
    pub(crate) fn cur_exp_value_boolean(&self) -> i32 {
        self.cur_exp.data.n.to_int()
    }

    /// `cur_exp_value_number`.
    pub(crate) fn cur_exp_value_number(&self) -> Number {
        self.cur_exp.data.n
    }

    /// `cur_exp_node`.
    pub(crate) fn cur_exp_node(&self) -> NodeId {
        self.cur_exp.data.node
    }

    /// `cur_exp_str`.
    pub(crate) fn cur_exp_str(&self) -> Str {
        self.cur_exp
            .data
            .str
            .clone()
            .unwrap_or_else(|| (&b""[..]).into())
    }

    /// `cur_exp_knot`.
    pub(crate) fn cur_exp_knot(&self) -> KnotId {
        self.cur_exp.data.p
    }

    /// `mp->cur_exp.type`.
    pub(crate) fn cur_exp_type(&self) -> u16 {
        self.cur_exp.ty
    }

    /// Sets `mp->cur_exp.type`.
    pub(crate) fn set_cur_exp_type(&mut self, t: u16) {
        self.cur_exp.ty = t;
    }

    fn clear_cur_exp_data(&mut self) {
        self.cur_exp.data.node = NodeId::NULL;
        self.cur_exp.data.str = None;
        self.cur_exp.data.p = KnotId::NULL;
    }

    /// `set_cur_exp_value_scaled`.
    pub(crate) fn set_cur_exp_value_scaled(&mut self, v: i32) {
        self.clear_cur_exp_data();
        self.cur_exp.data.n = self.math.from_scaled(v);
    }

    /// `set_cur_exp_value_boolean`.
    pub(crate) fn set_cur_exp_value_boolean(&mut self, v: i32) {
        self.clear_cur_exp_data();
        self.cur_exp.data.n = self.math.from_int(v);
    }

    /// `set_cur_exp_value_number`.
    pub(crate) fn set_cur_exp_value_number(&mut self, v: Number) {
        self.clear_cur_exp_data();
        self.cur_exp.data.n = v;
    }

    /// `set_cur_exp_node`.
    pub(crate) fn set_cur_exp_node(&mut self, p: NodeId) {
        self.clear_cur_exp_data();
        self.cur_exp.data.node = p;
        self.cur_exp.data.n = self.math.zero();
    }

    /// `set_cur_exp_str`.
    pub(crate) fn set_cur_exp_str(&mut self, s: Str) {
        self.clear_cur_exp_data();
        self.cur_exp.data.str = Some(s);
        self.cur_exp.data.n = self.math.zero();
    }

    /// `set_cur_exp_knot`.
    pub(crate) fn set_cur_exp_knot(&mut self, p: KnotId) {
        self.clear_cur_exp_data();
        self.cur_exp.data.p = p;
        self.cur_exp.data.n = self.math.zero();
    }

    /// `mp_stash_cur_exp`: the current expression as a capsule (with link
    /// `MP_VOID`); the current type becomes vacuous.
    pub(crate) fn stash_cur_exp(&mut self) -> NodeId {
        let exp_type = self.cur_exp.ty;
        let p = if in_capsule(exp_type) {
            self.cur_exp_node()
        } else {
            let p = self.get_value_node();
            self.set_name_type(p, CAPSULE);
            self.set_ty(p, exp_type);
            let n = self.cur_exp_value_number();
            self.set_value_number(p, n);
            if let Some(s) = self.cur_exp.data.str.clone() {
                self.set_value_str(p, Some(s));
            } else if !self.cur_exp_knot().is_null() {
                let k = self.cur_exp_knot();
                self.set_value_knot(p, k);
            } else if !self.cur_exp_node().is_null() {
                let n = self.cur_exp_node();
                self.set_value_node(p, n);
            }
            p
        };
        self.cur_exp.ty = VACUOUS;
        self.set_link(p, NodeId::VOID);
        p
    }

    /// `mp_unstash_cur_exp`: makes capsule `p` the current expression.
    pub(crate) fn unstash_cur_exp(&mut self, p: NodeId) {
        let t = self.ty(p);
        self.cur_exp.ty = t;
        if in_capsule(t) {
            self.set_cur_exp_node(p);
            return;
        }
        match t {
            TOKEN_LIST | PICTURE_TYPE => {
                let n = self.value_node(p);
                self.set_cur_exp_node(n);
            }
            PATH_TYPE | PEN_TYPE => {
                let k = self.value_knot(p);
                self.set_cur_exp_knot(k);
            }
            STRING_TYPE => {
                let s = self.value_str(p).unwrap_or_else(|| (&b""[..]).into());
                self.set_cur_exp_str(s);
            }
            BOOLEAN_TYPE | KNOWN => {
                let n = self.value_number(p);
                self.set_cur_exp_value_number(n);
            }
            _ => {
                let n = self.value_number(p);
                self.set_cur_exp_value_number(n);
                if !self.value_knot(p).is_null() {
                    let k = self.value_knot(p);
                    self.set_cur_exp_knot(k);
                } else if !self.value_node(p).is_null() {
                    let n = self.value_node(p);
                    self.set_cur_exp_node(n);
                } else if let Some(s) = self.value_str(p) {
                    self.set_cur_exp_str(s);
                }
            }
        }
        self.free_value_node(p);
    }

    /// `mp_print_exp`: an expression in abbreviated form (`p` null: the
    /// current one); `verbosity` 0 abbreviates dependency lists, more than
    /// 1 shows paths, pens and pictures in full.
    pub(crate) fn print_exp(&mut self, p: NodeId, verbosity: u16) {
        let (p, restore) = if p.is_null() {
            (self.stash_cur_exp(), true)
        } else {
            (p, false)
        };
        let t = self.ty(p);
        let mut v = NodeId::NULL;
        let mut vv = self.math.zero();
        if t < DEPENDENT {
            if t != VACUOUS && t != KNOWN && !self.value_node(p).is_null() {
                v = self.value_node(p);
            } else {
                vv = self.value_number(p);
            }
        } else if t < INDEPENDENT {
            v = self.dep_list(p);
        }
        match t {
            VACUOUS => self.print("vacuous"),
            BOOLEAN_TYPE => {
                if vv.to_boolean() == TRUE_CODE as i32 {
                    self.print("true");
                } else {
                    self.print("false");
                }
            }
            NUMERIC_TYPE => self.print_undefined_variable(t, v, p),
            t if is_unknown_type(t) => self.print_undefined_variable(t, v, p),
            STRING_TYPE => {
                self.print_char(b'"');
                let s = self.value_str(p).unwrap_or_else(|| (&b""[..]).into());
                self.print_str(&s);
                self.print_char(b'"');
            }
            PEN_TYPE | PATH_TYPE | PICTURE_TYPE => {
                if verbosity <= 1 {
                    self.print_type(t);
                } else {
                    if self.selector == TERM_AND_LOG
                        && self.internal_value(TRACING_ONLINE).nonpositive()
                    {
                        self.selector = TERM_ONLY;
                        self.print_type(t);
                        self.print(" (see the transcript file)");
                        self.selector = TERM_AND_LOG;
                    }
                    match t {
                        PEN_TYPE => {
                            let k = self.value_knot(p);
                            self.print_pen(k, "", false);
                        }
                        PATH_TYPE => {
                            let k = self.value_knot(p);
                            self.print_path(k, "", false);
                        }
                        _ => self.print_edges(v, "", false),
                    }
                }
            }
            TRANSFORM_TYPE | COLOR_TYPE | PAIR_TYPE | CMYKCOLOR_TYPE => {
                if vv.is_zero() && v.is_null() {
                    self.print_type(t);
                } else {
                    let parts: &[usize] = match t {
                        PAIR_TYPE => &[0, 1],
                        COLOR_TYPE => &[0, 1, 2],
                        CMYKCOLOR_TYPE => &[0, 1, 2, 3],
                        // tx, ty, xx, xy, yx, yy
                        _ => &[0, 1, 2, 4, 3, 5],
                    };
                    self.print_char(b'(');
                    for (k, &i) in parts.iter().enumerate() {
                        if k > 0 {
                            self.print_char(b',');
                        }
                        let w = self.part(v, i);
                        self.print_big_node_item(w, verbosity);
                    }
                    self.print_char(b')');
                }
            }
            KNOWN => self.print_number(vv),
            DEPENDENT | PROTO_DEPENDENT => self.print_dp(t, v, verbosity),
            INDEPENDENT => self.print_variable_name(p),
            _ => self.confusion("exp"),
        }
        if restore {
            self.unstash_cur_exp(p);
        }
    }

    fn print_undefined_variable(&mut self, t: u16, mut v: NodeId, p: NodeId) {
        self.print_type(t);
        if !v.is_null() {
            self.print_char(b' ');
            while self.name_type(v) == CAPSULE && v != p {
                v = self.value_node(v);
            }
            self.print_variable_name(v);
        }
    }

    fn print_big_node_item(&mut self, v: NodeId, verbosity: u16) {
        if self.ty(v) == KNOWN {
            let n = self.value_number(v);
            self.print_number(n);
        } else if self.ty(v) == INDEPENDENT {
            self.print_variable_name(v);
        } else {
            let (t, d) = (self.ty(v), self.dep_list(v));
            self.print_dp(t, d, verbosity);
        }
    }

    /// `mp_print_dp`.
    pub(crate) fn print_dp(&mut self, t: u16, p: NodeId, verbosity: u16) {
        let q = self.link(p);
        if self.dep_info(q).is_null() || verbosity > 0 {
            self.print_dependency(p, t);
        } else {
            self.print("linearform");
        }
    }

    /// `mp_disp_err`: shows an expression above an error message.
    pub(crate) fn disp_err(&mut self, p: NodeId) {
        self.print_nl(">> ");
        self.print_exp(p, 1);
    }

    /// `mp_flush_cur_exp`: recycles the current expression and makes `v`
    /// the current (known) one.
    pub(crate) fn flush_cur_exp(&mut self, v: Value) {
        let t = self.cur_exp.ty;
        if in_capsule(t) {
            let n = self.cur_exp_node();
            self.recycle_value(n);
            self.free_value_node(n);
        } else {
            match t {
                PEN_TYPE | PATH_TYPE => {
                    let k = self.cur_exp_knot();
                    self.toss_knot_list(k);
                }
                PICTURE_TYPE => {
                    let n = self.cur_exp_node();
                    self.delete_edge_ref(n);
                }
                _ => {}
            }
        }
        self.cur_exp = v;
        self.cur_exp.ty = KNOWN;
    }

    /// `mp_recycle_value`: releases what value node `p` holds; it becomes
    /// undefined.
    pub(crate) fn recycle_value(&mut self, p: NodeId) {
        if p.is_null() || p == NodeId::VOID {
            return;
        }
        let t = self.ty(p);
        match t {
            VACUOUS | BOOLEAN_TYPE | KNOWN | NUMERIC_TYPE | STRING_TYPE => {}
            t if is_unknown_type(t) => self.ring_delete(p),
            PATH_TYPE | PEN_TYPE => {
                let k = self.value_knot(p);
                self.toss_knot_list(k);
            }
            PICTURE_TYPE => {
                let n = self.value_node(p);
                self.delete_edge_ref(n);
            }
            CMYKCOLOR_TYPE | PAIR_TYPE | COLOR_TYPE | TRANSFORM_TYPE => {
                let q = self.value_node(p);
                if !q.is_null() {
                    let n = match t {
                        PAIR_TYPE => 2,
                        COLOR_TYPE => 3,
                        CMYKCOLOR_TYPE => 4,
                        _ => 6,
                    };
                    // The C code recycles and frees the parts in the order
                    // of the structure (cmykcolor frees black before
                    // yellow, which does not matter here).
                    let parts: Vec<NodeId> = (0..n).map(|i| self.part(q, i)).collect();
                    let order: Vec<usize> = if t == TRANSFORM_TYPE {
                        vec![0, 1, 2, 4, 3, 5]
                    } else {
                        (0..n).collect()
                    };
                    for &i in &order {
                        self.recycle_value(parts[i]);
                    }
                    for &i in &order {
                        self.free_value_node(parts[i]);
                    }
                    self.free_node(q);
                }
            }
            DEPENDENT | PROTO_DEPENDENT => {
                let mut qq = self.dep_list(p);
                while !self.dep_info(qq).is_null() {
                    qq = self.link(qq);
                }
                let pd = self.prev_dep(p);
                let l = self.link(qq);
                self.set_link(pd, l);
                self.set_prev_dep(l, pd);
                self.set_link(qq, NodeId::NULL);
                let d = self.dep_list(p);
                self.flush_node_list(d);
            }
            INDEPENDENT => self.recycle_independent(p),
            TOKEN_LIST | STRUCTURED => self.confusion("recycle"),
            UNSUFFIXED_MACRO | SUFFIXED_MACRO => {
                let n = self.value_node(p);
                self.delete_mac_ref(n);
            }
            _ => {}
        }
        self.set_ty(p, UNDEFINED);
    }

    /// `@<Recycle an independent variable@>`.
    fn recycle_independent(&mut self, p: NodeId) {
        let mut t: u16;
        let z = self.math.zero();
        let (dep, proto) = (DEPENDENT as usize, PROTO_DEPENDENT as usize);
        self.max_c[dep] = z;
        self.max_c[proto] = z;
        self.max_link[dep] = NodeId::NULL;
        self.max_link[proto] = NodeId::NULL;
        let mut q = self.link(self.dep_head);
        while q != self.dep_head {
            let mut s = self.temp_head;
            let dl = self.dep_list(q);
            self.set_link(s, dl);
            let mut r;
            loop {
                r = self.link(s);
                if self.dep_info(r).is_null() {
                    break;
                }
                if self.dep_info(r) != p {
                    s = r;
                } else {
                    t = self.ty(q);
                    let ti = t as usize;
                    if self.link(s) == self.dep_list(q) {
                        let l = self.link(r);
                        self.set_dep_list(q, l);
                    }
                    let l = self.link(r);
                    self.set_link(s, l);
                    self.set_dep_info(r, q);
                    let test = self.dep_value(r).abs();
                    if test.greater(self.max_c[ti]) {
                        if self.max_c[ti].positive() {
                            let (mp_, ml) = (self.max_ptr[ti], self.max_link[ti]);
                            self.set_link(mp_, ml);
                            self.max_link[ti] = mp_;
                        }
                        self.max_c[ti] = test;
                        self.max_ptr[ti] = r;
                    } else {
                        let ml = self.max_link[ti];
                        self.set_link(r, ml);
                        self.max_link[ti] = r;
                    }
                }
            }
            q = self.link(r);
        }
        if self.max_c[dep].positive() || self.max_c[proto].positive() {
            let test = self.max_c[dep].divide_int(4096);
            t = if test.greaterequal(self.max_c[proto]) {
                DEPENDENT
            } else {
                PROTO_DEPENDENT
            };
            let ti = t as usize;
            let s = self.max_ptr[ti];
            let pp = self.dep_info(s);
            let v = self.dep_value(s);
            let one = if t == DEPENDENT {
                self.math.c.fraction_one_t
            } else {
                self.math.c.unity_t
            };
            self.set_dep_value(s, one);
            let neg = self.dep_value(s).negate();
            self.set_dep_value(s, neg);
            let mut r = self.dep_list(pp);
            self.set_link(s, r);
            while !self.dep_info(r).is_null() {
                r = self.link(r);
            }
            let q = self.link(r);
            self.set_link(r, NodeId::NULL);
            let pd = self.prev_dep(pp);
            self.set_prev_dep(q, pd);
            self.set_link(pd, q);
            self.new_indep(pp);
            if self.cur_exp_node() == pp && self.cur_exp.ty == t {
                self.cur_exp.ty = INDEPENDENT;
            }
            if self.internal_value(TRACING_EQUATIONS).positive() && self.interesting(p) {
                self.begin_diagnostic();
                self.show_transformed_dependency(v, t, p);
                self.print_dependency(s, t);
                self.end_diagnostic(false);
            }
            t = DEPENDENT + PROTO_DEPENDENT - t;
            let ti = t as usize;
            if self.max_c[ti].positive() {
                let (mp_, ml) = (self.max_ptr[ti], self.max_link[ti]);
                self.set_link(mp_, ml);
                self.max_link[ti] = mp_;
            }
            if t != DEPENDENT {
                for t in [DEPENDENT, PROTO_DEPENDENT] {
                    let mut r = self.max_link[t as usize];
                    while !r.is_null() {
                        let q = self.dep_info(r);
                        let test = v.negate();
                        let ret = self.math.make_fraction(self.dep_value(r), test);
                        let dl = self.dep_list(q);
                        let nl = self.p_plus_fq(dl, ret, s, t, DEPENDENT);
                        self.set_dep_list(q, nl);
                        if self.dep_list(q) == self.deps.dep_final {
                            let f = self.deps.dep_final;
                            self.make_known(q, f);
                        }
                        let qq = r;
                        r = self.link(r);
                        self.free_dep_node(qq);
                    }
                }
            } else {
                for t in [DEPENDENT, PROTO_DEPENDENT] {
                    let mut r = self.max_link[t as usize];
                    while !r.is_null() {
                        let q = self.dep_info(r);
                        if t == DEPENDENT {
                            if self.cur_exp_node() == q && self.cur_exp.ty == DEPENDENT {
                                self.cur_exp.ty = PROTO_DEPENDENT;
                            }
                            let dl = self.dep_list(q);
                            let u = self.math.c.unity_t;
                            let nl = self.p_over_v(dl, u, DEPENDENT, PROTO_DEPENDENT);
                            self.set_dep_list(q, nl);
                            self.set_ty(q, PROTO_DEPENDENT);
                            let dv = self.dep_value(r).fraction_to_round_scaled();
                            self.set_dep_value(r, dv);
                        }
                        let test = v.negate();
                        let ret = self.math.make_scaled(self.dep_value(r), test);
                        let dl = self.dep_list(q);
                        let nl = self.p_plus_fq(dl, ret, s, PROTO_DEPENDENT, PROTO_DEPENDENT);
                        self.set_dep_list(q, nl);
                        if self.dep_list(q) == self.deps.dep_final {
                            let f = self.deps.dep_final;
                            self.make_known(q, f);
                        }
                        let qq = r;
                        r = self.link(r);
                        self.free_dep_node(qq);
                    }
                }
            }
            self.flush_node_list(s);
            if self.deps.fix_needed {
                self.fix_dependencies();
            }
            self.check_arith();
        }
    }

    /// `mp_show_transformed_dependency`.
    fn show_transformed_dependency(&mut self, v: Number, t: u16, p: NodeId) {
        self.print_nl("### ");
        if v.positive() {
            self.print_char(b'-');
        }
        let vv = if t == DEPENDENT {
            self.max_c[DEPENDENT as usize].fraction_to_round_scaled()
        } else {
            self.max_c[PROTO_DEPENDENT as usize]
        };
        if !vv.equal(self.math.c.unity_t) {
            self.print_number(vv);
        }
        self.print_variable_name(p);
        while self.indep_scale(p) > 0 {
            self.print("*4");
            let s = self.indep_scale(p);
            self.set_indep_scale(p, s - 2);
        }
        if t == DEPENDENT {
            self.print_char(b'=');
        } else {
            self.print(" = ");
        }
    }
}
