//! Token lists, the data structures of variables, and saving and
//! restoring equivalents (`mp.w`, "Token lists", "Data structures for
//! variables", "Saving and restoring equivalents").

use crate::Mp;
use crate::codes::*;
use crate::mp::Internal;
use crate::node::{Data, Ext, NodeId};
use crate::number::Number;
use crate::sym::SymId;

/// `collective_subscript`: the attribute `[]`.
pub const COLLECTIVE_SUBSCRIPT: SymId = SymId::NULL;
/// The `hashloc` of `end_attr`, above every symbol.
pub const END_ATTR_HASHLOC: SymId = SymId(u32::MAX);

/// Character classes (`char_class`).
pub const DIGIT_CLASS: u8 = 0;
/// `.`
pub const PERIOD_CLASS: u8 = 1;
/// Spaces and nonstandard characters.
pub const SPACE_CLASS: u8 = 2;
/// `%`
pub const PERCENT_CLASS: u8 = 3;
/// `"`
pub const STRING_CLASS: u8 = 4;
/// `)`
pub const RIGHT_PAREN_CLASS: u8 = 8;
/// Letters and `_`.
pub const LETTER_CLASS: u8 = 9;
/// `[`
pub const LEFT_BRACKET_CLASS: u8 = 17;
/// `]`
pub const RIGHT_BRACKET_CLASS: u8 = 18;
/// Bad characters.
pub const INVALID_CLASS: u8 = 20;

/// Whether a class makes length-one tokens only (`isolated_classes`).
pub fn isolated_class(c: u8) -> bool {
    (5..=8).contains(&c)
}

/// Macro types (`mp_macro_info`), in the `sym_info` of the node that
/// ends a macro's parameter list.
pub const GENERAL_MACRO: i32 = 0;
/// A `primary` parameter.
pub const PRIMARY_MACRO: i32 = 1;
/// A `secondary` parameter.
pub const SECONDARY_MACRO: i32 = 2;
/// A `tertiary` parameter.
pub const TERTIARY_MACRO: i32 = 3;
/// An undelimited `expr` parameter.
pub const EXPR_MACRO: i32 = 4;
/// Undelimited `expr x of y` parameters.
pub const OF_MACRO: i32 = 5;
/// An undelimited `suffix` parameter.
pub const SUFFIX_MACRO: i32 = 6;
/// An undelimited `text` parameter.
pub const TEXT_MACRO: i32 = 7;
/// Used by the `expr` primitive.
pub const EXPR_PARAM: i32 = 8;
/// Used by the `suffix` primitive.
pub const SUFFIX_PARAM: i32 = 9;
/// Used by the `text` primitive.
pub const TEXT_PARAM: i32 = 10;

/// An item of the save stack (`mp_save_data`).
#[allow(missing_docs)] // fields as described on each variant
#[derive(Clone, Debug)]
pub enum SaveItem {
    /// A group boundary (type 0).
    Boundary,
    /// A symbol's former equivalent (`mp_normal_sym`): `eq_type` and the
    /// value data (`equiv`, `equiv_node`, `equiv_sym`).
    Variable {
        sym: SymId,
        eq_type: u16,
        data: Data,
    },
    /// An internal's former value (`mp_internal_sym`).
    Internal { q: usize, value: Internal },
}

impl Mp {
    /// `mp_new_num_tok`: a numeric token.
    pub(crate) fn new_num_tok(&mut self, v: Number) -> NodeId {
        let p = self.get_token_node();
        self.set_value_number(p, v);
        self.set_ty(p, KNOWN);
        self.set_name_type(p, TOKEN);
        p
    }

    /// `mp_flush_token_list`.
    pub(crate) fn flush_token_list(&mut self, mut p: NodeId) {
        while !p.is_null() {
            let q = p;
            p = self.link(p);
            if self.ty(q) == SYMBOL_NODE {
                self.free_symbolic_node(q);
            } else {
                match self.ty(q) {
                    VACUOUS | BOOLEAN_TYPE | KNOWN | STRING_TYPE => {}
                    UNKNOWN_BOOLEAN | UNKNOWN_STRING | UNKNOWN_PEN | UNKNOWN_PICTURE
                    | UNKNOWN_PATH | PEN_TYPE | PATH_TYPE | PICTURE_TYPE | PAIR_TYPE
                    | COLOR_TYPE | CMYKCOLOR_TYPE | TRANSFORM_TYPE | DEPENDENT
                    | PROTO_DEPENDENT | INDEPENDENT => self.recycle_value(q),
                    _ => self.confusion("token"),
                }
                self.free_token_node(q);
            }
        }
    }

    /// `set_trick_count`.
    pub(crate) fn set_trick_count(&mut self) {
        self.first_count = self.tally;
        self.trick_count = self.tally + 1 + self.error_line - self.half_error_line;
        if self.trick_count < self.error_line {
            self.trick_count = self.error_line;
        }
    }

    /// `mp_show_token_list`: prints token list `p`, at most `l`
    /// characters, starting from tally `null_tally`; `q` marks where the
    /// second line of an error context begins.
    pub(crate) fn show_token_list(&mut self, mut p: NodeId, q: NodeId, l: i32, null_tally: i32) {
        let mut cclass = PERCENT_CLASS;
        self.tally = null_tally;
        while !p.is_null() && self.tally < l {
            if p == q {
                self.set_trick_count();
            }
            let mut c = LETTER_CLASS;
            if self.ty(p) != SYMBOL_NODE {
                if self.name_type(p) == TOKEN {
                    if self.ty(p) == KNOWN {
                        if cclass == DIGIT_CLASS {
                            self.print_char(b' ');
                        }
                        let v = self.value_number(p);
                        if v.negative() {
                            if cclass == LEFT_BRACKET_CLASS {
                                self.print_char(b' ');
                            }
                            self.print_char(b'[');
                            self.print_number(v);
                            self.print_char(b']');
                            c = RIGHT_BRACKET_CLASS;
                        } else {
                            self.print_number(v);
                            c = DIGIT_CLASS;
                        }
                    } else if self.ty(p) != STRING_TYPE {
                        self.print(" BAD");
                    } else {
                        self.print_char(b'"');
                        let s = self.value_str(p).unwrap_or_else(|| (&[][..]).into());
                        self.print_str(&s);
                        self.print_char(b'"');
                        c = STRING_CLASS;
                    }
                } else if self.name_type(p) != CAPSULE
                    || self.ty(p) < VACUOUS
                    || self.ty(p) > INDEPENDENT
                {
                    self.print(" BAD");
                } else {
                    self.print_capsule(p);
                    c = RIGHT_PAREN_CLASS;
                }
            } else {
                let nt = self.name_type(p);
                if nt == EXPR_SYM || nt == SUFFIX_SYM || nt == TEXT_SYM {
                    let r = self.indep_value(p);
                    self.print(match nt {
                        EXPR_SYM => "(EXPR",
                        SUFFIX_SYM => "(SUFFIX",
                        _ => "(TEXT",
                    });
                    self.print_int(r as i64);
                    self.print_char(b')');
                    c = RIGHT_PAREN_CLASS;
                } else {
                    let sr = self.value_sym(p);
                    if sr == COLLECTIVE_SUBSCRIPT {
                        if cclass == LEFT_BRACKET_CLASS {
                            self.print_char(b' ');
                        }
                        self.print("[]");
                        c = RIGHT_BRACKET_CLASS;
                    } else {
                        let rr = self.syms[sr].text.clone();
                        if rr.is_empty() {
                            self.print(" NONEXISTENT");
                        } else {
                            c = self.char_class[rr[0] as usize];
                            if c == cclass {
                                if c == LETTER_CLASS {
                                    self.print_char(b'.');
                                } else if !isolated_class(c) {
                                    self.print_char(b' ');
                                }
                            }
                            self.print_str(&rr);
                        }
                    }
                }
            }
            cclass = c;
            p = self.link(p);
        }
        if !p.is_null() {
            self.print(" ETC.");
        }
    }

    /// `mp_print_capsule`.
    pub(crate) fn print_capsule(&mut self, p: NodeId) {
        self.print_char(b'(');
        self.print_exp(p, 0);
        self.print_char(b')');
    }

    /// `ref_count` of a macro definition or picture header.
    pub(crate) fn ref_count(&self, p: NodeId) -> i32 {
        self.indep_value(p)
    }

    /// `add_mac_ref`.
    pub(crate) fn add_mac_ref(&mut self, p: NodeId) {
        let r = self.ref_count(p);
        self.set_indep_value(p, r + 1);
    }

    /// `mp_delete_mac_ref`.
    pub(crate) fn delete_mac_ref(&mut self, p: NodeId) {
        if self.ref_count(p) == 0 {
            self.flush_token_list(p);
        } else {
            let r = self.ref_count(p);
            self.set_indep_value(p, r - 1);
        }
    }

    /// `mp_show_macro`: displays a macro, given its reference count node.
    pub(crate) fn show_macro(&mut self, p: NodeId, q: NodeId, mut l: i32) {
        let mut p = self.link(p);
        while self.name_type(p) != MACRO_SYM {
            let r = self.link(p);
            self.set_link(p, NodeId::NULL);
            self.show_token_list(p, NodeId::NULL, l, 0);
            self.set_link(p, r);
            p = r;
            if l > 0 {
                l -= self.tally;
            } else {
                return;
            }
        }
        self.tally = 0;
        match self.indep_value(p) {
            GENERAL_MACRO => self.print("->"),
            PRIMARY_MACRO | SECONDARY_MACRO | TERTIARY_MACRO => {
                self.print_char(b'<');
                let m = self.indep_value(p);
                self.print_cmd_mod(PARAM_TYPE as i32, m);
                self.print(">->");
            }
            EXPR_MACRO => self.print("<expr>->"),
            OF_MACRO => self.print("<expr>of<primary>->"),
            SUFFIX_MACRO => self.print("<suffix>->"),
            TEXT_MACRO => self.print("<text>->"),
            _ => {}
        }
        let r = self.link(p);
        let t = self.tally;
        self.show_token_list(r, q, l - t, 0);
    }

    // ------------------------------------------------------------------
    // Variables.

    /// `mp_get_attr_node`.
    pub(crate) fn get_attr_node(&mut self) -> NodeId {
        let p = self.get_value_node();
        self.set_ty(p, ATTR_NODE_TYPE);
        p
    }

    /// `mp_get_subscr_node`.
    pub(crate) fn get_subscr_node(&mut self) -> NodeId {
        let p = self.get_value_node();
        self.set_ty(p, SUBSCR_NODE_TYPE);
        p
    }

    /// A big node (pair, transform, color, cmykcolor) of node type `t`.
    fn get_big_node(&mut self, t: u16) -> NodeId {
        self.new_node(t, 0, Ext::Parts([NodeId::NULL; 6]))
    }

    /// `mp_get_pair_node`.
    pub(crate) fn get_pair_node(&mut self) -> NodeId {
        self.get_big_node(PAIR_NODE_TYPE)
    }

    /// `mp_get_transform_node`.
    pub(crate) fn get_transform_node(&mut self) -> NodeId {
        self.get_big_node(TRANSFORM_NODE_TYPE)
    }

    /// `mp_get_color_node`.
    pub(crate) fn get_color_node(&mut self) -> NodeId {
        self.get_big_node(COLOR_NODE_TYPE)
    }

    /// `mp_get_cmykcolor_node`.
    pub(crate) fn get_cmykcolor_node(&mut self) -> NodeId {
        self.get_big_node(CMYKCOLOR_NODE_TYPE)
    }

    /// Fills the big node of `p` with independent parts, from the last to
    /// the first as `mp.w` does: `parts` are (index, name type).
    fn init_big_node(&mut self, p: NodeId, ty: u16, q: NodeId, parts: &[(usize, u16)]) {
        self.set_ty(p, ty);
        for &(i, sector) in parts.iter().rev() {
            let r = self.get_value_node();
            self.set_part(q, i, r);
            self.new_indep(r);
            self.set_name_type(r, sector);
            self.set_link(r, p);
        }
        self.set_value_node(p, q);
    }

    /// `mp_init_pair_node`.
    pub(crate) fn init_pair_node(&mut self, p: NodeId) {
        let q = self.get_pair_node();
        self.init_big_node(p, PAIR_TYPE, q, &[(0, X_PART_SECTOR), (1, Y_PART_SECTOR)]);
    }

    /// `mp_init_transform_node`.
    pub(crate) fn init_transform_node(&mut self, p: NodeId) {
        let q = self.get_transform_node();
        // mp.w names the parts tx, ty (x and y sectors), xx, yx, xy, yy, and
        // creates them yy, yx, xy, xx, ty, tx.
        self.init_big_node(
            p,
            TRANSFORM_TYPE,
            q,
            &[
                (0, X_PART_SECTOR),
                (1, Y_PART_SECTOR),
                (2, XX_PART_SECTOR),
                (4, XY_PART_SECTOR),
                (3, YX_PART_SECTOR),
                (5, YY_PART_SECTOR),
            ],
        );
    }

    /// `mp_init_color_node`.
    pub(crate) fn init_color_node(&mut self, p: NodeId) {
        let q = self.get_color_node();
        self.init_big_node(
            p,
            COLOR_TYPE,
            q,
            &[
                (0, RED_PART_SECTOR),
                (1, GREEN_PART_SECTOR),
                (2, BLUE_PART_SECTOR),
            ],
        );
    }

    /// `mp_init_cmykcolor_node`.
    pub(crate) fn init_cmykcolor_node(&mut self, p: NodeId) {
        let q = self.get_cmykcolor_node();
        self.init_big_node(
            p,
            CMYKCOLOR_TYPE,
            q,
            &[
                (0, CYAN_PART_SECTOR),
                (1, MAGENTA_PART_SECTOR),
                (2, YELLOW_PART_SECTOR),
                (3, BLACK_PART_SECTOR),
            ],
        );
    }

    /// `mp_id_transform`: a capsule for the identity transformation.
    pub(crate) fn id_transform(&mut self) -> NodeId {
        let p = self.get_value_node();
        self.set_name_type(p, CAPSULE);
        let z = self.math.zero();
        self.set_value_number(p, z);
        self.init_transform_node(p);
        let q = self.value_node(p);
        let unity = self.math.c.unity_t;
        // tx, ty, xy, yx are 0; xx and yy are 1.
        for (i, v) in [(0, z), (1, z), (4, z), (3, z), (2, unity), (5, unity)] {
            let r = self.part(q, i);
            self.set_ty(r, KNOWN);
            self.set_value_number(r, v);
        }
        p
    }

    /// `mp_new_root`: the root node of variable `x`.
    pub(crate) fn new_root(&mut self, x: SymId) {
        let p = self.get_value_node();
        self.set_ty(p, UNDEFINED);
        self.set_name_type(p, ROOT);
        self.set_value_sym(p, x);
        self.set_equiv_node(x, p);
    }

    /// `mp_print_variable_name`: the full name of a variable.
    pub(crate) fn print_variable_name(&mut self, mut p: NodeId) {
        while self.name_type(p) >= X_PART_SECTOR {
            let s = match self.name_type(p) {
                X_PART_SECTOR => "xpart ",
                Y_PART_SECTOR => "ypart ",
                XX_PART_SECTOR => "xxpart ",
                XY_PART_SECTOR => "xypart ",
                YX_PART_SECTOR => "yxpart ",
                YY_PART_SECTOR => "yypart ",
                RED_PART_SECTOR => "redpart ",
                GREEN_PART_SECTOR => "greenpart ",
                BLUE_PART_SECTOR => "bluepart ",
                CYAN_PART_SECTOR => "cyanpart ",
                MAGENTA_PART_SECTOR => "magentapart ",
                YELLOW_PART_SECTOR => "yellowpart ",
                BLACK_PART_SECTOR => "blackpart ",
                GREY_PART_SECTOR => "greypart ",
                CAPSULE => {
                    // `%CAPSULE%p` with the node's address.
                    self.print(&format!("%CAPSULE{}", p.0));
                    return;
                }
                _ => "",
            };
            self.print(s);
            p = self.link(p);
        }
        let mut q = NodeId::NULL;
        while self.name_type(p) > SAVED_ROOT {
            let found_structured_root = self.name_type(p) == STRUCTURED_ROOT;
            if self.name_type(p) == SUBSCR {
                let s = self.subscript(p);
                let r = self.new_num_tok(s);
                loop {
                    p = self.link(p);
                    if self.name_type(p) == ATTR {
                        break;
                    }
                }
                self.set_link(r, q);
                q = r;
            } else if found_structured_root {
                p = self.link(p);
            } else {
                if self.name_type(p) != ATTR {
                    self.confusion("var");
                }
                let r = self.get_symbolic_node();
                let h = self.hashloc(p);
                self.set_value_sym(r, h);
                self.set_link(r, q);
                q = r;
            }
            p = self.parent(p);
        }
        let r = self.get_symbolic_node();
        let s = self.value_sym(p);
        self.set_value_sym(r, s);
        self.set_link(r, q);
        if self.name_type(p) == SAVED_ROOT {
            self.print("(SAVED)");
        }
        let t = self.tally;
        self.show_token_list(r, NodeId::NULL, i32::MAX, t);
        self.flush_token_list(r);
    }

    /// `mp_interesting`: whether a variable is not in a capsule, or the
    /// user traces capsules.
    pub(crate) fn interesting(&mut self, p: NodeId) -> bool {
        if self.internal_value(TRACING_CAPSULES).positive() {
            return true;
        }
        let mut t = self.name_type(p);
        if t >= X_PART_SECTOR && t != CAPSULE {
            let tt = self.value_node(self.link(p));
            let i = match t {
                X_PART_SECTOR => Some(0),
                Y_PART_SECTOR => Some(1),
                XX_PART_SECTOR => Some(2),
                XY_PART_SECTOR => Some(4),
                YX_PART_SECTOR => Some(3),
                YY_PART_SECTOR => Some(5),
                RED_PART_SECTOR | GREY_PART_SECTOR => Some(0),
                GREEN_PART_SECTOR => Some(1),
                BLUE_PART_SECTOR => Some(2),
                CYAN_PART_SECTOR => Some(0),
                MAGENTA_PART_SECTOR => Some(1),
                YELLOW_PART_SECTOR => Some(2),
                BLACK_PART_SECTOR => Some(3),
                _ => None,
            };
            if let Some(i) = i {
                t = self.name_type(self.part(tt, i));
            }
        }
        t != CAPSULE
    }

    /// `mp_new_structure`: replaces an unstructured variable by a
    /// structured one that can grow, and returns the node that took `p`'s
    /// place.
    pub(crate) fn new_structure(&mut self, p: NodeId) -> NodeId {
        let r;
        match self.name_type(p) {
            ROOT => {
                let qq = self.value_sym(p);
                r = self.get_value_node();
                self.set_equiv_node(qq, r);
            }
            SUBSCR => {
                let mut q = p;
                loop {
                    q = self.link(q);
                    if self.name_type(q) == ATTR {
                        break;
                    }
                }
                q = self.parent(q);
                let mut rr = self.temp_head;
                let h = self.subscr_head(q);
                self.set_link(rr, h);
                let mut q_new;
                loop {
                    q_new = rr;
                    rr = self.link(rr);
                    if rr == p {
                        break;
                    }
                }
                r = self.get_subscr_node();
                if q_new == self.temp_head {
                    self.set_subscr_head(q, r);
                } else {
                    self.set_link(q_new, r);
                }
                let s = self.subscript(p);
                self.set_subscript(r, s);
            }
            ATTR => {
                let mut q = self.parent(p);
                let mut rr = self.attr_head(q);
                loop {
                    q = rr;
                    rr = self.link(rr);
                    if rr == p {
                        break;
                    }
                }
                let n = self.get_attr_node();
                r = n;
                self.set_link(q, n);
                let h = self.hashloc(p);
                self.set_hashloc(n, h);
                let par = self.parent(p);
                self.set_parent(n, par);
                if h == COLLECTIVE_SUBSCRIPT {
                    let mut q = self.temp_head;
                    let sh = self.subscr_head(par);
                    self.set_link(q, sh);
                    while self.link(q) != p {
                        q = self.link(q);
                    }
                    if q == self.temp_head {
                        self.set_subscr_head(par, n);
                    } else {
                        self.set_link(q, n);
                    }
                }
            }
            _ => self.confusion("struct"),
        }
        let l = self.link(p);
        self.set_link(r, l);
        let s = self.value_sym(p);
        self.set_value_sym(r, s);
        self.set_ty(r, STRUCTURED);
        let nt = self.name_type(p);
        self.set_name_type(r, nt);
        self.set_attr_head(r, p);
        self.set_name_type(p, STRUCTURED_ROOT);
        let qqr = self.get_attr_node();
        self.set_link(p, qqr);
        self.set_subscr_head(r, qqr);
        self.set_parent(qqr, r);
        self.set_ty(qqr, UNDEFINED);
        self.set_name_type(qqr, ATTR);
        let e = self.end_attr;
        self.set_link(qqr, e);
        self.set_hashloc(qqr, COLLECTIVE_SUBSCRIPT);
        r
    }

    /// `mp_find_variable`: the value node of the variable named by the
    /// suffix list `t`, made if needed; `NULL` if a macro is in the way or
    /// `t` doesn't start with a tag.
    pub(crate) fn find_variable(&mut self, t: NodeId) -> NodeId {
        let p_sym = self.value_sym(t);
        let mut t = self.link(t);
        if self.eq_type(p_sym) % OUTER_TAG != TAG_TOKEN {
            return NodeId::NULL;
        }
        if self.equiv_node(p_sym).is_null() {
            self.new_root(p_sym);
        }
        let mut p = self.equiv_node(p_sym);
        let mut pp = p;
        while !t.is_null() {
            if self.ty(pp) != STRUCTURED {
                if self.ty(pp) > STRUCTURED {
                    return NodeId::NULL;
                }
                let ss = self.new_structure(pp);
                if p == pp {
                    p = ss;
                }
                pp = ss;
            }
            if self.ty(p) != STRUCTURED {
                p = self.new_structure(p);
            }
            if self.ty(t) != SYMBOL_NODE {
                let nn = self.value_number(t);
                pp = self.link(self.attr_head(pp));
                let q = self.link(self.attr_head(p));
                let save_subscript = self.subscript(q);
                let inf = self.math.c.inf_t;
                self.set_subscript(q, inf);
                let mut s = self.temp_head;
                let h = self.subscr_head(p);
                self.set_link(s, h);
                let mut r;
                // The collective subscript `q` ends the search: a
                // subscript equal to its sentinel value (the largest
                // number) is a subscript of its own, not `[]`, and one
                // beyond it (an infinity of the double system) does not
                // run past the list (in mpost, `x[32767.99998]` is `x[]`,
                // and an equation on it, or on `x[a]` with `a` infinite,
                // ends in a crash).
                loop {
                    r = s;
                    s = self.link(s);
                    if s == q || !nn.greater(self.subscript(s)) {
                        break;
                    }
                }
                if s != q && nn.equal(self.subscript(s)) {
                    p = s;
                } else {
                    let p1 = self.get_subscr_node();
                    if r == self.temp_head {
                        self.set_subscr_head(p, p1);
                    } else {
                        self.set_link(r, p1);
                    }
                    self.set_link(p1, s);
                    self.set_subscript(p1, nn);
                    self.set_name_type(p1, SUBSCR);
                    self.set_ty(p1, UNDEFINED);
                    p = p1;
                }
                self.set_subscript(q, save_subscript);
            } else {
                let nn1 = self.value_sym(t);
                let mut ss = self.attr_head(pp);
                let mut rr;
                loop {
                    rr = ss;
                    ss = self.link(ss);
                    if nn1 <= self.hashloc(ss) {
                        break;
                    }
                }
                if nn1 < self.hashloc(ss) {
                    let qq = self.get_attr_node();
                    self.set_link(rr, qq);
                    self.set_link(qq, ss);
                    self.set_hashloc(qq, nn1);
                    self.set_name_type(qq, ATTR);
                    self.set_ty(qq, UNDEFINED);
                    self.set_parent(qq, pp);
                    ss = qq;
                }
                if p == pp {
                    p = ss;
                    pp = ss;
                } else {
                    pp = ss;
                    let mut s = self.attr_head(p);
                    let mut r;
                    loop {
                        r = s;
                        s = self.link(s);
                        if nn1 <= self.hashloc(s) {
                            break;
                        }
                    }
                    if nn1 == self.hashloc(s) {
                        p = s;
                    } else {
                        let q = self.get_attr_node();
                        self.set_link(r, q);
                        self.set_link(q, s);
                        self.set_hashloc(q, nn1);
                        self.set_name_type(q, ATTR);
                        self.set_ty(q, UNDEFINED);
                        self.set_parent(q, p);
                        p = q;
                    }
                }
            }
            t = self.link(t);
        }
        if self.ty(pp) >= STRUCTURED {
            if self.ty(pp) == STRUCTURED {
                pp = self.attr_head(pp);
            } else {
                return NodeId::NULL;
            }
        }
        if self.ty(p) == STRUCTURED {
            p = self.attr_head(p);
        }
        if self.ty(p) == UNDEFINED {
            let z = self.math.zero();
            if self.ty(pp) == UNDEFINED {
                self.set_ty(pp, NUMERIC_TYPE);
                self.set_value_number(pp, z);
            }
            let t = self.ty(pp);
            self.set_ty(p, t);
            self.set_value_number(p, z);
        }
        p
    }

    /// `mp_flush_variable`: frees the parts of variable `p` matching the
    /// suffixes `t` (collective subscripts match every subscript).
    pub(crate) fn flush_variable(&mut self, mut p: NodeId, mut t: NodeId, discard_suffixes: bool) {
        let mut r = NodeId::NULL;
        while !t.is_null() {
            if self.ty(p) != STRUCTURED {
                return;
            }
            let n = self.value_sym(t);
            t = self.link(t);
            if n == COLLECTIVE_SUBSCRIPT {
                let mut q = self.subscr_head(p);
                while self.name_type(q) == SUBSCR {
                    self.flush_variable(q, t, discard_suffixes);
                    if t.is_null() {
                        if self.ty(q) == STRUCTURED {
                            r = q;
                        } else {
                            let l = self.link(q);
                            if r.is_null() {
                                self.set_subscr_head(p, l);
                            } else {
                                self.set_link(r, l);
                            }
                            self.free_value_node(q);
                        }
                    } else {
                        r = q;
                    }
                    q = if r.is_null() {
                        self.subscr_head(p)
                    } else {
                        self.link(r)
                    };
                }
            }
            p = self.attr_head(p);
            loop {
                p = self.link(p);
                if self.hashloc(p) >= n {
                    break;
                }
            }
            if self.hashloc(p) != n {
                return;
            }
        }
        if discard_suffixes {
            self.flush_below_variable(p);
        } else {
            if self.ty(p) == STRUCTURED {
                p = self.attr_head(p);
            }
            self.recycle_value(p);
        }
    }

    /// `mp_flush_below_variable`: frees all but `p`, which becomes
    /// undefined.
    pub(crate) fn flush_below_variable(&mut self, p: NodeId) {
        if self.ty(p) != STRUCTURED {
            self.recycle_value(p);
        } else {
            let mut q = self.subscr_head(p);
            while self.name_type(q) == SUBSCR {
                self.flush_below_variable(q);
                let r = q;
                q = self.link(q);
                self.free_value_node(r);
            }
            let r = self.attr_head(p);
            let mut q = self.link(r);
            self.recycle_value(r);
            self.free_value_node(r);
            loop {
                self.flush_below_variable(q);
                let r = q;
                q = self.link(q);
                self.free_value_node(r);
                if q == self.end_attr {
                    break;
                }
            }
            self.set_ty(p, UNDEFINED);
        }
    }

    /// `mp_und_type`: the undefined type matching the type of `p`.
    pub(crate) fn und_type(&self, p: NodeId) -> u16 {
        match self.ty(p) {
            VACUOUS => UNDEFINED,
            BOOLEAN_TYPE | UNKNOWN_BOOLEAN => UNKNOWN_BOOLEAN,
            STRING_TYPE | UNKNOWN_STRING => UNKNOWN_STRING,
            PEN_TYPE | UNKNOWN_PEN => UNKNOWN_PEN,
            PATH_TYPE | UNKNOWN_PATH => UNKNOWN_PATH,
            PICTURE_TYPE | UNKNOWN_PICTURE => UNKNOWN_PICTURE,
            TRANSFORM_TYPE | COLOR_TYPE | CMYKCOLOR_TYPE | PAIR_TYPE | NUMERIC_TYPE => self.ty(p),
            KNOWN | DEPENDENT | PROTO_DEPENDENT | INDEPENDENT => NUMERIC_TYPE,
            _ => 0,
        }
    }

    /// `mp_clear_symbol`: removes the variable or macro attached to `p`
    /// (saves it instead if `saving`).
    pub(crate) fn clear_symbol(&mut self, p: SymId, saving: bool) {
        let q = self.equiv_node(p);
        match self.eq_type(p) % OUTER_TAG {
            DEFINED_MACRO
            | SECONDARY_PRIMARY_MACRO
            | TERTIARY_SECONDARY_MACRO
            | EXPRESSION_TERTIARY_MACRO => {
                if !saving {
                    self.delete_mac_ref(q);
                }
            }
            TAG_TOKEN => {
                if !q.is_null() {
                    if saving {
                        self.set_name_type(q, SAVED_ROOT);
                    } else {
                        self.flush_below_variable(q);
                        self.free_value_node(q);
                    }
                }
            }
            _ => {}
        }
        let fu = self.frozen_undefined;
        let (ty, serial) = (self.syms[fu].ty, self.syms[fu].data.indep.serial);
        self.set_equiv(p, serial);
        self.set_eq_type(p, ty);
    }

    // ------------------------------------------------------------------
    // Saving and restoring.

    /// `mp_save_boundary`.
    pub(crate) fn save_boundary(&mut self) {
        self.save_stack.push(SaveItem::Boundary);
    }

    /// `mp_save_variable`: saves symbol `q` and makes it brand new.
    pub(crate) fn save_variable(&mut self, q: SymId) {
        if !self.save_stack.is_empty() {
            let item = SaveItem::Variable {
                sym: q,
                eq_type: self.eq_type(q),
                data: self.syms[q].data.clone(),
            };
            self.save_stack.push(item);
        }
        let saving = !self.save_stack.is_empty();
        self.clear_symbol(q, saving);
    }

    fn unsave_variable(&mut self, sym: SymId, eq_type: u16, data: Data) {
        if self.internal_value(TRACING_RESTORES).positive() {
            self.begin_diagnostic();
            self.print_nl("{restoring ");
            let t = self.syms[sym].text.clone();
            self.print_str(&t);
            self.print_char(b'}');
            self.end_diagnostic(false);
        }
        self.clear_symbol(sym, false);
        self.set_eq_type(sym, eq_type);
        let node = data.node;
        self.syms[sym].data = data;
        if eq_type % OUTER_TAG == TAG_TOKEN && !node.is_null() {
            self.set_name_type(node, ROOT);
        }
    }

    /// `mp_save_internal`: saves internal `q`.
    pub(crate) fn save_internal(&mut self, q: usize) {
        if !self.save_stack.is_empty() {
            let value = self.internal[q].clone();
            self.save_stack.push(SaveItem::Internal { q, value });
        }
    }

    fn unsave_internal(&mut self, q: usize, saved: Internal) {
        if self.internal_value(TRACING_RESTORES).positive() {
            self.begin_diagnostic();
            self.print_nl("{restoring ");
            let name = self.internal[q].name.clone();
            self.print_str(&name);
            self.print_char(b'=');
            if self.internal[q].ty == KNOWN {
                self.print_number(saved.n);
            } else if self.internal[q].ty == STRING_TYPE {
                let s = saved.s.clone().unwrap_or_else(|| (&[][..]).into());
                self.print_str(&s);
            } else {
                self.confusion("internal_restore");
            }
            self.print_char(b'}');
            self.end_diagnostic(false);
        }
        self.internal[q] = saved;
    }

    /// `mp_unsave`: restores everything saved since the last boundary.
    pub(crate) fn unsave(&mut self) {
        while let Some(item) = self.save_stack.pop() {
            match item {
                SaveItem::Boundary => return,
                SaveItem::Internal { q, value } => self.unsave_internal(q, value),
                SaveItem::Variable { sym, eq_type, data } => {
                    self.unsave_variable(sym, eq_type, data)
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Symbols' equivalents.

    /// `eq_type`.
    pub(crate) fn eq_type(&self, s: SymId) -> u16 {
        self.syms[s].ty
    }

    /// `set_eq_type`.
    pub(crate) fn set_eq_type(&mut self, s: SymId, t: u16) {
        self.syms[s].ty = t;
    }

    /// `equiv`.
    pub(crate) fn equiv(&self, s: SymId) -> i32 {
        self.syms[s].data.indep.serial
    }

    /// `set_equiv`: an integer equivalent (no node).
    pub(crate) fn set_equiv(&mut self, s: SymId, v: i32) {
        self.syms[s].data.node = NodeId::NULL;
        self.syms[s].data.indep.serial = v;
    }

    /// `equiv_node`.
    pub(crate) fn equiv_node(&self, s: SymId) -> NodeId {
        self.syms[s].data.node
    }

    /// `set_equiv_node`.
    pub(crate) fn set_equiv_node(&mut self, s: SymId, p: NodeId) {
        self.syms[s].data.node = p;
        self.syms[s].data.indep.serial = 0;
    }

    /// `equiv_sym`.
    pub(crate) fn equiv_sym(&self, s: SymId) -> SymId {
        self.syms[s].data.sym
    }

    /// `set_equiv_sym`.
    pub(crate) fn set_equiv_sym(&mut self, s: SymId, v: SymId) {
        self.syms[s].data.node = NodeId::NULL;
        self.syms[s].data.sym = v;
        self.syms[s].data.indep.serial = 0;
    }

    /// `text` of a symbol.
    pub(crate) fn text(&self, s: SymId) -> Vec<u8> {
        self.syms[s].text.clone()
    }
}
