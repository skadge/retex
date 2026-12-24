//! Direction and intersection times (`mp.w`).

use crate::Mp;
use crate::codes::*;
use crate::knot::KnotId;
use crate::number::{Math, Number};

/// `bistack_size`: the size of the stack for bisection algorithms.
pub const BISTACK_SIZE: i32 = 1500;
/// `int_packets`: words to represent `U_k`, `V_k`, `X_k` and `Y_k`.
const INT_PACKETS: i32 = 20;
/// `int_increment`: stack words per level.
const INT_INCREMENT: i32 = INT_PACKETS + INT_PACKETS + 5;
/// `max_patience`: backtracks before giving up.
const MAX_PATIENCE: i32 = 5000;

/// The globals of this part of `mp.w`.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// `tol_step`: either 0 or 3, usually.
    pub tol_step: u32,
    /// `bisect_stack`: the stack of the bisection algorithms.
    pub bisect_stack: Vec<Number>,
    /// `bisect_ptr`.
    pub bisect_ptr: i32,
    /// `cur_t`: control and result of `cubic_intersection`.
    pub cur_t: Number,
    /// `cur_tt`.
    pub cur_tt: Number,
    /// `time_to_go`: this many backtracks before giving up.
    pub time_to_go: i32,
    /// `max_t`: the maximum of `2^(l+1)` so far achieved.
    pub max_t: Number,
    /// `delx`: the components of `2^l(w_0-z_0)`.
    pub delx: Number,
    /// `dely`.
    pub dely: Number,
    /// `tol`: bound on the uncertainty in the overlap test.
    pub tol: i32,
    /// `uv`: pointer to the current packets of interest.
    pub uv: i32,
    /// `xy`.
    pub xy: i32,
    /// `three_l`: `tol_step` times the bisection level.
    pub three_l: i32,
    /// `appr_t`: best approximations known to the answers.
    pub appr_t: Number,
    /// `appr_tt`.
    pub appr_tt: Number,
}

impl State {
    /// The globals, initialized in the number system of `math`.
    pub(crate) fn new(math: &Math) -> State {
        let z = math.zero();
        State {
            tol_step: 0,
            bisect_stack: vec![z; BISTACK_SIZE as usize + 1],
            bisect_ptr: 0,
            cur_t: z,
            cur_tt: z,
            time_to_go: 0,
            max_t: z,
            delx: z,
            dely: z,
            tol: 0,
            uv: 0,
            xy: 0,
            three_l: 0,
            appr_t: z,
            appr_tt: z,
        }
    }
}

/// `u_packet`.
fn u_packet(a: i32) -> i32 {
    a - 5
}

/// `v_packet`.
fn v_packet(a: i32) -> i32 {
    a - 10
}

/// `x_packet`.
fn x_packet(a: i32) -> i32 {
    a - 15
}

/// `y_packet`.
fn y_packet(a: i32) -> i32 {
    a - 20
}

/// `odd`, on an integer.
fn odd(a: i32) -> bool {
    a.wrapping_abs() % 2 == 1
}

impl Mp {
    /// `mp_find_direction_time`: the first time path `h` travels in
    /// direction `(x_orig,y_orig)`, or -1.
    pub(crate) fn find_direction_time(
        &mut self,
        x_orig: Number,
        y_orig: Number,
        h: KnotId,
    ) -> Number {
        let fraction_one = self.math.c.fraction_one_t;
        let zero = self.math.zero();
        let mut max;
        let mut n = zero;
        let mut tt;
        let (mut x1, mut x2, mut x3, mut y1, mut y2, mut y3);
        let mut phi = zero;
        let mut t;
        let mut ab_vs_cd;
        let mut x = x_orig;
        let mut y = y_orig;
        let abs_x = x_orig.abs();
        let abs_y = y_orig.abs();
        // Normalize the given direction for better accuracy; but return
        // with zero result if it's zero.
        if abs_x.less(abs_y) {
            x = self.math.make_fraction(x, abs_y);
            y = if y.positive() {
                fraction_one
            } else {
                -fraction_one
            };
        } else if x.is_zero() {
            return zero;
        } else {
            y = self.math.make_fraction(y, abs_x);
            x = if x.positive() {
                fraction_one
            } else {
                -fraction_one
            };
        }
        let mut p = h;
        'found: {
            'outer: loop {
                if self.k(p).right_type == ENDPOINT {
                    break;
                }
                let q = self.next_knot(p);
                // Rotate the cubic between p and q; then goto found if the
                // rotated cubic travels due east at some time tt; but break
                // if an entire cyclic path has been traversed.
                'done: {
                    tt = zero;
                    {
                        let (pk, qk) = (self.k(p), self.k(q));
                        x1 = pk.right_x - pk.x_coord;
                        x2 = qk.left_x - pk.right_x;
                        x3 = qk.x_coord - qk.left_x;
                        y1 = pk.right_y - pk.y_coord;
                        y2 = qk.left_y - pk.right_y;
                        y3 = qk.y_coord - qk.left_y;
                    }
                    max = x1.abs();
                    for v in [x2, x3, y1, y2, y3] {
                        let absval = v.abs();
                        if absval.greater(max) {
                            max = absval;
                        }
                    }
                    if max.is_zero() {
                        break 'found;
                    }
                    while max.less(self.math.c.fraction_half_t) {
                        max = max.double();
                        x1 = x1.double();
                        x2 = x2.double();
                        x3 = x3.double();
                        y1 = y1.double();
                        y2 = y2.double();
                        y3 = y3.double();
                    }
                    t = x1;
                    let r1 = self.math.take_fraction(x1, x);
                    let r2 = self.math.take_fraction(y1, y);
                    x1 = r1 + r2;
                    let r1 = self.math.take_fraction(y1, x);
                    let r2 = self.math.take_fraction(t, y);
                    y1 = r1 - r2;
                    t = x2;
                    let r1 = self.math.take_fraction(x2, x);
                    let r2 = self.math.take_fraction(y2, y);
                    x2 = r1 + r2;
                    let r1 = self.math.take_fraction(y2, x);
                    let r2 = self.math.take_fraction(t, y);
                    y2 = r1 - r2;
                    t = x3;
                    let r1 = self.math.take_fraction(x3, x);
                    let r2 = self.math.take_fraction(y3, y);
                    x3 = r1 + r2;
                    let r1 = self.math.take_fraction(y3, x);
                    let r2 = self.math.take_fraction(t, y);
                    y3 = r1 - r2;

                    if y1.is_zero() && (x1.is_zero() || x1.positive()) {
                        break 'found;
                    }
                    if n.positive() {
                        // Exit to found if an eastward direction occurs at
                        // knot p.
                        let r = self.math.n_arg(x1, y1);
                        let theta = self.checked(r);
                        let tmp = theta - self.math.c.one_eighty_deg_t;
                        if theta.nonnegative() && phi.nonpositive() && phi.greaterequal(tmp) {
                            break 'found;
                        }
                        let tmp = theta + self.math.c.one_eighty_deg_t;
                        if theta.nonpositive() && phi.nonnegative() && phi.lessequal(tmp) {
                            break 'found;
                        }
                        if p == h {
                            break 'outer;
                        }
                    }
                    if x3.nonzero() || y3.nonzero() {
                        let r = self.math.n_arg(x3, y3);
                        phi = self.checked(r);
                    }
                    // Exit to found if the curve whose derivatives are
                    // specified by x1,x2,x3,y1,y2,y3 travels eastward at
                    // some time tt.
                    if x1.negative() && x2.negative() && x3.negative() {
                        break 'done;
                    }
                    ab_vs_cd = self.math.ab_vs_cd(y1, y3, y2, y2);
                    if ab_vs_cd.is_zero() {
                        // Handle the test for eastward directions when
                        // y1*y3=y2^2; either goto found or goto done.
                        ab_vs_cd = self.math.ab_vs_cd(y1, y2, zero, zero);
                        if ab_vs_cd.negative() {
                            t = self.math.make_fraction(y1, y1 - y2);
                            x1 = self.math.of_the_way(t, x1, x2);
                            x2 = self.math.of_the_way(t, x2, x3);
                            let tmp = self.math.of_the_way(t, x1, x2);
                            if tmp.is_zero() || tmp.positive() {
                                tt = t.fraction_to_round_scaled();
                                break 'found;
                            }
                        } else if y3.is_zero() {
                            if y1.is_zero() {
                                // Exit to found if the derivative
                                // B(x1,x2,x3;t) becomes >=0.
                                t = self.math.crossing_point(-x1, -x2, -x3);
                                if t.lessequal(fraction_one) {
                                    tt = t.fraction_to_round_scaled();
                                    break 'found;
                                }
                                ab_vs_cd = self.math.ab_vs_cd(x1, x3, x2, x2);
                                if ab_vs_cd.nonpositive() {
                                    t = self.math.make_fraction(x1, x1 - x2);
                                    tt = t.fraction_to_round_scaled();
                                    break 'found;
                                }
                            } else if x3.is_zero() || x3.positive() {
                                tt = self.math.c.unity_t;
                                break 'found;
                            }
                        }
                        break 'done;
                    }
                    if y1.is_zero() || y1.negative() {
                        if y1.negative() {
                            y1 = -y1;
                            y2 = -y2;
                            y3 = -y3;
                        } else if y2.positive() {
                            y2 = -y2;
                            y3 = -y3;
                        }
                    }
                    // Check the places where B(y1,y2,y3;t)=0 to see if
                    // B(x1,x2,x3;t)>=0.
                    t = self.math.crossing_point(y1, y2, y3);
                    if t.greater(fraction_one) {
                        break 'done;
                    }
                    y2 = self.math.of_the_way(t, y2, y3);
                    x1 = self.math.of_the_way(t, x1, x2);
                    x2 = self.math.of_the_way(t, x2, x3);
                    x1 = self.math.of_the_way(t, x1, x2);
                    if x1.is_zero() || x1.positive() {
                        tt = t.fraction_to_round_scaled();
                        break 'found;
                    }
                    if y2.positive() {
                        y2 = zero;
                    }
                    tt = t;
                    t = self.math.crossing_point(zero, -y2, -y3);
                    if t.greater(fraction_one) {
                        break 'done;
                    }
                    x1 = self.math.of_the_way(t, x1, x2);
                    x2 = self.math.of_the_way(t, x2, x3);
                    let tmp = self.math.of_the_way(t, x1, x2);
                    if tmp.nonnegative() {
                        t = self.math.of_the_way(t, tt, fraction_one);
                        tt = t.fraction_to_round_scaled();
                        break 'found;
                    }
                }
                p = q;
                n = n + self.math.c.unity_t;
            }
            return -self.math.c.unity_t;
        }
        n + tt
    }

    /// `set_min_max`: the minimum and maximum of the packet at `a`.
    fn set_min_max(&mut self, a: i32) {
        let zero = self.math.zero();
        let s = &mut self.isect.bisect_stack;
        let a = a as usize;
        let (s1, s2, s3) = (s[a], s[a + 1], s[a + 2]);
        let (mut min, mut max);
        if s1.negative() {
            if s3.nonnegative() {
                min = if s2.negative() { s1 + s2 } else { s1 };
                max = s1 + s2 + s3;
                if max.negative() {
                    max = zero;
                }
            } else {
                min = s1 + s2 + s3;
                if min.greater(s1) {
                    min = s1;
                }
                max = s1 + s2;
                if max.negative() {
                    max = zero;
                }
            }
        } else if s3.nonpositive() {
            max = if s2.positive() { s1 + s2 } else { s1 };
            min = s1 + s2 + s3;
            if min.positive() {
                min = zero;
            }
        } else {
            max = s1 + s2 + s3;
            if max.less(s1) {
                max = s1;
            }
            min = s1 + s2;
            if min.positive() {
                min = zero;
            }
        }
        s[a + 3] = min;
        s[a + 4] = max;
    }

    /// The stack word at `a`.
    fn bs(&self, a: i32) -> Number {
        self.isect.bisect_stack[a as usize]
    }

    /// Sets the stack word at `a`.
    fn set_bs(&mut self, a: i32, v: Number) {
        self.isect.bisect_stack[a as usize] = v;
    }

    /// `d` plus the first three words of the packet at `a`, one by one.
    fn add_packet(&self, d: Number, a: i32) -> Number {
        d + self.bs(a) + self.bs(a + 1) + self.bs(a + 2)
    }

    /// `d` minus the first three words of the packet at `a`, one by one.
    fn sub_packet(&self, d: Number, a: i32) -> Number {
        d - self.bs(a) - self.bs(a + 1) - self.bs(a + 2)
    }

    /// The differences of the x (or y) coordinates of the cubic from `p` to
    /// `q`, in the packet at `a`.
    fn init_packet(&mut self, a: i32, p: KnotId, q: KnotId, y: bool) {
        let (pk, qk) = (self.k(p), self.k(q));
        let (w0, w1, w2, w3) = if y {
            (pk.y_coord, pk.right_y, qk.left_y, qk.y_coord)
        } else {
            (pk.x_coord, pk.right_x, qk.left_x, qk.x_coord)
        };
        self.set_bs(a, w1 - w0);
        self.set_bs(a + 1, w2 - w1);
        self.set_bs(a + 2, w3 - w2);
        self.set_min_max(a);
    }

    /// Bisects the packet at `src` into those at `l` and `r`.
    fn bisect_packet(&mut self, src: i32, l: i32, r: i32) {
        self.set_bs(l, self.bs(src));
        self.set_bs(r + 2, self.bs(src + 2));
        self.set_bs(l + 1, (self.bs(l) + self.bs(src + 1)).half());
        self.set_bs(r + 1, (self.bs(r + 2) + self.bs(src + 1)).half());
        self.set_bs(l + 2, (self.bs(l + 1) + self.bs(r + 1)).half());
        self.set_bs(r, self.bs(l + 2));
        self.set_min_max(l);
        self.set_min_max(r);
    }

    /// `mp_cubic_intersection`: an intersection of the cubics from `p` and
    /// from `pp`, in `cur_t` and `cur_tt` (zero if there is none).
    pub(crate) fn cubic_intersection(&mut self, p: KnotId, pp: KnotId) {
        if self.isect.bisect_stack.is_empty() {
            self.isect.bisect_stack = vec![self.math.zero(); BISTACK_SIZE as usize + 1];
        }
        self.isect.time_to_go = MAX_PATIENCE;
        self.isect.max_t = self.math.from_scaled(2);
        // Two more bits of precision.
        let x_two_t = self.math.c.two_t.double().double();
        let x_two_t_low_precision = self.math.from_double(-0.5) + x_two_t;
        // Initialize for intersections at level zero.
        let q = self.next_knot(p);
        let qq = self.next_knot(pp);
        self.isect.bisect_ptr = INT_PACKETS;
        let r = self.isect.bisect_ptr;
        self.init_packet(u_packet(r), p, q, false);
        self.init_packet(v_packet(r), p, q, true);
        self.init_packet(x_packet(r), pp, qq, false);
        self.init_packet(y_packet(r), pp, qq, true);
        self.isect.delx = self.k(p).x_coord - self.k(pp).x_coord;
        self.isect.dely = self.k(p).y_coord - self.k(pp).y_coord;
        self.isect.tol = 0;
        self.isect.uv = r;
        self.isect.xy = r;
        self.isect.three_l = 0;
        self.isect.cur_t = self.math.from_scaled(1);
        self.isect.cur_tt = self.math.from_scaled(1);
        loop {
            let (uv, xy) = (self.isect.uv, self.isect.xy);
            // Low precisions can lead to locations beyond the stack, or to
            // wrong comparisons: then there is no intersection.
            let not_found = x_packet(xy) + 4 > BISTACK_SIZE
                || u_packet(uv) + 4 > BISTACK_SIZE
                || y_packet(xy) + 4 > BISTACK_SIZE
                || v_packet(uv) + 4 > BISTACK_SIZE
                || self.isect.max_t.greater(x_two_t);
            if not_found {
                self.isect.cur_t = self.math.from_scaled(1);
                self.isect.cur_tt = self.math.from_scaled(1);
            } else {
                // In 64 bits: the differences of two scaled values overflow
                // 32 bits (mp.w computes them as numbers).
                let delx = i64::from(self.isect.delx.to_scaled());
                let dely = i64::from(self.isect.dely.to_scaled());
                let tol = i64::from(self.isect.tol);
                let sc = |a: i32| i64::from(self.bs(a).to_scaled());
                if delx - tol <= sc(x_packet(xy) + 4) - sc(u_packet(uv) + 3)
                    && delx + tol >= sc(x_packet(xy) + 3) - sc(u_packet(uv) + 4)
                    && dely - tol <= sc(y_packet(xy) + 4) - sc(v_packet(uv) + 3)
                    && dely + tol >= sc(y_packet(xy) + 3) - sc(v_packet(uv) + 4)
                {
                    if self.isect.cur_t.to_scaled() >= self.isect.max_t.to_scaled() {
                        let max_t = self.isect.max_t;
                        if max_t.equal(x_two_t) || max_t.greater(x_two_t_low_precision) {
                            // We've done 17+2 bisections.
                            let cur_t = self.isect.cur_t.divide_int(1 << 2);
                            let cur_tt = self.isect.cur_tt.divide_int(1 << 2);
                            self.isect.cur_t = self.math.from_scaled((cur_t.to_scaled() + 1) / 2);
                            self.isect.cur_tt = self.math.from_scaled((cur_tt.to_scaled() + 1) / 2);
                            return;
                        }
                        self.isect.max_t = max_t.double();
                        self.isect.appr_t = self.isect.cur_t;
                        self.isect.appr_tt = self.isect.cur_tt;
                    }
                    self.subdivide_for_new_level();
                    continue;
                }
                if self.isect.time_to_go > 0 {
                    self.isect.time_to_go -= 1;
                } else {
                    // Undo the two bits of precision added.
                    let mut appr_t = self.isect.appr_t.divide_int(1 << 2);
                    let mut appr_tt = self.isect.appr_tt.divide_int(1 << 2);
                    while appr_t.less(self.math.c.unity_t) {
                        appr_t = appr_t.double();
                        appr_tt = appr_tt.double();
                    }
                    self.isect.appr_t = appr_t;
                    self.isect.appr_tt = appr_tt;
                    self.isect.cur_t = appr_t;
                    self.isect.cur_tt = appr_tt;
                    return;
                }
            }
            // NOT_FOUND: advance to the next pair (cur_t,cur_tt).
            loop {
                let cur_t = self.isect.cur_t.to_scaled();
                let cur_tt = self.isect.cur_tt.to_scaled();
                if odd(cur_tt) {
                    if odd(cur_t) {
                        // Descend to the previous level and goto not_found.
                        self.isect.cur_t = self.math.from_scaled(cur_t / 2);
                        self.isect.cur_tt = self.math.from_scaled(cur_tt / 2);
                        if self.isect.cur_t.to_scaled() == 0 {
                            return;
                        }
                        self.isect.bisect_ptr -= INT_INCREMENT;
                        self.isect.three_l -= self.isect.tol_step as i32;
                        let b = self.isect.bisect_ptr;
                        self.isect.delx = self.bs(b);
                        self.isect.dely = self.bs(b + 1);
                        self.isect.tol = self.bs(b + 2).to_scaled();
                        self.isect.uv = self.bs(b + 3).to_scaled();
                        self.isect.xy = self.bs(b + 4).to_scaled();
                        continue;
                    }
                    self.isect.cur_t = self.math.from_scaled(cur_t + 1);
                    let uv = self.isect.uv;
                    self.isect.delx = self.add_packet(self.isect.delx, u_packet(uv));
                    self.isect.dely = self.add_packet(self.isect.dely, v_packet(uv));
                    // Switch from l_packets to r_packets.
                    self.isect.uv = uv + INT_PACKETS;
                    self.isect.cur_tt = self.math.from_scaled(cur_tt - 1);
                    let xy = self.isect.xy - INT_PACKETS;
                    self.isect.xy = xy;
                    self.isect.delx = self.add_packet(self.isect.delx, x_packet(xy));
                    self.isect.dely = self.add_packet(self.isect.dely, y_packet(xy));
                } else {
                    self.isect.cur_tt = self.math.from_scaled(cur_tt + 1);
                    self.isect.tol += self.isect.three_l;
                    let xy = self.isect.xy;
                    self.isect.delx = self.sub_packet(self.isect.delx, x_packet(xy));
                    self.isect.dely = self.sub_packet(self.isect.dely, y_packet(xy));
                    // Switch from l_packets to r_packets.
                    self.isect.xy = xy + INT_PACKETS;
                }
                break;
            }
        }
    }

    /// Subdivide for a new level of intersection.
    fn subdivide_for_new_level(&mut self) {
        let b = self.isect.bisect_ptr;
        self.set_bs(b, self.isect.delx);
        self.set_bs(b + 1, self.isect.dely);
        self.set_bs(b + 2, self.math.from_scaled(self.isect.tol));
        self.set_bs(b + 3, self.math.from_scaled(self.isect.uv));
        self.set_bs(b + 4, self.math.from_scaled(self.isect.xy));
        self.isect.bisect_ptr += INT_INCREMENT;
        self.isect.cur_t = self.isect.cur_t.double();
        self.isect.cur_tt = self.isect.cur_tt.double();
        let (uv, xy) = (self.isect.uv, self.isect.xy);
        let l = self.isect.bisect_ptr - INT_PACKETS;
        let r = self.isect.bisect_ptr;
        self.bisect_packet(u_packet(uv), u_packet(l), u_packet(r));
        self.bisect_packet(v_packet(uv), v_packet(l), v_packet(r));
        self.bisect_packet(x_packet(xy), x_packet(l), x_packet(r));
        self.bisect_packet(y_packet(xy), y_packet(l), y_packet(r));
        self.isect.uv = l;
        self.isect.xy = l;
        self.isect.delx = self.isect.delx.double();
        self.isect.dely = self.isect.dely.double();
        let st = self.isect.tol_step as i32;
        self.isect.tol = self.isect.tol - self.isect.three_l + st;
        self.isect.tol += self.isect.tol;
        self.isect.three_l += st;
    }

    /// `mp_path_intersection`: the first intersection of paths `h` and
    /// `hh` in lexicographic order of cubics, in `cur_t` and `cur_tt`
    /// (both -1 if there is none).
    pub(crate) fn path_intersection(&mut self, h: KnotId, hh: KnotId) {
        // Change one-point paths into dead cycles.
        for g in [h, hh] {
            if self.k(g).right_type == ENDPOINT {
                let k = self.km(g);
                k.right_x = k.x_coord;
                k.left_x = k.x_coord;
                k.right_y = k.y_coord;
                k.left_y = k.y_coord;
                k.right_type = EXPLICIT;
            }
        }
        let unity = self.math.c.unity_t;
        self.isect.tol_step = 0;
        loop {
            let mut n = -unity;
            let mut p = h;
            loop {
                if self.k(p).right_type != ENDPOINT {
                    let mut nn = -unity;
                    let mut pp = hh;
                    loop {
                        if self.k(pp).right_type != ENDPOINT {
                            self.cubic_intersection(p, pp);
                            if self.isect.cur_t.positive() {
                                self.isect.cur_t = self.isect.cur_t + n;
                                self.isect.cur_tt = self.isect.cur_tt + nn;
                                return;
                            }
                        }
                        nn = nn + unity;
                        pp = self.next_knot(pp);
                        if pp == hh {
                            break;
                        }
                    }
                }
                n = n + unity;
                p = self.next_knot(p);
                if p == h {
                    break;
                }
            }
            self.isect.tol_step += 3;
            if self.isect.tol_step > 3 {
                break;
            }
        }
        self.isect.cur_t = -unity;
        self.isect.cur_tt = -unity;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::number::Mode;

    /// A path with explicit control points: `z0, c0+, c1-, z1, c1+, ...`;
    /// a cycle ends with the two controls back to `z0`.
    fn path(mp: &mut Mp, pts: &[(f64, f64)], cyclic: bool) -> KnotId {
        let n = if cyclic {
            pts.len() / 3
        } else {
            pts.len() / 3 + 1
        };
        let ks: Vec<KnotId> = (0..n).map(|_| mp.new_knot()).collect();
        for (i, &k) in ks.iter().enumerate() {
            let z = pts[3 * i];
            let num =
                |mp: &Mp, (x, y): (f64, f64)| (mp.math.from_double(x), mp.math.from_double(y));
            let (x, y) = num(mp, z);
            let (rx, ry) = if 3 * i + 1 < pts.len() {
                num(mp, pts[3 * i + 1])
            } else {
                (x, y)
            };
            let (lx, ly) = if i > 0 {
                num(mp, pts[3 * i - 1])
            } else if cyclic {
                num(mp, pts[pts.len() - 1])
            } else {
                (x, y)
            };
            let next = ks[(i + 1) % n];
            let kk = mp.km(k);
            kk.x_coord = x;
            kk.y_coord = y;
            kk.right_x = rx;
            kk.right_y = ry;
            kk.left_x = lx;
            kk.left_y = ly;
            kk.left_type = EXPLICIT;
            kk.right_type = EXPLICIT;
            kk.next = next;
        }
        if !cyclic {
            mp.km(ks[0]).left_type = ENDPOINT;
            mp.km(ks[n - 1]).right_type = ENDPOINT;
        }
        ks[0]
    }

    /// The paths of the tests, by name.
    struct Paths {
        a: KnotId,
        b: KnotId,
        c: KnotId,
        d: KnotId,
        e: KnotId,
        f: KnotId,
        g: KnotId,
        la: KnotId,
        lb: KnotId,
        h: KnotId,
        tri: KnotId,
    }

    fn paths(mp: &mut Mp) -> Paths {
        Paths {
            a: path(mp, &[(0., 0.), (10., 30.), (20., 30.), (30., 0.)], false),
            b: path(
                mp,
                &[(0., 20.), (10., -10.), (20., -10.), (30., 20.)],
                false,
            ),
            c: path(mp, &[(0., 0.), (10., 10.), (20., 10.), (30., 0.)], false),
            d: path(mp, &[(0., 7.5), (10., 7.5), (20., 7.5), (30., 7.5)], false),
            e: path(mp, &[(0., 40.), (10., 50.), (20., 50.), (30., 40.)], false),
            f: path(
                mp,
                &[
                    (0., 0.),
                    (10., -5.),
                    (20., 5.),
                    (30., 0.),
                    (40., -5.),
                    (45., 10.),
                    (30., 20.),
                    (15., 30.),
                    (-5., 10.),
                ],
                true,
            ),
            g: path(
                mp,
                &[
                    (-10., 3.),
                    (10., 3.),
                    (30., 3.),
                    (50., 3.),
                    (50., 10.),
                    (40., 10.),
                    (35., 10.),
                ],
                false,
            ),
            la: path(mp, &[(0., 0.), (3., 3.), (6., 6.), (9., 9.)], false),
            lb: path(mp, &[(0., 9.), (3., 6.), (6., 3.), (9., 0.)], false),
            h: path(
                mp,
                &[
                    (0., 0.),
                    (5., 0.),
                    (10., 5.),
                    (10., 10.),
                    (5., 10.),
                    (0., 15.),
                    (0., 20.),
                ],
                false,
            ),
            tri: path(
                mp,
                &[
                    (0., 0.),
                    (3., 0.),
                    (6., 0.),
                    (9., 0.),
                    (6., 3.),
                    (3., 6.),
                    (0., 9.),
                    (0., 6.),
                    (0., 3.),
                ],
                true,
            ),
        }
    }

    fn isect(mp: &mut Mp, p: KnotId, q: KnotId) -> String {
        mp.path_intersection(p, q);
        format!(
            "({},{})",
            mp.isect.cur_t.to_string_mp(),
            mp.isect.cur_tt.to_string_mp()
        )
    }

    fn dir(mp: &mut Mp, x: f64, y: f64, p: KnotId) -> String {
        let (x, y) = (mp.math.from_double(x), mp.math.from_double(y));
        mp.find_direction_time(x, y, p).to_string_mp()
    }

    /// Runs the tests of `t.mp` in `mode`; `want` is what mpost 2.11 shows.
    fn run(mode: Mode, want: &[&str]) {
        let mut mp = Mp::new(mode);
        mp.math.fused = true; // the oracle is Ubuntu's mpost
        let ps = paths(&mut mp);
        let mut got = vec![
            isect(&mut mp, ps.a, ps.b),
            isect(&mut mp, ps.b, ps.a),
            isect(&mut mp, ps.c, ps.d),
            isect(&mut mp, ps.d, ps.c),
            isect(&mut mp, ps.a, ps.e),
            isect(&mut mp, ps.f, ps.g),
            isect(&mut mp, ps.g, ps.f),
            isect(&mut mp, ps.la, ps.lb),
        ];
        // a intersectiontimes ((30,0)--cycle): a one-point cycle.
        let pt = path(&mut mp, &[(30., 0.), (30., 0.), (30., 0.)], true);
        got.push(isect(&mut mp, ps.a, pt));
        got.push(isect(&mut mp, ps.f, ps.f));
        // A pair, converted to a one-knot path.
        let one = mp.new_knot();
        let (x, y) = (mp.math.from_double(10.5), mp.math.from_double(3.25));
        {
            let k = mp.km(one);
            k.x_coord = x;
            k.y_coord = y;
            k.left_type = ENDPOINT;
            k.right_type = ENDPOINT;
            k.next = one;
        }
        let s = path(
            &mut mp,
            &[(10.5, 3.25), (11., 4.), (12., 5.), (13., 6.)],
            false,
        );
        got.push(isect(&mut mp, one, s));
        for (x, y, p) in [
            (1., 1., ps.a),
            (1., 0., ps.a),
            (0., -1., ps.a),
            (-1., 0., ps.a),
            (0., 0., ps.a),
            (1., 7., ps.a),
            (1., 0., ps.f),
            (0., 1., ps.f),
            (-1., 0., ps.f),
            (-1., -1., ps.f),
            (0., 1., ps.g),
            (-1., 0., ps.g),
            (-3., -2., ps.g),
            (1., 1., ps.la),
            (1., -1., ps.la),
            (1., 0., pt),
            (1., 0., ps.d),
            (-2., 1., ps.c),
            (-1., 1., ps.h),
            (-1., 2., ps.h),
            (1., -1., ps.h),
            (1., 0., ps.tri),
            (-1., 1., ps.tri),
            (0., -1., ps.tri),
            (1., -1., ps.tri),
            (-1., -1., ps.tri),
        ] {
            got.push(dir(&mut mp, x, y, p));
        }
        got.push(isect(&mut mp, ps.h, ps.tri));
        got.push(isect(&mut mp, ps.tri, ps.h));
        got.push(isect(&mut mp, ps.la, ps.tri));
        assert_eq!(got, want);
    }

    #[test]
    fn scaled() {
        // Observed with mpost 2.11.
        run(
            Mode::Scaled,
            &[
                "(0.12732,0.12732)",
                "(0.12732,0.12732)",
                "(0.5,0.5)",
                "(0.5,0.5)",
                "(-1,-1)",
                "(1.44485,0.81761)",
                "(0.81761,1.44485)",
                "(0.5,0.5)",
                "(0.99997,0)",
                "(0,0)",
                "(0,0)",
                "0.33333",
                "0.5",
                "-1",
                "-1",
                "0",
                "-1",
                "0.21132",
                "1.54858",
                "2.19098",
                "2.5635",
                "1",
                "2",
                "-1",
                "0",
                "-1",
                "0",
                "0",
                "-1",
                "1",
                "1",
                "-1",
                "0",
                "1",
                "2",
                "3",
                "2",
                "(0,0)",
                "(0,0)",
                "(0,0)",
            ],
        );
    }

    #[test]
    fn double() {
        // Observed with mpost 2.11 -numbersystem=double.
        run(
            Mode::Double,
            &[
                "(0.1273193359375,0.1273193359375)",
                "(0.1273193359375,0.1273193359375)",
                "(0.5,0.5)",
                "(0.5,0.5)",
                "(-1,-1)",
                "(1.444854736328125,0.8176116943359375)",
                "(0.8176116943359375,1.444854736328125)",
                "(0.5,0.5)",
                "(0.99999237060546875,0)",
                "(0,0)",
                "(0,0)",
                "0.33333333333333304",
                "0.49999999999999978",
                "-1",
                "-1",
                "0",
                "-1",
                "0.21132486540518691",
                "1.5485837703548633",
                "2.1909830056250525",
                "2.5635083268962915",
                "1",
                "2",
                "-1",
                "0",
                "-1",
                "0",
                "0",
                "-1",
                "1",
                "1",
                "-1",
                "0",
                "1",
                "2",
                "3",
                "2",
                "(0,0)",
                "(0,0)",
                "(0,0)",
            ],
        );
    }

    /// A random case: two paths, a direction, and what mpost 2.11 shows for
    /// `p intersectiontimes q` and `directiontime d of p`, in the scaled
    /// and double number systems.
    type Case = (
        &'static [(f64, f64)],
        bool,
        &'static [(f64, f64)],
        bool,
        (f64, f64),
        [&'static str; 2],
        [&'static str; 2],
    );

    /// Random cubics with coordinates in quarters (observed with mpost
    /// 2.11, `-numbersystem=scaled` and `double`).
    const RANDOM: &[Case] = &[
        (
            &[
                (2.0, 133.25),
                (-175.5, -163.0),
                (74.25, -152.0),
                (-13.0, 98.25),
                (-170.5, 59.75),
                (-90.25, -181.0),
                (-156.0, 22.0),
            ],
            false,
            &[
                (-153.75, 82.0),
                (17.25, -169.75),
                (89.5, -136.75),
                (-85.75, 122.75),
                (121.0, 98.25),
                (-168.5, 95.25),
            ],
            true,
            (0., -1.),
            ["(0.25932,0.20258)", "0.27571"],
            [
                "(0.2593231201171875,0.20257568359375)",
                "0.27571239250102275",
            ],
        ),
        (
            &[
                (-87.0, -176.25),
                (85.0, -132.0),
                (-51.75, 14.5),
                (-126.25, 76.75),
                (-139.75, 92.25),
                (-42.25, 86.75),
                (149.0, -107.5),
                (-147.25, 97.75),
                (92.25, 127.0),
                (-104.0, -9.5),
            ],
            false,
            &[
                (-168.0, 88.75),
                (-169.5, 116.75),
                (-94.75, 54.0),
                (148.25, 72.0),
            ],
            false,
            (1., -4.),
            ["(2.52667,0.72665)", "2"],
            ["(2.52667236328125,0.7266693115234375)", "2"],
        ),
        (
            &[
                (38.25, 99.75),
                (32.0, -15.0),
                (-46.75, -73.0),
                (-108.0, 157.75),
                (199.25, -75.25),
                (-158.25, 94.0),
                (-46.5, 68.75),
            ],
            false,
            &[
                (173.25, 29.75),
                (-52.75, 111.75),
                (-162.75, -139.75),
                (62.0, 14.0),
                (-115.75, 187.5),
                (-25.0, -122.25),
                (50.25, 15.75),
            ],
            false,
            (-5., 2.),
            ["(0.19963,0.25513)", "0.56595"],
            [
                "(0.19964599609375,0.2551422119140625)",
                "0.56594870455207991",
            ],
        ),
        (
            &[
                (-160.5, 191.25),
                (85.5, 93.25),
                (-39.5, -26.0),
                (155.75, -20.75),
            ],
            false,
            &[
                (33.5, -165.0),
                (-152.25, -62.0),
                (42.5, 156.75),
                (140.0, -166.75),
                (-169.0, 174.25),
                (159.0, -41.5),
                (131.25, 95.75),
                (148.75, 28.0),
                (-54.5, 166.75),
                (-2.5, 142.25),
            ],
            false,
            (-2., 0.),
            ["(0.53139,1.45894)", "-1"],
            ["(0.531402587890625,1.458953857421875)", "-1"],
        ),
        (
            &[
                (36.25, -18.25),
                (-114.0, 112.75),
                (-140.25, 52.75),
                (-170.0, -88.5),
                (193.25, -53.0),
                (-134.0, 178.0),
            ],
            true,
            &[
                (54.0, -158.75),
                (-115.0, 29.75),
                (5.5, 81.25),
                (-57.75, -130.0),
            ],
            false,
            (3., 2.),
            ["(1.20253,0.24115)", "1.20125"],
            [
                "(1.2025299072265625,0.24114990234375)",
                "1.2012410211916253",
            ],
        ),
        (
            &[
                (-57.5, 161.5),
                (12.5, -16.5),
                (149.5, -5.25),
                (-82.0, -122.75),
                (-157.75, -110.0),
                (-122.75, -81.25),
                (137.0, -80.75),
            ],
            false,
            &[
                (101.5, -106.75),
                (-65.5, -55.75),
                (-198.0, -125.5),
                (14.5, 73.5),
            ],
            false,
            (-2., 0.),
            ["(0.24615,0.97615)", "1"],
            ["(0.24615478515625,0.9761505126953125)", "1"],
        ),
        (
            &[
                (-37.0, -135.75),
                (153.5, 63.75),
                (116.0, 135.25),
                (146.0, 178.75),
                (-172.5, 33.75),
                (199.25, 148.25),
                (86.25, 0.75),
            ],
            false,
            &[
                (-147.0, 46.5),
                (124.75, 5.0),
                (-168.25, -102.5),
                (-165.75, -93.25),
                (25.5, -117.0),
                (-143.75, -26.0),
                (107.5, -173.25),
            ],
            false,
            (0., 2.),
            ["(0.05289,1.76996)", "1"],
            ["(0.052886962890625,1.76995849609375)", "1"],
        ),
        (
            &[(-122.75, 74.5), (-148.25, -14.0), (114.0, -187.0)],
            true,
            &[
                (114.25, -7.5),
                (-124.0, 124.75),
                (-71.0, -22.25),
                (108.25, -13.75),
            ],
            false,
            (-5., 5.),
            ["(-1,-1)", "1"],
            ["(-1,-1)", "1"],
        ),
        (
            &[
                (49.75, 38.5),
                (45.75, 47.5),
                (-40.5, -156.25),
                (-126.25, -147.75),
                (183.75, -24.75),
                (179.0, -64.5),
            ],
            true,
            &[
                (-117.5, 64.25),
                (-188.25, -95.0),
                (70.25, -15.0),
                (-125.0, 153.25),
                (78.0, -186.25),
                (188.0, 70.25),
                (-47.5, 129.0),
            ],
            false,
            (1., -2.),
            ["(0.3428,1.28479)", "-1"],
            ["(0.342803955078125,1.2847900390625)", "-1"],
        ),
        (
            &[
                (-66.5, 65.25),
                (-12.25, -114.5),
                (-18.0, 195.0),
                (-86.0, 72.5),
            ],
            false,
            &[
                (-31.25, 125.75),
                (-86.0, 113.75),
                (188.25, -100.25),
                (-77.5, 5.0),
                (178.75, -84.0),
                (-97.75, 65.0),
                (52.25, -18.0),
                (174.25, -185.25),
                (-185.75, -57.0),
                (41.75, -67.5),
            ],
            false,
            (5., 1.),
            ["(-1,-1)", "0.24547"],
            ["(-1,-1)", "0.24546928901774168"],
        ),
        (
            &[
                (-23.75, 28.75),
                (170.0, -21.25),
                (-13.5, -159.0),
                (-87.25, -147.75),
            ],
            false,
            &[
                (-27.25, -95.5),
                (47.0, 119.5),
                (112.25, -199.25),
                (45.25, 134.25),
            ],
            false,
            (-5., 1.),
            ["(0.25735,0.47433)", "-1"],
            ["(0.257354736328125,0.4743499755859375)", "-1"],
        ),
        (
            &[
                (-156.75, 138.0),
                (-138.75, -1.25),
                (164.25, 184.0),
                (-98.0, 44.75),
                (-108.75, 22.0),
                (125.5, -30.0),
                (-155.75, 169.5),
            ],
            false,
            &[
                (180.5, -156.75),
                (171.0, -118.75),
                (-113.0, -135.0),
                (-186.0, -122.75),
                (102.25, 38.25),
                (135.75, -125.25),
                (113.0, 105.0),
            ],
            false,
            (-5., 2.),
            ["(-1,-1)", "-1"],
            ["(-1,-1)", "-1"],
        ),
        (
            &[
                (-20.75, -120.25),
                (80.75, 80.5),
                (-133.0, -189.25),
                (-192.75, 171.75),
                (132.5, -147.5),
                (69.5, 183.5),
                (-128.75, 22.0),
            ],
            false,
            &[
                (-92.0, -185.75),
                (-71.25, -91.25),
                (-50.25, 56.5),
                (-77.0, 191.0),
            ],
            false,
            (-4., -5.),
            ["(0.57195,0.45102)", "-1"],
            ["(0.57196044921875,0.4510345458984375)", "-1"],
        ),
        (
            &[
                (78.5, 14.5),
                (-133.0, -169.0),
                (178.75, -19.0),
                (34.5, 139.0),
                (98.5, 64.5),
                (15.25, 56.75),
                (-133.25, 72.25),
                (-122.5, 68.0),
                (61.25, -190.5),
                (25.25, 197.5),
            ],
            false,
            &[
                (197.25, -123.5),
                (-112.0, -127.75),
                (42.25, 116.75),
                (171.25, -138.5),
            ],
            false,
            (-1., -2.),
            ["(0.14268,0.45844)", "0.22691"],
            ["(0.1427001953125,0.45843505859375)", "0.22691946982139521"],
        ),
        (
            &[
                (149.25, 65.25),
                (71.5, 84.25),
                (47.0, 197.5),
                (-145.75, 86.75),
                (-171.0, -73.0),
                (-102.25, -58.25),
                (-178.5, 195.25),
                (-150.0, 59.75),
                (31.5, 87.5),
            ],
            true,
            &[
                (-167.75, 26.75),
                (-33.5, 113.5),
                (58.75, 110.25),
                (62.0, -98.0),
            ],
            false,
            (-4., 4.),
            ["(1.11934,0.0417)", "2"],
            ["(1.1193389892578125,0.0417022705078125)", "2"],
        ),
        (
            &[
                (60.0, 73.0),
                (44.75, 59.75),
                (-73.25, 157.75),
                (67.75, -67.25),
                (86.25, -96.5),
                (29.0, -130.0),
                (13.25, -137.75),
                (0.75, 26.25),
                (-38.25, -163.0),
            ],
            true,
            &[
                (-162.75, -91.25),
                (142.75, -45.0),
                (-137.5, 197.75),
                (-121.0, 166.5),
                (129.25, 138.0),
                (-12.75, -127.0),
                (-70.5, -129.75),
                (39.25, -87.75),
                (182.25, -152.0),
            ],
            true,
            (0., 0.),
            ["(0.41019,1.31987)", "0"],
            ["(0.410186767578125,1.3198699951171875)", "0"],
        ),
        (
            &[
                (-116.75, 141.75),
                (-85.5, -117.5),
                (161.5, 20.75),
                (63.75, 6.75),
                (-26.5, 15.5),
                (-100.0, -17.5),
                (-37.0, -153.0),
            ],
            false,
            &[
                (-27.0, 83.5),
                (34.75, 25.5),
                (160.0, -190.75),
                (-3.25, -30.5),
                (64.75, 119.25),
                (-48.75, 62.25),
                (-167.25, -142.25),
                (-83.0, -146.5),
                (-157.0, -64.25),
                (-61.0, -179.75),
            ],
            false,
            (-1., 0.),
            ["(0.58582,0.35815)", "0.9494"],
            ["(0.5858154296875,0.358154296875)", "0.9494005709507134"],
        ),
        (
            &[(-133.75, 16.0), (146.0, -67.75), (7.75, -123.75)],
            true,
            &[
                (92.0, 53.0),
                (158.5, -32.75),
                (-154.25, -57.25),
                (-170.75, 152.25),
                (-106.25, 17.75),
                (-163.0, -62.5),
                (-191.5, 124.75),
                (-154.75, -66.75),
                (-157.25, 111.25),
                (-86.25, -166.0),
            ],
            false,
            (4., -5.),
            ["(-1,-1)", "0.35735"],
            ["(-1,-1)", "0.35734413269046517"],
        ),
        (
            &[
                (32.25, -194.25),
                (-26.5, 83.0),
                (13.75, -63.0),
                (118.25, -134.0),
                (-178.0, 69.75),
                (163.25, -78.0),
                (-144.0, -117.5),
            ],
            false,
            &[
                (-96.75, -40.5),
                (121.75, -44.0),
                (71.75, 188.75),
                (-94.75, -51.75),
                (28.0, 56.0),
                (144.0, -109.0),
            ],
            true,
            (-1., 0.),
            ["(0.2507,1.80443)", "-1"],
            ["(0.250701904296875,1.804443359375)", "-1"],
        ),
        (
            &[
                (-190.75, -72.0),
                (-181.25, -192.25),
                (-190.75, 175.25),
                (58.75, 82.0),
                (-103.0, 63.25),
                (43.0, -74.25),
                (28.75, -145.75),
            ],
            false,
            &[
                (21.25, 136.0),
                (53.25, 79.5),
                (1.25, 59.25),
                (-42.5, 152.0),
                (-90.0, -82.5),
                (-24.75, -98.5),
                (161.75, 173.0),
                (125.5, -128.5),
                (7.0, -22.25),
                (-172.25, -133.75),
            ],
            false,
            (-1., -1.),
            ["(0.95518,0.37378)", "1"],
            ["(0.9551849365234375,0.373779296875)", "1"],
        ),
        (
            &[(179.25, -69.25), (20.5, -116.5), (-171.75, -156.75)],
            true,
            &[
                (59.0, 143.25),
                (-55.75, 106.5),
                (-76.0, 154.5),
                (-50.0, -177.0),
                (35.0, -105.25),
                (-119.5, -62.5),
                (28.25, -198.25),
                (-65.25, -13.75),
                (-31.75, 80.0),
                (-34.5, -75.0),
            ],
            false,
            (-5., 4.),
            ["(0.47055,2.15689)", "0.58217"],
            [
                "(0.470550537109375,2.1569061279296875)",
                "0.58217085038543503",
            ],
        ),
        (
            &[
                (-41.75, -88.5),
                (-17.5, -106.5),
                (-199.5, -28.5),
                (-4.75, -157.25),
            ],
            false,
            &[
                (135.75, -97.25),
                (-73.0, 58.25),
                (197.25, -197.5),
                (-153.5, -64.75),
                (-154.25, -126.5),
                (4.5, 100.25),
            ],
            true,
            (5., -4.),
            ["(0.64825,0.93875)", "0.01027"],
            [
                "(0.64825439453125,0.938751220703125)",
                "0.010270004754096229",
            ],
        ),
        (
            &[
                (-46.75, -44.25),
                (122.25, -81.0),
                (-156.75, 99.75),
                (70.75, 184.25),
            ],
            false,
            &[
                (166.5, 105.25),
                (-0.75, 191.25),
                (-33.25, 168.75),
                (53.0, -123.5),
            ],
            false,
            (-5., -2.),
            ["(-1,-1)", "-1"],
            ["(-1,-1)", "-1"],
        ),
        (
            &[
                (129.25, -126.0),
                (-177.75, 166.0),
                (62.5, 121.0),
                (19.75, 175.5),
                (158.75, 58.75),
                (-128.75, 68.0),
                (185.25, 58.0),
            ],
            false,
            &[
                (-192.0, 151.25),
                (99.0, 164.0),
                (149.5, 154.75),
                (129.0, -82.5),
                (-156.5, -184.25),
                (-178.75, -132.0),
                (126.0, -15.5),
                (-146.5, -7.25),
                (31.0, 85.75),
                (-174.25, 121.25),
            ],
            false,
            (-4., 2.),
            ["(0.78993,0.31548)", "-1"],
            ["(0.789947509765625,0.3154754638671875)", "-1"],
        ),
        (
            &[
                (148.5, -75.0),
                (50.5, -65.0),
                (-198.5, 33.75),
                (-164.25, 183.0),
            ],
            false,
            &[
                (-153.0, 137.5),
                (69.25, -166.25),
                (181.75, 177.0),
                (42.5, -71.0),
                (-162.0, -64.25),
                (-80.0, 173.25),
                (187.25, -95.0),
                (-82.0, 178.75),
                (132.75, 35.5),
                (52.75, -4.25),
            ],
            false,
            (2., 1.),
            ["(0.24966,0.97197)", "-1"],
            ["(0.249664306640625,0.9719696044921875)", "-1"],
        ),
        (
            &[
                (150.0, -53.0),
                (192.5, -176.25),
                (115.75, 123.75),
                (129.0, -98.5),
            ],
            false,
            &[
                (-30.25, -70.0),
                (133.5, 180.5),
                (154.75, -44.25),
                (118.0, 90.5),
            ],
            false,
            (-1., 1.),
            ["(-1,-1)", "0.6595"],
            ["(-1,-1)", "0.65950341746601759"],
        ),
        (
            &[(-169.0, 48.5), (-62.5, 144.0), (-149.25, 154.25)],
            true,
            &[
                (-51.25, 162.75),
                (64.25, -54.0),
                (37.75, 38.5),
                (38.75, 192.75),
            ],
            false,
            (2., -3.),
            ["(-1,-1)", "1"],
            ["(-1,-1)", "1"],
        ),
        (
            &[
                (81.0, -98.0),
                (-40.5, -156.25),
                (42.0, -191.25),
                (-51.75, 34.75),
            ],
            false,
            &[
                (30.0, -62.5),
                (-2.0, -92.75),
                (-92.25, -162.0),
                (97.5, -154.0),
            ],
            false,
            (2., -3.),
            ["(0.72247,0.30827)", "-1"],
            ["(0.72247314453125,0.3082733154296875)", "-1"],
        ),
        (
            &[
                (-66.0, -16.0),
                (-132.25, 108.75),
                (123.25, 60.25),
                (-57.0, -142.5),
            ],
            false,
            &[
                (54.75, 48.75),
                (1.75, -187.5),
                (-118.75, -198.25),
                (51.5, 148.75),
                (30.75, 7.5),
                (-45.5, 172.25),
                (-128.0, 13.0),
                (-24.0, -7.5),
                (-38.25, -138.25),
                (-30.5, -199.25),
            ],
            false,
            (-5., -1.),
            ["(0.59225,0.86479)", "-1"],
            ["(0.592254638671875,0.8647918701171875)", "-1"],
        ),
        (
            &[
                (3.75, -138.75),
                (-100.0, 165.0),
                (-194.0, 178.75),
                (-51.75, -70.5),
                (-9.5, -166.75),
                (1.0, -0.25),
                (101.5, -161.0),
            ],
            false,
            &[
                (186.75, -59.25),
                (-175.5, -56.5),
                (-148.0, -173.75),
                (138.75, -54.0),
                (125.0, -124.0),
                (-72.5, -64.0),
                (23.25, 61.5),
            ],
            false,
            (-3., 4.),
            ["(0.07507,0.26059)", "0.38799"],
            ["(0.0750732421875,0.260589599609375)", "0.38797871687499708"],
        ),
        (
            &[
                (-9.0, 19.0),
                (-185.25, 189.75),
                (123.0, 4.75),
                (83.5, 81.0),
                (-96.0, 168.25),
                (-158.75, -174.75),
            ],
            true,
            &[
                (114.75, 185.25),
                (-129.25, 129.75),
                (-53.5, 48.5),
                (-175.0, 81.5),
                (-135.0, -112.75),
                (41.75, 12.25),
                (-24.25, -55.75),
                (-47.75, -69.25),
                (178.25, 178.0),
                (134.0, -67.0),
            ],
            false,
            (-2., 0.),
            ["(1.6542,1.3759)", "1.1167"],
            [
                "(1.6542205810546875,1.37591552734375)",
                "1.1166986084356236",
            ],
        ),
        (
            &[
                (-46.0, 47.25),
                (85.25, 142.25),
                (1.75, -138.75),
                (-114.5, 129.25),
                (-117.25, -161.75),
                (-93.75, 56.25),
                (54.5, 81.75),
            ],
            false,
            &[
                (-29.75, 188.5),
                (30.25, 18.75),
                (-128.75, 80.25),
                (-101.5, -75.25),
            ],
            false,
            (0., 2.),
            ["(0.84769,0.56279)", "-1"],
            ["(0.847686767578125,0.5627899169921875)", "-1"],
        ),
        (
            &[(84.5, -153.5), (-36.75, -77.75), (-11.5, -67.75)],
            true,
            &[
                (-189.75, 183.75),
                (11.25, -4.0),
                (11.75, 181.75),
                (68.25, -92.5),
                (-7.25, -61.75),
                (-27.0, 185.0),
                (-168.25, 55.0),
                (-58.0, 94.0),
                (-15.75, -135.75),
            ],
            true,
            (0., 4.),
            ["(-1,-1)", "0.47124"],
            ["(-1,-1)", "0.47123217388861871"],
        ),
        (
            &[
                (122.25, -89.5),
                (-152.75, -61.25),
                (-73.0, -3.25),
                (4.5, 130.5),
                (28.25, 21.0),
                (-40.25, -189.0),
                (-135.0, -183.5),
                (17.5, 163.25),
                (191.0, 42.25),
                (100.5, 50.75),
            ],
            false,
            &[(70.25, 39.5), (29.75, -73.0), (-144.25, -85.5)],
            true,
            (-4., 3.),
            ["(1.44228,0.41812)", "0.34564"],
            [
                "(1.442291259765625,0.4181365966796875)",
                "0.34564580467918349",
            ],
        ),
        (
            &[(149.0, -144.25), (169.5, 158.75), (131.25, 191.5)],
            true,
            &[
                (197.75, -180.0),
                (-199.5, -135.75),
                (-81.0, 91.5),
                (-181.0, 130.25),
                (166.0, -44.5),
                (-134.5, 120.75),
            ],
            true,
            (-2., 1.),
            ["(0.00967,1.9464)", "0.50533"],
            [
                "(0.009674072265625,1.9463958740234375)",
                "0.50531941947566805",
            ],
        ),
        (
            &[
                (23.75, 157.5),
                (191.0, -142.75),
                (-149.25, -164.0),
                (-46.25, 68.5),
                (98.25, -102.0),
                (-1.5, -66.5),
                (-85.75, 107.5),
            ],
            false,
            &[(-45.75, 35.75), (-57.5, -38.25), (130.0, -76.0)],
            true,
            (-3., -2.),
            ["(1.17906,0.85555)", "0.43407"],
            [
                "(1.1790618896484375,0.8555450439453125)",
                "0.43407088977439923",
            ],
        ),
        (
            &[
                (80.0, -73.75),
                (-185.25, 10.75),
                (160.75, 132.5),
                (-42.75, -171.75),
                (-189.0, -100.75),
                (55.0, 145.25),
                (131.25, 15.0),
            ],
            false,
            &[(141.5, 17.25), (-10.5, -84.0), (52.25, -182.75)],
            true,
            (1., -4.),
            ["(0.03073,0.30304)", "0.69843"],
            [
                "(0.0307464599609375,0.30303955078125)",
                "0.69843193065848486",
            ],
        ),
        (
            &[
                (15.25, -14.5),
                (149.25, 2.75),
                (-98.75, -196.75),
                (-50.5, 178.25),
                (58.25, -165.5),
                (-95.0, 53.75),
                (-97.5, -40.5),
                (192.0, -100.75),
                (-82.0, 38.0),
                (-86.75, -64.5),
            ],
            false,
            &[
                (119.25, 53.75),
                (112.25, -104.25),
                (-85.75, 48.25),
                (13.5, 140.5),
                (-171.25, 104.5),
                (-125.25, 1.25),
            ],
            true,
            (5., -5.),
            ["(0.94313,1.15524)", "0.15628"],
            [
                "(0.943145751953125,1.1552581787109375)",
                "0.15627314921479396",
            ],
        ),
        (
            &[(105.0, -127.5), (12.5, -173.5), (163.25, -169.25)],
            true,
            &[
                (164.5, -39.25),
                (175.0, -142.25),
                (-159.5, -115.25),
                (-31.5, -102.5),
            ],
            false,
            (2., 3.),
            ["(-1,-1)", "0.76263"],
            ["(-1,-1)", "0.76264145294696106"],
        ),
        (
            &[
                (68.5, 182.0),
                (39.25, -183.75),
                (-40.5, 140.0),
                (171.25, -6.25),
            ],
            false,
            &[
                (26.5, -113.5),
                (-144.25, -198.75),
                (-160.0, -56.75),
                (-158.75, -20.25),
                (15.0, -136.75),
                (87.25, 188.5),
                (-94.0, -5.5),
            ],
            false,
            (3., 0.),
            ["(-1,-1)", "0.79004"],
            ["(-1,-1)", "0.79003542646914449"],
        ),
    ];

    #[test]
    fn random() {
        for (k, mode) in [Mode::Scaled, Mode::Double].into_iter().enumerate() {
            let mut mp = Mp::new(mode);
            mp.math.fused = true; // the oracle is Ubuntu's mpost
            for (i, &(p, pc, q, qc, (x, y), ws, wd)) in RANDOM.iter().enumerate() {
                let want = if k == 0 { ws } else { wd };
                let (p, q) = (path(&mut mp, p, pc), path(&mut mp, q, qc));
                assert_eq!(isect(&mut mp, p, q), want[0], "case {i} {mode:?}");
                assert_eq!(dir(&mut mp, x, y, p), want[1], "case {i} {mode:?}");
            }
        }
    }

    /// Hard cases: coincident, nearly tangent, overlapping (observed with
    /// mpost 2.11).
    #[test]
    fn hard() {
        let want: [[&str; 6]; 2] = [
            [
                "(0.5,0.5)",
                "(0.498,0.49799)",
                "(0.49928,0.49928)",
                "(0,0)",
                "(0.33333,0)",
                "(0,0.33333)",
            ],
            [
                "(0.5,0.5)",
                "(0.498046875,0.4980316162109375)",
                "(0.4991912841796875,0.4991912841796875)",
                "(1.52587890625e-05,0)",
                "(0.333343505859375,0)",
                "(0,0.333343505859375)",
            ],
        ];
        for (k, mode) in [Mode::Scaled, Mode::Double].into_iter().enumerate() {
            let mut mp = Mp::new(mode);
            mp.math.fused = true; // the oracle is Ubuntu's mpost
            let a = path(
                &mut mp,
                &[(0., 0.), (10., 30.), (20., 30.), (30., 0.)],
                false,
            );
            let ra = path(
                &mut mp,
                &[(30., 0.), (20., 30.), (10., 30.), (0., 0.)],
                false,
            );
            let c = path(
                &mut mp,
                &[(0., 0.), (10., 10.), (20., 10.), (30., 0.)],
                false,
            );
            let y = 7.50002;
            let da = path(&mut mp, &[(0., y), (10., y), (20., y), (30., y)], false);
            // As mpost reads it: rounded, in scaled.
            let y = if k == 0 { 491519. / 65536. } else { 7.49998 };
            let db = path(&mut mp, &[(0., y), (10., y), (20., y), (30., y)], false);
            let big = path(
                &mut mp,
                &[(-4000., 0.), (-1000., 3000.), (1000., -3000.), (4000., 0.)],
                false,
            );
            let big_b = path(
                &mut mp,
                &[
                    (-4000., 0.25),
                    (-1000., 3000.25),
                    (1000., -2999.75),
                    (4000., 0.25),
                ],
                false,
            );
            let sa = path(&mut mp, &[(0., 0.), (3., 3.), (6., 6.), (9., 9.)], false);
            let sb = path(&mut mp, &[(3., 3.), (6., 6.), (9., 9.), (12., 12.)], false);
            let got = [
                isect(&mut mp, a, ra),
                isect(&mut mp, c, da),
                isect(&mut mp, c, db),
                isect(&mut mp, big, big_b),
                isect(&mut mp, sa, sb),
                isect(&mut mp, sb, sa),
            ];
            assert_eq!(got, want[k], "{mode:?}");
        }
    }
}
