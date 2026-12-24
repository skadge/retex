//! Error reporting and recovery (*TeX: The Program* §71–§98, §311–§320).
//!
//! Errors print `! message.`, the input context and help text exactly as
//! TeX does. Fatal errors end the run by unwinding to the top-level driver
//! with a [`JumpOut`] payload (TeX's `jump_out`). `std::panic::resume_unwind`
//! is used, so no panic hook runs and nothing is printed. This is the only
//! non-local exit in the engine.

use crate::Callback;
use crate::Engine;
use crate::input::{Level, LineSource, TokKind};
use crate::print::Selector;

/// Interaction level (`interaction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Interaction {
    /// `\batchmode`.
    Batch = 0,
    /// `\nonstopmode`.
    NonStop = 1,
    /// `\scrollmode`.
    Scroll = 2,
    /// `\errorstopmode`.
    ErrorStop = 3,
}

impl Interaction {
    /// The level with numeric value `n` (0–3).
    pub fn from_i32(n: i32) -> Interaction {
        match n {
            0 => Interaction::Batch,
            1 => Interaction::NonStop,
            2 => Interaction::Scroll,
            _ => Interaction::ErrorStop,
        }
    }
}

/// How bad things are (`history`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum History {
    /// No problems.
    Spotless,
    /// `begin_diagnostic` was called with warnings.
    WarningIssued,
    /// An error was reported.
    ErrorMessageIssued,
    /// The run was aborted.
    FatalErrorStop,
}

/// Payload of the unwind that ends a run (TeX's `jump_out`).
#[derive(Debug, Clone, Copy)]
pub struct JumpOut;

/// Error-handling state.
#[derive(Debug)]
pub struct ErrorState {
    /// The interaction level.
    pub interaction: Interaction,
    /// The run's history.
    pub history: History,
    /// Number of errors since the last paragraph end (`error_count`).
    pub error_count: i32,
    /// Help lines for the next error, top line first.
    pub help: Vec<&'static str>,
    /// Owned help lines (used instead of `help` when non-empty).
    pub help_owned: Vec<String>,
    /// Whether `\errhelp` should be shown instead of the help lines.
    pub use_err_help: bool,
    /// Whether deletions are allowed in error recovery.
    pub deletions_allowed: bool,
    /// Whether `\setbox` is allowed here.
    pub set_box_allowed: bool,
    /// `no_new_control_sequence`: lookups must not create new names.
    pub no_new_control_sequence: bool,
    /// The selector saved by `begin_diagnostic`.
    pub old_setting: Option<Selector>,
    /// Whether `file:line:error` style messages are requested.
    pub file_line_error: bool,
    /// `-halt-on-error`: the first error ends the run.
    pub halt_on_error: bool,
    /// Whether a `\par` should not be inserted (`OK_to_interrupt`).
    pub interrupt: bool,
    /// The last error message, Lua error, error context and warning
    /// (category and text), as `status` gives them; the context and the
    /// warning are only kept for the callbacks that show them.
    pub last_error: Option<String>,
    /// Whether the error being reported is a Lua error.
    pub lua_error: bool,
    /// See `last_error`.
    pub last_lua_error: Option<String>,
    /// See `last_error`.
    pub last_context: Option<String>,
    /// See `last_error`.
    pub last_warning: Option<(String, String)>,
    /// Whether an error callback is running: its own errors are shown
    /// without callbacks.
    pub in_hook: bool,
}

impl Default for ErrorState {
    fn default() -> Self {
        ErrorState {
            interaction: Interaction::ErrorStop,
            history: History::FatalErrorStop,
            error_count: 0,
            help: Vec::new(),
            help_owned: Vec::new(),
            use_err_help: false,
            deletions_allowed: true,
            set_box_allowed: true,
            no_new_control_sequence: true,
            old_setting: None,
            file_line_error: false,
            halt_on_error: false,
            interrupt: false,
            last_error: None,
            lua_error: false,
            last_lua_error: None,
            last_context: None,
            last_warning: None,
            in_hook: false,
        }
    }
}

impl Engine {
    /// Starts an error message (`print_err`).
    pub fn print_err(&mut self, msg: &str) {
        if self.printer.composing
            || (!self.err.in_hook && self.has_callback(Callback::ShowErrorMessage))
        {
            // The message goes to the callback only (observed: with the
            // text of an error before it that was not completed).
            if self.printer.composing {
                self.printer.print_str("! ");
            } else {
                self.printer.composing = true;
                self.printer.capture = Some(Vec::new());
            }
            self.printer.print_str(msg);
            return;
        }
        self.printer.begin_line();
        if !(self.err.file_line_error && self.print_file_line()) {
            self.printer.print_str("! ");
        }
        self.printer.capture = Some(Vec::new());
        self.printer.print_str(msg);
    }

    /// Starts collecting a warning message (default output mode).
    pub fn diag_capture_start(&mut self) {
        if self.diagnostics.is_some() {
            self.printer.capture = Some(Vec::new());
        }
    }

    /// The innermost input file: name, line number, line text and the
    /// reading position in it. minted's cache files in retex's own
    /// directory for auxiliary files (`_minted/….highlight.minted`, which
    /// retex writes) are left out: what they say is about the document's
    /// line that reads them.
    pub fn source_location(&self) -> Option<(String, u32, String, usize)> {
        let elc = self
            .eqtb
            .int(crate::primitives_gen::assign_int::ENDLINECHAR);
        let generated = |name: &[u8]| {
            self.files.private_output_dir
                && name.ends_with(b".minted")
                && self.files.output_dir.as_ref().is_some_and(|d| {
                    std::path::Path::new(&*String::from_utf8_lossy(name)).starts_with(d)
                })
        };
        self.input.stack.iter().rev().find_map(|l| match l {
            crate::input::Level::Text(t) if t.is_input_file && !generated(&t.name) => {
                let mut chars: &[u32] = &t.buf;
                if let Some((&last, rest)) = chars.split_last()
                    && i64::from(last) == i64::from(elc)
                {
                    chars = rest;
                }
                let text: String = chars.iter().filter_map(|&c| char::from_u32(c)).collect();
                Some((
                    String::from_utf8_lossy(&t.name).into_owned(),
                    t.line.max(0) as u32,
                    text,
                    t.loc.min(chars.len()),
                ))
            }
            _ => None,
        })
    }

    /// Records the captured warning text as a diagnostic located at `line`
    /// of the current file (or its current line).
    pub fn diag_capture_warning(&mut self, line: Option<u32>) {
        let Some(text) = self.printer.capture.take() else {
            return;
        };
        let message = String::from_utf8_lossy(&text).trim().replace('\n', " ");
        let mut d = crate::diag::Diagnostic::new(crate::diag::Severity::Warning, message);
        if let Some((file, cur, _, _)) = self.source_location() {
            d.file = Some(file);
            d.line = Some(line.unwrap_or(cur));
        }
        if let Some(list) = self.diagnostics.as_mut() {
            list.push(d);
        }
    }

    /// Records `text`, written to the terminal or shown, as a note at the
    /// current place (default output mode).
    pub fn record_note(&mut self, text: &str) {
        if self.diagnostics.is_none() {
            return;
        }
        let message = text.trim().replace('\n', " ");
        // The format's own greeting (`LaTeX2e <…>`) comes from \everyjob.
        let every_job = self.input.stack.iter().any(|l| {
            matches!(l, crate::input::Level::Tokens(t) if t.kind == crate::input::TokKind::EveryJobText)
        });
        if message.is_empty() || every_job {
            return;
        }
        let mut d = crate::diag::Diagnostic::new(crate::diag::Severity::Note, message);
        if let Some((file, line, _, _)) = self.source_location() {
            d.file = Some(file);
            d.line = Some(line);
        }
        // The macro the file's text called, through which the message
        // came (`typeout`, or `begin` for a package's hook at
        // `\begin{document}`).
        let stack = &self.input.stack;
        if let Some(i) = stack
            .iter()
            .rposition(|l| matches!(l, crate::input::Level::Text(t) if t.is_input_file))
            && let Some(crate::input::Level::Tokens(t)) = stack.get(i + 1)
            && t.kind == crate::input::TokKind::Macro
        {
            let name = String::from_utf8_lossy(self.hash.name(t.name)).into_owned();
            d.facts.push(("called".to_owned(), name));
        }
        if let Some(list) = self.diagnostics.as_mut() {
            list.push(d);
        }
    }

    /// Records the error being reported (default output mode).
    pub(crate) fn record_error(&mut self) {
        let Some(text) = self.printer.capture.take() else {
            return;
        };
        if !std::mem::take(&mut self.err.lua_error) {
            self.err.last_error = Some(String::from_utf8_lossy(&text).into_owned());
        }
        if self.diagnostics.is_none() {
            return;
        }
        let mut message = String::from_utf8_lossy(&text).trim().replace('\n', " ");
        if message == "Undefined control sequence" && self.cur_cs != crate::hash::NO_CS {
            let name = self.print_to_string(|e| e.print_cs(e.cur_cs));
            message = format!(
                "Undefined control sequence {}",
                String::from_utf8_lossy(&name).trim_end()
            );
        }
        let mut d = crate::diag::Diagnostic::new(crate::diag::Severity::Error, message);
        d.facts = self.error_facts(&d.message);
        if let Some((file, line, source, column)) = self.source_location() {
            d.file = Some(file);
            d.line = Some(line);
            d.source = Some(source);
            d.column = Some(column);
        }
        d.help = if self.err.help_owned.is_empty() {
            self.err.help.iter().map(|s| (*s).to_owned()).collect()
        } else {
            self.err.help_owned.clone()
        };
        if let Some(list) = self.diagnostics.as_mut() {
            list.push(d);
        }
    }

    /// Facts about the error being reported, for the explanations of the
    /// default output mode (see [`crate::diag::Diagnostic::facts`]).
    fn error_facts(&mut self, message: &str) -> Vec<(String, String)> {
        let mut facts = Vec::new();
        if message.starts_with("Undefined control sequence") && self.cur_cs != crate::hash::NO_CS {
            let name = self.hash.name(self.cur_cs).to_vec();
            let similar = self.similar_defined_names(&name);
            if !similar.is_empty() {
                facts.push(("similar".to_owned(), similar.join(" ")));
            }
        }
        if let Some(option) = bad_option(message) {
            let similar = self.similar_options(option.as_bytes());
            if !similar.is_empty() {
                facts.push(("similar_options".to_owned(), similar.join(" ")));
            }
        }
        if message.starts_with("Missing $ inserted") {
            let tok = if self.cur_cmd == crate::cmd::Cmd::ParEnd {
                // `\par` under any name (`\tex_par:D`, an empty line).
                "\\par".to_owned()
            } else if self.cur_cs != crate::hash::NO_CS {
                let cs = self.cur_cs;
                String::from_utf8_lossy(&self.print_to_string(|e| e.print_cs(cs)))
                    .trim_end()
                    .to_owned()
            } else {
                char::from_u32(self.cur_chr)
                    .map(String::from)
                    .unwrap_or_default()
            };
            facts.push(("token".to_owned(), tok));
            if self.mode.abs_kind() == crate::maincontrol::ModeKind::Math {
                let line = self.cur_list().mode_line.unsigned_abs();
                facts.push(("math_line".to_owned(), line.to_string()));
            }
        }
        facts
    }

    /// Declared package or class options whose names are close to
    /// `option` (a typo), best first, at most three: options declared with
    /// `\DeclareOption` (`\ds@…`), keyval keys (`\KV@<family>@…`) and
    /// l3keys keys (`key code > <module>/…`).
    fn similar_options(&self, option: &[u8]) -> Vec<String> {
        let max = if option.len() < 5 { 1 } else { 2 };
        let mut found: Vec<(usize, Vec<u8>)> = self
            .hash
            .iter_named()
            .filter(|(_, id)| self.eqtb.meaning(*id).cmd != crate::cmd::Cmd::UndefinedCs)
            .filter_map(|(n, _)| {
                if let Some(o) = n.strip_prefix(b"ds@") {
                    Some(o)
                } else if let Some(r) = n.strip_prefix(b"KV@") {
                    let k = &r[r.iter().position(|&b| b == b'@')? + 1..];
                    (!k.ends_with(b"@default")).then_some(k)
                } else {
                    let r = n.strip_prefix(b"key code > ")?;
                    Some(&r[r.iter().rposition(|&b| b == b'/')? + 1..])
                }
            })
            .filter(|o| !o.is_empty() && o.iter().all(|b| !b.is_ascii_whitespace()))
            .filter_map(|o| {
                crate::diag::edit_distance_within(option, o, max).map(|d| (d, o.to_vec()))
            })
            .filter(|(d, _)| *d > 0)
            .collect();
        found.sort();
        found.dedup();
        found
            .into_iter()
            .take(3)
            .map(|(_, n)| String::from_utf8_lossy(&n).into_owned())
            .collect()
    }

    /// Defined control sequences whose names are close to `name` (a
    /// typo), best first, at most three; internal names (with `@`, `_` or
    /// `:`) only when `name` looks internal too.
    pub(crate) fn similar_defined_names(&self, name: &[u8]) -> Vec<String> {
        let internal = |n: &[u8]| n.iter().any(|&b| matches!(b, b'@' | b'_' | b':'));
        let max = if name.len() < 4 { 1 } else { 2 };
        let mut found: Vec<(usize, Vec<u8>)> = self
            .hash
            .iter_named()
            .filter(|(n, _)| {
                n.len() > 1
                    && n.iter()
                        .all(|b| !b.is_ascii_whitespace() && !b.is_ascii_control())
            })
            .filter(|(n, _)| !internal(n) || internal(name))
            .filter(|(_, id)| self.eqtb.meaning(*id).cmd != crate::cmd::Cmd::UndefinedCs)
            .filter_map(|(n, _)| {
                crate::diag::edit_distance_within(name, n, max).map(|d| (d, n.to_vec()))
            })
            .filter(|(d, _)| *d > 0)
            .collect();
        found.sort();
        found.dedup();
        found
            .into_iter()
            .take(3)
            .map(|(_, n)| format!("\\{}", String::from_utf8_lossy(&n)))
            .collect()
    }

    /// Starts an error message given as bytes.
    pub fn print_err_bytes(&mut self, msg: &[u8]) {
        self.print_err("");
        self.printer.print_bytes(msg);
    }

    /// Prints `file:line: ` for `-file-line-error`; returns `false` if no
    /// file is open.
    fn print_file_line(&mut self) -> bool {
        let found = self.input.stack.iter().rev().find_map(|l| match l {
            Level::Text(t) if t.is_input_file => Some((t.name.clone(), t.line)),
            _ => None,
        });
        match found {
            Some((name, line)) => {
                self.printer.print_bytes(&name);
                self.printer.print_char(':' as u32);
                self.printer.print_int(line.into());
                self.printer.print_str(": ");
                true
            }
            None => false,
        }
    }

    /// Sets the help lines for the next error (top line first).
    pub fn help(&mut self, lines: &[&'static str]) {
        self.err.help.clear();
        self.err.help.extend_from_slice(lines);
        self.err.help_owned.clear();
    }

    /// Sets owned help lines.
    pub fn help_owned(&mut self, lines: Vec<String>) {
        self.err.help.clear();
        self.err.help_owned = lines;
    }

    /// Runs error callback `name`.
    pub(crate) fn error_hook(&mut self, callback: Callback) {
        let outer = std::mem::replace(&mut self.err.in_hook, true);
        self.simple_callback(callback);
        self.err.in_hook = outer;
    }

    /// Completes an error message: prints the context and help, and
    /// interacts with the user if appropriate (`error`, §82).
    pub fn error(&mut self) {
        self.record_error();
        self.err.lua_error = false;
        if self.err.history < History::ErrorMessageIssued {
            self.err.history = History::ErrorMessageIssued;
        }
        if std::mem::take(&mut self.printer.composing) {
            // Observed: here, the message has its `! ` and no line ends.
            if let Some(m) = &mut self.err.last_error {
                *m = format!("! {}", m.replace('\n', ""));
            }
            self.error_hook(Callback::ShowErrorMessage);
        }
        if !self.err.in_hook && self.has_callback(Callback::ShowErrorHook) {
            // Observed: the callback has the place of the full stop and
            // the context.
            self.printer.composing = true;
            self.printer.capture = Some(Vec::new());
            self.show_context();
            self.printer.composing = false;
            let context = self.printer.capture.take().unwrap_or_default();
            self.err.last_context = Some(String::from_utf8_lossy(&context).into_owned());
            self.error_hook(Callback::ShowErrorHook);
        } else {
            self.printer.print_char('.' as u32);
            self.show_context();
        }
        if self.err.halt_on_error {
            self.halt_on_error_stop();
        }
        if self.err.interaction == Interaction::ErrorStop {
            // No interactive terminal support: behave like scroll mode, but
            // a real terminal session would ask the user here.
            self.terminal_error_stop();
        }
        self.err.error_count += 1;
        if self.err.error_count == 100 {
            self.printer
                .print_nl("(That makes 100 errors; please try again.)");
            self.err.history = History::FatalErrorStop;
            self.jump_out();
        }
        // Put the help message on the transcript file.
        let sel = self.printer.selector;
        if self.err.interaction > Interaction::Batch {
            self.printer.selector = match sel {
                Selector::TermAndLog => Selector::LogOnly,
                Selector::TermOnly => Selector::NoPrint,
                s => s,
            };
        }
        if self.err.use_err_help {
            self.printer.print_ln();
            self.give_err_help();
        } else {
            let lines: Vec<String> = if self.err.help_owned.is_empty() {
                self.err.help.iter().map(|s| s.to_string()).collect()
            } else {
                self.err.help_owned.clone()
            };
            let empty = lines.is_empty();
            for l in lines {
                self.printer.print_nl(&l);
            }
            // LuaTeX does not add an empty line when there is no help and
            // the context line was wrapped at max_print_line.
            if empty {
                self.printer.begin_line();
            } else {
                self.printer.print_ln();
            }
        }
        if self.err.use_err_help {
            self.printer.print_ln();
        }
        self.err.help.clear();
        self.err.help_owned.clear();
        if self.err.interaction > Interaction::Batch {
            self.printer.selector = sel;
        }
        self.printer.print_ln();
        // An error is in the log file at once, also if the run then hangs.
        self.printer.flush_log();
    }

    /// Reads a line from the terminal, echoing it to the log
    /// (`term_input`, §71). End of input is fatal, as in TeX.
    pub fn term_input(&mut self) -> Vec<u32> {
        self.prompted = true;
        if self.printer.term_quiet {
            let prompt = std::mem::take(&mut self.printer.quiet_line);
            self.show_before_prompt(&String::from_utf8_lossy(&prompt));
        }
        self.printer.update_terminal();
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => self.fatal_error("End of file on the terminal!"),
            Ok(_) => {}
        }
        let chars = crate::input::decode_line(line.trim_end_matches(['\n', '\r']).as_bytes());
        self.printer.term_offset = 0;
        let old = self.printer.selector;
        self.printer.selector = match old {
            Selector::TermAndLog => Selector::LogOnly,
            Selector::TermOnly => Selector::NoPrint,
            s => s,
        };
        for &c in &chars {
            self.printer.print_char(c);
        }
        self.printer.print_ln();
        self.printer.selector = old;
        chars
    }

    /// Prints a prompt and reads a line (`prompt_input`).
    pub fn prompt_input(&mut self, prompt: &str) -> Vec<u32> {
        self.printer.print_str(prompt);
        self.term_input()
    }

    /// Default output mode: calls the prompt hook with the diagnostics not
    /// shown yet and the prompt.
    fn show_before_prompt(&mut self, prompt: &str) -> bool {
        let Some(mut hook) = self.prompt_hook.take() else {
            return true;
        };
        let list = self.diagnostics.as_deref().unwrap_or(&[]);
        let from = self.diagnostics_shown.min(list.len());
        let shown = hook(&list[from..], prompt);
        self.diagnostics_shown = list.len();
        self.prompt_hook = Some(hook);
        shown
    }

    /// Asks the user what to do about an error (§84–§93). In the default
    /// output mode, the error is shown as a diagnostic and TeX's dialog
    /// then runs on the terminal as usual.
    fn terminal_error_stop(&mut self) {
        let quiet = self.printer.term_quiet;
        if quiet && self.err.interaction == Interaction::ErrorStop {
            if !self.show_before_prompt("") {
                return;
            }
            self.printer.term_quiet = false;
            self.printer.quiet_line.clear();
        }
        self.terminal_error_dialog();
        self.printer.term_quiet = quiet;
    }

    fn terminal_error_dialog(&mut self) {
        loop {
            if self.err.interaction != Interaction::ErrorStop {
                return;
            }
            self.clear_for_error_prompt();
            let line = self.prompt_input("? ");
            let Some(&c0) = line.first() else {
                return;
            };
            let c = char::from_u32(c0).unwrap_or(' ').to_ascii_uppercase();
            match c {
                '0'..='9' if self.err.deletions_allowed => {
                    let mut n = c as u32 - '0' as u32;
                    if let Some(&d) = line.get(1)
                        && (0x30..=0x39).contains(&d)
                    {
                        n = n * 10 + (d - 0x30);
                    }
                    let (s1, s2, s3, s4) = (
                        self.cur_tok,
                        self.cur_cmd,
                        self.cur_chr,
                        self.input.align_state,
                    );
                    self.input.align_state = 1_000_000;
                    for _ in 0..n {
                        self.get_token();
                    }
                    self.cur_tok = s1;
                    self.cur_cmd = s2;
                    self.cur_chr = s3;
                    self.input.align_state = s4;
                    self.help(&[
                        "I have just deleted some text, as you asked.",
                        "You can now delete more, or insert, or whatever.",
                    ]);
                    self.show_context();
                    continue;
                }
                'E' => {
                    let file = self.input.stack.iter().rev().find_map(|l| match l {
                        Level::Text(t) if t.is_input_file => Some((t.name.clone(), t.line)),
                        _ => None,
                    });
                    if let Some((name, line)) = file {
                        self.printer.print_nl("You want to edit file ");
                        self.printer.print_bytes(&name);
                        self.printer.print_str(" at line ");
                        self.printer.print_int(line.into());
                        self.edit_request = Some((name, line));
                        self.err.interaction = Interaction::Scroll;
                        self.jump_out();
                    }
                }
                'H' => {
                    if self.err.use_err_help {
                        self.give_err_help();
                        self.err.use_err_help = false;
                    } else {
                        let lines: Vec<String> = if !self.err.help_owned.is_empty() {
                            self.err.help_owned.clone()
                        } else if !self.err.help.is_empty() {
                            self.err.help.iter().map(|s| s.to_string()).collect()
                        } else {
                            vec![
                                "Sorry, I don't know how to help in this situation.".into(),
                                "Maybe you should try asking a human?".into(),
                            ]
                        };
                        for l in lines {
                            self.printer.print_str(&l);
                            self.printer.print_ln();
                        }
                    }
                    self.help(&[
                        "Sorry, I already gave what help I could...",
                        "Maybe you should try asking a human?",
                        "An error might have occurred before I noticed any problems.",
                        "``If all else fails, read the instructions.''",
                    ]);
                    continue;
                }
                'I' => {
                    // Insert material from the terminal.
                    let text: Vec<u32> = if line.len() > 1 {
                        let mut v = vec![' ' as u32];
                        v.extend_from_slice(&line[1..]);
                        v
                    } else {
                        self.prompt_input("insert>")
                    };
                    self.begin_file_reading(crate::input::LineSource::Terminal, Vec::new(), false);
                    if let Some(Level::Text(t)) = self.input.stack.last_mut() {
                        t.buf = text;
                        t.loc = 0;
                        t.state = crate::input::LexState::MidLine;
                    }
                    return;
                }
                'Q' | 'R' | 'S' => {
                    self.err.error_count = 0;
                    self.printer.print_str("OK, entering ");
                    match c {
                        'Q' => {
                            self.err.interaction = Interaction::Batch;
                            self.print_esc_str("batchmode");
                            self.printer.selector = match self.printer.selector {
                                Selector::TermAndLog => Selector::LogOnly,
                                _ => Selector::NoPrint,
                            };
                        }
                        'R' => {
                            self.err.interaction = Interaction::NonStop;
                            self.print_esc_str("nonstopmode");
                        }
                        _ => {
                            self.err.interaction = Interaction::Scroll;
                            self.print_esc_str("scrollmode");
                        }
                    }
                    self.printer.print_str("...");
                    self.printer.print_ln();
                    self.printer.update_terminal();
                    return;
                }
                'X' => {
                    self.err.interaction = Interaction::Scroll;
                    self.jump_out();
                }
                _ => {}
            }
            // Print the menu of available options.
            self.printer
                .print_str("Type <return> to proceed, S to scroll future error messages,");
            self.printer
                .print_nl("R to run without stopping, Q to run quietly,");
            self.printer.print_nl("I to insert something, ");
            if self
                .input
                .stack
                .iter()
                .any(|l| matches!(l, Level::Text(t) if t.is_input_file))
            {
                self.printer.print_str("E to edit your file,");
            }
            if self.err.deletions_allowed {
                self.printer
                    .print_nl("1 or ... or 9 to ignore the next 1 to 9 tokens of input,");
            }
            self.printer.print_nl("H for help, X to quit.");
        }
    }

    /// Pops finished terminal levels before prompting
    /// (`clear_for_error_prompt`, §330).
    fn clear_for_error_prompt(&mut self) {
        while self.input.stack.len() > 1 {
            match self.input.stack.last() {
                Some(Level::Text(t))
                    if matches!(t.source, LineSource::Terminal) && t.loc >= t.buf.len() =>
                {
                    self.end_file_reading();
                }
                _ => break,
            }
        }
        self.printer.print_ln();
    }

    /// Prints `\errhelp` (`give_err_help`).
    pub fn give_err_help(&mut self) {
        let list = self
            .eqtb
            .toks_param(crate::primitives_gen::assign_toks::ERRHELP)
            .clone();
        self.token_show_list(&list, 0, list.len(), 10_000_000);
    }

    /// Reports a fatal error and ends the run (`fatal_error`).
    pub fn fatal_error(&mut self, s: &str) -> ! {
        self.normalize_selector();
        self.print_err("Emergency stop");
        self.help_owned(vec![s.to_owned()]);
        self.succumb();
    }

    /// A LuaTeX fatal error of category `category` (as LuaTeX prints them:
    /// `! error:  (category): message`, then `!  ==> Fatal error
    /// occurred, …`); ends the run without the transcript line.
    pub fn luatex_fatal(&mut self, category: &str, msg: &str) -> ! {
        // For the default output mode, which reports diagnostics, not the
        // transcript: the run ends here, with nothing else to show why.
        let mut d = crate::diag::Diagnostic::new(
            crate::diag::Severity::Error,
            format!("fatal error in Lua ({category}): {msg}"),
        );
        if let Some((file, line, source, column)) = self.source_location() {
            d.file = Some(file);
            d.line = Some(line);
            d.source = Some(source);
            d.column = Some(column);
        }
        if let Some(list) = self.diagnostics.as_mut() {
            list.push(d);
        }
        self.normalize_selector();
        self.printer.print_nl("! error:  (");
        self.printer.print_str(category);
        self.printer.print_str("): ");
        self.printer.print_str(msg);
        let pdf = self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) > 0;
        self.printer.print_nl(if pdf {
            "!  ==> Fatal error occurred, bad output PDF file produced!"
        } else {
            "!  ==> Fatal error occurred, bad output DVI file produced!"
        });
        self.printer.print_ln();
        self.err.history = History::FatalErrorStop;
        for n in 0..128u32 {
            if self.printer.write_open(n) {
                self.printer.close_write(n);
            }
        }
        if self.total_pages == 0 {
            self.printer.print_str("No pages of output.");
            self.printer.print_ln();
        } else if !pdf {
            // Observed: the pages shipped so far are written.
            self.finish_output();
        }
        if self.printer.log_opened() {
            self.printer.close_log();
        }
        self.printer.selector = Selector::TermOnly;
        self.printer.flush();
        std::panic::resume_unwind(Box::new(JumpOut));
    }

    /// Ends the run after the first error with `-halt-on-error`: as
    /// LuaTeX does, without the help text, with its fatal-error line, and
    /// with the transcript line.
    fn halt_on_error_stop(&mut self) -> ! {
        let pdf = self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) > 0;
        self.printer.print_nl(if pdf {
            "!  ==> Fatal error occurred, bad output PDF file produced!"
        } else {
            "!  ==> Fatal error occurred, bad output DVI file produced!"
        });
        self.printer.print_ln();
        self.err.history = History::FatalErrorStop;
        for n in 0..128u32 {
            if self.printer.write_open(n) {
                self.printer.close_write(n);
            }
        }
        if self.total_pages == 0 {
            self.printer.print_str("No pages of output.");
            self.printer.print_ln();
        }
        // Observed: the log (only) ends with an empty line.
        if self.printer.log_opened() {
            let sel = self.printer.selector;
            self.printer.selector = Selector::LogOnly;
            self.printer.print_ln();
            self.printer.selector = sel;
        }
        self.finish_log();
        std::panic::resume_unwind(Box::new(JumpOut));
    }

    /// Reports that a capacity was exceeded and ends the run (`overflow`).
    pub fn overflow(&mut self, s: &str, n: i64) -> ! {
        self.normalize_selector();
        self.print_err("TeX capacity exceeded, sorry [");
        self.printer.print_str(s);
        self.printer.print_char('=' as u32);
        self.printer.print_int(n);
        self.printer.print_char(']' as u32);
        self.help(&[
            "If you really absolutely need more capacity,",
            "you can ask a wizard to enlarge me.",
        ]);
        self.succumb();
    }

    /// Reports an internal inconsistency (`confusion`).
    pub fn confusion(&mut self, s: &str) -> ! {
        self.normalize_selector();
        if self.err.history < History::ErrorMessageIssued {
            self.print_err("This can't happen (");
            self.printer.print_str(s);
            self.printer.print_char(')' as u32);
            self.help(&["I'm broken. Please show this to someone who can fix"]);
        } else {
            self.print_err("I can't go on meeting you like this");
            self.help(&[
                "One of your faux pas seems to have wounded me deeply...",
                "in fact, I'm barely conscious. Please fix it and try again.",
            ]);
        }
        self.succumb();
    }

    pub(crate) fn succumb(&mut self) -> ! {
        if self.err.interaction == Interaction::ErrorStop {
            self.err.interaction = Interaction::Scroll;
        }
        if self.printer.log_opened() {
            self.error();
        }
        self.err.history = History::FatalErrorStop;
        self.jump_out();
    }

    /// Ends the run (`jump_out`): closes files and unwinds to the driver.
    pub fn jump_out(&mut self) -> ! {
        if self.prompt_hook.is_some() {
            // Out of an error dialog (`X`): the default mode stays quiet.
            self.printer.term_quiet = true;
        }
        self.close_files_and_terminate();
        std::panic::resume_unwind(Box::new(JumpOut));
    }

    /// Makes sure output goes somewhere sensible (`normalize_selector`).
    pub fn normalize_selector(&mut self) {
        self.printer.selector = if self.printer.log_opened() {
            Selector::TermAndLog
        } else {
            Selector::TermOnly
        };
        // With a job name given before any file (`-jobname`), the log is
        // not open until the first file is: a fatal error before it (the
        // first file not found) still writes the log, as LuaTeX does
        // (observed with `luatex -ini -jobname=foo nonexist.ini`).
        if self.job_name.is_none() || self.files.log_name.is_none() {
            self.open_log_file();
        }
        if self.err.interaction == Interaction::Batch {
            self.printer.selector = match self.printer.selector {
                Selector::TermAndLog => Selector::LogOnly,
                _ => Selector::NoPrint,
            };
        }
    }

    /// Stops the run when it was cancelled ([`crate::INTERRUPT`],
    /// [`Engine::cancel`]): a fatal error, as TeX's interrupt that ends
    /// the job. Called where TeX checks for interrupts (at the end of
    /// token lists), so it must be cheap.
    #[inline]
    pub fn check_interrupt(&mut self) {
        use std::sync::atomic::Ordering::Relaxed;
        if (crate::INTERRUPT.load(Relaxed) || self.cancel.as_ref().is_some_and(|c| c.load(Relaxed)))
            && !self.cancelled
        {
            self.cancelled = true;
            self.fatal_error("(the build was cancelled)");
        }
    }

    /// `back_error`: backs up the current token and reports an error.
    pub fn back_error(&mut self) {
        self.err.interrupt = false;
        self.back_input();
        self.err.interrupt = true;
        self.error();
    }

    /// `ins_error`: like `back_error` but the token is marked inserted.
    pub fn ins_error(&mut self) {
        self.err.interrupt = false;
        self.back_input_inserted();
        self.err.interrupt = true;
        self.error();
    }

    /// Shows a warning with the `show_warning_message` callback; whether
    /// there is one. Observed: it replaces the whole message.
    pub(crate) fn warning_callback(&mut self, category: &str, msg: &str) -> bool {
        if self.err.in_hook || !self.has_callback(Callback::ShowWarningMessage) {
            return false;
        }
        self.err.last_warning = Some((category.to_owned(), msg.to_owned()));
        self.error_hook(Callback::ShowWarningMessage);
        true
    }

    /// A LuaTeX warning (`warning  (category): message` on a line of its
    /// own); it counts as a warning for the final "see the transcript"
    /// note.
    pub fn luatex_warning(&mut self, category: &str, msg: &str) {
        if !self.warning_callback(category, msg) {
            self.printer.luatex_warning(category, msg);
        }
        if self.err.history == History::Spotless {
            self.err.history = History::WarningIssued;
        }
    }

    /// Starts diagnostic output (`begin_diagnostic`): goes to the log only
    /// unless `\tracingonline > 0`.
    pub fn begin_diagnostic(&mut self) {
        self.err.old_setting = Some(self.printer.selector);
        let online = self
            .eqtb
            .int(crate::primitives_gen::assign_int::TRACINGONLINE);
        if online <= 0 && self.printer.selector == Selector::TermAndLog {
            self.printer.selector = Selector::LogOnly;
            if self.err.history == History::Spotless {
                self.err.history = History::WarningIssued;
            }
        }
    }

    /// Ends diagnostic output (`end_diagnostic`).
    pub fn end_diagnostic(&mut self, blank_line: bool) {
        self.printer.print_nl("");
        if blank_line {
            self.printer.print_ln();
        }
        if let Some(s) = self.err.old_setting.take() {
            self.printer.selector = s;
        }
    }

    /// Shows where the scanner is (`show_context`, §311).
    pub fn show_context(&mut self) {
        let error_context_lines = self
            .eqtb
            .int(crate::primitives_gen::assign_int::ERRORCONTEXTLINES);
        let input_ptr = self.input.stack.len().saturating_sub(1);
        let mut base_ptr = input_ptr;
        let mut nn: i32 = -1;
        loop {
            let (is_text, bottom) = match &self.input.stack.get(base_ptr) {
                Some(Level::Text(t)) => (
                    true,
                    t.is_input_file || matches!(t.source, LineSource::File { .. }) || base_ptr == 0,
                ),
                Some(Level::Tokens(_)) => (false, false),
                None => (true, true),
            };
            let bottom_line = is_text && bottom;
            if base_ptr == input_ptr || bottom_line || nn < error_context_lines {
                // Display the current context, omitting backed-up token
                // lists that have already been read.
                let show = match self.input.stack.get(base_ptr) {
                    Some(Level::Tokens(t)) => {
                        base_ptr == input_ptr
                            || !matches!(t.kind, TokKind::BackedUp | TokKind::BackedUpChar)
                            || t.loc < t.list.len()
                    }
                    _ => true,
                };
                if show {
                    self.printer.term_just_wrapped = false;
                    self.display_context(base_ptr);
                    nn += 1;
                    // LuaTeX's terminal shows an empty line after a context
                    // line that filled the terminal line exactly, when more
                    // context follows (the log does not).
                    if self.printer.term_just_wrapped
                        && !(bottom_line || base_ptr == 0)
                        && matches!(
                            self.printer.selector,
                            crate::print::Selector::TermAndLog | crate::print::Selector::TermOnly
                        )
                    {
                        self.printer.term_raw(b"\n");
                    }
                }
            } else if nn == error_context_lines {
                self.printer.print_nl("...");
                nn += 1;
            }
            if bottom_line || base_ptr == 0 {
                break;
            }
            base_ptr -= 1;
        }
    }

    fn display_context(&mut self, base_ptr: usize) {
        let old_setting = self.printer.selector;
        self.printer.tally = 0;
        let level = self.input.stack[base_ptr].clone();
        let l: usize;
        match &level {
            Level::Text(t) => {
                match &t.source {
                    LineSource::Terminal => {
                        if base_ptr == 0 {
                            self.context_prefix("<*>");
                        } else {
                            self.context_prefix("<insert> ");
                        }
                    }
                    LineSource::Read(n) => {
                        self.context_prefix("<read ");
                        if *n == 16 {
                            self.printer.print_char('*' as u32);
                        } else {
                            self.printer.print_int(i64::from(*n));
                        }
                        self.printer.print_char('>' as u32);
                    }
                    _ => {
                        self.context_prefix("l.");
                        self.printer.print_int(t.line.into());
                    }
                }
                self.printer.print_char(' ' as u32);
                // Pseudoprint the line.
                l = self.begin_pseudoprint();
                let end_line_char = self
                    .eqtb
                    .int(crate::primitives_gen::assign_int::ENDLINECHAR);
                let mut j = t.buf.len();
                if j > 0 && t.buf[j - 1] as i32 == end_line_char {
                    j -= 1;
                }
                for i in 0..j {
                    if i == t.loc {
                        self.set_trick_count();
                    }
                    let c = t.buf[i];
                    if crate::utf8x::is_raw(c) {
                        // Observed: an invalid byte that looks like the
                        // start of a sequence is shown with the bytes that
                        // would complete it; other ones are not shown.
                        let n = match c & 0xFF {
                            0xC2..=0xDF => 2,
                            0xE0..=0xEF => 3,
                            0xF0..=0xF4 => 4,
                            _ => 0,
                        };
                        let mut bytes = Vec::new();
                        for &e in t.buf.get(i..j).unwrap_or_default() {
                            if bytes.len() >= n {
                                break;
                            }
                            crate::utf8x::push_entry(&mut bytes, e);
                        }
                        bytes.truncate(n);
                        self.printer.pseudo_unit(&bytes);
                    } else {
                        self.printer.print_char(c);
                    }
                }
            }
            Level::Tokens(t) => {
                match t.kind {
                    TokKind::Parameter => self.context_prefix("<argument> "),
                    TokKind::UTemplate | TokKind::VTemplate => self.context_prefix("<template> "),
                    TokKind::BackedUp | TokKind::BackedUpChar => {
                        if t.loc >= t.list.len() {
                            self.context_prefix("<recently read> ")
                        } else {
                            self.context_prefix("<to be read again> ")
                        }
                    }
                    TokKind::Inserted => self.context_prefix("<inserted text> "),
                    TokKind::Macro => {
                        self.printer.print_ln();
                        self.print_cs(t.name);
                    }
                    TokKind::OutputText => self.context_prefix("<output> "),
                    TokKind::EveryParText => self.context_prefix("<everypar> "),
                    TokKind::EveryMathText => self.context_prefix("<everymath> "),
                    TokKind::EveryDisplayText => self.context_prefix("<everydisplay> "),
                    TokKind::EveryHboxText => self.context_prefix("<everyhbox> "),
                    TokKind::EveryVboxText => self.context_prefix("<everyvbox> "),
                    TokKind::EveryJobText => self.context_prefix("<everyjob> "),
                    TokKind::EveryCrText => self.context_prefix("<everycr> "),
                    TokKind::MarkText => self.context_prefix("<mark> "),
                    TokKind::EveryEofText => self.context_prefix("<everyeof> "),
                    TokKind::WriteText => self.context_prefix("<write> "),
                    TokKind::LocalText => self.context_prefix("<local> "),
                }
                l = self.begin_pseudoprint();
                // For macros the list starts with the parameter text; TeX
                // shows the whole definition (parameters and body).
                self.show_token_list_ctx(&t.list, t.loc, 100_000);
            }
        }
        self.printer.selector = old_setting;
        self.print_two_lines(l);
    }

    /// Prints `s`, the literal start of a context line, on a new line.
    /// Observed: in a log written alone (batch mode), LuaTeX does not
    /// count it in the width that the second line is indented by, while
    /// what follows it (a line number, a space) counts.
    fn context_prefix(&mut self, s: &str) {
        self.printer.print_nl(s);
        if self.printer.selector == Selector::LogOnly {
            self.printer.tally = self.printer.tally.saturating_sub(s.chars().count());
        }
    }

    fn begin_pseudoprint(&mut self) -> usize {
        let l = self.printer.tally;
        self.printer.tally = 0;
        self.printer.selector = Selector::Pseudo;
        self.printer.trick_count = 1_000_000;
        self.printer.trick_buf.clear();
        self.printer
            .trick_buf
            .resize(self.printer.error_line, vec![b' ']);
        l
    }

    /// TeX's `set_trick_count`.
    pub fn set_trick_count(&mut self) {
        let p = &mut self.printer;
        p.first_count = p.tally;
        p.trick_count = p.tally + 1 + p.error_line - p.half_error_line;
        if p.trick_count < p.error_line {
            p.trick_count = p.error_line;
        }
    }

    fn print_two_lines(&mut self, l: usize) {
        if self.printer.trick_count == 1_000_000 {
            self.set_trick_count();
        }
        let p = &self.printer;
        let (tally, first_count, trick_count, half, error_line) = (
            p.tally,
            p.first_count,
            p.trick_count,
            p.half_error_line,
            p.error_line,
        );
        let m = if tally < trick_count {
            tally - first_count
        } else {
            trick_count - first_count
        };
        let (start, n) = if l + first_count <= half {
            (0, l + first_count)
        } else {
            self.printer.print_plain("...");
            (l + first_count - half + 3, half)
        };
        let buf = self.printer.trick_buf.clone();
        let mut bytes = Vec::new();
        for q in start..first_count {
            bytes.extend_from_slice(&buf[q % error_line]);
        }
        if start > 0 && !self.printer.eight_bit {
            // Observed: after "...", the rest of a character cut at the
            // start is left out.
            let cut = bytes.iter().take_while(|&&b| b & 0xC0 == 0x80).count();
            bytes.drain(..cut);
        }
        self.print_raw_bytes(&bytes);
        self.printer.print_ln();
        for _ in 0..n {
            self.printer.print_char(' ' as u32);
        }
        let p_end = if m + n <= error_line {
            first_count + m
        } else {
            first_count + (error_line - n - 3)
        };
        bytes.clear();
        for q in first_count..p_end {
            bytes.extend_from_slice(&buf[q % error_line]);
        }
        self.print_raw_bytes(&bytes);
        if m + n > error_line {
            self.printer.print_plain("...");
        }
    }

    /// Prints already-converted bytes from the pseudo buffer, decoding
    /// complete UTF-8 sequences so that line lengths stay correct.
    fn print_raw_bytes(&mut self, bytes: &[u8]) {
        if self.printer.eight_bit {
            // Printable bytes and `^^` notation, one byte per column.
            for &b in bytes {
                self.printer.print_char(b.into());
            }
            return;
        }
        let mut i = 0;
        while i < bytes.len() {
            let (c, n) = crate::utf8x::decode(bytes, i);
            if n == 1 && c >= 0x80 {
                self.printer.print_raw_byte(c as u8);
            } else {
                self.printer.print_char(c);
            }
            i += n;
        }
    }
}

/// The option of an error about an unknown package or class option:
/// LaTeX's "Unknown option `x' for package `p'" (also with straight quotes,
/// from l3keys) and keyval's "x undefined".
fn bad_option(message: &str) -> Option<String> {
    let m = message.split_once("Error: ").map_or(message, |(_, m)| m);
    if let Some(r) = m.strip_prefix("Unknown option ") {
        let r = r.strip_prefix(['`', '\''])?;
        return Some(r.split(['\'', '`']).next()?.to_owned());
    }
    if message.starts_with("Package keyval Error: ") {
        // The message goes on with LaTeX's pointers to help.
        return m.split_once(" undefined").map(|(o, _)| o.to_owned());
    }
    None
}
