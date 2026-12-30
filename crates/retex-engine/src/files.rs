//! Files: `\input`, the log file, `\openin`/`\read`, `\scantokens`
//! pseudo-files and the record of files read and written that the pass
//! driver uses (*TeX: The Program* §511–§538, §480–§486; e-TeX).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::Callback;
use crate::Engine;
use crate::cmd::Cmd;
use crate::input::{Level, LineSource, ScannerStatus};
use crate::primitives_gen as pg;
use crate::print::Selector;
use crate::token::Token;

/// The state of a `\read` stream.
#[derive(Clone, Debug)]
pub enum ReadFile {
    /// Closed.
    Closed,
    /// Open; no line read yet.
    JustOpen(LineReader),
    /// Open, at least one line read.
    Normal(LineReader),
    /// Open and read by Lua code: the number of the reader the
    /// `open_read_file` callback gave.
    Reader(u32),
}

/// The lines of a file opened by `\openin`, split when they are read:
/// files are often opened only to test that they exist.
#[derive(Clone, Debug, Default)]
pub struct LineReader {
    data: Vec<u8>,
    pos: usize,
}

impl LineReader {
    /// Reads the lines of `data`.
    pub fn new(data: Vec<u8>) -> Self {
        LineReader { data, pos: 0 }
    }

    /// The next line (without its terminator), if any.
    pub fn pop_front(&mut self) -> Option<Vec<u8>> {
        let (line, next) = crate::input::next_line(&self.data, self.pos)?;
        let line = line.to_vec();
        self.pos = next;
        Some(line)
    }
}

/// A file that was read or written during a pass, with a content hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRecord {
    /// The path as opened.
    pub path: PathBuf,
    /// FNV-1a hash of the content, or `None` if the file did not exist.
    pub hash: Option<u64>,
}

/// File-related state.
#[derive(Debug)]
pub struct FileState {
    /// `\read` streams 0–15.
    pub read_files: Vec<ReadFile>,
    /// Whether a file name is being scanned (`name_in_progress`).
    pub(crate) name_in_progress: bool,
    /// The directory for output files (`-output-directory`).
    pub output_dir: Option<PathBuf>,
    /// Whether `output_dir` is retex's own directory for auxiliary files
    /// (`.retex/…`), not one the user asked for.
    pub private_output_dir: bool,
    /// Files read during this pass, in order of first access.
    pub read_log: Vec<FileRecord>,
    /// The paths in `read_log`.
    read_paths: std::collections::HashSet<PathBuf>,
    /// Content of files written during this pass, by path.
    pub written: HashMap<PathBuf, Vec<u8>>,
    /// The output file given by the `find_output_file` callback.
    pub output_file: Option<PathBuf>,
    /// The first line given on the command line.
    pub(crate) command_line: Vec<u8>,
    /// The log file name, once opened.
    pub log_name: Option<PathBuf>,
    /// Whether the log went to TEXMFOUTPUT (the current directory was not
    /// writable).
    pub(crate) log_in_texmfoutput: bool,
    /// Further files the job depends on that the pass driver does not
    /// compare between passes (images, OpenType fonts), for `--watch` and
    /// `-recorder`.
    pub watched: Vec<PathBuf>,
    /// Files opened for reading with Lua's `io` library, on which the
    /// output may depend (LuaTeX's recorder does not list them).
    pub lua_read: Vec<PathBuf>,
    /// Files opened for writing with Lua's `io` library.
    pub lua_written: Vec<PathBuf>,
}

impl Default for FileState {
    fn default() -> Self {
        FileState {
            read_files: vec![ReadFile::Closed; 16],
            name_in_progress: false,
            output_dir: None,
            private_output_dir: false,
            read_log: Vec::new(),
            read_paths: std::collections::HashSet::new(),
            written: HashMap::new(),
            output_file: None,
            command_line: Vec::new(),
            log_name: None,
            log_in_texmfoutput: false,
            watched: Vec::new(),
            lua_read: Vec::new(),
            lua_written: Vec::new(),
        }
    }
}

impl FileState {
    /// Adds a file to the log of the files read.
    fn log_read(&mut self, path: PathBuf, hash: Option<u64>) {
        self.read_paths.insert(path.clone());
        self.read_log.push(FileRecord { path, hash });
    }

    /// Whether `\read` stream `n` is open.
    pub(crate) fn read_open(&self, n: u32) -> bool {
        !matches!(
            self.read_files.get(n as usize),
            None | Some(ReadFile::Closed)
        )
    }
}

/// `path` made absolute against the current directory, without `.`
/// components, to compare the names a file is opened and read under.
fn lexical(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    abs.components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect()
}

/// FNV-1a hash used to detect content changes between passes.
pub fn content_hash(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

impl Engine {
    /// Whether this pass has opened `path` for writing. What it then reads
    /// back is its own output, not a dependency on the previous pass (a
    /// scratch file written and read for every code example, say), so it
    /// is not recorded for the pass driver.
    fn written_this_pass(&self, path: &Path) -> bool {
        let key = lexical(path);
        self.written_sink.borrow().keys().any(|w| lexical(w) == key)
    }

    /// Reads a whole file, recording it for the pass driver.
    pub fn read_file_recorded(&mut self, path: &Path) -> Option<Vec<u8>> {
        let data = std::fs::read(path).ok();
        if !self.files.read_paths.contains(path) && !self.written_this_pass(path) {
            self.files
                .log_read(path.to_path_buf(), data.as_deref().map(content_hash));
        }
        data
    }

    /// Records a file lookup from Lua (`kpse.find_file`, which expl3 uses to
    /// test whether a file exists) for the pass driver: files of the job
    /// (relative names) are recorded with their content hash, or as absent.
    pub fn record_probe(&mut self, name: &str, found: Option<&Path>) {
        let path = match found {
            Some(p) if p.is_relative() => p.to_path_buf(),
            Some(_) => return,
            None if !Path::new(name).is_absolute() && !name.contains("//") => {
                self.absent_path(name)
            }
            None => return,
        };
        if self.files.read_paths.contains(&path) || self.written_this_pass(&path) {
            return;
        }
        let hash = found
            .and_then(|p| std::fs::read(p).ok())
            .map(|d| content_hash(&d));
        self.files.log_read(path, hash);
    }

    /// Where a job file `name` that was not found would appear: in the
    /// output directory, where the job writes its files, if there is one.
    fn absent_path(&self, name: &str) -> PathBuf {
        match &self.files.output_dir {
            Some(d) if Path::new(name).is_relative() => d.join(name),
            _ => PathBuf::from(name),
        }
    }

    /// Records that file `name` was looked for and not found, so that the
    /// pass driver reruns when this pass writes it (e.g. the `.aux` file
    /// LaTeX tests for with `\filesize`).
    pub fn record_absent_file(&mut self, name: &str) {
        let p = self.absent_path(name);
        if !self.files.read_paths.contains(&p) {
            self.files.log_read(p, None);
        }
    }

    /// Whether file `name` may be opened for `access` (kpathsea's
    /// `openin_any` and `openout_any`); if not, kpathsea's warning goes to
    /// the standard error stream, as with LuaTeX. Names are checked as
    /// given, before any output directory or search path applies.
    pub fn name_ok(&self, name: &str, access: retex_kpath::Access) -> bool {
        let Some(k) = &self.kpse else {
            return true;
        };
        let refusal = match k.borrow().name_ok(name, access, false) {
            Ok(()) => return true,
            Err(r) => r,
        };
        let program = std::env::args().next().unwrap_or_else(|| "retex".into());
        eprint!("\n{program}: {}\n", refusal.message(name));
        false
    }

    /// Looks a TeX input file up: in the output directory first, then via
    /// kpathsea.
    pub(crate) fn find_input_file(
        &mut self,
        name: &str,
        fmt: retex_kpath::FileFormat,
    ) -> Option<PathBuf> {
        // A file that exists but cannot be read (its permissions, or a
        // sandbox, as the worker's) is not found, as with kpathsea, which
        // checks that a file it finds is readable: TeX then reports it
        // instead of reading it as empty.
        let found = self
            .find_input_file_unchecked(name, fmt)
            .filter(|p| std::fs::File::open(p).is_ok());
        if found.is_none() {
            self.record_missing(name);
        }
        found
    }

    /// IniTeX: records that file `name` was looked for and not found
    /// ([`Engine::missing_files`]).
    pub fn record_missing(&mut self, name: &str) {
        if self.ini_version && !self.missing_files.iter().any(|n| n == name) {
            self.missing_files.push(name.to_owned());
        }
    }

    fn find_input_file_unchecked(
        &mut self,
        name: &str,
        fmt: retex_kpath::FileFormat,
    ) -> Option<PathBuf> {
        if let Some(dir) = &self.files.output_dir {
            for cand in [format!("{name}.tex"), name.to_owned()] {
                let p = dir.join(&cand);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        if let Some(k) = &self.kpse {
            return k.borrow_mut().find_file(name, fmt);
        }
        let p = PathBuf::from(name);
        if p.is_file() {
            return Some(p);
        }
        let p = PathBuf::from(format!("{name}.tex"));
        p.is_file().then_some(p)
    }

    /// Scans a file name (`scan_file_name`). LuaTeX also accepts a name in
    /// braces and names in double quotes.
    pub fn scan_file_name(&mut self) -> Vec<u8> {
        let mut name: Vec<u8> = Vec::new();
        // The name is in progress from its first token on: an `\input`
        // that the expansion of the first token gives is run, and a braced
        // name is scanned as a token list (observed in LuaTeX:
        // `\font\x=\a` with `\a` defined as `\input f` takes the name
        // from f, and `\font\x={\input f}` reads f; TeX's rule for names,
        // insert \relax and read the `\input` again, would repeat for ever
        // in the braced name). Spaces and `\relax` before the name are
        // skipped (observed: `\input\relax f` reads f; TeX's "next
        // non-blank non-relax non-call token").
        self.get_nonblank_nonrelax_noncall();
        if self.cur_cmd == Cmd::LeftBrace {
            self.back_input();
            let toks = self.scan_toks_expanded();
            let s = self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX));
            name = s.into_iter().filter(|&b| b != b'"').collect();
            return name;
        }
        self.files.name_in_progress = true;
        let mut quoted = false;
        loop {
            if self.cur_cmd > Cmd::OtherChar || self.cur_cs != crate::hash::NO_CS {
                self.back_input();
                break;
            }
            let c = self.cur_chr;
            if c == ' ' as u32 && !quoted {
                break;
            }
            if c == '"' as u32 {
                quoted = !quoted;
            } else {
                crate::utf8x::push(&mut name, c);
            }
            self.get_x_token();
        }
        self.files.name_in_progress = false;
        name
    }

    /// The output of the command of a file name `|command` (a pipe), when
    /// shell escape allows running it.
    fn read_pipe(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        let cmd = name.strip_prefix(b"|")?;
        if self.shell_escape == 0 {
            return None;
        }
        let host = self.lua.clone()?;
        host.pipe_read(self, cmd)
    }

    /// `\input` (`start_input`).
    pub fn start_input(&mut self) {
        let name = self.scan_file_name();
        let name_str = String::from_utf8_lossy(&name).into_owned();
        let (found, source) = if let Some(out) = self.read_pipe(&name) {
            // `\input|"command"` reads the command's output.
            let source = LineSource::File {
                data: Rc::from(out),
                pos: 0,
            };
            (PathBuf::from(&name_str), source)
        } else {
            let allowed = self.name_ok(&name_str, retex_kpath::Access::Read);
            let found = match allowed.then(|| self.find_read_file(0, &name_str)).flatten() {
                Some(p) => p,
                None => self.prompt_file_name(&name, "input file name", ".tex"),
            };
            let source = match self.open_reader(&found) {
                Some(Some(n)) => LineSource::Reader(n),
                // Observed: the file counts as not found.
                Some(None) => self.prompt_file_name(&name, "input file name", ".tex"),
                None => {
                    let data = self.read_file_recorded(&found).unwrap_or_default();
                    let data = self.extend_package(&found, data);
                    LineSource::File {
                        data: Rc::from(data),
                        pos: 0,
                    }
                }
            };
            (found, source)
        };
        if let Some(f) = self.progress_hook {
            f(self);
        }
        if !self.printer.log_opened() && self.job_name.is_some() {
            self.open_log_file();
        }
        if self.job_name.is_none() {
            let base = Path::new(&name_str)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| name_str.clone());
            self.job_name = Some(base.into_bytes());
            self.open_log_file();
        }
        let display = found.to_string_lossy().into_owned().into_bytes();
        // Observed: LuaTeX shows a name with spaces in double quotes.
        let shown = if display.contains(&b' ') {
            [&b"\""[..], &display, b"\""].concat()
        } else {
            display.clone()
        };
        self.check_in_open();
        let started = self.has_callback(Callback::StartFile);
        let len = self.printer.shown_len(&shown);
        if started {
            // The callback replaces the note (observed).
        } else if self.printer.term_offset + len > self.printer.max_print_line.saturating_sub(2) {
            self.printer.print_ln();
        } else if self.printer.term_offset > 0 || self.printer.file_offset > 0 {
            self.printer.print_char(' ' as u32);
        }
        self.input.open_parens += 1;
        if started {
            self.file_started(1, &[&b"("[..], &display].concat());
        } else {
            self.printer.print_char('(' as u32);
            self.printer.print_bytes(&shown);
        }
        self.printer.update_terminal();
        self.begin_file_reading(source, display, true);
        self.synctex_input_opened(&found);
        // Read the first line of the new file.
        self.read_first_line();
    }

    /// Finds the file `name` for `\input` (`id` 0) or `\openin` (`id` the
    /// stream and one), under the name that the `find_read_file` callback
    /// gives if it is set.
    fn find_read_file(&mut self, id: i64, name: &str) -> Option<PathBuf> {
        let args = [
            crate::CallbackArg::Int(id),
            crate::CallbackArg::Str(name.as_bytes().to_vec()),
        ];
        let given = match self.file_callback(Callback::FindReadFile, &args) {
            None => return self.find_input_file(name, retex_kpath::FileFormat::Tex),
            Some(given) => given?,
        };
        if !self.name_ok(&given, retex_kpath::Access::Read) {
            return None;
        }
        self.find_input_file(&given, retex_kpath::FileFormat::Tex)
    }

    /// The file that callback `callback` gives for `name`, or, if it is
    /// not set, the one found as a file of format `fmt`.
    pub(crate) fn find_file_by(
        &mut self,
        callback: Callback,
        name: &str,
        fmt: retex_kpath::FileFormat,
    ) -> Option<PathBuf> {
        let args = [crate::CallbackArg::Str(name.as_bytes().to_vec())];
        let name = match self.file_callback(callback, &args) {
            None => name.to_owned(),
            Some(given) => given.filter(|n| self.name_ok(n, retex_kpath::Access::Read))?,
        };
        let path = Path::new(&name);
        if path.is_absolute() && path.is_file() {
            return Some(path.to_owned());
        }
        self.kpse.as_ref()?.borrow_mut().find_file(&name, fmt)
    }

    /// Opens file `path` with the `open_read_file` callback: `None` if it
    /// is not set, `Some(None)` if it gave no reader.
    fn open_reader(&mut self, path: &Path) -> Option<Option<u32>> {
        let h = self.lua.clone()?;
        if !h.has_callback(Callback::OpenReadFile) {
            return None;
        }
        self.figure_callback(Callback::OpenReadFile);
        h.open_reader(self, path.to_string_lossy().as_bytes())
    }

    /// The next line of Lua reader `n`.
    pub(crate) fn reader_line(&mut self, n: u32) -> Option<Vec<u8>> {
        let h = self.lua.clone()?;
        h.read_line(self, n)
    }

    /// Closes Lua reader `n`.
    pub(crate) fn close_reader(&mut self, n: u32) {
        if let Some(h) = self.lua.clone() {
            h.close_reader(self, n);
        }
    }

    fn read_first_line(&mut self) {
        let end_line_char = self.eqtb.int(pg::assign_int::ENDLINECHAR);
        let reader = match self.input.stack.last() {
            Some(Level::Text(t)) => match t.source {
                LineSource::Reader(n) => Some(n),
                _ => None,
            },
            _ => None,
        };
        let raw = if let Some(n) = reader {
            self.reader_line(n)
        } else {
            match self.input.stack.last_mut() {
                Some(Level::Text(t)) => match &mut t.source {
                    LineSource::File { data, pos } => match crate::input::next_line(data, *pos) {
                        Some((bytes, next)) => {
                            *pos = next;
                            Some(bytes.to_vec())
                        }
                        None => None,
                    },
                    _ => None,
                },
                _ => None,
            }
        };
        let line = raw.map(|bytes| self.input_line(&bytes));
        let char_limit = self.char_code_limit();
        if let Some(Level::Text(t)) = self.input.stack.last_mut() {
            t.line = 1;
            t.sync.1 = 1;
            t.buf = line.unwrap_or_default();
            if (0..=char_limit).contains(&end_line_char) {
                t.buf.push(end_line_char as u32);
            }
            t.loc = 0;
            t.state = crate::input::LexState::NewLine;
        }
        self.sync_input_changed();
    }

    /// Asks for a file name after a lookup failure (`prompt_file_name`). In
    /// non-interactive modes this is fatal.
    pub fn prompt_file_name(&mut self, name: &[u8], s: &str, e: &str) -> ! {
        if s == "input file name" {
            self.print_err("I can't find file `");
        } else {
            self.print_err("I can't write on file `");
        }
        self.printer.print_bytes(name);
        self.printer.print_str("'.");
        if self.diagnostics.is_some() {
            // The fatal error that follows is not the one to report.
            self.err.help.clear();
            self.err.help_owned.clear();
            let composed = self
                .printer
                .composing
                .then(|| self.printer.capture.clone())
                .flatten();
            self.record_error();
            if composed.is_some() {
                self.printer.capture = composed;
            }
        }
        if e == ".tex" {
            self.show_context();
        }
        self.printer.print_ln();
        // Observed: LuaTeX does not mention the default extension, and
        // offers to retry only for input files.
        if s == "input file name" {
            self.printer
                .print_str("(Press Enter to retry, or Control-D to exit)");
        }
        self.printer.print_nl("Please type another ");
        self.printer.print_str(s);
        self.fatal_error("*** (job aborted, file error in nonstop mode)");
    }

    /// Opens the log file and prints the banner (`open_log_file`).
    pub fn open_log_file(&mut self) {
        let old = self.printer.selector;
        if self.job_name.is_none() {
            self.job_name = Some(b"texput".to_vec());
        }
        let job = String::from_utf8_lossy(self.job_name.as_ref().unwrap()).into_owned();
        let name = format!("{job}.log");
        if !self.name_ok(&name, retex_kpath::Access::Write) {
            self.prompt_file_name(name.as_bytes(), "transcript file name", ".log");
        }
        let mut path = PathBuf::from(&name);
        if let Some(dir) = &self.files.output_dir {
            path = dir.join(path);
        }
        // Named before it is created: a log that cannot be created ends
        // the job (batch mode), whose `normalize_selector` must not try
        // to open it again.
        self.files.log_name = Some(path.clone());
        let mut file = std::fs::File::create(&path);
        // Without an output directory, a log that cannot be written in the
        // current directory goes to TEXMFOUTPUT, and so do the files
        // written after it (web2c manual, "Output file location").
        if file.is_err()
            && self.files.output_dir.is_none()
            && let Some(dir) = self
                .kpse
                .as_ref()
                .and_then(|k| k.borrow().var_value("TEXMFOUTPUT"))
                .filter(|d| !d.is_empty())
        {
            let dir = PathBuf::from(dir);
            file = std::fs::File::create(dir.join(&name));
            if file.is_ok() {
                path = dir.join(&name);
                self.files.output_dir = Some(dir);
                self.files.log_in_texmfoutput = true;
            }
        }
        match file {
            Ok(f) => self
                .printer
                .set_log(Box::new(std::io::BufWriter::with_capacity(1 << 16, f))),
            Err(_) => self.prompt_file_name(name.as_bytes(), "transcript file name", ".log"),
        }
        self.files.log_name = Some(path);
        // Print the banner line, including the date and time.
        let banner = self.log_banner();
        self.printer.log_raw(banner.as_bytes());
        self.printer.file_offset = banner.len();
        // pdfTeX's lines: the eTeX mode of a format, the shell escape,
        // and the first line's `%&` parsing (on in TeX Live).
        let lines: &[&str] = if self.pdftex {
            &[
                if self.ini_version {
                    ""
                } else {
                    "entering extended mode"
                },
                self.shell_escape_banner(),
                " %&-line parsing enabled.",
            ]
        } else {
            &[self.shell_escape_banner()]
        };
        for line in lines.iter().filter(|l| !l.is_empty()) {
            self.printer.log_raw(b"\n");
            self.printer.log_raw(line.as_bytes());
            self.printer.file_offset = line.len();
        }
        if let Some(line) = self.log_header.clone() {
            self.printer.log_raw(b"\n");
            self.printer.log_raw(line.as_bytes());
            self.printer.file_offset = line.len();
        }
        self.printer.selector = Selector::LogOnly;
        self.printer.print_nl("**");
        let line = self.files.command_line.clone();
        self.printer.print_bytes(&line);
        self.printer.print_ln();
        self.printer.selector = match old {
            Selector::NoPrint => Selector::LogOnly,
            Selector::TermOnly => Selector::TermAndLog,
            s => s,
        };
    }

    /// The first line of the log file.
    /// The line after the banner that tells the shell escape mode (none
    /// when it is disabled).
    pub(crate) fn shell_escape_banner(&self) -> &'static str {
        match (self.shell_escape, self.pdftex) {
            (0, _) => "",
            (1, false) => " system commands enabled.",
            (1, true) => " \\write18 enabled.",
            (_, false) => " restricted system commands enabled.",
            (_, true) => " restricted \\write18 enabled.",
        }
    }

    /// The engine retex is compatible with, for the banners: LuaTeX, or
    /// pdfTeX in the pdfTeX identity.
    pub fn compatible_with(&self) -> String {
        if self.pdftex {
            format!("pdfTeX 1.40.{}", self.pdftex_revision())
        } else {
            format!("LuaTeX {}", self.luatex_version_text())
        }
    }

    fn log_banner(&self) -> String {
        let c = self.start_time.civil();
        const MONTHS: [&str; 12] = [
            "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
        ];
        format!(
            "This is retex, Version {} ({} compatible)  ({})  {} {} {} {:02}:{:02}",
            env!("CARGO_PKG_VERSION"),
            self.compatible_with(),
            if self.ini_version {
                "INITEX".to_owned()
            } else {
                self.format_ident
                    .trim()
                    .trim_start_matches('(')
                    .trim_end_matches(')')
                    .to_owned()
            },
            c.day,
            MONTHS[(c.month as usize).saturating_sub(1).min(11)],
            c.year,
            c.hour,
            c.minute
        )
    }

    /// The terminal line is exhausted: in `\errorstopmode`/`\scrollmode`
    /// ask for more input (§360), otherwise stop.
    pub(crate) fn terminal_exhausted(&mut self) {
        if self.printer.selector == Selector::NoPrint || self.printer.selector == Selector::TermOnly
        {
            self.open_log_file();
        }
        if self.err.interaction > crate::error::Interaction::NonStop {
            let empty = matches!(self.input.stack.last(), Some(Level::Text(t)) if t.buf.is_empty());
            if empty {
                self.printer
                    .print_nl("(Please type a command or say `\\end')");
            }
            self.printer.print_ln();
            let mut line = self.prompt_input("*");
            let elc = self.eqtb.int(pg::assign_int::ENDLINECHAR);
            if (0..=self.char_code_limit()).contains(&elc) {
                line.push(elc as u32);
            }
            if let Some(Level::Text(t)) = self.input.stack.last_mut() {
                t.buf = line;
                t.loc = 0;
                t.state = crate::input::LexState::NewLine;
            }
            return;
        }
        self.fatal_error("*** (job aborted, no legal \\end found)");
    }

    /// `\openin` and `\closein` (`open_or_close_in`).
    pub(crate) fn open_or_close_in(&mut self) {
        let c = self.cur_chr;
        self.scan_four_bit_int();
        let n = self.cur_val as usize;
        if let ReadFile::Reader(r) =
            std::mem::replace(&mut self.files.read_files[n], ReadFile::Closed)
        {
            self.close_reader(r);
        }
        if c != 0 {
            self.scan_optional_equals();
            let name = self.scan_file_name();
            if name.first() == Some(&b'|') {
                if let Some(out) = self.read_pipe(&name) {
                    self.files.read_files[n] = ReadFile::JustOpen(LineReader::new(out));
                }
                return;
            }
            let name = String::from_utf8_lossy(&name).into_owned();
            if !self.name_ok(&name, retex_kpath::Access::Read) {
                return;
            }
            let found = self.find_read_file(n as i64 + 1, &name);
            if let Some(p) = &found
                && let Some(reader) = self.open_reader(p)
            {
                if let Some(r) = reader {
                    self.files.read_files[n] = ReadFile::Reader(r);
                }
                return;
            }
            if let Some(p) = found
                && let Some(data) = self.read_file_recorded(&p)
            {
                self.files.read_files[n] = ReadFile::JustOpen(LineReader::new(data));
            } else {
                self.record_absent_file(&name);
            }
        }
    }

    /// Reads a line from a `\read` stream into a token list (`read_toks`,
    /// §482). `j` is 1 for `\readline` (e-TeX). The result starts with the
    /// `END_MATCH` token, as a macro body without parameters.
    pub(crate) fn read_toks(&mut self, n: i32, r: crate::hash::CsId, j: u32) -> Vec<Token> {
        self.input.scanner_status = ScannerStatus::Defining;
        self.input.warning_index = r;
        let mut out: Vec<Token> = vec![Token::END_MATCH];
        let m: usize = if (0..=15).contains(&n) {
            n as usize
        } else {
            16
        };
        let s = self.input.align_state;
        self.input.align_state = 1_000_000;
        loop {
            // Input and store tokens from the next line of the file.
            let reader = match self.files.read_files.get(m) {
                Some(ReadFile::Reader(r)) => Some(*r),
                _ => None,
            };
            // Its lines are read when they are asked for; its end is that
            // of a file.
            let from_lua = reader.and_then(|r| self.reader_line(r));
            if let Some(r) = reader
                && from_lua.is_none()
            {
                self.close_reader(r);
                self.files.read_files[m] = ReadFile::Normal(LineReader::default());
            }
            let line: Vec<u8> = match self.files.read_files.get_mut(m) {
                Some(ReadFile::Reader(_)) => from_lua.unwrap_or_default(),
                None | Some(ReadFile::Closed) => {
                    // The (empty) line being read shows in the error
                    // context as `<read *>` (§483).
                    self.begin_file_reading(LineSource::Read(m as u32), Vec::new(), false);
                    // Interactive terminal reading is not supported.
                    self.fatal_error("*** (cannot \\read from terminal in nonstop modes)");
                }
                Some(ReadFile::JustOpen(lines)) => {
                    let first = lines.pop_front();
                    match first {
                        Some(l) => {
                            let rest = std::mem::take(lines);
                            self.files.read_files[m] = ReadFile::Normal(rest);
                            l
                        }
                        None => {
                            self.files.read_files[m] = ReadFile::Closed;
                            Vec::new()
                        }
                    }
                }
                Some(ReadFile::Normal(lines)) => match lines.pop_front() {
                    Some(l) => l,
                    None => {
                        self.files.read_files[m] = ReadFile::Closed;
                        if self.input.align_state != 1_000_000 {
                            self.runaway();
                            self.print_err("File ended within ");
                            self.print_esc_str("read");
                            self.help(&["This \\read has unbalanced braces."]);
                            self.input.align_state = 1_000_000;
                            self.error();
                        }
                        Vec::new()
                    }
                },
            };
            let end_line_char = self.eqtb.int(pg::assign_int::ENDLINECHAR);
            let mut buf = self.input_line(&line);
            if (0..=self.char_code_limit()).contains(&end_line_char) {
                buf.push(end_line_char as u32);
            }
            if j == 1 {
                // \readline: spaces become space tokens, the rest other.
                for &c in &buf {
                    out.push(if c == ' ' as u32 {
                        Token::SPACE
                    } else {
                        Token::other(c)
                    });
                }
                break;
            }
            self.begin_file_reading(LineSource::Read(m as u32), Vec::new(), false);
            if let Some(Level::Text(t)) = self.input.stack.last_mut() {
                t.buf = buf;
                t.loc = 0;
                t.state = crate::input::LexState::NewLine;
            }
            loop {
                self.get_token();
                if self.cur_tok.0 == 0 {
                    break;
                }
                if self.input.align_state < 1_000_000 {
                    // An unmatched `}` aborts the line.
                    loop {
                        self.get_token();
                        if self.cur_tok.0 == 0 {
                            break;
                        }
                    }
                    self.input.align_state = 1_000_000;
                    break;
                }
                out.push(self.cur_tok);
            }
            self.end_file_reading();
            if self.input.align_state == 1_000_000 {
                break;
            }
        }
        self.input.scanner_status = ScannerStatus::Normal;
        self.input.align_state = s;
        out
    }

    /// `\scantokens` and `\scantextokens` (e-TeX `pseudo_start`).
    pub(crate) fn pseudo_start(&mut self, text_tokens: bool) {
        let list = self.scan_general_text();
        let s = self.print_to_string(|e| e.show_token_list(&list, 0, list.len(), i64::MAX));
        // Split at the new-line character. As in etex.ch, each line ends
        // at a new-line character or at the end of the string, so a final
        // new-line character starts no further line and an empty string
        // has no line at all.
        let nl = self.eqtb.int(pg::assign_int::NEWLINECHAR);
        let mut lines: VecDeque<Vec<u8>> = VecDeque::new();
        let mut rest = s.as_slice();
        while !rest.is_empty() {
            let end = if (0..128).contains(&nl) {
                rest.iter().position(|&b| i32::from(b) == nl)
            } else {
                None
            };
            let (line, tail) = match end {
                Some(i) => (&rest[..i], &rest[i + 1..]),
                None => (rest, &rest[rest.len()..]),
            };
            lines.push_back(line.to_vec());
            rest = tail;
        }
        let tracing = self.eqtb.int(pg::assign_int::TRACINGSCANTOKENS) > 0 && !text_tokens;
        self.begin_file_reading(
            LineSource::Lines {
                lines,
                catcodes: None,
                pseudo: !text_tokens,
            },
            Vec::new(),
            tracing,
        );
        if let Some(Level::Text(t)) = self.input.stack.last_mut() {
            t.line = 0;
            t.buf.clear();
            t.loc = 0;
            t.eof_seen = text_tokens;
        }
        if tracing {
            if self.printer.term_offset > self.printer.max_print_line.saturating_sub(3) {
                self.printer.print_ln();
            } else if self.printer.term_offset > 0 || self.printer.file_offset > 0 {
                self.printer.print_char(' ' as u32);
            }
            self.printer.print_str("( ");
            self.input.open_parens += 1;
            self.printer.update_terminal();
        }
    }

    /// e-TeX's check when a file ends inside groups or conditionals.
    pub(crate) fn file_closed_checks(&mut self) {}

    /// Closes everything at the end of the run
    /// (`close_files_and_terminate`).
    pub fn close_files_and_terminate(&mut self) {
        for n in 0..128u32 {
            if self.printer.write_open(n) {
                self.printer.close_write(n);
            }
        }
        self.print_memory_stats();
        self.report_expansions();
        // Observed after a fatal error (an emergency stop): in PDF mode
        // there is no PDF file and the log ends with LuaTeX's notice; in
        // DVI mode the notice comes before the usual last lines.
        let pdf_mode = self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) > 0;
        let fatal = self.err.history == crate::error::History::FatalErrorStop && !self.pdf.fatal;
        if fatal && pdf_mode {
            self.pdf.fatal = true;
            self.finish_output();
            self.printer
                .print_nl("!  ==> Fatal error occurred, no output PDF file produced!");
            // Observed: without a log (it could not be written) the line
            // is left open.
            if self.printer.log_opened() {
                self.printer.print_ln();
            }
            let _ = std::fs::remove_file(self.output_path("pdf"));
            self.finish_log();
            return;
        }
        if fatal {
            self.printer
                .print_nl("!  ==> Fatal error occurred, bad output DVI file produced!");
            self.printer.print_ln();
        }
        self.finish_output();
        // Observed: `stop_run` replaces the last lines.
        let stop_run = self.has_callback(Callback::StopRun);
        if self.total_pages == 0 && !stop_run {
            self.printer.print_nl(
                if self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) > 0 {
                    "warning  (pdf backend): no pages of output."
                } else {
                    "No pages of output."
                },
            );
            self.printer.print_ln();
            if self.pdf.stream_written
                && self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) > 0
            {
                self.pdf_fatal("already written content discarded, no output file produced.");
            }
        }
        // LuaTeX reports the objects it allocated (log only).
        let mut pdf_stats = false;
        if self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) > 0
            && self.pdf.max_obj() > 0
            && !self.pdf.fatal
            && !stop_run
            && self.printer.log_opened()
        {
            if self.printer.file_offset > 0 {
                self.printer.print_ln();
            }
            let n = self.pdf.max_obj();
            let names = self.pdf.named_dests();
            // The extra memory is not modelled exactly: LuaTeX uses 8
            // words per outline entry, ten per box resource and five per
            // object (observed), and more for threads.
            let extra = 1
                + 8 * self.pdf.outlines.len()
                + 10 * self.box_resources.len()
                + self.pdf.obj_words;
            let (objs, streams) = self.pdf.objstm_stats;
            let compressed = if streams > 0 {
                format!(
                    " {objs} compressed objects within {streams} object stream{}\n",
                    if streams == 1 { "" } else { "s" }
                )
            } else {
                String::new()
            };
            // pdfTeX's lines differ in the first line and the maxima
            // (observed with pdfTeX 1.40.28).
            let (head, max_names, max_extra) = if self.pdftex {
                ("PDF statistics:\n", 500_000, 10_000_000)
            } else {
                ("\nPDF statistics:", 131_072, 100_000_000)
            };
            self.printer.log_raw(
                format!(
                    "{head} {n} PDF objects out of {} (max. 8388607)\n{compressed} \
                     {names} named destinations out of {} (max. {max_names})\n \
                     {extra} words of extra memory for PDF output out of {} (max. {max_extra})\n",
                    n.max(1000),
                    names.max(1000),
                    extra.max(10000),
                )
                .as_bytes(),
            );
            pdf_stats = true;
        }
        if stop_run {
            self.simple_callback(Callback::StopRun);
            self.finish_synctex();
            self.printer.log_raw(b"\n");
            self.printer.close_log();
            self.printer.flush();
            self.wrapup_run();
            return;
        }
        // LuaTeX ends its log with an empty line, pdfTeX only after the
        // PDF statistics (observed).
        if self.printer.log_opened() && (!self.pdftex || pdf_stats) {
            self.printer.log_raw(b"\n");
        }
        self.finish_synctex();
        self.finish_log();
        self.wrapup_run();
    }

    /// Calls `wrapup_run`, the last of the callbacks. Observed: the output
    /// and the log are closed then. (Not after a fatal error, where LuaTeX
    /// 1.22 crashes.)
    fn wrapup_run(&mut self) {
        if self.err.history != crate::error::History::FatalErrorStop {
            self.simple_callback(Callback::WrapupRun);
            self.printer.flush();
        }
    }

    /// LuaTeX's memory usage report, which ends the log when
    /// `\tracingstats` is positive (compatibility mode only; just the
    /// counts retex keeps).
    fn print_memory_stats(&mut self) {
        if self.diagnostics.is_some()
            || !self.printer.log_opened()
            || self
                .eqtb
                .int(crate::primitives_gen::assign_int::TRACINGSTATS)
                <= 0
        {
            return;
        }
        let sel = self.printer.selector;
        if sel == Selector::TermAndLog {
            self.printer.selector = Selector::LogOnly;
        }
        let cs = self.hash.len();
        let fonts = self.fonts.fonts.len();
        if self.pdftex {
            // TeX's `wlog_ln(' ')` (§1334) ends the current line with a
            // space. Of pdfTeX's table sizes, retex has the control
            // sequences and the fonts; the other lines are left out.
            self.printer.print_char(' ' as u32);
            self.printer.print_ln();
            self.printer
                .print_str("Here is how much of TeX's memory you used:");
            self.printer.print_nl(&format!(
                " {cs} multiletter control sequences out of 15000+600000"
            ));
            self.printer.print_nl(&format!(" {fonts} fonts"));
        } else {
            // Observed: after an empty line.
            if self.printer.file_offset > 0 {
                self.printer.print_ln();
            }
            self.printer.print_ln();
            self.printer
                .print_str("Here is how much of LuaTeX's memory you used:");
            self.printer.print_nl(&format!(
                " {cs} multiletter control sequences out of 65536+600000"
            ));
            self.printer.print_nl(&format!(" {fonts} fonts"));
        }
        self.printer.print_ln();
        self.printer.selector = sel;
    }

    /// Closes the log and names it on the terminal.
    pub(crate) fn finish_log(&mut self) {
        if self.printer.log_opened() {
            self.printer.close_log();
            // TeX's `selector:=selector-2`: in batch mode (the log only)
            // nothing is left, and the terminal gets no line (observed).
            self.printer.selector = match self.printer.selector {
                Selector::LogOnly | Selector::NoPrint => Selector::NoPrint,
                _ => Selector::TermOnly,
            };
            if let Some(name) = self.files.log_name.clone()
                && self.printer.selector == Selector::TermOnly
            {
                // The name as opened: in an -output-directory, LuaTeX shows
                // it without the directory (observed).
                let shown = match &self.files.output_dir {
                    Some(dir) if !self.files.log_in_texmfoutput => {
                        name.strip_prefix(dir).map(PathBuf::from).unwrap_or(name)
                    }
                    _ => name,
                };
                self.printer.print_nl("Transcript written on ");
                self.printer.print_bytes(shown.to_string_lossy().as_bytes());
                self.printer.print_char('.' as u32);
            }
        }
        self.printer.print_ln();
        self.printer.flush();
    }
}

/// Shared record of the contents written to files during a pass.
pub(crate) type WrittenSink = std::rc::Rc<std::cell::RefCell<HashMap<PathBuf, Vec<u8>>>>;

/// The size of the blocks files are written in. Observed: a program that
/// reads a file still open (`\write18{makeindex ...}` before `\end`) gets
/// LuaTeX's whole blocks of 4096 bytes.
const WRITE_BLOCK: usize = 4096;

/// A file writer that also records everything written, so that the pass
/// driver can compare it with what the next pass reads.
pub(crate) struct RecordingWriter {
    inner: std::io::BufWriter<std::fs::File>,
    path: PathBuf,
    sink: WrittenSink,
}

impl RecordingWriter {
    /// Wraps `f`, recording its content under `path`.
    pub fn new(f: std::fs::File, path: PathBuf, sink: WrittenSink) -> Self {
        sink.borrow_mut().insert(path.clone(), Vec::new());
        RecordingWriter {
            inner: std::io::BufWriter::with_capacity(WRITE_BLOCK, f),
            path,
            sink,
        }
    }
}

impl RecordingWriter {
    /// Wraps `f`, appending to what is already recorded under `path` (a
    /// file reopened after resuming from a snapshot).
    pub fn resume(f: std::fs::File, path: PathBuf, sink: WrittenSink) -> Self {
        sink.borrow_mut().entry(path.clone()).or_default();
        RecordingWriter {
            inner: std::io::BufWriter::with_capacity(WRITE_BLOCK, f),
            path,
            sink,
        }
    }
}

impl std::io::Write for RecordingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // Each block is filled before it is written.
        if self.inner.buffer().len() >= WRITE_BLOCK {
            self.inner.flush()?;
        }
        let room = WRITE_BLOCK - self.inner.buffer().len();
        let n = self.inner.write(&buf[..buf.len().min(room)])?;
        if let Some(v) = self.sink.borrow_mut().get_mut(&self.path) {
            v.extend_from_slice(&buf[..n]);
        }
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}
