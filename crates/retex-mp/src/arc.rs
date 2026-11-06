//! Measuring paths: bounding boxes, arc lengths and arc times (`mp.w`).

/// The globals of this part of `mp.w` (`bbmin` and `bbmax` are in
/// [`Mp`]).
#[derive(Clone, Debug, Default)]
pub struct State {}

use crate::codes::*;
use crate::knot::KnotId;
use crate::number::Number;
use crate::{Mp, X_CODE, Y_CODE};

/// The deepest recursion of `arc_test` (converging arcs need some tens
/// of levels).
const MAX_ARC_DEPTH: u32 = 512;

impl Mp {
    /// `mp_number_as_double`.
    pub fn number_as_double(&self, n: Number) -> f64 {
        n.to_double()
    }

    /// `mp_eval_cubic`: the `x` or `y` coordinate (`c`) of the point at
    /// fraction `t` of the cubic from `p` to `q`.
    pub fn eval_cubic(&mut self, p: KnotId, q: KnotId, c: usize, t: Number) -> Number {
        let (pk, qk) = (self.k(p).clone(), self.k(q).clone());
        let (mut x1, mut x2, x3);
        if c == X_CODE {
            x1 = self.math.of_the_way(t, pk.x_coord, pk.right_x);
            x2 = self.math.of_the_way(t, pk.right_x, qk.left_x);
            x3 = self.math.of_the_way(t, qk.left_x, qk.x_coord);
        } else {
            x1 = self.math.of_the_way(t, pk.y_coord, pk.right_y);
            x2 = self.math.of_the_way(t, pk.right_y, qk.left_y);
            x3 = self.math.of_the_way(t, qk.left_y, qk.y_coord);
        }
        x1 = self.math.of_the_way(t, x1, x2);
        x2 = self.math.of_the_way(t, x2, x3);
        self.math.of_the_way(t, x1, x2)
    }

    /// Adjusts `bbmin[c]` and `bbmax[c]` to accommodate `x`.
    fn bb_accommodate(&mut self, c: usize, x: Number) {
        if x.less(self.bbmin[c]) {
            self.bbmin[c] = x;
        }
        if x.greater(self.bbmax[c]) {
            self.bbmax[c] = x;
        }
    }

    /// `mp_bound_cubic`: updates `bbmin[c]` and `bbmax[c]` for the cubic
    /// from `p` to `q`, over `0<t<=1`.
    pub fn bound_cubic(&mut self, p: KnotId, q: KnotId, c: usize) {
        let (pk, qk) = (self.k(p).clone(), self.k(q).clone());
        let (p_coord, p_right, q_left, q_coord) = if c == X_CODE {
            (pk.x_coord, pk.right_x, qk.left_x, qk.x_coord)
        } else {
            (pk.y_coord, pk.right_y, qk.left_y, qk.y_coord)
        };
        let mut x = q_coord;
        self.bb_accommodate(c, x);
        // Check the control points against the bounding box.
        let wavy = !(self.bbmin[c].lessequal(p_right)
            && p_right.lessequal(self.bbmax[c])
            && self.bbmin[c].lessequal(q_left)
            && q_left.lessequal(self.bbmax[c]));
        if !wavy {
            return;
        }
        let mut del1 = p_right - p_coord;
        let mut del2 = q_left - p_right;
        let mut del3 = q_coord - q_left;
        // Scale up `del1`, `del2` and `del3` for greater accuracy; set
        // `del` to the first nonzero one.
        let del = if del1.nonzero() {
            del1
        } else if del2.nonzero() {
            del2
        } else {
            del3
        };
        if del.nonzero() {
            let mut dmax = del1.abs();
            let absval1 = del2.abs();
            if absval1.greater(dmax) {
                dmax = absval1;
            }
            let absval1 = del3.abs();
            if absval1.greater(dmax) {
                dmax = absval1;
            }
            while dmax.less(self.math.c.fraction_half_t) {
                dmax = dmax.double();
                del1 = del1.double();
                del2 = del2.double();
                del3 = del3.double();
            }
        }
        if del.negative() {
            del1 = -del1;
            del2 = -del2;
            del3 = -del3;
        }
        let t = self.math.crossing_point(del1, del2, del3);
        if t.less(self.math.c.fraction_one_t) {
            // Test the extremes of the cubic against the bounding box.
            x = self.eval_cubic(p, q, c, t);
            self.bb_accommodate(c, x);
            del2 = self.math.of_the_way(t, del2, del3);
            if del2.positive() {
                del2 = self.math.zero();
            }
            let tt = self.math.crossing_point(self.math.c.zero_t, -del2, -del3);
            if tt.less(self.math.c.fraction_one_t) {
                let arg = self.math.of_the_way(t, tt, self.math.c.fraction_one_t);
                x = self.eval_cubic(p, q, c, arg);
                self.bb_accommodate(c, x);
            }
        }
    }

    /// `mp_path_bbox`: the bounding box of path `h`, in `bbmin` and
    /// `bbmax`.
    pub fn path_bbox(&mut self, h: KnotId) {
        let (hx, hy) = (self.k(h).x_coord, self.k(h).y_coord);
        self.bbmin = [hx, hy];
        self.bbmax = [hx, hy];
        let mut p = h;
        loop {
            if self.k(p).right_type == ENDPOINT {
                return;
            }
            let q = self.next_knot(p);
            self.bound_cubic(p, q, X_CODE);
            self.bound_cubic(p, q, Y_CODE);
            p = q;
            if p == h {
                break;
            }
        }
    }

    /// `mp_arc_test`: the arc length of the cubic whose velocity is
    /// proportional to the quadratic `(dx0,dy0)`, `(dx1,dy1)`, `(dx2,dy2)`
    /// if it is less than `a_goal`, otherwise the time when the length
    /// reaches `a_goal`, minus two.
    #[allow(clippy::too_many_arguments)]
    pub fn arc_test(
        &mut self,
        dx0: Number,
        dy0: Number,
        dx1: Number,
        dy1: Number,
        dx2: Number,
        dy2: Number,
        v0: Number,
        v02: Number,
        v2: Number,
        a_goal: Number,
        tol_orig: Number,
    ) -> Number {
        self.arc_depth += 1;
        let r = self.arc_test_level(dx0, dy0, dx1, dy1, dx2, dy2, v0, v02, v2, a_goal, tol_orig);
        self.arc_depth -= 1;
        r
    }

    /// One level of [`arc_test`](Self::arc_test).
    #[allow(clippy::too_many_arguments)]
    fn arc_test_level(
        &mut self,
        dx0: Number,
        dy0: Number,
        dx1: Number,
        dy1: Number,
        dx2: Number,
        dy2: Number,
        v0: Number,
        v02: Number,
        v2: Number,
        a_goal: Number,
        tol_orig: Number,
    ) -> Number {
        let unity = self.math.c.unity_t;
        let mut tol = tol_orig;
        // Bisect the Bézier quadratic.
        let dx01 = (dx0 + dx1).half();
        let dx12 = (dx1 + dx2).half();
        let dx02 = (dx01 + dx12).half();
        let dy01 = (dy0 + dy1).half();
        let dy12 = (dy1 + dy2).half();
        let dy02 = (dy01 + dy12).half();
        // Initialize `v002`, `v022` and the arc length estimate `arc`.
        let mut arg1 = (dx0 + dx02).half() + dx01;
        let mut arg2 = (dy0 + dy02).half() + dy01;
        let v002 = self.math.pyth_add(arg1, arg2);
        arg1 = (dx02 + dx2).half() + dx12;
        arg2 = (dy02 + dy2).half() + dy12;
        let v022 = self.math.pyth_add(arg1, arg2);
        let tmp = v02.add_scaled(2).halfp();
        let mut arc1 = (v0 + tmp).halfp();
        arc1 = (arc1 - v002).half();
        arc1 = v002 + arc1;
        let mut arc = (v2 + tmp).halfp();
        arc = (arc - v022).half();
        arc = v022 + arc;
        if arc.less(self.math.c.inf_t - arc1) {
            arc = arc + arc1;
        } else {
            self.math.arith_error = true;
            return if a_goal.equal(self.math.c.inf_t) {
                self.math.c.inf_t
            } else {
                -(unity.double())
            };
        }
        // Test if the control points are confined to one quadrant or
        // rotating them 45 degrees would put them in one quadrant.
        let mut simple = (dx0.nonnegative() && dx1.nonnegative() && dx2.nonnegative())
            || (dx0.nonpositive() && dx1.nonpositive() && dx2.nonpositive());
        if simple {
            simple = (dy0.nonnegative() && dy1.nonnegative() && dy2.nonnegative())
                || (dy0.nonpositive() && dy1.nonpositive() && dy2.nonpositive());
        }
        if !simple {
            simple = (dx0.greaterequal(dy0) && dx1.greaterequal(dy1) && dx2.greaterequal(dy2))
                || (dx0.lessequal(dy0) && dx1.lessequal(dy1) && dx2.lessequal(dy2));
            if simple {
                let (neg_dx0, neg_dx1, neg_dx2) = (-dx0, -dx1, -dx2);
                simple = (neg_dx0.greaterequal(dy0)
                    && neg_dx1.greaterequal(dy1)
                    && neg_dx2.greaterequal(dy2))
                    || (neg_dx0.lessequal(dy0) && neg_dx1.lessequal(dy1) && neg_dx2.lessequal(dy2));
            }
        }
        let simply = ((-(v0 + v2).halfp()) + arc - v02).abs();
        // A curve whose numbers never meet the test (the decimal system's
        // huge exponents) recursed until the stack overflowed (mpost
        // crashes there): past MAX_ARC_DEPTH levels, the estimate is
        // taken as it is.
        if (simple && simply.lessequal(tol)) || self.arc_depth > MAX_ARC_DEPTH {
            if arc.less(a_goal) {
                return arc;
            }
            // Estimate when the arc length reaches `a_goal` and return
            // that time minus two.
            let tmp = v02.add_scaled(2).half().half();
            if a_goal.lessequal(arc1) {
                let tmp2 = v0.halfp();
                let tmp3 = arc1 - tmp2 - tmp;
                let tmp5 = self.solve_rising_cubic(tmp2, tmp3, tmp, a_goal);
                return tmp5.halfp() - unity - unity;
            } else {
                let tmp2 = v2.halfp();
                let tmp3 = arc - arc1 - tmp - tmp2;
                let tmp4 = a_goal - arc1;
                let tmp5 = self.solve_rising_cubic(tmp, tmp3, tmp2, tmp4).halfp();
                let tmp2 = unity.half() - unity - unity;
                return tmp2 + tmp5;
            }
        }
        // Use one or two recursive calls to compute the `arc_test`
        // function. Set `a_new` and `a_aux` so their sum is `2*a_goal` and
        // `a_new` is as large as possible.
        let inf = self.math.c.inf_t;
        let mut a_aux = inf - a_goal;
        let mut a_new;
        if a_goal.greater(a_aux) {
            a_aux = a_goal - a_aux;
            a_new = inf;
        } else {
            a_new = a_goal + a_goal;
            a_aux = self.math.zero();
        }
        tol = tol + tol.halfp();
        let half_v02 = v02.halfp();
        let a = self.arc_test(
            dx0, dy0, dx01, dy01, dx02, dy02, v0, v002, half_v02, a_new, tol,
        );
        if a.negative() {
            -((unity.double() - a).halfp())
        } else {
            // Update `a_new` to reduce `a_new+a_aux` by `a`.
            if a.greater(a_aux) {
                a_aux = a_aux - a;
                a_new = a_new + a_aux;
            }
            let b = self.arc_test(
                dx02, dy02, dx12, dy12, dx2, dy2, half_v02, v022, v2, a_new, tol,
            );
            if b.negative() {
                -((-b).halfp()) - unity.halfp()
            } else {
                a + (b - a).half()
            }
        }
    }

    /// `mp_solve_rising_cubic`: the time `t` when `B(0,a,a+b,a+b+c;t)=x`.
    pub fn solve_rising_cubic(
        &mut self,
        a_orig: Number,
        b_orig: Number,
        c_orig: Number,
        x_orig: Number,
    ) -> Number {
        if a_orig.negative() || c_orig.negative() {
            self.confusion("rising?");
        }
        let (mut a, mut b, mut c, mut x) = (a_orig, b_orig, c_orig, x_orig);
        let abc = a + b + c;
        let unity = self.math.c.unity_t;
        if x.nonpositive() {
            return self.math.zero();
        }
        if x.greaterequal(abc) {
            return unity;
        }
        let epsilon = self.math.c.epsilon_t;
        let one_third_inf = self.math.c.one_third_inf_t;
        let mut t = epsilon;
        // Rescale if necessary to make sure `a`, `b` and `c` are all less
        // than `EL_GORDO div 3`.
        while a.greater(one_third_inf) || b.greater(one_third_inf) || c.greater(one_third_inf) {
            a = a.halfp();
            b = b.half();
            c = c.halfp();
            x = x.halfp();
        }
        loop {
            t = t + t;
            // Subdivide the Bézier quadratic defined by `a`, `b`, `c`.
            let ab = (a + b).half();
            let bc = (b + c).half();
            let ac = (ab + bc).half();
            let xx = x - a - ab - ac;
            if xx.less(-x) {
                x = x.double();
                b = ab;
                c = ac;
            } else {
                x = x + xx;
                a = ac;
                b = bc;
                t = t + epsilon;
            }
            if !t.less(unity) {
                break;
            }
        }
        t - unity
    }

    /// `mp_do_arc_test`: [`Mp::arc_test`] for the quadratic, after making
    /// sure that each `(dx,dy)` pair is shorter than `fraction_four`.
    #[allow(clippy::too_many_arguments)]
    pub fn do_arc_test(
        &mut self,
        dx0: Number,
        dy0: Number,
        dx1: Number,
        dy1: Number,
        dx2: Number,
        dy2: Number,
        a_goal: Number,
    ) -> Number {
        let v0 = self.math.pyth_add(dx0, dy0);
        let v1 = self.math.pyth_add(dx1, dy1);
        let v2 = self.math.pyth_add(dx2, dy2);
        let f4 = self.math.c.fraction_four_t;
        if v0.greaterequal(f4) || v1.greaterequal(f4) || v2.greaterequal(f4) {
            self.math.arith_error = true;
            if a_goal.equal(self.math.c.inf_t) {
                self.math.c.inf_t
            } else {
                -(self.math.c.unity_t.double())
            }
        } else {
            let arg1 = (dx0 + dx2).half() + dx1;
            let arg2 = (dy0 + dy2).half() + dy1;
            let v02 = self.math.pyth_add(arg1, arg2);
            let tol = self.math.c.arc_tol_k;
            self.arc_test(dx0, dy0, dx1, dy1, dx2, dy2, v0, v02, v2, a_goal, tol)
        }
    }

    /// The arguments of [`Mp::do_arc_test`] for the cubic from `p` to `q`.
    fn arc_test_args(&self, p: KnotId, q: KnotId) -> [Number; 6] {
        let (pk, qk) = (self.k(p), self.k(q));
        [
            pk.right_x - pk.x_coord,
            pk.right_y - pk.y_coord,
            qk.left_x - pk.right_x,
            qk.left_y - pk.right_y,
            qk.x_coord - qk.left_x,
            qk.y_coord - qk.left_y,
        ]
    }

    /// `mp_get_arc_length`: the arc length of path `h`.
    pub fn get_arc_length(&mut self, h: KnotId) -> Number {
        let mut p = h;
        let mut a_tot = self.math.zero();
        let arcgoal = self.math.c.inf_t;
        while self.k(p).right_type != ENDPOINT {
            let q = self.next_knot(p);
            let [a1, a2, a3, a4, a5, a6] = self.arc_test_args(p, q);
            let a = self.do_arc_test(a1, a2, a3, a4, a5, a6, arcgoal);
            a_tot = self.math.slow_add(a, a_tot);
            if q == h {
                break;
            }
            p = q;
        }
        self.check_arith();
        a_tot
    }

    /// `mp_get_arc_time`: the time on path `h` when the arc length
    /// reaches `arc0_orig`.
    pub fn get_arc_time(&mut self, h: KnotId, arc0_orig: Number) -> Number {
        if arc0_orig.negative() {
            // Deal with a negative `arc0_orig` value.
            let ret = if self.k(h).left_type == ENDPOINT {
                self.math.zero()
            } else {
                let p = self.htap_ypoc(h);
                let r = -self.get_arc_time(p, -arc0_orig);
                self.toss_knot_list(p);
                r
            };
            self.check_arith();
            return ret;
        }
        let mut t_tot = self.math.zero();
        let mut arc0 = arc0_orig;
        if arc0.equal(self.math.c.inf_t) {
            arc0 = arc0.add_scaled(-1);
        }
        let mut arc = arc0;
        let mut p = h;
        while self.k(p).right_type != ENDPOINT && arc.positive() {
            let q = self.next_knot(p);
            let [a1, a2, a3, a4, a5, a6] = self.arc_test_args(p, q);
            let t = self.do_arc_test(a1, a2, a3, a4, a5, a6, arc);
            // Update `arc` and `t_tot` after `do_arc_test` has returned `t`.
            if t.negative() {
                t_tot = t_tot + t;
                t_tot = t_tot + self.math.c.two_t;
                arc = self.math.zero();
            } else {
                t_tot = t_tot + self.math.c.unity_t;
                arc = arc - t;
            }
            if q == h && arc.positive() {
                // Update `t_tot` and `arc` to avoid going around the cyclic
                // path too many times, but report an overflow.
                let mut d1 = arc0 - arc;
                let mut n1 = if d1.greater(arc) {
                    self.math.zero()
                } else {
                    arc.div_raw(d1).floor()
                };
                let n = n1;
                n1 = n1.mul_raw(d1);
                arc = arc - n1;
                let v1 = self.math.from_int(n.to_int().wrapping_add(1));
                d1 = self.math.c.inf_t.div_raw(v1);
                if t_tot.greater(d1) {
                    self.math.arith_error = true;
                    self.check_arith();
                    return self.math.c.inf_t;
                }
                t_tot = t_tot.mul_raw(v1);
            }
            p = q;
        }
        self.check_arith();
        t_tot
    }
}

#[cfg(test)]
mod tests {
    use crate::codes::*;
    use crate::knot::KnotId;
    use crate::number::Mode;
    use crate::{Mp, X_CODE, Y_CODE};

    /// A knot: `(x, y)`, its left control point, its right control point.
    type K = ((f64, f64), (f64, f64), (f64, f64));

    /// Builds a path of explicit cubics; `ks[i].2` and `ks[i+1].1` are the
    /// controls between knots `i` and `i+1`.
    fn path(mp: &mut Mp, ks: &[K], cyclic: bool) -> KnotId {
        let ids: Vec<KnotId> = ks.iter().map(|_| mp.new_knot()).collect();
        for (i, &((x, y), (lx, ly), (rx, ry))) in ks.iter().enumerate() {
            let n = mp.math.from_double(x);
            let k = mp.km(ids[i]);
            k.x_coord = n;
            let (y, lx, ly, rx, ry) = (
                mp.math.from_double(y),
                mp.math.from_double(lx),
                mp.math.from_double(ly),
                mp.math.from_double(rx),
                mp.math.from_double(ry),
            );
            let k = mp.km(ids[i]);
            k.y_coord = y;
            k.left_x = lx;
            k.left_y = ly;
            k.right_x = rx;
            k.right_y = ry;
            k.left_type = EXPLICIT;
            k.right_type = EXPLICIT;
            k.next = ids[(i + 1) % ids.len()];
        }
        if !cyclic {
            mp.km(ids[0]).left_type = ENDPOINT;
            mp.km(*ids.last().unwrap()).right_type = ENDPOINT;
        }
        ids[0]
    }

    fn paths(mp: &mut Mp) -> Vec<KnotId> {
        let z = (0.0, 0.0);
        vec![
            // p1=(0,0)..controls (10,20) and (30,-5)..(40,10)
            path(
                mp,
                &[
                    (z, z, (10.0, 20.0)),
                    ((40.0, 10.0), (30.0, -5.0), (40.0, 10.0)),
                ],
                false,
            ),
            // p2=(0,0)..controls (3,4) and (6,8)..(9,12)
            path(
                mp,
                &[(z, z, (3.0, 4.0)), ((9.0, 12.0), (6.0, 8.0), (9.0, 12.0))],
                false,
            ),
            // p3=(0,0)..controls (10,-5) and (20,5)..(30,0)..controls (35,20)
            //   and (10,30)..(0,20)..controls (-10,10) and (-5,5)..cycle
            path(
                mp,
                &[
                    (z, (-5.0, 5.0), (10.0, -5.0)),
                    ((30.0, 0.0), (20.0, 5.0), (35.0, 20.0)),
                    ((0.0, 20.0), (10.0, 30.0), (-10.0, 10.0)),
                ],
                true,
            ),
            // p4=(5,5)..controls (5,5) and (5,5)..(5,5)
            path(mp, &[((5.0, 5.0), (5.0, 5.0), (5.0, 5.0)); 2], false),
            // p5=(0,0)..controls (50,40) and (-20,40)..(30,0)
            path(
                mp,
                &[
                    (z, z, (50.0, 40.0)),
                    ((30.0, 0.0), (-20.0, 40.0), (30.0, 0.0)),
                ],
                false,
            ),
            // p6=(1,2)
            path(mp, &[((1.0, 2.0), (1.0, 2.0), (1.0, 2.0))], false),
            // p7=(0,0)..controls (0,0) and (0,0)..(10,0)..controls (10,0)
            //   and (10,0)..(10,10)
            path(
                mp,
                &[
                    (z, z, z),
                    ((10.0, 0.0), z, (10.0, 0.0)),
                    ((10.0, 10.0), (10.0, 0.0), (10.0, 10.0)),
                ],
                false,
            ),
            // p8=(0,0)..controls (3000,0) and (4000,4000)..(1000,4000)
            //   ..controls (-2000,4000) and (-100,-100)..cycle
            path(
                mp,
                &[
                    (z, (-100.0, -100.0), (3000.0, 0.0)),
                    ((1000.0, 4000.0), (4000.0, 4000.0), (-2000.0, 4000.0)),
                ],
                true,
            ),
        ]
    }

    /// For each path: arclength, llcorner, urcorner, and the arctimes of
    /// 12, 0.5, 200 and -7.
    fn run(mode: Mode) -> (Mp, Vec<String>, Vec<KnotId>) {
        let mut mp = Mp::new(mode);
        mp.math.fused = true; // the oracle is Ubuntu's mpost
        let ps = paths(&mut mp);
        let mut out = Vec::new();
        for &p in &ps {
            let l = mp.get_arc_length(p);
            out.push(l.to_string_mp());
            mp.path_bbox(p);
            out.push(format!(
                "({},{})",
                mp.bbmin[X_CODE].to_string_mp(),
                mp.bbmin[Y_CODE].to_string_mp()
            ));
            out.push(format!(
                "({},{})",
                mp.bbmax[X_CODE].to_string_mp(),
                mp.bbmax[Y_CODE].to_string_mp()
            ));
            for a in [12.0, 0.5, 200.0, -7.0] {
                let a = mp.math.from_double(a);
                out.push(mp.get_arc_time(p, a).to_string_mp());
            }
        }
        (mp, out, ps)
    }

    fn check(got: &[String], want: &str) {
        let want: Vec<&str> = want.split_whitespace().collect();
        assert_eq!(got.len(), want.len());
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            assert_eq!(g, w, "value {i} (path p{})", i / 7 + 1);
        }
    }

    #[test]
    fn scaled_against_mpost() {
        let (mut mp, out, ps) = run(Mode::Scaled);
        // Observed with mpost 2.11.
        check(
            &out,
            "45.5482 (0,0) (40,10) 0.23882 0.00755 1 0 \
             15 (0,0) (9,12) 0.79999 0.03333 1 0 \
             101.67111 (-5.7735,-1.44337) (30.65384,23.92305) 0.39087 0.01505 5.84116 -0.34123 \
             0 (5,5) (5,5) 1 1 1 0 \
             78.9109 (0,0) (30,30) 0.07147 0.00262 1 0 \
             0 (1,2) (1,2) 0 0 0 0 \
             20 (0,0) (10,10) 1.5848 0.3684 2 0 \
             12001.1285 (-684.8975,-1.79997) (2811.3883,4000) 0.00134 0.00006 0.02255 -0.01672",
        );
        let mut t = Vec::new();
        for (p, a) in [(2, 1000.0), (2, -1000.0), (7, 4000.0), (7, 30000.0)] {
            let a = mp.math.from_double(a);
            t.push(mp.get_arc_time(ps[p], a).to_string_mp());
        }
        // `arctime 32767.99998 of p8`: the goal is `EL_GORDO`.
        let inf = mp.math.c.inf_t;
        t.push(mp.get_arc_time(ps[7], inf).to_string_mp());
        check(&t, "29.20111 -29.45648 0.55602 4.89642 5.30585");
        assert!(mp.term_out.is_empty());
    }

    #[test]
    fn scaled_overflow() {
        let mut mp = Mp::new(Mode::Scaled);
        // q=(0,0)..controls (20000,0) and (20000,0)..(20000,0)
        //   ..controls (20000,10) and (20000,10)..(20000,10)
        let (a, b, c) = ((0.0, 0.0), (20000.0, 0.0), (20000.0, 10.0));
        let q = path(&mut mp, &[(a, a, b), (b, b, b), (c, c, c)], false);
        let mut t = vec![mp.get_arc_length(q).to_string_mp()];
        for a in [5.0, 30000.0] {
            let a = mp.math.from_double(a);
            t.push(mp.get_arc_time(q, a).to_string_mp());
        }
        // Observed with mpost 2.11, each after "Arithmetic overflow".
        check(&t, "32767.99998 0 0");
        let msgs = String::from_utf8_lossy(&mp.term_out);
        assert_eq!(msgs.matches("! Arithmetic overflow.").count(), 3);
        assert!(!mp.math.arith_error);
    }

    #[test]
    fn double_against_mpost() {
        let (mut mp, out, ps) = run(Mode::Double);
        // Observed with mpost 2.11 -numbersystem=double.
        check(
            &out,
            "45.548193875538658 (0,0) (40,10) 0.23880316660541023 0.0075437310054482509 1 0 \
             15.000007629394531 (0,0) (9,12) 0.79999943440741395 0.033333336422767701 1 0 \
             101.67110332599792 (-5.7735026918962573,-1.4433756729740643) \
             (30.653841409022107,23.923048454132637) 0.39086751422830179 \
             0.015037819725987944 5.8411517449976857 -0.3412261275563413 \
             7.62939453125e-06 (5,5) (5,5) 1 1 1 0 \
             78.910905321497921 (0,0) (30,30) 0.071465164235519296 0.0026155561049661102 1 0 \
             0 (1,2) (1,2) 0 0 0 0 \
             20.000015258789062 (0,0) (10,10) 1.5848021428552088 0.3684031767065834 2 0 \
             12001.128465343068 (-684.89750474112327,-1.7999709682101819) \
             (2811.3883008418966,4000) 0.0013345181159141184 5.5557612697709757e-05 \
             0.022550346669728993 -0.016713291372536077",
        );
        let mut t = Vec::new();
        for (p, a) in [
            (2, 1000.0),
            (2, -1000.0),
            (7, 100000.0),
            (7, 4000.0),
            (7, 30000.0),
        ] {
            let a = mp.math.from_double(a);
            t.push(mp.get_arc_time(ps[p], a).to_string_mp());
        }
        check(
            &t,
            "29.201105566126181 -29.456473816911011 16.554485900344211 \
             0.55600399355421026 4.8964127168894782",
        );
        assert!(mp.term_out.is_empty());
    }
}
