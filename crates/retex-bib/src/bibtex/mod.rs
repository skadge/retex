//! BibTeX: an `.aux` file's citations, formatted by a `.bst` style from
//! `.bib` databases into a `.bbl` file.
//!
//! The target is BibTeX 0.99d as TeX Live ships it, byte for byte on the
//! `.bbl` file: bytes, not characters (UTF-8 input goes through unchanged
//! but is measured and cut as bytes), lines wrapped at 79 columns, a
//! stable sort on the bytes of `sort.key$`. The log keeps BibTeX's
//! warnings and error messages; its statistics are not reproduced.
//!
//! A run reads the `.aux` file ([`aux`]), then the style, whose commands
//! are executed as they are parsed ([`bst`]): `READ` reads the databases
//! ([`bib`]), `ITERATE` and friends run the style's functions on the
//! stack machine ([`exec`]), whose string built-ins are in [`text`] and
//! [`names`]; `write$` goes to the `.bbl` writer ([`output`]).

mod aux;
mod bib;
mod bst;
mod exec;
mod names;
mod output;
mod text;

use std::collections::HashMap;
use std::rc::Rc;

use crate::{Diagnostic, Error, FileAccess, FileKind, Output, Severity, Status};

/// Options of a run (those of the `bibtex` command line that change the
/// output).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// An entry cross-referenced at least this many times is included in
    /// the bibliography even if not cited (`-min-crossrefs`, 2 by
    /// default).
    pub min_crossrefs: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options { min_crossrefs: 2 }
    }
}

/// Processes `<job>.aux`.
pub fn run(job: &str, files: &dyn FileAccess, options: &Options) -> Result<Output, Error> {
    let aux = format!("{job}.aux");
    let Some((_, contents)) = files.read(&aux, FileKind::Aux) else {
        return Err(Error::NotFound(aux));
    };
    let mut bt = Bibtex::new(files, options);
    bt.run(&aux, contents);
    Ok(bt.finish())
}

/// The size limits of TeX Live's BibTeX that change results: strings
/// assigned to entry and global string variables are cut to these lengths
/// (with a warning). The other capacities are not limits here.
const ENT_STR_SIZE: usize = 500;
const GLOB_STR_SIZE: usize = 200_000;

// Character classes, as BibTeX sees bytes.

/// Space and tab.
fn is_white(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// ASCII letters and every byte above 127.
fn is_alpha(c: u8) -> bool {
    c.is_ascii_alphabetic() || c >= 128
}

fn is_numeric(c: u8) -> bool {
    c.is_ascii_digit()
}

/// The separators of names: hyphen and tie.
fn is_sep(c: u8) -> bool {
    c == b'-' || c == b'~'
}

/// Control characters, but the tab, and DEL.
fn is_illegal(c: u8) -> bool {
    (c < 32 && c != b'\t') || c == 127
}

/// The bytes that may appear in an identifier.
fn is_id_char(c: u8) -> bool {
    !(is_white(c) || is_illegal(c) || b"\"#%'(),={}".contains(&c))
}

/// Lines of an input file, as BibTeX reads them: without the line end
/// (`\n`, `\r\n` or `\r`) and without trailing spaces and tabs.
struct Lines {
    data: Vec<u8>,
    pos: usize,
}

impl Lines {
    fn new(data: Vec<u8>) -> Self {
        Lines { data, pos: 0 }
    }

    fn next_line(&mut self) -> Option<Vec<u8>> {
        if self.pos >= self.data.len() {
            return None;
        }
        let rest = &self.data[self.pos..];
        let end = rest
            .iter()
            .position(|&c| c == b'\n' || c == b'\r')
            .unwrap_or(rest.len());
        let mut line = rest[..end].to_vec();
        let mut next = self.pos + end;
        if next < self.data.len() {
            if self.data[next] == b'\r' && self.data.get(next + 1) == Some(&b'\n') {
                next += 2;
            } else {
                next += 1;
            }
        }
        self.pos = next;
        while line.last().is_some_and(|&c| is_white(c)) {
            line.pop();
        }
        Some(line)
    }
}

/// An input being scanned: the current line, a position in it, the line
/// number.
struct Scanner {
    lines: Lines,
    buf: Vec<u8>,
    pos: usize,
    line: u32,
    name: String,
}

impl Scanner {
    fn new(name: &str, data: Vec<u8>) -> Self {
        Scanner {
            lines: Lines::new(data),
            buf: Vec::new(),
            pos: 0,
            line: 0,
            name: name.to_owned(),
        }
    }

    /// Reads the next line, false at the end of the file.
    fn next_line(&mut self) -> bool {
        match self.lines.next_line() {
            Some(l) => {
                self.buf = l;
                self.pos = 0;
                self.line += 1;
                true
            }
            None => false,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.buf.get(self.pos).copied()
    }

    fn at_eol(&self) -> bool {
        self.pos >= self.buf.len()
    }
}

/// A symbol of the style: functions, variables, fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sym {
    Builtin(exec::Builtin),
    Wizard(usize),
    Field(usize),
    IntEntry(usize),
    StrEntry(usize),
    IntGlobal(usize),
    StrGlobal(usize),
}

impl Sym {
    /// The class name BibTeX prints in messages.
    fn class_name(self) -> &'static str {
        match self {
            Sym::Builtin(_) => "built-in",
            Sym::Wizard(_) => "wizard-defined",
            Sym::Field(_) => "field",
            Sym::IntEntry(_) => "integer-entry-variable",
            Sym::StrEntry(_) => "string-entry-variable",
            Sym::IntGlobal(_) => "integer-global-variable",
            Sym::StrGlobal(_) => "string-global-variable",
        }
    }
}

/// A token of a compiled function body.
#[derive(Debug, Clone)]
enum Tok {
    Int(i32),
    Str(Rc<[u8]>),
    /// A quoted function (`'name`), pushed.
    Quote(Sym),
    /// A function called.
    Call(Sym),
}

/// A wizard-defined function (anonymous ones for inner `{...}` bodies).
struct Function {
    name: Vec<u8>,
    body: Rc<[Tok]>,
}

/// A citation: a key of the `.aux` file, a key added by `\citation{*}`
/// or a cross-referenced entry.
struct Cite {
    /// The key as cited (or as in the database for added entries).
    key: Vec<u8>,
    /// The database entry, once read.
    entry: Option<usize>,
    /// How many cited entries cross-reference it.
    xrefs: u32,
    /// Whether it is there only as the target of a cross-reference.
    by_xref: bool,
}

/// A database entry stored for the style.
struct Entry {
    /// The style function of its type, `None` if the style does not
    /// define the type.
    ty: Option<usize>,
    /// The type as written, lower case.
    type_name: Vec<u8>,
    fields: Vec<Option<Rc<[u8]>>>,
    ints: Vec<i32>,
    strs: Vec<Rc<[u8]>>,
}

/// The state of a run.
struct Bibtex<'a> {
    files: &'a dyn FileAccess,
    options: &'a Options,
    log: Log,
    bbl: output::Bbl,

    // From the .aux file.
    cites: Vec<Cite>,
    /// Lower-case key to index in `cites`.
    cite_index: HashMap<Vec<u8>, usize>,
    all_entries: bool,
    /// The number of citations before `\citation{*}`.
    all_marker: usize,
    bib_names: Vec<String>,
    bib_data: Vec<Option<Vec<u8>>>,
    bst_name: Option<String>,
    bst_data: Option<Vec<u8>>,

    // The style.
    syms: HashMap<Vec<u8>, Sym>,
    functions: Vec<Function>,
    field_names: Vec<Vec<u8>>,
    int_entry_names: Vec<Vec<u8>>,
    str_entry_names: Vec<Vec<u8>>,
    int_globals: Vec<i32>,
    str_globals: Vec<Rc<[u8]>>,
    macros: HashMap<Vec<u8>, Rc<[u8]>>,
    entry_seen: bool,
    read_seen: bool,
    /// The number of inner functions (`{...}` in bodies), which are
    /// named by it.
    inline_count: usize,
    /// The line of the style command being executed.
    cmd_line: u32,

    // The database.
    entries: Vec<Entry>,
    /// The entries in the current order (indices of `cites`).
    order: Vec<usize>,
    preamble: Vec<u8>,
    /// Cross-reference targets not cited, lower case, and as written in
    /// order.
    xref_pending: std::collections::HashSet<Vec<u8>>,
    xref_order: Vec<Vec<u8>>,

    // Execution.
    stack: Vec<exec::Lit>,
    /// The citation being processed by `ITERATE`, `REVERSE`.
    cur: Option<usize>,
    /// The functions called so far, and how deep they are nested now
    /// (see [`limits`]).
    calls: u64,
    depth: usize,
    /// A limit was exceeded: the style stops, a fatal error.
    halted: bool,
}

/// The limits of a style's execution. BibTeX's capacities end a style
/// that runs away (a loop that does not end, a stack or an output that
/// grows without end) with a fatal error; without them such a style
/// would take all the memory of retex's process, or never end. They are
/// far above what real styles and databases use.
pub(super) mod limits {
    /// Function calls in a run: some 15 s of a loop that does not end (a
    /// run makes some hundreds per entry, 10^8 for 100 000 entries).
    pub const CALLS: u64 = 1 << 28;
    /// Literals on the stack (a real style keeps a few dozen).
    pub const STACK: usize = 1 << 20;
    /// Bytes of the `.bbl` file and the log together.
    pub const OUTPUT: usize = 1 << 28;
    /// Functions calling functions (a real style nests some ten).
    pub const DEPTH: usize = 1000;
    /// Bytes of one string made by `*` (a real string: some hundreds).
    pub const STRING: usize = 1 << 20;
}

/// The log, and the history of the run.
struct Log {
    text: Vec<u8>,
    history: Status,
    errors: u32,
    warnings: u32,
    diagnostics: Vec<Diagnostic>,
    /// Where the text of the next diagnostic starts.
    mark: usize,
}

impl Log {
    fn print(&mut self, s: impl AsRef<[u8]>) {
        self.text.extend_from_slice(s.as_ref());
    }

    fn println(&mut self, s: impl AsRef<[u8]>) {
        self.print(s);
        self.text.push(b'\n');
    }

    fn newline(&mut self) {
        self.text.push(b'\n');
    }

    /// Ends an informational message: what follows is the next
    /// diagnostic's text.
    fn info_done(&mut self) {
        self.mark = self.text.len();
    }

    fn diagnostic(&mut self, severity: Severity) {
        let text = String::from_utf8_lossy(&self.text[self.mark.min(self.text.len())..]);
        let message = text.trim_end().to_owned();
        self.mark = self.text.len();
        self.diagnostics.push(Diagnostic {
            severity,
            message,
            file: None,
            line: None,
        });
    }

    fn mark_warning(&mut self) {
        if self.history == Status::Spotless {
            self.history = Status::Warnings;
        }
        if self.history == Status::Warnings {
            self.warnings += 1;
        }
        self.diagnostic(Severity::Warning);
    }

    fn mark_error(&mut self) {
        if self.history < Status::Errors {
            self.history = Status::Errors;
            self.errors = 1;
        } else {
            self.errors += 1;
        }
        self.diagnostic(Severity::Error);
    }
}

/// How a style's or a database's errors make a run stop.
#[derive(Debug)]
enum Stop {
    /// The style ended (its end, or an error that skips the rest of it).
    BstDone,
    /// A fatal error.
    Fatal,
}

impl<'a> Bibtex<'a> {
    fn new(files: &'a dyn FileAccess, options: &'a Options) -> Self {
        let mut bt = Bibtex {
            files,
            options,
            log: Log {
                text: Vec::new(),
                history: Status::Spotless,
                errors: 0,
                warnings: 0,
                diagnostics: Vec::new(),
                mark: 0,
            },
            bbl: output::Bbl::default(),
            calls: 0,
            depth: 0,
            halted: false,
            cites: Vec::new(),
            cite_index: HashMap::new(),
            all_entries: false,
            all_marker: 0,
            bib_names: Vec::new(),
            bib_data: Vec::new(),
            bst_name: None,
            bst_data: None,
            syms: HashMap::new(),
            functions: Vec::new(),
            field_names: Vec::new(),
            int_entry_names: Vec::new(),
            str_entry_names: Vec::new(),
            int_globals: Vec::new(),
            str_globals: Vec::new(),
            macros: HashMap::new(),
            entry_seen: false,
            read_seen: false,
            inline_count: 0,
            cmd_line: 0,
            entries: Vec::new(),
            order: Vec::new(),
            preamble: Vec::new(),
            xref_pending: Default::default(),
            xref_order: Vec::new(),
            stack: Vec::new(),
            cur: None,
        };
        bt.predefine();
        bt
    }

    /// The built-in functions, `crossref`, `sort.key$`, `entry.max$` and
    /// `global.max$`.
    fn predefine(&mut self) {
        for &(name, b) in exec::BUILTINS {
            self.syms.insert(name.as_bytes().to_vec(), Sym::Builtin(b));
        }
        self.define(b"crossref", Sym::Field(0));
        self.field_names.push(b"crossref".to_vec());
        self.define(b"sort.key$", Sym::StrEntry(0));
        self.str_entry_names.push(b"sort.key$".to_vec());
        self.define(b"entry.max$", Sym::IntGlobal(0));
        self.int_globals.push(ENT_STR_SIZE as i32);
        self.define(b"global.max$", Sym::IntGlobal(1));
        self.int_globals.push(GLOB_STR_SIZE as i32);
    }

    fn define(&mut self, name: &[u8], sym: Sym) {
        self.syms.insert(name.to_vec(), sym);
    }

    fn run(&mut self, aux_name: &str, aux: Vec<u8>) {
        self.log.print("The top-level auxiliary file: ");
        self.log.println(aux_name);
        self.log.info_done();
        if self.read_aux(aux_name, aux).is_err() {
            return;
        }
        let Some(bst) = self.bst_data.take() else {
            return;
        };
        let name = self.bst_name.clone().unwrap_or_default();
        let _ = self.run_bst(&name, bst);
    }

    fn finish(mut self) -> Output {
        self.bbl.flush();
        match self.log.history {
            Status::Spotless => {}
            Status::Warnings => {
                if self.log.warnings == 1 {
                    self.log.println("(There was 1 warning)");
                } else {
                    let n = self.log.warnings;
                    self.log.println(format!("(There were {n} warnings)"));
                }
            }
            Status::Errors => {
                if self.log.errors == 1 {
                    self.log.println("(There was 1 error message)");
                } else {
                    let n = self.log.errors;
                    self.log.println(format!("(There were {n} error messages)"));
                }
            }
            Status::Fatal => self.log.println("(That was a fatal error)"),
        }
        Output {
            bbl: Some(self.bbl.into_bytes()),
            blg: self.log.text,
            diagnostics: self.log.diagnostics,
            status: self.log.history,
        }
    }

    /// Prints the current line of an input split at the error position,
    /// as BibTeX does after an error message.
    fn print_bad_line(log: &mut Log, sc: &Scanner) {
        let pos = sc.pos.min(sc.buf.len());
        let show = |c: u8| if is_white(c) { b' ' } else { c };
        log.print(" : ");
        let head: Vec<u8> = sc.buf[..pos].iter().map(|&c| show(c)).collect();
        log.println(head);
        log.print(" : ");
        log.print(vec![b' '; pos]);
        let tail: Vec<u8> = sc.buf[pos..].iter().map(|&c| show(c)).collect();
        log.println(tail);
        if sc.buf[..pos].iter().all(|&c| is_white(c)) {
            log.println("(Error may have been on previous line)");
        }
    }

    /// The current citation's key, for messages.
    fn cur_key(&self) -> Vec<u8> {
        self.cur
            .map(|c| self.cites[c].key.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
