//! Knots and paths (`mp.w`, "Data structures for paths").
//!
//! A path is a cyclic list of knots in the instance's knot arena; a
//! non-cyclic path is a cycle whose first knot has `left_type == ENDPOINT`.
//! Before the control points are chosen, the `left_x`/`left_y` and
//! `right_x`/`right_y` fields hold the curl, given direction and tension
//! (`left_curl`, `left_given` and `left_tension` in `mp.w` are `left_x`,
//! `left_x` and `left_y`; the same for `right_`). Pens are knot lists
//! too, linked both ways with `prev`.

use crate::Mp;
use crate::codes::*;
use crate::number::Number;

/// A knot in the arena; [`KnotId::NULL`] is no knot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct KnotId(pub u32);

impl KnotId {
    /// No knot (`NULL`).
    pub const NULL: KnotId = KnotId(0);

    /// Whether this is [`KnotId::NULL`].
    pub(crate) fn is_null(self) -> bool {
        self.0 == 0
    }
}

/// A knot (`mp_knot_data`).
#[derive(Clone, Debug, Default)]
pub struct Knot {
    /// The coordinates of the knot.
    pub x_coord: Number,
    /// See [`Knot::x_coord`].
    pub y_coord: Number,
    /// The previous control point, or the curl/given angle (`left_curl`,
    /// `left_given`).
    pub left_x: Number,
    /// The previous control point, or the tension (`left_tension`).
    pub left_y: Number,
    /// The next control point, or the curl/given angle (`right_curl`,
    /// `right_given`).
    pub right_x: Number,
    /// The next control point, or the tension (`right_tension`).
    pub right_y: Number,
    /// The next knot.
    pub next: KnotId,
    /// How the path enters this knot ([`ENDPOINT`], [`EXPLICIT`], ...).
    pub left_type: u16,
    /// How the path leaves this knot.
    pub right_type: u16,
    /// The previous knot, in pens (`mp_prev_knot`).
    pub prev: KnotId,
    /// Temporary information, used when splitting (`mp_knot_info`).
    pub info: i32,
    /// [`PROGRAM_CODE`] or [`METAPOST_USER`].
    pub originator: u8,
}

/// `originator` of a knot made by the program.
pub const PROGRAM_CODE: u8 = 0;
/// `originator` of a knot from the user's path.
pub const METAPOST_USER: u8 = 1;

/// The most knots of all paths at once: some 175 MB, and as much again
/// twice over for choosing a path's control points (a figure has some
/// thousands).
pub(crate) const MAX_KNOTS: usize = 1 << 20;

/// The knot arena.
#[derive(Clone, Debug, Default)]
pub struct Knots {
    knots: Vec<Knot>,
    free: Vec<KnotId>,
}

impl Knots {
    /// An empty arena (index 0 is the null knot).
    pub(crate) fn new() -> Knots {
        Knots {
            knots: vec![Knot::default()],
            free: Vec::new(),
        }
    }

    fn alloc(&mut self, k: Knot) -> KnotId {
        if let Some(id) = self.free.pop() {
            self.knots[id.0 as usize] = k;
            id
        } else {
            // A subpath of a cycle with huge times goes round it that many
            // times (mpost runs out of memory there); the process this
            // instance runs in must not.
            if self.knots.len() >= MAX_KNOTS {
                crate::number::overflow("path size", MAX_KNOTS as i64);
            }
            self.knots.push(k);
            KnotId(self.knots.len() as u32 - 1)
        }
    }

    fn release(&mut self, id: KnotId) {
        if !id.is_null() {
            self.free.push(id);
        }
    }
}

impl std::ops::Index<KnotId> for Knots {
    type Output = Knot;
    fn index(&self, id: KnotId) -> &Knot {
        debug_assert!(!id.is_null(), "null knot");
        &self.knots[id.0 as usize]
    }
}

impl std::ops::IndexMut<KnotId> for Knots {
    fn index_mut(&mut self, id: KnotId) -> &mut Knot {
        debug_assert!(!id.is_null(), "null knot");
        &mut self.knots[id.0 as usize]
    }
}

impl Mp {
    /// The knot `p`.
    pub(crate) fn k(&self, p: KnotId) -> &Knot {
        &self.knots[p]
    }

    /// The knot `p`, to change.
    pub(crate) fn km(&mut self, p: KnotId) -> &mut Knot {
        &mut self.knots[p]
    }

    /// `mp_next_knot`.
    pub(crate) fn next_knot(&self, p: KnotId) -> KnotId {
        self.knots[p].next
    }

    /// `mp_new_knot`: a knot with zero numbers and types.
    pub(crate) fn new_knot(&mut self) -> KnotId {
        let z = self.math.zero();
        self.knots.alloc(Knot {
            x_coord: z,
            y_coord: z,
            left_x: z,
            left_y: z,
            right_x: z,
            right_y: z,
            ..Knot::default()
        })
    }

    /// `mp_copy_knot`: a copy of `p`, not linked.
    pub(crate) fn copy_knot(&mut self, p: KnotId) -> KnotId {
        let mut k = self.knots[p].clone();
        k.next = KnotId::NULL;
        self.knots.alloc(k)
    }

    /// `mp_copy_path`: a copy of the cyclic list `p`.
    pub(crate) fn copy_path(&mut self, p: KnotId) -> KnotId {
        if p.is_null() {
            return KnotId::NULL;
        }
        let q = self.copy_knot(p);
        let mut qq = q;
        let mut pp = self.next_knot(p);
        while pp != p {
            let c = self.copy_knot(pp);
            self.knots[qq].next = c;
            qq = c;
            pp = self.next_knot(pp);
        }
        self.knots[qq].next = q;
        q
    }

    /// `mp_htap_ypoc`: a copy of the reverse of path `p` (the first knot of
    /// the copy if `p` is a cycle, its last knot otherwise); sets
    /// `path_tail` to the last knot of `p`. All types are endpoint or
    /// explicit.
    pub(crate) fn htap_ypoc(&mut self, p: KnotId) -> KnotId {
        let q = self.new_knot();
        let mut qq = q;
        let mut pp = p;
        loop {
            let src = self.knots[pp].clone();
            let k = &mut self.knots[qq];
            k.right_type = src.left_type;
            k.left_type = src.right_type;
            k.x_coord = src.x_coord;
            k.y_coord = src.y_coord;
            k.right_x = src.left_x;
            k.right_y = src.left_y;
            k.left_x = src.right_x;
            k.left_y = src.right_y;
            k.originator = src.originator;
            if src.next == p {
                self.knots[q].next = qq;
                self.path_tail = pp;
                return q;
            }
            let rr = self.new_knot();
            self.knots[rr].next = qq;
            qq = rr;
            pp = src.next;
        }
    }

    /// `mp_toss_knot` (and `mp_free_knot`): frees one knot.
    pub(crate) fn toss_knot(&mut self, p: KnotId) {
        self.knots.release(p);
    }

    /// `mp_toss_knot_list`: frees a cyclic list of knots.
    pub(crate) fn toss_knot_list(&mut self, p: KnotId) {
        if p.is_null() {
            return;
        }
        let mut q = p;
        loop {
            let r = self.next_knot(q);
            self.toss_knot(q);
            q = r;
            if q == p {
                break;
            }
        }
    }

    /// `mp_pr_path`: prints a path in symbolic form.
    pub(crate) fn pr_path(&mut self, h: KnotId) {
        let mut p = h;
        loop {
            let mut q = self.next_knot(p);
            if p.is_null() || q.is_null() {
                self.print_nl("???");
                return;
            }
            let (px, py) = (self.knots[p].x_coord, self.knots[p].y_coord);
            self.print_two(px, py);
            let pk = self.knots[p].clone();
            'done1: {
                match pk.right_type {
                    ENDPOINT => {
                        if pk.left_type == OPEN {
                            self.print("{open?}");
                        }
                        if self.knots[q].left_type != ENDPOINT || q != h {
                            q = KnotId::NULL;
                        }
                        break 'done1;
                    }
                    EXPLICIT => {
                        self.print("..controls ");
                        self.print_two(pk.right_x, pk.right_y);
                        self.print(" and ");
                        if self.knots[q].left_type != EXPLICIT {
                            self.print("??");
                        } else {
                            let (lx, ly) = (self.knots[q].left_x, self.knots[q].left_y);
                            self.print_two(lx, ly);
                        }
                        break 'done1;
                    }
                    OPEN => {
                        if pk.left_type != EXPLICIT && pk.left_type != OPEN {
                            self.print("{open?}");
                        }
                    }
                    CURL | GIVEN => {
                        if pk.left_type == OPEN {
                            self.print("??");
                        }
                        if pk.right_type == CURL {
                            self.print("{curl ");
                            self.print_number(pk.right_x);
                        } else {
                            let (c, s) = self.math.sin_cos(pk.right_x);
                            self.print_char(b'{');
                            self.print_number(c);
                            self.print_char(b',');
                            self.print_number(s);
                        }
                        self.print_char(b'}');
                    }
                    _ => self.print("???"),
                }
                let qk = self.knots[q].clone();
                if qk.left_type <= EXPLICIT {
                    self.print("..control?");
                } else if !pk.right_y.equal(self.math.c.unity_t)
                    || !qk.left_y.equal(self.math.c.unity_t)
                {
                    self.print("..tension ");
                    if pk.right_y.negative() {
                        self.print("atleast");
                    }
                    self.print_number(pk.right_y.abs());
                    if !pk.right_y.equal(qk.left_y) {
                        self.print(" and ");
                        if qk.left_y.negative() {
                            self.print("atleast");
                        }
                        // `mp.w` prints p's left tension here.
                        self.print_number(pk.left_y.abs());
                    }
                }
            }
            p = q;
            if !p.is_null() && (p != h || self.knots[h].left_type != ENDPOINT) {
                self.print_nl(" ..");
                let pk = self.knots[p].clone();
                if pk.left_type == GIVEN {
                    let (c, s) = self.math.sin_cos(pk.left_x);
                    self.print_char(b'{');
                    self.print_number(c);
                    self.print_char(b',');
                    self.print_number(s);
                    self.print_char(b'}');
                } else if pk.left_type == CURL {
                    self.print("{curl ");
                    self.print_number(pk.left_x);
                    self.print_char(b'}');
                }
            }
            if p == h {
                break;
            }
        }
        if self.knots[h].left_type != ENDPOINT {
            self.print("cycle");
        }
    }

    /// `mp_print_path`: a path as a diagnostic.
    pub(crate) fn print_path(&mut self, h: KnotId, s: &str, nuline: bool) {
        self.print_diagnostic("Path", s, nuline);
        self.print_ln();
        self.pr_path(h);
        self.end_diagnostic(true);
    }
}
