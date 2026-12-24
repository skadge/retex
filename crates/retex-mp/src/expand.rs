//! Expanding the next token: macro calls, conditionals and iterations
//! (`mp.w`, "Expanding the next token", "Conditional processing",
//! "Iterations").

use crate::Mp;
use crate::codes::*;
use crate::input::*;
use crate::node::NodeId;
use crate::number::Number;
use crate::sym::SymId;
use crate::vars::*;

/// `mp_min_command`.
pub const MIN_COMMAND: u16 = DEFINED_MACRO + 1;

/// `if_code`.
pub const IF_CODE: i32 = 1;
/// `fi_code`.
pub const FI_CODE: i32 = 2;
/// `else_code`.
pub const ELSE_CODE: i32 = 3;
/// `else_if_code`.
pub const ELSE_IF_CODE: i32 = 4;

/// What a loop iterates over (`loop_ptr->type`).
#[derive(Clone, Debug, PartialEq)]
pub enum LoopType {
    /// `NULL`: a list of values (`list` and `list_start`).
    List,
    /// `MP_VOID`: `forever`.
    Forever,
    /// `PROGRESSION_FLAG`: `value step step_size until final_value`.
    Progression,
    /// An edge header: the components of a picture.
    Picture(NodeId),
}

/// A loop (`mp_loop_data`).
#[derive(Clone, Debug)]
pub struct LoopData {
    /// `var`.
    pub var: SymId,
    /// `info`: the loop text.
    pub info: NodeId,
    /// `type`.
    pub ty: LoopType,
    /// `list`.
    pub list: NodeId,
    /// `list_start`.
    pub list_start: NodeId,
    /// `old_value`.
    pub old_value: Number,
    /// `value`.
    pub value: Number,
    /// `step_size`.
    pub step_size: Number,
    /// `final_value`.
    pub final_value: Number,
}

impl Mp {
    /// `check_expansion_depth`.
    fn check_expansion_depth(&mut self) {
        self.expand_depth_count += 1;
        if self.expand_depth_count >= self.expand_depth {
            if self.interaction == crate::mp::ERROR_STOP_MODE {
                self.interaction = crate::mp::SCROLL_MODE;
            }
            if self.log_opened {
                self.error(
                    "Maximum expansion depth reached",
                    &[
                        "Recursive macro expansion cannot be unlimited because of runtime",
                        "stack constraints. The limit is 10000 recursion levels in total.",
                    ],
                    true,
                );
            }
            self.history = crate::mp::FATAL_ERROR_STOP;
            self.jump_out();
        }
    }

    /// `mp_show_cmd_mod`: a command in braces, in the transcript.
    pub(crate) fn show_cmd_mod(&mut self, c: i32, m: i32) {
        self.begin_diagnostic();
        self.print_nl("{");
        self.print_cmd_mod(c, m);
        self.print_char(b'}');
        self.end_diagnostic(false);
    }

    /// `show_cur_cmd_mod`.
    pub(crate) fn show_cur_cmd_mod(&mut self) {
        let (c, m) = (self.cur_cmd as i32, self.cur_mod());
        self.show_cmd_mod(c, m);
    }

    /// `mp_expand`: the exotic expansion commands.
    pub(crate) fn expand(&mut self) {
        self.check_expansion_depth();
        if self
            .internal_value(TRACING_COMMANDS)
            .greater(self.math.c.unity_t)
            && self.cur_cmd != DEFINED_MACRO
        {
            self.show_cur_cmd_mod();
        }
        match self.cur_cmd {
            IF_TEST => self.conditional(),
            FI_OR_ELSE => self.terminate_conditional(),
            INPUT => {
                if self.cur_mod() > 0 {
                    self.force_eof = true;
                } else {
                    self.start_input();
                }
            }
            ITERATION => {
                if self.cur_mod() == END_FOR {
                    self.error(
                        "Extra `endfor'",
                        &[
                            "I'm not currently working on a for loop,",
                            "so I had better not try to end anything.",
                        ],
                        true,
                    );
                } else {
                    self.begin_iteration();
                }
            }
            REPEAT_LOOP => {
                while self.token_state() && self.cur_input.nloc.is_null() {
                    self.end_token_list();
                }
                if self.loop_stack.is_empty() {
                    self.error(
                        "Lost loop",
                        &[
                            "I'm confused; after exiting from a loop, I still seem",
                            "to want to repeat it. I'll try to forget the problem.",
                        ],
                        true,
                    );
                } else {
                    self.resume_iteration();
                }
            }
            EXIT_TEST => self.exit_test(),
            RELAX => {}
            EXPAND_AFTER => {
                self.get_t_next();
                let p = self.cur_tok();
                self.get_t_next();
                if self.cur_cmd < MIN_COMMAND {
                    self.expand();
                } else {
                    self.back_input();
                }
                self.back_list(p);
            }
            SCAN_TOKENS => self.scan_tokens_command(),
            RUNSCRIPT => {
                if self.extensions != 0
                    && let Some(s) = self.script_string("runscript")
                {
                    // The host is set aside while the script runs, which
                    // may read the instance.
                    let mut host =
                        std::mem::replace(&mut self.host, Box::new(crate::files::LocalHost));
                    let r = host.run_script(self, &s);
                    self.host = host;
                    self.run_script_result(r);
                }
            }
            MAKETEXT => {
                if self.extensions != 0
                    && let Some(s) = self.script_string("maketext")
                {
                    let r = self.host.make_text(&s, 0);
                    self.run_script_result(r);
                }
            }
            DEFINED_MACRO => {
                let (d, s) = (self.cur_mod_node, self.cur_sym);
                self.macro_call(d, NodeId::NULL, s);
            }
            _ => {}
        }
        self.expand_depth_count -= 1;
    }

    /// The string after `runscript` or `maketext`, or `None` (after an
    /// error, or if it is empty).
    fn script_string(&mut self, what: &str) -> Option<Vec<u8>> {
        self.get_x_next();
        self.scan_primary();
        if self.cur_exp.ty != STRING_TYPE {
            let v = self.new_value();
            self.disp_err(NodeId::NULL);
            let h2 = format!("{what} should be followed by a known string.");
            self.back_error(
                "Not a string",
                &["I'm going to flush this expression, since", &h2],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
            None
        } else {
            self.back_input();
            let s = self.cur_exp_str();
            if s.is_empty() { None } else { Some(s.to_vec()) }
        }
    }

    /// `@<Put a string into the input buffer@>` (`scantokens`).
    fn scan_tokens_command(&mut self) {
        self.get_x_next();
        self.scan_primary();
        if self.cur_exp.ty != STRING_TYPE {
            let v = self.new_value();
            self.disp_err(NodeId::NULL);
            self.back_error(
                "Not a string",
                &[
                    "I'm going to flush this expression, since",
                    "scantokens should be followed by a known string.",
                ],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
        } else {
            self.back_input();
            let s = self.cur_exp_str();
            if !s.is_empty() {
                self.begin_file_reading();
                self.cur_input.name = Name::Scantok;
                let k = self.first + s.len();
                self.buffer_room(k);
                if k >= self.max_buf_stack {
                    self.max_buf_stack = k + 1;
                }
                self.cur_input.limit = k;
                let first = self.first;
                self.buffer[first..k].copy_from_slice(&s);
                self.buffer[k] = b'%';
                self.first = k + 1;
                self.cur_input.loc = self.cur_input.start;
                let v = self.new_value();
                self.flush_cur_exp(v);
            }
        }
    }

    /// `@<Exit a loop if the proper time has come@>`.
    fn exit_test(&mut self) {
        self.get_boolean();
        if self
            .internal_value(TRACING_COMMANDS)
            .greater(self.math.c.unity_t)
        {
            let b = self.cur_exp_value_boolean();
            self.show_cmd_mod(NULLARY as i32, b);
        }
        if self.cur_exp_value_boolean() == TRUE_CODE as i32 {
            if self.loop_stack.is_empty() {
                let help = ["Why say `exitif' when there's nothing to exit from?"];
                if self.cur_cmd == SEMICOLON {
                    self.error("No loop is in progress", &help, true);
                } else {
                    self.back_error("No loop is in progress", &help, true);
                }
            } else {
                let mut p = NodeId::NULL;
                loop {
                    if self.file_state() {
                        self.end_file_reading();
                    } else {
                        if self.cur_input.index <= LOOP_TEXT {
                            p = self.cur_input.nstart;
                        }
                        self.end_token_list();
                    }
                    if !p.is_null() {
                        break;
                    }
                }
                if p != self.loop_stack.last().unwrap().info {
                    self.fatal_error("*** (loop confusion)");
                }
                self.stop_iteration();
            }
        } else if self.cur_cmd != SEMICOLON {
            self.back_error(
                "Missing `;' has been inserted",
                &[
                    "After `exitif <boolean exp>' I expect to see a semicolon.",
                    "I shall pretend that one was there.",
                ],
                true,
            );
        }
    }

    /// `mp_get_x_next`: the next token, expanded.
    pub(crate) fn get_x_next(&mut self) {
        self.get_t_next();
        if self.cur_cmd < MIN_COMMAND {
            let save_exp = self.stash_cur_exp();
            loop {
                if self.cur_cmd == DEFINED_MACRO {
                    let (d, s) = (self.cur_mod_node, self.cur_sym);
                    self.macro_call(d, NodeId::NULL, s);
                } else {
                    self.expand();
                }
                self.get_t_next();
                if self.cur_cmd >= MIN_COMMAND {
                    break;
                }
            }
            self.unstash_cur_exp(save_exp);
        }
    }

    /// The argument stored in an argument-list node (`(mp_node)
    /// mp_sym_sym(p)`).
    fn arg(&self, p: NodeId) -> NodeId {
        self.value_node(p)
    }

    /// `mp_macro_call`: invokes a macro, given its reference count node,
    /// the arguments already scanned and its name (`NULL` for `vardef`).
    pub(crate) fn macro_call(&mut self, def_ref: NodeId, mut arg_list: NodeId, macro_name: SymId) {
        let mut r = self.link(def_ref);
        self.add_mac_ref(def_ref);
        let mut n: i32;
        let mut tail = NodeId::NULL;
        if arg_list.is_null() {
            n = 0;
        } else {
            n = 1;
            tail = arg_list;
            while !self.link(tail).is_null() {
                n += 1;
                tail = self.link(tail);
            }
        }
        if self.internal_value(TRACING_MACROS).positive() {
            self.begin_diagnostic();
            self.print_ln();
            self.print_macro_name(arg_list, macro_name);
            if n == 3 {
                self.print("@#");
            }
            self.show_macro(def_ref, NodeId::NULL, 100000);
            if !arg_list.is_null() {
                let mut nn = 0;
                let mut p = arg_list;
                loop {
                    let q = self.arg(p);
                    self.print_arg(q, nn, 0, 0);
                    nn += 1;
                    p = self.link(p);
                    if p.is_null() {
                        break;
                    }
                }
            }
            self.end_diagnostic(false);
        }
        // Scan the remaining arguments.
        self.cur_cmd = COMMA + 1;
        let mut l_delim = SymId::NULL;
        let mut r_delim = SymId::NULL;
        let append =
            |m: &mut Mp, arg_list: &mut NodeId, tail: &mut NodeId, n: &mut i32, r: NodeId| {
                let p = m.get_symbolic_node();
                let v = if m.cur_exp.ty == TOKEN_LIST {
                    m.cur_exp.data.node
                } else {
                    m.stash_cur_exp()
                };
                m.set_value_node(p, v);
                if m.internal_value(TRACING_MACROS).positive() {
                    m.begin_diagnostic();
                    let (b, bb) = (m.indep_value(r), m.name_type(r));
                    m.print_arg(v, *n, b, bb);
                    m.end_diagnostic(false);
                }
                if arg_list.is_null() {
                    *arg_list = p;
                } else {
                    m.set_link(*tail, p);
                }
                *tail = p;
                *n += 1;
            };
        while matches!(self.name_type(r), EXPR_SYM | SUFFIX_SYM | TEXT_SYM) {
            'found: {
                if self.cur_cmd != COMMA {
                    self.get_x_next();
                    if self.cur_cmd != LEFT_DELIMITER {
                        let name = self.macro_name_string(arg_list, macro_name);
                        let msg = format!("Missing argument to {name}");
                        let z = self.math.zero();
                        if self.name_type(r) == SUFFIX_SYM || self.name_type(r) == TEXT_SYM {
                            self.set_cur_exp_value_number(z);
                            self.cur_exp.ty = TOKEN_LIST;
                        } else {
                            self.set_cur_exp_value_number(z);
                            self.cur_exp.ty = KNOWN;
                        }
                        self.back_error(
                            &msg,
                            &[
                                "That macro has more parameters than you thought.",
                                "I'll continue by pretending that each missing argument",
                                "is either zero or null.",
                            ],
                            true,
                        );
                        self.cur_cmd = RIGHT_DELIMITER;
                        break 'found;
                    }
                    l_delim = self.cur_sym;
                    r_delim = self.equiv_sym(self.cur_sym);
                }
                if self.name_type(r) == TEXT_SYM {
                    self.scan_text_arg(l_delim, r_delim);
                } else {
                    self.get_x_next();
                    if self.name_type(r) == SUFFIX_SYM {
                        self.scan_suffix();
                    } else {
                        self.scan_expression();
                    }
                }
                if self.cur_cmd != COMMA
                    && (self.cur_cmd != RIGHT_DELIMITER || self.equiv_sym(self.cur_sym) != l_delim)
                {
                    if matches!(
                        self.name_type(self.link(r)),
                        EXPR_SYM | SUFFIX_SYM | TEXT_SYM
                    ) {
                        self.back_error(
                            "Missing `,' has been inserted",
                            &[
                                "I've finished reading a macro argument and am about to",
                                "read another; the arguments weren't delimited correctly.",
                                "You might want to delete some tokens before continuing.",
                            ],
                            true,
                        );
                        self.cur_cmd = COMMA;
                    } else {
                        let t = self.text(r_delim);
                        let msg = format!(
                            "Missing `{}' has been inserted",
                            String::from_utf8_lossy(&t)
                        );
                        self.back_error(
                            &msg,
                            &[
                                "I've gotten to the end of the macro parameter list.",
                                "You might want to delete some tokens before continuing.",
                            ],
                            true,
                        );
                    }
                }
            }
            append(self, &mut arg_list, &mut tail, &mut n, r);
            r = self.link(r);
        }
        if self.cur_cmd == COMMA {
            let name = self.macro_name_string(arg_list, macro_name);
            let t = self.text(r_delim);
            let msg = format!(
                "Too many arguments to {name}; Missing `{}' has been inserted",
                String::from_utf8_lossy(&t)
            );
            self.error(
                &msg,
                &[
                    "I'm going to assume that the comma I just read was a",
                    "right delimiter, and then I'll begin expanding the macro.",
                    "You might want to delete some tokens before continuing.",
                ],
                true,
            );
        }
        if self.indep_value(r) != GENERAL_MACRO {
            let info = self.indep_value(r);
            if info < TEXT_MACRO {
                self.get_x_next();
                if info != SUFFIX_MACRO && (self.cur_cmd == EQUALS || self.cur_cmd == ASSIGNMENT) {
                    self.get_x_next();
                }
            }
            match info {
                PRIMARY_MACRO => self.scan_primary(),
                SECONDARY_MACRO => self.scan_secondary(),
                TERTIARY_MACRO => self.scan_tertiary(),
                EXPR_MACRO => self.scan_expression(),
                OF_MACRO => {
                    self.scan_expression();
                    let p = self.get_symbolic_node();
                    let v = self.stash_cur_exp();
                    self.set_value_node(p, v);
                    if self.internal_value(TRACING_MACROS).positive() {
                        self.begin_diagnostic();
                        self.print_arg(v, n, 0, 0);
                        self.end_diagnostic(false);
                    }
                    if arg_list.is_null() {
                        arg_list = p;
                    } else {
                        self.set_link(tail, p);
                    }
                    tail = p;
                    n += 1;
                    if self.cur_cmd != OF_TOKEN {
                        let name = self.macro_name_string(arg_list, macro_name);
                        let msg = format!("Missing `of' has been inserted for {name}");
                        self.back_error(
                            &msg,
                            &["I've got the first argument; will look now for the other."],
                            true,
                        );
                    }
                    self.get_x_next();
                    self.scan_primary();
                }
                SUFFIX_MACRO => {
                    if self.cur_cmd != LEFT_DELIMITER {
                        l_delim = SymId::NULL;
                    } else {
                        l_delim = self.cur_sym;
                        r_delim = self.equiv_sym(self.cur_sym);
                        self.get_x_next();
                    }
                    self.scan_suffix();
                    if !l_delim.is_null() {
                        if self.cur_cmd != RIGHT_DELIMITER
                            || self.equiv_sym(self.cur_sym) != l_delim
                        {
                            let t = self.text(r_delim);
                            let msg = format!(
                                "Missing `{}' has been inserted",
                                String::from_utf8_lossy(&t)
                            );
                            self.back_error(
                                &msg,
                                &[
                                    "I've gotten to the end of the macro parameter list.",
                                    "You might want to delete some tokens before continuing.",
                                ],
                                true,
                            );
                        }
                        self.get_x_next();
                    }
                }
                TEXT_MACRO => self.scan_text_arg(SymId::NULL, SymId::NULL),
                _ => {}
            }
            self.back_input();
            append(self, &mut arg_list, &mut tail, &mut n, r);
        }
        r = self.link(r);
        // Feed the arguments and replacement text to the scanner.
        while self.token_state() && self.cur_input.nloc.is_null() {
            self.end_token_list();
        }
        self.begin_token_list(def_ref, MACRO);
        self.cur_input.name = if macro_name.is_null() {
            Name::Term
        } else {
            Name::Str(self.text(macro_name).into())
        };
        self.cur_input.nloc = r;
        if n > 0 {
            let mut p = arg_list;
            loop {
                let a = self.arg(p);
                self.param_stack.push(a);
                p = self.link(p);
                if p.is_null() {
                    break;
                }
            }
            self.flush_node_list(arg_list);
        }
    }

    fn macro_name_string(&mut self, arg_list: NodeId, macro_name: SymId) -> String {
        let old = self.selector;
        self.selector = crate::mp::NEW_STRING;
        self.print_macro_name(arg_list, macro_name);
        let s = self.make_string();
        self.selector = old;
        String::from_utf8_lossy(&s).into_owned()
    }

    /// `mp_print_macro_name`.
    pub(crate) fn print_macro_name(&mut self, a: NodeId, n: SymId) {
        if !n.is_null() {
            let t = self.text(n);
            self.print_str(&t);
        } else {
            let p = self.arg(a);
            if p.is_null() {
                let at = self.arg(self.link(a));
                let s = self.value_sym(at);
                let t = self.text(s);
                self.print_str(&t);
            } else {
                let mut q = p;
                while !self.link(q).is_null() {
                    q = self.link(q);
                }
                let at = self.arg(self.link(a));
                self.set_link(q, at);
                self.show_token_list(p, NodeId::NULL, 1000, 0);
                self.set_link(q, NodeId::NULL);
            }
        }
    }

    /// `mp_print_arg`.
    pub(crate) fn print_arg(&mut self, q: NodeId, n: i32, b: i32, bb: u16) {
        if !q.is_null() && self.link(q) == NodeId::VOID {
            self.print_nl("(EXPR");
        } else if bb < TEXT_SYM && b != TEXT_MACRO {
            self.print_nl("(SUFFIX");
        } else {
            self.print_nl("(TEXT");
        }
        self.print_int(n as i64);
        self.print(")<-");
        if !q.is_null() && self.link(q) == NodeId::VOID {
            self.print_exp(q, 1);
        } else {
            self.show_token_list(q, NodeId::NULL, 1000, 0);
        }
    }

    /// `mp_scan_text_arg`: a text argument, delimited or (with null
    /// delimiters) up to the end of the statement.
    pub(crate) fn scan_text_arg(&mut self, l_delim: SymId, r_delim: SymId) {
        self.warning_info = l_delim;
        self.scanner_status = ABSORBING;
        let mut p = self.hold_head;
        let mut balance = 1;
        self.set_link(self.hold_head, NodeId::NULL);
        loop {
            self.get_t_next();
            if l_delim.is_null() {
                if self.cur_cmd > COMMA {
                    if balance == 1 {
                        break;
                    } else if self.cur_cmd == END_GROUP {
                        balance -= 1;
                    }
                } else if self.cur_cmd == BEGIN_GROUP {
                    balance += 1;
                }
            } else if self.cur_cmd == RIGHT_DELIMITER {
                if self.equiv_sym(self.cur_sym) == l_delim {
                    balance -= 1;
                    if balance == 0 {
                        break;
                    }
                }
            } else if self.cur_cmd == LEFT_DELIMITER && self.equiv_sym(self.cur_sym) == r_delim {
                balance += 1;
            }
            let t = self.cur_tok();
            self.set_link(p, t);
            p = t;
        }
        let l = self.link(self.hold_head);
        self.set_cur_exp_node(l);
        self.cur_exp.ty = TOKEN_LIST;
        self.scanner_status = NORMAL;
    }

    /// `mp_stack_argument`.
    pub(crate) fn stack_argument(&mut self, p: NodeId) {
        self.param_stack.push(p);
    }

    // ------------------------------------------------------------------
    // Conditionals.

    /// `mp_pass_text`: skips to `elseif`, `else` or `fi` at level zero.
    pub(crate) fn pass_text(&mut self) {
        let mut l = 0;
        self.scanner_status = SKIPPING;
        self.warning_line = self.true_line();
        loop {
            self.get_t_next();
            if self.cur_cmd <= FI_OR_ELSE {
                if self.cur_cmd < FI_OR_ELSE {
                    l += 1;
                } else {
                    if l == 0 {
                        break;
                    }
                    if self.cur_mod() == FI_CODE {
                        l -= 1;
                    }
                }
            }
        }
        self.scanner_status = NORMAL;
    }

    fn push_condition_stack(&mut self) {
        let p = self.new_node(IF_NODE_TYPE, 0, crate::node::Ext::If(self.if_line));
        self.set_link(p, self.cond_ptr);
        self.set_ty(p, self.if_limit as u16);
        self.set_name_type(p, self.cur_if as u16);
        self.cond_ptr = p;
        self.if_limit = IF_CODE;
        self.if_line = self.true_line();
        self.cur_if = IF_CODE;
    }

    fn pop_condition_stack(&mut self) {
        let p = self.cond_ptr;
        self.if_line = self.if_line_field(p);
        self.cur_if = self.name_type(p) as i32;
        self.if_limit = self.ty(p) as i32;
        self.cond_ptr = self.link(p);
        self.free_node(p);
    }

    /// `mp_change_if_limit`.
    fn change_if_limit(&mut self, l: i32, p: NodeId) {
        if p == self.cond_ptr {
            self.if_limit = l;
        } else {
            let mut q = self.cond_ptr;
            loop {
                if q.is_null() {
                    self.confusion("if");
                }
                if self.link(q) == p {
                    self.set_ty(q, l as u16);
                    return;
                }
                q = self.link(q);
            }
        }
    }

    /// `mp_check_colon`.
    fn check_colon(&mut self) {
        if self.cur_cmd != COLON {
            self.back_error(
                "Missing `:' has been inserted",
                &[
                    "There should've been a colon after the condition.",
                    "I shall pretend that one was there.",
                ],
                true,
            );
        }
    }

    /// `mp_conditional`: `if`.
    pub(crate) fn conditional(&mut self) {
        self.push_condition_stack();
        let save_cond_ptr = self.cond_ptr;
        'reswitch: loop {
            self.get_boolean();
            let mut new_if_limit = ELSE_IF_CODE;
            if self
                .internal_value(TRACING_COMMANDS)
                .greater(self.math.c.unity_t)
            {
                self.begin_diagnostic();
                if self.cur_exp_value_boolean() == TRUE_CODE as i32 {
                    self.print("{true}");
                } else {
                    self.print("{false}");
                }
                self.end_diagnostic(false);
            }
            loop {
                // FOUND:
                self.check_colon();
                if self.cur_exp_value_boolean() == TRUE_CODE as i32 {
                    self.change_if_limit(new_if_limit, save_cond_ptr);
                    return;
                }
                loop {
                    self.pass_text();
                    if self.cond_ptr == save_cond_ptr {
                        break;
                    } else if self.cur_mod() == FI_CODE {
                        self.pop_condition_stack();
                    }
                }
                // DONE:
                self.cur_if = self.cur_mod();
                self.if_line = self.true_line();
                if self.cur_mod() == FI_CODE {
                    self.pop_condition_stack();
                    return;
                } else if self.cur_mod() == ELSE_IF_CODE {
                    continue 'reswitch;
                } else {
                    self.set_cur_exp_value_boolean(TRUE_CODE as i32);
                    new_if_limit = FI_CODE;
                    self.get_x_next();
                }
            }
        }
    }

    /// `@<Terminate the current conditional and skip to fi@>`.
    fn terminate_conditional(&mut self) {
        if self.cur_mod() > self.if_limit {
            if self.if_limit == IF_CODE {
                self.back_input();
                self.cur_sym = self.frozen_colon;
                self.ins_error(
                    "Missing `:' has been inserted",
                    &["Something was missing here"],
                    true,
                );
            } else {
                let help = ["I'm ignoring this; it doesn't match any if."];
                let msg = match self.cur_mod() {
                    FI_CODE => "Extra fi",
                    ELSE_CODE => "Extra else",
                    _ => "Extra elseif",
                };
                self.error(msg, &help, true);
            }
        } else {
            while self.cur_mod() != FI_CODE {
                self.pass_text();
            }
            self.pop_condition_stack();
        }
    }

    // ------------------------------------------------------------------
    // Iterations.

    /// `mp_bad_for`.
    fn bad_for(&mut self, s: &str) {
        let v = self.new_value();
        self.disp_err(NodeId::NULL);
        let msg = format!("Improper {s} has been replaced by 0");
        self.back_error(
            &msg,
            &[
                "When you say `for x=a step b until c',",
                "the initial value `a' and the step size `b'",
                "and the final value `c' must have known numeric values.",
                "I'm zeroing this one. Proceed, with fingers crossed.",
            ],
            true,
        );
        self.get_x_next();
        self.flush_cur_exp(v);
    }

    /// `mp_begin_iteration`: `for`, `forsuffixes`, `forever`.
    pub(crate) fn begin_iteration(&mut self) {
        let m = self.cur_mod();
        let n = self.cur_sym;
        let z = self.math.zero();
        let mut s = LoopData {
            var: SymId::NULL,
            info: NodeId::NULL,
            ty: LoopType::List,
            list: NodeId::NULL,
            list_start: NodeId::NULL,
            old_value: z,
            value: z,
            step_size: z,
            final_value: z,
        };
        let mut p: Vec<SubstItem> = Vec::new();
        if m == START_FOREVER {
            s.ty = LoopType::Forever;
            self.get_x_next();
        } else {
            self.get_symbol();
            s.var = self.cur_sym;
            let value_mod = if m == START_FOR { EXPR_SYM } else { SUFFIX_SYM };
            p.push(SubstItem {
                info: self.cur_sym,
                info_mod: self.cur_sym_mod,
                value_data: 0,
                value_mod,
            });
            self.get_x_next();
            if value_mod == EXPR_SYM && self.cur_cmd == WITHIN_TOKEN {
                // Set up a picture iteration.
                self.get_x_next();
                self.scan_expression();
                if self.cur_exp.ty != PICTURE_TYPE {
                    let mut v = self.new_value();
                    v.data.node = self.get_edge_header_node();
                    self.disp_err(NodeId::NULL);
                    self.back_error(
                        "Improper iteration spec has been replaced by nullpicture",
                        &["When you say `for x in p', p must be a known picture."],
                        true,
                    );
                    self.get_x_next();
                    self.flush_cur_exp(v);
                    let h = self.cur_exp.data.node;
                    self.init_edges(h);
                    self.cur_exp.ty = PICTURE_TYPE;
                }
                let h = self.cur_exp.data.node;
                s.ty = LoopType::Picture(h);
                self.cur_exp.ty = VACUOUS;
                let mut q = self.link(self.edge_list(h));
                if !q.is_null()
                    && crate::edges::is_start_or_stop(self.ty(q))
                    && self.skip_1component(q).is_null()
                {
                    q = self.link(q);
                }
                s.list = q;
            } else {
                if self.cur_cmd != EQUALS && self.cur_cmd != ASSIGNMENT {
                    self.back_error(
                        "Missing `=' has been inserted",
                        &[
                            "The next thing in this loop should have been `=' or `:='.",
                            "But don't worry; I'll pretend that an equals sign",
                            "was present, and I'll look for the values next.",
                        ],
                        true,
                    );
                }
                // Scan the values to be used in the loop.
                s.ty = LoopType::List;
                s.list = self.get_symbolic_node();
                s.list_start = s.list;
                let mut q = s.list;
                'values: loop {
                    self.get_x_next();
                    'continue_: {
                        if m != START_FOR {
                            self.scan_suffix();
                        } else {
                            if self.cur_cmd >= COLON && self.cur_cmd <= COMMA {
                                break 'continue_;
                            }
                            self.scan_expression();
                            if self.cur_cmd == STEP_TOKEN && q == s.list {
                                // Prepare for step-until construction.
                                if self.cur_exp.ty != KNOWN {
                                    self.bad_for("initial value");
                                }
                                s.value = self.cur_exp_value_number();
                                s.old_value = s.value;
                                self.get_x_next();
                                self.scan_expression();
                                if self.cur_exp.ty != KNOWN {
                                    self.bad_for("step size");
                                }
                                s.step_size = self.cur_exp_value_number();
                                if self.cur_cmd != UNTIL_TOKEN {
                                    self.back_error(
                                        "Missing `until' has been inserted",
                                        &[
                                            "I assume you meant to say `until' after `step'.",
                                            "So I'll look for the final value and colon next.",
                                        ],
                                        true,
                                    );
                                }
                                self.get_x_next();
                                self.scan_expression();
                                if self.cur_exp.ty != KNOWN {
                                    self.bad_for("final value");
                                }
                                s.final_value = self.cur_exp_value_number();
                                s.ty = LoopType::Progression;
                                break 'values;
                            }
                            let st = self.stash_cur_exp();
                            self.set_cur_exp_node(st);
                        }
                        let nq = self.get_symbolic_node();
                        self.set_link(q, nq);
                        q = nq;
                        let v = self.cur_exp.data.node;
                        self.set_value_node(q, v);
                        if m == START_FOR {
                            self.set_name_type(q, EXPR_SYM);
                        } else if m == START_FORSUFFIXES {
                            self.set_name_type(q, SUFFIX_SYM);
                        }
                        self.cur_exp.ty = VACUOUS;
                    }
                    if self.cur_cmd != COMMA {
                        break;
                    }
                }
            }
        }
        if self.cur_cmd != COLON {
            self.back_error(
                "Missing `:' has been inserted",
                &[
                    "The next thing in this loop should have been a `:'.",
                    "So I'll pretend that a colon was present;",
                    "everything from here to `endfor' will be iterated.",
                ],
                true,
            );
        }
        let q = self.get_symbolic_node();
        let fr = self.frozen_repeat_loop;
        self.set_value_sym(q, fr);
        self.scanner_status = LOOP_DEFINING;
        self.warning_info = n;
        s.info = self.scan_toks(ITERATION, p, q, 0);
        self.scanner_status = NORMAL;
        self.loop_stack.push(s);
        self.resume_iteration();
    }

    /// `mp_resume_iteration`: inserts the loop text again.
    pub(crate) fn resume_iteration(&mut self) {
        let lp = self.loop_stack.len() - 1;
        let q;
        match self.loop_stack[lp].ty.clone() {
            LoopType::Progression => {
                let v = self.loop_stack[lp].value;
                self.set_cur_exp_value_number(v);
                let (step, fin) = (
                    self.loop_stack[lp].step_size,
                    self.loop_stack[lp].final_value,
                );
                let cur = self.cur_exp_value_number();
                if (step.positive() && cur.greater(fin)) || (step.negative() && cur.less(fin)) {
                    self.stop_iteration();
                    return;
                }
                self.cur_exp.ty = KNOWN;
                q = self.stash_cur_exp();
                let l = &mut self.loop_stack[lp];
                l.old_value = cur;
                l.value = cur + l.step_size;
                if l.step_size.positive() && l.value.less(cur) {
                    if l.final_value.positive() {
                        l.value = l.final_value;
                        l.final_value = l.final_value.add_scaled(-1);
                    } else {
                        l.value = l.final_value.add_scaled(1);
                    }
                } else if l.step_size.negative() && l.value.greater(cur) {
                    if l.final_value.negative() {
                        l.value = l.final_value;
                        l.final_value = l.final_value.add_scaled(1);
                    } else {
                        l.value = l.final_value.add_scaled(-1);
                    }
                }
            }
            LoopType::List => {
                let mut p = self.loop_stack[lp].list;
                if !p.is_null() && p == self.loop_stack[lp].list_start {
                    let qq = p;
                    p = self.link(p);
                    self.free_symbolic_node(qq);
                    self.loop_stack[lp].list = p;
                }
                if p.is_null() {
                    self.stop_iteration();
                    return;
                }
                self.loop_stack[lp].list = self.link(p);
                q = self.value_node(p);
                if !q.is_null() {
                    self.loop_stack[lp].old_value = self.value_number(q);
                }
                self.free_symbolic_node(p);
            }
            LoopType::Forever => {
                let info = self.loop_stack[lp].info;
                self.begin_token_list(info, FOREVER_TEXT);
                return;
            }
            LoopType::Picture(_) => {
                let mut qq = self.loop_stack[lp].list;
                if qq.is_null() {
                    self.stop_iteration();
                    return;
                }
                if !crate::edges::is_start_or_stop(self.ty(qq)) {
                    qq = self.link(qq);
                } else if !crate::edges::is_stop(self.ty(qq)) {
                    qq = self.skip_1component(qq);
                } else {
                    self.stop_iteration();
                    return;
                }
                let l = self.loop_stack[lp].list;
                let h = self.copy_objects(l, qq);
                self.set_cur_exp_node(h);
                self.init_bbox(h);
                self.cur_exp.ty = PICTURE_TYPE;
                self.loop_stack[lp].list = qq;
                q = self.stash_cur_exp();
            }
        }
        let info = self.loop_stack[lp].info;
        self.begin_token_list(info, LOOP_TEXT);
        self.stack_argument(q);
        if self
            .internal_value(TRACING_COMMANDS)
            .greater(self.math.c.unity_t)
        {
            self.begin_diagnostic();
            self.print_nl("{loop value=");
            if !q.is_null() && self.link(q) == NodeId::VOID {
                self.print_exp(q, 1);
            } else {
                self.show_token_list(q, NodeId::NULL, 50, 0);
            }
            self.print_char(b'}');
            self.end_diagnostic(false);
        }
    }

    /// `mp_stop_iteration`.
    pub(crate) fn stop_iteration(&mut self) {
        let l = self.loop_stack.pop().expect("no loop");
        match l.ty {
            LoopType::Progression => self.free_symbolic_node(l.list),
            LoopType::List => {
                let mut q = l.list;
                while !q.is_null() {
                    let p = self.value_node(q);
                    if !p.is_null() {
                        if self.link(p) == NodeId::VOID {
                            self.recycle_value(p);
                            self.free_value_node(p);
                        } else {
                            self.flush_token_list(p);
                        }
                    }
                    let pp = q;
                    q = self.link(q);
                    self.free_symbolic_node(pp);
                }
            }
            LoopType::Picture(h) => self.delete_edge_ref(h),
            LoopType::Forever => {}
        }
        self.flush_token_list(l.info);
    }
}
