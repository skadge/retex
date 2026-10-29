//! Dynamic linear and nonlinear equations (`mp.w`): independent variables,
//! dependency lists, `linear_eq`, and the rings of unknown nonnumeric
//! variables.

use crate::Mp;
use crate::codes::*;
use crate::knot::KnotId;
use crate::node::{Data, NodeId};
use crate::number::Number;

/// `independent_needing_fix`: the type of an independent variable whose
/// coefficients must be divided by 4.
pub const INDEPENDENT_NEEDING_FIX: u16 = 0;
/// `independent_being_fixed`: one that already appears in the list of
/// `fix_dependencies`.
pub const INDEPENDENT_BEING_FIXED: u16 = 1;
/// `unknown_tag`: added to a type code to make its unknown variant.
pub const UNKNOWN_TAG: u16 = 1;
/// `max_integer`.
const MAX_INTEGER: i32 = 0x7FFF_FFFF;

/// A type and its value (`mp_value`).
#[derive(Clone, Debug, Default)]
pub struct Value {
    /// `type`.
    pub ty: u16,
    /// `data`.
    pub data: Data,
}

/// The globals of this part of `mp.w`.
#[derive(Clone, Debug)]
pub struct State {
    /// `serial_no`: the most recent serial number.
    pub serial_no: i32,
    /// `fix_needed`: does at least one independent variable need scaling?
    pub fix_needed: bool,
    /// `watch_coefs`: should coefficients that exceed `coef_bound` be
    /// scaled?
    pub watch_coefs: bool,
    /// `dep_final`: the constant term and final link of the dependency
    /// list just produced.
    pub dep_final: NodeId,
}

impl Default for State {
    fn default() -> State {
        State {
            serial_no: 0,
            fix_needed: false,
            watch_coefs: true,
            dep_final: NodeId::NULL,
        }
    }
}

impl Mp {
    /// Creates `dep_head`, the head of the master list of dependencies
    /// (the part of "Initialize table entries" in this part of `mp.w`).
    pub fn init_deps(&mut self) {
        self.deps.serial_no = 0;
        let h = self.get_dep_node();
        self.dep_head = h;
        self.set_link(h, h);
        self.set_prev_dep(h, h);
        self.set_dep_info(h, NodeId::NULL);
        self.set_dep_list(h, NodeId::NULL);
    }

    /// Frees `dep_head` ("Free table entries").
    pub fn free_deps(&mut self) {
        let h = self.dep_head;
        self.free_dep_node(h);
        self.dep_head = NodeId::NULL;
    }

    /// `mp_new_indep`: makes `p` a new independent variable.
    pub fn new_indep(&mut self, p: NodeId) {
        if self.deps.serial_no == MAX_INTEGER {
            self.fatal_error("variable instance identifiers exhausted");
        }
        self.set_ty(p, INDEPENDENT);
        self.deps.serial_no += 1;
        self.set_indep_scale(p, 0);
        let s = self.deps.serial_no;
        self.set_indep_value(p, s);
    }

    /// `set_dep_value` (`do_set_dep_value`): also clears `dep_list` and
    /// `prev_dep`.
    pub fn set_dep_value(&mut self, p: NodeId, v: Number) {
        self.set_value_number(p, v);
        self.set_attr_head(p, NodeId::NULL);
        self.set_subscr_head(p, NodeId::NULL);
    }

    /// `dep_value`.
    pub fn dep_value(&self, p: NodeId) -> Number {
        self.value_number(p)
    }

    /// `mp_get_dep_node`.
    pub fn get_dep_node(&mut self) -> NodeId {
        let p = self.get_value_node();
        self.set_ty(p, DEP_NODE_TYPE);
        p
    }

    /// `mp_free_dep_node`.
    pub fn free_dep_node(&mut self, p: NodeId) {
        self.free_value_node(p);
    }

    /// `mp_print_dependency`: prints a dependency list (`t` is
    /// [`DEPENDENT`] or [`PROTO_DEPENDENT`]).
    pub fn print_dependency(&mut self, mut p: NodeId, t: u16) {
        let pp = p;
        loop {
            let mut v = self.dep_value(p).abs();
            let q = self.dep_info(p);
            if q.is_null() {
                if v.nonzero() || p == pp {
                    if self.dep_value(p).positive() && p != pp {
                        self.print_char(b'+');
                    }
                    self.print_number(self.dep_value(p));
                }
                return;
            }
            if self.dep_value(p).negative() {
                self.print_char(b'-');
            } else if p != pp {
                self.print_char(b'+');
            }
            if t == DEPENDENT {
                v = v.fraction_to_round_scaled();
            }
            if !v.equal(self.math.c.unity_t) {
                self.print_number(v);
            }
            if self.ty(q) != INDEPENDENT {
                self.confusion("dep");
            }
            self.print_variable_name(q);
            v = self.math.from_scaled(self.indep_scale(q));
            while v.positive() {
                self.print("*4");
                v = v.add_scaled(-2);
            }
            p = self.link(p);
        }
    }

    /// `mp_max_coef`: the largest absolute value of a coefficient.
    pub fn max_coef(&self, mut p: NodeId) -> Number {
        let mut x = self.math.zero();
        while !self.dep_info(p).is_null() {
            let absv = self.dep_value(p).abs();
            if absv.greater(x) {
                x = absv;
            }
            p = self.link(p);
        }
        x
    }

    /// The serial number of a variable in a dependency list, for sorting
    /// (`null_value` for the constant term).
    fn dep_order(&self, pp: NodeId, null_value: Number) -> Number {
        if pp.is_null() {
            null_value
        } else if self.ty(pp) == INDEPENDENT
            || (self.ty(pp) == INDEPENDENT_NEEDING_FIX && self.deps.fix_needed)
        {
            self.math.from_scaled(self.indep_value(pp))
        } else {
            self.value_number(pp)
        }
    }

    /// `mp_p_plus_fq`: list `p` plus `f` times list `q`; `p` is destroyed.
    pub fn p_plus_fq(
        &mut self,
        mut p: NodeId,
        f: Number,
        mut q: NodeId,
        t: u16,
        tt: u16,
    ) -> NodeId {
        let (threshold, half_threshold) = if t == DEPENDENT {
            (
                self.math.c.fraction_threshold_t,
                self.math.c.half_fraction_threshold_t,
            )
        } else {
            (
                self.math.c.scaled_threshold_t,
                self.math.c.half_scaled_threshold_t,
            )
        };
        let neg_inf = self.math.c.inf_t.negate();
        let mut r = self.temp_head;
        let mut pp = self.dep_info(p);
        let mut qq = self.dep_info(q);
        loop {
            if pp == qq {
                if pp.is_null() {
                    break;
                }
                // Contribute a term from p, plus f times the corresponding
                // term from q.
                let r1 = if tt == DEPENDENT {
                    self.math.take_fraction(f, self.dep_value(q))
                } else {
                    self.math.take_scaled(f, self.dep_value(q))
                };
                let v = self.dep_value(p) + r1;
                self.set_dep_value(p, v);
                let s = p;
                p = self.link(p);
                let absv = v.abs();
                if absv.less(threshold) {
                    self.free_dep_node(s);
                } else {
                    if absv.greaterequal(self.math.c.coef_bound_k) && self.deps.watch_coefs {
                        self.set_ty(qq, INDEPENDENT_NEEDING_FIX);
                        self.deps.fix_needed = true;
                    }
                    self.set_link(r, s);
                    r = s;
                }
                pp = self.dep_info(p);
                q = self.link(q);
                qq = self.dep_info(q);
            } else {
                let v = self.dep_order(pp, neg_inf);
                let vv = self.dep_order(qq, neg_inf);
                if v.less(vv) {
                    // Contribute a term from q, multiplied by f.
                    let v = if tt == DEPENDENT {
                        self.math.take_fraction(f, self.dep_value(q))
                    } else {
                        self.math.take_scaled(f, self.dep_value(q))
                    };
                    let absv = v.abs();
                    if absv.greater(half_threshold) {
                        let s = self.get_dep_node();
                        self.set_dep_info(s, qq);
                        self.set_dep_value(s, v);
                        if absv.greaterequal(self.math.c.coef_bound_k) && self.deps.watch_coefs {
                            self.set_ty(qq, INDEPENDENT_NEEDING_FIX);
                            self.deps.fix_needed = true;
                        }
                        self.set_link(r, s);
                        r = s;
                    }
                    q = self.link(q);
                    qq = self.dep_info(q);
                } else {
                    self.set_link(r, p);
                    r = p;
                    p = self.link(p);
                    pp = self.dep_info(p);
                }
            }
        }
        let r1 = if t == DEPENDENT {
            self.math.take_fraction(self.dep_value(q), f)
        } else {
            self.math.take_scaled(self.dep_value(q), f)
        };
        let a = self.math.slow_add(self.dep_value(p), r1);
        self.set_dep_value(p, a);
        self.set_link(r, p);
        self.deps.dep_final = p;
        self.link(self.temp_head)
    }

    /// `mp_p_plus_q`: list `p` plus list `q`, both of type `t`; `p` is
    /// destroyed.
    pub fn p_plus_q(&mut self, mut p: NodeId, mut q: NodeId, t: u16) -> NodeId {
        let threshold = if t == DEPENDENT {
            self.math.c.fraction_threshold_t
        } else {
            self.math.c.scaled_threshold_t
        };
        let zero = self.math.zero();
        let mut r = self.temp_head;
        let mut pp = self.dep_info(p);
        let mut qq = self.dep_info(q);
        loop {
            if pp == qq {
                if pp.is_null() {
                    break;
                }
                // Contribute a term from p, plus the corresponding term
                // from q.
                let v = self.dep_value(p) + self.dep_value(q);
                self.set_dep_value(p, v);
                let s = p;
                p = self.link(p);
                pp = self.dep_info(p);
                let test = v.abs();
                if test.less(threshold) {
                    self.free_dep_node(s);
                } else {
                    if test.greaterequal(self.math.c.coef_bound_k) && self.deps.watch_coefs {
                        self.set_ty(qq, INDEPENDENT_NEEDING_FIX);
                        self.deps.fix_needed = true;
                    }
                    self.set_link(r, s);
                    r = s;
                }
                q = self.link(q);
                qq = self.dep_info(q);
            } else {
                let v = self.dep_order(pp, zero);
                let vv = self.dep_order(qq, zero);
                if v.less(vv) {
                    let s = self.get_dep_node();
                    self.set_dep_info(s, qq);
                    let dv = self.dep_value(q);
                    self.set_dep_value(s, dv);
                    q = self.link(q);
                    qq = self.dep_info(q);
                    self.set_link(r, s);
                    r = s;
                } else {
                    self.set_link(r, p);
                    r = p;
                    p = self.link(p);
                    pp = self.dep_info(p);
                }
            }
        }
        let r1 = self.math.slow_add(self.dep_value(p), self.dep_value(q));
        self.set_dep_value(p, r1);
        self.set_link(r, p);
        self.deps.dep_final = p;
        self.link(self.temp_head)
    }

    /// `mp_p_times_v`: list `p` times `v` (a fraction, or scaled if
    /// `v_is_scaled`); `t0` and `t1` are the list types before and after.
    pub fn p_times_v(
        &mut self,
        mut p: NodeId,
        v: Number,
        t0: u16,
        t1: u16,
        v_is_scaled: bool,
    ) -> NodeId {
        let scaling_down = if t0 != t1 { true } else { !v_is_scaled };
        let threshold = if t1 == DEPENDENT {
            self.math.c.half_fraction_threshold_t
        } else {
            self.math.c.half_scaled_threshold_t
        };
        let mut r = self.temp_head;
        while !self.dep_info(p).is_null() {
            let w = if scaling_down {
                self.math.take_fraction(v, self.dep_value(p))
            } else {
                self.math.take_scaled(v, self.dep_value(p))
            };
            let test = w.abs();
            if test.lessequal(threshold) {
                let s = self.link(p);
                self.free_dep_node(p);
                p = s;
            } else {
                if test.greaterequal(self.math.c.coef_bound_k) {
                    self.deps.fix_needed = true;
                    let x = self.dep_info(p);
                    self.set_ty(x, INDEPENDENT_NEEDING_FIX);
                }
                self.set_link(r, p);
                r = p;
                self.set_dep_value(p, w);
                p = self.link(p);
            }
        }
        self.set_link(r, p);
        let r1 = if v_is_scaled {
            self.math.take_scaled(self.dep_value(p), v)
        } else {
            self.math.take_fraction(self.dep_value(p), v)
        };
        self.set_dep_value(p, r1);
        self.link(self.temp_head)
    }

    /// `mp_p_over_v`: list `p` divided by the scaled `v`.
    pub fn p_over_v(&mut self, mut p: NodeId, v: Number, t0: u16, t1: u16) -> NodeId {
        let scaling_down = t0 != t1;
        let threshold = if t1 == DEPENDENT {
            self.math.c.half_fraction_threshold_t
        } else {
            self.math.c.half_scaled_threshold_t
        };
        let mut r = self.temp_head;
        while !self.dep_info(p).is_null() {
            let w = if scaling_down {
                if v.abs().less(self.math.c.p_over_v_threshold_t) {
                    let x = v.scaled_to_fraction();
                    self.math.make_scaled(self.dep_value(p), x)
                } else {
                    let x = self.dep_value(p).fraction_to_round_scaled();
                    self.math.make_scaled(x, v)
                }
            } else {
                self.math.make_scaled(self.dep_value(p), v)
            };
            let test = w.abs();
            if test.lessequal(threshold) {
                let s = self.link(p);
                self.free_dep_node(p);
                p = s;
            } else {
                if test.greaterequal(self.math.c.coef_bound_k) {
                    self.deps.fix_needed = true;
                    let x = self.dep_info(p);
                    self.set_ty(x, INDEPENDENT_NEEDING_FIX);
                }
                self.set_link(r, p);
                r = p;
                self.set_dep_value(p, w);
                p = self.link(p);
            }
        }
        self.set_link(r, p);
        let ret = self.math.make_scaled(self.dep_value(p), v);
        self.set_dep_value(p, ret);
        self.link(self.temp_head)
    }

    /// `mp_p_with_x_becoming_q`: list `p` after the variable `x` has been
    /// replaced by list `q`.
    pub fn p_with_x_becoming_q(&mut self, p: NodeId, x: NodeId, q: NodeId, t: u16) -> NodeId {
        let mut s = p;
        let mut r = self.temp_head;
        let sx = self.indep_value(x);
        while !self.dep_info(s).is_null() && self.indep_value(self.dep_info(s)) > sx {
            r = s;
            s = self.link(s);
        }
        if self.dep_info(s).is_null() || self.dep_info(s) != x {
            p
        } else {
            let th = self.temp_head;
            self.set_link(th, p);
            let l = self.link(s);
            self.set_link(r, l);
            let v1 = self.dep_value(s);
            self.free_dep_node(s);
            let p = self.link(th);
            self.p_plus_fq(p, v1, q, t, DEPENDENT)
        }
    }

    /// `mp_val_too_big`: a variable got a value out of the safe range.
    pub fn val_too_big(&mut self, x: Number) {
        if self.internal_value(WARNING_CHECK).positive() {
            let msg = format!("Value is too large ({})", x.to_string_mp());
            self.error(
                &msg,
                &[
                    "The equation I just processed has given some variable a",
                    "value outside of the safety range. Continue and I'll try",
                    "to cope with that big value; but it might be dangerous.",
                    "(Set warningcheck:=0 to suppress this message.)",
                ],
                true,
            );
        }
    }

    /// `mp_make_known`: the dependent variable `p` became known; `q` is
    /// its one-node dependency list.
    pub fn make_known(&mut self, p: NodeId, q: NodeId) {
        let lq = self.link(q);
        let pd = self.prev_dep(p);
        self.set_prev_dep(lq, pd);
        self.set_link(pd, lq);
        let t = self.ty(p);
        self.set_ty(p, KNOWN);
        let dv = self.dep_value(q);
        self.set_value_number(p, dv);
        self.free_dep_node(q);
        let absp = self.value_number(p).abs();
        if absp.greaterequal(self.math.c.warning_limit_t) {
            self.val_too_big(self.value_number(p));
        }
        if self.internal_value(TRACING_EQUATIONS).positive() && self.interesting(p) {
            self.begin_diagnostic();
            self.print_nl("#### ");
            self.print_variable_name(p);
            self.print_char(b'=');
            self.print_number(self.value_number(p));
            self.end_diagnostic(false);
        }
        if self.cur_exp_node() == p && self.cur_exp_type() == t {
            self.set_cur_exp_type(KNOWN);
            let v = self.value_number(p);
            self.set_cur_exp_value_number(v);
            self.free_value_node(p);
        }
    }

    /// `mp_fix_dependencies`: divides by 4 the coefficients of the
    /// variables that need fixing.
    pub fn fix_dependencies(&mut self) {
        let mut r = self.link(self.dep_head);
        let mut s = NodeId::NULL;
        while r != self.dep_head {
            let t = r;
            // Run through the dependency list for variable t, fixing all
            // nodes, and ending with final link q.
            let mut q;
            loop {
                q = if t == r {
                    self.dep_list(t)
                } else {
                    self.link(r)
                };
                let x = self.dep_info(q);
                if x.is_null() {
                    break;
                }
                if self.ty(x) <= INDEPENDENT_BEING_FIXED {
                    if self.ty(x) < INDEPENDENT_BEING_FIXED {
                        let p = self.get_dep_node();
                        self.set_link(p, s);
                        s = p;
                        self.set_dep_info(s, x);
                        self.set_ty(x, INDEPENDENT_BEING_FIXED);
                    }
                    let dv = self.dep_value(q);
                    self.set_dep_value(q, dv.divide_int(4));
                    if self.dep_value(q).is_zero() {
                        let l = self.link(q);
                        self.set_link(r, l);
                        self.free_dep_node(q);
                        q = r;
                    }
                }
                r = q;
            }
            r = self.link(q);
            if q == self.dep_list(t) {
                self.make_known(t, q);
            }
        }
        while !s.is_null() {
            let p = self.link(s);
            let x = self.dep_info(s);
            self.free_dep_node(s);
            s = p;
            self.set_ty(x, INDEPENDENT);
            let sc = self.indep_scale(x);
            self.set_indep_scale(x, sc + 2);
        }
        self.deps.fix_needed = false;
    }

    /// `mp_new_dep`: makes `q` a variable of type `newtype` with the
    /// dependency list `p` (ending at `dep_final`).
    pub fn new_dep(&mut self, q: NodeId, newtype: u16, p: NodeId) {
        self.set_ty(q, newtype);
        self.set_dep_list(q, p);
        let h = self.dep_head;
        self.set_prev_dep(q, h);
        let r = self.link(h);
        let f = self.deps.dep_final;
        self.set_link(f, r);
        self.set_prev_dep(r, f);
        self.set_link(h, q);
    }

    /// `mp_const_dependency`: the list with only the constant `v`.
    pub fn const_dependency(&mut self, v: Number) -> NodeId {
        let f = self.get_dep_node();
        self.deps.dep_final = f;
        self.set_dep_value(f, v);
        self.set_dep_info(f, NodeId::NULL);
        f
    }

    /// `mp_single_dependency`: the list `x+0` for the independent `p` (or
    /// `0` if `p` has been doubled too often).
    pub fn single_dependency(&mut self, p: NodeId) -> NodeId {
        let m = self.indep_scale(p);
        if m > 28 {
            let z = self.math.zero();
            self.const_dependency(z)
        } else {
            let q = self.get_dep_node();
            let v = self.math.from_scaled(1 << (28 - m) as u32);
            self.set_dep_value(q, v);
            self.set_dep_info(q, p);
            let z = self.math.zero();
            let rr = self.const_dependency(z);
            self.set_link(q, rr);
            q
        }
    }

    /// `mp_copy_dep_list`: a copy of a dependency list.
    pub fn copy_dep_list(&mut self, mut p: NodeId) -> NodeId {
        let q = self.get_dep_node();
        self.deps.dep_final = q;
        loop {
            let f = self.deps.dep_final;
            let i = self.dep_info(p);
            self.set_dep_info(f, i);
            let v = self.dep_value(p);
            self.set_dep_value(f, v);
            if self.dep_info(f).is_null() {
                break;
            }
            let n = self.get_dep_node();
            self.set_link(f, n);
            self.deps.dep_final = n;
            p = self.link(p);
        }
        q
    }

    /// `mp_linear_eq`: equates the list `p` (of type `t`) to zero.
    pub fn linear_eq(&mut self, p: NodeId, t: u16) {
        let (qq, v) = self.find_node_with_largest_coefficient(p);
        let x = self.dep_info(qq);
        let n = self.indep_scale(x);
        let (mut p, final_node) = self.divide_p_by_minusv_removing_q(p, qq, v, t);
        if self.internal_value(TRACING_EQUATIONS).positive() {
            self.display_new_dependency(p, x, n);
        }
        let mut prev_r = self.dep_head;
        let mut r = self.link(self.dep_head);
        while r != self.dep_head {
            let s = self.dep_list(r);
            let rt = self.ty(r);
            let mut q = self.p_with_x_becoming_q(s, x, p, rt);
            if self.dep_info(q).is_null() {
                self.make_known(r, q);
            } else {
                self.set_dep_list(r, q);
                loop {
                    q = self.link(q);
                    if self.dep_info(q).is_null() {
                        break;
                    }
                }
                prev_r = q;
            }
            r = self.link(prev_r);
        }
        if n > 0 {
            p = self.divide_p_by_2_n(p, n);
        }
        self.change_to_known(p, x, final_node, n);
        if self.deps.fix_needed {
            self.fix_dependencies();
        }
    }

    /// `find_node_with_largest_coefficient`: the node and its coefficient.
    fn find_node_with_largest_coefficient(&self, p: NodeId) -> (NodeId, Number) {
        let mut q = p;
        let mut r = self.link(p);
        let mut v = self.dep_value(q);
        while !self.dep_info(r).is_null() {
            let vabs = v.abs();
            let rabs = self.dep_value(r).abs();
            if rabs.greater(vabs) {
                q = r;
                v = self.dep_value(r);
            }
            r = self.link(r);
        }
        (q, v)
    }

    /// `divide_p_by_minusv_removing_q`: the list and its final node.
    fn divide_p_by_minusv_removing_q(
        &mut self,
        p: NodeId,
        q: NodeId,
        v: Number,
        t: u16,
    ) -> (NodeId, NodeId) {
        let mut s = self.temp_head;
        self.set_link(s, p);
        let mut r = p;
        loop {
            if r == q {
                let l = self.link(r);
                self.set_link(s, l);
                self.free_dep_node(r);
            } else {
                let w = self.math.make_fraction(self.dep_value(r), v);
                if w.abs().lessequal(self.math.c.half_fraction_threshold_t) {
                    let l = self.link(r);
                    self.set_link(s, l);
                    self.free_dep_node(r);
                } else {
                    self.set_dep_value(r, w.negate());
                    s = r;
                }
            }
            r = self.link(s);
            if self.dep_info(r).is_null() {
                break;
            }
        }
        if t == PROTO_DEPENDENT {
            let ret = self.math.make_scaled(self.dep_value(r), v);
            self.set_dep_value(r, ret.negate());
        } else if v.to_scaled() != -self.math.c.fraction_one_t.to_scaled() {
            let ret = self.math.make_fraction(self.dep_value(r), v);
            self.set_dep_value(r, ret.negate());
        }
        (self.link(self.temp_head), r)
    }

    /// `display_new_dependency`: `## x=...`.
    fn display_new_dependency(&mut self, p: NodeId, x: NodeId, n: i32) {
        if self.interesting(x) {
            self.begin_diagnostic();
            self.print_nl("## ");
            self.print_variable_name(x);
            let mut w0 = n;
            while w0 > 0 {
                self.print("*4");
                w0 -= 2;
            }
            self.print_char(b'=');
            self.print_dependency(p, DEPENDENT);
            self.end_diagnostic(false);
        }
    }

    /// `divide_p_by_2_n`.
    fn divide_p_by_2_n(&mut self, p: NodeId, n: i32) -> NodeId {
        let mut pp = NodeId::NULL;
        if n > 0 {
            let th = self.temp_head;
            let mut s = th;
            self.set_link(th, p);
            let mut r = p;
            loop {
                let w = if n > 30 {
                    self.math.zero()
                } else {
                    self.dep_value(r).divide_int(1 << n as u32)
                };
                if w.abs().lessequal(self.math.c.half_fraction_threshold_t)
                    && !self.dep_info(r).is_null()
                {
                    let l = self.link(r);
                    self.set_link(s, l);
                    self.free_dep_node(r);
                } else {
                    self.set_dep_value(r, w);
                    s = r;
                }
                r = self.link(s);
                if self.dep_info(s).is_null() {
                    break;
                }
            }
            pp = self.link(th);
        }
        pp
    }

    /// `change_to_known`: `x` becomes known, or dependent on `p`.
    fn change_to_known(&mut self, p: NodeId, x: NodeId, final_node: NodeId, n: i32) {
        let _ = n;
        if self.dep_info(p).is_null() {
            self.set_ty(x, KNOWN);
            let dv = self.dep_value(p);
            self.set_value_number(x, dv);
            let absx = self.value_number(x).abs();
            if absx.greaterequal(self.math.c.warning_limit_t) {
                self.val_too_big(self.value_number(x));
            }
            self.free_dep_node(p);
            if self.cur_exp_node() == x && self.cur_exp_type() == INDEPENDENT {
                let v = self.value_number(x);
                self.set_cur_exp_value_number(v);
                self.set_cur_exp_type(KNOWN);
                self.free_value_node(x);
            }
        } else {
            self.deps.dep_final = final_node;
            self.new_dep(x, DEPENDENT, p);
            if self.cur_exp_node() == x && self.cur_exp_type() == INDEPENDENT {
                self.set_cur_exp_type(DEPENDENT);
            }
        }
    }

    // ------------------------------------------------------------------
    // Dynamic nonlinear equations.

    /// `mp_new_ring_entry`: a capsule added to the ring of `p`.
    pub fn new_ring_entry(&mut self, p: NodeId) -> NodeId {
        let q = self.get_value_node();
        self.set_name_type(q, CAPSULE);
        let t = self.ty(p);
        self.set_ty(q, t);
        if self.value_node(p).is_null() {
            self.set_value_node(q, p);
        } else {
            let v = self.value_node(p);
            self.set_value_node(q, v);
        }
        self.set_value_node(p, q);
        q
    }

    /// `mp_ring_delete`: detaches `p` from its ring.
    pub fn ring_delete(&mut self, p: NodeId) {
        let mut q = self.value_node(p);
        if !q.is_null() && q != p {
            while self.value_node(q) != p {
                q = self.value_node(q);
            }
            let v = self.value_node(p);
            self.set_value_node(q, v);
        }
    }

    /// `mp_nonlinear_eq`: gives the value `v` to the ring of `p` (but not
    /// to `p` itself if `flush_p`).
    pub fn nonlinear_eq(&mut self, v: &Value, mut p: NodeId, flush_p: bool) {
        let t = self.ty(p) - UNKNOWN_TAG;
        let mut q = self.value_node(p);
        if flush_p {
            self.set_ty(p, VACUOUS);
        } else {
            p = q;
        }
        loop {
            let r = self.value_node(q);
            self.set_ty(q, t);
            match t {
                BOOLEAN_TYPE => self.set_value_number(q, v.data.n),
                STRING_TYPE => self.set_value_str(q, v.data.str.clone()),
                PEN_TYPE => {
                    let c = self.copy_path(v.data.p);
                    let k = self.make_pen(c, false);
                    self.set_value_knot(q, k);
                }
                PATH_TYPE => {
                    let c = self.copy_path(v.data.p);
                    self.set_value_knot(q, c);
                }
                PICTURE_TYPE => {
                    self.set_value_node(q, v.data.node);
                    self.ehm(v.data.node).ref_count += 1;
                }
                _ => {}
            }
            q = r;
            if q == p {
                break;
            }
        }
    }

    /// `mp_ring_merge`: makes the rings of `p` and `q` one.
    pub fn ring_merge(&mut self, p: NodeId, q: NodeId) {
        let mut r = self.value_node(p);
        while r != p {
            if r == q {
                self.exclaim_redundant_equation();
                return;
            }
            r = self.value_node(r);
        }
        let r = self.value_node(p);
        let vq = self.value_node(q);
        self.set_value_node(p, vq);
        self.set_value_node(q, r);
    }

    /// `exclaim_redundant_equation`.
    pub fn exclaim_redundant_equation(&mut self) {
        self.back_error(
            "Redundant equation",
            &[
                "I already knew that this equation was true.",
                "But perhaps no harm has been done; let's continue.",
            ],
            true,
        );
        self.get_x_next();
    }

    // ------------------------------------------------------------------
    // To be provided by the lead: `cur_exp` ("Expressions") and `make_pen`
    // ("Pens"). Remove this block when they exist.

    /// `cur_exp_node()`. Placeholder: there is no `cur_exp` yet, so no
    /// node is the current expression.
    fn cur_exp_node(&self) -> NodeId {
        NodeId::NULL
    }

    /// `mp->cur_exp.type`.
    fn cur_exp_type(&self) -> u16 {
        todo!("cur_exp.type")
    }

    /// Sets `mp->cur_exp.type`.
    fn set_cur_exp_type(&mut self, t: u16) {
        let _ = t;
        todo!("cur_exp.type")
    }

    /// `set_cur_exp_value_number`.
    fn set_cur_exp_value_number(&mut self, v: Number) {
        let _ = v;
        todo!("set_cur_exp_value_number")
    }

    /// `mp_make_pen`.
    fn make_pen(&mut self, h: KnotId, need_hull: bool) -> KnotId {
        let _ = (h, need_hull);
        todo!("make_pen")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::number::Mode;

    fn setup(mode: Mode) -> Mp {
        let mut mp = Mp::new(mode);
        mp.temp_head = mp.get_symbolic_node();
        mp.init_deps();
        mp
    }

    /// A numeric token's value (`x` rounded to scaled as the scanner does).
    fn num(mp: &Mp, x: f64) -> Number {
        match mp.math.mode {
            Mode::Scaled => Number::S((x * 65536.0).round() as i64),
            Mode::Double => Number::D(x),
        }
    }

    /// A new independent variable.
    fn var(mp: &mut Mp) -> NodeId {
        let p = mp.get_value_node();
        mp.new_indep(p);
        p
    }

    /// A known value.
    fn known(mp: &mut Mp, v: Number) -> NodeId {
        let p = mp.get_value_node();
        mp.set_ty(p, KNOWN);
        mp.set_value_number(p, v);
        p
    }

    /// A capsule of type `t` with the dependency list `p`, linked into the
    /// list of dependencies (`mp_dep_finish`'s way).
    fn capsule(mp: &mut Mp, t: u16, p: NodeId) -> NodeId {
        let mut f = p;
        while !mp.dep_info(f).is_null() {
            f = mp.link(f);
        }
        mp.deps.dep_final = f;
        let q = mp.get_value_node();
        mp.new_dep(q, t, p);
        q
    }

    /// The dependency list of a variable or capsule, as an expression
    /// (made dependent first if it is independent).
    fn dep_of(mp: &mut Mp, p: NodeId) -> (u16, NodeId) {
        match mp.ty(p) {
            INDEPENDENT => (DEPENDENT, mp.single_dependency(p)),
            t => {
                let l = mp.dep_list(p);
                (t, mp.copy_dep_list(l))
            }
        }
    }

    /// `v` times the expression `p` (`mp_dep_mult` with a scaled `v`).
    fn times(mp: &mut Mp, v: Number, p: NodeId) -> NodeId {
        let (s, q) = dep_of(mp, p);
        let mut t = s;
        if t == DEPENDENT {
            let m = mp.max_coef(q);
            let c = mp.math.c.coef_bound_minus_1;
            let u = mp.math.c.unity_t;
            if mp.math.ab_vs_cd(m, v.abs(), c, u).nonnegative() {
                t = PROTO_DEPENDENT;
            }
        }
        let q = mp.p_times_v(q, v, s, t, true);
        capsule(mp, t, q)
    }

    /// The expression `p` over `v` (`mp_dep_div`).
    fn over(mp: &mut Mp, p: NodeId, v: Number) -> NodeId {
        let (s, q) = dep_of(mp, p);
        let mut t = s;
        if t == DEPENDENT {
            let m = mp.max_coef(q);
            let c = mp.math.c.coef_bound_minus_1;
            let u = mp.math.c.unity_t;
            if mp.math.ab_vs_cd(m, u, c, v.abs()).nonnegative() {
                t = PROTO_DEPENDENT;
            }
        }
        let q = mp.p_over_v(q, v, s, t);
        capsule(mp, t, q)
    }

    /// The expressions `p+q` (`add_or_subtract`, for dependency lists).
    fn plus(mp: &mut Mp, p: NodeId, q: NodeId) -> NodeId {
        let (s, a) = dep_of(mp, p);
        let (t, b) = dep_of(mp, q);
        let r = if s == t {
            mp.p_plus_q(a, b, s)
        } else if s == PROTO_DEPENDENT {
            let u = mp.math.c.unity_t;
            mp.p_plus_fq(a, u, b, PROTO_DEPENDENT, DEPENDENT)
        } else {
            let u = mp.math.c.unity_t;
            mp.p_plus_fq(b, u, a, PROTO_DEPENDENT, DEPENDENT)
        };
        let ty = if s == t { s } else { PROTO_DEPENDENT };
        capsule(mp, ty, r)
    }

    /// Adds a constant to an expression.
    fn plus_const(mp: &mut Mp, p: NodeId, c: Number) -> NodeId {
        let (t, q) = dep_of(mp, p);
        let mut f = q;
        while !mp.dep_info(f).is_null() {
            f = mp.link(f);
        }
        let v = mp.dep_value(f) + c;
        mp.set_dep_value(f, v);
        capsule(mp, t, q)
    }

    /// The list part of `mp_try_eq` with a right operand `r`: `l=r`.
    fn try_eq(mp: &mut Mp, l: NodeId, r: NodeId) {
        let mut t = mp.ty(l);
        let mut p;
        let mut q;
        if t == KNOWN {
            t = DEPENDENT;
            let v = mp.value_number(l).negate();
            p = mp.const_dependency(v);
            q = p;
        } else if t == INDEPENDENT {
            t = DEPENDENT;
            p = mp.single_dependency(l);
            let v = mp.dep_value(p).negate();
            mp.set_value_number(p, v);
            q = mp.deps.dep_final;
        } else {
            p = mp.dep_list(l);
            q = p;
            loop {
                let v = mp.dep_value(q).negate();
                mp.set_value_number(q, v);
                if mp.dep_info(q).is_null() {
                    break;
                }
                q = mp.link(q);
            }
            let pd = mp.prev_dep(l);
            let lq = mp.link(q);
            mp.set_link(pd, lq);
            mp.set_prev_dep(lq, pd);
            mp.set_ty(l, KNOWN);
        }
        if mp.ty(r) == KNOWN {
            let v = mp.dep_value(q) + mp.value_number(r);
            mp.set_dep_value(q, v);
        } else {
            let mut tt = mp.ty(r);
            let pp = if tt == INDEPENDENT {
                mp.single_dependency(r)
            } else {
                mp.dep_list(r)
            };
            if tt == INDEPENDENT {
                tt = DEPENDENT;
            }
            mp.deps.watch_coefs = false;
            if t == tt {
                p = mp.p_plus_q(p, pp, t);
            } else if t == PROTO_DEPENDENT {
                let u = mp.math.c.unity_t;
                p = mp.p_plus_fq(p, u, pp, PROTO_DEPENDENT, DEPENDENT);
            } else {
                q = p;
                while !mp.dep_info(q).is_null() {
                    let x = mp.dep_value(q).fraction_to_round_scaled();
                    mp.set_dep_value(q, x);
                    q = mp.link(q);
                }
                t = PROTO_DEPENDENT;
                p = mp.p_plus_q(p, pp, t);
            }
            mp.deps.watch_coefs = true;
        }
        assert!(!mp.dep_info(p).is_null(), "redundant equation");
        mp.linear_eq(p, t);
    }

    /// A dependency list as `mp_print_dependency` prints it.
    fn show(mp: &Mp, mut p: NodeId, t: u16, names: &[(NodeId, &str)]) -> String {
        let pp = p;
        let mut s = String::new();
        loop {
            let mut v = mp.dep_value(p).abs();
            let q = mp.dep_info(p);
            if q.is_null() {
                if v.nonzero() || p == pp {
                    if mp.dep_value(p).positive() && p != pp {
                        s.push('+');
                    }
                    s += &mp.dep_value(p).to_string_mp();
                }
                return s;
            }
            if mp.dep_value(p).negative() {
                s.push('-');
            } else if p != pp {
                s.push('+');
            }
            if t == DEPENDENT {
                v = v.fraction_to_round_scaled();
            }
            if !v.equal(mp.math.c.unity_t) {
                s += &v.to_string_mp();
            }
            s += names.iter().find(|n| n.0 == q).expect("unnamed").1;
            for _ in 0..(mp.indep_scale(q) + 1) / 2 {
                s += "*4";
            }
            p = mp.link(p);
        }
    }

    /// A variable's value, as `show` prints it.
    fn val(mp: &Mp, p: NodeId, names: &[(NodeId, &str)]) -> String {
        match mp.ty(p) {
            KNOWN => mp.value_number(p).to_string_mp(),
            INDEPENDENT => names.iter().find(|n| n.0 == p).unwrap().1.into(),
            t => show(mp, mp.dep_list(p), t, names),
        }
    }

    /// `a+2b=3c; show c; show 2c; show 4c; show c/3; show c/0.25;
    /// show 0.1c; b=c; show b; show c; a=1; show a; show b; show c`.
    fn abc(mode: Mode) -> Vec<String> {
        let mut mp = setup(mode);
        let (a, b, c) = (var(&mut mp), var(&mut mp), var(&mut mp));
        let names = [(a, "a"), (b, "b"), (c, "c")];
        let two = num(&mp, 2.0);
        let three = num(&mp, 3.0);
        let b2 = times(&mut mp, two, b);
        let l = plus(&mut mp, a, b2);
        let r = times(&mut mp, three, c);
        try_eq(&mut mp, l, r);
        assert_eq!(mp.ty(a), INDEPENDENT);
        assert_eq!(mp.ty(b), INDEPENDENT);
        assert_eq!(mp.ty(c), DEPENDENT);
        let mut out = vec![val(&mp, c, &names)];
        for (v, div) in [
            (2.0, false),
            (4.0, false),
            (3.0, true),
            (0.25, true),
            (0.1, false),
        ] {
            let v = num(&mp, v);
            let e = if div {
                over(&mut mp, c, v)
            } else {
                times(&mut mp, v, c)
            };
            out.push(val(&mp, e, &names));
            // Recycle the capsule.
            let (pd, l) = (mp.prev_dep(e), mp.dep_list(e));
            let mut f = l;
            while !mp.dep_info(f).is_null() {
                f = mp.link(f);
            }
            let lf = mp.link(f);
            mp.set_link(pd, lf);
            mp.set_prev_dep(lf, pd);
        }
        try_eq(&mut mp, b, c);
        assert_eq!(mp.ty(b), DEPENDENT);
        out.push(val(&mp, b, &names));
        out.push(val(&mp, c, &names));
        let one = num(&mp, 1.0);
        let one = known(&mut mp, one);
        try_eq(&mut mp, a, one);
        for x in [a, b, c] {
            assert_eq!(mp.ty(x), KNOWN);
            out.push(val(&mp, x, &names));
        }
        assert_eq!(mp.link(mp.dep_head), mp.dep_head);
        out
    }

    // Observed with mpost 2.11 (tracingequations, show).
    #[test]
    fn abc_scaled() {
        assert_eq!(
            abc(Mode::Scaled),
            [
                "0.66667b+0.33333a",
                "1.33333b+0.66667a",
                "2.66667b+1.33333a",
                "0.22223b+0.11111a",
                "2.66667b+1.33333a",
                "0.06667b+0.03334a",
                "a",
                "a",
                "1",
                "1",
                "1",
            ]
        );
    }

    // Observed with mpost 2.11 -numbersystem=double.
    #[test]
    fn abc_double() {
        assert_eq!(
            abc(Mode::Double),
            [
                "0.66666666666666663b+0.33333333333333331a",
                "1.3333333333333333b+0.66666666666666663a",
                "2.6666666666666665b+1.3333333333333333a",
                "0.22222222222222221b+0.1111111111111111a",
                "2.6666666666666665b+1.3333333333333333a",
                "0.066666666666666666b+0.033333333333333333a",
                "0.99999999999999989a",
                "0.99999999999999978a",
                "1",
                "0.99999999999999989",
                "0.99999999999999978",
            ]
        );
    }

    /// `1000g=h; h=10000g+0.1; show g; show h`, then
    /// `x=7y-0.123z; show y`.
    fn ghxyz(mode: Mode) -> Vec<String> {
        let mut mp = setup(mode);
        let (g, h) = (var(&mut mp), var(&mut mp));
        let names = [(g, "g"), (h, "h")];
        let k = num(&mp, 1000.0);
        let l = times(&mut mp, k, g);
        try_eq(&mut mp, l, h);
        let mut out = vec![val(&mp, g, &names)];
        let k = num(&mp, 10000.0);
        let r = times(&mut mp, k, g);
        let c = num(&mp, 0.1);
        let r = plus_const(&mut mp, r, c);
        try_eq(&mut mp, h, r);
        out.push(val(&mp, h, &names));
        out.push(val(&mp, g, &names));

        let (x, y, z) = (var(&mut mp), var(&mut mp), var(&mut mp));
        let names = [(x, "x"), (y, "y"), (z, "z")];
        let k = num(&mp, 7.0);
        let y7 = times(&mut mp, k, y);
        let k = num(&mp, -0.123);
        let z1 = times(&mut mp, k, z);
        let r = plus(&mut mp, y7, z1);
        try_eq(&mut mp, x, r);
        assert_eq!(mp.ty(y), DEPENDENT);
        out.push(val(&mp, y, &names));
        out
    }

    #[test]
    fn ghxyz_scaled() {
        // Observed with mpost 2.11.
        assert_eq!(
            ghxyz(Mode::Scaled),
            ["0.001h", "-0.01111", "-0.00002", "0.01758z+0.14285x"]
        );
    }

    #[test]
    fn ghxyz_double() {
        // Observed with mpost 2.11 -numbersystem=double.
        assert_eq!(
            ghxyz(Mode::Double),
            [
                "0.001h",
                "-0.011111111111111112",
                "-1.1111111111111112e-05",
                "0.017571428571428571z+0.14285714285714285x",
            ]
        );
    }

    #[test]
    fn fix_dependencies_scales_by_4() {
        for mode in [Mode::Scaled, Mode::Double] {
            let mut mp = setup(mode);
            let (x, y) = (var(&mut mp), var(&mut mp));
            // d = 3/4 y + 1, times 4 (a fraction coefficient past
            // coef_bound needs a fix).
            let f = mp.math.c.fraction_one_t;
            let yl = mp.single_dependency(y);
            let one = num(&mp, 1.0);
            mp.set_dep_value(mp.deps.dep_final, one);
            let q = mp.p_times_v(
                yl,
                f.half().half().multiply_int(3),
                DEPENDENT,
                DEPENDENT,
                false,
            );
            let d = capsule(&mut mp, DEPENDENT, q);
            let four = num(&mp, 4.0);
            let q = mp.dep_list(d);
            let q = mp.p_times_v(q, four, DEPENDENT, DEPENDENT, true);
            mp.set_dep_list(d, q);
            assert!(mp.deps.fix_needed);
            assert_eq!(mp.ty(y), INDEPENDENT_NEEDING_FIX);
            mp.fix_dependencies();
            assert!(!mp.deps.fix_needed);
            assert_eq!(mp.ty(y), INDEPENDENT);
            assert_eq!(mp.indep_scale(y), 2);
            assert_eq!(mp.indep_scale(x), 0);
            let names = [(x, "x"), (y, "y")];
            assert_eq!(val(&mp, d, &names), "0.75y*4+3");
            // A new reference to y has its coefficient scaled too.
            let l = mp.single_dependency(y);
            assert!(mp.dep_value(l).equal(f.half().half()));
        }
    }

    #[test]
    fn rings() {
        let mut mp = setup(Mode::Scaled);
        let p = mp.get_value_node();
        mp.set_ty(p, UNKNOWN_BOOLEAN);
        let q = mp.get_value_node();
        mp.set_ty(q, UNKNOWN_BOOLEAN);
        // Capsules of p and q (`p=q`), whose rings are merged.
        let c = mp.new_ring_entry(p);
        assert_eq!(mp.value_node(p), c);
        assert_eq!(mp.value_node(c), p);
        assert_eq!(mp.name_type(c), CAPSULE);
        let cq = mp.new_ring_entry(q);
        mp.ring_merge(c, cq);
        let ring = |mp: &Mp| {
            let mut v = vec![p];
            let mut r = mp.value_node(p);
            while r != p {
                v.push(r);
                r = mp.value_node(r);
            }
            v
        };
        assert_eq!(ring(&mp), [p, c, q, cq]);
        // The capsules go away; p gets a value, and so does q.
        mp.ring_delete(c);
        mp.ring_delete(cq);
        assert_eq!(ring(&mp), [p, q]);
        let mut v = Value {
            ty: BOOLEAN_TYPE,
            ..Value::default()
        };
        v.data.n = mp.math.from_int(30);
        mp.nonlinear_eq(&v, p, false);
        assert_eq!(mp.ty(p), BOOLEAN_TYPE);
        assert_eq!(mp.ty(q), BOOLEAN_TYPE);
        assert!(mp.value_number(q).equal(v.data.n));
        // With flush_p, the node itself only becomes vacuous.
        let r = mp.get_value_node();
        mp.set_ty(r, UNKNOWN_STRING);
        let s = mp.new_ring_entry(r);
        let v = Value {
            ty: STRING_TYPE,
            data: Data {
                str: Some(b"ok".as_slice().into()),
                ..Data::default()
            },
        };
        mp.nonlinear_eq(&v, s, true);
        assert_eq!(mp.ty(s), VACUOUS);
        assert_eq!(mp.ty(r), STRING_TYPE);
        assert_eq!(mp.value_str(r).as_deref(), Some(b"ok".as_slice()));
    }
}
