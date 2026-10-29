//! Statements: equations, assignments and type declarations (`mp.w`,
//! "Statements and commands").

use crate::Mp;
use crate::codes::*;
use crate::input::*;
use crate::node::NodeId;
use crate::sym::SymId;
use crate::values::{is_unknown_type, type_string};
use crate::vars::COLLECTIVE_SUBSCRIPT;

/// `unknown_tag`.
const UNKNOWN_TAG: u16 = 1;

impl Mp {
    /// `mp_do_statement`: one statement, ending with `cur_cmd` a
    /// semicolon, `endgroup` or `end`.
    pub fn do_statement(&mut self) {
        self.cur_exp.ty = VACUOUS;
        self.get_x_next();
        if self.cur_cmd > PLUS_OR_MINUS {
            self.worry_about_bad_statement();
        } else if self.cur_cmd > TYPE_NAME {
            self.var_flag = ASSIGNMENT as i32;
            self.scan_expression();
            if self.cur_cmd < END_GROUP {
                if self.cur_cmd == EQUALS {
                    self.do_equation();
                } else if self.cur_cmd == ASSIGNMENT {
                    self.do_assignment();
                } else if self.cur_exp.ty == STRING_TYPE {
                    if self.internal_value(TRACING_TITLES).positive() {
                        self.print_nl("");
                        let s = self.cur_exp_str();
                        self.print_str(&s);
                    }
                } else if self.cur_exp.ty != VACUOUS {
                    self.disp_err(NodeId::NULL);
                    self.back_error(
                        "Isolated expression",
                        &[
                            "I couldn't find an `=' or `:=' after the",
                            "expression that is shown above this error message,",
                            "so I guess I'll just ignore it and carry on.",
                        ],
                        true,
                    );
                    self.get_x_next();
                }
                let v = self.new_value();
                self.flush_cur_exp(v);
                self.cur_exp.ty = VACUOUS;
            }
        } else {
            if self.internal_value(TRACING_COMMANDS).positive() {
                self.show_cur_cmd_mod();
            }
            match self.cur_cmd {
                TYPE_NAME => self.do_type_declaration(),
                MACRO_DEF => {
                    if self.cur_mod() > VAR_DEF {
                        self.make_op_def();
                    } else if self.cur_mod() > END_DEF {
                        self.scan_def();
                    }
                }
                RANDOM_SEED => self.do_random_seed(),
                MODE_COMMAND => {
                    self.print_ln();
                    self.interaction = self.cur_mod();
                    self.selector = if self.interaction == crate::mp::BATCH_MODE {
                        crate::mp::NO_PRINT
                    } else {
                        crate::mp::TERM_ONLY
                    };
                    if self.log_opened {
                        self.selector += 2;
                    }
                    self.get_x_next();
                }
                PROTECTION_COMMAND => self.do_protection(),
                DELIMITERS => self.def_delims(),
                SAVE_COMMAND => loop {
                    self.get_symbol();
                    let s = self.cur_sym;
                    self.save_variable(s);
                    self.get_x_next();
                    if self.cur_cmd != COMMA {
                        break;
                    }
                },
                INTERIM_COMMAND => self.do_interim(),
                LET_COMMAND => self.do_let(),
                NEW_INTERNAL => self.do_new_internal(),
                SHOW_COMMAND => self.do_show_whatever(),
                ADD_TO_COMMAND => self.do_add_to(),
                BOUNDS_COMMAND => self.do_bounds(),
                SHIP_OUT_COMMAND => self.do_ship_out(),
                EVERY_JOB_COMMAND => {
                    self.get_symbol();
                    self.start_sym = self.cur_sym;
                    self.get_x_next();
                }
                MESSAGE_COMMAND => self.do_message(),
                WRITE_COMMAND => self.do_write(),
                TFM_COMMAND => self.do_tfm_command(),
                SPECIAL_COMMAND => {
                    if self.cur_mod() == 0 {
                        self.do_special();
                    } else if self.cur_mod() == 1 {
                        self.do_mapfile();
                    } else {
                        self.do_mapline();
                    }
                }
                _ => {}
            }
            self.cur_exp.ty = VACUOUS;
        }
        if self.cur_cmd < SEMICOLON {
            self.flush_unparsable_junk_after_statement();
        }
        self.error_count = 0;
    }

    fn worry_about_bad_statement(&mut self) {
        if self.cur_cmd < SEMICOLON {
            let old = self.selector;
            self.selector = crate::mp::NEW_STRING;
            let (c, m) = (self.cur_cmd as i32, self.cur_mod());
            self.print_cmd_mod(c, m);
            let s = self.make_string();
            self.selector = old;
            let msg = format!(
                "A statement can't begin with `{}'",
                String::from_utf8_lossy(&s)
            );
            self.back_error(
                &msg,
                &[
                    "I was looking for the beginning of a new statement.",
                    "If you just proceed without changing anything, I'll ignore",
                    "everything up to the next `;'. Please insert a semicolon",
                    "now in front of anything that you don't want me to delete.",
                    "(See Chapter 27 of The METAFONTbook for an example.)",
                ],
                true,
            );
            self.get_x_next();
        }
    }

    fn flush_unparsable_junk_after_statement(&mut self) {
        self.back_error(
            "Extra tokens will be flushed",
            &[
                "I've just read as much of that statement as I could fathom,",
                "so a semicolon should have been next. It's very puzzling...",
                "but I'll try to get myself back together, by ignoring",
                "everything up to the next `;'. Please insert a semicolon",
                "now in front of anything that you don't want me to delete.",
                "(See Chapter 27 of The METAFONTbook for an example.)",
            ],
            true,
        );
        self.scanner_status = FLUSHING;
        loop {
            self.get_t_next();
            if self.cur_cmd > COMMA {
                break;
            }
        }
        self.scanner_status = NORMAL;
    }

    /// `mp_do_equation`.
    pub fn do_equation(&mut self) {
        let mut lhs = self.stash_cur_exp();
        self.get_x_next();
        self.var_flag = ASSIGNMENT as i32;
        self.scan_expression();
        if self.cur_cmd == EQUALS {
            self.do_equation();
        } else if self.cur_cmd == ASSIGNMENT {
            self.do_assignment();
        }
        if self
            .internal_value(TRACING_COMMANDS)
            .greater(self.math.c.two_t)
        {
            self.begin_diagnostic();
            self.print_nl("{(");
            self.print_exp(lhs, 0);
            self.print(")=(");
            self.print_exp(NodeId::NULL, 0);
            self.print(")}");
            self.end_diagnostic(false);
        }
        if self.cur_exp.ty == UNKNOWN_PATH && self.ty(lhs) == PAIR_TYPE {
            let p = self.stash_cur_exp();
            self.unstash_cur_exp(lhs);
            lhs = p;
        }
        self.make_eq(lhs);
    }

    fn internal_name_of(&self, lhs: NodeId) -> String {
        let q = self.indep_value(lhs) as usize;
        String::from_utf8_lossy(&self.internal[q].name).into_owned()
    }

    /// `mp_do_assignment`.
    pub fn do_assignment(&mut self) {
        if self.cur_exp.ty != TOKEN_LIST {
            self.disp_err(NodeId::NULL);
            self.error(
                "Improper `:=' will be changed to `='",
                &[
                    "I didn't find a variable name at the left of the `:=',",
                    "so I'm going to pretend that you said `=' instead.",
                ],
                true,
            );
            self.do_equation();
            return;
        }
        let lhs = self.cur_exp_node();
        self.cur_exp.ty = VACUOUS;
        self.get_x_next();
        self.var_flag = ASSIGNMENT as i32;
        self.scan_expression();
        if self.cur_cmd == EQUALS {
            self.do_equation();
        } else if self.cur_cmd == ASSIGNMENT {
            self.do_assignment();
        }
        if self
            .internal_value(TRACING_COMMANDS)
            .greater(self.math.c.two_t)
        {
            self.begin_diagnostic();
            self.print_nl("{");
            if self.name_type(lhs) == INTERNAL_SYM {
                let n = self.internal_name_of(lhs);
                self.print(&n);
            } else {
                self.show_token_list(lhs, NodeId::NULL, 1000, 0);
            }
            self.print(":=");
            self.print_exp(NodeId::NULL, 0);
            self.print_char(b'}');
            self.end_diagnostic(false);
        }
        if self.name_type(lhs) == INTERNAL_SYM {
            let q = self.indep_value(lhs) as usize;
            let t = self.cur_exp.ty;
            if (t == KNOWN || t == STRING_TYPE) && self.internal[q].ty == t {
                if q == NUMBER_SYSTEM as usize {
                    let msg = format!(
                        "Internal quantity `{}' is read-only",
                        self.internal_name_of(lhs)
                    );
                    self.back_error(
                        &msg,
                        &[
                            "I can't set this internal quantity to anything just yet",
                            "(it is read-only), so I'll have to ignore this assignment.",
                        ],
                        true,
                    );
                    self.get_x_next();
                } else if q == NUMBER_PRECISION as usize {
                    let (min, max) = (self.math.c.precision_min, self.math.c.precision_max);
                    let v = self.cur_exp_value_number();
                    if !(t == KNOWN && !v.less(min) && !v.greater(max)) {
                        let msg = format!("Bad '{}' has been ignored", self.internal_name_of(lhs));
                        let ns = self.internal[NUMBER_SYSTEM as usize]
                            .s
                            .clone()
                            .unwrap_or_else(|| (&b""[..]).into());
                        let h2 = format!(
                            "Currently I am using '{}'; the allowed precision range is [{},{}].",
                            String::from_utf8_lossy(&ns),
                            min.to_string_mp(),
                            max.to_string_mp()
                        );
                        self.back_error(
                            &msg,
                            &[
                                "Precision values are limited by the current numbersystem.",
                                &h2,
                            ],
                            true,
                        );
                        self.get_x_next();
                    } else {
                        self.set_internal_from_cur_exp(q);
                        if let Err(used) = self.math.set_precision(v) {
                            // retex's decimal numbers have at most 38 digits.
                            self.internal[q].n = used;
                            let msg = format!(
                                "Precision {} has been reduced to {}",
                                v.to_string_mp(),
                                used.to_string_mp()
                            );
                            self.error(
                                &msg,
                                &[
                                    "This MetaPost keeps at most 38 digits in a decimal number",
                                    "(MetaPost with decNumber allows 1000), so I'm using that many.",
                                ],
                                true,
                            );
                        }
                    }
                } else {
                    self.set_internal_from_cur_exp(q);
                }
            } else {
                self.disp_err(NodeId::NULL);
                let mut help = vec![
                    "I can't set this internal quantity to anything but a known",
                    "numeric value, so I'll have to ignore this assignment.",
                ];
                let msg = if self.internal[q].ty == KNOWN {
                    format!(
                        "Internal quantity `{}' must receive a known numeric value",
                        self.internal_name_of(lhs)
                    )
                } else {
                    help[1] = "string, so I'll have to ignore this assignment.";
                    format!(
                        "Internal quantity `{}' must receive a known string",
                        self.internal_name_of(lhs)
                    )
                };
                self.back_error(&msg, &help, true);
                self.get_x_next();
            }
        } else {
            let p = self.find_variable(lhs);
            if !p.is_null() {
                let q = self.stash_cur_exp();
                self.cur_exp.ty = self.und_type(p);
                self.recycle_value(p);
                self.set_ty(p, self.cur_exp.ty);
                let z = self.math.zero();
                self.set_value_number(p, z);
                self.make_exp_copy(p);
                let p = self.stash_cur_exp();
                self.unstash_cur_exp(q);
                self.make_eq(p);
            } else {
                let old = self.selector;
                self.selector = crate::mp::NEW_STRING;
                self.show_token_list(lhs, NodeId::NULL, 1000, 0);
                let s = self.make_string();
                self.selector = old;
                let msg = format!(
                    "Variable {} has been obliterated",
                    String::from_utf8_lossy(&s)
                );
                self.back_error(
                    &msg,
                    &[
                        "It seems you did a nasty thing---probably by accident,",
                        "but nevertheless you nearly hornswoggled me...",
                        "While I was evaluating the right-hand side of this",
                        "command, something happened, and the left-hand side",
                        "is no longer a variable! So I won't change anything.",
                    ],
                    true,
                );
                self.get_x_next();
            }
        }
        self.flush_node_list(lhs);
    }

    /// `set_internal_from_cur_exp`.
    fn set_internal_from_cur_exp(&mut self, q: usize) {
        if self.internal[q].ty == STRING_TYPE {
            self.internal[q].s = Some(self.cur_exp_str());
        } else {
            self.internal[q].n = self.cur_exp_value_number();
        }
    }

    fn announce_bad_equation(&mut self, lhs: NodeId) {
        let ts = |t: u16| {
            if t <= PAIR_TYPE {
                type_string(t)
            } else {
                "numeric".to_string()
            }
        };
        let msg = format!(
            "Equation cannot be performed ({}={})",
            ts(self.ty(lhs)),
            ts(self.cur_exp.ty)
        );
        self.disp_err(lhs);
        self.disp_err(NodeId::NULL);
        self.back_error(
            &msg,
            &[
                "I'm sorry, but I don't know how to make such things equal.",
                "(See the two expressions just above the error message.)",
            ],
            true,
        );
        self.get_x_next();
    }

    fn exclaim_inconsistent_equation(&mut self) {
        self.back_error(
            "Inconsistent equation",
            &[
                "The equation I just read contradicts what was said before.",
                "But don't worry; continue and I'll just ignore it.",
            ],
            true,
        );
        self.get_x_next();
    }

    /// `mp_make_eq`: equates capsule `lhs` to the current expression.
    pub fn make_eq(&mut self, lhs: NodeId) {
        let mut v = self.math.zero();
        loop {
            let t = self.ty(lhs);
            if t <= PAIR_TYPE {
                v = self.value_number(lhs);
            }
            match t {
                BOOLEAN_TYPE | STRING_TYPE | PEN_TYPE | PATH_TYPE | PICTURE_TYPE => {
                    if self.cur_exp.ty == t + UNKNOWN_TAG {
                        let mut ne = self.new_value();
                        match t {
                            BOOLEAN_TYPE => ne.data.n = v,
                            STRING_TYPE => ne.data.str = self.value_str(lhs),
                            PICTURE_TYPE => ne.data.node = self.value_node(lhs),
                            _ => ne.data.p = self.value_knot(lhs),
                        }
                        let n = self.cur_exp_node();
                        self.nonlinear_eq(&ne, n, false);
                        self.unstash_cur_exp(n);
                    } else if self.cur_exp.ty == t {
                        if self.cur_exp.ty <= STRING_TYPE {
                            if self.cur_exp.ty == STRING_TYPE {
                                let a = self.value_str(lhs).unwrap_or_else(|| (&b""[..]).into());
                                if *a != *self.cur_exp_str() {
                                    self.exclaim_inconsistent_equation();
                                } else {
                                    self.exclaim_redundant_equation();
                                }
                            } else if !v.equal(self.cur_exp_value_number()) {
                                self.exclaim_inconsistent_equation();
                            } else {
                                self.exclaim_redundant_equation();
                            }
                        } else {
                            self.back_error(
                                "Redundant or inconsistent equation",
                                &[
                                    "An equation between already-known quantities can't help.",
                                    "But don't worry; continue and I'll just ignore it.",
                                ],
                                true,
                            );
                            self.get_x_next();
                        }
                    } else {
                        self.announce_bad_equation(lhs);
                    }
                }
                t if is_unknown_type(t) => {
                    if self.cur_exp.ty == t - UNKNOWN_TAG {
                        let ce = self.cur_exp.clone();
                        self.nonlinear_eq(&ce, lhs, true);
                    } else if self.cur_exp.ty == t {
                        let n = self.cur_exp_node();
                        self.ring_merge(lhs, n);
                    } else if self.cur_exp.ty == PAIR_TYPE {
                        if t == UNKNOWN_PATH {
                            self.pair_to_path();
                            continue;
                        }
                    } else {
                        self.announce_bad_equation(lhs);
                    }
                }
                TRANSFORM_TYPE | COLOR_TYPE | CMYKCOLOR_TYPE | PAIR_TYPE => {
                    if self.cur_exp.ty == t {
                        let q = self.value_node(self.cur_exp_node());
                        let p = self.value_node(lhs);
                        let order: &[usize] = match t {
                            TRANSFORM_TYPE => &[5, 3, 4, 2, 1, 0],
                            COLOR_TYPE => &[2, 1, 0],
                            CMYKCOLOR_TYPE => &[3, 2, 1, 0],
                            _ => &[1, 0],
                        };
                        for &i in order {
                            let (l, r) = (self.part(p, i), self.part(q, i));
                            self.try_eq(l, r);
                        }
                    } else {
                        self.announce_bad_equation(lhs);
                    }
                }
                KNOWN | DEPENDENT | PROTO_DEPENDENT | INDEPENDENT => {
                    if self.cur_exp.ty >= KNOWN {
                        self.try_eq(lhs, NodeId::NULL);
                    } else {
                        self.announce_bad_equation(lhs);
                    }
                }
                _ => self.announce_bad_equation(lhs),
            }
            break;
        }
        self.check_arith();
        self.recycle_value(lhs);
        self.free_value_node(lhs);
    }

    /// `mp_try_eq`: equates value node `l` (in a capsule about to be
    /// recycled) with `r`, a part of the current expression, or with the
    /// current expression itself if `r` is null.
    pub fn try_eq(&mut self, l: NodeId, r: NodeId) {
        let mut t = self.ty(l);
        let mut p;
        let mut q;
        if t == KNOWN {
            let arg1 = self.value_number(l).negate();
            t = DEPENDENT;
            p = self.const_dependency(arg1);
            q = p;
        } else if t == INDEPENDENT {
            t = DEPENDENT;
            p = self.single_dependency(l);
            let v = self.dep_value(p).negate();
            self.nm(p).data.n = v;
            q = self.deps.dep_final;
        } else {
            p = self.dep_list(l);
            q = p;
            loop {
                let v = self.dep_value(q).negate();
                self.nm(q).data.n = v;
                if self.dep_info(q).is_null() {
                    break;
                }
                q = self.link(q);
            }
            let pd = self.prev_dep(l);
            let lq = self.link(q);
            self.set_link(pd, lq);
            self.set_prev_dep(lq, pd);
            self.set_ty(l, KNOWN);
        }
        'done1: {
            let (tt0, pp);
            if r.is_null() {
                if self.cur_exp.ty == KNOWN {
                    let v = self.value_number(q) + self.cur_exp_value_number();
                    self.nm(q).data.n = v;
                    break 'done1;
                }
                tt0 = self.cur_exp.ty;
                let n = self.cur_exp_node();
                pp = if tt0 == INDEPENDENT {
                    self.single_dependency(n)
                } else {
                    self.dep_list(n)
                };
            } else {
                if self.ty(r) == KNOWN {
                    let v = self.dep_value(q) + self.value_number(r);
                    self.nm(q).data.n = v;
                    break 'done1;
                }
                tt0 = self.ty(r);
                pp = if tt0 == INDEPENDENT {
                    self.single_dependency(r)
                } else {
                    self.dep_list(r)
                };
            }
            let (copied, tt) = if tt0 != INDEPENDENT {
                (false, tt0)
            } else {
                (true, DEPENDENT)
            };
            self.deps.watch_coefs = false;
            if t == tt {
                p = self.p_plus_q(p, pp, t);
            } else if t == PROTO_DEPENDENT {
                let u = self.math.c.unity_t;
                p = self.p_plus_fq(p, u, pp, PROTO_DEPENDENT, DEPENDENT);
            } else {
                q = p;
                while !self.dep_info(q).is_null() {
                    let x = self.dep_value(q).fraction_to_round_scaled();
                    self.set_dep_value(q, x);
                    q = self.link(q);
                }
                t = PROTO_DEPENDENT;
                p = self.p_plus_q(p, pp, t);
            }
            self.deps.watch_coefs = true;
            if copied {
                self.flush_node_list(pp);
            }
        }
        if self.dep_info(p).is_null() {
            let absp = self.value_number(p).abs();
            if absp.greater(self.math.c.equation_threshold_t) {
                let msg = format!(
                    "Inconsistent equation (off by {})",
                    self.value_number(p).to_string_mp()
                );
                self.back_error(
                    &msg,
                    &[
                        "The equation I just read contradicts what was said before.",
                        "But don't worry; continue and I'll just ignore it.",
                    ],
                    true,
                );
                self.get_x_next();
            } else if r.is_null() {
                self.exclaim_redundant_equation();
            }
            self.free_dep_node(p);
        } else {
            self.linear_eq(p, t);
            if r.is_null() && self.cur_exp.ty != KNOWN {
                let pp = self.cur_exp_node();
                if self.ty(pp) == KNOWN {
                    let v = self.value_number(pp);
                    self.set_cur_exp_value_number(v);
                    self.cur_exp.ty = KNOWN;
                    self.free_value_node(pp);
                }
            }
        }
    }

    /// `mp_scan_declared_variable`: a declared variable as a token list.
    pub fn scan_declared_variable(&mut self) -> NodeId {
        self.get_symbol();
        let x = self.cur_sym;
        if self.cur_cmd != TAG_TOKEN {
            self.clear_symbol(x, false);
        }
        let h = self.get_symbolic_node();
        self.set_value_sym(h, x);
        let mut t = h;
        loop {
            self.get_x_next();
            if self.cur_sym.is_null() {
                break;
            }
            if self.cur_cmd != TAG_TOKEN && self.cur_cmd != INTERNAL_QUANTITY {
                if self.cur_cmd == LEFT_BRACKET {
                    let ll = self.cur_sym;
                    self.get_x_next();
                    if self.cur_cmd == RIGHT_BRACKET {
                        self.cur_sym = COLLECTIVE_SUBSCRIPT;
                    } else {
                        self.back_input();
                        self.cur_sym = ll;
                        self.cur_cmd = LEFT_BRACKET;
                        break;
                    }
                } else {
                    break;
                }
            }
            let n = self.get_symbolic_node();
            self.set_link(t, n);
            t = n;
            let s = self.cur_sym;
            self.set_value_sym(t, s);
            let m = self.cur_sym_mod;
            self.set_name_type(t, m);
        }
        if self.eq_type(x) % OUTER_TAG != TAG_TOKEN {
            self.clear_symbol(x, false);
        }
        if self.equiv_node(x).is_null() {
            self.new_root(x);
        }
        h
    }

    /// `mp_do_type_declaration`.
    fn do_type_declaration(&mut self) {
        let t = if self.cur_mod() >= TRANSFORM_TYPE as i32 {
            self.cur_mod() as u16
        } else {
            self.cur_mod() as u16 + UNKNOWN_TAG
        };
        loop {
            let p = self.scan_declared_variable();
            let root = self.equiv_node(self.value_sym(p));
            let l = self.link(p);
            self.flush_variable(root, l, false);
            let q = self.find_variable(p);
            if !q.is_null() {
                self.set_ty(q, t);
                let z = self.math.zero();
                self.set_value_number(q, z);
            } else {
                self.back_error(
                    "Declared variable conflicts with previous vardef",
                    &[
                        "You can't use, e.g., `numeric foo[]' after `vardef foo'.",
                        "Proceed, and I'll ignore the illegal redeclaration.",
                    ],
                    true,
                );
                self.get_x_next();
            }
            self.flush_node_list(p);
            if self.cur_cmd < COMMA {
                let mut help = vec![
                    "Variables in declarations must consist entirely of",
                    "names and collective subscripts, e.g., `x[]a'.",
                    "Are you trying to use a reserved word in a variable name?",
                    "I'm going to discard the junk I found here,",
                    "up to the next comma or the end of the declaration.",
                ];
                if self.cur_cmd == NUMERIC_TOKEN {
                    help[2] = "Explicit subscripts like `x15a' aren't permitted.";
                }
                self.back_error(
                    "Illegal suffix of declared variable will be flushed",
                    &help,
                    true,
                );
                self.get_x_next();
                self.scanner_status = FLUSHING;
                loop {
                    self.get_t_next();
                    if self.cur_cmd >= COMMA {
                        break;
                    }
                }
                self.scanner_status = NORMAL;
            }
            if self.cur_cmd > COMMA {
                break;
            }
        }
    }

    /// `mp_main_control`: statements until `end`.
    pub fn main_control(&mut self) {
        loop {
            self.do_statement();
            if self.cur_cmd == END_GROUP {
                self.error(
                    "Extra `endgroup'",
                    &[
                        "I'm not currently working on a `begingroup',",
                        "so I had better not try to end anything.",
                    ],
                    true,
                );
                let v = self.new_value();
                self.flush_cur_exp(v);
            }
            if self.cur_cmd == STOP {
                break;
            }
        }
    }

    /// The symbol of `cur_sym` (for commands that take one).
    pub fn cur_symbol(&self) -> SymId {
        self.cur_sym
    }
}
