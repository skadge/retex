//! Finding an envelope (`mp.w`): the path that a polygonal pen sweeps
//! along a cyclic path, by way of an envelope spec whose knots' `info`
//! fields hold changes of pen offset.

use crate::Mp;
use crate::codes::*;
use crate::knot::{KnotId, PROGRAM_CODE};
use crate::number::Number;

/// `zero_off`: added to offset changes to make them positive.
pub const ZERO_OFF: i32 = 16384;

/// The test coefficients of `d(t)` against a pen edge.
struct TestCoefs {
    du: Number,
    dv: Number,
    t0: Number,
    t1: Number,
    t2: Number,
}

impl Mp {
    /// `mp_offset_prep`: makes the cyclic path `c` an envelope spec for pen
    /// `h`, returning its first knot; sets `spec_offset`.
    pub(crate) fn offset_prep(&mut self, c: KnotId, h: KnotId) -> KnotId {
        let mut c = c;
        let z = self.math.zero();
        let fraction_one = self.math.c.fraction_one_t;
        let fraction_half = self.math.c.fraction_half_t;
        let (mut dx0, mut dy0) = (z, z);
        // Initialize the pen size `n`.
        let mut n = 0;
        let mut p = h;
        loop {
            n += 1;
            p = self.next_knot(p);
            if p == h {
                break;
            }
        }
        // Initialize the incoming direction and pen offset at `c`.
        let hn = self.next_knot(h);
        let hp = self.k(h).prev;
        let mut dxin = self.k(hn).x_coord - self.k(hp).x_coord;
        let mut dyin = self.k(hn).y_coord - self.k(hp).y_coord;
        if dxin.is_zero() && dyin.is_zero() {
            dxin = self.k(hp).y_coord - self.k(h).y_coord;
            dyin = self.k(h).x_coord - self.k(hp).x_coord;
        }
        let mut w0 = h;
        p = c;
        let c0 = c;
        let mut k_needed = 0;
        loop {
            let mut q = self.next_knot(p);
            'not_found: {
                // Split the cubic between `p` and `q`, if necessary, into
                // cubics associated with single offsets, after which `q`
                // should point to the end of the final such cubic.
                self.km(p).info = ZERO_OFF + k_needed;
                k_needed = 0;
                // Prepare for derivative computations; `goto not_found` if
                // the current cubic is dead.
                let (pk, qk) = (self.k(p), self.k(q));
                let mut x0 = pk.right_x - pk.x_coord;
                let mut x2 = qk.x_coord - qk.left_x;
                let mut x1 = qk.left_x - pk.right_x;
                let mut y0 = pk.right_y - pk.y_coord;
                let mut y2 = qk.y_coord - qk.left_y;
                let mut y1 = qk.left_y - pk.right_y;
                let mut max_coef = x0.abs();
                for v in [x1, x2, y0, y1, y2] {
                    if v.abs().greater(max_coef) {
                        max_coef = v.abs();
                    }
                }
                if max_coef.is_zero() {
                    break 'not_found;
                }
                while max_coef.less(fraction_half) {
                    max_coef = max_coef.double();
                    x0 = x0.double();
                    x1 = x1.double();
                    x2 = x2.double();
                    y0 = y0.double();
                    y1 = y1.double();
                    y2 = y2.double();
                }
                // Find the initial direction `(dx,dy)`.
                let mut dx = x0;
                let mut dy = y0;
                if dx.is_zero() && dy.is_zero() {
                    dx = x1;
                    dy = y1;
                    if dx.is_zero() && dy.is_zero() {
                        dx = x2;
                        dy = y2;
                    }
                }
                if p == c {
                    dx0 = dx;
                    dy0 = dy;
                }
                // Update `mp_knot_info(p)` and find the offset `w_k` such
                // that `d_{k-1} <= (dx,dy) < d_k`; also advance `w0` for
                // the direction change at `p`.
                let ab = self.math.ab_vs_cd(dy, dxin, dx, dyin);
                let mut turn_amt = self.get_turn_amt(w0, dx, dy, ab.nonnegative());
                let w = self.pen_walk(w0, turn_amt);
                w0 = w;
                self.km(p).info += turn_amt;
                // Find the final direction `(dxin,dyin)`.
                dxin = x2;
                dyin = y2;
                if dxin.is_zero() && dyin.is_zero() {
                    dxin = x1;
                    dyin = y1;
                    if dxin.is_zero() && dyin.is_zero() {
                        dxin = x0;
                        dyin = y0;
                    }
                }
                // Decide on the net change in pen offsets and set
                // `turn_amt`.
                let ab = self.math.ab_vs_cd(dx, dyin, dxin, dy);
                let mut d_sign = sign(ab);
                if d_sign == 0 {
                    // Check rotation direction based on node position.
                    let u0 = self.k(q).x_coord - self.k(p).x_coord;
                    let u1 = self.k(q).y_coord - self.k(p).y_coord;
                    let ab1 = self.math.ab_vs_cd(dx, u1, u0, dy);
                    let ab2 = self.math.ab_vs_cd(u0, dyin, dxin, u1);
                    d_sign = sign((ab1 + ab2).half());
                }
                if d_sign == 0 {
                    d_sign = if dx.is_zero() {
                        if dy.positive() { 1 } else { -1 }
                    } else if dx.positive() {
                        1
                    } else {
                        -1
                    };
                }
                // Make `ss` negative if and only if the total change in
                // direction is more than 180 degrees.
                let m = &mut self.math;
                let r1 = m.take_fraction(x0, y2).half();
                let r2 = m.take_fraction(x2, y0).half();
                let mut t0 = r1 - r2;
                let r1 = m.take_fraction(x1, y0 + y2).half();
                let r2 = m.take_fraction(y1, x0 + x2).half();
                let t1 = r1 - r2;
                if t0.is_zero() {
                    t0 = m.from_scaled(d_sign);
                }
                let (mut t, u0, u1, v0, v1);
                if t0.positive() {
                    t = m.crossing_point(t0, t1, -t0);
                    u0 = m.of_the_way(t, x0, x1);
                    u1 = m.of_the_way(t, x1, x2);
                    v0 = m.of_the_way(t, y0, y1);
                    v1 = m.of_the_way(t, y1, y2);
                } else {
                    t = m.crossing_point(-t0, t1, t0);
                    u0 = m.of_the_way(t, x2, x1);
                    u1 = m.of_the_way(t, x1, x0);
                    v0 = m.of_the_way(t, y2, y1);
                    v1 = m.of_the_way(t, y1, y0);
                }
                let tmp1 = m.of_the_way(t, u0, u1);
                let tmp2 = m.of_the_way(t, v0, v1);
                let r1 = m.take_fraction(x0 + x2, tmp1);
                let r2 = m.take_fraction(y0 + y2, tmp2);
                let mut ss = r1 + r2;
                turn_amt = self.get_turn_amt(w, dxin, dyin, d_sign > 0);
                if ss.negative() {
                    turn_amt -= d_sign * n;
                }
                // Complete the offset splitting process.
                let ww = self.k(w).prev;
                let TestCoefs {
                    du,
                    dv,
                    t0,
                    mut t1,
                    t2,
                } = self.test_coefficients(w, ww, [x0, x1, x2], [y0, y1, y2]);
                // Find the first `t` where `d(t)` crosses `d_{k-1}` or set
                // `t:=fraction_one+1`.
                let m = &mut self.math;
                t = m.crossing_point(t0, t1, t2);
                if turn_amt >= 0 {
                    if t2.negative() {
                        t = fraction_one.add_scaled(1);
                    } else {
                        let u0 = m.of_the_way(t, x0, x1);
                        let u1 = m.of_the_way(t, x1, x2);
                        let tmp = m.of_the_way(t, u0, u1);
                        ss = m.take_fraction(-du, tmp);
                        let v0 = m.of_the_way(t, y0, y1);
                        let v1 = m.of_the_way(t, y1, y2);
                        let tmp = m.of_the_way(t, v0, v1);
                        let r1 = m.take_fraction(-dv, tmp);
                        ss = ss + r1;
                        if ss.negative() {
                            t = fraction_one.add_scaled(1);
                        }
                    }
                } else if t.greater(fraction_one) {
                    t = fraction_one;
                }
                if t.greater(fraction_one) {
                    self.fin_offset_prep(p, w, [x0, x1, x2], [y0, y1, y2], 1, turn_amt);
                } else {
                    self.split_cubic(p, t);
                    let r = self.next_knot(p);
                    let m = &mut self.math;
                    let x1a = m.of_the_way(t, x0, x1);
                    x1 = m.of_the_way(t, x1, x2);
                    let x2a = m.of_the_way(t, x1a, x1);
                    let y1a = m.of_the_way(t, y0, y1);
                    y1 = m.of_the_way(t, y1, y2);
                    let y2a = m.of_the_way(t, y1a, y1);
                    self.fin_offset_prep(p, w, [x0, x1a, x2a], [y0, y1a, y2a], 1, 0);
                    x0 = x2a;
                    y0 = y2a;
                    self.km(r).info = ZERO_OFF - 1;
                    if turn_amt >= 0 {
                        let m = &mut self.math;
                        t1 = m.of_the_way(t, t1, t2);
                        if t1.positive() {
                            t1 = z;
                        }
                        t = m.crossing_point(z, -t1, -t2);
                        if t.greater(fraction_one) {
                            t = fraction_one;
                        }
                        // Split off another rising cubic for
                        // `fin_offset_prep`.
                        self.split_cubic(r, t);
                        let rn = self.next_knot(r);
                        self.km(rn).info = ZERO_OFF + 1;
                        let m = &mut self.math;
                        let x1a = m.of_the_way(t, x1, x2);
                        x1 = m.of_the_way(t, x0, x1);
                        let x0a = m.of_the_way(t, x1, x1a);
                        let y1a = m.of_the_way(t, y1, y2);
                        y1 = m.of_the_way(t, y0, y1);
                        let y0a = m.of_the_way(t, y1, y1a);
                        self.fin_offset_prep(rn, w, [x0a, x1a, x2], [y0a, y1a, y2], 1, turn_amt);
                        x2 = x0a;
                        y2 = y0a;
                        self.fin_offset_prep(r, ww, [x0, x1, x2], [y0, y1, y2], -1, 0);
                    } else {
                        self.fin_offset_prep(r, ww, [x0, x1, x2], [y0, y1, y2], -1, -1 - turn_amt);
                    }
                }
                w0 = self.pen_walk(w0, turn_amt);
            }
            // Advance `p` to node `q`, removing any "dead" cubics that
            // might have been introduced by the splitting process.
            let q0 = q;
            loop {
                let mut r = self.next_knot(p);
                let pk = self.k(p);
                let rk = self.k(r);
                if pk.x_coord.equal(pk.right_x)
                    && pk.y_coord.equal(pk.right_y)
                    && pk.x_coord.equal(rk.left_x)
                    && pk.y_coord.equal(rk.left_y)
                    && pk.x_coord.equal(rk.x_coord)
                    && pk.y_coord.equal(rk.y_coord)
                    && r != p
                    && r != q
                {
                    // Remove the cubic following `p` and update the data
                    // structures to merge `r` into `p`.
                    k_needed = self.k(p).info - ZERO_OFF;
                    if r == q {
                        q = p;
                    } else {
                        self.km(p).info = k_needed + self.k(r).info;
                        k_needed = 0;
                    }
                    if r == c {
                        self.km(p).info = self.k(c).info;
                        c = p;
                    }
                    if r == self.pens.spec_p1 {
                        self.pens.spec_p1 = p;
                    }
                    if r == self.pens.spec_p2 {
                        self.pens.spec_p2 = p;
                    }
                    r = p;
                    self.remove_cubic(p);
                }
                p = r;
                if p == q {
                    break;
                }
            }
            // Check if we removed too much.
            if q != q0 && (q != c || c == c0) {
                q = self.next_knot(q);
            }
            if q == c {
                break;
            }
        }
        // Fix the offset change in `mp_knot_info(c)` and set `c` to the
        // return value of `offset_prep`.
        self.pens.spec_offset = self.k(c).info - ZERO_OFF;
        if self.next_knot(c) == c {
            self.km(c).info = ZERO_OFF + n;
        } else {
            self.km(c).info += k_needed;
            while w0 != h {
                self.km(c).info += 1;
                w0 = self.next_knot(w0);
            }
            while self.k(c).info <= ZERO_OFF - n {
                self.km(c).info += n;
            }
            while self.k(c).info > ZERO_OFF {
                self.km(c).info -= n;
            }
            let ab = self.math.ab_vs_cd(dy0, dxin, dx0, dyin);
            if self.k(c).info != ZERO_OFF && ab.nonnegative() {
                self.km(c).info += n;
            }
        }
        c
    }

    /// `mp_split_cubic`: splits the cubic after `p` at time `t`.
    pub(crate) fn split_cubic(&mut self, p: KnotId, t: Number) {
        let q = self.next_knot(p);
        let r = self.new_knot();
        self.km(p).next = r;
        {
            let rk = self.km(r);
            rk.next = q;
            rk.originator = PROGRAM_CODE;
            rk.left_type = EXPLICIT;
            rk.right_type = EXPLICIT;
        }
        let (mut pk, mut qk, mut rk) = (self.k(p).clone(), self.k(q).clone(), self.k(r).clone());
        let m = &mut self.math;
        let v = m.of_the_way(t, pk.right_x, qk.left_x);
        pk.right_x = m.of_the_way(t, pk.x_coord, pk.right_x);
        qk.left_x = m.of_the_way(t, qk.left_x, qk.x_coord);
        rk.left_x = m.of_the_way(t, pk.right_x, v);
        rk.right_x = m.of_the_way(t, v, qk.left_x);
        rk.x_coord = m.of_the_way(t, rk.left_x, rk.right_x);
        let v = m.of_the_way(t, pk.right_y, qk.left_y);
        pk.right_y = m.of_the_way(t, pk.y_coord, pk.right_y);
        qk.left_y = m.of_the_way(t, qk.left_y, qk.y_coord);
        rk.left_y = m.of_the_way(t, pk.right_y, v);
        rk.right_y = m.of_the_way(t, v, qk.left_y);
        rk.y_coord = m.of_the_way(t, rk.left_y, rk.right_y);
        // `p` and `q` are the same knot if the cycle has length one.
        self.km(p).right_x = pk.right_x;
        self.km(p).right_y = pk.right_y;
        self.km(q).left_x = qk.left_x;
        self.km(q).left_y = qk.left_y;
        let rr = self.km(r);
        rr.left_x = rk.left_x;
        rr.left_y = rk.left_y;
        rr.right_x = rk.right_x;
        rr.right_y = rk.right_y;
        rr.x_coord = rk.x_coord;
        rr.y_coord = rk.y_coord;
    }

    /// `mp_remove_cubic`: removes the dead cubic following `p`.
    pub(crate) fn remove_cubic(&mut self, p: KnotId) {
        let q = self.next_knot(p);
        let qk = self.k(q).clone();
        let pk = self.km(p);
        pk.next = qk.next;
        pk.right_x = qk.right_x;
        pk.right_y = qk.right_y;
        self.toss_knot(q);
    }

    /// `mp_pen_walk`: walks `k` steps around a pen from `w`.
    pub(crate) fn pen_walk(&self, w: KnotId, k: i32) -> KnotId {
        let mut w = w;
        let mut k = k;
        while k > 0 {
            w = self.next_knot(w);
            k -= 1;
        }
        while k < 0 {
            w = self.k(w).prev;
            k += 1;
        }
        w
    }

    /// `<Compute test coefficients (t0,t1,t2) for d(t) versus d_k or
    /// d_{k-1}>`.
    fn test_coefficients(
        &mut self,
        w: KnotId,
        ww: KnotId,
        x: [Number; 3],
        y: [Number; 3],
    ) -> TestCoefs {
        let du = self.k(ww).x_coord - self.k(w).x_coord;
        let dv = self.k(ww).y_coord - self.k(w).y_coord;
        let m = &mut self.math;
        let (mut t0, mut t1, mut t2);
        if du.abs().greaterequal(dv.abs()) {
            let s = m.make_fraction(dv, du);
            t0 = m.take_fraction(x[0], s) - y[0];
            t1 = m.take_fraction(x[1], s) - y[1];
            t2 = m.take_fraction(x[2], s) - y[2];
            if du.negative() {
                t0 = -t0;
                t1 = -t1;
                t2 = -t2;
            }
        } else {
            let s = m.make_fraction(du, dv);
            t0 = x[0] - m.take_fraction(y[0], s);
            t1 = x[1] - m.take_fraction(y[1], s);
            t2 = x[2] - m.take_fraction(y[2], s);
            if dv.negative() {
                t0 = -t0;
                t1 = -t1;
                t2 = -t2;
            }
        }
        if t0.negative() {
            t0 = m.zero();
        }
        TestCoefs { du, dv, t0, t1, t2 }
    }

    /// `mp_fin_offset_prep`: splits the cubic after `p`, whose derivative
    /// is `(x,y)`, where it crosses the pen edges from offset `w` on,
    /// turning by `rise` (1 or -1) at most `turn_amt` times.
    pub(crate) fn fin_offset_prep(
        &mut self,
        p: KnotId,
        w: KnotId,
        x: [Number; 3],
        y: [Number; 3],
        rise: i32,
        turn_amt: i32,
    ) {
        let [mut x0, mut x1, mut x2] = x;
        let [mut y0, mut y1, mut y2] = y;
        let mut p = p;
        let mut w = w;
        let mut turn_amt = turn_amt;
        let q = self.next_knot(p);
        let fraction_one = self.math.c.fraction_one_t;
        loop {
            let ww = if rise > 0 {
                self.next_knot(w)
            } else {
                self.k(w).prev
            };
            let TestCoefs { mut t1, t2, t0, .. } =
                self.test_coefficients(w, ww, [x0, x1, x2], [y0, y1, y2]);
            let mut t = self.math.crossing_point(t0, t1, t2);
            if t.greaterequal(fraction_one) {
                if turn_amt > 0 {
                    t = fraction_one;
                } else {
                    return;
                }
            }
            // Split the cubic at `t`, and split off another cubic if the
            // derivative crosses back.
            self.split_cubic(p, t);
            p = self.next_knot(p);
            self.km(p).info = ZERO_OFF + rise;
            turn_amt -= 1;
            let m = &mut self.math;
            let v = m.of_the_way(t, x0, x1);
            x1 = m.of_the_way(t, x1, x2);
            x0 = m.of_the_way(t, v, x1);
            let v = m.of_the_way(t, y0, y1);
            y1 = m.of_the_way(t, y1, y2);
            y0 = m.of_the_way(t, v, y1);
            if turn_amt < 0 {
                t1 = m.of_the_way(t, t1, t2);
                if t1.positive() {
                    t1 = m.zero();
                }
                let z = m.zero();
                t = m.crossing_point(z, -t1, -t2);
                if t.greater(fraction_one) {
                    t = fraction_one;
                }
                turn_amt += 1;
                let pn = self.next_knot(p);
                if t.equal(fraction_one) && pn != q {
                    self.km(pn).info -= rise;
                } else {
                    self.split_cubic(p, t);
                    let pn = self.next_knot(p);
                    self.km(pn).info = ZERO_OFF - rise;
                    let m = &mut self.math;
                    let v = m.of_the_way(t, x1, x2);
                    x1 = m.of_the_way(t, x0, x1);
                    x2 = m.of_the_way(t, x1, v);
                    let v = m.of_the_way(t, y1, y2);
                    y1 = m.of_the_way(t, y0, y1);
                    y2 = m.of_the_way(t, y1, v);
                }
            }
            w = ww;
        }
    }

    /// `mp_get_turn_amt`: how many pen offsets to go from `w` to find the
    /// offset for `(dx,dy)`, counter-clockwise if `ccw`.
    pub(crate) fn get_turn_amt(&mut self, w: KnotId, dx: Number, dy: Number, ccw: bool) -> i32 {
        let mut w = w;
        let mut s = 0;
        if ccw {
            let mut ww = self.next_knot(w);
            loop {
                let arg1 = self.k(ww).x_coord - self.k(w).x_coord;
                let arg2 = self.k(ww).y_coord - self.k(w).y_coord;
                let t = self.math.ab_vs_cd(dy, arg1, dx, arg2);
                if t.negative() {
                    break;
                }
                s += 1;
                w = ww;
                ww = self.next_knot(ww);
                if !t.positive() {
                    break;
                }
            }
        } else {
            let mut ww = self.k(w).prev;
            let arg1 = self.k(w).x_coord - self.k(ww).x_coord;
            let arg2 = self.k(w).y_coord - self.k(ww).y_coord;
            let mut t = self.math.ab_vs_cd(dy, arg1, dx, arg2);
            while t.negative() {
                s -= 1;
                w = ww;
                ww = self.k(ww).prev;
                let arg1 = self.k(w).x_coord - self.k(ww).x_coord;
                let arg2 = self.k(w).y_coord - self.k(ww).y_coord;
                t = self.math.ab_vs_cd(dy, arg1, dx, arg2);
            }
        }
        s
    }

    /// `mp_print_spec`: prints an envelope spec, for pen `cur_pen` not yet
    /// walked to the first offset.
    pub(crate) fn print_spec(&mut self, cur_spec: KnotId, cur_pen: KnotId, s: &str) {
        self.print_diagnostic("Envelope spec", s, true);
        let mut p = cur_spec;
        let mut w = self.pen_walk(cur_pen, self.pens.spec_offset);
        self.print_ln();
        let (x, y) = (self.k(cur_spec).x_coord, self.k(cur_spec).y_coord);
        self.print_two(x, y);
        self.print(" % beginning with offset ");
        let (x, y) = (self.k(w).x_coord, self.k(w).y_coord);
        self.print_two(x, y);
        loop {
            loop {
                let q = self.next_knot(p);
                // Print the cubic between `p` and `q`.
                let (pk, qk) = (self.k(p).clone(), self.k(q).clone());
                self.print_nl("   ..controls ");
                self.print_two(pk.right_x, pk.right_y);
                self.print(" and ");
                self.print_two(qk.left_x, qk.left_y);
                self.print_nl(" ..");
                self.print_two(qk.x_coord, qk.y_coord);
                p = q;
                if p == cur_spec || self.k(p).info != ZERO_OFF {
                    break;
                }
            }
            let info = self.k(p).info;
            if info != ZERO_OFF {
                // Update `w` as indicated by `mp_knot_info(p)` and print
                // an explanation.
                w = self.pen_walk(w, info - ZERO_OFF);
                self.print(" % ");
                if info > ZERO_OFF {
                    self.print("counter");
                }
                self.print("clockwise to offset ");
                let (x, y) = (self.k(w).x_coord, self.k(w).y_coord);
                self.print_two(x, y);
            }
            if p == cur_spec {
                break;
            }
        }
        self.print_nl(" & cycle");
        self.end_diagnostic(true);
    }

    /// `mp_make_envelope`: the envelope of pen `h` along path `c` (doubled
    /// first if it is not a cycle), with line join `ljoin`, line cap
    /// `lcap` and miter limit `miterlim`.
    pub(crate) fn make_envelope(
        &mut self,
        c: KnotId,
        h: KnotId,
        ljoin: u16,
        lcap: u16,
        miterlim: Number,
    ) -> KnotId {
        let mut c = c;
        let mut h = h;
        let z = self.math.zero();
        let fraction_half = self.math.c.fraction_half_t;
        let unity = self.math.c.unity_t;
        let near_zero_angle = self.math.c.near_zero_angle_t;
        let (mut dxin, mut dyin, mut dxout, mut dyout) = (z, z, z, z);
        let mut tmp;
        let mut join_type: i32 = 0;
        let ljoin = ljoin as i32;
        let lcap = lcap as i32;
        self.pens.spec_p1 = KnotId::NULL;
        self.pens.spec_p2 = KnotId::NULL;
        // If endpoint, double the path `c`, and set `spec_p1` and
        // `spec_p2`.
        if self.k(c).left_type == ENDPOINT {
            let p1 = self.htap_ypoc(c);
            let p2 = self.path_tail;
            self.pens.spec_p1 = p1;
            self.pens.spec_p2 = p2;
            self.km(p1).originator = PROGRAM_CODE;
            self.km(p2).next = self.next_knot(p1);
            self.km(p1).next = c;
            self.remove_cubic(p1);
            c = p1;
            if c != self.next_knot(c) {
                self.km(p2).originator = PROGRAM_CODE;
                self.remove_cubic(p2);
            } else {
                // Make `c` look like a cycle of length one.
                let ck = self.km(c);
                ck.left_type = EXPLICIT;
                ck.right_type = EXPLICIT;
                ck.left_x = ck.x_coord;
                ck.left_y = ck.y_coord;
                ck.right_x = ck.x_coord;
                ck.right_y = ck.y_coord;
            }
        }
        // Use `offset_prep` to compute the envelope spec then walk `h`
        // around to the initial offset.
        c = self.offset_prep(c, h);
        if self.internal_value(TRACING_SPECS).positive() {
            self.print_spec(c, h, "");
        }
        h = self.pen_walk(h, self.pens.spec_offset);
        let mut w = h;
        let mut p = c;
        loop {
            let mut q = self.next_knot(p);
            let q0 = q;
            let qx = self.k(q).x_coord;
            let qy = self.k(q).y_coord;
            let mut k = self.k(q).info;
            let k0 = k;
            let w0 = w;
            if k != ZERO_OFF {
                // Set `join_type` to indicate how to handle offset changes
                // at `q`.
                if k < ZERO_OFF {
                    join_type = 2;
                } else {
                    join_type = if q != self.pens.spec_p1 && q != self.pens.spec_p2 {
                        ljoin
                    } else if lcap == 2 {
                        3
                    } else {
                        2 - lcap
                    };
                    if join_type == 0 || join_type == 3 {
                        // Set the incoming and outgoing directions at `q`;
                        // in case of degeneracy set `join_type:=2`.
                        let (pk, qk) = (self.k(p).clone(), self.k(q).clone());
                        dxin = qk.x_coord - qk.left_x;
                        dyin = qk.y_coord - qk.left_y;
                        if dxin.is_zero() && dyin.is_zero() {
                            dxin = qk.x_coord - pk.right_x;
                            dyin = qk.y_coord - pk.right_y;
                            if dxin.is_zero() && dyin.is_zero() {
                                dxin = qk.x_coord - pk.x_coord;
                                dyin = qk.y_coord - pk.y_coord;
                                if p != c {
                                    dxin = dxin + self.k(w).x_coord;
                                    dyin = dyin + self.k(w).y_coord;
                                }
                            }
                        }
                        tmp = self.math.pyth_add(dxin, dyin);
                        if tmp.is_zero() {
                            join_type = 2;
                        } else {
                            dxin = self.math.make_fraction(dxin, tmp);
                            dyin = self.math.make_fraction(dyin, tmp);
                            // Set the outgoing direction at `q`.
                            dxout = qk.right_x - qk.x_coord;
                            dyout = qk.right_y - qk.y_coord;
                            if dxout.is_zero() && dyout.is_zero() {
                                let r = self.next_knot(q);
                                let rk = self.k(r);
                                dxout = rk.left_x - qk.x_coord;
                                dyout = rk.left_y - qk.y_coord;
                                if dxout.is_zero() && dyout.is_zero() {
                                    dxout = rk.x_coord - qk.x_coord;
                                    dyout = rk.y_coord - qk.y_coord;
                                }
                            }
                            if q == c {
                                dxout = dxout - self.k(h).x_coord;
                                dyout = dyout - self.k(h).y_coord;
                            }
                            tmp = self.math.pyth_add(dxout, dyout);
                            if !tmp.is_zero() {
                                dxout = self.math.make_fraction(dxout, tmp);
                                dyout = self.math.make_fraction(dyout, tmp);
                            }
                        }
                        if join_type == 0 {
                            // If `miterlim` is less than the secant of half
                            // the angle at `q` then set `join_type:=2`.
                            let m = &mut self.math;
                            let r1 = m.take_fraction(dxin, dxout);
                            let r2 = m.take_fraction(dyin, dyout);
                            let r1 = (r1 + r2).half() + fraction_half;
                            tmp = m.take_fraction(miterlim, r1);
                            if tmp.less(unity) {
                                let ret = m.take_scaled(miterlim, tmp);
                                if ret.less(unity) {
                                    join_type = 2;
                                }
                            }
                        }
                    }
                }
            }
            // Add offset `w` to the cubic from `p` to `q`.
            let (wx, wy) = (self.k(w).x_coord, self.k(w).y_coord);
            {
                let pk = self.km(p);
                pk.right_x = pk.right_x + wx;
                pk.right_y = pk.right_y + wy;
            }
            {
                let qk = self.km(q);
                qk.left_x = qk.left_x + wx;
                qk.left_y = qk.left_y + wy;
                qk.x_coord = qk.x_coord + wx;
                qk.y_coord = qk.y_coord + wy;
                qk.left_type = EXPLICIT;
                qk.right_type = EXPLICIT;
            }
            while k != ZERO_OFF {
                // Step `w` and move `k` one step closer to `zero_off`.
                if k > ZERO_OFF {
                    w = self.next_knot(w);
                    k -= 1;
                } else {
                    w = self.k(w).prev;
                    k += 1;
                }
                if join_type == 1 || k == ZERO_OFF {
                    let xtot = qx + self.k(w).x_coord;
                    let ytot = qy + self.k(w).y_coord;
                    q = self.insert_knot(q, xtot, ytot);
                }
            }
            if q != self.next_knot(p) {
                // Set `p=mp_link(p)` and add knots between `p` and `q` as
                // required by `join_type`.
                p = self.next_knot(p);
                if join_type == 0 || join_type == 3 {
                    let (pk, qk) = (self.k(p).clone(), self.k(q).clone());
                    let mut r;
                    if join_type == 0 {
                        // Insert a new knot `r` between `p` and `q` as
                        // required for a mitered join.
                        let m = &mut self.math;
                        let r1 = m.take_fraction(dyout, dxin);
                        let r2 = m.take_fraction(dxout, dyin);
                        let det = r1 - r2;
                        if det.abs().less(near_zero_angle) {
                            r = KnotId::NULL;
                        } else {
                            tmp = qk.x_coord - pk.x_coord;
                            let r1 = m.take_fraction(tmp, dyout);
                            tmp = qk.y_coord - pk.y_coord;
                            let r2 = m.take_fraction(tmp, dxout);
                            tmp = r1 - r2;
                            tmp = m.make_fraction(tmp, det);
                            let xsub = m.take_fraction(tmp, dxin);
                            let ysub = m.take_fraction(tmp, dyin);
                            r = self.insert_knot(p, pk.x_coord + xsub, pk.y_coord + ysub);
                        }
                    } else {
                        // Make `r` the last of two knots inserted between
                        // `p` and `q` to form a squared join.
                        let (wk, w0k) = (self.k(w).clone(), self.k(w0).clone());
                        let mut ht_x = wk.y_coord - w0k.y_coord;
                        let mut ht_y = w0k.x_coord - wk.x_coord;
                        while ht_x.abs().less(fraction_half) && ht_y.abs().less(fraction_half) {
                            ht_x = ht_x.double();
                            ht_y = ht_y.double();
                        }
                        // Scan the pen polygon between `w0` and `w` and
                        // make `max_ht` the range dot product with
                        // `(ht_x,ht_y)`.
                        let mut max_ht = z;
                        let mut kk = ZERO_OFF;
                        let mut ww = w;
                        loop {
                            // Step `ww` and move `kk` one step closer to
                            // `k0`.
                            if kk > k0 {
                                ww = self.next_knot(ww);
                                kk -= 1;
                            } else {
                                ww = self.k(ww).prev;
                                kk += 1;
                            }
                            if kk == k0 {
                                break;
                            }
                            let (wwx, wwy) = (self.k(ww).x_coord, self.k(ww).y_coord);
                            let m = &mut self.math;
                            let r1 = m.take_fraction(wwx - w0k.x_coord, ht_x);
                            let r2 = m.take_fraction(wwy - w0k.y_coord, ht_y);
                            tmp = r1 + r2;
                            if tmp.greater(max_ht) {
                                max_ht = tmp;
                            }
                        }
                        let m = &mut self.math;
                        let r1 = m.take_fraction(dxin, ht_x);
                        let r2 = m.take_fraction(dyin, ht_y);
                        tmp = m.make_fraction(max_ht, r1 + r2);
                        let xsub = m.take_fraction(tmp, dxin);
                        let ysub = m.take_fraction(tmp, dyin);
                        r = self.insert_knot(p, pk.x_coord + xsub, pk.y_coord + ysub);
                        let m = &mut self.math;
                        let r1 = m.take_fraction(dxout, ht_x);
                        let r2 = m.take_fraction(dyout, ht_y);
                        tmp = m.make_fraction(max_ht, r1 + r2);
                        let xsub = m.take_fraction(tmp, dxout);
                        let ysub = m.take_fraction(tmp, dyout);
                        r = self.insert_knot(r, qk.x_coord + xsub, qk.y_coord + ysub);
                    }
                    if !r.is_null() {
                        let rk = self.km(r);
                        rk.right_x = rk.x_coord;
                        rk.right_y = rk.y_coord;
                    }
                }
            }
            p = q;
            if q0 == c {
                break;
            }
        }
        c
    }

    /// `mp_insert_knot`: inserts a knot at `(x,y)` after `q`, the cubic
    /// from `q` to it becoming a line segment; returns it.
    pub(crate) fn insert_knot(&mut self, q: KnotId, x: Number, y: Number) -> KnotId {
        let r = self.new_knot();
        let qk = self.k(q).clone();
        {
            let rk = self.km(r);
            rk.next = qk.next;
            rk.right_x = qk.right_x;
            rk.right_y = qk.right_y;
            rk.x_coord = x;
            rk.y_coord = y;
            rk.left_x = x;
            rk.left_y = y;
            rk.left_type = EXPLICIT;
            rk.right_type = EXPLICIT;
            rk.originator = PROGRAM_CODE;
        }
        let qm = self.km(q);
        qm.next = r;
        qm.right_x = qm.x_coord;
        qm.right_y = qm.y_coord;
        r
    }
}

/// -1, 0 or 1 by the sign of `a`.
fn sign(a: Number) -> i32 {
    if a.negative() {
        -1
    } else if a.is_zero() {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    //! The expected outputs are logs of MetaPost 2.11 on
    //! `testdata/pens_t2.mp`, with `tracingspecs:=1`.

    use super::*;
    use crate::number::Mode;
    use crate::pens::tests::{check, instance, makepen, num, path};

    const SQ: &str = "(-1,-1)--(1,-1)--(1,1)--(-1,1)--cycle";
    const TRI: &str = "(0,0)--(3,1)--(1,4)--cycle";
    const OCT: &str =
        "(2,0)--(1.4,1.4)--(0,2)--(-1.4,1.4)--(-2,0)--(-1.4,-1.4)--(0,-2)--(1.4,-1.4)--cycle";
    const A: &str =
        "(0,0)..controls (5,10) and (15,10)..(20,10)..controls (25,10) and (35,5)..(40,0)";
    const B: &str = "(0,0)..controls (3.3,0) and (6.7,0)..(10,0)..controls (10,3.3) and (10,6.7)..(10,10)..controls (6.7,10) and (3.3,10)..(0,10)..controls (0,6.7) and (0,3.3)..cycle";
    const C: &str =
        "(0,0)..controls (3.3,0) and (6.7,0)..(10,0)..controls (8.4,0.3) and (6.6,0.7)..(5,1)";
    const D: &str = "(0,0)..controls (10,10) and (0,10)..(10,0)";
    const E: &str =
        "(0,0)..controls (30,-7) and (-10,17)..(20,3.5)..controls (21,2) and (25,-1)..(27,8.25)";
    const ER: &str =
        "(27,8.25)..controls (25,-1) and (21,2)..(20,3.5)..controls (-10,17) and (30,-7)..(0,0)";
    const DOT: &str = "(3,3)..controls (3,3) and (3,3)..(3,3)";

    /// `envelope pen of path` with `linejoin`, `linecap` and
    /// `miterlimit`, as `mp_set_up_envelope` calls `make_envelope`.
    fn envelope(mp: &mut Mp, pen: &str, p: &str, linejoin: f64, linecap: f64, miterlimit: f64) {
        let h = makepen(mp, pen);
        let c = path(mp, p);
        let code = |v: f64| {
            if v > 1.0 {
                2
            } else if v > 0.0 {
                1
            } else {
                0
            }
        };
        let miterlim = num(mp, miterlimit.max(1.0));
        let e = mp.make_envelope(c, h, code(linejoin), code(linecap), miterlim);
        mp.print_path(e, "", true);
    }

    fn run_t2(mode: Mode, log: &str) {
        let mut mp = instance(mode);
        let one = mp.math.c.unity_t;
        mp.set_internal(TRACING_SPECS, one);
        envelope(&mut mp, SQ, A, 1.0, 1.0, 10.0);
        envelope(&mut mp, TRI, C, 0.0, 0.0, 10.0);
        envelope(&mut mp, TRI, C, 2.0, 2.0, 10.0);
        envelope(&mut mp, TRI, C, 0.0, 2.0, 1.2);
        envelope(&mut mp, SQ, B, 0.0, 2.0, 10.0);
        envelope(&mut mp, TRI, B, 1.0, 1.0, 10.0);
        envelope(&mut mp, TRI, DOT, 1.0, 1.0, 10.0);
        envelope(&mut mp, SQ, D, 1.0, 1.0, 10.0);
        envelope(&mut mp, OCT, E, 0.0, 1.0, 10.0);
        envelope(&mut mp, OCT, E, 0.0, 2.0, 10.0);
        envelope(&mut mp, OCT, ER, 0.0, 2.0, 10.0);
        envelope(&mut mp, TRI, E, 0.0, 0.0, 1.0);
        check(&mp, log);
    }

    /// The `show envelope` lines of a file made by `pens_t3_gen.py`.
    fn run_mp_file(mode: Mode, src: &str, log: &str) {
        let mut mp = instance(mode);
        let one = mp.math.c.unity_t;
        mp.set_internal(TRACING_SPECS, one);
        let mut cases = 0;
        for l in src.lines().filter(|l| l.contains("show envelope")) {
            let val = |name: &str| -> f64 {
                let i = l.find(name).unwrap() + name.len();
                let j = i + l[i..].find(';').unwrap();
                l[i..j].parse().unwrap()
            };
            let (j, c, m) = (val("linejoin:="), val("linecap:="), val("miterlimit:="));
            let i = l.find("makepen(").unwrap() + 8;
            let k = l.find(") of (").unwrap();
            let pen = &l[i..k];
            let p = &l[k + 6..l.rfind(");").unwrap()];
            envelope(&mut mp, pen, p, j, c, m);
            cases += 1;
        }
        assert!(cases > 0);
        check(&mp, log);
    }

    #[test]
    fn random_envelopes_scaled() {
        let src = include_str!("testdata/pens_t3.mp");
        run_mp_file(Mode::Scaled, src, include_str!("testdata/pens_t3.mplog"));
    }

    /// The `mpost` binary that made this log (Ubuntu 26.04, built for
    /// x86-64-v3) computes `pyth_add` as `sqrt(fma(a,a,b*b))`: one case
    /// differs in the last bit. It passes with that `pyth_add`.
    #[test]
    fn random_envelopes_double() {
        let src = include_str!("testdata/pens_t3.mp");
        run_mp_file(Mode::Double, src, include_str!("testdata/pens_t3d.mplog"));
    }

    #[test]
    fn envelopes_scaled() {
        run_t2(Mode::Scaled, include_str!("testdata/pens_t2.mplog"));
    }

    #[test]
    fn envelopes_double() {
        run_t2(Mode::Double, include_str!("testdata/pens_t2d.mplog"));
    }
}
