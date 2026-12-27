//! Engine construction, IniTeX initialization and the job driver.

use std::collections::HashMap;

use crate::Callback;
use crate::Engine;
use crate::cmd::Cmd;
use crate::cond::CondState;
use crate::eqtb::{Eqtb, Meaning};
use crate::error::{ErrorState, Interaction, JumpOut};
use crate::files::FileState;
use crate::fonts::{FontInfo, FontTable};
use crate::hash::{CsId, CsTable, NO_CS};
use crate::input::{InputState, LineSource};
use crate::maincontrol::Mode;
use crate::nodes::Nodes;
use crate::primitives_gen::{self as pg, Group};
use crate::print::{Printer, Selector};
use crate::save::SaveStack;
use crate::scan::ValLevel;
use crate::token::Token;

/// Well-known control sequences.
#[derive(Clone, Copy, Debug, Default)]
pub struct KnownCs {
    /// `\par`.
    pub par: CsId,
    /// `\inaccessible` (`frozen_protection`).
    pub(crate) frozen_protection: CsId,
    /// Frozen `\cr`.
    pub(crate) frozen_cr: CsId,
    /// Frozen `\endgroup`.
    pub frozen_end_group: CsId,
    /// Frozen `\right`.
    pub(crate) frozen_right: CsId,
    /// Frozen `\fi`.
    pub frozen_fi: CsId,
    /// Frozen `\endtemplate` (`end_template`).
    pub(crate) frozen_end_template: CsId,
    /// Frozen `\endtemplate` (`endv`).
    pub(crate) frozen_endv: CsId,
    /// Frozen `\relax`.
    pub(crate) frozen_relax: CsId,
    /// `\endwrite`.
    pub(crate) end_write: CsId,
    /// `\notexpanded:` (`frozen_dont_expand`).
    pub(crate) frozen_dont_expand: CsId,
    /// Frozen `\special`.
    pub(crate) frozen_special: CsId,
    /// Frozen `\nullfont`.
    pub(crate) frozen_null_font: CsId,
    /// The marker ending a local control loop.
    pub(crate) end_local: CsId,
}

/// Options for a run.
#[derive(Clone, Debug)]
pub struct Options {
    /// IniTeX mode.
    pub ini: bool,
    /// The pdfTeX identity (`--compat=pdftex`): IniTeX defines pdfTeX's
    /// primitives instead of LuaTeX's (`crate::primitives::pdftex_set`).
    pub pdftex: bool,
    /// `-8bit`: in the pdfTeX identity, every byte is printable.
    pub eight_bit: bool,
    /// Initial interaction mode.
    pub interaction: Interaction,
    /// `-jobname`.
    pub job_name: Option<String>,
    /// `-output-directory`.
    pub output_dir: Option<std::path::PathBuf>,
    /// The first line: the remaining command-line arguments joined.
    pub first_line: String,
    /// `-file-line-error`.
    pub file_line_error: bool,
    /// Seconds since the epoch for `\time`, `\day`, … (from
    /// `SOURCE_DATE_EPOCH` or the clock).
    pub epoch: Option<i64>,
    /// `-utc`: use UTC instead of local time for the job's date.
    pub utc: bool,
    /// Shell escape: 0 disabled, 1 enabled, 2 restricted to the commands
    /// in `shell_escape_commands` (LuaTeX's `status.shell_escape`).
    pub shell_escape: u8,
    /// With `shell_escape` 2: only the commands retex answers in process.
    pub shell_in_process: bool,
    /// `max_print_line`, `error_line`, `half_error_line`.
    pub line_lengths: (usize, usize, usize),
    /// `-halt-on-error`.
    pub halt_on_error: bool,
    /// `-output-comment`: the DVI preamble comment (else LuaTeX's dated
    /// one).
    pub output_comment: Option<String>,
    /// Initial values of integer parameters, set after the format is
    /// loaded (`-output-format` sets `\outputmode`, `-draftmode`
    /// `\draftmode`, `-synctex` `\synctex`).
    pub int_params: Vec<(u32, i32)>,
    /// Set to stop the run at the next interrupt check, as a fatal error
    /// (a cancelled library build); see also [`crate::INTERRUPT`].
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The macro expansions without progress after which the run stops
    /// ([`crate::loops`]); 0 for no limit.
    pub max_expansions: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            ini: true,
            pdftex: false,
            eight_bit: false,
            interaction: Interaction::ErrorStop,
            job_name: None,
            output_dir: None,
            first_line: String::new(),
            file_line_error: false,
            epoch: None,
            utc: false,
            shell_escape: 2,
            shell_in_process: false,
            line_lengths: (79, 79, 50),
            halt_on_error: false,
            output_comment: None,
            int_params: Vec::new(),
            cancel: None,
            max_expansions: crate::loops::DEFAULT_MAX_EXPANSIONS,
        }
    }
}

/// Outcome of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `\end` was reached.
    Ended,
    /// `\dump` was reached in IniTeX mode.
    Dumped,
    /// The run was aborted by a fatal error.
    Aborted,
}

impl Engine {
    /// A fresh IniTeX engine writing to `term`.
    pub fn new(options: &Options, term: Box<dyn std::io::Write>) -> Engine {
        let mut printer = Printer::new(term);
        printer.max_print_line = options.line_lengths.0;
        printer.error_line = options.line_lengths.1;
        printer.half_error_line = options.line_lengths.2;
        // The pdfTeX identity reads and prints bytes.
        crate::utf8x::set_bytes(options.pdftex);
        printer.eight_bit = options.pdftex;
        if options.eight_bit {
            printer.printable = [true; 256];
        }
        let mut e = Engine {
            instance: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
            hash: CsTable::new(),
            eqtb: Eqtb::initex(),
            save: SaveStack::default(),
            input: InputState::default(),
            printer,
            err: ErrorState::default(),
            cond: CondState::default(),
            files: FileState::default(),
            kpse: None,
            lua: None,
            cur_cmd: Cmd::Relax,
            cur_chr: 0,
            cur_cs: NO_CS,
            cur_tok: Token(0),
            cur_val: 0,
            cur_glue: crate::glue::Glue::ZERO,
            cur_toks: None,
            cur_val_level: ValLevel::Int,
            cs: KnownCs::default(),
            ini_version: options.ini,
            shell_escape: options.shell_escape,
            shell_in_process: options.shell_in_process,
            minted2_in_process: false,
            spec_font_outlines: false,
            format_ident: String::new(),
            log_header: None,
            format_name: String::new(),
            luatex_version: 122,
            math_124: false,
            math_op_nucleus: false,
            job_name: options.job_name.clone().map(String::into_bytes),
            after_token: Token(0),
            expand_depth: 0,
            mode: Mode::Vertical,
            shown_mode: Mode::None,
            nodes: Nodes::new(),
            nest: Vec::new(),
            fonts: FontTable::default(),
            long_state: Cmd::Call,
            def_ref_cs: NO_CS,
            runaway_list: Vec::new(),
            last_cs_name: NO_CS,
            frozen_prims: HashMap::new(),
            marks: crate::typeset::Marks::default(),
            long_help_seen: false,
            dead_cycles: 0,
            insert_penalties: 0,
            last_badness: 0,
            single_mac_param: false,
            pack_dir: -1,
            pack_expanded: false,
            pack_args: None,
            random_seed: 0,
            randoms: retex_arith::random::Randoms::new(0),
            last_x_pos: 0,
            last_y_pos: 0,
            mag_set: 0,
            font_dimen_loc: None,
            depth_threshold: 0,
            breadth_max: 0,
            par_token_cs: NO_CS,
            dump_requested: false,
            exec_context: false,
            one_step: false,
            watchdog: Default::default(),
            max_expansions: options.max_expansions,
            missing_files: Vec::new(),
            origins: None,
            profiler: None,
            figures: Default::default(),
            start_ints: options.int_params.clone(),
            output_comment: options.output_comment.clone(),
            start_time: crate::clock::StartTime::default(),
            pdf_time: None,
            page: crate::typeset::PageState::default(),
            lua_functions: HashMap::new(),
            finish_hook: None,
            deferred_writes: Vec::new(),
            text_dirs: Vec::new(),
            outer_text_dirs: Vec::new(),
            outer_math_dirs: Vec::new(),
            pending_forms: Vec::new(),
            vf_frames: Vec::new(),
            form_objects: Vec::new(),
            written_sink: crate::files::WrittenSink::default(),
            math_glues: Vec::new(),
            math_params_initialized: false,
            synctex: Default::default(),
            ts: crate::typeset::TsState::default(),
            total_pages: 0,
            colorstack_values: HashMap::new(),
            pdf: crate::pdfext::PdfState::default(),
            languages: Vec::new(),
            backend: None,
            dvi: Default::default(),
            local_level: 0,
            local_nest: usize::MAX,
            lua_scanned_box: None,
            lua_scan_waiting: false,
            backend_cs: HashMap::new(),
            pending_lua_tokens: None,
            diagnostics: None,
            prompt_hook: None,
            progress_hook: None,
            diagnostics_shown: 0,
            prompted: false,
            output_written: None,
            arg_scratch: Vec::new(),
            param_scratch: Vec::new(),
            write_paths: Vec::new(),
            snapshot_cs: None,
            embedded: false,
            pdftex: options.pdftex,
            pdftex_state: Default::default(),
            char_run_goes_on: false,
            snapshot_hook: None,
            memory_hook: None,
            cancel: {
                crate::set_thread_cancel(options.cancel.clone());
                options.cancel.clone()
            },
            cancelled: false,
            page_hook: None,
            loop_hook: None,
            final_hook: None,
            begun_level: None,
            fp_cache: None,
            edit_request: None,
            images: Vec::new(),
            last_image_index: 0,
            last_image_pages: 0,
            svg_fonts_set: false,
            box_resources: Vec::new(),
            last_box_index: 0,
            input_line_for_lua: 0,
        };
        e.err.interaction = options.interaction;
        e.err.file_line_error = options.file_line_error;
        e.err.halt_on_error = options.halt_on_error;
        e.files.output_dir = options.output_dir.clone();
        e.files.command_line = options.first_line.clone().into_bytes();
        e.init_params(options.epoch, options.utc);
        e.init_known_cs();
        e.fonts.fonts.push(FontInfo::null());
        e.fonts.id_cs.push(e.cs.frozen_null_font);
        e.push_nest(Mode::Vertical);
        e.page.init(&mut e.nodes);
        // The contribution list is the list of the outer vertical mode.
        let ch = e.nest[0].head;
        e.nodes.free(e.page.contrib_head);
        e.page.contrib_head = ch;
        e.ts.font_in_short_display = -1;
        if options.ini && options.pdftex {
            e.install_pdftex();
        } else if options.ini {
            e.install_group(Group::Tex, b"");
            e.install_group(Group::Core, b"");
        }
        e.err.history = crate::error::History::Spotless;
        e
    }

    /// Sets IniTeX parameter defaults from LuaTeX's recorded values.
    fn init_params(&mut self, epoch: Option<i64>, utc: bool) {
        let data = include_str!("../data/luatex-initex-params.txt");
        for line in data.lines() {
            let mut it = line.splitn(3, ' ');
            let (Some(cmd), Some(name), Some(value)) = (it.next(), it.next(), it.next()) else {
                continue;
            };
            let Some(p) = crate::primitives::lookup(name.as_bytes()) else {
                continue;
            };
            match cmd {
                "assign_int" => {
                    if let Ok(v) = value.parse::<i32>() {
                        self.eqtb.int_par[p.chr as usize].val = v;
                    }
                }
                "assign_dimen" => {
                    if let Ok(v) = value.parse::<i32>() {
                        self.eqtb.dimen_par[p.chr as usize].val = v;
                    }
                }
                _ => {}
            }
        }
        // Date and time (local, or UTC with `-utc`).
        self.start_time = crate::clock::StartTime::new(epoch, utc);
        // pdfTeX (observed): `SOURCE_DATE_EPOCH` gives the PDF dates, in
        // UTC (`D:20231114221320Z`); `\time`, `\day`, ... and the banner
        // take it, in UTC too, only with `FORCE_SOURCE_DATE=1`, and the
        // clock otherwise.
        if self.pdftex
            && let Some(e) = epoch
        {
            let fixed = crate::clock::StartTime { unix: e, offset: 0 };
            if std::env::var("FORCE_SOURCE_DATE").is_ok_and(|v| v == "1") {
                self.start_time = fixed;
            } else {
                self.start_time = crate::clock::StartTime::new(None, utc);
                self.pdf_time = Some(fixed);
            }
        }
        self.set_date_and_time();
        self.random_seed = crate::clock::startup_random_seed();
        self.randoms.init(self.random_seed);
    }

    /// Sets `\time`, `\day`, `\month` and `\year` to the job's start
    /// (`fix_date_and_time`), also after a format brought its own values.
    fn set_date_and_time(&mut self) {
        let c = self.start_time.civil();
        use pg::assign_int as ip;
        self.eqtb.int_par[ip::TIME as usize].val = (c.hour * 60 + c.minute) as i32;
        self.eqtb.int_par[ip::DAY as usize].val = c.day as i32;
        self.eqtb.int_par[ip::MONTH as usize].val = c.month as i32;
        self.eqtb.int_par[ip::YEAR as usize].val = c.year as i32;
    }

    fn init_known_cs(&mut self) {
        let h = &mut self.hash;
        let par = h.lookup_or_insert(b"par");
        let frozen = |h: &mut CsTable, n: &str| h.new_frozen(n.as_bytes());
        let cs = KnownCs {
            par,
            frozen_protection: frozen(h, "inaccessible"),
            frozen_cr: frozen(h, "cr"),
            frozen_end_group: frozen(h, "endgroup"),
            frozen_right: frozen(h, "right"),
            frozen_fi: frozen(h, "fi"),
            frozen_end_template: frozen(h, "endtemplate"),
            frozen_endv: frozen(h, "endtemplate"),
            frozen_relax: frozen(h, "relax"),
            end_write: frozen(h, "endwrite"),
            frozen_dont_expand: frozen(h, "notexpanded:"),
            frozen_special: frozen(h, "special"),
            frozen_null_font: frozen(h, "nullfont"),
            end_local: frozen(h, "endlocalcontrol"),
        };
        self.cs = cs;
        let set = |e: &mut Engine, id: CsId, m: Meaning| {
            e.eqtb.ensure_cs(id);
            e.eqtb.cs[id.0 as usize].val = m;
            e.eqtb.cs[id.0 as usize].level = crate::eqtb::LEVEL_ONE;
        };
        let prim = |name: &str| {
            let p = crate::primitives::lookup(name.as_bytes()).expect("primitive");
            Meaning::prim(p.cmd, p.chr)
        };
        set(self, cs.frozen_cr, prim("cr"));
        set(self, cs.frozen_end_group, prim("endgroup"));
        // Observed: the `\right` that LuaTeX inserts for a missing one
        // acts as `\Umiddle`, so the formula stays open (`$\left($$`
        // repeats the error until there are 100).
        set(self, cs.frozen_right, prim("Umiddle"));
        set(self, cs.frozen_fi, prim("fi"));
        set(self, cs.frozen_relax, prim("relax"));
        set(self, cs.frozen_special, prim("special"));
        set(self, cs.frozen_null_font, Meaning::prim(Cmd::SetFont, 0));
        set(
            self,
            cs.frozen_end_template,
            Meaning::prim(Cmd::EndTemplate, 0),
        );
        set(self, cs.frozen_endv, Meaning::prim(Cmd::Endv, 0));
        set(
            self,
            cs.frozen_dont_expand,
            Meaning::prim(Cmd::DontExpand, 0),
        );
        set(self, cs.end_write, Meaning::prim(Cmd::OuterCall, 0));
        set(self, cs.frozen_protection, Meaning::UNDEFINED);
        set(
            self,
            cs.end_local,
            Meaning::prim(Cmd::Extension, crate::misc::ext::END_LOCAL_CONTROL),
        );
        self.par_token_cs = par;
    }

    /// Defines pdfTeX's primitives, under pdfTeX's names
    /// ([`crate::primitives::pdftex_set`]): IniTeX in the pdfTeX identity,
    /// where they are all defined from the start, as with `pdftex -ini
    /// -etex`.
    pub(crate) fn install_pdftex(&mut self) {
        let set = crate::primitives::pdftex_set();
        for &(name, cmd, chr) in &set {
            let cs = self.hash.lookup_or_insert(name.as_bytes());
            self.eqtb.ensure_cs(cs);
            self.eqtb.cs[cs.0 as usize].val = Meaning::prim(cmd, chr);
            self.eqtb.cs[cs.0 as usize].level = crate::eqtb::LEVEL_ONE;
        }
        // pdfTeX's IniTeX values where they differ from LuaTeX's.
        let data = include_str!("../data/pdftex-initex-params.txt");
        for line in data.lines().filter(|l| !l.starts_with('#')) {
            let Some((name, value)) = line.split_once(' ') else {
                continue;
            };
            let Ok(value) = value.trim().parse::<i32>() else {
                continue;
            };
            let Some(&(_, cmd, chr)) = set.iter().find(|p| p.0 == name) else {
                continue;
            };
            // `\pdfvariable` keywords: the parameter of the keyword.
            let (cmd, chr) = if chr >= crate::primitives::ALIAS_BASE {
                let a = &crate::primitives::pdftex_aliases()
                    [(chr - crate::primitives::ALIAS_BASE) as usize];
                match crate::backend::PDF_VARIABLES
                    .iter()
                    .find(|v| v.0 == a.keyword)
                {
                    Some(&(_, crate::backend::VarKind::Int, i)) => (Cmd::AssignInt, i),
                    Some(&(_, crate::backend::VarKind::Dimen, i)) => (Cmd::AssignDimen, i),
                    _ => continue,
                }
            } else {
                (cmd, chr)
            };
            match cmd {
                Cmd::AssignInt => self.eqtb.int_par[chr as usize].val = value,
                Cmd::AssignDimen => self.eqtb.dimen_par[chr as usize].val = value,
                _ => {}
            }
        }
    }

    /// Defines all primitives of `group` with the given name prefix.
    pub(crate) fn install_group(&mut self, group: Group, prefix: &[u8]) {
        let prims: Vec<_> = crate::primitives::group(group).collect();
        for p in prims {
            self.define_primitive(prefix, p.name.as_bytes());
        }
    }

    /// Defines primitive `name` as `prefix name`, unless that control
    /// sequence already has a meaning (`tex.enableprimitives`). Returns
    /// whether it was defined.
    pub fn define_primitive(&mut self, prefix: &[u8], name: &[u8]) -> bool {
        let Some(p) = crate::primitives::lookup(name) else {
            return false;
        };
        if p.cmd == Cmd::UndefinedCs {
            return false;
        }
        let mut full = prefix.to_vec();
        full.extend_from_slice(name);
        let cs = self.hash.lookup_or_insert(&full);
        if self.eqtb.meaning(cs).cmd != Cmd::UndefinedCs {
            return false;
        }
        self.eqtb.ensure_cs(cs);
        self.eqtb.cs[cs.0 as usize].val = Meaning::prim(p.cmd, p.chr);
        self.eqtb.cs[cs.0 as usize].level = crate::eqtb::LEVEL_ONE;
        true
    }

    /// Runs a complete job: reads the first line, executes until `\end`
    /// or `\dump`, and cleans up.
    pub fn run(&mut self) -> Outcome {
        self.forget_disk();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.run_inner();
        }));
        match result {
            Ok(()) => {
                if self.dump_requested {
                    Outcome::Dumped
                } else {
                    Outcome::Ended
                }
            }
            Err(payload) => {
                if payload.downcast_ref::<JumpOut>().is_some() {
                    Outcome::Aborted
                } else {
                    std::panic::resume_unwind(payload);
                }
            }
        }
    }

    /// Continues a job stopped at the top of its main loop (a memory image
    /// taken by the [`loop_hook`](Engine::loop_hook)) to its end, as
    /// [`run`](Engine::run) does.
    pub fn resume_run(&mut self) -> Outcome {
        // A later pass, or a rebuild of `--watch`, from a memory image:
        // files may have appeared since the directories were read.
        self.forget_disk();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.resume_main_loop();
            self.final_cleanup();
            if self.dump_requested {
                self.store_fmt_file();
            }
            self.close_files_and_terminate();
        }));
        match result {
            Ok(()) => {
                if self.dump_requested {
                    Outcome::Dumped
                } else {
                    Outcome::Ended
                }
            }
            Err(payload) => {
                if payload.downcast_ref::<JumpOut>().is_some() {
                    Outcome::Aborted
                } else {
                    std::panic::resume_unwind(payload);
                }
            }
        }
    }

    fn run_inner(&mut self) {
        for (i, v) in std::mem::take(&mut self.start_ints) {
            self.eqtb.set(
                crate::eqtb::Loc::IntPar(i),
                crate::eqtb::Val::Int(i64::from(v)),
                crate::eqtb::LEVEL_ONE,
            );
            if i == crate::primitives_gen::assign_int::SYNCTEX {
                self.synctex.option = Some(v);
            }
        }
        self.synctex_changed();
        let banner = format!(
            "This is retex, Version {} ({} compatible){}",
            env!("CARGO_PKG_VERSION"),
            self.compatible_with(),
            if self.ini_version { "  (INITEX)" } else { "" }
        );
        self.printer.term_raw(banner.as_bytes());
        self.printer.term_raw(b"\n");
        let shell = self.shell_escape_banner();
        if !shell.is_empty() {
            self.printer.term_raw(shell.as_bytes());
            self.printer.term_raw(b"\n");
        }
        // pdfTeX's note of the format's eTeX mode, after the shell escape
        // line on the terminal (before it in the log).
        if self.pdftex && !self.ini_version {
            self.printer.term_raw(b"entering extended mode\n");
        }
        self.printer.term_offset = 0;
        self.printer.update_terminal();
        // The first line goes into a terminal level.
        let first = self.files.command_line.clone();
        self.begin_file_reading(LineSource::Terminal, Vec::new(), false);
        if let Some(crate::input::Level::Text(t)) = self.input.stack.last_mut() {
            t.buf = crate::utf8x::chars(&first);
            t.loc = 0;
            t.state = crate::input::LexState::NewLine;
        }
        let elc = self.eqtb.int(pg::assign_int::ENDLINECHAR);
        if (0..=self.char_code_limit()).contains(&elc)
            && let Some(crate::input::Level::Text(t)) = self.input.stack.last_mut()
        {
            t.buf.push(elc as u32);
        }
        self.printer.new_line_char = self.eqtb.int(pg::assign_int::NEWLINECHAR);
        self.printer.selector = if self.err.interaction == Interaction::Batch {
            Selector::NoPrint
        } else {
            Selector::TermOnly
        };
        let starts_with_escape = first
            .first()
            .is_some_and(|&b| self.eqtb.catcode(u32::from(b)) == 0);
        if !first.is_empty() && !starts_with_escape {
            self.start_input();
        }
        self.history_spotless();
        self.main_control();
        self.final_cleanup();
        if self.dump_requested {
            self.store_fmt_file();
        }
        self.close_files_and_terminate();
    }

    fn history_spotless(&mut self) {
        if self.err.history == crate::error::History::FatalErrorStop {
            self.err.history = crate::error::History::Spotless;
        }
    }

    /// Writes the format file (`store_fmt_file`, §1302).
    pub(crate) fn store_fmt_file(&mut self) {
        if self.save.cur_level > crate::eqtb::LEVEL_ONE {
            self.print_err("You can't dump inside a group");
            self.help(&["`{...\\dump}' is a no-no."]);
            self.fatal_error("*** (cannot \\dump inside a group)");
        }
        // The pre_dump callback runs first; LaTeX uses it to precompile
        // data (e.g. Unicode tables) into lua.bytecode.
        if let Some(h) = self.lua.clone()
            && let Err(msg) = h.call_simple(self, Callback::PreDump)
        {
            self.lua_error(&msg);
        }
        let job =
            String::from_utf8_lossy(self.job_name.as_deref().unwrap_or(b"texput")).into_owned();
        let c = self.start_time.civil();
        self.format_ident = format!(" (format={job} {}.{}.{})", c.year, c.month, c.day);
        self.format_name = job.clone();
        let mut path = std::path::PathBuf::from(format!("{job}.fmt"));
        if let Some(dir) = &self.files.output_dir {
            path = dir.join(path);
        }
        self.printer.selector = if self.err.interaction == Interaction::Batch {
            Selector::LogOnly
        } else {
            Selector::TermAndLog
        };
        // A format whose jobs would begin with an endless expansion
        // (`crate::loops`): said before the dump, which goes on.
        for finding in self.job_start_loops() {
            self.printer.print_nl("Warning: ");
            self.printer.print_str(&finding);
            self.printer
                .print_str("; every job would begin with an error.");
            if !self.missing_files.is_empty() {
                let missing = self.missing_files.join(", ");
                self.printer.print_nl("Files looked for and not found: ");
                self.printer.print_str(&missing);
                self.printer.print_char('.' as u32);
            }
        }
        self.printer.print_nl("Beginning to dump on file ");
        self.printer.print_bytes(path.to_string_lossy().as_bytes());
        self.printer.print_nl("");
        let ident = self.format_ident.clone();
        self.printer.print_str(&ident);
        let engine_section = self.dump_engine();
        let lua_section = match self.lua.clone() {
            Some(h) => h.dump(self),
            None => Vec::new(),
        };
        if crate::timing::enabled() {
            eprintln!(
                "[format] {:>10} bytes  Lua (lua.bytecode)",
                lua_section.len()
            );
        }
        let origins = self.dump_origins();
        let mut sections: Vec<(&str, &[u8])> =
            vec![("engine", &engine_section), ("lua", &lua_section)];
        if let Some(o) = &origins {
            sections.push(("origins", o));
        }
        let data = crate::format::assemble(&sections);
        self.printer.print_nl("");
        self.printer.print_int(self.hash.len() as i64);
        self.printer.print_str(" multiletter control sequences");
        self.printer.print_nl("");
        self.printer.print_int(self.fonts.fonts.len() as i64 - 1);
        self.printer.print_str(" preloaded fonts");
        if let Err(e) = std::fs::write(&path, &data) {
            self.print_err("I can't write on file `");
            self.printer.print_bytes(path.to_string_lossy().as_bytes());
            self.printer.print_str("'.");
            self.help_owned(vec![e.to_string()]);
            self.error();
        }
    }

    /// Loads a format file into a freshly created (non-IniTeX) engine.
    pub fn load_format(&mut self, data: &[u8]) -> Result<(), crate::format::FormatError> {
        let sections = crate::format::disassemble(data)?;
        crate::timing::mark("format: sections checked");
        for (name, bytes) in &sections {
            if *name == "engine" {
                self.undump_engine(bytes)?;
            }
        }
        // The date of the job, not of the format.
        self.set_date_and_time();
        // TeX Live makes pdfTeX's formats with `-translate-file=cp227.tcx`,
        // which they keep: tab, line feed, vertical tab and the codes 128
        // to 255 print as they are (a log shows `Missing character: There
        // is no <byte> in font cmr12!`).
        if self.pdftex {
            for b in [9, 10, 11].into_iter().chain(128..=255) {
                self.printer.printable[b] = true;
            }
        }
        // Formats written by earlier versions have a frozen `\right` that
        // acts as `\right`.
        let p = crate::primitives::lookup(b"Umiddle").expect("primitive");
        let id = self.cs.frozen_right;
        self.eqtb.ensure_cs(id);
        self.eqtb.cs[id.0 as usize].val = Meaning::prim(p.cmd, p.chr);
        crate::timing::mark("format: engine state loaded");
        if let Some(h) = self.lua.clone() {
            for (name, bytes) in &sections {
                if *name == "lua" {
                    h.undump(self, bytes)
                        .map_err(|_| crate::format::FormatError::Corrupt("lua section"))?;
                }
            }
        }
        crate::timing::mark("format: Lua state loaded");
        self.format_name = self
            .format_ident
            .trim_start_matches(" (format=")
            .split(' ')
            .next()
            .unwrap_or("")
            .to_owned();
        // A format of LaTeX 2026-06 or later belongs to TeX Live 2026,
        // hence LuaTeX 1.24, whichever tree the run was given.
        if self
            .latex_release()
            .is_some_and(|d| d.as_slice() >= b"2026-06-01".as_slice())
            && self.luatex_version < 124
        {
            self.set_luatex_version(124);
        }
        for (name, bytes) in &sections {
            if *name == "origins" {
                self.undump_origins(bytes)?;
            }
        }
        Ok(())
    }

    /// Makes retex stand in for LuaTeX `version` (122 for 1.22, 124 for
    /// 1.24): the version reports (`\luatexversion`, `status`, the
    /// banners) and, from 1.24, its math (`Engine::math_124`).
    pub fn set_luatex_version(&mut self, version: u32) {
        self.luatex_version = version;
        self.math_124 = version >= 124;
    }

    /// The LuaTeX version as its banner gives it (`1.24.0`).
    pub fn luatex_version_text(&self) -> String {
        format!(
            "{}.{}.0",
            self.luatex_version / 100,
            self.luatex_version % 100
        )
    }

    /// `status.development_id` of that version (observed).
    pub fn luatex_development_id(&self) -> u32 {
        if self.luatex_version >= 124 {
            7724
        } else {
            7673
        }
    }

    /// `\pdftexrevision` in the pdfTeX identity: pdfTeX 1.40.29 came with
    /// TeX Live 2026 and LuaTeX 1.24, 1.40.28 with TeX Live 2025.
    pub fn pdftex_revision(&self) -> &'static str {
        if self.luatex_version >= 124 {
            "29"
        } else {
            "28"
        }
    }

    /// `\pdftexbanner` in the pdfTeX identity, also the PDF's
    /// `/PTEX.Fullbanner` in the compatibility mode (observed).
    pub fn pdftex_banner(&self) -> String {
        let texlive = if self.luatex_version >= 124 {
            "TeX Live 2026"
        } else {
            "TeX Live 2025/Debian"
        };
        format!(
            "This is pdfTeX, Version 3.141592653-2.6-1.40.{} ({texlive}) {}",
            self.pdftex_revision(),
            self.kpathsea_version()
        )
    }

    /// `kpse.version()` (kpathsea 6.4.2 came with TeX Live 2026).
    pub fn kpathsea_version(&self) -> &'static str {
        if self.luatex_version >= 124 {
            "kpathsea version 6.4.2"
        } else {
            "kpathsea version 6.4.1"
        }
    }

    /// `\luatexbanner` and `status.banner`, also the PDF's
    /// `/PTEX.FullBanner` in the compatibility mode: LuaHBTeX's, as
    /// lualatex runs it, or LuaTeX's for `-ini` runs and under the name
    /// `luatex` (observed with TeX Live 2025, Debian's build, the
    /// reference, and TeX Live 2026).
    pub fn luatex_banner(&self) -> String {
        let program = std::env::args()
            .next()
            .map(|a| {
                std::path::Path::new(&a)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        let name = if self.ini_version || program.starts_with("luatex") {
            "LuaTeX"
        } else {
            "LuaHBTeX"
        };
        let texlive = if self.luatex_version >= 124 {
            "TeX Live 2026"
        } else {
            "TeX Live 2025/Debian"
        };
        format!(
            "This is {name}, Version {} ({texlive})",
            self.luatex_version_text()
        )
    }

    /// The release of a LaTeX format (`\fmtversion` when `\fmtname` is
    /// `LaTeX2e`), as `YYYY-MM-DD` (or `YYYY/MM/DD`, normalized).
    ///
    /// LuaTeX 1.24 (TeX Live 2026) typesets math differently from 1.22
    /// (TeX Live 2025): the italic correction of a character nucleus is
    /// always added ([`Engine::math_124`]). A format records no engine
    /// version, but its LaTeX release tells which TeX Live, hence which
    /// LuaTeX, it belongs to: LaTeX 2026-06 came with TeX Live 2026.
    pub(crate) fn latex_release(&self) -> Option<Vec<u8>> {
        let body = |name: &[u8]| -> Option<Vec<u8>> {
            let cs = self.hash.lookup(name)?;
            let mac = self.eqtb.meaning(cs).mac.as_ref()?;
            let tokens = mac.tokens.strip_prefix(&[crate::token::Token::END_MATCH])?;
            tokens
                .iter()
                .map(|t| (!t.is_cs() && t.chr() < 0x80).then_some(t.chr() as u8))
                .collect()
        };
        if body(b"fmtname")? != b"LaTeX2e" {
            return None;
        }
        let v = body(b"fmtversion")?;
        let v: Vec<u8> = v
            .iter()
            .map(|&c| if c == b'/' { b'-' } else { c })
            .collect();
        (v.len() == 10).then_some(v)
    }

    /// Defines a macro from a string (for tests and bootstrapping).
    #[cfg(test)]
    pub(crate) fn define_macro_str(&mut self, name: &str, body: &str) {
        let cs = self.hash.lookup_or_insert(name.as_bytes());
        let mut toks = vec![Token::END_MATCH];
        toks.extend(crate::the::str_toks(body.as_bytes()));
        self.eqtb.ensure_cs(cs);
        self.eqtb.cs[cs.0 as usize].val = Meaning {
            cmd: Cmd::Call,
            chr: 0,
            mac: Some(std::rc::Rc::new(crate::token::Macro::new(
                false,
                std::rc::Rc::from(toks),
            ))),
        };
    }
}
