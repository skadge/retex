//! Commands (`mp.w`, "Commands"): `randomseed`, `inner`/`outer`,
//! `delimiters`, `interim`, `let`, `newinternal`, the `show` commands,
//! `addto`, `clip`/`setbounds`, `shipout`, messages, `write` and
//! `special`.

use crate::Mp;
use crate::codes::*;
use crate::edges::{has_color, has_pen};
use crate::mp::*;
use crate::node::NodeId;
use crate::sym::SymId;

/// `show_token_code`.
pub const SHOW_TOKEN_CODE: i32 = 0;
/// `show_stats_code`.
pub const SHOW_STATS_CODE: i32 = 1;
/// `show_code`.
pub const SHOW_CODE: i32 = 2;
/// `show_var_code`.
pub const SHOW_VAR_CODE: i32 = 3;
/// `show_dependencies_code`.
pub const SHOW_DEPENDENCIES_CODE: i32 = 4;
/// `double_path_code`.
pub const DOUBLE_PATH_CODE: i32 = 0;
/// `contour_code`.
pub const CONTOUR_CODE: i32 = 1;
/// `also_code`.
pub const ALSO_CODE: i32 = 2;
/// `with_mp_pre_script`.
pub const WITH_PRE_SCRIPT: u16 = 11;
/// `with_mp_post_script`.
pub const WITH_POST_SCRIPT: u16 = 13;
/// `message_code`.
pub const MESSAGE_CODE: i32 = 0;
/// `err_message_code`.
pub const ERR_MESSAGE_CODE: i32 = 1;
/// `err_help_code`.
pub const ERR_HELP_CODE: i32 = 2;
/// `filename_template_code`.
pub const FILENAME_TEMPLATE_CODE: i32 = 3;

use crate::edges::{CMYK_MODEL, GREY_MODEL, NO_MODEL, RGB_MODEL, UNINITIALIZED_MODEL};

impl Mp {
    /// `mp_do_random_seed`.
    pub(crate) fn do_random_seed(&mut self) {
        let v = self.new_value();
        self.get_x_next();
        if self.cur_cmd != ASSIGNMENT {
            self.back_error(
                "Missing `:=' has been inserted",
                &["Always say `randomseed:=<numeric expression>'."],
                true,
            );
        }
        self.get_x_next();
        self.scan_expression();
        if self.cur_exp.ty != KNOWN {
            self.disp_err(NodeId::NULL);
            self.back_error(
                "Unknown value will be ignored",
                &[
                    "Your expression was too random for me to handle,",
                    "so I won't change the random seed just now.",
                ],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
        } else {
            let s = self.cur_exp_value_number().to_scaled();
            self.math.init_randoms(s);
            if self.selector >= LOG_ONLY && self.selector < WRITE_FILE {
                self.old_setting = self.selector;
                self.selector = LOG_ONLY;
                self.print_nl("{randomseed:=");
                let n = self.cur_exp_value_number();
                self.print_number(n);
                self.print_char(b'}');
                self.print_nl("");
                self.selector = self.old_setting;
            }
        }
    }

    /// `mp_do_protection`: `inner` and `outer`.
    pub(crate) fn do_protection(&mut self) {
        let m = self.cur_mod();
        loop {
            self.get_symbol();
            let s = self.cur_sym;
            let t = self.eq_type(s);
            if m == 0 {
                if t >= OUTER_TAG {
                    self.set_eq_type(s, t - OUTER_TAG);
                }
            } else if t < OUTER_TAG {
                self.set_eq_type(s, t + OUTER_TAG);
            }
            self.get_x_next();
            if self.cur_cmd != COMMA {
                break;
            }
        }
    }

    /// `mp_def_delims`: `delimiters`.
    pub(crate) fn def_delims(&mut self) {
        self.get_clear_symbol();
        let l = self.cur_sym;
        self.get_clear_symbol();
        let r = self.cur_sym;
        self.set_eq_type(l, LEFT_DELIMITER);
        self.set_equiv_sym(l, r);
        self.set_eq_type(r, RIGHT_DELIMITER);
        self.set_equiv_sym(r, l);
        self.get_x_next();
    }

    /// `mp_check_delimiter`: a right delimiter is mandatory here.
    pub(crate) fn check_delimiter(&mut self, l_delim: SymId, r_delim: SymId) {
        if self.cur_cmd == RIGHT_DELIMITER && self.equiv_sym(self.cur_sym) == l_delim {
            return;
        }
        let t = String::from_utf8_lossy(&self.text(r_delim)).into_owned();
        if self.cur_sym != r_delim {
            let msg = format!("Missing `{t}' has been inserted");
            self.back_error(
                &msg,
                &[
                    "I found no right delimiter to match a left one. So I've",
                    "put one in, behind the scenes; this may fix the problem.",
                ],
                true,
            );
        } else {
            let msg = format!("The token `{t}' is no longer a right delimiter");
            self.error(
                &msg,
                &[
                    "Strange: This token has lost its former meaning!",
                    "I'll read it as a right delimiter this time;",
                    "but watch out, I'll probably miss it later.",
                ],
                true,
            );
        }
    }

    /// `mp_do_interim`.
    pub(crate) fn do_interim(&mut self) {
        self.get_x_next();
        if self.cur_cmd != INTERNAL_QUANTITY {
            let name = if self.cur_sym.is_null() {
                "(%CAPSULE)".to_string()
            } else {
                String::from_utf8_lossy(&self.text(self.cur_sym)).into_owned()
            };
            let msg = format!("The token `{name}' isn't an internal quantity");
            self.back_error(
                &msg,
                &["Something like `tracingonline' should follow `interim'."],
                true,
            );
        } else {
            let q = self.cur_mod() as usize;
            self.save_internal(q);
            self.back_input();
        }
        self.do_statement();
    }

    /// `mp_do_let`.
    pub(crate) fn do_let(&mut self) {
        self.get_symbol();
        let l = self.cur_sym;
        self.get_x_next();
        if self.cur_cmd != EQUALS && self.cur_cmd != ASSIGNMENT {
            self.back_error(
                "Missing `=' has been inserted",
                &[
                    "You should have said `let symbol = something'.",
                    "But don't worry; I'll pretend that an equals sign",
                    "was present. The next token I read will be `something'.",
                ],
                true,
            );
        }
        self.get_symbol();
        let is_macro = matches!(
            self.cur_cmd,
            DEFINED_MACRO
                | SECONDARY_PRIMARY_MACRO
                | TERTIARY_SECONDARY_MACRO
                | EXPRESSION_TERTIARY_MACRO
        );
        if is_macro {
            let n = self.cur_mod_node;
            self.add_mac_ref(n);
        }
        self.clear_symbol(l, false);
        self.set_eq_type(l, self.cur_cmd);
        if self.cur_cmd == TAG_TOKEN {
            self.set_equiv(l, 0);
        } else if is_macro {
            let n = self.cur_mod_node;
            self.set_equiv_node(l, n);
        } else if self.cur_cmd == LEFT_DELIMITER || self.cur_cmd == RIGHT_DELIMITER {
            let s = self.equiv_sym(self.cur_sym);
            self.set_equiv_sym(l, s);
        } else {
            let m = self.cur_mod();
            self.set_equiv(l, m);
        }
        self.get_x_next();
    }

    /// `mp_do_new_internal`.
    pub(crate) fn do_new_internal(&mut self) {
        let mut the_type = KNOWN;
        self.get_x_next();
        if self.cur_cmd == TYPE_NAME && self.cur_mod() == STRING_TYPE as i32 {
            the_type = STRING_TYPE;
        } else if !(self.cur_cmd == TYPE_NAME && self.cur_mod() == NUMERIC_TYPE as i32) {
            self.back_input();
        }
        loop {
            if self.int_ptr + 1 >= self.internal.len() {
                let z = self.math.zero();
                let l = self.internal.len() + self.internal.len() / 4;
                self.internal.resize(
                    l,
                    Internal {
                        ty: 0,
                        n: z,
                        s: None,
                        name: Vec::new(),
                    },
                );
            }
            self.get_clear_symbol();
            self.int_ptr += 1;
            let s = self.cur_sym;
            self.set_eq_type(s, INTERNAL_QUANTITY);
            self.set_equiv(s, self.int_ptr as i32);
            let i = self.int_ptr;
            self.internal[i].name = self.text(s);
            if the_type == STRING_TYPE {
                self.internal[i].s = Some((&b""[..]).into());
            } else {
                self.internal[i].n = self.math.zero();
            }
            self.internal[i].ty = the_type;
            self.get_x_next();
            if self.cur_cmd != COMMA {
                break;
            }
        }
    }

    /// `mp_do_show`.
    fn do_show(&mut self) {
        loop {
            let v = self.new_value();
            self.get_x_next();
            self.scan_expression();
            self.print_nl(">> ");
            self.print_exp(NodeId::NULL, 2);
            self.flush_cur_exp(v);
            if self.cur_cmd != COMMA {
                break;
            }
        }
    }

    /// `mp_disp_token`.
    fn disp_token(&mut self) {
        self.print_nl("> ");
        if self.cur_sym.is_null() {
            if self.cur_cmd == NUMERIC_TOKEN {
                let n = self.cur_mod_n;
                self.print_number(n);
            } else if self.cur_cmd == CAPSULE_TOKEN {
                let n = self.cur_mod_node;
                self.print_capsule(n);
            } else {
                self.print_char(b'"');
                let s = self
                    .cur_mod_str
                    .clone()
                    .unwrap_or_else(|| (&b""[..]).into());
                self.print_str(&s);
                self.print_char(b'"');
            }
        } else {
            let t = self.text(self.cur_sym);
            self.print_str(&t);
            self.print_char(b'=');
            if self.eq_type(self.cur_sym) >= OUTER_TAG {
                self.print("(outer) ");
            }
            let (c, m) = (self.cur_cmd as i32, self.cur_mod());
            self.print_cmd_mod(c, m);
            if self.cur_cmd == DEFINED_MACRO {
                self.print_ln();
                let n = self.cur_mod_node;
                self.show_macro(n, NodeId::NULL, 100000);
            }
        }
    }

    /// `mp_disp_var`: an abbreviated account of a variable.
    fn disp_var(&mut self, p: NodeId) {
        if self.ty(p) == STRUCTURED {
            let mut q = self.attr_head(p);
            loop {
                self.disp_var(q);
                q = self.link(q);
                if q == self.end_attr {
                    break;
                }
            }
            let mut q = self.subscr_head(p);
            while self.name_type(q) == SUBSCR {
                self.disp_var(q);
                q = self.link(q);
            }
        } else if self.ty(p) >= UNSUFFIXED_MACRO {
            self.print_nl("");
            self.print_variable_name(p);
            if self.ty(p) > UNSUFFIXED_MACRO {
                self.print("@#");
            }
            self.print("=macro:");
            let n = if self.file_offset as i32 >= self.max_print_line as i32 - 20 {
                5
            } else {
                self.max_print_line as i32 - self.file_offset as i32 - 15
            };
            let v = self.value_node(p);
            self.show_macro(v, NodeId::NULL, n);
        } else if self.ty(p) != UNDEFINED {
            self.print_nl("");
            self.print_variable_name(p);
            self.print_char(b'=');
            self.print_exp(p, 0);
        }
    }

    /// `mp_do_show_whatever`.
    pub(crate) fn do_show_whatever(&mut self) {
        match self.cur_mod() {
            SHOW_TOKEN_CODE => loop {
                self.get_t_next();
                self.disp_token();
                self.get_x_next();
                if self.cur_cmd != COMMA {
                    break;
                }
            },
            SHOW_STATS_CODE => {
                self.print_nl("Memory usage ");
                self.print_int(0);
                self.print_ln();
                self.print_nl("String usage ");
                self.print_int(0);
                self.print_char(b'&');
                self.print_int(0);
                self.print_ln();
                self.get_x_next();
            }
            SHOW_CODE => self.do_show(),
            SHOW_VAR_CODE => loop {
                self.get_t_next();
                if !self.cur_sym.is_null()
                    && self.cur_sym_mod == 0
                    && self.cur_cmd == TAG_TOKEN
                    && (self.cur_mod() != 0 || !self.cur_mod_node.is_null())
                {
                    let n = self.cur_mod_node;
                    self.disp_var(n);
                } else {
                    self.disp_token();
                }
                self.get_x_next();
                if self.cur_cmd != COMMA {
                    break;
                }
            },
            _ => {
                let mut p = self.link(self.dep_head);
                while p != self.dep_head {
                    if self.interesting(p) {
                        self.print_nl("");
                        self.print_variable_name(p);
                        if self.ty(p) == DEPENDENT {
                            self.print_char(b'=');
                        } else {
                            self.print(" = ");
                        }
                        let (d, t) = (self.dep_list(p), self.ty(p));
                        self.print_dependency(d, t);
                    }
                    p = self.dep_list(p);
                    while !self.dep_info(p).is_null() {
                        p = self.link(p);
                    }
                    p = self.link(p);
                }
                self.get_x_next();
            }
        }
        if self.internal_value(SHOWSTOPPING).positive() {
            let help: &[&str] = if self.interaction < ERROR_STOP_MODE {
                self.error_count -= 1;
                &[]
            } else {
                &["This isn't an error message; I'm just showing something."]
            };
            if self.cur_cmd == SEMICOLON {
                self.error("OK", help, true);
            } else {
                self.back_error("OK", help, true);
                self.get_x_next();
            }
        }
    }

    fn clear_obj_color(&mut self, p: NodeId) {
        let z = self.math.zero();
        let g = self.grm(p);
        g.red = z;
        g.green = z;
        g.blue = z;
        g.black = z;
        g.color_model = UNINITIALIZED_MODEL;
    }

    fn color_val(&self, v: crate::number::Number) -> crate::number::Number {
        if v.negative() {
            self.math.zero()
        } else if v.greater(self.math.c.unity_t) {
            self.math.c.unity_t
        } else {
            v
        }
    }

    /// Transfers the current expression's colour to object `cp` (the
    /// sections "Transfer a ... from the current expression").
    fn transfer_color(&mut self, cp: NodeId, model: i32) {
        match model {
            RGB_MODEL => {
                let q = self.value_node(self.cur_exp_node());
                self.clear_obj_color(cp);
                let (r, g, b) = (
                    self.color_val(self.value_number(self.part(q, 0))),
                    self.color_val(self.value_number(self.part(q, 1))),
                    self.color_val(self.value_number(self.part(q, 2))),
                );
                let o = self.grm(cp);
                o.color_model = RGB_MODEL;
                o.red = r;
                o.green = g;
                o.blue = b;
            }
            CMYK_MODEL => {
                let q = self.value_node(self.cur_exp_node());
                let (c, m, y, k) = (
                    self.color_val(self.value_number(self.part(q, 0))),
                    self.color_val(self.value_number(self.part(q, 1))),
                    self.color_val(self.value_number(self.part(q, 2))),
                    self.color_val(self.value_number(self.part(q, 3))),
                );
                let o = self.grm(cp);
                o.red = c;
                o.green = m;
                o.blue = y;
                o.black = k;
                o.color_model = CMYK_MODEL;
            }
            GREY_MODEL => {
                let qq = self.cur_exp_value_number();
                self.clear_obj_color(cp);
                let g = self.color_val(qq);
                let o = self.grm(cp);
                o.color_model = GREY_MODEL;
                o.red = g;
            }
            NO_MODEL => {
                self.clear_obj_color(cp);
                self.grm(cp).color_model = NO_MODEL;
            }
            _ => {
                self.clear_obj_color(cp);
                self.grm(cp).color_model = UNINITIALIZED_MODEL;
            }
        }
    }

    fn first_colored(&self, p: NodeId) -> NodeId {
        let mut cp = p;
        while !cp.is_null() {
            if has_color(self.ty(cp)) {
                break;
            }
            cp = self.link(cp);
        }
        cp
    }

    #[allow(clippy::nonminimal_bool)] // as in mp.w
    fn is_invalid_with_list(&self, t: u16) -> bool {
        let ct = self.cur_exp.ty;
        (t == WITH_PRE_SCRIPT && ct != STRING_TYPE)
            || (t == WITH_POST_SCRIPT && ct != STRING_TYPE)
            || (t == UNINITIALIZED_MODEL as u16
                && ct != CMYKCOLOR_TYPE
                && ct != COLOR_TYPE
                && ct != KNOWN
                && ct != BOOLEAN_TYPE)
            || (t == CMYK_MODEL as u16 && ct != CMYKCOLOR_TYPE)
            || (t == RGB_MODEL as u16 && ct != COLOR_TYPE)
            || (t == GREY_MODEL as u16 && ct != KNOWN)
            || (t == PEN_TYPE && ct != t)
            || (t == PICTURE_TYPE && ct != t)
    }

    /// `mp_scan_with_list`: the `with` clauses, applied to the objects of
    /// list `p`.
    pub(crate) fn scan_with_list(&mut self, p: NodeId) {
        let void = NodeId::VOID;
        let (mut cp, mut pp, mut dp, mut ap, mut bp) = (void, void, void, void, void);
        while self.cur_cmd == WITH_OPTION {
            let t = self.cur_mod() as u16;
            self.get_x_next();
            if t != NO_MODEL as u16 {
                self.scan_expression();
            }
            if self.is_invalid_with_list(t) {
                let v = self.new_value();
                self.disp_err(NodeId::NULL);
                let h0 = match t {
                    WITH_PRE_SCRIPT => "Next time say `withprescript <known string expression>';",
                    WITH_POST_SCRIPT => "Next time say `withpostscript <known string expression>';",
                    PICTURE_TYPE => "Next time say `dashed <known picture expression>';",
                    t if t == UNINITIALIZED_MODEL as u16 => {
                        "Next time say `withcolor <known color expression>';"
                    }
                    t if t == RGB_MODEL as u16 => {
                        "Next time say `withrgbcolor <known color expression>';"
                    }
                    t if t == CMYK_MODEL as u16 => {
                        "Next time say `withcmykcolor <known cmykcolor expression>';"
                    }
                    t if t == GREY_MODEL as u16 => {
                        "Next time say `withgreyscale <known numeric expression>';"
                    }
                    _ => "Next time say `withpen <known pen expression>';",
                };
                self.back_error(
                    "Improper type",
                    &[
                        h0,
                        "I'll ignore the bad `with' clause and look for another.",
                    ],
                    true,
                );
                self.get_x_next();
                self.flush_cur_exp(v);
                continue;
            }
            let is_color = [
                UNINITIALIZED_MODEL,
                RGB_MODEL,
                CMYK_MODEL,
                GREY_MODEL,
                NO_MODEL,
            ]
            .iter()
            .any(|&m| t == m as u16);
            if is_color {
                if cp == void {
                    cp = self.first_colored(p);
                }
                if !cp.is_null() {
                    let model = if t == UNINITIALIZED_MODEL as u16 {
                        match self.cur_exp.ty {
                            COLOR_TYPE => RGB_MODEL,
                            CMYKCOLOR_TYPE => CMYK_MODEL,
                            KNOWN => GREY_MODEL,
                            _ if self.cur_exp_value_boolean() == FALSE_CODE as i32 => NO_MODEL,
                            _ if self.cur_exp_value_boolean() == TRUE_CODE as i32 => {
                                UNINITIALIZED_MODEL
                            }
                            _ => -1,
                        }
                    } else {
                        t as i32
                    };
                    if model >= 0 {
                        self.transfer_color(cp, model);
                    }
                }
                if t != NO_MODEL as u16 {
                    let v = self.new_value();
                    self.flush_cur_exp(v);
                }
            } else if t == PEN_TYPE {
                if pp == void {
                    pp = p;
                    while !pp.is_null() {
                        if has_pen(self.ty(pp)) {
                            break;
                        }
                        pp = self.link(pp);
                    }
                }
                if !pp.is_null() {
                    let old = self.gr(pp).pen_p;
                    if !old.is_null() {
                        self.toss_knot_list(old);
                    }
                    let k = self.cur_exp_knot();
                    self.grm(pp).pen_p = k;
                    self.cur_exp.ty = VACUOUS;
                }
            } else if t == WITH_PRE_SCRIPT || t == WITH_POST_SCRIPT {
                let s = self.cur_exp_str();
                if !s.is_empty() {
                    let target = if t == WITH_PRE_SCRIPT {
                        &mut ap
                    } else {
                        &mut bp
                    };
                    if *target == void {
                        *target = p;
                    }
                    let mut x = *target;
                    while !x.is_null() && !has_color(self.ty(x)) {
                        x = self.link(x);
                    }
                    *target = x;
                    if !x.is_null() {
                        let old = if t == WITH_PRE_SCRIPT {
                            self.gr(x).pre_script.clone()
                        } else {
                            self.gr(x).post_script.clone()
                        };
                        let new: crate::node::Str = match old {
                            Some(o) => {
                                let mut v = Vec::new();
                                if t == WITH_PRE_SCRIPT {
                                    v.extend_from_slice(&s);
                                    v.push(13);
                                    v.extend_from_slice(&o);
                                } else {
                                    v.extend_from_slice(&o);
                                    v.push(13);
                                    v.extend_from_slice(&s);
                                }
                                v.into()
                            }
                            None => s,
                        };
                        if t == WITH_PRE_SCRIPT {
                            self.grm(x).pre_script = Some(new);
                        } else {
                            self.grm(x).post_script = Some(new);
                        }
                        self.cur_exp.ty = VACUOUS;
                    }
                }
            } else {
                if dp == void {
                    dp = p;
                    while !dp.is_null() {
                        if self.ty(dp) == STROKED_NODE_TYPE {
                            break;
                        }
                        dp = self.link(dp);
                    }
                }
                if !dp.is_null() {
                    let old = self.gr(dp).dash_p;
                    if !old.is_null() {
                        self.delete_edge_ref(old);
                    }
                    let n = self.cur_exp_node();
                    let d = self.make_dashes(n);
                    let u = self.math.c.unity_t;
                    let g = self.grm(dp);
                    g.dash_p = d;
                    g.dash_scale = u;
                    self.cur_exp.ty = VACUOUS;
                }
            }
        }
        if cp.0 > void.0 {
            let src = self.gr(cp).clone();
            let mut q = self.link(cp);
            while !q.is_null() {
                if has_color(self.ty(q)) {
                    let g = self.grm(q);
                    g.red = src.red;
                    g.green = src.green;
                    g.blue = src.blue;
                    g.black = src.black;
                    g.color_model = src.color_model;
                }
                q = self.link(q);
            }
        }
        if pp.0 > void.0 {
            let mut q = self.link(pp);
            while !q.is_null() {
                if has_pen(self.ty(q)) {
                    let old = self.gr(q).pen_p;
                    if !old.is_null() {
                        self.toss_knot_list(old);
                    }
                    let src = self.gr(pp).pen_p;
                    let c = self.copy_pen(src);
                    self.grm(q).pen_p = c;
                }
                q = self.link(q);
            }
        }
        if dp.0 > void.0 {
            let mut q = self.link(dp);
            while !q.is_null() {
                if self.ty(q) == STROKED_NODE_TYPE {
                    let old = self.gr(q).dash_p;
                    if !old.is_null() {
                        self.delete_edge_ref(old);
                    }
                    let d = self.gr(dp).dash_p;
                    let u = self.math.c.unity_t;
                    let g = self.grm(q);
                    g.dash_p = d;
                    g.dash_scale = u;
                    if !d.is_null() {
                        self.add_edge_ref(d);
                    }
                }
                q = self.link(q);
            }
        }
    }

    /// `mp_find_edges_var`: the edge structure of picture variable `t`,
    /// made private to it.
    fn find_edges_var(&mut self, t: NodeId) -> NodeId {
        let p = self.find_variable(t);
        let mut cur_edges = NodeId::NULL;
        if p.is_null() {
            let old = self.selector;
            self.selector = NEW_STRING;
            self.show_token_list(t, NodeId::NULL, 1000, 0);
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
        } else if self.ty(p) != PICTURE_TYPE {
            let old = self.selector;
            self.selector = NEW_STRING;
            self.show_token_list(t, NodeId::NULL, 1000, 0);
            let s = self.make_string();
            self.selector = old;
            let msg = format!(
                "Variable {} is the wrong type({})",
                String::from_utf8_lossy(&s),
                crate::values::type_string(self.ty(p))
            );
            self.back_error(
                &msg,
                &[
                    "I was looking for a \"known\" picture variable.",
                    "So I'll not change anything just now.",
                ],
                true,
            );
            self.get_x_next();
        } else {
            let v = self.value_node(p);
            let e = self.private_edges(v);
            self.set_value_node(p, e);
            cur_edges = e;
        }
        self.flush_node_list(t);
        cur_edges
    }

    /// `mp_start_draw_cmd`: the picture variable and the expression of
    /// `addto` or `clip`; `last_add_type` gets the separator's modifier.
    fn start_draw_cmd(&mut self, sep: u16) -> NodeId {
        let mut lhv = NodeId::NULL;
        let mut add_type = 0;
        self.get_x_next();
        self.var_flag = sep as i32;
        self.scan_primary();
        if self.cur_exp.ty != TOKEN_LIST {
            let v = self.new_value();
            self.disp_err(NodeId::NULL);
            self.back_error(
                "Not a suitable variable",
                &[
                    "At this point I needed to see the name of a picture variable.",
                    "(Or perhaps you have indeed presented me with one; I might",
                    "have missed it, if it wasn't followed by the proper token.)",
                    "So I'll not change anything just now.",
                ],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
        } else {
            lhv = self.cur_exp_node();
            add_type = self.cur_mod();
            self.cur_exp.ty = VACUOUS;
            self.get_x_next();
            self.scan_expression();
        }
        self.last_add_type = add_type;
        lhv
    }

    fn not_a_cycle(&mut self) {
        self.back_error(
            "Not a cycle",
            &[
                "That contour should have ended with `..cycle' or `&cycle'.",
                "So I'll not change anything just now.",
            ],
            true,
        );
        self.get_x_next();
    }

    /// `mp_do_bounds`: `clip` and `setbounds`.
    pub(crate) fn do_bounds(&mut self) {
        let m = self.cur_mod() as u16;
        let lhv = self.start_draw_cmd(TO_TOKEN);
        if lhv.is_null() {
            return;
        }
        let lhe = self.find_edges_var(lhv);
        if lhe.is_null() {
            let v = self.new_value();
            self.flush_cur_exp(v);
        } else if self.cur_exp.ty != PATH_TYPE {
            let v = self.new_value();
            self.disp_err(NodeId::NULL);
            self.back_error(
                "Improper `clip'",
                &[
                    "This expression should have specified a known path.",
                    "So I'll not change anything just now.",
                ],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
        } else if self.k(self.cur_exp_knot()).left_type == ENDPOINT {
            self.not_a_cycle();
        } else {
            let k = self.cur_exp_knot();
            let p = self.new_bounds_node(k, m);
            let el = self.edge_list(lhe);
            let l = self.link(el);
            self.set_link(p, l);
            self.set_link(el, p);
            if self.obj_tail(lhe) == el {
                self.ehm(lhe).obj_tail = p;
            }
            let stop = if m == START_CLIP_NODE_TYPE {
                STOP_CLIP_NODE_TYPE
            } else {
                STOP_BOUNDS_NODE_TYPE
            };
            let p = self.new_bounds_node(crate::knot::KnotId::NULL, stop);
            let ot = self.obj_tail(lhe);
            self.set_link(ot, p);
            self.ehm(lhe).obj_tail = p;
            self.init_bbox(lhe);
        }
    }

    /// `mp_do_add_to`: `addto`.
    pub(crate) fn do_add_to(&mut self) {
        let lhv = self.start_draw_cmd(THING_TO_ADD);
        let add_type = self.last_add_type;
        if lhv.is_null() {
            return;
        }
        let mut p = NodeId::NULL;
        let mut e = NodeId::NULL;
        if add_type == ALSO_CODE {
            if self.cur_exp.ty != PICTURE_TYPE {
                let v = self.new_value();
                self.disp_err(NodeId::NULL);
                self.back_error(
                    "Improper `addto'",
                    &[
                        "This expression should have specified a known picture.",
                        "So I'll not change anything just now.",
                    ],
                    true,
                );
                self.get_x_next();
                self.flush_cur_exp(v);
            } else {
                let n = self.cur_exp_node();
                e = self.private_edges(n);
                self.cur_exp.ty = VACUOUS;
                p = self.link(self.edge_list(e));
            }
        } else {
            if self.cur_exp.ty == PAIR_TYPE {
                self.pair_to_path();
            }
            if self.cur_exp.ty != PATH_TYPE {
                let v = self.new_value();
                self.disp_err(NodeId::NULL);
                self.back_error(
                    "Improper `addto'",
                    &[
                        "This expression should have specified a known path.",
                        "So I'll not change anything just now.",
                    ],
                    true,
                );
                self.get_x_next();
                self.flush_cur_exp(v);
            } else if add_type == CONTOUR_CODE {
                if self.k(self.cur_exp_knot()).left_type == ENDPOINT {
                    self.not_a_cycle();
                } else {
                    let k = self.cur_exp_knot();
                    p = self.new_fill_node(k);
                    self.cur_exp.ty = VACUOUS;
                }
            } else {
                let k = self.cur_exp_knot();
                p = self.new_stroked_node(k);
                self.cur_exp.ty = VACUOUS;
            }
        }
        self.scan_with_list(p);
        let lhe = self.find_edges_var(lhv);
        if lhe.is_null() {
            if e.is_null() && !p.is_null() {
                e = self.toss_gr_object(p);
            }
            if !e.is_null() {
                self.delete_edge_ref(e);
            }
        } else if add_type == ALSO_CODE {
            if !e.is_null() {
                let el = self.edge_list(e);
                if !self.link(el).is_null() {
                    let ot = self.obj_tail(lhe);
                    let first = self.link(el);
                    self.set_link(ot, first);
                    let et = self.obj_tail(e);
                    self.ehm(lhe).obj_tail = et;
                    self.ehm(e).obj_tail = el;
                    self.set_link(el, NodeId::NULL);
                    self.flush_dash_list(lhe);
                }
                self.toss_edges(e);
            }
        } else if !p.is_null() {
            let ot = self.obj_tail(lhe);
            self.set_link(ot, p);
            self.ehm(lhe).obj_tail = p;
            if add_type == DOUBLE_PATH_CODE && self.gr(p).pen_p.is_null() {
                let z = self.math.zero();
                let c = self.get_pen_circle(z);
                self.grm(p).pen_p = c;
            }
        }
    }

    /// `mp_do_ship_out`: `shipout`.
    pub(crate) fn do_ship_out(&mut self) {
        let v = self.new_value();
        self.get_x_next();
        self.scan_expression();
        if self.cur_exp.ty != PICTURE_TYPE {
            self.disp_err(NodeId::NULL);
            self.back_error(
                "Not a known picture",
                &["I can only output known pictures."],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
        } else {
            let mut c = self.internal_value(CHAR_CODE).round_unscaled() % 256;
            if c < 0 {
                c += 256;
            }
            self.store_width_info(c);
            let n = self.cur_exp_node();
            self.ship_out(n);
            self.flush_cur_exp(v);
        }
    }

    fn no_string_err(&mut self, s: &str) {
        self.disp_err(NodeId::NULL);
        self.back_error("Not a string", &[s], true);
        self.get_x_next();
    }

    /// `mp_do_message`: `message`, `errmessage`, `errhelp`,
    /// `filenametemplate`.
    pub(crate) fn do_message(&mut self) {
        let m = self.cur_mod();
        let v = self.new_value();
        self.get_x_next();
        self.scan_expression();
        if self.cur_exp.ty != STRING_TYPE {
            self.no_string_err("A message should be a known string expression.");
        } else {
            match m {
                MESSAGE_CODE => {
                    self.print_nl("");
                    let s = self.cur_exp_str();
                    self.print_str(&s);
                }
                ERR_MESSAGE_CODE => {
                    let s = self.cur_exp_str();
                    let msg: String = String::from_utf8_lossy(&s).chars().take(255).collect();
                    if self.err_help.is_some() {
                        self.use_err_help = true;
                        self.back_error(&msg, &[], true);
                    } else if self.long_help_seen {
                        self.back_error(&msg, &["(That was another `errmessage'.)"], true);
                    } else {
                        if self.interaction < ERROR_STOP_MODE {
                            self.long_help_seen = true;
                        }
                        self.back_error(
                            &msg,
                            &[
                                "This error message was generated by an `errmessage'",
                                "command, so I can't give any explicit help.",
                                "Pretend that you're Miss Marple: Examine all clues,",
                                "and deduce the truth by inspired guesses.",
                            ],
                            true,
                        );
                    }
                    self.get_x_next();
                    self.use_err_help = false;
                }
                ERR_HELP_CODE => {
                    let s = self.cur_exp_str();
                    self.err_help = if s.is_empty() { None } else { Some(s) };
                }
                _ => {
                    let s = self.cur_exp_str();
                    let t: crate::node::Str = if s.is_empty() {
                        (&b"%j.%c"[..]).into()
                    } else {
                        s
                    };
                    self.internal[OUTPUT_TEMPLATE as usize].s = Some(t);
                }
            }
        }
        self.flush_cur_exp(v);
    }

    /// `mp_do_write`: `write ... to ...`, in memory (the library keeps
    /// what is written; [`Mp::written_files`]).
    pub(crate) fn do_write(&mut self) {
        let v = self.new_value();
        self.get_x_next();
        self.scan_expression();
        if self.cur_exp.ty != STRING_TYPE {
            self.no_string_err("The text to be written should be a known string expression");
        } else if self.cur_cmd != TO_TOKEN {
            self.back_error(
                "Missing `to' clause",
                &["A write command should end with `to <filename>'"],
                true,
            );
            self.get_x_next();
        } else {
            let t = self.cur_exp_str();
            self.cur_exp.ty = VACUOUS;
            self.get_x_next();
            self.scan_expression();
            if self.cur_exp.ty != STRING_TYPE {
                self.no_string_err("I can't write to that file name.  It isn't a known string");
            } else {
                let name = String::from_utf8_lossy(&self.cur_exp_str()).into_owned();
                let n = match self
                    .wr_fname
                    .iter()
                    .position(|f| f.as_deref() == Some(name.as_str()))
                {
                    Some(n) => n,
                    None => {
                        let n = match self.wr_fname.iter().position(|f| f.is_none()) {
                            Some(n) => n,
                            None => {
                                self.wr_fname.push(None);
                                self.wr_file.push(Vec::new());
                                self.wr_path.push(None);
                                self.wr_fname.len() - 1
                            }
                        };
                        self.open_write_file(&name, n);
                        self.wr_fname[n] = Some(name);
                        self.wr_file[n].clear();
                        n
                    }
                };
                if &*t == b"\0" {
                    self.close_write_file(n);
                } else {
                    let old = self.selector;
                    self.selector = n as u32 + WRITE_FILE;
                    self.print_str(&t);
                    self.print_ln();
                    self.selector = old;
                }
            }
        }
        self.flush_cur_exp(v);
    }

    /// `mp_open_write_file`: asks the host where `write` file `n` goes (in
    /// the library, a file that cannot be written is a fatal error).
    fn open_write_file(&mut self, s: &str, n: usize) {
        self.str_scan_file(s.as_bytes());
        let (nm, a, e) = (
            self.cur_name.clone(),
            self.cur_area.clone(),
            self.cur_ext.clone(),
        );
        self.pack_file_name(&nm, &a, &e);
        let name = self.name_of_file.clone();
        let path = self
            .host
            .find_file(&name, "w", crate::files::FILETYPE_TEXT + n as i32);
        if path.is_none() {
            self.prompt_file_name("file name for write output", "");
        }
        self.wr_path[n] = path;
    }

    /// Ends a `write` file: its contents go to the host.
    pub(crate) fn close_write_file(&mut self, n: usize) {
        if let Some(name) = self.wr_fname[n].take() {
            let data = std::mem::take(&mut self.wr_file[n]);
            if let Some(path) = self.wr_path[n].take() {
                self.host.write_file(&path, &data);
            }
            self.written_files.push((name, data));
        }
    }

    /// Hands the `write` files still open to the host as they stand, as
    /// a file on disk would be at the end of a chunk.
    pub(crate) fn sync_write_files(&mut self) {
        for n in 0..self.wr_fname.len() {
            if let Some(path) = &self.wr_path[n] {
                self.host.write_file(path, &self.wr_file[n]);
            }
        }
    }

    /// Keeps a file the job wrote in [`Mp::written_files`], and hands it
    /// to the host where its `find_file` (mode `w`) puts it.
    pub(crate) fn store_written_file(&mut self, name: String, data: Vec<u8>, ftype: i32) {
        if let Some(path) = self.host.find_file(&name, "w", ftype) {
            self.host.write_file(&path, &data);
        }
        self.written_files.push((name, data));
    }

    /// `mp_do_special`.
    pub(crate) fn do_special(&mut self) {
        self.get_x_next();
        self.scan_expression();
        if self.cur_exp.ty != STRING_TYPE {
            self.disp_err(NodeId::NULL);
            self.back_error(
                "Unsuitable expression",
                &["Only known strings are allowed for output as specials."],
                true,
            );
            self.get_x_next();
        } else {
            let s = self.stash_cur_exp();
            let lp = self.last_pending;
            self.set_link(lp, s);
            self.last_pending = s;
            self.set_link(s, NodeId::NULL);
        }
    }

    fn do_map(&mut self) {
        self.get_x_next();
        self.scan_expression();
        if self.cur_exp.ty != STRING_TYPE {
            self.disp_err(NodeId::NULL);
            self.back_error(
                "Unsuitable expression",
                &["Only known strings can be map files or map lines."],
                true,
            );
            self.get_x_next();
        }
    }

    /// `mp_do_mapfile`: the library has no PostScript output: the map is
    /// not used.
    pub(crate) fn do_mapfile(&mut self) {
        self.do_map();
    }

    /// `mp_do_mapline`.
    pub(crate) fn do_mapline(&mut self) {
        self.do_map();
    }
}
