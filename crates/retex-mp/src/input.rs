//! The input: stacks of input levels, getting the next token, TeX material,
//! and scanning macro definitions (`mp.w`, "Input stacks and states" to
//! "Scanning macro definitions").

use crate::Mp;
use crate::codes::*;
use crate::mp::*;
use crate::node::{NodeId, Str};
use crate::number::Number;
use crate::sym::SymId;
use crate::vars::*;

/// `name_field` of an input level.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Name {
    /// `is_term` (also `NULL`: a `vardef` macro).
    #[default]
    Term,
    /// `is_read`: `readstring` or `readfrom`.
    Read,
    /// `is_scantok`: text from `scantokens` or a script.
    Scantok,
    /// A file name, or a macro name.
    Str(Str),
}

impl Name {
    /// `name > max_spec_src`: a real file (or macro) name.
    pub fn is_file(&self) -> bool {
        matches!(self, Name::Str(_))
    }
}

/// An input level (`in_state_record`).
#[derive(Clone, Debug, Default)]
pub struct InState {
    /// `long_name_field`.
    pub long_name: Option<Str>,
    /// `start_field`.
    pub start: usize,
    /// `loc_field`.
    pub loc: usize,
    /// `limit_field` (`param_start` for token lists).
    pub limit: usize,
    /// `nstart_field`.
    pub nstart: NodeId,
    /// `nloc_field`.
    pub nloc: NodeId,
    /// `name_field`.
    pub name: Name,
    /// `index_field` (`token_type` for token lists).
    pub index: u16,
}

/// `token_type` of a `forever` loop text.
pub const FOREVER_TEXT: u16 = 0;
/// `token_type` of a loop text.
pub const LOOP_TEXT: u16 = 1;
/// `token_type` of a parameter text.
pub const PARAMETER: u16 = 2;
/// `token_type` of a text to be reread.
pub const BACKED_UP: u16 = 3;
/// `token_type` of an inserted text.
pub const INSERTED: u16 = 4;
/// `token_type` of a macro replacement text.
pub const MACRO: u16 = 5;
/// The lowest file code (`file_bottom`).
pub const FILE_BOTTOM: u16 = 6;

/// `scanner_status` at quiet times.
pub const NORMAL: i32 = 0;
/// Skipping false conditional text.
pub const SKIPPING: i32 = 1;
/// Ignoring junk after a statement.
pub const FLUSHING: i32 = 2;
/// Scanning a `text` parameter.
pub const ABSORBING: i32 = 3;
/// Scanning a `vardef`.
pub const VAR_DEFINING: i32 = 4;
/// Scanning a `def`.
pub const OP_DEFINING: i32 = 5;
/// Scanning a `for` loop.
pub const LOOP_DEFINING: i32 = 6;
/// Skipping TeX material.
pub const TEX_FLUSHING: i32 = 7;

/// `btex`.
pub const BTEX_CODE: i32 = 0;
/// `verbatimtex`.
pub const VERBATIM_CODE: i32 = 1;

/// `def`.
pub const START_DEF: i32 = 1;
/// `vardef`.
pub const VAR_DEF: i32 = 2;
/// `enddef`.
pub const END_DEF: i32 = 0;
/// `forever`.
pub const START_FOREVER: i32 = 1;
/// `for`.
pub const START_FOR: i32 = 2;
/// `forsuffixes`.
pub const START_FORSUFFIXES: i32 = 3;
/// `endfor`.
pub const END_FOR: i32 = 0;

/// `quote`.
pub const QUOTE: i32 = 0;
/// `#@`.
pub const MACRO_PREFIX: i32 = 1;
/// `@`.
pub const MACRO_AT: i32 = 2;
/// `@#`.
pub const MACRO_SUFFIX: i32 = 3;

/// An open input file (`input_file[k]`): its contents and the position
/// of the next line.
#[derive(Clone, Debug, Default)]
pub struct InFile {
    /// The file's bytes.
    pub data: Vec<u8>,
    /// The next byte to read.
    pub pos: usize,
}

impl InFile {
    /// `read_ascii_file`: the next line, without its end (`\n`, `\r` or
    /// `\r\n`), or `None` at the end of the file.
    pub fn read_line(&mut self) -> Option<Vec<u8>> {
        if self.pos >= self.data.len() {
            return None;
        }
        let start = self.pos;
        while self.pos < self.data.len()
            && self.data[self.pos] != b'\n'
            && self.data[self.pos] != b'\r'
        {
            self.pos += 1;
        }
        let line = self.data[start..self.pos].to_vec();
        if self.pos < self.data.len() {
            if self.data[self.pos] == b'\r' {
                self.pos += 1;
                if self.pos < self.data.len() && self.data[self.pos] == b'\n' {
                    self.pos += 1;
                }
            } else {
                self.pos += 1;
            }
        }
        Some(line)
    }
}

/// An item of a substitution list (`mp_subst_list_item`).
#[derive(Clone, Debug)]
pub struct SubstItem {
    /// `info_mod`.
    pub info_mod: u16,
    /// `value_mod`.
    pub value_mod: u16,
    /// `info`.
    pub info: SymId,
    /// `value_data`.
    pub value_data: i32,
}

impl Mp {
    // ------------------------------------------------------------------
    // The current command.

    /// `cur_cmd`.
    pub fn cur_cmd(&self) -> u16 {
        self.cur_cmd
    }

    /// `cur_mod`: the operand as a scaled integer.
    pub fn cur_mod(&self) -> i32 {
        self.cur_mod_n.to_scaled()
    }

    /// `set_cur_mod`.
    pub fn set_cur_mod(&mut self, v: i32) {
        self.cur_mod_n = self.math.from_scaled(v);
    }

    // ------------------------------------------------------------------
    // Input levels.

    /// `file_state`: reading a file line.
    pub fn file_state(&self) -> bool {
        self.cur_input.index > MACRO
    }

    /// `token_state`: reading a token list.
    pub fn token_state(&self) -> bool {
        self.cur_input.index <= MACRO
    }

    /// `terminal_input`.
    pub fn terminal_input(&self) -> bool {
        self.cur_input.name == Name::Term
    }

    /// `line`: the line number of the current file.
    pub fn line(&self) -> i32 {
        self.line_stack[self.cur_input.index as usize]
    }

    fn set_line(&mut self, l: i32) {
        let i = self.cur_input.index as usize;
        self.line_stack[i] = l;
    }

    /// `mp_true_line`: the line number of the innermost file.
    pub fn true_line(&self) -> i32 {
        if self.file_state() && self.cur_input.name.is_file() {
            return self.line();
        }
        let mut k = self.input_stack.len();
        while k > 0
            && (self.input_stack[k - 1].index < FILE_BOTTOM
                || !self.input_stack[k - 1].name.is_file())
        {
            k -= 1;
        }
        if k > 0 {
            self.line_stack[(k - 1) + FILE_BOTTOM as usize]
        } else {
            0
        }
    }

    fn ensure_line_stack(&mut self, k: usize) {
        if self.line_stack.len() <= k {
            self.line_stack.resize(k + 1, 0);
            self.input_file.resize(k + 1, None);
            self.mpx_name.resize(k + 1, MpxName::Absent);
        }
    }

    /// `push_input`.
    pub fn push_input(&mut self) {
        if self.input_stack.len() > 1000 {
            self.overflow("input stack size", 1000);
        }
        self.input_stack.push(self.cur_input.clone());
    }

    /// `pop_input`.
    pub fn pop_input(&mut self) {
        self.cur_input = self.input_stack.pop().expect("input stack underflow");
    }

    /// `mp_show_context`: prints where the scanner is.
    pub fn show_context(&mut self) {
        let input_ptr = self.input_stack.len();
        self.file_ptr = input_ptr;
        let saved = self.cur_input.clone();
        loop {
            if self.file_ptr < input_ptr {
                self.cur_input = self.input_stack[self.file_ptr].clone();
            } else {
                self.cur_input = saved.clone();
            }
            self.display_context(input_ptr);
            if self.file_state() && (self.cur_input.name.is_file() || self.file_ptr == 0) {
                break;
            }
            self.file_ptr -= 1;
        }
        self.cur_input = saved;
    }

    fn display_context(&mut self, input_ptr: usize) {
        if !(self.file_ptr == input_ptr
            || self.file_state()
            || self.cur_input.index != BACKED_UP
            || !self.cur_input.nloc.is_null())
        {
            return;
        }
        self.tally = 0;
        let old_setting = self.selector;
        let l;
        if self.file_state() {
            match &self.cur_input.name {
                Name::Str(_) => {
                    self.print_nl("l.");
                    let tl = self.true_line();
                    self.print_int(tl as i64);
                }
                Name::Term => {
                    if self.file_ptr == 0 {
                        self.print_nl("<*>");
                    } else {
                        self.print_nl("<insert>");
                    }
                }
                Name::Scantok => self.print_nl("<scantokens>"),
                Name::Read => self.print_nl("<read>"),
            }
            self.print_char(b' ');
            l = self.begin_pseudoprint();
            let (start, limit, loc) = (
                self.cur_input.start,
                self.cur_input.limit,
                self.cur_input.loc,
            );
            if limit > 0 {
                for i in start..limit {
                    if i == loc {
                        self.set_trick_count();
                    }
                    let c = self.buffer[i];
                    self.print_char(c);
                }
            }
        } else {
            let tt = self.cur_input.index;
            if tt == FOREVER_TEXT {
                self.print_nl("<forever> ");
            } else if tt == LOOP_TEXT {
                self.print_nl("<for(");
                // Missing after some error recoveries (MetaPost reads what
                // its array holds there).
                let pp = self
                    .param_stack
                    .get(self.cur_input.limit)
                    .copied()
                    .unwrap_or(NodeId::NULL);
                if !pp.is_null() {
                    if self.link(pp) == NodeId::VOID {
                        self.print_exp(pp, 0);
                    } else {
                        let t = self.tally;
                        self.show_token_list(pp, NodeId::NULL, 20, t);
                    }
                }
                self.print(")> ");
            } else if tt == PARAMETER {
                self.print_nl("<argument> ");
            } else if tt == BACKED_UP {
                if self.cur_input.nloc.is_null() {
                    self.print_nl("<recently read> ");
                } else {
                    self.print_nl("<to be read again> ");
                }
            } else if tt == INSERTED {
                self.print_nl("<inserted text> ");
            } else if tt == MACRO {
                self.print_ln();
                if let Name::Str(s) = self.cur_input.name.clone() {
                    self.print_str(&s);
                } else {
                    let ps = self.cur_input.limit;
                    let pp = self.param_stack[ps];
                    if pp.is_null() {
                        let q = self.param_stack[ps + 1];
                        let t = self.tally;
                        self.show_token_list(q, NodeId::NULL, 20, t);
                    } else {
                        let mut qq = pp;
                        while !self.link(qq).is_null() {
                            qq = self.link(qq);
                        }
                        let q = self.param_stack[ps + 1];
                        self.set_link(qq, q);
                        let t = self.tally;
                        self.show_token_list(pp, NodeId::NULL, 20, t);
                        self.set_link(qq, NodeId::NULL);
                    }
                }
                self.print("->");
            } else {
                self.print_nl("?");
            }
            l = self.begin_pseudoprint();
            let (ns, nl) = (self.cur_input.nstart, self.cur_input.nloc);
            if tt != MACRO {
                self.show_token_list(ns, nl, 100000, 0);
            } else {
                self.show_macro(ns, nl, 100000);
            }
        }
        self.selector = old_setting;
        self.print_two_context_lines(l);
    }

    /// `begin_pseudoprint`: returns `l`, the length of the descriptive
    /// information on line 1.
    fn begin_pseudoprint(&mut self) -> i32 {
        let l = self.tally;
        self.tally = 0;
        self.selector = PSEUDO;
        self.trick_count = 1000000;
        l
    }

    /// Prints the two lines of pseudoprinted context.
    fn print_two_context_lines(&mut self, l: i32) {
        if self.trick_count == 1000000 {
            self.set_trick_count();
        }
        let m = if self.tally < self.trick_count {
            self.tally - self.first_count
        } else {
            self.trick_count - self.first_count
        };
        let (p, n);
        if l + self.first_count <= self.half_error_line {
            p = 0;
            n = l + self.first_count;
        } else {
            self.print("...");
            p = l + self.first_count - self.half_error_line + 3;
            n = self.half_error_line;
        }
        for q in p..self.first_count {
            let c = self.trick_buf[(q % self.error_line) as usize];
            self.print_char(c);
        }
        self.print_ln();
        for _ in 0..n {
            self.print_char(b' ');
        }
        let p = if m + n <= self.error_line {
            self.first_count + m
        } else {
            self.first_count + (self.error_line - n - 3)
        };
        for q in self.first_count..p {
            let c = self.trick_buf[(q % self.error_line) as usize];
            self.print_char(c);
        }
        if m + n > self.error_line {
            self.print("...");
        }
    }

    /// `mp_begin_token_list`: starts reading token list `p` of type `t`.
    pub fn begin_token_list(&mut self, p: NodeId, t: u16) {
        self.push_input();
        self.cur_input.nstart = p;
        self.cur_input.index = t;
        self.cur_input.limit = self.param_stack.len();
        self.cur_input.nloc = p;
    }

    /// `back_list`: backs up a simple token list.
    pub fn back_list(&mut self, p: NodeId) {
        self.begin_token_list(p, BACKED_UP);
    }

    /// `mp_end_token_list`: leaves a token-list input level.
    pub fn end_token_list(&mut self) {
        let tt = self.cur_input.index;
        let mut done = false;
        if tt >= BACKED_UP {
            if tt <= INSERTED {
                let s = self.cur_input.nstart;
                self.flush_token_list(s);
                done = true;
            } else {
                let s = self.cur_input.nstart;
                self.delete_mac_ref(s);
            }
        }
        if !done {
            while self.param_stack.len() > self.cur_input.limit {
                let p = self.param_stack.pop().unwrap();
                if !p.is_null() {
                    if self.link(p) == NodeId::VOID {
                        self.recycle_value(p);
                        self.free_value_node(p);
                    } else {
                        self.flush_token_list(p);
                    }
                }
            }
        }
        self.pop_input();
    }

    /// `mp_cur_tok`: the current token as a token node.
    pub fn cur_tok(&mut self) -> NodeId {
        if self.cur_sym.is_null() && (self.cur_sym_mod == 0 || self.cur_sym_mod == NORMAL_SYM) {
            if self.cur_cmd == CAPSULE_TOKEN {
                let save_exp = self.cur_exp.clone();
                let n = self.cur_mod_node;
                self.make_exp_copy(n);
                let p = self.stash_cur_exp();
                self.set_link(p, NodeId::NULL);
                self.cur_exp = save_exp;
                p
            } else {
                let p = self.get_token_node();
                self.set_name_type(p, TOKEN);
                if self.cur_cmd == NUMERIC_TOKEN {
                    let v = self.cur_mod_n;
                    self.set_value_number(p, v);
                    self.set_ty(p, KNOWN);
                } else {
                    let s = self.cur_mod_str.clone();
                    self.set_value_str(p, s);
                    self.set_ty(p, STRING_TYPE);
                }
                p
            }
        } else {
            let p = self.get_symbolic_node();
            let s = self.cur_sym;
            self.set_value_sym(p, s);
            let m = self.cur_sym_mod;
            self.set_name_type(p, m);
            p
        }
    }

    /// `mp_back_input`: puts the current token back.
    pub fn back_input(&mut self) {
        let p = self.cur_tok();
        while self.token_state() && self.cur_input.nloc.is_null() {
            self.end_token_list();
        }
        self.back_list(p);
    }

    /// `mp_back_error`: backs up the current token, then reports an error.
    pub fn back_error(&mut self, msg: &str, help: &[&str], deletions_allowed: bool) {
        self.ok_to_interrupt = false;
        self.back_input();
        self.ok_to_interrupt = true;
        self.error(msg, help, deletions_allowed);
    }

    /// `mp_ins_error`: backs up the current token as inserted, then
    /// reports an error.
    pub fn ins_error(&mut self, msg: &str, help: &[&str], deletions_allowed: bool) {
        self.ok_to_interrupt = false;
        self.back_input();
        self.cur_input.index = INSERTED;
        self.ok_to_interrupt = true;
        self.error(msg, help, deletions_allowed);
    }

    /// `mp_begin_file_reading`: a new level for lines of a file.
    pub fn begin_file_reading(&mut self) {
        self.in_open += 1;
        self.push_input();
        self.cur_input.index = self.in_open as u16;
        self.ensure_line_stack(self.in_open);
        if self.in_open_max < self.in_open {
            self.in_open_max = self.in_open;
        }
        self.mpx_name[self.in_open] = MpxName::Absent;
        self.cur_input.start = self.first;
        self.cur_input.name = Name::Term;
    }

    /// `mp_end_file_reading`.
    pub fn end_file_reading(&mut self) {
        if self.reading_preload && self.input_stack.is_empty() {
            self.cur_sym = self.frozen_dump;
            self.back_input();
            return;
        }
        if self.in_open > self.cur_input.index as usize {
            self.confusion("endinput");
        }
        self.first = self.cur_input.start;
        if self.cur_input.index as usize != self.in_open {
            self.confusion("endinput");
        }
        if self.cur_input.name.is_file() {
            let i = self.cur_input.index as usize;
            self.input_file[i] = None;
        }
        self.pop_input();
        self.in_open -= 1;
    }

    /// `mp_clear_for_error_prompt`.
    pub fn clear_for_error_prompt(&mut self) {
        while self.file_state()
            && self.terminal_input()
            && !self.input_stack.is_empty()
            && self.cur_input.loc == self.cur_input.limit
        {
            self.end_file_reading();
        }
        self.print_ln();
    }

    /// `mp_input_ln`: the next line of file `f` into the buffer at
    /// `first`; `false` at the end of the file.
    pub fn input_ln(&mut self, f: &mut InFile) -> bool {
        self.last = self.first;
        let Some(s) = f.read_line() else {
            return false;
        };
        if !s.is_empty() {
            self.last = self.first + s.len();
            if self.buffer.len() < self.last + 2 {
                self.buffer.resize(self.last + 2, 0);
            }
            self.buffer[self.first..self.last].copy_from_slice(&s);
        }
        if self.last >= self.max_buf_stack {
            self.max_buf_stack = self.last + 1;
        }
        true
    }

    /// Makes room in the buffer up to index `k` inclusive.
    pub fn buffer_room(&mut self, k: usize) {
        if self.buffer.len() < k + 2 {
            self.buffer.resize(k + 2, 0);
        }
    }

    /// `mp_check_outer_validity`: whether an `outer` token or the end of a
    /// file is acceptable here.
    pub fn check_outer_validity(&mut self) -> bool {
        if self.scanner_status == NORMAL {
            return true;
        }
        if self.scanner_status == TEX_FLUSHING {
            if !self.cur_sym.is_null() {
                return true;
            }
            let msg = format!(
                "TeX mode didn't end; all text was ignored after line {}",
                self.warning_line
            );
            self.cur_sym = self.frozen_etex;
            self.ins_error(
                &msg,
                &[
                    "The file ended while I was looking for the `etex' to",
                    "finish this TeX material.  I've inserted `etex' now.",
                ],
                false,
            );
            return false;
        }
        if !self.cur_sym.is_null() {
            let p = self.get_symbolic_node();
            let s = self.cur_sym;
            self.set_value_sym(p, s);
            let m = self.cur_sym_mod;
            self.set_name_type(p, m);
            self.back_list(p);
        }
        if self.scanner_status > SKIPPING {
            self.runaway();
            let msg_start = if self.cur_sym.is_null() {
                "File ended while scanning"
            } else {
                "Forbidden token found while scanning"
            };
            let mut help = vec![
                "I suspect you have forgotten an `enddef',",
                "causing me to read past where you wanted me to stop.",
                "I'll try to recover; but if the error is serious,",
                "you'd better type `E' or `X' now and fix your file.",
            ];
            let msg;
            match self.scanner_status {
                FLUSHING => {
                    msg = format!("{msg_start} to the end of the statement");
                    help[0] = "A previous error seems to have propagated,";
                    self.cur_sym = self.frozen_semicolon;
                }
                ABSORBING => {
                    msg = format!("{msg_start} a text argument");
                    help[0] = "It seems that a right delimiter was left out,";
                    if self.warning_info.is_null() {
                        self.cur_sym = self.frozen_end_group;
                    } else {
                        self.cur_sym = self.frozen_right_delimiter;
                        let (c, w) = (self.cur_sym, self.warning_info);
                        self.set_equiv_sym(c, w);
                    }
                }
                VAR_DEFINING => {
                    let old = self.selector;
                    self.selector = NEW_STRING;
                    let w = self.warning_info_node;
                    self.print_variable_name(w);
                    let s = self.make_string();
                    self.selector = old;
                    msg = format!(
                        "{msg_start} the definition of {}",
                        String::from_utf8_lossy(&s)
                    );
                    self.cur_sym = self.frozen_end_def;
                }
                OP_DEFINING => {
                    let s = self.text(self.warning_info);
                    msg = format!(
                        "{msg_start} the definition of {}",
                        String::from_utf8_lossy(&s)
                    );
                    self.cur_sym = self.frozen_end_def;
                }
                _ => {
                    let s = self.text(self.warning_info);
                    msg = format!(
                        "{msg_start} the text of a {} loop",
                        String::from_utf8_lossy(&s)
                    );
                    help[0] = "I suspect you have forgotten an `endfor',";
                    self.cur_sym = self.frozen_end_for;
                }
            }
            self.ins_error(&msg, &help, true);
        } else {
            let msg = format!(
                "Incomplete if; all text was ignored after line {}",
                self.warning_line
            );
            let mut help = vec![
                "A forbidden `outer' token occurred in skipped text.",
                "This kind of error happens when you say `if...' and forget",
                "the matching `fi'. I've inserted a `fi'; this might work.",
            ];
            if self.cur_sym.is_null() {
                help[0] = "The file ended while I was skipping conditional text.";
            }
            self.cur_sym = self.frozen_fi;
            self.ins_error(&msg, &help, false);
        }
        false
    }

    /// `mp_runaway`: the first part of a runaway text.
    pub fn runaway(&mut self) {
        if self.scanner_status > FLUSHING {
            self.print_nl("Runaway ");
            match self.scanner_status {
                ABSORBING => self.print("text?"),
                VAR_DEFINING | OP_DEFINING => self.print("definition?"),
                LOOP_DEFINING => self.print("loop?"),
                _ => {}
            }
            self.print_ln();
            let h = self.link(self.hold_head);
            let l = self.error_line - 10;
            self.show_token_list(h, NodeId::NULL, l, 0);
        }
    }

    /// `mp_get_next`: the next token, in `cur_cmd`, `cur_mod`, `cur_sym`.
    pub fn get_next(&mut self) {
        'restart: loop {
            self.cur_sym = SymId::NULL;
            self.cur_sym_mod = 0;
            if self.file_state() {
                let k;
                let mut cclass;
                'switch: loop {
                    let c = self.buffer[self.cur_input.loc];
                    self.cur_input.loc += 1;
                    cclass = self.char_class[c as usize];
                    match cclass {
                        DIGIT_CLASS => {
                            self.scan_numeric_token((c - b'0') as i32);
                            return;
                        }
                        PERIOD_CLASS => {
                            cclass = self.char_class[self.buffer[self.cur_input.loc] as usize];
                            if cclass > PERIOD_CLASS {
                                continue 'switch;
                            } else if cclass < PERIOD_CLASS {
                                self.scan_fractional_token(0);
                                return;
                            }
                            cclass = PERIOD_CLASS;
                        }
                        SPACE_CLASS => continue 'switch,
                        PERCENT_CLASS => {
                            if self.scanner_status == TEX_FLUSHING
                                && self.cur_input.loc < self.cur_input.limit
                            {
                                continue 'switch;
                            }
                            match self.move_to_next_line() {
                                1 => continue 'restart,
                                2 => {
                                    self.common_ending_get_next();
                                    if self.restart_get_next {
                                        self.restart_get_next = false;
                                        continue 'restart;
                                    }
                                    return;
                                }
                                _ => {}
                            }
                            continue 'switch;
                        }
                        STRING_CLASS => {
                            if self.scanner_status == TEX_FLUSHING {
                                continue 'switch;
                            }
                            if self.buffer[self.cur_input.loc] == b'"' {
                                self.cur_mod_str = Some((&b""[..]).into());
                            } else {
                                k = self.cur_input.loc;
                                let limit = self.cur_input.limit;
                                self.buffer[limit + 1] = b'"';
                                loop {
                                    self.cur_input.loc += 1;
                                    if self.buffer[self.cur_input.loc] == b'"' {
                                        break;
                                    }
                                }
                                if self.cur_input.loc > limit {
                                    self.cur_input.loc = limit;
                                    self.error(
                                        "Incomplete string token has been flushed",
                                        &[
                                            "Strings should finish on the same line as they began.",
                                            "I've deleted the partial string; you might want to",
                                            "insert another by typing, e.g., `I\"new string\"'.",
                                        ],
                                        false,
                                    );
                                    continue 'restart;
                                }
                                let s: Str = self.buffer[k..self.cur_input.loc].into();
                                self.cur_mod_str = Some(s);
                            }
                            self.cur_input.loc += 1;
                            self.cur_cmd = STRING_TOKEN;
                            return;
                        }
                        5..=8 => {
                            k = self.cur_input.loc - 1;
                            self.found_symbol(k);
                            break 'switch;
                        }
                        INVALID_CLASS => {
                            if self.scanner_status == TEX_FLUSHING {
                                continue 'switch;
                            }
                            self.error(
                                "Text line contains an invalid character",
                                &[
                                    "A funny symbol that I can't read has just been input.",
                                    "Continue, and I'll forget that it ever happened.",
                                ],
                                false,
                            );
                            continue 'restart;
                        }
                        _ => {}
                    }
                    k = self.cur_input.loc - 1;
                    while self.char_class[self.buffer[self.cur_input.loc] as usize] == cclass {
                        self.cur_input.loc += 1;
                    }
                    self.found_symbol(k);
                    break 'switch;
                }
            } else {
                let nloc = self.cur_input.nloc;
                if !nloc.is_null() && self.ty(nloc) == SYMBOL_NODE {
                    let cur_sym_mod = self.name_type(nloc);
                    let cur_info = self.indep_value(nloc);
                    self.cur_sym = self.value_sym(nloc);
                    self.cur_sym_mod = cur_sym_mod;
                    self.cur_input.nloc = self.link(nloc);
                    if cur_sym_mod == EXPR_SYM {
                        self.cur_cmd = CAPSULE_TOKEN;
                        self.cur_mod_node =
                            self.param_stack[self.cur_input.limit + cur_info as usize];
                        self.cur_sym_mod = 0;
                        self.cur_sym = SymId::NULL;
                        return;
                    } else if cur_sym_mod == SUFFIX_SYM || cur_sym_mod == TEXT_SYM {
                        let p = self.param_stack[self.cur_input.limit + cur_info as usize];
                        self.begin_token_list(p, PARAMETER);
                        continue 'restart;
                    }
                } else if !nloc.is_null() {
                    if self.name_type(nloc) == TOKEN {
                        if self.ty(nloc) == KNOWN {
                            self.cur_mod_n = self.value_number(nloc);
                            self.cur_cmd = NUMERIC_TOKEN;
                        } else {
                            self.cur_mod_str = self.value_str(nloc);
                            self.cur_cmd = STRING_TOKEN;
                        }
                    } else {
                        self.cur_mod_node = nloc;
                        self.cur_cmd = CAPSULE_TOKEN;
                    }
                    self.cur_input.nloc = self.link(nloc);
                    return;
                } else {
                    self.end_token_list();
                    continue 'restart;
                }
            }
            self.common_ending_get_next();
            if self.restart_get_next {
                self.restart_get_next = false;
                continue 'restart;
            }
            return;
        }
    }

    fn found_symbol(&mut self, k: usize) {
        let name = self.buffer[k..self.cur_input.loc].to_vec();
        self.cur_sym = self.syms.lookup(&name, true);
    }

    /// The `COMMON_ENDING` of `get_next`: the meaning of `cur_sym`; sets
    /// `restart_get_next` if the token must be skipped.
    fn common_ending_get_next(&mut self) {
        let s = self.cur_sym;
        self.cur_cmd = self.eq_type(s);
        let e = self.equiv(s);
        self.set_cur_mod(e);
        self.cur_mod_node = self.equiv_node(s);
        self.cur_mod_sym = self.equiv_sym(s);
        if self.cur_cmd >= OUTER_TAG {
            if self.check_outer_validity() {
                self.cur_cmd -= OUTER_TAG;
            } else {
                self.restart_get_next = true;
            }
        }
    }

    /// `move_to_next_line`: 0 to go on, 1 to restart, 2 for the common
    /// ending (`cur_sym` was set).
    fn move_to_next_line(&mut self) -> i32 {
        if self.cur_input.name.is_file() {
            let l = self.line();
            self.set_line(l + 1);
            self.first = self.cur_input.start;
            if !self.force_eof {
                let i = self.cur_input.index as usize;
                let mut f = self.input_file[i].take().unwrap_or_default();
                let ok = self.input_ln(&mut f);
                self.input_file[i] = Some(f);
                if ok {
                    self.firm_up_the_line();
                } else {
                    self.force_eof = true;
                }
            }
            if self.force_eof {
                self.force_eof = false;
                self.cur_input.loc -= 1;
                self.print_char(b')');
                self.open_parens -= 1;
                self.end_file_reading();
                let _ = self.check_outer_validity();
                return 1;
            }
            let limit = self.cur_input.limit;
            self.buffer_room(limit);
            self.buffer[limit] = b'%';
            self.first = limit + 1;
            self.cur_input.loc = self.cur_input.start;
        } else {
            if !self.input_stack.is_empty() {
                self.end_file_reading();
                return 1;
            }
            if self.job_name.is_none() && (self.selector < LOG_ONLY || self.selector >= WRITE_FILE)
            {
                self.open_log_file();
            }
            if self.interaction > NONSTOP_MODE {
                if self.cur_input.limit == self.cur_input.start {
                    self.print_nl("(Please type a command or say `end')");
                }
                self.print_ln();
                self.first = self.cur_input.start;
                self.prompt_input("*");
                self.cur_input.limit = self.last;
                let limit = self.cur_input.limit;
                self.buffer_room(limit);
                self.buffer[limit] = b'%';
                self.first = limit + 1;
                self.cur_input.loc = self.cur_input.start;
            } else {
                self.fatal_error("*** (job aborted, no legal end found)");
            }
        }
        0
    }

    /// `prompt_input`: in the library, the next line of the chunk being
    /// executed; the end of the chunk ends the execution.
    pub fn prompt_input(&mut self, s: &str) {
        if !self.noninteractive {
            self.print(s);
        }
        self.term_input();
    }

    /// `mp_term_input`: a line from the terminal (the chunk).
    pub fn term_input(&mut self) {
        let mut f = std::mem::take(&mut self.term_in);
        let ok = self.input_ln(&mut f);
        self.term_in = f;
        if !ok {
            // The chunk is finished.
            std::panic::resume_unwind(Box::new(ChunkDone));
        }
        let last = self.last;
        self.buffer_room(last);
        self.buffer[last] = b'%';
    }

    /// `mp_firm_up_the_line`.
    pub fn firm_up_the_line(&mut self) {
        self.cur_input.limit = self.last;
    }

    /// `get_t_next`: the next token, after TeX material.
    pub fn get_t_next(&mut self) {
        self.get_next();
        if self.cur_cmd <= MPX_BREAK {
            self.t_next();
        }
    }

    /// `mp_t_next`: handles `btex`, `verbatimtex`, `etex`, `mpxbreak`.
    fn t_next(&mut self) {
        if self.extensions == 1 && self.cur_cmd == START_TEX {
            self.pass_btex_to_script();
            return;
        }
        while self.cur_cmd <= MPX_BREAK {
            if self.cur_cmd == MPX_BREAK {
                self.error(
                    "Misplaced mpxbreak",
                    &[
                        "I'll ignore this preprocessor command because it",
                        "doesn't belong here",
                    ],
                    true,
                );
            } else if self.cur_cmd == START_TEX {
                if self.token_state() || !self.cur_input.name.is_file() {
                    self.error(
                        "You can only use `btex' or `verbatimtex' in a file",
                        &[
                            "I'll have to ignore this preprocessor command because it",
                            "only works when there is a file to preprocess.  You might",
                            "want to delete everything up to the next `etex`.",
                        ],
                        true,
                    );
                } else {
                    // Without makempx: flush the TeX material.
                    let old_status = self.scanner_status;
                    let old_info = self.warning_line;
                    self.scanner_status = TEX_FLUSHING;
                    self.warning_line = self.line();
                    loop {
                        self.get_next();
                        if self.cur_cmd == ETEX_MARKER {
                            break;
                        }
                    }
                    self.scanner_status = old_status;
                    self.warning_line = old_info;
                }
            } else {
                self.error(
                    "Extra etex will be ignored",
                    &["There is no btex or verbatimtex for this to match"],
                    true,
                );
            }
            self.get_next();
        }
    }

    /// Passes `btex ... etex` to `make_text` (`@<Pass btex ... etex to
    /// script@>`).
    fn pass_btex_to_script(&mut self) {
        let slin = self.line();
        let mut txt: Vec<u8> = Vec::new();
        let mut done = 0;
        let mode = self.internal_value(TEXSCRIPTMODE).round_unscaled();
        let verb = self.cur_mod() == VERBATIM_CODE;
        let ci = |m: &Mp, i: usize| m.char_class[m.buffer[i] as usize];
        if self.cur_input.loc <= self.cur_input.limit && ci(self, self.cur_input.loc) == SPACE_CLASS
        {
            self.cur_input.loc += 1;
        }
        let mut first = self.cur_input.loc;
        let mut fatal = false;
        loop {
            let limit = self.cur_input.limit;
            if self.cur_input.loc + 4 < limit && self.buffer[self.cur_input.loc] == b'e' {
                self.cur_input.loc += 1;
                if self.buffer[self.cur_input.loc] == b't' {
                    self.cur_input.loc += 1;
                    if self.buffer[self.cur_input.loc] == b'e' {
                        self.cur_input.loc += 1;
                        if self.buffer[self.cur_input.loc] == b'x' {
                            let loc = self.cur_input.loc;
                            if first == loc - 3 {
                                done = 1;
                            } else if ci(self, loc - 4) == SPACE_CLASS {
                                done = 2;
                            }
                            if done != 0 {
                                if loc < limit {
                                    if ci(self, loc + 1) != LETTER_CLASS {
                                        self.cur_input.loc += 1;
                                        break;
                                    }
                                    done = 0;
                                } else {
                                    self.cur_input.loc += 1;
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            if self.cur_input.loc >= self.cur_input.limit {
                let limit = self.cur_input.limit;
                txt.extend_from_slice(&self.buffer[first..limit]);
                let sep = if mode <= 0 {
                    b' '
                } else if verb || mode >= 2 {
                    b'\n'
                } else {
                    b' '
                };
                txt.push(sep);
                if self.move_to_next_line() != 0 {
                    fatal = true;
                    break;
                }
                first = self.cur_input.loc;
            } else {
                self.cur_input.loc += 1;
            }
        }
        if !fatal && done != 0 {
            let loc = self.cur_input.loc as isize;
            let mut l = loc - 5;
            let mut n = l - first as isize + 1;
            if done == 2 {
                l -= 1;
                n -= 1;
            }
            let _ = l;
            if n > 0 {
                txt.extend_from_slice(&self.buffer[first..first + n as usize]);
            }
            let text: Vec<u8> = if (verb && mode >= 3) || mode >= 4 {
                txt
            } else {
                let mut size = txt.len();
                let cls = |m: &Mp, c: u8| m.char_class[c as usize] == SPACE_CLASS || c == b'\n';
                while size > 1 && cls(self, txt[size - 1]) {
                    size -= 1;
                }
                let mut start = 0;
                while size > 1 && cls(self, txt[start]) {
                    start += 1;
                    size -= 1;
                }
                txt[start..start + size].to_vec()
            };
            let s = self.host.make_text(&text, if verb { 1 } else { 0 });
            self.run_script_result(s);
            self.get_next();
            return;
        }
        let msg = if slin > 0 {
            format!(
                "No matching 'etex' for '{}tex'.",
                if verb { "verbatim" } else { "b" }
            )
        } else {
            format!(
                "No matching 'etex' for '{}tex' in line {}.",
                if verb { "verbatim" } else { "b" },
                slin
            )
        };
        self.error(
            &msg,
            &["An 'etex' is missing at this input level, nothing gets done."],
            false,
        );
    }

    /// `@<Run a script@>`: reads the result of a script as a line of
    /// `scantokens` input.
    pub fn run_script_result(&mut self, s: Option<Vec<u8>>) {
        let Some(s) = s else {
            return;
        };
        self.begin_file_reading();
        self.cur_input.name = Name::Scantok;
        self.last = self.first;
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

    // ------------------------------------------------------------------
    // Scanning macro definitions.

    /// `mp_scan_toks`: absorbs a token list up to the `terminator` command
    /// at balance zero, substituting parameters.
    pub fn scan_toks(
        &mut self,
        terminator: u16,
        subst_list: Vec<SubstItem>,
        tail_end: NodeId,
        suffix_count: i32,
    ) -> NodeId {
        let mut p = self.hold_head;
        let mut balance = 1;
        self.set_link(self.hold_head, NodeId::NULL);
        loop {
            self.get_t_next();
            let mut cur_data = -1;
            let mut cur_data_mod = 0;
            if !self.cur_sym.is_null() {
                for q in &subst_list {
                    if q.info == self.cur_sym && q.info_mod == self.cur_sym_mod {
                        cur_data = q.value_data;
                        cur_data_mod = q.value_mod;
                        self.cur_cmd = RELAX;
                        break;
                    }
                }
                if self.cur_cmd == terminator {
                    if self.cur_mod() > 0 {
                        balance += 1;
                    } else {
                        balance -= 1;
                        if balance == 0 {
                            break;
                        }
                    }
                } else if self.cur_cmd == MACRO_SPECIAL {
                    if self.cur_mod() == QUOTE {
                        self.get_t_next();
                    } else if self.cur_mod() <= suffix_count {
                        cur_data = self.cur_mod() - 1;
                        cur_data_mod = SUFFIX_SYM;
                    }
                }
            }
            let q = if cur_data != -1 {
                let pp = self.get_symbolic_node();
                self.set_indep_value(pp, cur_data);
                self.set_name_type(pp, cur_data_mod);
                pp
            } else {
                self.cur_tok()
            };
            self.set_link(p, q);
            p = q;
        }
        self.set_link(p, tail_end);
        self.link(self.hold_head)
    }

    /// `mp_is_frozen`: whether `sym` is one of the error recovery tokens
    /// (`frozen_inaccessible` excepted).
    pub fn is_frozen(&mut self, sym: SymId) -> bool {
        let t = self.text(sym);
        let temp = self.syms.frozen_lookup(&t, false);
        if temp == self.frozen_inaccessible {
            return false;
        }
        temp == sym
    }

    /// `mp_get_symbol`: sets `cur_sym` to a safe symbol.
    pub fn get_symbol(&mut self) {
        loop {
            self.get_t_next();
            if self.cur_sym.is_null() || self.is_frozen(self.cur_sym) {
                let mut help = vec![
                    "Sorry: You can't redefine a number, string, or expr.",
                    "I've inserted an inaccessible symbol so that your",
                    "definition will be completed without mixing me up too badly.",
                ];
                if !self.cur_sym.is_null() {
                    help[0] = "Sorry: You can't redefine my error-recovery tokens.";
                }
                self.cur_sym = self.frozen_inaccessible;
                self.ins_error("Missing symbolic token inserted", &help, true);
                continue;
            }
            return;
        }
    }

    /// `mp_get_clear_symbol`.
    pub fn get_clear_symbol(&mut self) {
        self.get_symbol();
        let s = self.cur_sym;
        self.clear_symbol(s, false);
    }

    /// `mp_check_equals`.
    pub fn check_equals(&mut self) {
        if self.cur_cmd != EQUALS && self.cur_cmd != ASSIGNMENT {
            self.back_error(
                "Missing `=' has been inserted",
                &[
                    "The next thing in this `def' should have been `=',",
                    "because I've already looked at the definition heading.",
                    "But don't worry; I'll pretend that an equals sign",
                    "was present. Everything from here to `enddef'",
                    "will be the replacement text of this macro.",
                ],
                true,
            );
        }
    }

    /// `mp_make_op_def`: `primarydef`, `secondarydef`, `tertiarydef`.
    pub fn make_op_def(&mut self) {
        let m = self.cur_mod() as u16;
        self.get_symbol();
        let qm = SubstItem {
            info: self.cur_sym,
            info_mod: self.cur_sym_mod,
            value_data: 0,
            value_mod: EXPR_SYM,
        };
        self.get_clear_symbol();
        self.warning_info = self.cur_sym;
        self.get_symbol();
        let qn = SubstItem {
            info: self.cur_sym,
            info_mod: self.cur_sym_mod,
            value_data: 1,
            value_mod: EXPR_SYM,
        };
        self.get_t_next();
        self.check_equals();
        self.scanner_status = OP_DEFINING;
        let q = self.get_symbolic_node();
        self.set_indep_value(q, 0);
        let r = self.get_symbolic_node();
        self.set_link(q, r);
        self.set_indep_value(r, GENERAL_MACRO);
        self.set_name_type(r, MACRO_SYM);
        let t = self.scan_toks(MACRO_DEF, vec![qn, qm], NodeId::NULL, 0);
        self.set_link(r, t);
        self.scanner_status = NORMAL;
        let w = self.warning_info;
        self.set_eq_type(w, m);
        self.set_equiv_node(w, q);
        self.get_x_next();
    }

    /// `mp_scan_def`: `def` and `vardef`.
    pub fn scan_def(&mut self) {
        let m = self.cur_mod();
        let mut c = GENERAL_MACRO;
        self.set_link(self.hold_head, NodeId::NULL);
        let mut q = self.get_symbolic_node();
        self.set_indep_value(q, 0);
        // The substitution list, most recent first.
        let mut r: Vec<SubstItem> = Vec::new();
        let n;
        if m == START_DEF {
            self.get_clear_symbol();
            self.warning_info = self.cur_sym;
            self.get_t_next();
            self.scanner_status = OP_DEFINING;
            n = 0;
            let w = self.warning_info;
            self.set_eq_type(w, DEFINED_MACRO);
            self.set_equiv_node(w, q);
        } else {
            let p = self.scan_declared_variable();
            let root = self.equiv_node(self.value_sym(p));
            let l = self.link(p);
            self.flush_variable(root, l, true);
            self.warning_info_node = self.find_variable(p);
            self.flush_node_list(p);
            if self.warning_info_node.is_null() {
                self.error(
                    "This variable already starts with a macro",
                    &[
                        "After `vardef a' you can't say `vardef a.b'.",
                        "So I'll have to discard this definition.",
                    ],
                    true,
                );
                self.warning_info_node = self.bad_vardef;
            }
            self.scanner_status = VAR_DEFINING;
            let mut nn = 2;
            if self.cur_cmd == MACRO_SPECIAL && self.cur_mod() == MACRO_SUFFIX {
                nn = 3;
                self.get_t_next();
            }
            n = nn;
            let w = self.warning_info_node;
            self.set_ty(w, (UNSUFFIXED_MACRO as i32 - 2 + n) as u16);
            self.set_value_node(w, q);
        }
        let mut k = n;
        if self.cur_cmd == LEFT_DELIMITER {
            loop {
                let l_delim = self.cur_sym;
                let r_delim = self.equiv_sym(self.cur_sym);
                self.get_t_next();
                let sym_type = if self.cur_cmd == PARAM_TYPE && self.cur_mod() == EXPR_PARAM {
                    EXPR_SYM
                } else if self.cur_cmd == PARAM_TYPE && self.cur_mod() == SUFFIX_PARAM {
                    SUFFIX_SYM
                } else if self.cur_cmd == PARAM_TYPE && self.cur_mod() == TEXT_PARAM {
                    TEXT_SYM
                } else {
                    self.back_error(
                        "Missing parameter type; `expr' will be assumed",
                        &["You should've had `expr' or `suffix' or `text' here."],
                        true,
                    );
                    EXPR_SYM
                };
                loop {
                    let nq = self.get_symbolic_node();
                    self.set_link(q, nq);
                    q = nq;
                    self.set_name_type(q, sym_type);
                    self.set_indep_value(q, k);
                    self.get_symbol();
                    r.insert(
                        0,
                        SubstItem {
                            value_data: k,
                            value_mod: sym_type,
                            info: self.cur_sym,
                            info_mod: self.cur_sym_mod,
                        },
                    );
                    k += 1;
                    self.get_t_next();
                    if self.cur_cmd != COMMA {
                        break;
                    }
                }
                self.check_delimiter(l_delim, r_delim);
                self.get_t_next();
                if self.cur_cmd != LEFT_DELIMITER {
                    break;
                }
            }
        }
        if self.cur_cmd == PARAM_TYPE {
            let value_mod;
            match self.cur_mod() {
                EXPR_PARAM => {
                    value_mod = EXPR_SYM;
                    c = EXPR_MACRO;
                }
                SUFFIX_PARAM => {
                    value_mod = SUFFIX_SYM;
                    c = SUFFIX_MACRO;
                }
                TEXT_PARAM => {
                    value_mod = TEXT_SYM;
                    c = TEXT_MACRO;
                }
                m => {
                    c = m;
                    value_mod = EXPR_SYM;
                }
            }
            let vd = k;
            k += 1;
            self.get_symbol();
            r.insert(
                0,
                SubstItem {
                    value_data: vd,
                    value_mod,
                    info: self.cur_sym,
                    info_mod: self.cur_sym_mod,
                },
            );
            self.get_t_next();
            if c == EXPR_MACRO && self.cur_cmd == OF_TOKEN {
                c = OF_MACRO;
                let vd = k;
                self.get_symbol();
                r.insert(
                    0,
                    SubstItem {
                        value_data: vd,
                        value_mod: EXPR_SYM,
                        info: self.cur_sym,
                        info_mod: self.cur_sym_mod,
                    },
                );
                self.get_t_next();
            }
        }
        let _ = k;
        self.check_equals();
        let mut p = self.get_symbolic_node();
        self.set_indep_value(p, c);
        self.set_name_type(p, MACRO_SYM);
        self.set_link(q, p);
        if m == START_DEF {
            let t = self.scan_toks(MACRO_DEF, r, NodeId::NULL, n);
            self.set_link(p, t);
        } else {
            let qq = self.get_symbolic_node();
            let bg = self.bg_loc;
            self.set_value_sym(qq, bg);
            self.set_link(p, qq);
            p = self.get_symbolic_node();
            let eg = self.eg_loc;
            self.set_value_sym(p, eg);
            let t = self.scan_toks(MACRO_DEF, r, p, n);
            self.set_link(qq, t);
        }
        if self.warning_info_node == self.bad_vardef {
            let v = self.value_node(self.bad_vardef);
            self.flush_token_list(v);
        }
        self.scanner_status = NORMAL;
        self.get_x_next();
    }

    /// The current number as a [`Number`] (`cur_mod_number`).
    pub fn cur_mod_number(&self) -> Number {
        self.cur_mod_n
    }
}

/// The panic payload that ends the execution of a chunk when its input is
/// used up (`longjmp` in `mp_term_input`).
#[derive(Debug)]
pub struct ChunkDone;

/// `mpx_name[k]`: MetaPost's MPX files are not used in the library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MpxName {
    /// `absent`.
    #[default]
    Absent,
    /// `mpx_finished`.
    Finished,
}

impl Mp {
    /// `mp_wrapup_numeric_token` of the scaled system: integer part `n`,
    /// fraction `f` (scaled).
    fn wrapup_numeric_token(&mut self, n: i32, f: i32) {
        use crate::scaled::{EL_GORDO, FRACTION_ONE, UNITY};
        if n < 32768 {
            let m = n * UNITY + f;
            self.set_cur_mod(m);
            if m >= FRACTION_ONE
                && self.internal_value(WARNING_CHECK).positive()
                && self.scanner_status != TEX_FLUSHING
            {
                let msg = format!("Number is too large ({})", crate::scaled::to_string(m));
                self.error(
                    &msg,
                    &[
                        "It is at least 4096. Continue and I'll try to cope",
                        "with that big value; but it might be dangerous.",
                        "(Set warningcheck:=0 to suppress this message.)",
                    ],
                    true,
                );
            }
        } else if self.scanner_status != TEX_FLUSHING {
            self.error(
                "Enormous number has been reduced",
                &[
                    "I can't handle numbers bigger than 32767.99998;",
                    "so I've changed your constant to that maximum amount.",
                ],
                false,
            );
            self.set_cur_mod(EL_GORDO);
        }
        self.cur_cmd = NUMERIC_TOKEN;
    }

    fn is_digit_at(&self, i: usize) -> bool {
        self.char_class[self.buffer[i] as usize] == DIGIT_CLASS
    }

    /// `scan_fractional_token`: `loc` is just after the `.`.
    pub fn scan_fractional_token(&mut self, n: i32) {
        match self.math.mode {
            crate::number::Mode::Scaled => {
                let mut n = n;
                let mut k = 0;
                loop {
                    k += 1;
                    self.cur_input.loc += 1;
                    if !self.is_digit_at(self.cur_input.loc) {
                        break;
                    }
                }
                let loc = self.cur_input.loc;
                let mut f = crate::scaled::round_decimals(&self.buffer[loc - k..loc]);
                if f == crate::scaled::UNITY {
                    n += 1;
                    f = 0;
                }
                self.wrapup_numeric_token(n, f);
            }
            crate::number::Mode::Double | crate::number::Mode::Decimal => {
                let start = self.cur_input.loc - 1;
                while self.is_digit_at(self.cur_input.loc) {
                    self.cur_input.loc += 1;
                }
                self.find_exponent();
                self.wrapup_float_token(start);
            }
        }
    }

    /// `scan_numeric_token`: `n` is the first digit, `loc` the next
    /// character.
    pub fn scan_numeric_token(&mut self, n: i32) {
        match self.math.mode {
            crate::number::Mode::Scaled => {
                let mut n = n;
                while self.is_digit_at(self.cur_input.loc) {
                    if n < 32768 {
                        n = 10 * n + (self.buffer[self.cur_input.loc] - b'0') as i32;
                    }
                    self.cur_input.loc += 1;
                }
                let loc = self.cur_input.loc;
                if !(self.buffer[loc] == b'.' && self.is_digit_at(loc + 1)) {
                    self.wrapup_numeric_token(n, 0);
                } else {
                    self.cur_input.loc += 1;
                    self.scan_fractional_token(n);
                }
            }
            crate::number::Mode::Double | crate::number::Mode::Decimal => {
                let start = self.cur_input.loc - 1;
                while self.is_digit_at(self.cur_input.loc) {
                    self.cur_input.loc += 1;
                }
                let loc = self.cur_input.loc;
                if self.buffer[loc] == b'.' && self.buffer[loc + 1] != b'.' {
                    self.cur_input.loc += 1;
                    while self.is_digit_at(self.cur_input.loc) {
                        self.cur_input.loc += 1;
                    }
                }
                self.find_exponent();
                self.wrapup_float_token(start);
            }
        }
    }

    /// `find_exponent` of the double and decimal systems.
    fn find_exponent(&mut self) {
        let c = self.buffer[self.cur_input.loc];
        if c == b'e' || c == b'E' {
            self.cur_input.loc += 1;
            let c = self.buffer[self.cur_input.loc];
            if !(c == b'+' || c == b'-' || self.is_digit_at(self.cur_input.loc)) {
                self.cur_input.loc -= 1;
                return;
            }
            if c == b'+' || c == b'-' {
                self.cur_input.loc += 1;
            }
            while self.is_digit_at(self.cur_input.loc) {
                self.cur_input.loc += 1;
            }
        }
    }

    /// `mp_wrapup_numeric_token` of the double or decimal system.
    fn wrapup_float_token(&mut self, start: usize) {
        if self.math.mode == crate::number::Mode::Decimal {
            self.wrapup_decimal_token(start);
        } else {
            self.wrapup_double_token(start);
        }
    }

    /// `mp_wrapup_numeric_token` of the decimal system:
    /// `decNumberFromString` of the characters from `start` to `loc`.
    fn wrapup_decimal_token(&mut self, start: usize) {
        use crate::decimal::{Ctx, Dec, status, with_ctx};
        use crate::number::Number;
        let text = String::from_utf8_lossy(&self.buffer[start..self.cur_input.loc]).into_owned();
        let (result, st, digits) = with_ctx(Ctx::Set, |c| {
            c.status = 0;
            let r = Dec::from_str(&text, c);
            (r, c.status, c.digits)
        });
        if st == 0 {
            self.cur_mod_n = Number::Dec(result);
        } else if self.scanner_status != TEX_FLUSHING {
            if st & status::OVERFLOW != 0 {
                let (r, _) = self.math.decnumber_check(result, Ctx::Set);
                self.cur_mod_n = Number::Dec(r);
                self.error(
                    "Enormous number has been reduced",
                    &[
                        "I could not handle this number specification",
                        "because it is out of range.",
                    ],
                    false,
                );
            } else if st == status::INEXACT | status::ROUNDED {
                self.cur_mod_n = Number::Dec(result);
                if self.internal_value(WARNING_CHECK).positive() {
                    let msg = format!("Number is too precise (numberprecision = {digits})");
                    self.error(
                        &msg,
                        &[
                            "Continue and I'll round the value until it fits the current numberprecision",
                            "(Set warningcheck:=0 to suppress this message.)",
                        ],
                        true,
                    );
                }
            } else {
                // This also catches underflow.
                self.error(
                    "Erroneous number specification changed to zero",
                    &[
                        "I could not handle this number specification",
                        "Error:",
                        status::to_string(st),
                    ],
                    false,
                );
                self.cur_mod_n = Number::Dec(Dec::ZERO);
            }
        }
        self.cur_cmd = NUMERIC_TOKEN;
    }

    /// `mp_wrapup_numeric_token` of the double system: `strtod` of the
    /// characters from `start` to `loc`.
    fn wrapup_double_token(&mut self, start: usize) {
        let text = String::from_utf8_lossy(&self.buffer[start..self.cur_input.loc]).into_owned();
        let result = c_strtod(&text);
        let warning_limit = 2f64.powi(52);
        match result {
            Some(r) => {
                self.cur_mod_n = crate::number::Number::D(r);
                if r >= warning_limit
                    && self.internal_value(WARNING_CHECK).positive()
                    && self.scanner_status != TEX_FLUSHING
                {
                    let msg = format!("Number is too large ({})", crate::number::format_g(r, 6));
                    self.error(
                        &msg,
                        &[
                            "Continue and I'll try to cope",
                            "with that big value; but it might be dangerous.",
                            "(Set warningcheck:=0 to suppress this message.)",
                        ],
                        true,
                    );
                }
            }
            None => {
                if self.scanner_status != TEX_FLUSHING {
                    self.error(
                        "Enormous number has been reduced.",
                        &[
                            "I could not handle this number specification",
                            "probably because it is out of range. Error:",
                            "Numerical result out of range",
                        ],
                        false,
                    );
                    self.cur_mod_n = crate::number::Number::D(f64::MAX / 2.0 - 1.0);
                }
            }
        }
        self.cur_cmd = NUMERIC_TOKEN;
    }
}

/// C's `strtod` on a MetaPost number (digits, a period, an exponent):
/// `None` when it overflows (`ERANGE`).
fn c_strtod(s: &str) -> Option<f64> {
    let t = s.trim_end_matches(['e', 'E', '+', '-']);
    let v: f64 = t
        .parse()
        .or_else(|_| format!("{t}0").parse())
        .unwrap_or(0.0);
    if v.is_infinite() { None } else { Some(v) }
}
