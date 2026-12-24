//! Pens (`mp.w`, "Data structures for pens"); envelopes are in
//! `envelope.rs`.
//!
//! A pen is a convex polygon: a cyclic list of knots linked both ways
//! (`next` and `prev`), counter-clockwise. An elliptical pen is a single
//! knot whose coordinates and control points record how the three points
//! `(0,0)`, `(1,0)` and `(0,1)` of `pencircle` were transformed.

use crate::Mp;
use crate::codes::*;
use crate::knot::{KnotId, PROGRAM_CODE};
use crate::mp::{X_CODE, Y_CODE};
use crate::number::Number;

/// The globals of this part of `mp.w` and of "Finding an envelope".
#[derive(Clone, Debug, Default)]
pub struct State {
    /// `spec_offset`: the number of pen edges between `h` and the initial
    /// offset of the last envelope spec.
    pub spec_offset: i32,
    /// `spec_p1`: a distinguished knot of the envelope spec (the first
    /// endpoint of a doubled path).
    pub spec_p1: KnotId,
    /// `spec_p2`: the other one.
    pub spec_p2: KnotId,
}

impl Mp {
    /// `pen_is_elliptical`.
    pub(crate) fn pen_is_elliptical(&self, h: KnotId) -> bool {
        h == self.next_knot(h)
    }

    /// `half_cos` and `d_cos`: `cos(45k)/2` and a magic constant times
    /// `cos(45k)` (set at initialization in `mp.w`).
    fn pen_cos_tables(&self) -> ([Number; 8], [Number; 8]) {
        let c = &self.math.c;
        let mut half_cos = [c.zero_t; 8];
        let mut d_cos = [c.zero_t; 8];
        half_cos[0] = c.fraction_half_t;
        half_cos[1] = c.twentysixbits_sqrt2_t;
        half_cos[2] = c.zero_t;
        d_cos[0] = c.twentyeightbits_d_t;
        d_cos[1] = c.twentysevenbits_sqrt2_d_t;
        d_cos[2] = c.zero_t;
        for k in 3..=4 {
            half_cos[k] = -half_cos[4 - k];
            d_cos[k] = -d_cos[4 - k];
        }
        for k in 5..=7 {
            half_cos[k] = half_cos[8 - k];
            d_cos[k] = d_cos[8 - k];
        }
        (half_cos, d_cos)
    }

    /// `mp_make_pen`: makes the cyclic path `h` a pen, its convex hull if
    /// `need_hull`.
    pub(crate) fn make_pen(&mut self, h: KnotId, need_hull: bool) -> KnotId {
        let mut h = h;
        let mut q = h;
        loop {
            let p = q;
            q = self.next_knot(q);
            self.km(q).prev = p;
            if q == h {
                break;
            }
        }
        if need_hull {
            h = self.convex_hull(h);
            if self.pen_is_elliptical(h) {
                let k = self.km(h);
                k.left_x = k.x_coord;
                k.left_y = k.y_coord;
                k.right_x = k.x_coord;
                k.right_y = k.y_coord;
            }
        }
        h
    }

    /// `copy_pen`.
    pub(crate) fn copy_pen(&mut self, h: KnotId) -> KnotId {
        let c = self.copy_path(h);
        self.make_pen(c, false)
    }

    /// `mp_get_pen_circle`: `pencircle scaled diam`.
    pub(crate) fn get_pen_circle(&mut self, diam: Number) -> KnotId {
        let h = self.new_knot();
        let z = self.math.zero();
        let k = self.km(h);
        k.next = h;
        k.prev = h;
        k.originator = PROGRAM_CODE;
        k.x_coord = z;
        k.y_coord = z;
        k.left_x = diam;
        k.left_y = z;
        k.right_x = z;
        k.right_y = diam;
        h
    }

    /// `mp_pr_pen`: prints a pen.
    pub(crate) fn pr_pen(&mut self, h: KnotId) {
        if self.pen_is_elliptical(h) {
            let k = self.k(h).clone();
            self.print("pencircle transformed (");
            self.print_number(k.x_coord);
            self.print_char(b',');
            self.print_number(k.y_coord);
            self.print_char(b',');
            self.print_number(k.left_x - k.x_coord);
            self.print_char(b',');
            self.print_number(k.right_x - k.x_coord);
            self.print_char(b',');
            self.print_number(k.left_y - k.y_coord);
            self.print_char(b',');
            self.print_number(k.right_y - k.y_coord);
            self.print_char(b')');
        } else {
            let mut p = h;
            loop {
                let (x, y) = (self.k(p).x_coord, self.k(p).y_coord);
                self.print_two(x, y);
                self.print_nl(" .. ");
                let q = self.next_knot(p);
                if q.is_null() || self.k(q).prev != p {
                    self.print_nl("???");
                    return;
                }
                p = q;
                if p == h {
                    break;
                }
            }
            self.print("cycle");
        }
    }

    /// `mp_print_pen`: a pen as a diagnostic.
    pub(crate) fn print_pen(&mut self, h: KnotId, s: &str, nuline: bool) {
        self.print_diagnostic("Pen", s, nuline);
        self.print_ln();
        self.pr_pen(h);
        self.end_diagnostic(true);
    }

    /// `mp_make_path`: makes pen `h` a path (eight knots for an
    /// elliptical pen).
    pub(crate) fn make_path(&mut self, h: KnotId) {
        if self.pen_is_elliptical(h) {
            let (half_cos, d_cos) = self.pen_cos_tables();
            let hk = self.k(h).clone();
            let center_x = hk.x_coord;
            let center_y = hk.y_coord;
            let width_x = hk.left_x - center_x;
            let width_y = hk.left_y - center_y;
            let height_x = hk.right_x - center_x;
            let height_y = hk.right_y - center_y;
            let mut p = h;
            for k in 0..=7usize {
                let kk = (k + 6) % 8;
                let m = &mut self.math;
                let r1 = m.take_fraction(half_cos[k], width_x);
                let r2 = m.take_fraction(half_cos[kk], height_x);
                let x_coord = center_x + (r1 + r2);
                let r1 = m.take_fraction(half_cos[k], width_y);
                let r2 = m.take_fraction(half_cos[kk], height_y);
                let y_coord = center_y + (r1 + r2);
                let r1 = m.take_fraction(d_cos[kk], width_x);
                let r2 = m.take_fraction(d_cos[k], height_x);
                let dx = -r1 + r2;
                let r1 = m.take_fraction(d_cos[kk], width_y);
                let r2 = m.take_fraction(d_cos[k], height_y);
                let dy = -r1 + r2;
                let pk = self.km(p);
                pk.x_coord = x_coord;
                pk.y_coord = y_coord;
                pk.right_x = x_coord + dx;
                pk.right_y = y_coord + dy;
                pk.left_x = x_coord - dx;
                pk.left_y = y_coord - dy;
                pk.left_type = EXPLICIT;
                pk.right_type = EXPLICIT;
                pk.originator = PROGRAM_CODE;
                let nx = if k == 7 { h } else { self.new_knot() };
                self.km(p).next = nx;
                p = nx;
            }
        } else {
            let mut p = h;
            loop {
                let pk = self.km(p);
                pk.left_type = EXPLICIT;
                pk.right_type = EXPLICIT;
                pk.left_x = pk.x_coord;
                pk.left_y = pk.y_coord;
                pk.right_x = pk.x_coord;
                pk.right_y = pk.y_coord;
                p = pk.next;
                if p == h {
                    break;
                }
            }
        }
    }

    /// `mp_convex_hull`: makes a polygonal pen convex.
    pub(crate) fn convex_hull(&mut self, h: KnotId) -> KnotId {
        if self.pen_is_elliptical(h) {
            return h;
        }
        let x = |mp: &Mp, p: KnotId| mp.k(p).x_coord;
        let y = |mp: &Mp, p: KnotId| mp.k(p).y_coord;
        // Set `l` to the leftmost knot in polygon `h`.
        let mut l = h;
        let mut p = self.next_knot(h);
        while p != h {
            if x(self, p).lessequal(x(self, l))
                && (x(self, p).less(x(self, l)) || y(self, p).less(y(self, l)))
            {
                l = p;
            }
            p = self.next_knot(p);
        }
        // Set `r` to the rightmost knot in polygon `h`.
        let mut r = h;
        p = self.next_knot(h);
        while p != h {
            if x(self, p).greaterequal(x(self, r))
                && (x(self, p).greater(x(self, r)) || y(self, p).greater(y(self, r)))
            {
                r = p;
            }
            p = self.next_knot(p);
        }
        if l != r {
            let s = self.next_knot(r);
            // Find any knots on the path from `l` to `r` above the `l`-`r`
            // line and move them past `r`.
            let dx = x(self, r) - x(self, l);
            let dy = y(self, r) - y(self, l);
            p = self.next_knot(l);
            while p != r {
                let q = self.next_knot(p);
                let arg1 = y(self, p) - y(self, l);
                let arg2 = x(self, p) - x(self, l);
                if self.math.ab_vs_cd(dx, arg1, dy, arg2).positive() {
                    self.move_knot(p, r);
                }
                p = q;
            }
            // Find any knots on the path from `s` to `l` below the `l`-`r`
            // line and move them past `l`.
            p = s;
            while p != l {
                let q = self.next_knot(p);
                let arg1 = y(self, p) - y(self, l);
                let arg2 = x(self, p) - x(self, l);
                if self.math.ab_vs_cd(dx, arg1, dy, arg2).negative() {
                    self.move_knot(p, l);
                }
                p = q;
            }
            // Sort the path from `l` to `r` by increasing x.
            p = self.next_knot(l);
            while p != r {
                let mut q = self.k(p).prev;
                while x(self, q).greater(x(self, p)) {
                    q = self.k(q).prev;
                }
                while x(self, q).equal(x(self, p)) {
                    if y(self, q).greater(y(self, p)) {
                        q = self.k(q).prev;
                    } else {
                        break;
                    }
                }
                if q == self.k(p).prev {
                    p = self.next_knot(p);
                } else {
                    p = self.next_knot(p);
                    let pp = self.k(p).prev;
                    self.move_knot(pp, q);
                }
            }
            // Sort the path from `r` to `l` by decreasing x.
            p = self.next_knot(r);
            while p != l {
                let mut q = self.k(p).prev;
                while x(self, q).less(x(self, p)) {
                    q = self.k(q).prev;
                }
                while x(self, q).equal(x(self, p)) {
                    if y(self, q).less(y(self, p)) {
                        q = self.k(q).prev;
                    } else {
                        break;
                    }
                }
                if q == self.k(p).prev {
                    p = self.next_knot(p);
                } else {
                    p = self.next_knot(p);
                    let pp = self.k(p).prev;
                    self.move_knot(pp, q);
                }
            }
        }
        if l != self.next_knot(l) {
            // Do a Gramm scan and remove vertices where there is no left
            // turn.
            p = l;
            let mut q = self.next_knot(l);
            loop {
                let dx = x(self, q) - x(self, p);
                let dy = y(self, q) - y(self, p);
                p = q;
                q = self.next_knot(q);
                if p == l {
                    break;
                }
                if p != r {
                    let arg1 = y(self, q) - y(self, p);
                    let arg2 = x(self, q) - x(self, p);
                    if self.math.ab_vs_cd(dx, arg1, dy, arg2).nonpositive() {
                        // Remove knot `p` and back up `p` and `q` but
                        // don't go past `l`.
                        let s = self.k(p).prev;
                        self.toss_knot(p);
                        self.km(s).next = q;
                        self.km(q).prev = s;
                        if s == l {
                            p = s;
                        } else {
                            p = self.k(s).prev;
                            q = s;
                        }
                    }
                }
            }
        }
        l
    }

    /// `mp_move_knot`: removes `p` from a doubly linked list and inserts it
    /// after `q`.
    pub(crate) fn move_knot(&mut self, p: KnotId, q: KnotId) {
        let (pp, pn) = (self.k(p).prev, self.k(p).next);
        self.km(pp).next = pn;
        self.km(pn).prev = pp;
        self.km(p).prev = q;
        let qn = self.k(q).next;
        self.km(p).next = qn;
        self.km(q).next = p;
        self.km(qn).prev = p;
    }

    /// `mp_find_offset`: the offset of pen `h` in direction `(x,y)`, in
    /// `cur_x` and `cur_y`.
    pub(crate) fn find_offset(&mut self, x_orig: Number, y_orig: Number, h: KnotId) {
        if self.pen_is_elliptical(h) {
            let hk = self.k(h).clone();
            if x_orig.is_zero() && y_orig.is_zero() {
                self.cur_x = hk.x_coord;
                self.cur_y = hk.y_coord;
                return;
            }
            let fraction_half = self.math.c.fraction_half_t;
            let mut x = x_orig;
            let mut y = y_orig;
            let wx = hk.left_x - hk.x_coord;
            let wy = hk.left_y - hk.y_coord;
            let hx = hk.right_x - hk.x_coord;
            let hy = hk.right_y - hk.y_coord;
            while x.abs().less(fraction_half) && y.abs().less(fraction_half) {
                x = x.double();
                y = y.double();
            }
            let m = &mut self.math;
            let r1 = m.take_fraction(x, hy);
            let r2 = m.take_fraction(y, -hx);
            let mut yy = -(r1 + r2);
            let r1 = m.take_fraction(x, -wy);
            let r2 = m.take_fraction(y, wx);
            let mut xx = r1 + r2;
            let d = m.pyth_add(xx, yy);
            if d.positive() {
                xx = m.make_fraction(xx, d).half();
                yy = m.make_fraction(yy, d).half();
            }
            let r1 = m.take_fraction(xx, wx);
            let r2 = m.take_fraction(yy, hx);
            self.cur_x = hk.x_coord + (r1 + r2);
            let r1 = m.take_fraction(xx, wy);
            let r2 = m.take_fraction(yy, hy);
            self.cur_y = hk.y_coord + (r1 + r2);
        } else {
            let mut q = h;
            let mut p;
            loop {
                p = q;
                q = self.next_knot(q);
                let arg1 = self.k(q).x_coord - self.k(p).x_coord;
                let arg2 = self.k(q).y_coord - self.k(p).y_coord;
                if !self.math.ab_vs_cd(arg1, y_orig, arg2, x_orig).negative() {
                    break;
                }
            }
            loop {
                p = q;
                q = self.next_knot(q);
                let arg1 = self.k(q).x_coord - self.k(p).x_coord;
                let arg2 = self.k(q).y_coord - self.k(p).y_coord;
                if !self.math.ab_vs_cd(arg1, y_orig, arg2, x_orig).positive() {
                    break;
                }
            }
            self.cur_x = self.k(p).x_coord;
            self.cur_y = self.k(p).y_coord;
        }
    }

    /// `mp_pen_bbox`: the bounding box of pen `h`, in `bbmin` and `bbmax`.
    pub(crate) fn pen_bbox(&mut self, h: KnotId) {
        if self.pen_is_elliptical(h) {
            let arg1 = self.math.zero();
            let arg2 = self.math.c.fraction_one_t;
            self.find_offset(arg1, arg2, h);
            self.bbmax[X_CODE] = self.cur_x;
            self.bbmin[X_CODE] = self.k(h).x_coord.double() - self.cur_x;
            let arg2 = -arg2;
            self.find_offset(arg2, arg1, h);
            self.bbmax[Y_CODE] = self.cur_y;
            self.bbmin[Y_CODE] = self.k(h).y_coord.double() - self.cur_y;
        } else {
            let (hx, hy) = (self.k(h).x_coord, self.k(h).y_coord);
            let (mut minx, mut maxx, mut miny, mut maxy) = (hx, hx, hy, hy);
            let mut p = self.next_knot(h);
            while p != h {
                let (px, py) = (self.k(p).x_coord, self.k(p).y_coord);
                if px.less(minx) {
                    minx = px;
                }
                if py.less(miny) {
                    miny = py;
                }
                if px.greater(maxx) {
                    maxx = px;
                }
                if py.greater(maxy) {
                    maxy = py;
                }
                p = self.next_knot(p);
            }
            self.bbmin = [minx, miny];
            self.bbmax = [maxx, maxy];
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    //! The expected outputs are logs of MetaPost 2.11 (`mpost` and
    //! `mpost -numbersystem=double`) on the files in `testdata/`.

    use super::*;
    use crate::mp::TERM_ONLY;
    use crate::number::Mode;

    /// An instance printing to the terminal, lines wrapped like `mpost`'s
    /// transcript.
    pub(crate) fn instance(mode: Mode) -> Mp {
        let mut mp = Mp::new(mode);
        mp.math.fused = true; // the oracle is Ubuntu's mpost
        mp.selector = TERM_ONLY;
        mp.max_print_line = 79;
        mp.history = crate::mp::SPOTLESS;
        let one = mp.math.c.unity_t;
        mp.set_internal(TRACING_ONLINE, one);
        mp
    }

    /// A decimal constant as `mpost` scans it (`-0` is a negated zero,
    /// zero).
    pub(crate) fn num(mp: &Mp, v: f64) -> Number {
        match mp.math.mode {
            Mode::Scaled => Number::S((v * 65536.0).round() as i64),
            Mode::Double => Number::D(v + 0.0),
            Mode::Decimal => mp.math.from_double(v),
        }
    }

    /// The numbers in `s`, in order.
    fn numbers(s: &str) -> Vec<f64> {
        let mut v = Vec::new();
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let c = b[i];
            let digit = |j: usize| j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.');
            if c.is_ascii_digit()
                || (c == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit())
                || (c == b'-' && digit(i + 1))
            {
                let j0 = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                v.push(s[j0..i].parse().unwrap());
            } else {
                i += 1;
            }
        }
        v
    }

    /// A path written with explicit control points, `z0..controls c1 and
    /// c2..z1 ...`, possibly ending with `..cycle`.
    pub(crate) fn path(mp: &mut Mp, s: &str) -> KnotId {
        let cycle = s.trim_end().ends_with("cycle");
        let v = numbers(s);
        let n: Vec<Number> = v.iter().map(|&x| num(mp, x)).collect();
        let h = mp.new_knot();
        mp.km(h).x_coord = n[0];
        mp.km(h).y_coord = n[1];
        let mut p = h;
        let mut i = 2;
        while i < n.len() {
            {
                let pk = mp.km(p);
                pk.right_x = n[i];
                pk.right_y = n[i + 1];
                pk.right_type = EXPLICIT;
            }
            let q = if i + 4 < n.len() {
                let q = mp.new_knot();
                mp.km(q).x_coord = n[i + 4];
                mp.km(q).y_coord = n[i + 5];
                q
            } else {
                h
            };
            let qk = mp.km(q);
            qk.left_x = n[i + 2];
            qk.left_y = n[i + 3];
            qk.left_type = EXPLICIT;
            mp.km(p).next = q;
            p = q;
            i += 6;
        }
        if !cycle {
            mp.km(p).next = h;
            mp.km(h).left_type = ENDPOINT;
            let pk = mp.km(p);
            pk.right_type = ENDPOINT;
            pk.right_x = pk.x_coord;
            pk.right_y = pk.y_coord;
            let hk = mp.km(h);
            hk.left_x = hk.x_coord;
            hk.left_y = hk.y_coord;
        }
        h
    }

    /// `makepen` of the polygon through the points of `s`.
    pub(crate) fn makepen(mp: &mut Mp, s: &str) -> KnotId {
        let v = numbers(s);
        let h = mp.new_knot();
        let mut p = h;
        for (i, xy) in v.chunks(2).enumerate() {
            if i > 0 {
                let q = mp.new_knot();
                mp.km(p).next = q;
                p = q;
            }
            let (x, y) = (num(mp, xy[0]), num(mp, xy[1]));
            let k = mp.km(p);
            k.x_coord = x;
            k.y_coord = y;
            k.left_type = EXPLICIT;
            k.right_type = EXPLICIT;
        }
        mp.km(p).next = h;
        mp.make_pen(h, true)
    }

    /// The lines of `s` without `>> `, line numbers, empty lines and the
    /// file's closing parenthesis.
    pub(crate) fn normalize(s: &str) -> Vec<String> {
        let s = s.trim_end();
        let s = s.strip_suffix(" )").unwrap_or(s);
        let mut out = Vec::new();
        for l in s.lines() {
            let l = l.strip_prefix(">> ").unwrap_or(l);
            let l = match l.find(" at line ") {
                Some(i) => {
                    let rest = &l[i + 9..];
                    let j = rest
                        .find(|c: char| !c.is_ascii_digit())
                        .unwrap_or(rest.len());
                    format!("{} at line 0{}", &l[..i], &rest[j..])
                }
                None => l.to_string(),
            };
            if !l.is_empty() {
                out.push(l);
            }
        }
        out
    }

    /// Compares the terminal output with the log `name`, after its first
    /// line.
    pub(crate) fn check(mp: &Mp, log: &str) {
        let log = log.split_once('\n').unwrap().1;
        let want = normalize(log);
        let got = normalize(&String::from_utf8_lossy(&mp.term_out));
        for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
            assert_eq!(g, w, "line {i}");
        }
        assert_eq!(got.len(), want.len(), "{got:#?}");
    }

    fn show_pair(mp: &mut Mp, x: Number, y: Number) {
        mp.print_nl("");
        mp.print_two(x, y);
    }

    fn corners(mp: &mut Mp, h: KnotId) {
        mp.pen_bbox(h);
        let (a, b) = (mp.bbmin, mp.bbmax);
        show_pair(mp, a[X_CODE], a[Y_CODE]);
        show_pair(mp, b[X_CODE], b[Y_CODE]);
    }

    fn offset(mp: &mut Mp, x: f64, y: f64, h: KnotId) {
        let (x, y) = (num(mp, x), num(mp, y));
        mp.find_offset(x, y, h);
        let (cx, cy) = (mp.cur_x, mp.cur_y);
        show_pair(mp, cx, cy);
    }

    /// `testdata/pens_t1.mp`.
    fn run_t1(mode: Mode, log: &str) {
        let mut mp = instance(mode);
        let mut q = Vec::new();
        for s in [
            "(0,0)--(1,0)--(2,0)--(2,0)--(2,2)--(1,1)--(0,2)--(0,0)--cycle",
            "(5,5)--(1,2)--(3,-1)--(6,0)--(4,3)--(2,2)--(0,0)--cycle",
            "(1,1)--(1,1)--cycle",
            "(0,0)--(4,0)--(2,0)--cycle",
            "(0,0)--(0,3)--(0,1)--(0,3)--cycle",
            "(1.3,0.7)--(-2.25,3)--(0.1,-4)--(3.33,1.5)--(-1,-1)--cycle",
        ] {
            let h = makepen(&mut mp, s);
            mp.print_pen(h, "", true);
            q.push(h);
        }
        let p = mp.copy_pen(q[1]);
        mp.make_path(p);
        mp.print_path(p, "", true);
        corners(&mut mp, q[1]);
        corners(&mut mp, q[5]);
        offset(&mut mp, -1.0, 2.0, q[5]);
        offset(&mut mp, 0.0, -1.0, q[5]);
        offset(&mut mp, 1.0, 0.0, q[5]);
        offset(&mut mp, -1.0, 0.0, q[0]);
        offset(&mut mp, 1.0, 0.0, q[0]);
        let three = num(&mp, 3.0);
        let c = mp.get_pen_circle(three);
        corners(&mut mp, c);
        offset(&mut mp, 0.001, 0.0002, c);
        offset(&mut mp, 400.0, -3000.0, c);
        check(&mp, log);
    }

    #[test]
    fn pens_scaled() {
        run_t1(Mode::Scaled, include_str!("testdata/pens_t1.mplog"));
    }

    #[test]
    fn pens_double() {
        run_t1(Mode::Double, include_str!("testdata/pens_t1d.mplog"));
    }

    #[test]
    fn pencircle_path() {
        // Observed with mpost 2.11: `show makepath (pencircle scaled 3)`.
        let mut mp = instance(Mode::Scaled);
        let three = num(&mp, 3.0);
        let c = mp.get_pen_circle(three);
        mp.pr_pen(c);
        mp.make_path(c);
        mp.print_nl("");
        mp.pr_path(c);
        let want = "pencircle transformed (0,0,3,0,0,3)
(1.5,0)..controls (1.5,0.39783) and (1.34196,0.77934)
 ..(1.06065,1.06065)..controls (0.77934,1.34196) and (0.39783,1.5)
 ..(0,1.5)..controls (-0.39783,1.5) and (-0.77934,1.34196)
 ..(-1.06065,1.06065)..controls (-1.34196,0.77934) and (-1.5,0.39783)
 ..(-1.5,0)..controls (-1.5,-0.39783) and (-1.34196,-0.77934)
 ..(-1.06065,-1.06065)..controls (-0.77934,-1.34196) and (-0.39783,-1.5)
 ..(0,-1.5)..controls (0.39783,-1.5) and (0.77934,-1.34196)
 ..(1.06065,-1.06065)..controls (1.34196,-0.77934) and (1.5,-0.39783)
 ..cycle";
        assert_eq!(String::from_utf8_lossy(&mp.term_out), want);
    }
}
