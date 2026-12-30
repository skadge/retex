//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! The retex TeX engine: a clean-room implementation of LuaTeX's
//! typesetting machine.
//!
//! The [`Engine`] holds all state of a TeX run. Its methods are spread
//! over modules following the parts of *TeX: The Program*:
//!
//! * [`mod@print`] and [`mod@error`] — terminal and log output, error recovery;
//! * [`hash`], [`eqtb`], [`save`] — control sequences, equivalents, grouping;
//! * [`input`] — the input stack and the tokenizer (`get_next`);
//! * [`expand`], [`cond`], [`scan`] — expansion, conditionals, scanning;
//! * [`prefixed`] — assignments;
//! * [`maincontrol`] — the chief executive.

#![forbid(unsafe_code)]
#![allow(clippy::too_many_lines)]

/// Set (by a signal handler, or the host) to stop the run at the next
/// interrupt check, as a fatal error: a cancelled build. The process's
/// own flag; [`Engine::cancel`] is a build's.
pub static INTERRUPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

std::thread_local! {
    /// The cancel flag of the build on this thread ([`Engine::cancel`]),
    /// for the checks that cannot reach the engine (Lua's instruction
    /// hook).
    static CANCEL: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> =
        const { std::cell::RefCell::new(None) };
}

/// Sets the cancel flag of the build on this thread.
pub(crate) fn set_thread_cancel(flag: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>) {
    CANCEL.with(|c| *c.borrow_mut() = flag);
}

/// Whether the build on this thread is to stop: [`INTERRUPT`] or its
/// cancel flag.
pub fn cancel_requested() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    INTERRUPT.load(Relaxed) || CANCEL.with(|c| c.borrow().as_ref().is_some_and(|f| f.load(Relaxed)))
}

pub mod align;
pub mod backend;
mod boxnote;
pub mod build;
pub mod callback;
pub mod clock;
pub mod cmd;
mod cmd_gen;
pub mod codes;
pub mod cond;
pub mod describe;
pub mod symbols;
pub use retex_diag as diag;
pub mod dirs;
pub mod display;
pub mod dvi;
pub mod eqtb;
pub(crate) mod ere;
pub mod error;
pub mod expand;
pub mod expansion;
mod figfile;
pub mod figures;
pub mod files;
pub mod fingerprint;
pub mod fonts;
pub mod format;
pub mod glue;
pub mod hash;
pub(crate) mod hmode;
pub mod hyph;
pub mod image;
pub mod init;
pub mod input;
pub mod linebreak;
pub mod loops;
pub mod maincontrol;
pub mod math;
pub(crate) mod mathdisplay;
pub mod mathparams;
pub mod meaning;
pub mod misc;
pub(crate) mod mlist;
pub mod native;
pub mod nodeproc;
pub mod nodes;
pub mod pack;
pub mod page;
pub(crate) mod pagenote;
pub mod pdfext;
pub(crate) mod pdfship;
pub mod prefixed;
pub mod primitives;
pub mod primitives_gen;
pub mod print;
pub mod profile;
pub mod protrusion;
pub mod save;
pub mod scan;
pub mod shipout;
pub mod showbox;
pub mod snapshot;
pub mod synctex;
pub mod the;
pub mod timing;
pub mod token;
pub mod typeset;
pub mod utf8x;

pub use callback::Callback;
use cmd::Cmd;
use cond::CondState;
use eqtb::Eqtb;
use error::ErrorState;
use files::FileState;
use hash::{CsId, CsTable};
use input::InputState;
use print::Printer;
use save::SaveStack;
use token::Token;

/// What pdfTeX's `\write18` did with a command line, as its log says:
/// `runsystem(…)...executed.` and so on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunSystem {
    /// Run (full shell escape): `executed`.
    Executed,
    /// Run as an allowed program (restricted mode): `executed safely
    /// (allowed)`.
    Allowed,
    /// Not an allowed program, or badly quoted (restricted mode): `disabled
    /// (restricted)`.
    Restricted,
    /// Shell escape off: `disabled`.
    Disabled,
}

/// Callbacks from the engine into an embedded Lua interpreter.
///
/// The engine does not depend on Lua. `\directlua` and related primitives
/// call this trait, which `retex-lua` implements. The host is shared
/// (`Rc`), so nested calls (Lua → TeX → Lua) reach it too.
pub trait LuaHost {
    /// Runs a chunk of Lua code for `\directlua` (or `\latelua`, etc.).
    /// `name` is the chunk name, as Lua's `load` takes it. Text printed with `tex.print` must be
    /// pushed back into the engine's input by the host.
    fn run(&self, engine: &mut Engine, name: &[u8], code: &[u8]) -> Result<(), String>;

    /// Calls the registered Lua function `n` (`\luafunction n`) with its
    /// number, like [`run`](Self::run) runs a chunk; `None` if there is
    /// no such function.
    fn call_function(&self, _engine: &mut Engine, _n: i32) -> Option<Result<(), String>> {
        None
    }

    /// Sets entries of expl3's intarrays (l3intarray under LuaTeX keeps
    /// them in Lua tables), as `\__intarray_gset:w` does: for each
    /// `(array, first, values)`, entry `first + k` of the array numbered
    /// `array` (`\__intarray:w <array>`) gets `values[k]`. `gset` is the
    /// `\luafunction` number of `\__intarray_gset:w`, through which the
    /// arrays are found. `false`, with nothing changed, when the arrays
    /// are not reachable natively.
    fn intarray_set(&self, _gset: i32, _writes: &[(i64, i64, &[i64])]) -> bool {
        false
    }

    /// pdfTeX's `\write18` (the pdfTeX identity): runs command line `cmd`
    /// as the shell escape mode allows, the way LuaTeX's `os.execute`
    /// runs it (retex's own tools in process, the restricted mode's
    /// quoting).
    fn runsystem(&self, _engine: &mut Engine, _cmd: &str) -> RunSystem {
        RunSystem::Disabled
    }

    /// Data to store in the format file (e.g. `lua.bytecode`).
    fn dump(&self, _engine: &mut Engine) -> Vec<u8> {
        Vec::new()
    }

    /// Restores data stored by [`dump`](Self::dump).
    fn undump(&self, _engine: &mut Engine, _data: &[u8]) -> Result<(), String> {
        Ok(())
    }

    /// Calls `callback` without arguments, ignoring its results
    /// (`pre_dump`, `stop_run`, …). Does nothing if none is registered.
    fn call_simple(&self, _engine: &mut Engine, _callback: Callback) -> Result<(), String> {
        Ok(())
    }

    /// Calls `callback` with one string argument, ignoring its
    /// results (`buildpage_filter`, `contribute_filter`).
    fn call_with_string(
        &self,
        _engine: &mut Engine,
        _callback: Callback,
        _arg: &str,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Calls `callback` with `args`; `None` if it is not set.
    fn call_values(
        &self,
        _engine: &mut Engine,
        _callback: Callback,
        _args: &[CallbackArg],
    ) -> Option<CallbackResult> {
        None
    }

    /// Calls `callback` with `args` for a boolean: nothing and `nil` are
    /// false, `None` is a value of another type or an error (reported).
    fn call_boolean(
        &self,
        _engine: &mut Engine,
        _callback: Callback,
        _args: &[CallbackArg],
    ) -> Option<bool> {
        None
    }

    /// Calls the `open_read_file` callback for file `name`: `None` if it
    /// is not set, `Some(None)` if it did not open the file, else the
    /// number of the reader it gave.
    fn open_reader(&self, _engine: &mut Engine, _name: &[u8]) -> Option<Option<u32>> {
        None
    }

    /// The next line of reader `n`, `None` at its end.
    fn read_line(&self, _engine: &mut Engine, _n: u32) -> Option<Vec<u8>> {
        None
    }

    /// Closes reader `n`.
    fn close_reader(&self, _engine: &mut Engine, _n: u32) {}

    /// Whether a Lua function is registered for `callback`.
    fn has_callback(&self, _callback: Callback) -> bool {
        false
    }

    /// Whether `callback` runs Lua code of a package's own, not only
    /// retex's native luaotfload (whose results depend on the fonts
    /// only): for the figure cache.
    fn foreign_callback(&self, callback: Callback) -> bool {
        self.has_callback(callback)
    }

    /// Calls the `process_input_buffer` callback on a line read from a
    /// file (without its trailing spaces): the line to read instead, or
    /// `None` to read it as it is.
    fn process_input_buffer(&self, _engine: &mut Engine, _line: &[u8]) -> Option<Vec<u8>> {
        None
    }

    /// Calls the `define_font` callback. Returns the id of the font it
    /// defined, or `None` if the font could not be loaded.
    fn define_font(&self, _engine: &mut Engine, _name: &[u8], _size: i32) -> Option<u32> {
        None
    }

    /// Calls a node-list filter callback (`pre_linebreak_filter`,
    /// `hpack_filter`, `post_linebreak_filter`, …) on the list starting at
    /// `head`. Returns the new head; [`ListFilter::Flush`] means the list
    /// must be discarded.
    fn list_filter(
        &self,
        _engine: &mut Engine,
        _callback: Callback,
        head: nodes::NodeRef,
        _group: &str,
    ) -> ListFilter {
        ListFilter::Keep(head)
    }

    /// Calls the `hpack_quality` or `vpack_quality` callback `cb` for box
    /// `b` with `incident` (overfull, underfull, loose, tight) and its
    /// detail; returns the node the callback gave (null if none).
    #[allow(clippy::too_many_arguments)]
    fn pack_quality(
        &self,
        _engine: &mut Engine,
        _cb: Callback,
        _incident: &str,
        _detail: i32,
        _b: nodes::NodeRef,
        _first: i32,
        _last: i32,
    ) -> nodes::NodeRef {
        nodes::NodeRef::NULL
    }

    /// Runs the `hyphenate`, `ligaturing` or `kerning` callback `cb` on
    /// the list after `head` (a temporary node), with its last node:
    /// `true` if a function or `false` is registered, which replaces the
    /// built-in pass.
    fn node_pass(&self, _engine: &mut Engine, _cb: Callback, _head: nodes::NodeRef) -> bool {
        false
    }

    /// Calls the `linebreak_filter` callback on paragraph `head`
    /// (`display`: a display follows): `Some(list)` if it returned a node
    /// list, which replaces line breaking; `None` otherwise.
    fn linebreak_filter(
        &self,
        _engine: &mut Engine,
        _head: nodes::NodeRef,
        _display: bool,
    ) -> Option<nodes::NodeRef> {
        None
    }

    /// Calls the `append_to_vlist_filter` callback for box `b`, about to be
    /// appended to a vertical list at `location` (`box`, `post_linebreak`,
    /// `equation`, `equation_number`, `alignment`) after `prev_depth`:
    /// `None` if none is set; else the list to append instead (null for
    /// none) and the new `\prevdepth`, if it gave one.
    fn append_to_vlist_filter(
        &self,
        _engine: &mut Engine,
        _b: nodes::NodeRef,
        _location: &str,
        _prev_depth: i32,
    ) -> Option<(nodes::NodeRef, Option<i32>)> {
        None
    }

    /// Calls the `mlist_to_hlist` callback on math list `head` in style
    /// `style` (0–7); `None` if the callback failed or none is set.
    fn mlist_to_hlist(
        &self,
        _engine: &mut Engine,
        _head: nodes::NodeRef,
        _style: i32,
        _penalties: bool,
    ) -> Option<nodes::NodeRef> {
        None
    }

    /// Runs shell command `cmd` under the shell escape rules (as Lua's
    /// `io.popen` does) and returns its output; `None` if it may not run.
    fn pipe_read(&self, _engine: &mut Engine, _cmd: &[u8]) -> Option<Vec<u8>> {
        None
    }

    /// Calls the `input_level_string` callback with input-stack depth `n`;
    /// `None` if it returned no string.
    fn input_level_string(&self, _engine: &mut Engine, _n: i64) -> Option<Vec<u8>> {
        None
    }

    /// Calls the `glyph_info` callback for glyph node `p`: `Some(text)` is
    /// what to print, `None` means the callback returned no string.
    fn glyph_info(&self, _engine: &mut Engine, _p: nodes::NodeRef) -> Option<Vec<u8>> {
        None
    }

    /// Runs the Lua value kept under reference number `reference` (see
    /// [`nodes::LuaRefs`]) at shipout: a function is called with `args`,
    /// a string is run as Lua code. For the `lua` commands of virtual
    /// characters and `\latelua` functions.
    fn call_reference(
        &self,
        _engine: &mut Engine,
        _reference: i32,
        _args: ReferenceArgs,
    ) -> Result<(), String> {
        Ok(())
    }
}

/// An argument of a callback called with [`LuaHost::call_values`].
#[derive(Clone, Debug)]
pub enum CallbackArg {
    /// A number.
    Int(i64),
    /// A boolean.
    Bool(bool),
    /// A string.
    Str(Vec<u8>),
    /// A node.
    Node(nodes::NodeRef),
    /// An attribute list, `nil` if there is none.
    Attributes(Option<nodes::AttrList>),
}

/// The first result of a callback called with [`LuaHost::call_values`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallbackResult {
    /// Nothing or `nil`; also what a failing callback gives, after its
    /// error is reported.
    Nil,
    /// A number, rounded.
    Int(i64),
    /// A string.
    Str(Vec<u8>),
    /// A node (null if the callback freed it).
    Node(nodes::NodeRef),
    /// Another value: the name of its Lua type.
    Other(&'static str),
}

impl CallbackResult {
    /// The name of the value's Lua type.
    pub fn type_name(&self) -> &'static str {
        match self {
            CallbackResult::Nil => "nil",
            CallbackResult::Int(_) => "number",
            CallbackResult::Str(_) => "string",
            CallbackResult::Node(_) => "userdata",
            CallbackResult::Other(ty) => ty,
        }
    }
}

/// The arguments of a Lua function called at shipout (see
/// [`LuaHost::call_reference`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceArgs {
    /// A virtual character's `lua` command: the font id and the
    /// character.
    Glyph(u32, u32),
    /// A `\latelua` function: the whatsit (as a node userdata).
    Node(nodes::NodeRef),
}

/// Result of a node-list filter callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListFilter {
    /// Continue with this list (possibly the original head).
    Keep(nodes::NodeRef),
    /// The callback returned `false`: discard the list.
    Flush,
}

impl Engine {
    /// A line read from a file, through the `process_input_buffer`
    /// callback when one is set (observed in LuaTeX: for the lines of
    /// files and `\read` streams, not for `\scantokens` or Lua's
    /// `tex.print`; the callback gets the line without its trailing
    /// spaces, and `\endlinechar` is appended to what it returns).
    pub(crate) fn input_line(&mut self, bytes: &[u8]) -> Vec<u32> {
        if let Some(h) = self.lua.clone()
            && h.has_callback(Callback::ProcessInputBuffer)
        {
            let mut end = bytes.len();
            while end > 0 && bytes[end - 1] == b' ' {
                end -= 1;
            }
            if let Some(line) = h.process_input_buffer(self, &bytes[..end]) {
                return utf8x::chars_marking_invalid(&line);
            }
        }
        crate::input::decode_line(bytes)
    }

    /// Whether the Lua `callback` is set.
    pub fn has_callback(&self, callback: Callback) -> bool {
        self.lua.as_ref().is_some_and(|h| h.has_callback(callback))
    }

    /// Calls the notification callback `callback` (`buildpage_filter`,
    /// `contribute_filter`) with `info`, if one is set.
    pub(crate) fn notify_callback(&mut self, callback: Callback, info: &str) {
        if let Some(h) = self.lua.clone()
            && h.has_callback(callback)
            && let Err(e) = h.call_with_string(self, callback, info)
        {
            self.lua_error(&e);
        }
    }

    /// Calls `callback` with `args`, `None` if it is not set (see
    /// [`LuaHost::call_values`]).
    pub(crate) fn value_callback(
        &mut self,
        callback: Callback,
        args: &[CallbackArg],
    ) -> Option<CallbackResult> {
        let h = self.lua.clone()?;
        if !h.has_callback(callback) {
            return None;
        }
        self.figure_callback(callback);
        h.call_values(self, callback, args)
    }

    /// Calls `callback` without arguments if one is registered;
    /// whether it was.
    pub(crate) fn simple_callback(&mut self, callback: Callback) -> bool {
        let Some(h) = self.lua.clone().filter(|h| h.has_callback(callback)) else {
            return false;
        };
        if let Err(e) = h.call_simple(self, callback) {
            self.lua_error(&e);
        }
        true
    }

    /// The file name that `callback` gives for `args`: `None` if it
    /// is not registered, `Some(None)` if it gives no name (observed: the
    /// file then counts as not found).
    pub(crate) fn file_callback(
        &mut self,
        callback: Callback,
        args: &[CallbackArg],
    ) -> Option<Option<String>> {
        match self.value_callback(callback, args)? {
            CallbackResult::Str(s) if !s.is_empty() => {
                Some(Some(String::from_utf8_lossy(&s).into_owned()))
            }
            _ => Some(None),
        }
    }

    /// Prints that a file of `category` (1: TeX input, 2: font map or
    /// encoding, 3: image, 4: font) is read: `note` without its closing
    /// character. The `start_file` callback replaces it.
    pub(crate) fn file_started(&mut self, category: i64, note: &[u8]) {
        let path = note.get(1..).unwrap_or_default().to_vec();
        let args = [CallbackArg::Int(category), CallbackArg::Str(path)];
        if self.value_callback(Callback::StartFile, &args).is_none() {
            self.printer.print_lua_bytes(note);
        }
    }

    /// Prints `close`, the end of a file of `category`, which the
    /// `stop_file` callback replaces.
    pub(crate) fn file_stopped(&mut self, category: i64, close: &[u8]) {
        let args = [CallbackArg::Int(category)];
        if self.value_callback(Callback::StopFile, &args).is_none() {
            self.printer.print_lua_bytes(close);
        }
    }

    /// Whether a callback replaces a part of the notes about files.
    pub(crate) fn has_file_callbacks(&self) -> bool {
        self.has_callback(Callback::StartFile) || self.has_callback(Callback::StopFile)
    }

    /// The job name as `\\jobname` and `tex.jobname` give it: through the
    /// `process_jobname` callback.
    pub fn shown_job_name(&mut self) -> Vec<u8> {
        let name = self.job_name.clone().unwrap_or_default();
        match self.value_callback(Callback::ProcessJobname, &[CallbackArg::Str(name.clone())]) {
            Some(CallbackResult::Str(s)) => s,
            _ => name,
        }
    }

    /// Tells on the terminal that a callback should return a value of
    /// type `wanted` (`string`, `number`), as LuaTeX does.
    pub fn callback_type_note(&mut self, wanted: &str, got: &str) {
        self.printer
            .term_raw(format!("callback should return a {wanted}, not: {got}\n").as_bytes());
    }

    /// Calls `buildpage_filter` with `info` (where the page builder was
    /// called from, observed), then builds the page.
    pub(crate) fn build_page_from(&mut self, info: &str) {
        self.notify_callback(Callback::BuildpageFilter, info);
        self.build_page();
    }

    /// Runs a node-list filter callback if one is registered (the hook
    /// typesetting code calls at LuaTeX's callback points).
    pub(crate) fn run_list_filter(
        &mut self,
        callback: Callback,
        head: nodes::NodeRef,
        group: &str,
    ) -> ListFilter {
        match self.lua.clone() {
            Some(h) if h.has_callback(callback) => {
                self.figure_callback(callback);
                h.list_filter(self, callback, head, group)
            }
            _ => ListFilter::Keep(head),
        }
    }
}

impl Engine {
    /// Converts a finished formula's math list into an hlist, through the
    /// `mlist_to_hlist` callback when one is set (LuaTeX calls it for the
    /// outermost list of each formula and equation number; observed: not
    /// for an empty one).
    pub(crate) fn formula_to_hlist(
        &mut self,
        head: nodes::NodeRef,
        style: i32,
        penalties: bool,
    ) -> nodes::NodeRef {
        if head.is_null() {
            return nodes::NodeRef::NULL;
        }
        if let Some(h) = self.lua.clone()
            && h.has_callback(Callback::MlistToHlist)
        {
            self.figure_callback(Callback::MlistToHlist);
            if let Some(r) = h.mlist_to_hlist(self, head, style, penalties) {
                if !r.is_null() {
                    self.nodes.set_prev(r, nodes::NodeRef::NULL);
                }
                return r;
            }
            return nodes::NodeRef::NULL;
        }
        self.mlist_to_hlist(head, style, penalties)
    }

    /// Prints the input level before a line of macro tracing through the
    /// `input_level_string` callback (LaTeX's `\tracingstacklevels`);
    /// returns false if no callback is set. A newline in the string ends
    /// the line.
    pub(crate) fn print_input_level(&mut self) -> bool {
        let Some(h) = self.lua.clone() else {
            return false;
        };
        if !h.has_callback(Callback::InputLevelString) {
            return false;
        }
        let n = self.input.stack.len().saturating_sub(1) as i64;
        if let Some(s) = h.input_level_string(self, n) {
            for (i, part) in s.split(|&b| b == b'\n').enumerate() {
                if i > 0 {
                    self.printer.print_ln();
                }
                self.printer.print_bytes(part);
            }
        }
        true
    }

    /// Runs the `glyph_info` callback for glyph `p` when one is set:
    /// `None` without a callback, `Some(None)` when it returned no string.
    pub(crate) fn run_glyph_info(&mut self, p: nodes::NodeRef) -> Option<Option<Vec<u8>>> {
        match self.lua.clone() {
            Some(h) if h.has_callback(Callback::GlyphInfo) => Some(h.glyph_info(self, p)),
            _ => None,
        }
    }
}

/// A one-shot callback into the host, run with the engine borrowed.
pub(crate) type EngineHook = Box<dyn FnOnce(&mut Engine)>;

/// Shows diagnostics before the terminal is read (see
/// [`Engine::prompt_hook`]).
pub(crate) type PromptHook = Box<dyn FnMut(&[diag::Diagnostic], &str) -> bool>;

/// The arguments of `hpack_filter` and `vpack_filter` after the list and
/// the group (LuaTeX manual, "hpack_filter"): the size and pack type of
/// the box specification, `\boxmaxdepth` (vpack), the box's direction and
/// its attribute list.
#[derive(Clone, Debug)]
pub struct PackArgs {
    /// The size of `to` or `spread`.
    pub size: i32,
    /// Whether the size is `to` (`exactly`), else `spread` (`additional`).
    pub exactly: bool,
    /// `\boxmaxdepth`, for `vpack_filter`.
    pub maxdepth: Option<i32>,
    /// The box's direction (0 TLT, 1 TRT, 2 LTL, 3 RTT; -1: not given, for
    /// an alignment).
    pub dir: i8,
    /// The attributes when the box began.
    pub attr: Option<nodes::AttrList>,
}

/// The global state of a TeX run.
pub struct Engine {
    /// A number of its own among the engines of the process: state kept
    /// outside the engine (the native implementations' control sequences)
    /// belongs to one engine, and is renewed for another (the next pass).
    pub instance: u64,
    /// Control-sequence names.
    pub hash: CsTable,
    /// The table of equivalents.
    pub eqtb: Eqtb,
    /// The save stack and grouping state.
    pub save: SaveStack,
    /// The input stack.
    pub input: InputState,
    /// Terminal, log and `\write` output.
    pub printer: Printer,
    /// Error-handling state.
    pub err: ErrorState,
    /// Conditionals.
    pub cond: CondState,
    /// Files: `\openin`/`\read`, `\openout`, input file stack.
    pub files: FileState,
    /// The file finder.
    pub kpse: Option<retex_kpath::Shared>,
    /// The Lua interpreter, when available.
    pub lua: Option<std::rc::Rc<dyn LuaHost>>,

    /// The current command code (`cur_cmd`).
    pub cur_cmd: Cmd,
    /// The current modifier (`cur_chr`).
    pub cur_chr: u32,
    /// The current control sequence (`cur_cs`); [`hash::NO_CS`] for
    /// characters.
    pub cur_cs: CsId,
    /// The current token (`cur_tok`).
    pub cur_tok: Token,

    /// The value most recently scanned (`cur_val`).
    pub cur_val: i32,
    /// The glue most recently scanned, when `cur_val_level` is glue.
    pub cur_glue: glue::Glue,
    /// The token list most recently scanned, when `cur_val_level` is tokens.
    pub(crate) cur_toks: Option<token::TokenList>,
    /// The level of `cur_val`.
    pub(crate) cur_val_level: scan::ValLevel,

    /// Well-known control sequences.
    pub cs: init::KnownCs,
    /// Whether the run is in IniTeX mode.
    pub ini_version: bool,
    /// Shell escape mode (see [`init::Options::shell_escape`]).
    pub shell_escape: u8,
    /// With `shell_escape` 2: only the commands retex answers in process
    /// run, and no program (`--shell-in-process`, the embedding
    /// interface's default).
    pub shell_in_process: bool,
    /// Whether minted 2's commands are answered in process (retex's
    /// default mode): its test of the shell escape then passes (see
    /// `PACKAGE_ADDITIONS`).
    pub minted2_in_process: bool,
    /// Whether instances of variable TrueType fonts embed the OpenType
    /// specification's outlines (retex's default mode) or luaotfload's
    /// (the compatibility mode); their metrics are luaotfload's.
    pub spec_font_outlines: bool,
    /// The format identification printed in the banner.
    pub(crate) format_ident: String,
    /// A line written to the log after the banner, in retex's default
    /// output mode: the TeX Live used. `None` keeps LuaTeX's log.
    pub log_header: Option<String>,
    /// The job name, once known.
    pub job_name: Option<Vec<u8>>,
    /// Token saved by `\afterassignment` (`after_token`).
    pub(crate) after_token: Token,
    /// Number of nested expansions (LuaTeX's `expand_depth_count`).
    pub expand_depth: u32,
    /// The current mode (copy of the innermost nest level's mode).
    pub mode: maincontrol::Mode,
    /// The mode last shown by `show_cur_cmd_chr`.
    pub(crate) shown_mode: maincontrol::Mode,
    /// The format name (`\formatname`).
    pub format_name: String,
    /// The version of LuaTeX retex stands in for, as `\luatexversion`
    /// gives it: 122 (LuaTeX 1.22, TeX Live 2025) or 124 (LuaTeX 1.24,
    /// TeX Live 2026). Set with [`Engine::set_luatex_version`].
    pub luatex_version: u32,
    /// Math as LuaTeX 1.24 (TeX Live 2026) typesets it, when retex stands
    /// in for that version ([`Engine::luatex_version`]); else LuaTeX
    /// 1.22's.
    pub(crate) math_124: bool,
    /// Building an operator's character nucleus, which gets no italic
    /// correction in OpenType math (LuaTeX 1.24 as 1.22).
    pub(crate) math_op_nucleus: bool,
    /// Node memory.
    pub nodes: nodes::Nodes,
    /// The semantic nest; the last entry is the current list.
    pub nest: Vec<maincontrol::ListState>,
    /// Loaded fonts.
    pub fonts: fonts::FontTable,
    /// The `long_state` of the macro being called.
    pub(crate) long_state: Cmd,
    /// The control sequence being defined (for diagnostics).
    pub(crate) def_ref_cs: CsId,
    /// The partial token list printed by `runaway`.
    pub(crate) runaway_list: Vec<Token>,
    /// The control sequence last made by `\csname` (`\lastnamedcs`).
    pub(crate) last_cs_name: CsId,
    /// Frozen copies made by `\primitive`.
    pub(crate) frozen_prims: std::collections::HashMap<Vec<u8>, CsId>,
    /// Mark texts.
    pub marks: typeset::Marks,
    /// Whether the long `\errmessage` help has been shown.
    pub long_help_seen: bool,
    /// `\deadcycles`.
    pub dead_cycles: i32,
    /// `\insertpenalties`.
    pub insert_penalties: i32,
    /// `\badness`.
    pub last_badness: i32,
    /// Token lists show a macro parameter character once, not doubled
    /// (`\luaescapestring`).
    pub(crate) single_mac_param: bool,
    /// The direction the next box made by `hpack` or `vpackage` gets
    /// (from `dir`/`bdir` of a box specification), or -1. It is set before
    /// packing because over- and underfull box reports show it.
    pub pack_dir: i8,
    /// The next `hpack` packages an expanded line of a paragraph: only
    /// there do the expansion amounts of kerns count in a box's width.
    pub(crate) pack_expanded: bool,
    /// What `hpack_filter` and `vpack_filter` get besides the list and
    /// the group, for a box being finished (see [`PackArgs`]).
    pub pack_args: Option<PackArgs>,
    /// `\randomseed`: the seed `\setrandomseed` last gave (its absolute
    /// value), or the one chosen at startup.
    pub random_seed: i32,
    /// The state of the random number generator (METAFONT's, see
    /// [`retex_arith::random`]) behind `\uniformdeviate`, `\normaldeviate`
    /// and the `tex` library's randomizers.
    pub randoms: retex_arith::random::Randoms,
    /// `\lastxpos`.
    pub(crate) last_x_pos: i32,
    /// `\lastypos`.
    pub(crate) last_y_pos: i32,
    /// The magnification frozen by `prepare_mag`.
    pub(crate) mag_set: i32,
    /// The font dimension located by `find_font_dimen`.
    pub(crate) font_dimen_loc: Option<(u32, u32)>,
    /// `\showboxdepth` in effect while displaying boxes.
    pub(crate) depth_threshold: i32,
    /// `\showboxbreadth` in effect while displaying boxes.
    pub(crate) breadth_max: i32,
    /// The paragraph-ending control sequence (`\partokenname`).
    pub(crate) par_token_cs: CsId,
    /// Whether `\dump` ended the run.
    pub(crate) dump_requested: bool,
    /// Whether a macro expanded now would have its body executed by main
    /// control (see [`native`]).
    pub(crate) exec_context: bool,
    /// Whether the next [`expand`](Engine::expand) is a single expansion
    /// step whose result is not expanded further (`\expandafter`, `\span`
    /// in a preamble, Lua's `token.expand`): expandable native
    /// implementations do not run there (see [`native`]). `expand` clears
    /// it on entry.
    pub one_step: bool,
    /// The count of macro expansions that stops expansion loops
    /// ([`loops`]).
    pub(crate) watchdog: loops::Watchdog,
    /// The macro expansions without progress after which the run stops
    /// ([`loops`]); 0 for no limit.
    pub max_expansions: u64,
    /// IniTeX: the files looked for and not found (`\input`, `\openin`,
    /// `\filesize`, Lua's `kpse.find_file`), in order, for the checks of
    /// a format build ([`loops`]).
    pub missing_files: Vec<String>,
    /// Where macros are defined (`retex profile`, `retex explain`).
    pub(crate) origins: Option<Box<profile::Origins>>,
    /// The sampling profiler (`retex profile`).
    pub profiler: Option<Box<profile::Profiler>>,
    /// The figure cache's recording (`docs/design/figure-cache.md`).
    pub figures: figures::Figures,
    /// Integer parameters set from the command line when the job starts
    /// ([`init::Options::int_params`]).
    pub(crate) start_ints: Vec<(u32, i32)>,
    /// `-output-comment`.
    pub output_comment: Option<String>,
    /// The job's start time (`\time`, the banner, the PDF creation date).
    pub start_time: clock::StartTime,
    /// pdfTeX mode: the time of the PDF dates when it differs from
    /// `start_time` (`SOURCE_DATE_EPOCH` without `FORCE_SOURCE_DATE`).
    pub(crate) pdf_time: Option<clock::StartTime>,
    /// The page builder.
    pub page: typeset::PageState,
    /// Lua functions registered for `\luafunction` (by number).
    pub(crate) lua_functions: std::collections::HashMap<i32, u32>,
    /// Called at the end of the run to finish output files.
    pub(crate) finish_hook: Option<EngineHook>,
    /// Non-immediate `\write`s waiting for shipout.
    pub(crate) deferred_writes: Vec<(i32, token::TokenList)>,
    /// Text directions opened in the current box: (group level,
    /// direction, the text direction before), innermost last (see
    /// [`dirs`]).
    pub(crate) text_dirs: Vec<(u16, i8, i8)>,
    /// Box resources to write after the page or form being written, one
    /// list per open page or form.
    pub(crate) pending_forms: Vec<Vec<u32>>,
    /// The packets of virtual characters whose `lua` command is running,
    /// innermost last: what the `vf` library draws into.
    pub(crate) vf_frames: Vec<shipout::VfFrame>,
    /// Objects referred to (`\pdfextension refobj`) in the box resources
    /// being written, one list per open form.
    pub(crate) form_objects: Vec<Vec<pdfext::PdfObject>>,
    /// The `text_dirs` of the enclosing boxes.
    pub(crate) outer_text_dirs: Vec<Vec<(u16, i8, i8)>>,
    /// The math and text directions outside the open formulas, with the
    /// save level of each formula's group.
    pub(crate) outer_math_dirs: Vec<(u16, i32, i32)>,
    /// Contents of files written by `\write`, for the pass driver.
    pub written_sink: files::WrittenSink,
    /// State of the typesetting routines.
    pub ts: typeset::TsState,
    /// Tokens printed from Lua waiting to be pushed as a token list.
    pub(crate) pending_lua_tokens: Option<Vec<Token>>,
    /// Default output mode: errors and warnings recorded for the driver
    /// (`None` in compatibility mode).
    pub diagnostics: Option<Vec<diag::Diagnostic>>,
    /// Default output mode, interactive: shows the diagnostics recorded
    /// since the last prompt, and the prompt, before the terminal is read.
    /// Returns `false` if it showed nothing (the error only repeats one
    /// already reported): TeX then goes on without asking.
    pub prompt_hook: Option<PromptHook>,
    /// Default output mode: called when a page is shipped or a file opened,
    /// to show progress and the errors recorded so far.
    pub progress_hook: Option<fn(&mut Engine)>,
    /// The number of diagnostics the prompt hook has shown.
    pub(crate) diagnostics_shown: usize,
    /// Whether the terminal was read (an error or a `\read` prompt).
    pub prompted: bool,
    /// Image resources (`\saveimageresource`), in the order saved (their
    /// indices are their object numbers).
    pub images: Vec<image::ImageResource>,
    /// `\lastsavedimageresourceindex`.
    pub(crate) last_image_index: i32,
    /// `\lastsavedimageresourcepages`.
    pub(crate) last_image_pages: i32,
    /// Whether SVG text has been given its font finder.
    pub(crate) svg_fonts_set: bool,
    /// Box resources (`\saveboxresource`), in the order saved (their
    /// indices are their object numbers).
    pub(crate) box_resources: Vec<image::BoxResource>,
    /// `\lastsavedboxresourceindex`.
    pub(crate) last_box_index: i32,
    /// Scratch buffer for macro arguments (reused by `macro_call`).
    pub(crate) arg_scratch: Vec<Token>,
    /// Scratch buffer for the argument list of a macro call.
    pub(crate) param_scratch: Vec<token::TokenList>,
    /// The file of each `\write` stream opened (see [`snapshot`]).
    pub(crate) write_paths: Vec<Option<std::path::PathBuf>>,
    /// The macro at whose expansion [`snapshot_hook`](Self::snapshot_hook)
    /// runs (LaTeX's `\document`).
    pub snapshot_cs: Option<CsId>,
    /// Whether the run is embedded in a program (the `retex` library, the
    /// Python package): Lua's `os.exit` then stops the build rather than
    /// end that program.
    pub embedded: bool,
    /// The pdfTeX identity (`--compat=pdftex`): pdfTeX's primitives and
    /// names, `\pdftexversion`, no Lua (docs/design/pdftex-compat.md).
    pub pdftex: bool,
    /// State of pdfTeX's own primitives (`\pdfmatch`'s table).
    pub pdftex_state: the::PdftexState,
    /// pdfTeX mode: the characters of the main loop go on after a
    /// `\tracingcommands` report (one run, see `main_loop_char`).
    pub(crate) char_run_goes_on: bool,
    /// Called once, when `snapshot_cs` is expanded (see [`snapshot`]).
    pub snapshot_hook: Option<snapshot::Hook>,
    /// Called before each font is loaded and at each page: where the host
    /// looks after the process's memory.
    pub memory_hook: Option<fn()>,
    /// Set by the host to stop the run at the next interrupt check
    /// (`Engine::check_interrupt`).
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Whether the run was stopped by [`Engine::cancel`] or
    /// [`INTERRUPT`].
    pub cancelled: bool,
    /// Called once, at the top of the outermost main loop (between two
    /// commands, nothing of the engine's own on the call stack): where the
    /// browser takes its preamble snapshot, a memory image that
    /// [`Engine::resume_run`] continues from.
    pub loop_hook: Option<fn(&mut Engine)>,
    /// Called after each page is shipped out, to take a page checkpoint,
    /// and once when the document has begun (see [`snapshot`]).
    pub page_hook: Option<fn(&mut Engine)>,
    /// Called when the run is over, before the output file is finished
    /// (see [`snapshot`]).
    pub final_hook: Option<fn(&mut Engine)>,
    /// The input level of the file `\begin{document}` was read from: the
    /// page hook runs before its next line is read.
    pub(crate) begun_level: Option<usize>,
    /// Hashes of the code-table pages and macros that existed when
    /// fingerprints were prepared (see [`fingerprint`]).
    pub(crate) fp_cache: Option<Box<fingerprint::FpCache>>,
    /// The file and line the user asked to edit at an error (`E`); the
    /// program runs the editor at the end.
    pub edit_request: Option<(Vec<u8>, i32)>,
    /// The output file written at the end: name, pages and bytes.
    pub output_written: Option<(String, u32, u64)>,
    /// The line number reported while reading Lua output.
    pub(crate) input_line_for_lua: i32,
    /// Internal tokens made by `\pdfvariable`, by variable name.
    pub(crate) backend_cs: std::collections::HashMap<&'static str, CsId>,
    /// Nesting depth of local control loops (`tex.runtoks`).
    pub local_level: u32,
    /// The semantic nest depth at which the innermost local control loop
    /// started (`usize::MAX` for `token.scan_list`'s).
    pub(crate) local_nest: usize,
    /// The box `token.scan_list` scanned, once finished.
    pub(crate) lua_scanned_box: Option<nodes::NodeRef>,
    /// Whether `token.scan_list` runs local control for its box.
    pub(crate) lua_scan_waiting: bool,
    /// The output backend (PDF writer), if any.
    pub backend: Option<Box<dyn shipout::Backend>>,
    /// The DVI writer (`\outputmode=0`).
    pub dvi: dvi::DviWriter,
    /// Hyphenation languages, by `\language` number.
    pub languages: Vec<Option<hyph::LangSlot>>,
    /// Document-level PDF data from `\pdfextension`.
    pub pdf: pdfext::PdfState,
    /// Current values of the colour stacks during shipout.
    pub(crate) colorstack_values: std::collections::HashMap<i32, Vec<Vec<u8>>>,
    /// Number of pages shipped out.
    pub total_pages: u32,
    /// Muglue values of `\Umath…` spacing parameters.
    pub(crate) math_glues: Vec<glue::Glue>,
    /// Whether the parameters set by the first formula are initialized
    /// (see [`mathparams`]).
    pub(crate) math_params_initialized: bool,
    /// SyncTeX output.
    pub synctex: synctex::Synctex,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("cur_cmd", &self.cur_cmd)
            .field("cur_chr", &self.cur_chr)
            .finish_non_exhaustive()
    }
}
