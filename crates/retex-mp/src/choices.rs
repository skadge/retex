//! Choosing control points (Hobby's algorithm) (`mp.w`).

use crate::Mp;
use crate::codes::*;
use crate::knot::KnotId;
use crate::number::Number;

/// The globals of this part of `mp.w`.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// Maximum number of knots between breakpoints of a path.
    pub path_size: usize,
    /// The coordinates of `z[k+1]-z[k]`.
    pub delta_x: Vec<Number>,
    /// See [`State::delta_x`].
    pub delta_y: Vec<Number>,
    /// Knot differences, `d[k,k+1]`.
    pub delta: Vec<Number>,
    /// Turning angles.
    pub psi: Vec<Number>,
    /// Values of `theta[k]`.
    pub theta: Vec<Number>,
    /// Values of `u[k]`.
    pub uu: Vec<Number>,
    /// Values of `v[k]`.
    pub vv: Vec<Number>,
    /// Values of `w[k]`.
    pub ww: Vec<Number>,
    /// Sine of theta, for `set_controls`.
    pub st: Number,
    /// Cosine of theta.
    pub ct: Number,
    /// Sine of phi.
    pub sf: Number,
    /// Cosine of phi.
    pub cf: Number,
}

impl Mp {
    /// `mp_make_choices`: chooses the control points of the path `knots`.
    pub(crate) fn make_choices(&mut self, knots: KnotId) {
        if self.choices.path_size == 0 {
            // "Initialize table entries": `mp_reallocate_paths(mp, 1000)`.
            self.reallocate_paths(1000);
        }
        self.check_arith();
        if self.internal_value(TRACING_CHOICES).positive() {
            self.print_path(knots, ", before choices", true);
        }
        // If consecutive knots are equal, join them explicitly.
        let mut p = knots;
        loop {
            let q = self.next_knot(p);
            let (px, py, prt) = (self.k(p).x_coord, self.k(p).y_coord, self.k(p).right_type);
            if px.equal(self.k(q).x_coord) && py.equal(self.k(q).y_coord) && prt > EXPLICIT {
                let unity = self.math.c.unity_t;
                self.km(p).right_type = EXPLICIT;
                if self.k(p).left_type == OPEN {
                    self.km(p).left_type = CURL;
                    self.km(p).left_x = unity;
                }
                self.km(q).left_type = EXPLICIT;
                if self.k(q).right_type == OPEN {
                    self.km(q).right_type = CURL;
                    self.km(q).right_x = unity;
                }
                self.km(p).right_x = px;
                self.km(q).left_x = px;
                self.km(p).right_y = py;
                self.km(q).left_y = py;
            }
            p = q;
            if p == knots {
                break;
            }
        }
        // Find the first breakpoint, `h`, on the path; insert an artificial
        // breakpoint if the path is an unbroken cycle.
        let mut h = knots;
        loop {
            if self.k(h).left_type != OPEN {
                break;
            }
            if self.k(h).right_type != OPEN {
                break;
            }
            h = self.next_knot(h);
            if h == knots {
                self.km(h).left_type = END_CYCLE;
                break;
            }
        }
        p = h;
        loop {
            // Fill in the control points between `p` and the next
            // breakpoint, then advance `p` to that breakpoint.
            let mut q = self.next_knot(p);
            if self.k(p).right_type >= GIVEN {
                while self.k(q).left_type == OPEN && self.k(q).right_type == OPEN {
                    q = self.next_knot(q);
                }
                // Fill in the control information between consecutive
                // breakpoints `p` and `q`.
                let n = self.choices_turning_angles(p, q);
                self.choices_remove_open_types(p, q);
                self.solve_choices(p, q, n);
            } else if self.k(p).right_type == ENDPOINT {
                // Give reasonable values for the unused control points.
                let (px, py) = (self.k(p).x_coord, self.k(p).y_coord);
                let (qx, qy) = (self.k(q).x_coord, self.k(q).y_coord);
                self.km(p).right_x = px;
                self.km(p).right_y = py;
                self.km(q).left_x = qx;
                self.km(q).left_y = qy;
            }
            p = q;
            if p == h {
                break;
            }
        }
        if self.internal_value(TRACING_CHOICES).positive() {
            self.print_path(knots, ", after choices", true);
        }
        if self.math.arith_error {
            // Report an unexpected problem during the choice-making.
            self.back_error(
                "Some number got too big",
                &[
                    "The path that I just computed is out of range.",
                    "So it will probably look funny. Proceed, for a laugh.",
                ],
                true,
            );
            self.get_x_next();
            self.math.arith_error = false;
        }
    }

    /// `n_arg`, reporting an error.
    fn choices_n_arg(&mut self, x: Number, y: Number) -> Number {
        let r = self.math.n_arg(x, y);
        self.checked(r)
    }

    /// "Calculate the turning angles `psi[k]` and the distances
    /// `d[k,k+1]`; set `n` to the length of the path."
    fn choices_turning_angles(&mut self, p: KnotId, q: KnotId) -> usize {
        'restart: loop {
            let mut k = 0usize;
            let mut s = p;
            let mut n = self.choices.path_size;
            loop {
                let t = self.next_knot(s);
                let dx = self.knots[t].x_coord - self.knots[s].x_coord;
                let dy = self.knots[t].y_coord - self.knots[s].y_coord;
                self.choices.delta_x[k] = dx;
                self.choices.delta_y[k] = dy;
                self.choices.delta[k] = self.math.pyth_add(dx, dy);
                if k > 0 {
                    let c = &self.choices;
                    let (dxp, dyp, dp) = (c.delta_x[k - 1], c.delta_y[k - 1], c.delta[k - 1]);
                    let sine = self.math.make_fraction(dyp, dp);
                    let cosine = self.math.make_fraction(dxp, dp);
                    let r1 = self.math.take_fraction(dx, cosine);
                    let r2 = self.math.take_fraction(dy, sine);
                    let arg1 = r1 + r2;
                    let r1 = self.math.take_fraction(dy, cosine);
                    let r2 = self.math.take_fraction(dx, sine);
                    let arg2 = r1 - r2;
                    self.choices.psi[k] = self.choices_n_arg(arg1, arg2);
                }
                k += 1;
                s = t;
                if k == self.choices.path_size {
                    let l = self.choices.path_size + self.choices.path_size / 4;
                    // A walk that never meets `q` would grow the arrays
                    // without end: no path has more knots than there are.
                    if l > crate::knot::MAX_KNOTS {
                        crate::number::overflow("path size", crate::knot::MAX_KNOTS as i64);
                    }
                    self.reallocate_paths(l);
                    continue 'restart; // retry, loop size has changed
                }
                if s == q {
                    n = k;
                }
                if k >= n && self.k(s).left_type != END_CYCLE {
                    break;
                }
            }
            if k == n {
                self.choices.psi[k] = self.math.zero();
            } else {
                self.choices.psi[k] = self.choices.psi[1];
            }
            return n;
        }
    }

    /// "Remove `open` types at the breakpoints."
    fn choices_remove_open_types(&mut self, p: KnotId, q: KnotId) {
        let unity = self.math.c.unity_t;
        if self.k(q).left_type == OPEN {
            let qk = self.k(q);
            let delx = qk.right_x - qk.x_coord;
            let dely = qk.right_y - qk.y_coord;
            if delx.is_zero() && dely.is_zero() {
                self.km(q).left_type = CURL;
                self.km(q).left_x = unity;
            } else {
                self.km(q).left_type = GIVEN;
                let a = self.choices_n_arg(delx, dely);
                self.km(q).left_x = a;
            }
        }
        if self.k(p).right_type == OPEN && self.k(p).left_type == EXPLICIT {
            let pk = self.k(p);
            let delx = pk.x_coord - pk.left_x;
            let dely = pk.y_coord - pk.left_y;
            if delx.is_zero() && dely.is_zero() {
                self.km(p).right_type = CURL;
                self.km(p).right_x = unity;
            } else {
                self.km(p).right_type = GIVEN;
                let a = self.choices_n_arg(delx, dely);
                self.km(p).right_x = a;
            }
        }
    }

    /// `mp_reallocate_paths`: makes room for `l` knots between
    /// breakpoints.
    pub(crate) fn reallocate_paths(&mut self, l: usize) {
        let z = self.math.zero();
        let c = &mut self.choices;
        for v in [
            &mut c.delta_x,
            &mut c.delta_y,
            &mut c.delta,
            &mut c.psi,
            &mut c.theta,
            &mut c.uu,
            &mut c.vv,
            &mut c.ww,
        ] {
            v.resize(l, z);
        }
        c.path_size = l;
    }

    /// `mp_solve_choices`: chooses the angles between breakpoints `p` and
    /// `q`, `n` knots apart, and sets the control points.
    pub(crate) fn solve_choices(&mut self, p: KnotId, q: KnotId, n: usize) {
        let unity_t = self.math.c.unity_t;
        let two_t = self.math.c.two_t;
        let fraction_one_t = self.math.c.fraction_one_t;
        let fraction_half_t = self.math.c.fraction_half_t;
        let fraction_three_t = self.math.c.fraction_three_t;
        let mut ff;
        let mut k = 0usize;
        let mut s = p;
        let mut r = KnotId::NULL;
        'found: loop {
            let t = self.next_knot(s);
            if k == 0 {
                // Get the linear equations started; or return with the
                // control points in place, if linear equations needn't be
                // solved.
                match self.k(s).right_type {
                    GIVEN => {
                        if self.k(t).left_type == GIVEN {
                            // Reduce to simple case of two givens and return.
                            let (dx, dy) = (self.choices.delta_x[0], self.choices.delta_y[0]);
                            let narg = self.choices_n_arg(dx, dy);
                            let arg1 = self.k(p).right_x - narg;
                            let (ct, st) = self.math.sin_cos(arg1);
                            self.choices.ct = ct;
                            self.choices.st = st;
                            let arg1 = self.k(q).left_x - narg;
                            let (cf, sf) = self.math.sin_cos(arg1);
                            self.choices.cf = cf;
                            self.choices.sf = -sf;
                            self.set_controls(p, q, 0);
                            return;
                        } else {
                            // Set up the equation for a given value of
                            // theta_0.
                            let (dx, dy) = (self.choices.delta_x[0], self.choices.delta_y[0]);
                            let narg = self.choices_n_arg(dx, dy);
                            let mut v = self.k(s).right_x - narg;
                            self.reduce_angle(&mut v);
                            self.choices.vv[0] = v;
                            self.choices.uu[0] = self.math.zero();
                            self.choices.ww[0] = self.math.zero();
                        }
                    }
                    CURL => {
                        if self.k(t).left_type == CURL {
                            // Reduce to simple case of straight line and
                            // return.
                            self.straight_line_choices(p, q);
                            return;
                        } else {
                            // Set up the equation for a curl at theta_0.
                            let cc = self.k(s).right_x;
                            let lt = self.k(t).left_y.abs();
                            let rt = self.k(s).right_y.abs();
                            let u0 = if rt.equal(unity_t) && lt.equal(unity_t) {
                                let arg1 = cc.double() + unity_t;
                                let arg2 = cc + two_t;
                                self.math.make_fraction(arg1, arg2)
                            } else {
                                self.curl_ratio(cc, rt, lt)
                            };
                            self.choices.uu[0] = u0;
                            let psi1 = self.choices.psi[1];
                            let v0 = self.math.take_fraction(psi1, u0);
                            self.choices.vv[0] = -v0;
                            self.choices.ww[0] = self.math.zero();
                        }
                    }
                    OPEN => {
                        self.choices.uu[0] = self.math.zero();
                        self.choices.vv[0] = self.math.zero();
                        self.choices.ww[0] = fraction_one_t; // this begins a cycle
                    }
                    _ => {} // there are no other cases
                }
            } else {
                match self.k(s).left_type {
                    END_CYCLE | OPEN => {
                        // Set up equation to match mock curvatures at z_k;
                        // then goto found with theta_n adjusted to equal
                        // theta_0, if a cycle has ended.
                        let mut aa;
                        let mut bb;
                        let mut dd;
                        let mut ee;
                        // Calculate aa=A_k/B_k, bb=D_k/C_k,
                        // dd=(3-alpha_{k-1})d_{k,k+1}, ee=(3-beta_{k+1})d_{k-1,k},
                        // and cc=(B_k-u_{k-1}A_k)/B_k.
                        let rtension = self.k(r).right_y.abs();
                        if rtension.equal(unity_t) {
                            aa = fraction_half_t;
                            dd = self.choices.delta[k].double();
                        } else {
                            let arg2 = rtension.multiply_int(3) - unity_t;
                            aa = self.math.make_fraction(unity_t, arg2);
                            let ret = self.math.make_fraction(unity_t, rtension);
                            let arg1 = fraction_three_t - ret;
                            let dk = self.choices.delta[k];
                            dd = self.math.take_fraction(dk, arg1);
                        }
                        let ltension = self.k(t).left_y.abs();
                        if ltension.equal(unity_t) {
                            bb = fraction_half_t;
                            ee = self.choices.delta[k - 1].double();
                        } else {
                            let arg2 = ltension.multiply_int(3) - unity_t;
                            bb = self.math.make_fraction(unity_t, arg2);
                            let ret = self.math.make_fraction(unity_t, ltension);
                            let arg1 = fraction_three_t - ret;
                            let dk1 = self.choices.delta[k - 1];
                            ee = self.math.take_fraction(dk1, arg1);
                        }
                        let ukm1 = self.choices.uu[k - 1];
                        let r1 = self.math.take_fraction(ukm1, aa);
                        let cc = fraction_one_t - r1;
                        // Calculate the ratio ff=C_k/(C_k+B_k-u_{k-1}A_k).
                        dd = self.math.take_fraction(dd, cc);
                        let lt = self.k(s).left_y.abs();
                        let rt = self.k(s).right_y.abs();
                        if !lt.equal(rt) {
                            if lt.less(rt) {
                                let r1 = self.math.make_fraction(lt, rt);
                                ff = self.math.take_fraction(r1, r1);
                                dd = self.math.take_fraction(dd, ff);
                            } else {
                                let r1 = self.math.make_fraction(rt, lt);
                                ff = self.math.take_fraction(r1, r1);
                                ee = self.math.take_fraction(ee, ff);
                            }
                        }
                        ff = self.math.make_fraction(ee, dd + ee);
                        self.choices.uu[k] = self.math.take_fraction(ff, bb);
                        // Calculate the values of v_k and w_k.
                        let (psik1, uk) = (self.choices.psi[k + 1], self.choices.uu[k]);
                        let mut acc = -self.math.take_fraction(psik1, uk);
                        if self.k(r).right_type == CURL {
                            let arg2 = fraction_one_t - ff;
                            let psi1 = self.choices.psi[1];
                            let r1 = self.math.take_fraction(psi1, arg2);
                            self.choices.ww[k] = self.math.zero();
                            self.choices.vv[k] = acc - r1;
                        } else {
                            let arg1 = fraction_one_t - ff;
                            ff = self.math.make_fraction(arg1, cc);
                            let psik = self.choices.psi[k];
                            let r1 = self.math.take_fraction(psik, ff);
                            acc = acc - r1;
                            ff = self.math.take_fraction(ff, aa);
                            let vkm1 = self.choices.vv[k - 1];
                            let r1 = self.math.take_fraction(vkm1, ff);
                            self.choices.vv[k] = acc - r1;
                            let wkm1 = self.choices.ww[k - 1];
                            if wkm1.is_zero() {
                                self.choices.ww[k] = self.math.zero();
                            } else {
                                self.choices.ww[k] = -self.math.take_fraction(wkm1, ff);
                            }
                        }
                        if self.k(s).left_type == END_CYCLE {
                            // Adjust theta_n to equal theta_0 and goto found.
                            aa = self.math.zero();
                            bb = fraction_one_t; // we have k==n
                            loop {
                                k -= 1;
                                if k == 0 {
                                    k = n;
                                }
                                let c = &self.choices;
                                let (uk, vk, wk) = (c.uu[k], c.vv[k], c.ww[k]);
                                let r1 = self.math.take_fraction(aa, uk);
                                aa = vk - r1;
                                let r1 = self.math.take_fraction(bb, uk);
                                bb = wk - r1;
                                if k == n {
                                    break;
                                }
                            }
                            let arg2 = fraction_one_t - bb;
                            aa = self.math.make_fraction(aa, arg2);
                            self.choices.theta[n] = aa;
                            self.choices.vv[0] = aa;
                            for k in 1..n {
                                let wk = self.choices.ww[k];
                                let r1 = self.math.take_fraction(aa, wk);
                                self.choices.vv[k] = self.choices.vv[k] + r1;
                            }
                            break 'found;
                        }
                    }
                    CURL => {
                        // Set up equation for a curl at theta_n and goto
                        // found.
                        let cc = self.k(s).left_x;
                        let lt = self.k(s).left_y.abs();
                        let rt = self.k(r).right_y.abs();
                        ff = if rt.equal(unity_t) && lt.equal(unity_t) {
                            let arg1 = cc.double() + unity_t;
                            let arg2 = cc + two_t;
                            self.math.make_fraction(arg1, arg2)
                        } else {
                            self.curl_ratio(cc, lt, rt)
                        };
                        let (vn1, un1) = (self.choices.vv[n - 1], self.choices.uu[n - 1]);
                        let arg1 = self.math.take_fraction(vn1, ff);
                        let r1 = self.math.take_fraction(ff, un1);
                        let arg2 = fraction_one_t - r1;
                        self.choices.theta[n] = -self.math.make_fraction(arg1, arg2);
                        break 'found;
                    }
                    GIVEN => {
                        // Calculate the given value of theta_n and goto
                        // found.
                        let (dx, dy) = (self.choices.delta_x[n - 1], self.choices.delta_y[n - 1]);
                        let narg = self.choices_n_arg(dx, dy);
                        let mut th = self.k(s).left_x - narg;
                        self.reduce_angle(&mut th);
                        self.choices.theta[n] = th;
                        break 'found;
                    }
                    _ => {} // there are no other cases
                }
            }
            r = s;
            s = t;
            k += 1;
        }
        // Finish choosing angles and assigning control points.
        for k in (0..n).rev() {
            let c = &self.choices;
            let (th1, uk, vk) = (c.theta[k + 1], c.uu[k], c.vv[k]);
            let r1 = self.math.take_fraction(th1, uk);
            self.choices.theta[k] = vk - r1;
        }
        s = p;
        k = 0;
        loop {
            let t = self.next_knot(s);
            let thk = self.choices.theta[k];
            let (ct, st) = self.math.sin_cos(thk);
            self.choices.ct = ct;
            self.choices.st = st;
            let arg = -self.choices.psi[k + 1] - self.choices.theta[k + 1];
            let (cf, sf) = self.math.sin_cos(arg);
            self.choices.cf = cf;
            self.choices.sf = sf;
            self.set_controls(s, t, k);
            k += 1;
            s = t;
            if k == n {
                break;
            }
        }
    }

    /// "Reduce to simple case of straight line" between `p` and `q`.
    fn straight_line_choices(&mut self, p: KnotId, q: KnotId) {
        let unity_t = self.math.c.unity_t;
        let epsilon_t = self.math.c.epsilon_t;
        self.km(p).right_type = EXPLICIT;
        self.km(q).left_type = EXPLICIT;
        let lt = self.k(q).left_y.abs();
        let rt = self.k(p).right_y.abs();
        let (dx, dy) = (self.choices.delta_x[0], self.choices.delta_y[0]);
        let third = |d: Number| {
            if d.nonnegative() {
                (d + epsilon_t).divide_int(3)
            } else {
                (d - epsilon_t).divide_int(3)
            }
        };
        if rt.equal(unity_t) {
            let pk = self.km(p);
            pk.right_x = pk.x_coord + third(dx);
            pk.right_y = pk.y_coord + third(dy);
        } else {
            let ff = self.math.make_fraction(unity_t, rt.multiply_int(3)); // alpha/3
            let r1 = self.math.take_fraction(dx, ff);
            let r2 = self.math.take_fraction(dy, ff);
            let pk = self.km(p);
            pk.right_x = pk.x_coord + r1;
            pk.right_y = pk.y_coord + r2;
        }
        if lt.equal(unity_t) {
            let qk = self.km(q);
            qk.left_x = qk.x_coord - third(dx);
            qk.left_y = qk.y_coord - third(dy);
        } else {
            let ff = self.math.make_fraction(unity_t, lt.multiply_int(3)); // beta/3
            let r1 = self.math.take_fraction(dx, ff);
            let r2 = self.math.take_fraction(dy, ff);
            let qk = self.km(q);
            qk.left_x = qk.x_coord - r1;
            qk.left_y = qk.y_coord - r2;
        }
    }

    /// `mp_reduce_angle`: brings `a` into the range `[-180,180]` degrees.
    pub(crate) fn reduce_angle(&mut self, a: &mut Number) {
        let abs_a = a.abs();
        if abs_a.greater(self.math.c.one_eighty_deg_t) {
            if a.positive() {
                *a = *a - self.math.c.three_sixty_deg_t;
            } else {
                *a = *a + self.math.c.three_sixty_deg_t;
            }
        }
    }

    /// `mp_curl_ratio`: `((3-alpha)alpha^2 gamma+beta^3) /
    /// (alpha^3 gamma+(3-beta)beta^2)`, at most 4.
    pub(crate) fn curl_ratio(
        &mut self,
        gamma_orig: Number,
        a_tension: Number,
        b_tension: Number,
    ) -> Number {
        let c = &self.math.c;
        let (unity_t, three_t, twelvebits_3) = (c.unity_t, c.three_t, c.twelvebits_3);
        let (fraction_three_t, fraction_four_t) = (c.fraction_three_t, c.fraction_four_t);
        let m = &mut self.math;
        let alpha = m.make_fraction(unity_t, a_tension);
        let mut beta = m.make_fraction(unity_t, b_tension);
        let mut gamma = gamma_orig;
        let mut denom;
        let mut arg1;
        if alpha.lessequal(beta) {
            let mut ff = m.make_fraction(alpha, beta);
            arg1 = ff;
            ff = m.take_fraction(arg1, arg1);
            arg1 = gamma;
            gamma = m.take_fraction(arg1, ff);
            beta = beta.fraction_to_scaled();
            denom = m.take_fraction(gamma, alpha);
            denom = denom + three_t;
        } else {
            let mut ff = m.make_fraction(beta, alpha);
            arg1 = ff;
            ff = m.take_fraction(arg1, arg1);
            arg1 = m.take_fraction(beta, ff);
            arg1 = arg1.fraction_to_scaled();
            beta = arg1;
            denom = m.take_fraction(gamma, alpha);
            arg1 = ff.div_raw(twelvebits_3);
            denom = denom + arg1;
        }
        denom = denom - beta;
        arg1 = fraction_three_t - alpha;
        let mut num = m.take_fraction(gamma, arg1);
        num = num + beta;
        arg1 = denom.double().double(); // arg1 = 4*denom
        if num.greaterequal(arg1) {
            fraction_four_t
        } else {
            m.make_fraction(num, denom)
        }
    }

    /// `mp_set_controls`: puts the control points into the consecutive
    /// knots `p` and `q`, from `st`, `ct`, `sf` and `cf`.
    pub(crate) fn set_controls(&mut self, p: KnotId, q: KnotId, k: usize) {
        let fraction_one_t = self.math.c.fraction_one_t;
        let unity_t = self.math.c.unity_t;
        let lt = self.k(q).left_y.abs();
        let rt = self.k(p).right_y.abs();
        let c = &self.choices;
        let (st, ct, sf, cf) = (c.st, c.ct, c.sf, c.cf);
        let mut rr = self.math.velocity(st, ct, sf, cf, rt);
        let mut ss = self.math.velocity(sf, cf, st, ct, lt);
        let p_neg = self.k(p).right_y.negative();
        let q_neg = self.k(q).left_y.negative();
        if (p_neg || q_neg)
            && ((st.nonnegative() && sf.nonnegative()) || (st.nonpositive() && sf.nonpositive()))
        {
            // Decrease the velocities, if necessary, to stay inside the
            // bounding triangle.
            let r1 = self.math.take_fraction(st.abs(), cf);
            let r2 = self.math.take_fraction(sf.abs(), ct);
            let mut sine = r1 + r2;
            if sine.positive() {
                let arg1 = fraction_one_t + unity_t; // safety factor
                sine = self.math.take_fraction(sine, arg1);
                if p_neg {
                    let v = self.math.ab_vs_cd(sf.abs(), fraction_one_t, rr, sine);
                    if v.negative() {
                        rr = self.math.make_fraction(sf.abs(), sine);
                    }
                }
                if q_neg {
                    let v = self.math.ab_vs_cd(st.abs(), fraction_one_t, ss, sine);
                    if v.negative() {
                        ss = self.math.make_fraction(st.abs(), sine);
                    }
                }
            }
        }
        let (dx, dy) = (self.choices.delta_x[k], self.choices.delta_y[k]);
        let m = &mut self.math;
        let r1 = m.take_fraction(dx, ct);
        let r2 = m.take_fraction(dy, st);
        let tmp = m.take_fraction(r1 - r2, rr);
        let right_x = self.knots[p].x_coord + tmp;
        let r1 = m.take_fraction(dy, ct);
        let r2 = m.take_fraction(dx, st);
        let tmp = m.take_fraction(r1 + r2, rr);
        let right_y = self.knots[p].y_coord + tmp;
        let r1 = m.take_fraction(dx, cf);
        let r2 = m.take_fraction(dy, sf);
        let tmp = m.take_fraction(r1 + r2, ss);
        let left_x = self.knots[q].x_coord - tmp;
        let r1 = m.take_fraction(dy, cf);
        let r2 = m.take_fraction(dx, sf);
        let tmp = m.take_fraction(r1 - r2, ss);
        let left_y = self.knots[q].y_coord - tmp;
        let pk = &mut self.knots[p];
        pk.right_x = right_x;
        pk.right_y = right_y;
        pk.right_type = EXPLICIT;
        let qk = &mut self.knots[q];
        qk.left_x = left_x;
        qk.left_y = left_y;
        qk.left_type = EXPLICIT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NEW_STRING;
    use crate::number::Mode;

    /// A tokenizer for the path expressions of the tests.
    struct Lexer<'a> {
        s: &'a [u8],
        i: usize,
    }

    impl Lexer<'_> {
        fn skip_ws(&mut self) {
            while self.i < self.s.len() && self.s[self.i] == b' ' {
                self.i += 1;
            }
        }

        fn peek(&mut self, t: &str) -> bool {
            self.skip_ws();
            self.s[self.i..].starts_with(t.as_bytes())
        }

        fn eat(&mut self, t: &str) -> bool {
            let r = self.peek(t);
            if r {
                self.i += t.len();
            }
            r
        }

        fn expect(&mut self, t: &str) {
            assert!(self.eat(t), "expected {t} at {}", self.i);
        }

        fn num(&mut self, mp: &Mp) -> Number {
            self.skip_ws();
            let neg = self.eat("-");
            self.skip_ws();
            let st = self.i;
            while self.i < self.s.len()
                && (self.s[self.i].is_ascii_digit()
                    || (self.s[self.i] == b'.'
                        && self.s.get(self.i + 1).is_some_and(u8::is_ascii_digit)))
            {
                self.i += 1;
            }
            let txt = std::str::from_utf8(&self.s[st..self.i]).unwrap();
            let v: f64 = txt.parse().unwrap();
            let n = match mp.math.mode {
                Mode::Scaled => mp.math.from_scaled((v * 65536.0).round() as i32),
                Mode::Double | Mode::Decimal => mp.math.from_double(v),
            };
            if neg { -n } else { n }
        }

        fn pair(&mut self, mp: &Mp) -> (Number, Number) {
            self.expect("(");
            let x = self.num(mp);
            self.expect(",");
            let y = self.num(mp);
            self.expect(")");
            (x, y)
        }

        /// `mp_scan_direction`: the type and value of `{...}`.
        fn dir(&mut self, mp: &mut Mp) -> (u16, Number) {
            self.expect("{");
            let r = if self.eat("curl") {
                (CURL, self.num(mp))
            } else {
                let one = mp.math.c.unity_t;
                let z = mp.math.zero();
                let (x, y) = if self.eat("up") {
                    (z, one)
                } else if self.eat("down") {
                    (z, -one)
                } else if self.eat("left") {
                    (-one, z)
                } else if self.eat("right") {
                    (one, z)
                } else {
                    self.pair(mp)
                };
                (GIVEN, mp.math.n_arg(x, y).unwrap())
            };
            self.expect("}");
            r
        }
    }

    /// Builds the knots of a path expression as `mp_scan_path` does (for
    /// pairs, `..`, `--`, directions, tensions, controls and `cycle`).
    fn scan_path(mp: &mut Mp, src: &str) -> KnotId {
        let src = src.replace("--", "{curl 1}..{curl 1}");
        let mut lx = Lexer {
            s: src.as_bytes(),
            i: 0,
        };
        let unity = mp.math.c.unity_t;
        let new_knot = |mp: &mut Mp, (x, y): (Number, Number)| {
            let k = mp.new_knot();
            let kk = mp.km(k);
            kk.x_coord = x;
            kk.y_coord = y;
            kk.left_type = OPEN;
            kk.right_type = OPEN;
            kk.next = k;
            k
        };
        let c = lx.pair(mp);
        let path_p = new_knot(mp, c);
        let mut path_q = path_p;
        let mut cycle_hit = false;
        let mut x = mp.math.zero();
        let mut y;
        let mut t;
        loop {
            if lx.peek("{") {
                let (tt, v) = lx.dir(mp);
                let q = mp.km(path_q);
                q.right_type = tt;
                q.right_x = v;
                if q.left_type == OPEN {
                    q.left_type = tt;
                    q.left_x = v;
                }
            }
            if !lx.eat("..") {
                break;
            }
            if lx.eat("tension") {
                let at = lx.eat("atleast");
                let mut a = lx.num(mp);
                if at {
                    a = -a;
                }
                mp.km(path_q).right_y = a;
                y = a;
                if lx.eat("and") {
                    let at = lx.eat("atleast");
                    y = lx.num(mp);
                    if at {
                        y = -y;
                    }
                }
                lx.expect("..");
            } else if lx.eat("controls") {
                let (cx, cy) = lx.pair(mp);
                let q = mp.km(path_q);
                q.right_type = EXPLICIT;
                q.right_x = cx;
                q.right_y = cy;
                if lx.eat("and") {
                    (x, y) = lx.pair(mp);
                } else {
                    (x, y) = (cx, cy);
                }
                lx.expect("..");
            } else {
                mp.km(path_q).right_y = unity;
                y = unity;
            }
            t = if mp.k(path_q).right_type == EXPLICIT {
                EXPLICIT
            } else {
                OPEN
            };
            if lx.peek("{") {
                let (tt, v) = lx.dir(mp);
                if t != EXPLICIT {
                    t = tt;
                    x = v;
                }
            } else if t != EXPLICIT {
                x = mp.math.zero();
            }
            let (pp, qq);
            if lx.eat("cycle") {
                cycle_hit = true;
                pp = path_p;
                qq = path_p;
            } else {
                let c = lx.pair(mp);
                pp = new_knot(mp, c);
                qq = pp;
            }
            if mp.k(pp).right_type == OPEN && (t == CURL || t == GIVEN) {
                mp.km(pp).right_type = t;
                mp.km(pp).right_x = x;
            }
            let q = mp.km(path_q);
            if q.right_type == OPEN && (q.left_type == CURL || q.left_type == GIVEN) {
                q.right_type = q.left_type;
                q.right_x = q.left_x;
            }
            q.next = pp;
            let p = mp.km(pp);
            p.left_y = y;
            if t != OPEN {
                p.left_x = x;
                p.left_type = t;
            }
            path_q = qq;
            if cycle_hit {
                break;
            }
        }
        lx.skip_ws();
        assert_eq!(lx.i, lx.s.len(), "trailing input in {src}");
        if !cycle_hit {
            let p = mp.km(path_p);
            p.left_type = ENDPOINT;
            if p.right_type == OPEN {
                p.right_type = CURL;
                p.right_x = unity;
            }
            let q = mp.km(path_q);
            q.right_type = ENDPOINT;
            if q.left_type == OPEN {
                q.left_type = CURL;
                q.left_x = unity;
            }
            q.next = path_p;
        }
        path_p
    }

    /// The path of `src` after `make_choices`, as `pr_path` prints it.
    fn choose(mode: Mode, src: &str) -> String {
        let mut mp = Mp::new(mode);
        mp.math.fused = true; // the oracle is Ubuntu's mpost
        let p = scan_path(&mut mp, src);
        mp.make_choices(p);
        mp.selector = NEW_STRING;
        mp.pr_path(p);
        String::from_utf8(std::mem::take(&mut mp.cur_string)).unwrap()
    }

    /// Compares with MetaPost's `show` output (line breaks removed).
    fn check(mode: Mode, src: &str, expected: &str) {
        assert_eq!(choose(mode, src), expected, "{mode:?}: {src}");
    }

    /// Paths and their `show` output by `mpost` (scaled, then
    /// `-numbersystem=double`), observed with mpost 2.11 (line breaks
    /// removed).
    const CASES: &[(&str, &str, &str)] = &[
        (
            "(0,0)..(10,5)..(20,-3)..(30,0)",
            "(0,0)..controls (1.2988,4.21236) and (5.85083,6.48837) ..(10,5)..controls (14.11957,3.52225) and (16.00551,-1.26477) ..(20,-3)..controls (23.61893,-4.57208) and (27.84406,-3.30453) ..(30,0)",
            "(0,0)..controls (1.2988082398484369,4.2123590842763123) and (5.8508277886698883,6.4883688586870374) ..(10,5)..controls (14.119564480584515,3.5222518680925852) and (16.005510678783779,-1.2647719193067111) ..(20,-3)..controls (23.618924645937827,-4.572080724860303) and (27.844061474415376,-3.3045396763170389) ..(30,0)",
        ),
        (
            "(0,0)..(10,5)..(20,-3)..(30,0)..cycle",
            "(0,0)..controls (-0.75763,4.39645) and (4.79034,7.46202) ..(10,5)..controls (13.90149,3.1562) and (16.29057,-0.81972) ..(20,-3)..controls (24.4264,-5.6017) and (29.76692,-4.0425) ..(30,0)..controls (31.3182,22.86284) and (2.57619,-14.9494) ..cycle",
            "(0,0)..controls (-0.75762683955664933,4.3964523434112852) and (4.7903555200667469,7.4620209588473836) ..(10,5)..controls (13.901493608572197,3.1561968245409089) and (16.290575561379278,-0.81971805265123709) ..(20,-3)..controls (24.426396541220228,-5.6016953924576853) and (29.766919622435925,-4.0424970881392506) ..(30,0)..controls (31.31821484712907,22.862841294292238) and (2.5761831904253012,-14.949399933125225) ..cycle",
        ),
        (
            "(0,0){up}..(10,5)..{(1,-2)}(20,-3)..(30,0){left}",
            "(0,0)..controls (0,4.24493) and (5.10558,6.31114) ..(10,5)..controls (14.31474,3.84415) and (18.00371,0.99258) ..(20,-3)..controls (24.93953,-12.87906) and (42.13702,0) ..(30,0)",
            "(0,0)..controls (3.3722164103677443e-16,4.2449270108186692) and (5.1055859503540661,6.3111372452377736) ..(10,5)..controls (14.314744488909081,3.8441471960259754) and (18.003710762734443,0.99257847453111392) ..(20,-3)..controls (24.939528107043195,-12.87905621408639) and (42.137021626594795,-3.0975644284892049e-15) ..(30,0)",
        ),
        (
            "(0,0){curl 0}..(10,5)..(20,-3){curl 3}",
            "(0,0)..controls (3.09088,2.16475) and (6.27199,4.36389) ..(10,5)..controls (16.06895,6.03552) and (21.4167,1.8323) ..(20,-3)",
            "(0,0)..controls (3.0908781181901239,2.1647444319846176) and (6.2719866901552335,4.3638968915884204) ..(10,5)..controls (16.068945300729553,6.0355314344987328) and (21.41670731044632,1.8323134887711801) ..(20,-3)",
        ),
        (
            "(0,0)..(10,5)..{curl 2}(20,-3)..(30,0)..(40,10)",
            "(0,0)..controls (2.39465,3.1066) and (6.07794,4.94823) ..(10,5)..controls (15.12108,5.0676) and (19.82492,1.84369) ..(20,-3)..controls (23.54836,-3.05258) and (26.95131,-1.81291) ..(30,0)..controls (34.11522,2.44711) and (37.55289,5.88478) ..(40,10)",
            "(0,0)..controls (2.3946556496370204,3.1065887571376667) and (6.0779356045076538,4.9482287345729841) ..(10,5)..controls (15.121085684257036,5.0675983511486642) and (19.824920546044915,1.8436891670309619) ..(20,-3)..controls (23.548360326865421,-3.0525811956909807) and (26.951307149894923,-1.8129040942106336) ..(30,0)..controls (34.115211454309218,2.4471089942046951) and (37.552891005795303,5.8847885456907827) ..(40,10)",
        ),
        (
            "(0,0)..tension 2..(10,5)..tension 1.5 and 0.75..(20,-3)..tension atleast 1..(30,0)..cycle",
            "(0,0)..controls (1.37955,1.32631) and (8.09932,4.77818) ..(10,5)..controls (13.18561,5.37178) and (15.0163,0.17613) ..(20,-3)..controls (24.76387,-6.03606) and (30.32819,-4.00713) ..(30,0)..controls (28.83266,14.25333) and (-35.59213,-34.21843) ..cycle",
            "(0,0)..controls (1.3795551031824107,1.3263092785340891) and (8.0993202770005137,4.778180510111329) ..(10,5)..controls (13.185615348039278,5.3717783500991159) and (15.016302369783055,0.17614084368257243) ..(20,-3)..controls (24.763878532570395,-6.0360487943528716) and (30.328180778682118,-4.0071198306095051) ..(30,0)..controls (28.832660541128288,14.253330476824512) and (-35.592172636386607,-34.218443831587116) ..cycle",
        ),
        (
            "(0,0){(1,2)}..tension atleast 1..{(1,-2)}(10,0)",
            "(0,0)..controls (2.06012,4.12022) and (7.93988,4.12022) ..(10,0)",
            "(0,0)..controls (2.0601132958329833,4.1202265916659657) and (7.9398867041670167,4.1202265916659657) ..(10,0)",
        ),
        (
            "(0,0){(1,2)}..tension 1.25 and atleast 0.75..{(1,-2)}(10,0)",
            "(0,0)..controls (1.64809,3.29619) and (7.25317,5.49364) ..(10,0)",
            "(0,0)..controls (1.6480906366663868,3.2961812733327727) and (7.2531822722226895,5.4936354555546201) ..(10,0)",
        ),
        (
            "(0,0){(1,2)}..{(1,-2)}(10,0)",
            "(0,0)..controls (2.06012,4.12022) and (7.93988,4.12022) ..(10,0)",
            "(0,0)..controls (2.0601132958329833,4.1202265916659657) and (7.9398867041670167,4.1202265916659657) ..(10,0)",
        ),
        (
            "(0,0)--(10,7)",
            "(0,0)..controls (3.33333,2.33333) and (6.66667,4.66667) ..(10,7)",
            "(0,0)..controls (3.3333333333333335,2.3333333333333335) and (6.6666666666666661,4.6666666666666661) ..(10,7)",
        ),
        (
            "(5,3)--(-7,-2)",
            "(5,3)..controls (1,1.33333) and (-3,-0.33333) ..(-7,-2)",
            "(5,3)..controls (1,1.3333333333333333) and (-3,-0.33333333333333326) ..(-7,-2)",
        ),
        (
            "(0,0){curl 1}..tension 2..{curl 1}(10,7)",
            "(0,0)..controls (1.66667,1.16667) and (8.33333,5.83333) ..(10,7)",
            "(0,0)..controls (1.6666666666666665,1.1666666666666665) and (8.3333333333333339,5.8333333333333339) ..(10,7)",
        ),
        (
            "(5,3){curl 1}..tension 0.75 and 2.5..{curl 1}(-7,-2)",
            "(5,3)..controls (-0.33333,0.77777) and (-5.4,-1.33333) ..(-7,-2)",
            "(5,3)..controls (-0.33333333333333304,0.77777777777777768) and (-5.4000000000000004,-1.3333333333333335) ..(-7,-2)",
        ),
        (
            "(0,0)..controls (2,3) and (5,4)..(6,0)..(10,2)..cycle",
            "(0,0)..controls (2,3) and (5,4) ..(6,0)..controls (6.99078,-3.96315) and (12.63411,-0.8247) ..(10,2)..controls (8.21077,3.91869) and (-7.86726,-11.80093) ..cycle",
            "(0,0)..controls (2,3) and (5,4) ..(6,0)..controls (6.9907841615371877,-3.9631366461487536) and (12.634129676249525,-0.82470601423307466) ..(10,2)..controls (8.2107666124466636,3.918682423366679) and (-7.8672778247701158,-11.800916737155177) ..cycle",
        ),
        (
            "(0,0)..(5,5)..(5,5)..(10,0)",
            "(0,0)..controls (1.66667,1.66667) and (3.33333,3.33333) ..(5,5)..controls (5,5) and (5,5) ..(5,5)..controls (6.66667,3.33333) and (8.33333,1.66667) ..(10,0)",
            "(0,0)..controls (1.6666666666666667,1.6666666666666667) and (3.333333333333333,3.333333333333333) ..(5,5)..controls (5,5) and (5,5) ..(5,5)..controls (6.666666666666667,3.333333333333333) and (8.3333333333333339,1.6666666666666667) ..(10,0)",
        ),
        (
            "(0,0)..{up}(10,0)..(5,8)..cycle",
            "(0,0)..controls (2.43388,-6.11855) and (10,-4.59546) ..(10,0)..controls (10,3.8035) and (8.45529,7.67198) ..(5,8)..controls (1.10298,8.36996) and (-1.61049,4.04863) ..cycle",
            "(0,0)..controls (2.4338828188894466,-6.1185386942696791) and (10,-4.595462181335062) ..(10,0)..controls (10,3.8035026675177335) and (8.4552982751032424,7.6719774136294445) ..(5,8)..controls (1.1029816425317476,8.3699564954959129) and (-1.6104954953984174,4.0486250730996352) ..cycle",
        ),
        (
            "(0,0){curl 2}..tension 1.5 and 0.75..(10,5)..tension 1.25 and 2..{curl 0.5}(20,0)",
            "(0,0)..controls (0.49968,2.82867) and (4.05812,6.72276) ..(10,5)..controls (12.8806,4.16481) and (18.4189,1.00317) ..(20,0)",
            "(0,0)..controls (0.49967303877446551,2.8286681116749577) and (4.0581179790672985,6.7227596886902035) ..(10,5)..controls (12.880596601274151,4.1648141638338796) and (18.418906458856753,1.0031681794325573) ..(20,0)",
        ),
        (
            "(0,0){curl 1}..{(1,1)}(10,0)",
            "(0,0)..controls (2.76143,-2.76141) and (7.23857,-2.76141) ..(10,0)",
            "(0,0)..controls (2.761423749153967,-2.7614237491539666) and (7.238576250846033,-2.7614237491539666) ..(10,0)",
        ),
        (
            "(0,0){(-1,1)}..{curl 3}(10,0)",
            "(0,0)..controls (-24.65819,24.65813) and (49.5075,-6.25739) ..(10,0)",
            "(0,0)..controls (-24.658155577764983,24.658155577764987) and (49.507533623805514,-6.2573786016092292) ..(10,0)",
        ),
        (
            "(0,0){curl 0}..tension 3..(10,5)..tension 0.75..{curl 4}(20,0)",
            "(0,0)..controls (1.1109,0.55598) and (8.88715,4.44794) ..(10,5)..controls (15.97714,7.96512) and (19.68568,6.16078) ..(20,0)",
            "(0,0)..controls (1.1108938101762083,0.55599263018885503) and (8.8871463470544096,4.4479389697620055) ..(10,5)..controls (15.977134113708944,7.9651183764826552) and (19.685680809669144,6.1607803095372722) ..(20,0)",
        ),
        (
            "(1,1)..(4,2)..(6,6)..(3,9)..(-2,7)..(-5,3)..(-4,-1)..(0,-3)..(5,-4)..(9,-1)..(12,3)..(10,8)..cycle",
            "(1,1)..controls (2.07169,0.68692) and (3.13762,1.26584) ..(4,2)..controls (5.21463,3.03403) and (6.17697,4.43257) ..(6,6)..controls (5.82378,7.5608) and (4.56483,8.76157) ..(3,9)..controls (1.14476,9.28268) and (-0.54207,8.19879) ..(-2,7)..controls (-3.32266,5.91243) and (-4.588,4.66286) ..(-5,3)..controls (-5.35242,1.5776) and (-5.00462,0.06306) ..(-4,-1)..controls (-2.95642,-2.10428) and (-1.42389,-2.48747) ..(0,-3)..controls (1.63705,-3.58926) and (3.2985,-4.39575) ..(5,-4)..controls (6.66626,-3.61244) and (7.79308,-2.20206) ..(9,-1)..controls (10.20816,0.2033) and (11.62553,1.3291) ..(12,3)..controls (12.41844,4.86707) and (11.42622,6.68568) ..(10,8)..controls (1.26717,16.04758) and (-5.5406,2.91075) ..cycle",
            "(1,1)..controls (2.0716884387714849,0.68692329794856988) and (3.1376154459230401,1.2658489286504369) ..(4,2)..controls (5.214633793149237,3.0340221149859756) and (6.1769657565903415,4.4325777445363705) ..(6,6)..controls (5.8237815839647142,7.5608029058166952) and (4.5648295901058198,8.7615721708968817) ..(3,9)..controls (1.144768667251854,9.2826753673039324) and (-0.54206181309695145,8.1988013158216528) ..(-2,7)..controls (-3.3226674388717563,5.91242613688439) and (-4.5880055904881507,4.6628508002339002) ..(-5,3)..controls (-5.3524153521552433,1.5776162568798071) and (-5.0046255345667383,0.063070510871223284) ..(-4,-1)..controls (-2.9564268569712224,-2.1042839307976919) and (-1.4238892663791032,-2.4874660516606206) ..(0,-3)..controls (1.6370568015576961,-3.5892643522005523) and (3.2984962689360033,-4.3957556694817699) ..(5,-4)..controls (6.6662596731326849,-3.6124418063669244) and (7.7930845039192302,-2.2020611484295944) ..(9,-1)..controls (10.208155630779462,0.2032962951693269) and (11.625531000781283,1.3290910175912989) ..(12,3)..controls (12.41843090919809,4.8670703480267683) and (11.426232697405021,6.6856827967283801) ..(10,8)..controls (1.2671614179350517,16.047578773565768) and (-5.5406042703676706,2.9107333253847312) ..cycle",
        ),
        (
            "(0,0)..tension atleast 1..(10,10)..tension atleast 1.5..(20,0)..tension atleast 1..(30,10)",
            "(0,0)..controls (-4.31883,6.55307) and (3.44693,14.31883) ..(10,10)..controls (12.6512,8.25272) and (17.3488,1.74728) ..(20,0)..controls (26.55307,-4.31883) and (34.31883,3.44693) ..(30,10)",
            "(0,0)..controls (-4.3188344842401474,6.5530670442292474) and (3.4469329557707526,14.318834484240147) ..(10,10)..controls (12.651198340313542,8.2527133112746753) and (17.348801659686458,1.7472866887253249) ..(20,0)..controls (26.553067044229245,-4.3188344842401483) and (34.318834484240149,3.4469329557707553) ..(30,10)",
        ),
        (
            "(0,0)..(100,0)..(100,100)..(0,100)..cycle",
            "(0,0)..controls (27.61424,-27.61424) and (72.38576,-27.61424) ..(100,0)..controls (127.61424,27.61424) and (127.61424,72.38576) ..(100,100)..controls (72.38576,127.61424) and (27.61424,127.61424) ..(0,100)..controls (-27.61424,72.38576) and (-27.61424,27.61424) ..cycle",
            "(0,0)..controls (27.614237491539669,-27.614237491539665) and (72.385762508460331,-27.614237491539665) ..(100,0)..controls (127.61423749153967,27.614237491539669) and (127.61423749153967,72.385762508460331) ..(100,100)..controls (72.385762508460331,127.61423749153967) and (27.614237491539669,127.61423749153967) ..(0,100)..controls (-27.614237491539665,72.385762508460331) and (-27.614237491539676,27.614237491539665) ..cycle",
        ),
        (
            "(0,0)..controls (1,1)..(3,0)..(5,5)--(8,1)..cycle",
            "(0,0)..controls (1,1) and (1,1) ..(3,0)..controls (6.5019,-1.75095) and (8.74342,3.85283) ..(5,5)..controls (6,3.66667) and (7,2.33333) ..(8,1)..controls (29.9284,-12.04604) and (-18.04239,-18.04239) ..cycle",
            "(0,0)..controls (1,1) and (1,1) ..(3,0)..controls (6.5019096554164495,-1.7509548277082247) and (8.7434206661348259,3.8528226990877146) ..(5,5)..controls (6,3.666666666666667) and (7,2.333333333333333) ..(8,1)..controls (29.928416133718638,-12.046019725123742) and (-18.042367704958377,-18.04236770495837) ..cycle",
        ),
        (
            "(0,0)..(0.5,0.25)..(1.5,-0.125)..(2,0)..cycle",
            "(0,0)..controls (0.0138,0.20778) and (0.2623,0.29036) ..(0.5,0.25)..controls (0.85306,0.19005) and (1.1602,-0.01456) ..(1.5,-0.125)..controls (1.70323,-0.19106) and (1.9363,-0.17882) ..(2,0)..controls (2.70119,1.96791) and (-0.08481,-1.27753) ..cycle",
            "(0,0)..controls (0.013793712589413948,0.20777224764303784) and (0.2623014802239475,0.2903590275734354) ..(0.5,0.25)..controls (0.85306519113637225,0.1900527702161624) and (1.1601998755719782,-0.0145553563139217) ..(1.5,-0.125)..controls (1.7032298989400643,-0.19105546072878987) and (1.9362840345098165,-0.17882586173043399) ..(2,0)..controls (2.7011674903073755,1.9679036440387903) and (-0.084813538684030798,-1.2775312990401779) ..cycle",
        ),
        (
            "(-300,200)..(250,-400)..(700,350)..(-100,50)",
            "(-300,200)..controls (-327.26242,-122.30779) and (-73.4577,-399.18565) ..(250,-400)..controls (674.00652,-401.06746) and (926.81386,43.7137) ..(700,350)..controls (434.14435,709.0078) and (-135.75772,495.29451) ..(-100,50)",
            "(-300,200)..controls (-327.26242874524451,-122.30778630801314) and (-73.45770357153242,-399.18566831569905) ..(250,-400)..controls (674.00652249286998,-401.06747170280283) and (926.81386714799896,43.713702405826837) ..(700,350)..controls (434.14435019736123,709.00777891772623) and (-135.75770751925646,495.2945072739945) ..(-100,50)",
        ),
        (
            "(0,0)..(4000,1)..(-4000,2)..(4000,-4000)..cycle",
            "(0,0)..controls (1034.11679,1325.805) and (2795.14076,-678.58727) ..(4000,1)..controls (10068.79124,3424.03325) and (-2363.4093,8767.55753) ..(-4000,2)..controls (-5735.6033,-9293.8673) and (6102.56604,-9165.74564) ..(4000,-4000)..controls (3347.94249,-2397.97498) and (-2044.66261,-2621.39056) ..cycle",
            "(0,0)..controls (1034.1167712041347,1325.8050219823208) and (2795.1407489393614,-678.58723399908388) ..(4000,1)..controls (10068.791540015738,3424.0332321105029) and (-2363.4093497535437,8767.5574947540299) ..(-4000,2)..controls (-5735.6031685026192,-9293.8672098584775) and (6102.5659416182589,-9165.7455045261995) ..(4000,-4000)..controls (3347.9424741150242,-2397.974985535865) and (-2044.662592888106,-2621.3905522042119) ..cycle",
        ),
        (
            "(0,0){curl 0}..tension atleast 0.75..(0.001,0)..(0.002,0.001)..{curl 1000}(4000,4000)",
            "(0,0)..controls (0.00043,-0.00021) and (0.00061,-0.00027) ..(0.001,0)..controls (0.0014,0.00026) and (0.0017,0.00064) ..(0.002,0.001)..controls (1194.203,1474.03067) and (2407.37517,2963.99692) ..(4000,4000)",
            "(0,0)..controls (0.00042753412241665643,-0.0002207614013864282) and (0.00060636889336098299,-0.00026688429661234189) ..(0.001,0)..controls (0.0013926328418790701,0.00026620746700259336) and (0.0016982190783138916,0.00063480423199943213) ..(0.002,0.001)..controls (1207.1119196933598,1460.7674120067954) and (2429.7968261592241,2934.7411647525769) ..(4000,4000)",
        ),
        (
            "(0,0)..(10,0)..cycle",
            "(0,0)..controls (0,-6.66667) and (10,-6.66667) ..(10,0)..controls (10,6.66667) and (0,6.66667) ..cycle",
            "(0,0)..controls (0,-6.6666666666666661) and (10,-6.6666666666666661) ..(10,0)..controls (10,6.6666666666666661) and (0,6.6666666666666661) ..cycle",
        ),
    ];

    /// A case where the double `pyth_add` of `mpost` (and of LuaTeX's
    /// mplib), built with a fused multiply-add (`sqrt(fma(a,a,b*b))`),
    /// decides the side of a half turn; observed with mpost 2.11.
    const FMA_CASE: (&str, &str, &str) = (
        "(3,17.9)..(-48.3,50.0)..{curl 2}cycle",
        "(3,17.9)..controls (36.5854,41.82484) and (-17.73172,98.85211) ..(-48.3,50)..controls (-78.86829,1.14789) and (-3.83104,-22.76588) ..cycle",
        "(3,17.899999999999999)..controls (-3.8310333362886659,-22.765884011702532) and (-78.868279899822099,1.1478891320600155) ..(-48.299999999999997,50)..controls (-17.731720100177899,98.852110867939984) and (36.585392342221546,41.824852353019381) ..cycle",
    );

    #[test]
    fn scaled_matches_mpost() {
        for (src, scaled, _) in CASES {
            check(Mode::Scaled, src, scaled);
        }
        check(Mode::Scaled, FMA_CASE.0, FMA_CASE.1);
    }

    #[test]
    fn double_fused_pyth_add() {
        check(Mode::Double, FMA_CASE.0, FMA_CASE.2);
    }

    #[test]
    fn double_matches_mpost() {
        for (src, _, double) in CASES {
            check(Mode::Double, src, double);
        }
    }

    /// More cases, from a file of `mpost` results (`expr\tscaled\tdouble`
    /// lines) named by `RETEX_MP_CHOICES_CASES`.
    #[test]
    fn cases_from_file() {
        let Ok(f) = std::env::var("RETEX_MP_CHOICES_CASES") else {
            return;
        };
        let text = std::fs::read_to_string(f).unwrap();
        let mut bad = 0;
        let mut n = 0;
        for line in text.lines() {
            let v: Vec<&str> = line.split('\t').collect();
            for (mode, exp) in [(Mode::Scaled, v[1]), (Mode::Double, v[2])] {
                n += 1;
                let got = choose(mode, v[0]);
                if got != exp {
                    bad += 1;
                    eprintln!("{mode:?}: {}\n  got {got}\n  exp {exp}", v[0]);
                }
            }
        }
        assert_eq!(bad, 0, "{bad} of {n} differ");
    }
}
