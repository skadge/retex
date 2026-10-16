//! Smaller commands: extensions (`\write`, `\openout`, `\special`),
//! LuaTeX's `normal` commands, hyphenation data, directions, random
//! numbers, Lua calls and backend hooks.

use std::rc::Rc;

use crate::Engine;
use crate::cmd::Cmd;
use crate::input::TokKind;
use crate::primitives_gen as pg;
use crate::token::{Token, TokenList};

/// `extension` modifiers.
#[allow(missing_docs)]
pub mod ext {
    pub const OPEN: u32 = 0;
    pub const WRITE: u32 = 1;
    pub const CLOSE: u32 = 2;
    pub const IMMEDIATE: u32 = 4;
    pub const DEFERRED: u32 = 5;
    pub const SPECIAL: u32 = 6;
    pub const SAVE_BOX_RESOURCE: u32 = 7;
    pub const USE_BOX_RESOURCE: u32 = 8;
    pub const SAVE_IMAGE_RESOURCE: u32 = 9;
    pub const USE_IMAGE_RESOURCE: u32 = 10;
    pub const END_LOCAL_CONTROL: u32 = 11;
    pub const DVI_EXTENSION: u32 = 12;
    pub const PDF_EXTENSION: u32 = 13;
}

impl Engine {
    /// Extension commands (`do_extension`).
    pub fn do_extension(&mut self) {
        match self.cur_chr {
            ext::IMMEDIATE => {
                self.get_x_token();
                if self.cur_cmd == Cmd::Extension {
                    match self.cur_chr {
                        ext::OPEN => {
                            self.scan_stream_and_open(true);
                            return;
                        }
                        ext::WRITE => {
                            let (stream, list) = self.scan_write();
                            self.write_out(stream, &list);
                            return;
                        }
                        ext::CLOSE => {
                            self.scan_int();
                            let n = self.cur_val;
                            self.close_write_stream(n);
                            return;
                        }
                        ext::PDF_EXTENSION => {
                            self.pdf_extension(true);
                            return;
                        }
                        _ => {}
                    }
                }
                self.back_input();
            }
            ext::OPEN => self.scan_stream_and_open(false),
            ext::WRITE => {
                let (stream, list) = self.scan_write();
                self.append_whatsit(crate::nodes::Whatsit::Write { stream, data: list });
            }
            ext::CLOSE => {
                self.scan_limited_stream();
                let stream = self.cur_val as u32;
                self.append_whatsit(crate::nodes::Whatsit::Close { stream });
            }
            ext::SPECIAL => {
                let toks = self.scan_toks_expanded();
                let data =
                    self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX));
                self.append_whatsit(crate::nodes::Whatsit::Special { data });
            }
            ext::PDF_EXTENSION => self.pdf_extension(false),
            ext::END_LOCAL_CONTROL => {}
            _ => {
                let (c, r) = (self.cur_cmd, self.cur_chr);
                let s = self.print_to_string(|e| e.print_cmd_chr(c, r));
                self.not_implemented(&String::from_utf8_lossy(&s));
            }
        }
    }

    fn scan_stream_and_open(&mut self, immediate: bool) {
        self.scan_limited_stream();
        let n = self.cur_val;
        self.scan_optional_equals();
        let name = self.scan_file_name();
        if immediate {
            self.open_write_stream(n, &name);
        } else {
            self.append_whatsit(crate::nodes::Whatsit::Open {
                stream: n as u32,
                name,
            });
        }
    }

    /// Scans a `\openout`/`\closeout` stream number (0–127).
    fn scan_limited_stream(&mut self) {
        self.scan_int();
        let n = self.cur_val;
        if !(0..=127).contains(&n) {
            self.print_err("Bad number");
            self.printer.print_str(" (");
            self.printer.print_int(i64::from(n));
            self.printer.print_char(')' as u32);
            self.help(&[
                "Since I expected to read a number between 0 and 127,",
                "I changed this one to zero.",
            ]);
            self.int_error_plain();
            self.cur_val = 0;
        }
    }

    /// Completes an error without printing the value again.
    fn int_error_plain(&mut self) {
        self.error();
    }

    /// Appends a whatsit node to the current list.
    pub fn append_whatsit(&mut self, w: crate::nodes::Whatsit) {
        let sub = whatsit_subtype(&w);
        let p = self.new_node(
            crate::nodes::id::WHATSIT,
            sub,
            crate::nodes::NodeData::Whatsit(Box::new(w)),
        );
        self.tail_append(p);
    }

    /// Opens `\write` stream `n` on file `name` (`.tex` added if no
    /// extension).
    pub fn open_write_stream(&mut self, n: i32, name: &[u8]) {
        if !(0..=127).contains(&n) {
            return;
        }
        let mut s = String::from_utf8_lossy(name).into_owned();
        if std::path::Path::new(&s).extension().is_none() {
            s.push_str(".tex");
        }
        let mut path = std::path::PathBuf::from(&s);
        if let Some(dir) = &self.files.output_dir {
            path = dir.join(path);
        }
        match std::fs::File::create(&path) {
            Ok(f) => {
                let w = crate::files::RecordingWriter::new(f, path.clone(), self.written_sink());
                self.printer.open_write(n as u32, Box::new(w));
                // LuaTeX logs \openout in the log file.
                let old = self.printer.selector;
                if self.printer.log_opened() {
                    self.printer.selector = crate::print::Selector::LogOnly;
                    self.printer.print_nl("\\openout");
                    self.printer.print_int(n.into());
                    self.printer.print_str(" = ");
                    self.printer.print_bytes(s.as_bytes());
                    self.printer.print_char('.' as u32);
                    self.printer.print_nl("");
                    self.printer.print_ln();
                    self.printer.selector = old;
                }
            }
            Err(_) => {
                self.prompt_file_name(name, "output file name", ".tex");
            }
        }
    }

    /// Closes `\write` stream `n`.
    pub fn close_write_stream(&mut self, n: i32) {
        if (0..=127).contains(&n) {
            self.printer.close_write(n as u32);
        }
    }

    /// Scans `\write <n> {…}`; returns the stream and the unexpanded list.
    fn scan_write(&mut self) -> (i32, TokenList) {
        self.scan_int();
        let n = self.cur_val;
        let list = self.scan_general_text();
        (n, list)
    }

    /// Expands and writes a `\write` text (`write_out`).
    pub fn write_out(&mut self, stream: i32, list: &TokenList) {
        // Expand the list as \edef does, with \endwrite as terminator.
        let mut toks: Vec<Token> = Vec::with_capacity(list.len() + 2);
        toks.push(Token::RIGHT_BRACE);
        toks.push(Token::cs(self.cs.end_write));
        let q: TokenList = Rc::from(toks);
        self.ins_list(q);
        self.begin_token_list(list.clone(), TokKind::WriteText);
        let q: TokenList = Rc::from(vec![Token::LEFT_BRACE]);
        self.ins_list(q);
        let old_mode = self.mode;
        self.mode = crate::maincontrol::Mode::None;
        self.cur_cs = self.cs.end_write;
        let save_def = self.def_ref_cs;
        self.def_ref_cs = self.cs.end_write;
        let expanded = self.scan_toks(false, true);
        self.def_ref_cs = save_def;
        self.get_token();
        if self.cur_tok != Token::cs(self.cs.end_write) {
            self.print_err("Unbalanced write command");
            self.help(&[
                "On this page there's a \\write with fewer real {'s than }'s.",
                "I can't handle that very well; good luck.",
            ]);
            self.error();
            loop {
                self.get_token();
                if self.cur_tok == Token::cs(self.cs.end_write) {
                    break;
                }
            }
        }
        self.mode = old_mode;
        let old = self.printer.selector;
        let j = stream;
        let to_file = (0..=127).contains(&j) && self.printer.write_open(j as u32);
        if to_file {
            self.printer.selector = crate::print::Selector::File(j as u32);
        } else {
            if j == 17 && old == crate::print::Selector::TermAndLog {
                self.printer.selector = crate::print::Selector::LogOnly;
            }
            self.printer.print_nl("");
        }
        self.token_show_list(&expanded, 0, expanded.len(), 10_000_000);
        self.printer.print_ln();
        self.printer.selector = old;
    }

    /// LuaTeX's `normal` commands (`\savecatcodetable`, …).
    pub fn do_normal(&mut self) {
        match self.cur_chr {
            0 => {
                // \savecatcodetable n
                self.scan_int();
                let n = self.cur_val as u32;
                let table = self.eqtb.cur_cat_table();
                let copy = self
                    .eqtb
                    .catcode_tables
                    .get(&table)
                    .cloned()
                    .unwrap_or_else(|| crate::eqtb::CodeTable::new(crate::eqtb::initex_catcode));
                self.eqtb.catcode_tables.insert(n, copy);
            }
            1 => {
                // \initcatcodetable n
                self.scan_int();
                let n = self.cur_val as u32;
                self.eqtb
                    .catcode_tables
                    .insert(n, crate::eqtb::CodeTable::new(crate::eqtb::initex_catcode));
            }
            2 => {
                self.scan_int();
                self.random_seed = self.cur_val;
            }
            3 => {}
            4 | 5 => {
                // \latelua: a whatsit executed at shipout.
                let data = self.scan_general_text();
                self.append_whatsit(crate::nodes::Whatsit::LateLua {
                    data: crate::nodes::LateData::Tokens(data),
                    name: Vec::new(),
                });
            }
            _ => {
                self.scan_font_ident();
            }
        }
    }

    /// Scans a direction specifier (`TLT`, `TRT`, `RTT`, `LTL`).
    pub fn scan_direction_spec(&mut self) -> i32 {
        for (i, name) in ["TLT", "TRT", "LTL", "RTT"].iter().enumerate() {
            if self.scan_keyword(name) {
                self.scan_optional_space();
                return i as i32;
            }
        }
        self.print_err("Bad direction");
        self.help(&[]);
        self.error();
        0
    }

    /// Stores a direction parameter (`\textdir` etc.).
    pub fn assign_dir_param(&mut self, global: bool, p: u32, d: i32) {
        self.dirs[p as usize % 8] = d;
        let _ = global;
    }

    /// Reads a direction parameter.
    pub fn dir_param(&self, p: u32) -> i32 {
        self.dirs[p as usize % 8]
    }

    /// Sets the direction of a box register.
    pub fn set_box_dir(&mut self, _n: u32, _d: i32) {}

    /// `\uniformdeviate n`.
    pub fn uniform_deviate(&mut self, n: i32) -> i32 {
        // A simple LCG until the exact generator is matched.
        self.random_seed = self
            .random_seed
            .wrapping_mul(1_103_515_245)
            .wrapping_add(12345);
        if n == 0 {
            0
        } else {
            (self.random_seed.unsigned_abs() % n.unsigned_abs()) as i32 * n.signum()
        }
    }

    /// `\normaldeviate`.
    pub fn normal_deviate(&mut self) -> i32 {
        0
    }

    /// LuaTeX's `\immediateassignment` / `\immediateassigned`.
    pub fn immediate_assignment(&mut self, group: bool) {
        if group {
            let list = self.scan_general_text();
            let _ = list;
        } else {
            self.get_x_token();
            if self.cur_cmd > Cmd::MAX_NON_PREFIXED {
                self.prefixed_command();
            }
        }
    }

    /// `\pdfextension …`.
    pub fn pdf_extension(&mut self, _immediate: bool) {
        use crate::nodes::{LateData, Whatsit};
        // In DVI mode LuaTeX ignores \pdfextension.
        if self.eqtb.int(pg::assign_int::OUTPUTMODE) <= 0 {
            return;
        }
        if self.scan_keyword("literal") {
            let late = self.scan_keyword("shipout");
            let mode = if self.scan_keyword("direct") {
                2
            } else if self.scan_keyword("page") {
                1
            } else if self.scan_keyword("raw") {
                3
            } else if self.scan_keyword("text") {
                4
            } else if self.scan_keyword("font") {
                5
            } else {
                let _ = self.scan_keyword("origin");
                0
            };
            let data = if late {
                LateData::Tokens(self.scan_general_text())
            } else {
                let toks = self.scan_toks_expanded();
                LateData::Bytes(
                    self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX)),
                )
            };
            self.append_whatsit(Whatsit::PdfLiteral { mode, data, late });
        } else if self.scan_keyword("colorstack") {
            self.scan_int();
            let stack = self.cur_val;
            let cmd = if self.scan_keyword("set") {
                0
            } else if self.scan_keyword("push") {
                1
            } else if self.scan_keyword("pop") {
                2
            } else {
                let _ = self.scan_keyword("current");
                3
            };
            let data = if cmd < 2 {
                let toks = self.scan_toks_expanded();
                self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX))
            } else {
                Vec::new()
            };
            self.append_whatsit(Whatsit::PdfColorstack { stack, cmd, data });
        } else if self.scan_keyword("save") {
            self.append_whatsit(Whatsit::PdfSave);
        } else if self.scan_keyword("restore") {
            self.append_whatsit(Whatsit::PdfRestore);
        } else if self.scan_keyword("setmatrix") {
            let toks = self.scan_toks_expanded();
            let data = self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX));
            self.append_whatsit(Whatsit::PdfSetmatrix { data });
        } else {
            for kw in [
                "info",
                "catalog",
                "names",
                "trailer",
                "mapfile",
                "mapline",
                "includechars",
                "pageattr",
                "pagesattr",
                "pageresources",
            ] {
                if self.scan_keyword(kw) {
                    let _ = self.scan_toks_expanded();
                    return;
                }
            }
        }
    }

    /// `\pdfvariable` and `\pdffeedback` in expansion contexts.
    pub fn backend_expandable(&mut self) {
        if self.cur_cmd == Cmd::Variable {
            self.expand_backend_variable();
        } else {
            self.expand_backend_feedback();
        }
    }

    /// The last saved box/image resource indices.
    pub fn last_saved_resource(&self, _m: u32) -> i32 {
        0
    }

    /// `\luadef`.
    pub fn def_lua_call(&mut self, global: bool) {
        self.get_r_token();
        let p = self.cur_cs;
        self.scan_optional_equals();
        self.scan_int();
        let m = crate::eqtb::Meaning::prim(Cmd::LuaCall, self.cur_val as u32);
        self.define(
            global,
            crate::eqtb::Loc::Cs(p),
            crate::eqtb::Val::Meaning(m),
        );
    }

    /// Runs Lua code for `\directlua`.
    pub fn run_lua(&mut self, code: &[u8]) {
        let Some(host) = self.lua.clone() else {
            self.print_err("retex: \\directlua needs the Lua interpreter");
            self.help(&[]);
            self.error();
            return;
        };
        let r = host.run(self, "\\directlua", code);
        if let Err(msg) = r {
            self.lua_error(&msg);
        }
    }

    /// Reports a Lua error the way LuaTeX does.
    pub fn lua_error(&mut self, msg: &str) {
        self.print_err("LuaTeX error ");
        self.printer.print_str(msg);
        self.help(&[
            "The lua interpreter ran into a problem, so the",
            "remainder of this lua chunk will be ignored.",
        ]);
        self.error();
    }

    /// Calls a registered Lua function (`\luafunction n`).
    pub fn call_lua_function(&mut self, n: i32) {
        let code = format!("return lua.get_functions_table()[{n}]()");
        self.run_lua(code.as_bytes());
    }

    /// Calls stored Lua bytecode (`\luabytecode n`).
    pub fn call_lua_bytecode(&mut self, n: i32) {
        let code = format!("return lua.bytecode[{n}]()");
        self.run_lua(code.as_bytes());
    }

    /// Expandable Lua calls defined by `\luadef`.
    pub fn lua_expandable_call(&mut self) {
        let n = self.cur_chr as i32;
        self.call_lua_function(n);
    }

    /// Finishes output files at the end of the run (PDF backend hook).
    pub fn finish_output(&mut self) {
        self.finish_backend();
        if let Some(hook) = self.finish_hook.take() {
            hook(self);
        }
    }

    /// The sink where written file contents are recorded.
    fn written_sink(&self) -> crate::files::WrittenSink {
        self.written_sink.clone()
    }

    /// Stores a muglue `\Umath…` parameter.
    pub fn store_math_param_glue(&mut self, g: crate::glue::Glue) -> i32 {
        self.math_glues.push(g);
        (self.math_glues.len() - 1) as i32
    }

    /// Retrieves a muglue `\Umath…` parameter.
    pub fn math_param_glue(&self, v: i32) -> crate::glue::Glue {
        self.math_glues
            .get(v as usize)
            .copied()
            .unwrap_or(crate::glue::Glue::ZERO)
    }
}

/// Avoids an unused import warning while `pg` is not used directly.
#[allow(dead_code)]
const _PG: u32 = pg::assign_int::COUNT;

impl Engine {
    /// Converts a dimension string like `"1.5pt"` to scaled points by
    /// running TeX's dimension scanner on it (for the Lua API).
    pub fn dimen_from_string(&mut self, s: &str) -> i64 {
        let mut toks = crate::the::str_toks(s.as_bytes());
        let stop = Token::cs(self.cs.frozen_relax);
        toks.push(stop);
        let depth = self.input.stack.len();
        self.ins_list(Rc::from(toks));
        self.scan_normal_dimen();
        let v = self.cur_val;
        // Discard whatever the scanner left, up to the stop marker.
        while self.input.stack.len() > depth {
            self.get_token();
            if self.cur_tok == stop {
                break;
            }
        }
        i64::from(v)
    }
}

/// The LuaTeX whatsit subtype of a whatsit payload.
fn whatsit_subtype(w: &crate::nodes::Whatsit) -> u16 {
    use crate::nodes::{Whatsit, whatsit_sub as ws};
    match w {
        Whatsit::Open { .. } => ws::OPEN,
        Whatsit::Write { .. } => ws::WRITE,
        Whatsit::Close { .. } => ws::CLOSE,
        Whatsit::Special { .. } => ws::SPECIAL,
        Whatsit::LateLua { .. } => ws::LATE_LUA,
        Whatsit::PdfLiteral { late, .. } => {
            if *late {
                ws::PDF_LATE_LITERAL
            } else {
                ws::PDF_LITERAL
            }
        }
        Whatsit::SavePos => ws::SAVE_POS,
        Whatsit::PdfColorstack { .. } => ws::PDF_COLORSTACK,
        Whatsit::PdfSetmatrix { .. } => ws::PDF_SETMATRIX,
        Whatsit::PdfSave => ws::PDF_SAVE,
        Whatsit::PdfRestore => ws::PDF_RESTORE,
        Whatsit::Other { .. } => ws::USER_DEFINED,
    }
}
