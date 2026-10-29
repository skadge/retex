//! Parsing expressions (`mp.w`, "Parsing primary expressions", "Parsing
//! secondary and higher expressions").

use crate::Mp;
use crate::codes::*;
use crate::knot::{KnotId, METAPOST_USER};
use crate::node::NodeId;
use crate::number::Number;
use crate::sym::SymId;
use crate::values::is_unknown_type;

/// `mp_min_primary_command`.
const MIN_PRIMARY_COMMAND: u16 = TYPE_NAME;
/// `mp_max_primary_command`.
const MAX_PRIMARY_COMMAND: u16 = PLUS_OR_MINUS;
/// `mp_min_suffix_token`.
const MIN_SUFFIX_TOKEN: u16 = INTERNAL_QUANTITY;
/// `mp_max_suffix_token`.
const MAX_SUFFIX_TOKEN: u16 = NUMERIC_TOKEN;
/// `mp_min_tertiary_command`.
const MIN_TERTIARY_COMMAND: u16 = PLUS_OR_MINUS;
/// `mp_max_tertiary_command`.
const MAX_TERTIARY_COMMAND: u16 = TERTIARY_BINARY;
/// `mp_min_expression_command`.
pub const MIN_EXPRESSION_COMMAND: u16 = LEFT_BRACE;
/// `mp_max_expression_command`.
const MAX_EXPRESSION_COMMAND: u16 = EQUALS;
/// `mp_min_secondary_command`.
const MIN_SECONDARY_COMMAND: u16 = AND_COMMAND;
/// `mp_max_secondary_command`.
const MAX_SECONDARY_COMMAND: u16 = SECONDARY_BINARY;

const KNOWN_X_HELP: &[&str] = &[
    "I need a `known' x value for this part of the path.",
    "The value I found (see above) was no good;",
    "so I'll try to keep going by using zero instead.",
    "(Chapter 27 of The METAFONTbook explains that",
    "you might want to type `I ???' now.)",
];
const KNOWN_Y_HELP: &[&str] = &[
    "I need a `known' y value for this part of the path.",
    "The value I found (see above) was no good;",
    "so I'll try to keep going by using zero instead.",
    "(Chapter 27 of The METAFONTbook explains that",
    "you might want to type `I ???' now.)",
];

impl Mp {
    /// Flushes the current expression for a zero after an error.
    fn flush_to_zero(&mut self) {
        let v = self.new_value();
        self.flush_cur_exp(v);
    }

    /// `mp_scan_primary`.
    pub fn scan_primary(&mut self) {
        let my_var_flag = self.var_flag;
        self.var_flag = 0;
        'restart: loop {
            self.check_arith();
            let done: bool;
            match self.cur_cmd {
                LEFT_DELIMITER => {
                    self.scan_delimited_primary();
                    done = false;
                }
                BEGIN_GROUP => {
                    let group_line = self.true_line();
                    if self.internal_value(TRACING_COMMANDS).positive() {
                        self.show_cur_cmd_mod();
                    }
                    self.save_boundary();
                    loop {
                        self.do_statement();
                        if self.cur_cmd != SEMICOLON {
                            break;
                        }
                    }
                    if self.cur_cmd != END_GROUP {
                        let msg = format!("A group begun on line {group_line} never ended");
                        self.back_error(
                            &msg,
                            &[
                                "I saw a `begingroup' back there that hasn't been matched",
                                "by `endgroup'. So I've inserted `endgroup' now.",
                            ],
                            true,
                        );
                        self.cur_cmd = END_GROUP;
                    }
                    self.unsave();
                    if self.internal_value(TRACING_COMMANDS).positive() {
                        self.show_cur_cmd_mod();
                    }
                    done = false;
                }
                STRING_TOKEN => {
                    self.cur_exp.ty = STRING_TYPE;
                    let s = self
                        .cur_mod_str
                        .clone()
                        .unwrap_or_else(|| (&b""[..]).into());
                    self.set_cur_exp_str(s);
                    done = false;
                }
                NUMERIC_TOKEN => {
                    self.scan_numeric_primary();
                    done = true;
                }
                NULLARY => {
                    let c = self.cur_mod() as u16;
                    self.do_nullary(c);
                    done = false;
                }
                UNARY | TYPE_NAME | CYCLE | PLUS_OR_MINUS => {
                    let c = self.cur_mod() as u16;
                    self.get_x_next();
                    self.scan_primary();
                    self.do_unary(c);
                    done = true;
                }
                PRIMARY_BINARY => {
                    let c = self.cur_mod() as u16;
                    self.get_x_next();
                    self.scan_expression();
                    if self.cur_cmd != OF_TOKEN {
                        let old = self.selector;
                        self.selector = crate::mp::NEW_STRING;
                        self.print_cmd_mod(PRIMARY_BINARY as i32, c as i32);
                        self.selector = old;
                        let s = self.make_string();
                        let msg = format!(
                            "Missing `of' has been inserted for {}",
                            String::from_utf8_lossy(&s)
                        );
                        self.back_error(
                            &msg,
                            &["I've got the first argument; will look now for the other."],
                            true,
                        );
                    }
                    let p = self.stash_cur_exp();
                    self.get_x_next();
                    self.scan_primary();
                    self.do_binary(p, c);
                    done = true;
                }
                STR_OP => {
                    self.get_x_next();
                    self.scan_suffix();
                    self.old_setting = self.selector;
                    self.selector = crate::mp::NEW_STRING;
                    let n = self.cur_exp_node();
                    self.show_token_list(n, NodeId::NULL, 100000, 0);
                    self.flush_token_list(n);
                    let s = self.make_string();
                    self.set_cur_exp_str(s);
                    self.selector = self.old_setting;
                    self.cur_exp.ty = STRING_TYPE;
                    done = true;
                }
                VOID_OP => {
                    let mut v = self.new_value();
                    self.get_x_next();
                    self.scan_suffix();
                    v.data.n = if self.cur_exp_node().is_null() {
                        self.math.from_int(TRUE_CODE as i32)
                    } else {
                        self.math.from_int(FALSE_CODE as i32)
                    };
                    self.flush_cur_exp(v);
                    self.cur_exp.data.node = NodeId::NULL;
                    self.cur_exp.ty = BOOLEAN_TYPE;
                    done = true;
                }
                INTERNAL_QUANTITY => {
                    let qq = self.cur_mod() as usize;
                    if my_var_flag == ASSIGNMENT as i32 {
                        self.get_x_next();
                        if self.cur_cmd == ASSIGNMENT {
                            let n = self.get_symbolic_node();
                            self.set_cur_exp_node(n);
                            self.set_indep_value(n, qq as i32);
                            self.set_name_type(n, INTERNAL_SYM);
                            self.cur_exp.ty = TOKEN_LIST;
                            self.check_for_mediation();
                            return;
                        }
                        self.back_input();
                    }
                    if self.internal[qq].ty == STRING_TYPE {
                        let s = self.internal[qq]
                            .s
                            .clone()
                            .unwrap_or_else(|| (&b""[..]).into());
                        self.set_cur_exp_str(s);
                    } else {
                        let n = self.internal[qq].n;
                        self.set_cur_exp_value_number(n);
                    }
                    self.cur_exp.ty = self.internal[qq].ty;
                    done = false;
                }
                CAPSULE_TOKEN => {
                    let n = self.cur_mod_node;
                    self.make_exp_copy(n);
                    done = false;
                }
                TAG_TOKEN => match self.scan_variable_primary(my_var_flag) {
                    VarOutcome::Restart => continue 'restart,
                    VarOutcome::Done => done = true,
                },
                _ => {
                    self.bad_exp("A primary");
                    continue 'restart;
                }
            }
            if !done {
                self.get_x_next();
            }
            self.check_for_mediation();
            return;
        }
    }

    /// `@<Scan a delimited primary@>`.
    fn scan_delimited_primary(&mut self) {
        let l_delim = self.cur_sym;
        let r_delim = self.equiv_sym(self.cur_sym);
        self.get_x_next();
        self.scan_expression();
        if self.cur_cmd == COMMA && self.cur_exp.ty >= KNOWN {
            let p = self.stash_cur_exp();
            self.get_x_next();
            self.scan_expression();
            if self.cur_exp.ty < KNOWN {
                self.disp_err(NodeId::NULL);
                self.back_error(
                    "Nonnumeric ypart has been replaced by 0",
                    &[
                        "I've started to scan a pair `(a,b)' or a color `(a,b,c)';",
                        "but after finding a nice `a' I found a `b' that isn't",
                        "of numeric type. So I've changed that part to zero.",
                        "(The b that I didn't like appears above the error message.)",
                    ],
                    true,
                );
                self.get_x_next();
                self.flush_to_zero();
            }
            let q = self.get_value_node();
            self.set_name_type(q, CAPSULE);
            if self.cur_cmd == COMMA {
                self.init_color_node(q);
                let mut r = self.value_node(q);
                let y = self.part(r, 1);
                self.stash_in(y);
                self.unstash_cur_exp(p);
                let x = self.part(r, 0);
                self.stash_in(x);
                self.get_x_next();
                self.scan_expression();
                if self.cur_exp.ty < KNOWN {
                    self.disp_err(NodeId::NULL);
                    self.back_error(
                        "Nonnumeric third part has been replaced by 0",
                        &[
                            "I've just scanned a color `(a,b,c)' or cmykcolor(a,b,c,d); but the `c'",
                            "isn't of numeric type. So I've changed that part to zero.",
                            "(The c that I didn't like appears above the error message.)",
                        ],
                        true,
                    );
                    self.get_x_next();
                    self.flush_to_zero();
                }
                let b = self.part(r, 2);
                self.stash_in(b);
                if self.cur_cmd == COMMA {
                    self.init_cmykcolor_node(q);
                    let t = self.value_node(q);
                    for i in 0..3 {
                        let (dst, src) = (self.part(t, i), self.part(r, i));
                        let ty = self.ty(src);
                        self.set_ty(dst, ty);
                        let v = self.value_number(src);
                        self.set_value_number(dst, v);
                        if ty != INDEPENDENT && ty != KNOWN {
                            let (dl, pd) = (self.dep_list(src), self.prev_dep(src));
                            self.set_dep_list(dst, dl);
                            self.set_prev_dep(dst, pd);
                            self.set_link(pd, dst);
                        }
                    }
                    self.recycle_value(r);
                    r = t;
                    self.get_x_next();
                    self.scan_expression();
                    if self.cur_exp.ty < KNOWN {
                        self.disp_err(NodeId::NULL);
                        self.back_error(
                            "Nonnumeric blackpart has been replaced by 0",
                            &[
                                "I've just scanned a cmykcolor `(c,m,y,k)'; but the `k' isn't",
                                "of numeric type. So I've changed that part to zero.",
                                "(The k that I didn't like appears above the error message.)",
                            ],
                            true,
                        );
                        self.get_x_next();
                        self.flush_to_zero();
                    }
                    let k = self.part(r, 3);
                    self.stash_in(k);
                }
            } else {
                self.init_pair_node(q);
                let r = self.value_node(q);
                let y = self.part(r, 1);
                self.stash_in(y);
                self.unstash_cur_exp(p);
                let x = self.part(r, 0);
                self.stash_in(x);
            }
            self.check_delimiter(l_delim, r_delim);
            self.cur_exp.ty = self.ty(q);
            self.set_cur_exp_node(q);
        } else {
            self.check_delimiter(l_delim, r_delim);
        }
    }

    /// `@<Scan a primary that starts with a numeric token@>`.
    fn scan_numeric_primary(&mut self) {
        let mut num = self.math.zero();
        let mut denom = self.math.zero();
        let v = self.cur_mod_n;
        self.set_cur_exp_value_number(v);
        self.cur_exp.ty = KNOWN;
        self.get_x_next();
        if self.cur_cmd == SLASH {
            self.get_x_next();
            if self.cur_cmd != NUMERIC_TOKEN {
                self.back_input();
                self.cur_cmd = SLASH;
                self.set_cur_mod(OVER as i32);
                self.cur_sym = self.frozen_slash;
                return;
            }
            num = self.cur_exp_value_number();
            denom = self.cur_mod_n;
            if denom.is_zero() {
                self.error(
                    "Division by zero",
                    &["I'll pretend that you meant to divide by 1."],
                    true,
                );
            } else {
                let ret = self.math.make_scaled(num, denom);
                self.set_cur_exp_value_number(ret);
            }
            self.check_arith();
            self.get_x_next();
        }
        if self.cur_cmd >= MIN_PRIMARY_COMMAND && self.cur_cmd < NUMERIC_TOKEN {
            let p = self.stash_cur_exp();
            self.scan_primary();
            if num.abs().greaterequal(denom.abs()) || self.cur_exp.ty < COLOR_TYPE {
                self.do_binary(p, TIMES);
            } else {
                self.frac_mult(num, denom);
                self.free_value_node(p);
            }
        }
    }

    /// `check_for_mediation`: `a[b,c]` becomes `b+a*(c-b)`.
    fn check_for_mediation(&mut self) {
        if self.cur_cmd == LEFT_BRACKET && self.cur_exp.ty >= KNOWN {
            let p = self.stash_cur_exp();
            self.get_x_next();
            self.scan_expression();
            if self.cur_cmd != COMMA {
                self.back_input();
                self.back_expr();
                self.cur_cmd = LEFT_BRACKET;
                self.cur_mod_n = self.math.zero();
                self.cur_sym = self.frozen_left_bracket;
                self.unstash_cur_exp(p);
            } else {
                let q = self.stash_cur_exp();
                self.get_x_next();
                self.scan_expression();
                if self.cur_cmd != RIGHT_BRACKET {
                    self.back_error(
                        "Missing `]' has been inserted",
                        &[
                            "I've scanned an expression of the form `a[b,c',",
                            "so a right bracket should have come next.",
                            "I shall pretend that one was there.",
                        ],
                        true,
                    );
                }
                let r = self.stash_cur_exp();
                self.make_exp_copy(q);
                self.do_binary(r, MINUS);
                self.do_binary(p, TIMES);
                self.do_binary(q, PLUS);
                self.get_x_next();
            }
        }
    }

    /// `mp_bad_exp`: an expression can't begin with the current token.
    pub fn bad_exp(&mut self, s: &str) {
        let old = self.selector;
        self.selector = crate::mp::NEW_STRING;
        let (c, m) = (self.cur_cmd as i32, self.cur_mod());
        self.print_cmd_mod(c, m);
        self.selector = old;
        let cm = self.make_string();
        let msg = format!(
            "{s} expression can't begin with `{}'",
            String::from_utf8_lossy(&cm)
        );
        self.back_input();
        self.cur_sym = SymId::NULL;
        self.cur_cmd = NUMERIC_TOKEN;
        self.cur_mod_n = self.math.zero();
        self.ins_error(
            &msg,
            &[
                "I'm afraid I need some sort of value in order to continue,",
                "so I've tentatively inserted `0'. You may want to",
                "delete this zero and insert something else;",
                "see Chapter 27 of The METAFONTbook for an example.",
            ],
            true,
        );
        let save_flag = self.var_flag;
        self.var_flag = 0;
        self.get_x_next();
        self.var_flag = save_flag;
    }

    /// `mp_stash_in`: puts the current numeric expression into a field of
    /// a big node.
    pub fn stash_in(&mut self, p: NodeId) {
        let t = self.cur_exp.ty;
        self.set_ty(p, t);
        if t == KNOWN {
            let v = self.cur_exp_value_number();
            self.set_value_number(p, v);
        } else if t == INDEPENDENT {
            let n = self.cur_exp_node();
            let q = self.single_dependency(n);
            if q == self.deps.dep_final {
                self.set_ty(p, KNOWN);
                let z = self.math.zero();
                self.set_value_number(p, z);
                self.free_dep_node(q);
            } else {
                self.new_dep(p, DEPENDENT, q);
            }
            self.recycle_value(n);
            self.free_value_node(n);
        } else {
            let n = self.cur_exp_node();
            let (dl, pd) = (self.dep_list(n), self.prev_dep(n));
            self.set_dep_list(p, dl);
            self.set_prev_dep(p, pd);
            self.set_link(pd, p);
            self.free_dep_node(n);
        }
        self.cur_exp.ty = VACUOUS;
    }

    /// `@<Scan a variable primary@>`.
    fn scan_variable_primary(&mut self, my_var_flag: i32) -> VarOutcome {
        let pre_head = self.get_symbolic_node();
        let mut tail = pre_head;
        let mut post_head = NodeId::NULL;
        let mut tt = VACUOUS;
        let mut macro_ref = NodeId::NULL;
        loop {
            let t = self.cur_tok();
            self.set_link(tail, t);
            if tt != UNDEFINED {
                // Find the approximate type tt and corresponding q.
                let mut p = self.link(pre_head);
                let qq = self.value_sym(p);
                tt = UNDEFINED;
                let mut q = NodeId::NULL;
                if self.eq_type(qq) % OUTER_TAG == TAG_TOKEN {
                    q = self.equiv_node(qq);
                    if !q.is_null() {
                        loop {
                            p = self.link(p);
                            if p.is_null() {
                                tt = self.ty(q);
                                break;
                            }
                            if self.ty(q) != STRUCTURED {
                                break;
                            }
                            q = self.link(self.attr_head(q));
                            if self.ty(p) == SYMBOL_NODE {
                                let ps = self.value_sym(p);
                                loop {
                                    q = self.link(q);
                                    if self.hashloc(q) >= ps {
                                        break;
                                    }
                                }
                                if self.hashloc(q) > ps {
                                    break;
                                }
                            }
                        }
                    }
                }
                if tt >= UNSUFFIXED_MACRO {
                    self.set_link(tail, NodeId::NULL);
                    if tt > UNSUFFIXED_MACRO {
                        post_head = self.get_symbolic_node();
                        tail = post_head;
                        self.set_link(tail, t);
                        tt = UNDEFINED;
                        macro_ref = self.value_node(q);
                        self.add_mac_ref(macro_ref);
                    } else {
                        let p = self.get_symbolic_node();
                        let l = self.link(pre_head);
                        self.set_value_node(pre_head, l);
                        self.set_link(pre_head, p);
                        self.set_value_node(p, t);
                        let m = self.value_node(q);
                        self.macro_call(m, pre_head, SymId::NULL);
                        self.get_x_next();
                        return VarOutcome::Restart;
                    }
                }
            }
            self.get_x_next();
            tail = t;
            if self.cur_cmd == LEFT_BRACKET {
                self.get_x_next();
                self.scan_expression();
                if self.cur_cmd != RIGHT_BRACKET {
                    self.back_input();
                    self.back_expr();
                    self.cur_cmd = LEFT_BRACKET;
                    self.cur_mod_n = self.math.zero();
                    self.cur_sym = self.frozen_left_bracket;
                } else {
                    if self.cur_exp.ty != KNOWN {
                        self.bad_subscript();
                    }
                    self.cur_cmd = NUMERIC_TOKEN;
                    self.cur_mod_n = self.cur_exp_value_number();
                    self.cur_sym = SymId::NULL;
                }
            }
            if self.cur_cmd > MAX_SUFFIX_TOKEN || self.cur_cmd < MIN_SUFFIX_TOKEN {
                break;
            }
        }
        if !post_head.is_null() {
            self.back_input();
            let p = self.get_symbolic_node();
            let q = self.link(post_head);
            let l = self.link(pre_head);
            self.set_value_node(pre_head, l);
            self.set_link(pre_head, post_head);
            self.set_value_node(post_head, q);
            self.set_link(post_head, p);
            let lq = self.link(q);
            self.set_value_node(p, lq);
            self.set_link(q, NodeId::NULL);
            self.macro_call(macro_ref, pre_head, SymId::NULL);
            let r = self.ref_count(macro_ref);
            self.set_indep_value(macro_ref, r - 1);
            self.get_x_next();
            return VarOutcome::Restart;
        }
        let q = self.link(pre_head);
        self.free_symbolic_node(pre_head);
        if self.cur_cmd as i32 == my_var_flag {
            self.cur_exp.ty = TOKEN_LIST;
            self.set_cur_exp_node(q);
            return VarOutcome::Done;
        }
        let p = self.find_variable(q);
        if !p.is_null() {
            self.make_exp_copy(p);
        } else {
            let msg = self.obliterated(q);
            self.back_error(
                &msg,
                &[
                    "While I was evaluating the suffix of this variable,",
                    "something was redefined, and it's no longer a variable!",
                    "In order to get back on my feet, I've inserted `0' instead.",
                ],
                true,
            );
            self.get_x_next();
            self.flush_to_zero();
        }
        self.flush_node_list(q);
        VarOutcome::Done
    }

    /// `mp_back_expr`: puts the current expression back to be read again.
    pub fn back_expr(&mut self) {
        let p = self.stash_cur_exp();
        self.set_link(p, NodeId::NULL);
        self.back_list(p);
    }

    /// `mp_bad_subscript`.
    fn bad_subscript(&mut self) {
        self.disp_err(NodeId::NULL);
        self.error(
            "Improper subscript has been replaced by zero",
            &[
                "A bracketed subscript must have a known numeric value;",
                "unfortunately, what I found was the value that appears just",
                "above this error message. So I'll try a zero subscript.",
            ],
            true,
        );
        self.flush_to_zero();
    }

    /// `mp_obliterated`.
    fn obliterated(&mut self, q: NodeId) -> String {
        let old = self.selector;
        self.selector = crate::mp::NEW_STRING;
        self.show_token_list(q, NodeId::NULL, 1000, 0);
        let s = self.make_string();
        self.selector = old;
        format!(
            "Variable {} has been obliterated",
            String::from_utf8_lossy(&s)
        )
    }

    /// `mp_make_exp_copy`: the value of variable or capsule `p` as the
    /// current expression.
    pub fn make_exp_copy(&mut self, p: NodeId) {
        loop {
            self.cur_exp.ty = self.ty(p);
            match self.cur_exp.ty {
                VACUOUS | BOOLEAN_TYPE | KNOWN => {
                    let v = self.value_number(p);
                    self.set_cur_exp_value_number(v);
                }
                t if is_unknown_type(t) => {
                    let t = self.new_ring_entry(p);
                    self.set_cur_exp_node(t);
                }
                STRING_TYPE => {
                    let s = self.value_str(p).unwrap_or_else(|| (&b""[..]).into());
                    self.set_cur_exp_str(s);
                }
                PICTURE_TYPE => {
                    let n = self.value_node(p);
                    self.set_cur_exp_node(n);
                    self.add_edge_ref(n);
                }
                PEN_TYPE => {
                    let k = self.value_knot(p);
                    let c = self.copy_pen(k);
                    self.set_cur_exp_knot(c);
                }
                PATH_TYPE => {
                    let k = self.value_knot(p);
                    let c = self.copy_path(k);
                    self.set_cur_exp_knot(c);
                }
                TRANSFORM_TYPE | COLOR_TYPE | CMYKCOLOR_TYPE | PAIR_TYPE => {
                    let ty = self.ty(p);
                    if self.value_node(p).is_null() {
                        match ty {
                            PAIR_TYPE => self.init_pair_node(p),
                            COLOR_TYPE => self.init_color_node(p),
                            CMYKCOLOR_TYPE => self.init_cmykcolor_node(p),
                            _ => self.init_transform_node(p),
                        }
                    }
                    let t = self.get_value_node();
                    self.set_name_type(t, CAPSULE);
                    let q = self.value_node(p);
                    // The parts are installed from the last to the first.
                    let order: &[usize] = match ty {
                        PAIR_TYPE => {
                            self.init_pair_node(t);
                            &[1, 0]
                        }
                        COLOR_TYPE => {
                            self.init_color_node(t);
                            &[2, 1, 0]
                        }
                        CMYKCOLOR_TYPE => {
                            self.init_cmykcolor_node(t);
                            &[3, 2, 1, 0]
                        }
                        _ => {
                            self.init_transform_node(t);
                            // yy, yx, xy, xx, ty, tx
                            &[5, 3, 4, 2, 1, 0]
                        }
                    };
                    let tv = self.value_node(t);
                    for &i in order {
                        let (r, s) = (self.part(tv, i), self.part(q, i));
                        self.install(r, s);
                    }
                    self.set_cur_exp_node(t);
                }
                DEPENDENT | PROTO_DEPENDENT => {
                    let d = self.dep_list(p);
                    let c = self.copy_dep_list(d);
                    self.encapsulate(c);
                }
                NUMERIC_TYPE => {
                    self.new_indep(p);
                    continue;
                }
                INDEPENDENT => {
                    let q = self.single_dependency(p);
                    if q == self.deps.dep_final {
                        self.cur_exp.ty = KNOWN;
                        let z = self.math.zero();
                        self.set_cur_exp_value_number(z);
                        self.free_dep_node(q);
                    } else {
                        self.cur_exp.ty = DEPENDENT;
                        self.encapsulate(q);
                    }
                }
                _ => self.confusion("copy"),
            }
            return;
        }
    }

    /// `mp_encapsulate`: dependency list `p` as the current expression.
    pub fn encapsulate(&mut self, p: NodeId) {
        let q = self.get_value_node();
        self.set_name_type(q, CAPSULE);
        let t = self.cur_exp.ty;
        self.new_dep(q, t, p);
        self.set_cur_exp_node(q);
    }

    /// `mp_install`: copies numeric field `q` into field `r` of a big node.
    pub fn install(&mut self, r: NodeId, q: NodeId) {
        if self.ty(q) == KNOWN {
            self.set_ty(r, KNOWN);
            let v = self.value_number(q);
            self.set_value_number(r, v);
        } else if self.ty(q) == INDEPENDENT {
            let p = self.single_dependency(q);
            if p == self.deps.dep_final {
                self.set_ty(r, KNOWN);
                let z = self.math.zero();
                self.set_value_number(r, z);
                self.free_dep_node(p);
            } else {
                self.new_dep(r, DEPENDENT, p);
            }
        } else {
            let t = self.ty(q);
            let d = self.dep_list(q);
            let c = self.copy_dep_list(d);
            self.new_dep(r, t, c);
        }
    }

    /// `mp_scan_suffix`: a suffix, as a token list.
    pub fn scan_suffix(&mut self) {
        let h = self.get_symbolic_node();
        let mut t = h;
        loop {
            if self.cur_cmd == LEFT_BRACKET {
                self.get_x_next();
                self.scan_expression();
                if self.cur_exp.ty != KNOWN {
                    self.bad_subscript();
                }
                if self.cur_cmd != RIGHT_BRACKET {
                    self.back_error(
                        "Missing `]' has been inserted",
                        &[
                            "I've seen a `[' and a subscript value, in a suffix,",
                            "so a right bracket should have come next.",
                            "I shall pretend that one was there.",
                        ],
                        true,
                    );
                }
                self.cur_cmd = NUMERIC_TOKEN;
                self.cur_mod_n = self.cur_exp_value_number();
            }
            let p = if self.cur_cmd == NUMERIC_TOKEN {
                let v = self.cur_mod_n;
                self.new_num_tok(v)
            } else if self.cur_cmd == TAG_TOKEN || self.cur_cmd == INTERNAL_QUANTITY {
                let p = self.get_symbolic_node();
                let s = self.cur_sym;
                self.set_value_sym(p, s);
                let m = self.cur_sym_mod;
                self.set_name_type(p, m);
                p
            } else {
                break;
            };
            self.set_link(t, p);
            t = p;
            self.get_x_next();
        }
        let l = self.link(h);
        self.set_cur_exp_node(l);
        self.free_symbolic_node(h);
        self.cur_exp.ty = TOKEN_LIST;
    }

    /// `mp_scan_secondary`.
    pub fn scan_secondary(&mut self) {
        'restart: loop {
            if self.cur_cmd < MIN_PRIMARY_COMMAND || self.cur_cmd > MAX_PRIMARY_COMMAND {
                self.bad_exp("A secondary");
            }
            self.scan_primary();
            while self.cur_cmd <= MAX_SECONDARY_COMMAND && self.cur_cmd >= MIN_SECONDARY_COMMAND {
                let p = self.stash_cur_exp();
                let d = self.cur_cmd;
                let c = self.cur_mod();
                let mut cc = NodeId::NULL;
                let mut mac_name = SymId::NULL;
                if d == SECONDARY_PRIMARY_MACRO {
                    cc = self.cur_mod_node;
                    mac_name = self.cur_sym;
                    self.add_mac_ref(cc);
                }
                self.get_x_next();
                self.scan_primary();
                if d != SECONDARY_PRIMARY_MACRO {
                    self.do_binary(p, c as u16);
                } else {
                    self.back_input();
                    self.binary_mac(p, cc, mac_name);
                    let r = self.ref_count(cc);
                    self.set_indep_value(cc, r - 1);
                    self.get_x_next();
                    continue 'restart;
                }
            }
            return;
        }
    }

    /// `mp_binary_mac`: calls a macro with parameters `p` and the current
    /// expression.
    fn binary_mac(&mut self, p: NodeId, c: NodeId, n: SymId) {
        let q = self.get_symbolic_node();
        let r = self.get_symbolic_node();
        self.set_link(q, r);
        self.set_value_node(q, p);
        let s = self.stash_cur_exp();
        self.set_value_node(r, s);
        self.macro_call(c, q, n);
    }

    /// `mp_scan_tertiary`.
    pub fn scan_tertiary(&mut self) {
        'restart: loop {
            if self.cur_cmd < MIN_PRIMARY_COMMAND || self.cur_cmd > MAX_PRIMARY_COMMAND {
                self.bad_exp("A tertiary");
            }
            self.scan_secondary();
            while self.cur_cmd <= MAX_TERTIARY_COMMAND && self.cur_cmd >= MIN_TERTIARY_COMMAND {
                let p = self.stash_cur_exp();
                let c = self.cur_mod();
                let d = self.cur_cmd;
                let mut cc = NodeId::NULL;
                let mut mac_name = SymId::NULL;
                if d == TERTIARY_SECONDARY_MACRO {
                    cc = self.cur_mod_node;
                    mac_name = self.cur_sym;
                    self.add_mac_ref(cc);
                }
                self.get_x_next();
                self.scan_secondary();
                if d != TERTIARY_SECONDARY_MACRO {
                    self.do_binary(p, c as u16);
                } else {
                    self.back_input();
                    self.binary_mac(p, cc, mac_name);
                    let r = self.ref_count(cc);
                    self.set_indep_value(cc, r - 1);
                    self.get_x_next();
                    continue 'restart;
                }
            }
            return;
        }
    }

    /// `mp_scan_expression`.
    pub fn scan_expression(&mut self) {
        let my_var_flag = self.var_flag;
        self.expand_depth_count += 1;
        if self.expand_depth_count >= self.expand_depth {
            self.expand_depth_count -= 1;
            self.expand();
        }
        'restart: loop {
            if self.cur_cmd < MIN_PRIMARY_COMMAND || self.cur_cmd > MAX_PRIMARY_COMMAND {
                self.bad_exp("An");
            }
            self.scan_tertiary();
            while self.cur_cmd <= MAX_EXPRESSION_COMMAND
                && self.cur_cmd >= MIN_EXPRESSION_COMMAND
                && (self.cur_cmd != EQUALS || my_var_flag != ASSIGNMENT as i32)
            {
                let p = self.stash_cur_exp();
                let d = self.cur_cmd;
                let c = self.cur_mod();
                let mut cc = NodeId::NULL;
                let mut mac_name = SymId::NULL;
                if d == EXPRESSION_TERTIARY_MACRO {
                    cc = self.cur_mod_node;
                    mac_name = self.cur_sym;
                    self.add_mac_ref(cc);
                }
                if d < AMPERSAND
                    || (d == AMPERSAND && (self.ty(p) == PAIR_TYPE || self.ty(p) == PATH_TYPE))
                {
                    self.unstash_cur_exp(p);
                    if !self.scan_path() {
                        self.expand_depth_count -= 1;
                        return;
                    }
                } else {
                    self.get_x_next();
                    self.scan_tertiary();
                    if d != EXPRESSION_TERTIARY_MACRO {
                        self.do_binary(p, c as u16);
                    } else {
                        self.back_input();
                        self.binary_mac(p, cc, mac_name);
                        let r = self.ref_count(cc);
                        self.set_indep_value(cc, r - 1);
                        self.get_x_next();
                        continue 'restart;
                    }
                }
            }
            break;
        }
        self.expand_depth_count -= 1;
    }

    fn force_valid_tension_setting(&mut self) {
        if self.cur_exp.ty != KNOWN
            || self
                .cur_exp_value_number()
                .less(self.math.c.three_quarter_unit_t)
        {
            let mut v = self.new_value();
            self.disp_err(NodeId::NULL);
            v.data.n = self.math.c.unity_t;
            self.back_error(
                "Improper tension has been set to 1",
                &["The expression above should have been a number >=3/4."],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
        }
    }

    /// `mp_scan_path`: a path from the current expression on; `false` if
    /// the left operand isn't a pair or a path.
    fn scan_path(&mut self) -> bool {
        let mut t: u16 = 0;
        let mut cycle_hit = false;
        let path_p = if self.cur_exp.ty == PAIR_TYPE {
            self.pair_to_knot()
        } else if self.cur_exp.ty == PATH_TYPE {
            self.cur_exp_knot()
        } else {
            return false;
        };
        let mut path_p = path_p;
        let mut path_q = path_p;
        while self.next_knot(path_q) != path_p {
            path_q = self.next_knot(path_q);
        }
        if self.k(path_p).left_type != ENDPOINT {
            let r = self.copy_knot(path_p);
            self.km(path_q).next = r;
            path_q = r;
        }
        self.km(path_p).left_type = OPEN;
        self.km(path_q).right_type = OPEN;
        let mut y = self.math.zero();
        let mut x = self.math.zero();
        let mut d;
        'continue_path: loop {
            if self.cur_cmd == LEFT_BRACE {
                t = self.scan_direction();
                if t != OPEN {
                    let v = self.cur_exp_value_number();
                    let q = self.km(path_q);
                    q.right_type = t;
                    q.right_x = v;
                    if q.left_type == OPEN {
                        q.left_type = t;
                        q.left_x = v;
                    }
                }
            }
            d = self.cur_cmd;
            if d == PATH_JOIN {
                self.get_x_next();
                'done: {
                    if self.cur_cmd == TENSION {
                        self.get_x_next();
                        y = self.math.from_scaled(self.cur_cmd as i32);
                        if self.cur_cmd == AT_LEAST {
                            self.get_x_next();
                        }
                        self.scan_primary();
                        self.force_valid_tension_setting();
                        if y.to_scaled() == AT_LEAST as i32 {
                            let v = self.cur_exp_value_number().negate();
                            self.cur_exp.data.n = v;
                        }
                        let v = self.cur_exp_value_number();
                        self.km(path_q).right_y = v;
                        if self.cur_cmd == AND_COMMAND {
                            self.get_x_next();
                            y = self.math.from_scaled(self.cur_cmd as i32);
                            if self.cur_cmd == AT_LEAST {
                                self.get_x_next();
                            }
                            self.scan_primary();
                            self.force_valid_tension_setting();
                            if y.to_scaled() == AT_LEAST as i32 {
                                let v = self.cur_exp_value_number().negate();
                                self.cur_exp.data.n = v;
                            }
                        }
                        y = self.cur_exp_value_number();
                    } else if self.cur_cmd == CONTROLS {
                        self.km(path_q).right_type = EXPLICIT;
                        t = EXPLICIT;
                        self.get_x_next();
                        self.scan_primary();
                        self.known_pair();
                        let (cx, cy) = (self.cur_x, self.cur_y);
                        self.km(path_q).right_x = cx;
                        self.km(path_q).right_y = cy;
                        if self.cur_cmd != AND_COMMAND {
                            x = cx;
                            y = cy;
                        } else {
                            self.get_x_next();
                            self.scan_primary();
                            self.known_pair();
                            x = self.cur_x;
                            y = self.cur_y;
                        }
                    } else {
                        let u = self.math.c.unity_t;
                        self.km(path_q).right_y = u;
                        y = u;
                        self.back_input();
                        break 'done;
                    }
                    if self.cur_cmd != PATH_JOIN {
                        self.back_error(
                            "Missing `..' has been inserted",
                            &["A path join command should end with two dots."],
                            true,
                        );
                    }
                }
            } else if d != AMPERSAND {
                break 'continue_path;
            }
            self.get_x_next();
            if self.cur_cmd == LEFT_BRACE {
                t = self.scan_direction();
                if self.k(path_q).right_type != EXPLICIT {
                    x = self.cur_exp_value_number();
                } else {
                    t = EXPLICIT;
                }
            } else if self.k(path_q).right_type != EXPLICIT {
                t = OPEN;
                x = self.math.zero();
            }
            let (pp, mut qq);
            if self.cur_cmd == CYCLE {
                cycle_hit = true;
                self.get_x_next();
                pp = path_p;
                qq = path_p;
                if d == AMPERSAND && path_p == path_q {
                    d = PATH_JOIN;
                    let u = self.math.c.unity_t;
                    self.km(path_q).right_y = u;
                    y = u;
                }
            } else {
                self.scan_tertiary();
                pp = if self.cur_exp.ty != PATH_TYPE {
                    self.pair_to_knot()
                } else {
                    self.cur_exp_knot()
                };
                qq = pp;
                while self.next_knot(qq) != pp {
                    qq = self.next_knot(qq);
                }
                if self.k(pp).left_type != ENDPOINT {
                    let r = self.copy_knot(pp);
                    self.km(qq).next = r;
                    qq = r;
                }
                self.km(pp).left_type = OPEN;
                self.km(qq).right_type = OPEN;
            }
            if d == AMPERSAND
                && (!self.k(path_q).x_coord.equal(self.k(pp).x_coord)
                    || !self.k(path_q).y_coord.equal(self.k(pp).y_coord))
            {
                self.back_error(
                    "Paths don't touch; `&' will be changed to `..'",
                    &[
                        "When you join paths `p&q', the ending point of p",
                        "must be exactly equal to the starting point of q.",
                        "So I'm going to pretend that you said `p..q' instead.",
                    ],
                    true,
                );
                self.get_x_next();
                d = PATH_JOIN;
                let u = self.math.c.unity_t;
                self.km(path_q).right_y = u;
                y = u;
            }
            if self.k(pp).right_type == OPEN && (t == CURL || t == GIVEN) {
                self.km(pp).right_type = t;
                self.km(pp).right_x = x;
            }
            if d == AMPERSAND {
                let u = self.math.c.unity_t;
                if self.k(path_q).left_type == OPEN && self.k(path_q).right_type == OPEN {
                    self.km(path_q).left_type = CURL;
                    self.km(path_q).left_x = u;
                }
                if self.k(pp).right_type == OPEN && t == OPEN {
                    self.km(pp).right_type = CURL;
                    self.km(pp).right_x = u;
                }
                let ppk = self.k(pp).clone();
                let q = self.km(path_q);
                q.right_type = ppk.right_type;
                q.next = ppk.next;
                q.right_x = ppk.right_x;
                q.right_y = ppk.right_y;
                self.toss_knot(pp);
                if qq == pp {
                    qq = path_q;
                }
            } else {
                let q = self.km(path_q);
                if q.right_type == OPEN && (q.left_type == CURL || q.left_type == GIVEN) {
                    q.right_type = q.left_type;
                    q.right_x = q.left_x;
                }
                q.next = pp;
                let p = self.km(pp);
                p.left_y = y;
                if t != OPEN {
                    p.left_x = x;
                    p.left_type = t;
                }
            }
            path_q = qq;
            if self.cur_cmd >= MIN_EXPRESSION_COMMAND && self.cur_cmd <= AMPERSAND && !cycle_hit {
                continue 'continue_path;
            }
            break;
        }
        // FINISH_PATH:
        if cycle_hit {
            if d == AMPERSAND {
                path_p = path_q;
            }
        } else {
            let u = self.math.c.unity_t;
            let p = self.km(path_p);
            p.left_type = ENDPOINT;
            if p.right_type == OPEN {
                p.right_type = CURL;
                p.right_x = u;
            }
            let q = self.km(path_q);
            q.right_type = ENDPOINT;
            if q.left_type == OPEN {
                q.left_type = CURL;
                q.left_x = u;
            }
            q.next = path_p;
        }
        self.make_choices(path_p);
        self.cur_exp.ty = PATH_TYPE;
        self.set_cur_exp_knot(path_p);
        true
    }

    /// `mp_pair_to_knot`: the current pair as a one-point path.
    pub(crate) fn pair_to_knot(&mut self) -> KnotId {
        let q = self.new_knot();
        {
            let k = self.km(q);
            k.left_type = ENDPOINT;
            k.right_type = ENDPOINT;
            k.originator = METAPOST_USER;
            k.next = q;
        }
        self.known_pair();
        let (x, y) = (self.cur_x, self.cur_y);
        let k = self.km(q);
        k.x_coord = x;
        k.y_coord = y;
        q
    }

    /// `mp_known_pair`: the current pair's known parts in `cur_x` and
    /// `cur_y` (unknown ones are zeroed); flushes the current expression.
    pub fn known_pair(&mut self) {
        let v = self.new_value();
        if self.cur_exp.ty != PAIR_TYPE {
            self.disp_err(NodeId::NULL);
            self.back_error(
                "Undefined coordinates have been replaced by (0,0)",
                &[
                    "I need x and y numbers for this part of the path.",
                    "The value I found (see above) was no good;",
                    "so I'll try to keep going by using zero instead.",
                    "(Chapter 27 of The METAFONTbook explains that",
                    "you might want to type `I ???' now.)",
                ],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
            self.cur_x = self.math.zero();
            self.cur_y = self.math.zero();
        } else {
            let p = self.value_node(self.cur_exp_node());
            let xp = self.part(p, 0);
            if self.ty(xp) == KNOWN {
                self.cur_x = self.value_number(xp);
            } else {
                self.disp_err(xp);
                self.back_error(
                    "Undefined x coordinate has been replaced by 0",
                    KNOWN_X_HELP,
                    true,
                );
                self.get_x_next();
                self.recycle_value(xp);
                self.cur_x = self.math.zero();
            }
            let yp = self.part(p, 1);
            if self.ty(yp) == KNOWN {
                self.cur_y = self.value_number(yp);
            } else {
                self.disp_err(yp);
                self.back_error(
                    "Undefined y coordinate has been replaced by 0",
                    KNOWN_Y_HELP,
                    true,
                );
                self.get_x_next();
                self.recycle_value(yp);
                self.cur_y = self.math.zero();
            }
            self.flush_cur_exp(v);
        }
    }

    /// `mp_scan_direction`: `{curl c}`, `{x,y}` or `{pair}`; returns OPEN,
    /// CURL or GIVEN (the angle in the current expression).
    fn scan_direction(&mut self) -> u16 {
        let t;
        self.get_x_next();
        if self.cur_cmd == CURL_COMMAND {
            self.get_x_next();
            self.scan_expression();
            if self.cur_exp.ty != KNOWN || self.cur_exp_value_number().negative() {
                let mut v = self.new_value();
                v.data.n = self.math.c.unity_t;
                self.disp_err(NodeId::NULL);
                self.back_error(
                    "Improper curl has been replaced by 1",
                    &["A curl must be a known, nonnegative number."],
                    true,
                );
                self.get_x_next();
                self.flush_cur_exp(v);
            }
            t = CURL;
        } else {
            self.scan_expression();
            if self.cur_exp.ty > PAIR_TYPE {
                if self.cur_exp.ty != KNOWN {
                    self.disp_err(NodeId::NULL);
                    self.back_error(
                        "Undefined x coordinate has been replaced by 0",
                        KNOWN_X_HELP,
                        true,
                    );
                    self.get_x_next();
                    self.flush_to_zero();
                }
                let xx = self.cur_exp_value_number();
                if self.cur_cmd != COMMA {
                    self.back_error(
                        "Missing `,' has been inserted",
                        &[
                            "I've got the x coordinate of a path direction;",
                            "will look for the y coordinate next.",
                        ],
                        true,
                    );
                }
                self.get_x_next();
                self.scan_expression();
                if self.cur_exp.ty != KNOWN {
                    self.disp_err(NodeId::NULL);
                    self.back_error(
                        "Undefined y coordinate has been replaced by 0",
                        KNOWN_Y_HELP,
                        true,
                    );
                    self.get_x_next();
                    self.flush_to_zero();
                }
                self.cur_y = self.cur_exp_value_number();
                self.cur_x = xx;
            } else {
                self.known_pair();
            }
            if self.cur_x.is_zero() && self.cur_y.is_zero() {
                t = OPEN;
            } else {
                let r = self.math.n_arg(self.cur_x, self.cur_y);
                let narg = self.checked(r);
                t = GIVEN;
                self.set_cur_exp_value_number(narg);
            }
        }
        if self.cur_cmd != RIGHT_BRACE {
            self.back_error(
                "Missing `}' has been inserted",
                &[
                    "I've scanned a direction spec for part of a path,",
                    "so a right brace should have come next.",
                    "I shall pretend that one was there.",
                ],
                true,
            );
        }
        self.get_x_next();
        t
    }

    /// `mp_get_boolean`.
    pub fn get_boolean(&mut self) {
        self.get_x_next();
        self.scan_expression();
        if self.cur_exp.ty != BOOLEAN_TYPE {
            let mut v = self.new_value();
            self.disp_err(NodeId::NULL);
            v.data.n = self.math.from_int(FALSE_CODE as i32);
            self.back_error(
                "Undefined condition will be treated as `false'",
                &[
                    "The expression shown above should have had a definite",
                    "true-or-false value. I'm changing it to `false'.",
                ],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
            self.cur_exp.ty = BOOLEAN_TYPE;
        }
    }

    /// The `cur_mod` number (`cur_mod_number`), for operations.
    pub fn cur_mod_num(&self) -> Number {
        self.cur_mod_n
    }
}

/// How a variable primary ended.
enum VarOutcome {
    /// `goto restart`: a macro was called.
    Restart,
    /// `goto done`: the variable (or its token list) is the current
    /// expression, and the next token was read.
    Done,
}
