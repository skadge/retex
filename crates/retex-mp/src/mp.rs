//! The MetaPost instance (`MP_instance`): its global state, printing,
//! error reporting and diagnostics (`mp.w`, "On-line and off-line
//! printing", "Reporting errors").
//!
//! The other modules add methods to [`Mp`]; each keeps the globals that
//! only it uses in a `State` of its own, a field of [`Mp`].

use crate::codes::*;
use crate::knot::{KnotId, Knots};
use crate::node::{NodeId, Nodes, Str};
use crate::number::{Math, MathError, Mode, Number};
use crate::sym::{SymId, Symbols};

/// `selector`: printing goes to a string.
pub const NEW_STRING: u32 = 0;
/// `selector`: printing for `show_context`.
pub const PSEUDO: u32 = 2;
/// `selector`: printing goes nowhere.
pub const NO_PRINT: u32 = 3;
/// `selector`: the terminal only.
pub const TERM_ONLY: u32 = 4;
/// `selector`: the transcript only.
pub const LOG_ONLY: u32 = 5;
/// `selector`: the terminal and the transcript.
pub const TERM_AND_LOG: u32 = 6;
/// `selector`: the first write file.
pub const WRITE_FILE: u32 = 7;

/// `interaction`: omits all stops and terminal output.
pub const BATCH_MODE: i32 = 1;
/// `interaction`: omits all stops.
pub const NONSTOP_MODE: i32 = 2;
/// `interaction`: omits error stops.
pub const SCROLL_MODE: i32 = 3;
/// `interaction`: stops at every opportunity.
pub const ERROR_STOP_MODE: i32 = 4;

/// `history`: nothing amiss yet.
pub const SPOTLESS: i32 = 0;
/// `history`: a diagnostic was begun.
pub const WARNING_ISSUED: i32 = 1;
/// `history`: an error was reported.
pub const ERROR_MESSAGE_ISSUED: i32 = 2;
/// `history`: the run stopped early.
pub const FATAL_ERROR_STOP: i32 = 3;
/// `history`: the run stopped on a disaster.
pub const SYSTEM_ERROR_STOP: i32 = 4;

/// Index of x in [`Mp::bbmin`] and [`Mp::bbmax`] (`mp_x_code`).
pub const X_CODE: usize = 0;
/// Index of y (`mp_y_code`).
pub const Y_CODE: usize = 1;

/// The panic payload with which a fatal error leaves the interpreter
/// (`mp_jump_out`'s `longjmp`); the library's entry points catch it.
#[derive(Debug)]
pub struct JumpOut;

/// An internal quantity (`mp_internal`).
#[derive(Clone, Debug, Default)]
pub struct Internal {
    /// `v.type`: [`KNOWN`] or [`STRING_TYPE`].
    pub ty: u16,
    /// Its numeric value.
    pub n: Number,
    /// Its string value.
    pub s: Option<Str>,
    /// Its name (`intname`).
    pub name: Vec<u8>,
}

/// A MetaPost instance.
pub struct Mp {
    /// The arithmetic.
    pub math: Math,
    /// The knot arena.
    pub knots: Knots,
    /// The node arena.
    pub nodes: Nodes,
    /// The symbol tables.
    pub syms: Symbols,
    /// The internal quantities, by number (0 unused).
    pub internal: Vec<Internal>,
    /// `int_ptr`: the largest internal defined so far.
    pub int_ptr: usize,

    /// Where printing goes.
    pub selector: u32,
    /// `old_setting`.
    pub old_setting: u32,
    /// Characters printed recently.
    pub tally: i32,
    /// Characters on the current terminal line.
    pub term_offset: u32,
    /// Characters on the current transcript line.
    pub file_offset: u32,
    /// The circular buffer of pseudoprinting.
    pub trick_buf: Vec<u8>,
    /// `trick_count`.
    pub trick_count: i32,
    /// `first_count`.
    pub first_count: i32,
    /// `max_print_line`.
    pub max_print_line: u32,
    /// `error_line`.
    pub error_line: i32,
    /// `half_error_line`.
    pub half_error_line: i32,
    /// Whether characters above 127 are printed as they are.
    pub utf8_mode: bool,
    /// What went to the terminal (mplib's `term` stream).
    pub term_out: Vec<u8>,
    /// What went to the transcript (`log`).
    pub log_out: Vec<u8>,
    /// What went to the error stream (`error`).
    pub err_out: Vec<u8>,
    /// The string being built (`cur_string`, for [`NEW_STRING`]).
    pub cur_string: Vec<u8>,
    /// Whether the transcript is open.
    pub log_opened: bool,
    /// The write files' contents, by selector offset.
    pub wr_file: Vec<Vec<u8>>,

    /// `interaction`.
    pub interaction: i32,
    /// `noninteractive`: always, in the library.
    pub noninteractive: bool,
    /// `halt_on_error`.
    pub halt_on_error: bool,
    /// `file_line_error_style`.
    pub file_line_error_style: bool,
    /// `history`.
    pub history: i32,
    /// Errors since the last statement ended.
    pub error_count: i32,
    /// Whether to show `err_help`.
    pub use_err_help: bool,
    /// The help set by `errhelp`.
    pub err_help: Option<Str>,
    /// `OK_to_interrupt`.
    pub ok_to_interrupt: bool,

    /// `path_tail`: set by [`Mp::htap_ypoc`].
    pub path_tail: KnotId,
    /// `null_dash`, `dep_head` and the other static nodes of
    /// "Memory layout".
    pub null_dash: NodeId,
    /// `dep_head`.
    pub dep_head: NodeId,
    /// `inf_val`.
    pub inf_val: NodeId,
    /// `zero_val`.
    pub zero_val: NodeId,
    /// `temp_val`.
    pub temp_val: NodeId,
    /// `end_attr`.
    pub end_attr: NodeId,
    /// `bad_vardef`.
    pub bad_vardef: NodeId,
    /// `temp_head`.
    pub temp_head: NodeId,
    /// `hold_head`.
    pub hold_head: NodeId,
    /// `spec_head`.
    pub spec_head: NodeId,

    /// `bbmin`: the lower bounds (`mp_minx`, `mp_miny`) computed by
    /// `path_bbox` and `pen_bbox`, indexed by [`X_CODE`] and [`Y_CODE`].
    pub bbmin: [Number; 2],
    /// `bbmax`: the upper bounds (`mp_maxx`, `mp_maxy`).
    pub bbmax: [Number; 2],

    /// `cur_x`: the offset found by `find_offset`, and other results.
    pub cur_x: Number,
    /// `cur_y`.
    pub cur_y: Number,

    /// `char_class`: the class of each character.
    pub char_class: [u8; 256],
    /// The save stack (`save_ptr`), most recent last.
    pub save_stack: Vec<crate::vars::SaveItem>,
    /// `frozen_bad_vardef` and the other frozen symbols.
    pub frozen_bad_vardef: SymId,
    /// `frozen_colon`.
    pub frozen_colon: SymId,
    /// `frozen_end_def`.
    pub frozen_end_def: SymId,
    /// `frozen_end_for`.
    pub frozen_end_for: SymId,
    /// `frozen_end_group`.
    pub frozen_end_group: SymId,
    /// `frozen_etex`.
    pub frozen_etex: SymId,
    /// `frozen_fi`.
    pub frozen_fi: SymId,
    /// `frozen_inaccessible`.
    pub frozen_inaccessible: SymId,
    /// `frozen_left_bracket`.
    pub frozen_left_bracket: SymId,
    /// `frozen_mpx_break`.
    pub frozen_mpx_break: SymId,
    /// `frozen_repeat_loop`.
    pub frozen_repeat_loop: SymId,
    /// `frozen_right_delimiter`.
    pub frozen_right_delimiter: SymId,
    /// `frozen_semicolon`.
    pub frozen_semicolon: SymId,
    /// `frozen_slash`.
    pub frozen_slash: SymId,
    /// `frozen_undefined`.
    pub frozen_undefined: SymId,
    /// `frozen_dump`.
    pub frozen_dump: SymId,

    /// The input buffer.
    pub buffer: Vec<u8>,
    /// `first`: the first unused position of the buffer.
    pub first: usize,
    /// `last`: the end of the line just input.
    pub last: usize,
    /// `max_buf_stack`.
    pub max_buf_stack: usize,
    /// The input stack, below `cur_input`.
    pub input_stack: Vec<crate::input::InState>,
    /// The current input level.
    pub cur_input: crate::input::InState,
    /// `in_open`: lines in the buffer, less one.
    pub in_open: usize,
    /// `in_open_max`.
    pub in_open_max: usize,
    /// `open_parens`: open text files.
    pub open_parens: i32,
    /// `input_file`, by `index`.
    pub input_file: Vec<Option<crate::input::InFile>>,
    /// `line_stack`, by `index`.
    pub line_stack: Vec<i32>,
    /// `mpx_name`, by `index`.
    pub mpx_name: Vec<crate::input::MpxName>,
    /// `param_stack`.
    pub param_stack: Vec<NodeId>,
    /// `scanner_status`.
    pub scanner_status: i32,
    /// `warning_info`.
    pub warning_info: SymId,
    /// `warning_line`.
    pub warning_line: i32,
    /// `warning_info_node`.
    pub warning_info_node: NodeId,
    /// `force_eof`.
    pub force_eof: bool,
    /// `file_ptr`.
    pub file_ptr: usize,
    /// `cur_cmd`.
    pub cur_cmd: u16,
    /// The number of `cur_mod`.
    pub cur_mod_n: Number,
    /// `cur_mod_str`.
    pub cur_mod_str: Option<Str>,
    /// `cur_mod_node`.
    pub cur_mod_node: NodeId,
    /// The symbol equivalent of `cur_sym` (`equiv_sym`).
    pub cur_mod_sym: SymId,
    /// `cur_sym`.
    pub cur_sym: SymId,
    /// `cur_sym_mod`.
    pub cur_sym_mod: u16,
    /// Set by `get_next`'s common ending when the token must be skipped.
    pub restart_get_next: bool,
    /// `expand_depth_count`.
    pub expand_depth_count: i32,
    /// `expand_depth`.
    pub expand_depth: i32,
    /// `bg_loc`: `begingroup`.
    pub bg_loc: SymId,
    /// `eg_loc`: `endgroup`.
    pub eg_loc: SymId,
    /// `job_name`.
    pub job_name: Option<String>,
    /// `extensions`: `runscript` and the scripts of `btex`.
    pub extensions: i32,
    /// `print_found_names`.
    pub print_found_names: bool,
    /// The host's callbacks.
    pub host: Box<dyn crate::files::Host>,
    /// The terminal input: the chunk being executed.
    pub term_in: crate::input::InFile,
    /// `reading_preload`.
    pub reading_preload: bool,
    /// `cond_ptr`.
    pub cond_ptr: NodeId,
    /// `if_limit`.
    pub if_limit: i32,
    /// `cur_if`.
    pub cur_if: i32,
    /// `if_line`.
    pub if_line: i32,
    /// The loop stack (`loop_ptr`), innermost last.
    pub loop_stack: Vec<crate::expand::LoopData>,
    /// `cur_exp`.
    pub cur_exp: crate::deps::Value,
    /// `var_flag`.
    pub var_flag: i32,
    /// `max_c`.
    pub max_c: [Number; PROTO_DEPENDENT as usize + 1],
    /// `max_ptr`.
    pub max_ptr: [NodeId; PROTO_DEPENDENT as usize + 1],
    /// `max_link`.
    pub max_link: [NodeId; PROTO_DEPENDENT as usize + 1],
    /// `cur_name`.
    pub cur_name: String,
    /// `cur_area`.
    pub cur_area: String,
    /// `cur_ext`.
    pub cur_ext: String,
    /// `area_delimiter`.
    pub area_delimiter: i32,
    /// `ext_delimiter`.
    pub ext_delimiter: i32,
    /// `quoted_filename`.
    pub quoted_filename: bool,
    /// `name_of_file`.
    pub name_of_file: String,
    /// The banner.
    pub banner: String,
    /// The random seed (`random_seed`; 0 until the first execution).
    pub random_seed: i32,
    /// `run_state`: whether the first chunk has been executed.
    pub run_state: i32,
    /// How deep `arc_test` recurses now (see `MAX_ARC_DEPTH`).
    pub arc_depth: u32,
    /// `finished`.
    pub finished: bool,
    /// The figures shipped out since the last result.
    pub shipped: Vec<crate::export::Figure>,
    /// `start_sym`: the `everyjob` symbol.
    pub start_sym: SymId,
    /// `last_add_type`.
    pub last_add_type: i32,
    /// `last_pending`: the last pending special.
    pub last_pending: NodeId,
    /// `long_help_seen`.
    pub long_help_seen: bool,
    /// `wr_fname`: the names of the `write` files.
    pub wr_fname: Vec<Option<String>>,
    /// Where the host puts each `write` file ([`crate::files::Host::find_file`]
    /// with mode `w`).
    pub wr_path: Vec<Option<String>>,
    /// The `write` files closed so far, and the TFM file of `fontmaking`:
    /// name and contents.
    pub written_files: Vec<(String, Vec<u8>)>,

    /// The globals of "Choosing control points".
    pub choices: crate::choices::State,
    /// The globals of "Measuring paths".
    pub arc: crate::arc::State,
    /// The globals of pens and envelopes.
    pub pens: crate::pens::State,
    /// The globals of "Direction and intersection times".
    pub isect: crate::intersect::State,
    /// The globals of "Edge structures" (pictures).
    pub edges: crate::edges::State,
    /// The globals of the linear equations.
    pub deps: crate::deps::State,
    /// The globals of "Doing the operations".
    pub ops: crate::ops::State,
    /// The globals of "Writing font metric data" and "Reading font
    /// metric data".
    pub tfm: crate::fonts::State,
    /// The globals of "Shipping pictures out".
    pub export: crate::export::State,
}

impl Mp {
    /// An instance with the given number system, before initialization.
    pub(crate) fn new(mode: Mode) -> Mp {
        let math = Math::new(mode);
        let z0 = math.zero();
        let isect = crate::intersect::State::new(&math);
        let ops = crate::ops::State::new(&math);
        let tfm = crate::fonts::State::new(&math);
        let error_line = 79;
        let mut mp = Mp {
            math,
            knots: Knots::new(),
            nodes: Nodes::new(),
            syms: Symbols::new(),
            internal: Vec::new(),
            int_ptr: 0,
            selector: TERM_ONLY,
            old_setting: 0,
            tally: 0,
            term_offset: 0,
            file_offset: 0,
            trick_buf: vec![0; error_line as usize + 1],
            trick_count: 0,
            first_count: 0,
            max_print_line: 100,
            error_line,
            half_error_line: error_line / 2 + 5,
            utf8_mode: false,
            term_out: Vec::new(),
            log_out: Vec::new(),
            err_out: Vec::new(),
            cur_string: Vec::new(),
            log_opened: false,
            wr_file: Vec::new(),
            interaction: ERROR_STOP_MODE,
            noninteractive: true,
            halt_on_error: false,
            file_line_error_style: false,
            history: FATAL_ERROR_STOP,
            error_count: 0,
            use_err_help: false,
            err_help: None,
            ok_to_interrupt: true,
            path_tail: KnotId::NULL,
            null_dash: NodeId::NULL,
            dep_head: NodeId::NULL,
            inf_val: NodeId::NULL,
            zero_val: NodeId::NULL,
            temp_val: NodeId::NULL,
            end_attr: NodeId::NULL,
            bad_vardef: NodeId::NULL,
            temp_head: NodeId::NULL,
            hold_head: NodeId::NULL,
            spec_head: NodeId::NULL,
            bbmin: [z0; 2],
            bbmax: [z0; 2],
            cur_x: z0,
            cur_y: z0,
            char_class: [0; 256],
            save_stack: Vec::new(),
            frozen_bad_vardef: SymId::NULL,
            frozen_colon: SymId::NULL,
            frozen_end_def: SymId::NULL,
            frozen_end_for: SymId::NULL,
            frozen_end_group: SymId::NULL,
            frozen_etex: SymId::NULL,
            frozen_fi: SymId::NULL,
            frozen_inaccessible: SymId::NULL,
            frozen_left_bracket: SymId::NULL,
            frozen_mpx_break: SymId::NULL,
            frozen_repeat_loop: SymId::NULL,
            frozen_right_delimiter: SymId::NULL,
            frozen_semicolon: SymId::NULL,
            frozen_slash: SymId::NULL,
            frozen_undefined: SymId::NULL,
            frozen_dump: SymId::NULL,
            buffer: vec![0; 202],
            first: 0,
            last: 0,
            max_buf_stack: 0,
            input_stack: Vec::new(),
            cur_input: Default::default(),
            in_open: 0,
            in_open_max: 0,
            open_parens: 0,
            input_file: Vec::new(),
            line_stack: Vec::new(),
            mpx_name: Vec::new(),
            param_stack: Vec::new(),
            scanner_status: 0,
            warning_info: SymId::NULL,
            warning_line: 0,
            warning_info_node: NodeId::NULL,
            force_eof: false,
            file_ptr: 0,
            cur_cmd: 0,
            cur_mod_n: z0,
            cur_mod_str: None,
            cur_mod_node: NodeId::NULL,
            cur_mod_sym: SymId::NULL,
            cur_sym: SymId::NULL,
            cur_sym_mod: 0,
            restart_get_next: false,
            expand_depth_count: 0,
            expand_depth: 10000,
            bg_loc: SymId::NULL,
            eg_loc: SymId::NULL,
            job_name: None,
            extensions: 1,
            print_found_names: false,
            host: Box::new(crate::files::LocalHost),
            term_in: Default::default(),
            reading_preload: false,
            cond_ptr: NodeId::NULL,
            if_limit: 0,
            cur_if: 0,
            if_line: 0,
            loop_stack: Vec::new(),
            cur_exp: crate::deps::Value {
                ty: 0,
                data: crate::node::Data {
                    n: z0,
                    ..Default::default()
                },
            },
            var_flag: 0,
            max_c: [z0; PROTO_DEPENDENT as usize + 1],
            max_ptr: [NodeId::NULL; PROTO_DEPENDENT as usize + 1],
            max_link: [NodeId::NULL; PROTO_DEPENDENT as usize + 1],
            cur_name: String::new(),
            cur_area: String::new(),
            cur_ext: String::new(),
            area_delimiter: -1,
            ext_delimiter: -1,
            quoted_filename: false,
            name_of_file: String::new(),
            banner: "This is MetaPost, Version 2.11".into(),
            random_seed: 0,
            run_state: 0,
            finished: false,
            arc_depth: 0,
            shipped: Vec::new(),
            start_sym: SymId::NULL,
            last_add_type: 0,
            last_pending: NodeId::NULL,
            long_help_seen: false,
            wr_fname: Vec::new(),
            wr_path: Vec::new(),
            written_files: Vec::new(),
            choices: Default::default(),
            arc: Default::default(),
            pens: Default::default(),
            isect,
            edges: Default::default(),
            deps: Default::default(),
            ops,
            tfm,
            export: crate::export::State::default(),
        };
        mp.init_internals();
        // `@<Initialize the input routines@>`, as far as it needs no input.
        let fb = crate::input::FILE_BOTTOM as usize;
        mp.in_open = fb;
        mp.cur_input.index = crate::input::FILE_BOTTOM;
        mp.line_stack = vec![0; fb + 1];
        mp.input_file = vec![None; fb + 1];
        mp.mpx_name = vec![crate::input::MpxName::Absent; fb + 1];
        mp
    }

    fn init_internals(&mut self) {
        let max = 2 * GTROFFMODE as usize;
        let z = self.math.zero();
        self.internal = vec![
            Internal {
                ty: 0,
                n: z,
                s: None,
                name: Vec::new()
            };
            max + 1
        ];
        for i in 1..=GTROFFMODE as usize {
            self.internal[i].ty = KNOWN;
        }
        for i in [
            OUTPUT_FORMAT,
            OUTPUT_FILENAME,
            OUTPUT_FORMAT_OPTIONS,
            OUTPUT_TEMPLATE,
            NUMBER_SYSTEM,
            JOB_NAME,
        ] {
            self.internal[i as usize].ty = STRING_TYPE;
        }
        self.int_ptr = GTROFFMODE as usize;
    }

    /// `internal_value`.
    pub(crate) fn internal_value(&self, i: u16) -> Number {
        self.internal[i as usize].n
    }

    /// `set_internal_from_number`.
    pub(crate) fn set_internal(&mut self, i: u16, v: Number) {
        self.internal[i as usize].n = v;
    }

    // ------------------------------------------------------------------
    // Printing.

    fn wterm(&mut self, s: &[u8]) {
        self.term_out.extend_from_slice(s);
    }

    fn wlog(&mut self, s: &[u8]) {
        self.log_out.extend_from_slice(s);
    }

    /// `mp_print_ln`.
    pub(crate) fn print_ln(&mut self) {
        match self.selector {
            TERM_AND_LOG => {
                self.wterm(b"\n");
                self.wlog(b"\n");
                self.term_offset = 0;
                self.file_offset = 0;
            }
            LOG_ONLY => {
                self.wlog(b"\n");
                self.file_offset = 0;
            }
            TERM_ONLY => {
                self.wterm(b"\n");
                self.term_offset = 0;
            }
            NO_PRINT | PSEUDO | NEW_STRING => {}
            s => {
                let i = (s - WRITE_FILE) as usize;
                self.wr_file[i].push(b'\n');
            }
        }
    }

    /// `mp_print_visible_char`.
    fn print_visible_char(&mut self, s: u8) {
        match self.selector {
            TERM_AND_LOG => {
                self.wterm(&[s]);
                self.wlog(&[s]);
                self.term_offset += 1;
                self.file_offset += 1;
                if self.term_offset == self.max_print_line {
                    self.wterm(b"\n");
                    self.term_offset = 0;
                }
                if self.file_offset == self.max_print_line {
                    self.wlog(b"\n");
                    self.file_offset = 0;
                }
            }
            LOG_ONLY => {
                self.wlog(&[s]);
                self.file_offset += 1;
                if self.file_offset == self.max_print_line {
                    self.print_ln();
                }
            }
            TERM_ONLY => {
                self.wterm(&[s]);
                self.term_offset += 1;
                if self.term_offset == self.max_print_line {
                    self.print_ln();
                }
            }
            NO_PRINT => {}
            PSEUDO => {
                if self.tally < self.trick_count {
                    let i = (self.tally % self.error_line) as usize;
                    self.trick_buf[i] = s;
                }
            }
            NEW_STRING => self.cur_string.push(s),
            sel => {
                let i = (sel - WRITE_FILE) as usize;
                self.wr_file[i].push(s);
            }
        }
        self.tally += 1;
    }

    /// `mp_print_char`.
    pub(crate) fn print_char(&mut self, k: u8) {
        if self.utf8_mode || self.selector < PSEUDO || self.selector >= WRITE_FILE {
            self.print_visible_char(k);
        } else if k < b' ' || k == 127 {
            self.print("^^");
            if k < 0o100 {
                self.print_visible_char(k + 0o100);
            } else if k < 0o200 {
                self.print_visible_char(k - 0o100);
            } else {
                let hex = |l: u8| if l < 10 { b'0' + l } else { b'a' + l - 10 };
                self.print_visible_char(hex(k / 16));
                self.print_visible_char(hex(k % 16));
            }
        } else {
            self.print_visible_char(k);
        }
    }

    /// `mp_do_print`.
    pub(crate) fn print_bytes(&mut self, s: &[u8]) {
        if self.selector == NEW_STRING {
            self.cur_string.extend_from_slice(s);
        } else {
            for &c in s {
                self.print_char(c);
            }
        }
    }

    /// `mp_print`.
    pub(crate) fn print(&mut self, s: &str) {
        self.print_bytes(s.as_bytes());
    }

    /// `mp_print_str`.
    pub(crate) fn print_str(&mut self, s: &[u8]) {
        self.print_bytes(s);
    }

    /// `mp_print_nl`.
    pub(crate) fn print_nl(&mut self, s: &str) {
        match self.selector {
            TERM_AND_LOG => {
                if self.term_offset > 0 || self.file_offset > 0 {
                    self.print_ln();
                }
            }
            LOG_ONLY => {
                if self.file_offset > 0 {
                    self.print_ln();
                }
            }
            TERM_ONLY => {
                if self.term_offset > 0 {
                    self.print_ln();
                }
            }
            _ => {}
        }
        self.print(s);
    }

    /// `mp_print_int`.
    pub(crate) fn print_int(&mut self, n: i64) {
        self.print(&n.to_string());
    }

    /// `mp_print_dd`: two digits.
    pub(crate) fn print_dd(&mut self, n: i32) {
        let n = n.abs() % 100;
        self.print_char(b'0' + (n / 10) as u8);
        self.print_char(b'0' + (n % 10) as u8);
    }

    /// `print_number`.
    pub(crate) fn print_number(&mut self, n: Number) {
        let s = n.to_string_mp();
        self.print(&s);
    }

    /// `mp_print_two`: `(x,y)`.
    pub(crate) fn print_two(&mut self, x: Number, y: Number) {
        self.print_char(b'(');
        self.print_number(x);
        self.print_char(b',');
        self.print_number(y);
        self.print_char(b')');
    }

    // ------------------------------------------------------------------
    // Diagnostics.

    /// `mp_begin_diagnostic`.
    pub(crate) fn begin_diagnostic(&mut self) {
        self.old_setting = self.selector;
        if self.internal_value(TRACING_ONLINE).nonpositive() && self.selector == TERM_AND_LOG {
            self.selector -= 1;
            if self.history == SPOTLESS {
                self.history = WARNING_ISSUED;
            }
        }
    }

    /// `mp_end_diagnostic`.
    pub(crate) fn end_diagnostic(&mut self, blank_line: bool) {
        self.print_nl("");
        if blank_line {
            self.print_ln();
        }
        self.selector = self.old_setting;
    }

    /// `mp_print_diagnostic`.
    pub(crate) fn print_diagnostic(&mut self, s: &str, t: &str, nuline: bool) {
        self.begin_diagnostic();
        if nuline {
            self.print_nl(s);
        } else {
            self.print(s);
        }
        self.print(" at line ");
        let l = self.true_line();
        self.print_int(l as i64);
        self.print(t);
        self.print_char(b':');
    }

    // ------------------------------------------------------------------
    // Errors.

    /// `mp_jump_out`: leaves the interpreter.
    pub(crate) fn jump_out(&mut self) -> ! {
        if self.history < SYSTEM_ERROR_STOP {
            self.close_files_and_terminate();
        }
        std::panic::resume_unwind(Box::new(JumpOut))
    }

    /// `mp_warn`.
    pub(crate) fn warn(&mut self, msg: &str) {
        let saved = self.selector;
        self.normalize_selector();
        self.print_nl("Warning: ");
        self.print(msg);
        self.print_ln();
        self.selector = saved;
    }

    /// `mp_error`: reports an error, with its help lines.
    pub(crate) fn error(&mut self, msg: &str, help: &[&str], deletions_allowed: bool) {
        let _ = deletions_allowed;
        self.print_err(msg);
        if self.history < ERROR_MESSAGE_ISSUED {
            self.history = ERROR_MESSAGE_ISSUED;
        }
        self.print_char(b'.');
        self.show_context();
        if self.halt_on_error {
            self.history = FATAL_ERROR_STOP;
            self.jump_out();
        }
        self.error_count += 1;
        if self.error_count == 100 {
            self.print_nl("(That makes 100 errors; please try again.)");
            self.history = FATAL_ERROR_STOP;
            self.jump_out();
        }
        // Put the help message on the transcript file.
        if !self.noninteractive && self.interaction > BATCH_MODE {
            self.selector -= 1;
        }
        if self.use_err_help {
            self.print_nl("");
            self.print_err_help();
        } else {
            for h in help {
                self.print_nl(h);
            }
            self.print_ln();
            if !self.noninteractive && self.interaction > BATCH_MODE {
                self.selector += 1;
            }
            self.print_ln();
        }
    }

    /// Reports a [`MathError`] (`mp_error` with deletions allowed).
    pub(crate) fn math_error(&mut self, e: MathError) {
        self.error(&e.msg, e.help, true);
    }

    /// The result of a math routine that can fail: the value, after
    /// reporting the error if there is one.
    pub(crate) fn checked(&mut self, r: Result<Number, (Number, MathError)>) -> Number {
        match r {
            Ok(v) => v,
            Err((v, e)) => {
                self.math_error(e);
                v
            }
        }
    }

    /// Prints `err_help`, possibly on several lines.
    fn print_err_help(&mut self) {
        let Some(h) = self.err_help.clone() else {
            return;
        };
        let mut j = 0;
        while j < h.len() {
            if h[j] != b'%' {
                self.print_bytes(&h[j..j + 1]);
            } else if j + 1 == h.len() {
                self.print_ln();
            } else {
                j += 1;
                self.print_char(b'%');
            }
            j += 1;
        }
    }

    /// `mp_normalize_selector`.
    pub(crate) fn normalize_selector(&mut self) {
        self.selector = if self.log_opened {
            TERM_AND_LOG
        } else {
            TERM_ONLY
        };
        if !self.log_opened {
            self.open_log_file();
        }
        if self.interaction == BATCH_MODE {
            self.selector -= 1;
        }
    }

    /// `mp_fatal_error`.
    pub(crate) fn fatal_error(&mut self, s: &str) -> ! {
        self.normalize_selector();
        if self.interaction == ERROR_STOP_MODE {
            self.interaction = SCROLL_MODE;
        }
        if self.log_opened {
            self.error("Emergency stop", &[s], true);
        }
        self.history = FATAL_ERROR_STOP;
        self.jump_out()
    }

    /// `mp_overflow`.
    pub(crate) fn overflow(&mut self, s: &str, n: i64) -> ! {
        self.normalize_selector();
        let msg = format!("MetaPost capacity exceeded, sorry [{s}={n}]");
        if self.interaction == ERROR_STOP_MODE {
            self.interaction = SCROLL_MODE;
        }
        if self.log_opened {
            self.error(
                &msg,
                &[
                    "If you really absolutely need more capacity,",
                    "you can ask a wizard to enlarge me.",
                ],
                true,
            );
        }
        self.history = FATAL_ERROR_STOP;
        self.jump_out()
    }

    /// `mp_confusion`: a consistency check failed.
    pub(crate) fn confusion(&mut self, s: &str) -> ! {
        self.normalize_selector();
        let (msg, help): (String, &[&str]) = if self.history < ERROR_MESSAGE_ISSUED {
            (
                format!("This can't happen ({s})"),
                &["I'm broken. Please show this to someone who can fix can fix"],
            )
        } else {
            (
                "I can't go on meeting you like this".into(),
                &[
                    "One of your faux pas seems to have wounded me deeply...",
                    "in fact, I'm barely conscious. Please fix it and try again.",
                ],
            )
        };
        if self.interaction == ERROR_STOP_MODE {
            self.interaction = SCROLL_MODE;
        }
        if self.log_opened {
            self.error(&msg, help, true);
        }
        self.history = FATAL_ERROR_STOP;
        self.jump_out()
    }

    /// `check_arith`: reports an arithmetic overflow, if one happened.
    pub(crate) fn check_arith(&mut self) {
        if self.math.arith_error {
            self.clear_arith();
        }
    }

    /// `mp_clear_arith`.
    pub(crate) fn clear_arith(&mut self) {
        self.error(
            "Arithmetic overflow",
            &[
                "Uh, oh. A little while ago one of the quantities that I was",
                "computing got too large, so I'm afraid your answers will be",
                "somewhat askew. You'll probably have to adopt different",
                "tactics next time. But I shall try to carry on anyway.",
            ],
            true,
        );
        self.math.arith_error = false;
    }

    // ------------------------------------------------------------------
    // Provided by the input and parsing modules (ported later): these are
    // placeholders the geometric modules may call.

    /// `mp_print_err`: `! msg` (or `file:line: msg`).
    pub(crate) fn print_err(&mut self, msg: &str) {
        self.print_nl("! ");
        self.print(msg);
    }
}
