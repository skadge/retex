//! A lossless reader of `.bib` files, for editors.
//!
//! [`parse`] reads a file into [`Item`]s that cover its text exactly, in
//! order and byte for byte: entries, `@string`, `@preamble` and
//! `@comment` items, and the text between them (comments, blank lines,
//! stray text). Every part an editor may change has its [`Span`], a range
//! of byte offsets into the UTF-8 text, so that a change can be made as a
//! small edit of the text. Field values are also given as read: white
//! space collapsed and `@string` macros expanded, as biber reads them
//! (biber's reader, [`biber`](crate::biber), reads through this one).
//!
//! An entry that cannot be read keeps its span, from its `@` to the next
//! `@` where reading resumes, and the error with its place. biber stops
//! reading a data source after most syntax errors; this reader goes on
//! with the next `@`, so the items after a broken entry are read as if
//! the file started there (with the `@string` macros defined before).
//!
//! Changing a field's value replaces the bytes of its value's span and
//! leaves the rest of the file as it was:
//!
//! ```
//! use retex_bib::syntax;
//!
//! let text = "@string{acm = {ACM}}\n\n@Article{lamport78,\n  Author = {Leslie Lamport},\n  Title  = {Time, Clocks},\n  Journal = acm # { Communications},\n  Year   = 1978,\n}\n";
//! let file = syntax::parse(text);
//! let entry = file.entries().find(|e| e.error.is_none()).unwrap();
//! assert_eq!(entry.ty_lower, "article");
//! assert_eq!(entry.key.as_ref().unwrap().text, "lamport78");
//! // The value as read, and as written.
//! let journal = entry.field("journal").unwrap();
//! assert_eq!(journal.value.text, "ACM Communications");
//! assert_eq!(journal.value.span.text(text), "acm # { Communications}");
//! // Where the title starts, for messages.
//! let title = entry.field("title").unwrap();
//! let at = file.position(text, title.span.start);
//! assert_eq!((at.line, at.column), (5, 2));
//! // A new title, as an edit of the value's bytes.
//! let span = title.value.span;
//! let edited = format!("{}{{Time, Clocks, and the Ordering of Events}}{}",
//!     &text[..span.start], &text[span.end..]);
//! assert!(edited.contains("  Title  = {Time, Clocks, and the Ordering of Events},\n  Journal"));
//! ```
//!
//! The types of this module are part of the API kept for editors: they
//! change only in a minor release of retex, noted in its change log.

use std::collections::HashMap;

/// A range of byte offsets into the text of a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Span {
    /// The offset of the first byte.
    pub start: usize,
    /// The offset after the last byte.
    pub end: usize,
}

impl Span {
    /// The span as a range, to index the text.
    pub fn range(self) -> std::ops::Range<usize> {
        self.start..self.end
    }

    /// Its length in bytes.
    pub fn len(self) -> usize {
        self.end - self.start
    }

    /// Whether it is empty.
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }

    /// The text it covers in `text` (the text it was read from).
    pub fn text(self, text: &str) -> &str {
        &text[self.range()]
    }
}

/// A word of the file as written (an entry type, a key, a field or macro
/// name), and its span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// The text, as written.
    pub text: String,
    /// Its span.
    pub span: Span,
}

/// The delimiters of an item: `@book{...}` or `@book(...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delimiter {
    /// Braces.
    Brace,
    /// Parentheses.
    Paren,
}

/// A file read, as a list of items that cover its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// The items, in order: the span of each starts where the previous one
    /// ends; the first starts at 0, the last ends at the end of the text.
    pub items: Vec<Item>,
    /// The offsets of the starts of the lines.
    line_starts: Vec<usize>,
}

/// A place in a file, for messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// The line, from 1 (lines end with a line feed).
    pub line: u32,
    /// The number of characters (Unicode scalar values) before it on its
    /// line.
    pub column: u32,
}

impl File {
    /// The entries (those with an error too).
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.items.iter().filter_map(|i| match i {
            Item::Entry(e) => Some(e),
            _ => None,
        })
    }

    /// The line and column of a byte offset into `text`, the text the file
    /// was read from.
    ///
    /// # Panics
    ///
    /// If `offset` is past the end of `text` or not on a character
    /// boundary.
    pub fn position(&self, text: &str, offset: usize) -> Position {
        let line = self.line_starts.partition_point(|&s| s <= offset);
        let start = self.line_starts[line - 1];
        Position {
            line: line as u32,
            column: text[start..offset].chars().count() as u32,
        }
    }
}

/// An item of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// An entry (`@article{...}`), or an item that could not be read as
    /// one of the others.
    Entry(Entry),
    /// A macro definition (`@string{...}`).
    String(StringDef),
    /// A `@preamble{...}`.
    Preamble(Preamble),
    /// A `@comment{...}`, its text balanced in its delimiters.
    Comment(Comment),
    /// Text between items: white space, `%` comments, any other text
    /// (which BibTeX and biber skip).
    Text(Span),
}

impl Item {
    /// Its span.
    pub fn span(&self) -> Span {
        match self {
            Item::Entry(e) => e.span,
            Item::String(s) => s.span,
            Item::Preamble(p) => p.span,
            Item::Comment(c) => c.span,
            Item::Text(s) => *s,
        }
    }

    /// The error that stopped reading it, if one did.
    pub fn error(&self) -> Option<&SyntaxError> {
        match self {
            Item::Entry(e) => e.error.as_ref(),
            Item::String(s) => s.error.as_ref(),
            Item::Preamble(p) => p.error.as_ref(),
            Item::Comment(_) | Item::Text(_) => None,
        }
    }
}

/// An entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// From its `@` to its closing delimiter; for an entry with an error,
    /// to the next `@` (or the end of the text).
    pub span: Span,
    /// The type, as written (empty when the `@` has no name after it).
    pub ty: Token,
    /// The type in lower case.
    pub ty_lower: String,
    /// Its delimiters, if it was read as far.
    pub delimiter: Option<Delimiter>,
    /// The key, if it was read as far (it may be empty).
    pub key: Option<Token>,
    /// The fields, in order, as written (a repeated field is listed each
    /// time; biber takes the last). For an entry with an error, the fields
    /// before it.
    pub fields: Vec<Field>,
    /// The error that stopped reading it. Its parts above are then not to
    /// be edited: what the error left unread is not in them.
    pub error: Option<SyntaxError>,
}

impl Entry {
    /// The field of a name (any case): the last one, as biber reads it.
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields
            .iter()
            .rev()
            .find(|f| f.name_lower.eq_ignore_ascii_case(name))
    }
}

/// A field of an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// From its name to the end of its value (without the comma after
    /// it).
    pub span: Span,
    /// The name, as written.
    pub name: Token,
    /// The name in lower case.
    pub name_lower: String,
    /// The value.
    pub value: Value,
}

/// A value: pieces joined by `#`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    /// From the start of its first piece to the end of its last one,
    /// delimiters included.
    pub span: Span,
    /// The pieces, in order.
    pub pieces: Vec<Piece>,
    /// The value as read: the pieces' texts joined, macros expanded
    /// (undefined ones as nothing), white space collapsed (a line end with
    /// the white space around it, or a run of spaces, is one space; spaces
    /// at the ends removed).
    pub text: String,
}

/// A piece of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    /// Its span, delimiters included.
    pub span: Span,
    /// Its text, without the delimiters (the whole span for a number or a
    /// macro name).
    pub content: Span,
    /// What it is.
    pub kind: PieceKind,
}

/// What a piece of a value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceKind {
    /// `{...}`.
    Braced,
    /// `"..."`.
    Quoted,
    /// Digits.
    Number,
    /// A macro name (any other word: `jan`, `5230.24`).
    Macro,
}

/// A `@string` macro definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringDef {
    /// From its `@` to its closing delimiter (see [`Entry::span`] for one
    /// with an error).
    pub span: Span,
    /// Its delimiters, if it was read as far.
    pub delimiter: Option<Delimiter>,
    /// The macro's name, as written (macro names are not case sensitive).
    pub name: Option<Token>,
    /// The value, if it was read.
    pub value: Option<Value>,
    /// The error that stopped reading it (the macro is then not defined).
    pub error: Option<SyntaxError>,
}

/// A `@preamble`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preamble {
    /// From its `@` to its closing delimiter (see [`Entry::span`] for one
    /// with an error).
    pub span: Span,
    /// Its delimiters, if it was read as far.
    pub delimiter: Option<Delimiter>,
    /// The value, if it was read.
    pub value: Option<Value>,
    /// The error that stopped reading it.
    pub error: Option<SyntaxError>,
}

/// A `@comment`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Comment {
    /// From its `@` to its closing delimiter (or the end of the text).
    pub span: Span,
}

/// A syntax error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    /// The message, as biber words it (`syntax error: found "x",
    /// expected "="`).
    pub message: String,
    /// The byte offset where reading stopped.
    pub offset: usize,
}

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SyntaxError {}

/// Reads a file. The month macros (`jan` to `dec`) are predefined, as in
/// biber.
pub fn parse(text: &str) -> File {
    let mut macros = crate::biber::bib::month_macros();
    read(text, &mut macros, true).file
}

/// A message of the reader, as biber gives it: warning or error, line and
/// text (without the `BibTeX subsystem:` prefix, which the caller adds).
#[derive(Debug, Clone)]
pub(crate) struct Message {
    pub error: bool,
    pub line: u32,
    pub text: String,
}

/// A file read, with what biber reports of it.
pub(crate) struct Read {
    pub file: File,
    pub messages: Vec<Message>,
    /// Keys of entries that did not parse (biber lists some).
    pub bad_entries: Vec<String>,
}

/// Reads a file. `macros` holds the `@string` definitions, which carry
/// over between the sources of a section. With `resume`, reading goes on
/// after every syntax error (at the next `@`); without, it stops where
/// biber stops.
pub(crate) fn read(text: &str, macros: &mut HashMap<String, String>, resume: bool) -> Read {
    let mut p = Parser {
        text,
        pos: 0,
        line: 1,
        macros,
        resume,
        items: Vec::new(),
        messages: Vec::new(),
        bad_entries: Vec::new(),
    };
    p.run();
    let mut line_starts = vec![0];
    line_starts.extend(
        text.bytes()
            .enumerate()
            .filter(|(_, b)| *b == b'\n')
            .map(|(i, _)| i + 1),
    );
    Read {
        file: File {
            items: p.items,
            line_starts,
        },
        messages: p.messages,
        bad_entries: p.bad_entries,
    }
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
    line: u32,
    macros: &'a mut HashMap<String, String>,
    resume: bool,
    items: Vec<Item>,
    messages: Vec<Message>,
    bad_entries: Vec<String>,
}

/// How reading an item stopped: skip to the next `@`, or stop reading the
/// source (btparse gives up after most syntax errors).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Skip {
    Next,
    Stop,
}

/// A syntax error, and how reading goes on.
struct Fail {
    skip: Skip,
    error: SyntaxError,
}

/// The parts of an item read so far.
#[derive(Default)]
struct Partial {
    ty: Option<Token>,
    delimiter: Option<Delimiter>,
    key: Option<Token>,
    name: Option<Token>,
    fields: Vec<Field>,
    value: Option<Value>,
}

fn is_id_char(c: char) -> bool {
    !(c.is_whitespace() || "\"#%'(),={}".contains(c))
}

/// What btparse expects where a value is missing.
const EXPECTED_VALUE: &str = "expected one of: number, name (entry type, key, field, or macro name) or quoted string ({...} or \"...\")";

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    /// White space, and `%` comments to the end of their line.
    fn skip_white(&mut self) {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('%') => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.bump();
                    }
                }
                _ => return,
            }
        }
    }

    /// Up to the next `@` (or the end), warning about junk (but comments).
    fn skip_to_item(&mut self) {
        let mut junk = 0;
        loop {
            match self.peek() {
                None | Some('@') => break,
                Some('%') => self.skip_white(),
                Some(c) => {
                    if !c.is_whitespace() {
                        junk += 1;
                    }
                    self.bump();
                }
            }
        }
        if junk > 0 {
            self.warn(format!(
                "warning: {junk} characters of junk seen at toplevel"
            ));
        }
    }

    fn run(&mut self) {
        loop {
            let text_start = self.pos;
            self.skip_to_item();
            if self.pos > text_start {
                self.items.push(Item::Text(Span {
                    start: text_start,
                    end: self.pos,
                }));
            }
            let start = self.pos;
            if self.bump().is_none() {
                return;
            }
            let mut p = Partial::default();
            match self.item(&mut p) {
                Ok(()) => self.finish(start, p, None),
                Err(f) => {
                    if f.skip == Skip::Stop && !self.resume {
                        self.pos = self.text.len();
                        self.finish(start, p, Some(f.error));
                        return;
                    }
                    // Reading resumes at the next `@`.
                    self.skip_to_item();
                    self.finish(start, p, Some(f.error));
                }
            }
        }
    }

    /// Adds the item that started at `start` and ends at the position.
    fn finish(&mut self, start: usize, p: Partial, error: Option<SyntaxError>) {
        let span = Span {
            start,
            end: self.pos,
        };
        let ty = p.ty.unwrap_or_else(|| Token {
            text: String::new(),
            span: Span {
                start: start + 1,
                end: start + 1,
            },
        });
        let ty_lower = ty.text.to_lowercase();
        let item = match ty_lower.as_str() {
            "comment" if error.is_none() => Item::Comment(Comment { span }),
            "string" => Item::String(StringDef {
                span,
                delimiter: p.delimiter,
                name: p.name,
                value: p.value,
                error,
            }),
            "preamble" => Item::Preamble(Preamble {
                span,
                delimiter: p.delimiter,
                value: p.value,
                error,
            }),
            _ => Item::Entry(Entry {
                span,
                ty,
                ty_lower,
                delimiter: p.delimiter,
                key: p.key,
                fields: p.fields,
                error,
            }),
        };
        self.items.push(item);
    }

    fn warn(&mut self, text: String) {
        self.messages.push(Message {
            error: false,
            line: self.line,
            text,
        });
    }

    fn error(&mut self, text: String, skip: Skip) -> Fail {
        self.messages.push(Message {
            error: true,
            line: self.line,
            text: text.clone(),
        });
        Fail {
            skip,
            error: SyntaxError {
                message: text,
                offset: self.pos,
            },
        }
    }

    /// The token at the position, as btparse names it in errors.
    fn found(&self) -> String {
        let rest = &self.text[self.pos..];
        let Some(c) = rest.chars().next() else {
            return "end of file".to_owned();
        };
        let tok: String = match c {
            '@' => rest
                .chars()
                .take_while(|c| *c == '@' || is_id_char(*c))
                .collect(),
            '{' | '"' => {
                // A string, delimiters included.
                let mut level = 0;
                let mut out = String::new();
                for (k, ch) in rest.chars().enumerate() {
                    out.push(ch);
                    match ch {
                        '{' => level += 1,
                        '}' => level -= 1,
                        '"' if c == '"' && k > 0 && level == 0 => break,
                        _ => {}
                    }
                    if c == '{' && level == 0 {
                        break;
                    }
                }
                out
            }
            c if is_id_char(c) => rest.chars().take_while(|c| is_id_char(*c)).collect(),
            c => c.to_string(),
        };
        format!("\"{tok}\"")
    }

    fn ident(&mut self) -> Token {
        let start = self.pos;
        while self.peek().is_some_and(is_id_char) {
            self.bump();
        }
        Token {
            text: self.text[start..self.pos].to_owned(),
            span: Span {
                start,
                end: self.pos,
            },
        }
    }

    fn item(&mut self, p: &mut Partial) -> Result<(), Fail> {
        self.skip_white();
        let ty = self.ident();
        let lower = ty.text.to_lowercase();
        p.ty = Some(ty);
        if lower.is_empty() {
            let f = format!("\"{}\"", self.peek().map(String::from).unwrap_or_default());
            let e = self.error(
                format!(
                    "syntax error: found {f}, expected name (entry type, key, field, or macro name)"
                ),
                Skip::Stop,
            );
            self.warn(format!(
                "warning: {f} in strange place -- should get a syntax error"
            ));
            return Err(e);
        }
        self.skip_white();
        let (delimiter, close) = match self.peek() {
            Some('{') => (Delimiter::Brace, '}'),
            Some('(') => (Delimiter::Paren, ')'),
            _ => {
                let f = self.found();
                return Err(self.error(
                    format!("syntax error: found {f}, expected \"{{\" or \"(\""),
                    Skip::Stop,
                ));
            }
        };
        p.delimiter = Some(delimiter);
        self.bump();
        match lower.as_str() {
            "comment" => {
                // Balanced text, ignored.
                let open = if close == '}' { '{' } else { '(' };
                let mut level = 1;
                while let Some(c) = self.bump() {
                    if c == open {
                        level += 1;
                    } else if c == close {
                        level -= 1;
                        if level == 0 {
                            break;
                        }
                    }
                }
                Ok(())
            }
            "preamble" => {
                self.skip_white();
                p.value = Some(self.value(false)?);
                self.skip_white();
                self.end_of_entry(close)
            }
            "string" => {
                self.skip_white();
                let name = self.ident();
                let lower = name.text.to_lowercase();
                p.name = Some(name);
                self.skip_white();
                if self.peek() != Some('=') {
                    let f = self.found();
                    return Err(self.error(
                        format!("syntax error: found {f}, expected \"=\""),
                        Skip::Stop,
                    ));
                }
                self.bump();
                self.skip_white();
                // btparse reports undefined macros of `@string` twice.
                let v = self.value(true)?;
                let text = v.text.clone();
                p.value = Some(v);
                self.skip_white();
                self.end_of_entry(close)?;
                self.macros.insert(lower, text);
                Ok(())
            }
            _ => self.entry(close, p),
        }
    }

    fn end_of_entry(&mut self, close: char) -> Result<(), Fail> {
        if self.peek() == Some(close) {
            self.bump();
            return Ok(());
        }
        let f = self.found();
        Err(self.error(
            format!(
                "syntax error: found {f}, expected end of entry (\"}}\" or \")\") (skipping to next \"@\")"
            ),
            Skip::Next,
        ))
    }

    fn entry(&mut self, close: char, p: &mut Partial) -> Result<(), Fail> {
        self.skip_white();
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c == ',' || c.is_whitespace() || c == close || c == '(' || c == ')' {
                break;
            }
            self.bump();
        }
        let key = Token {
            text: self.text[start..self.pos].to_owned(),
            span: Span {
                start,
                end: self.pos,
            },
        };
        let key_text = key.text.clone();
        p.key = Some(key);
        if self.peek() == Some('(') {
            let f = self.found();
            let e = self.error(
                format!("syntax error: found {f}, expected \",\""),
                Skip::Stop,
            );
            self.warn(format!(
                "warning: {f} in strange place -- should get a syntax error"
            ));
            return Err(e);
        }
        self.skip_white();
        loop {
            match self.peek() {
                Some(c) if c == close => {
                    self.bump();
                    return Ok(());
                }
                Some(',') => {
                    self.bump();
                    self.skip_white();
                    if self.peek() == Some(close) {
                        continue;
                    }
                    if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        let name = self.ident().text;
                        let e = self.error(
                            format!("syntax error: invalid field name \"{name}\": cannot start with digit"),
                            Skip::Stop,
                        );
                        self.bad_entries.push(key_text);
                        return Err(e);
                    }
                    let name = self.ident();
                    if name.text.is_empty() {
                        let f = self.found();
                        return Err(self.error(
                            format!("syntax error: found {f}, expected name (entry type, key, field, or macro name)"),
                            Skip::Stop,
                        ));
                    }
                    self.skip_white();
                    if self.peek() != Some('=') {
                        let f = self.found();
                        return Err(self.error(
                            format!("syntax error: found {f}, expected \"=\""),
                            Skip::Stop,
                        ));
                    }
                    self.bump();
                    self.skip_white();
                    let value = self.value(false)?;
                    p.fields.push(Field {
                        span: Span {
                            start: name.span.start,
                            end: value.span.end,
                        },
                        name_lower: name.text.to_lowercase(),
                        name,
                        value,
                    });
                    self.skip_white();
                }
                _ => {
                    if p.fields.is_empty() && self.peek().is_some_and(is_id_char) {
                        let f = self.found();
                        return Err(self.error(
                            format!("syntax error: found {f}, expected \",\""),
                            Skip::Stop,
                        ));
                    }
                    let f = self.found();
                    return Err(self.error(
                        format!(
                            "syntax error: found {f}, expected end of entry (\"}}\" or \")\") (skipping to next \"@\")"
                        ),
                        Skip::Next,
                    ));
                }
            }
        }
    }

    /// A value: pieces joined by `#`.
    fn value(&mut self, twice: bool) -> Result<Value, Fail> {
        let start = self.pos;
        let mut end;
        let mut out = String::new();
        let mut pieces = Vec::new();
        loop {
            let piece_start = self.pos;
            match self.peek() {
                Some(d @ ('{' | '"')) => {
                    self.bump();
                    self.delimited(if d == '{' { '}' } else { '"' })?;
                    let content = Span {
                        start: piece_start + 1,
                        end: self.pos - 1,
                    };
                    out.push_str(content.text(self.text));
                    pieces.push(Piece {
                        span: Span {
                            start: piece_start,
                            end: self.pos,
                        },
                        content,
                        kind: if d == '{' {
                            PieceKind::Braced
                        } else {
                            PieceKind::Quoted
                        },
                    });
                }
                Some(c) if is_id_char(c) => {
                    let line = self.line;
                    let name = self.ident();
                    // A number; anything else, `5230.24` or `257--268`
                    // too, is a macro name (observed with biber).
                    let kind = if name.text.bytes().all(|b| b.is_ascii_digit()) {
                        out.push_str(&name.text);
                        PieceKind::Number
                    } else {
                        if let Some(v) = self.macros.get(&name.text.to_lowercase()) {
                            out.push_str(v);
                        } else {
                            for _ in 0..if twice { 2 } else { 1 } {
                                self.messages.push(Message {
                                    error: false,
                                    line,
                                    text: format!("warning: undefined macro \"{}\"", name.text),
                                });
                            }
                        }
                        PieceKind::Macro
                    };
                    pieces.push(Piece {
                        span: name.span,
                        content: name.span,
                        kind,
                    });
                }
                _ => {
                    let f = self.found();
                    return Err(self.error(
                        format!("syntax error: found {f}, {EXPECTED_VALUE}"),
                        Skip::Stop,
                    ));
                }
            }
            end = self.pos;
            self.skip_white();
            if self.peek() == Some('#') {
                self.bump();
                self.skip_white();
                continue;
            }
            break;
        }
        Ok(Value {
            span: Span { start, end },
            pieces,
            text: collapse(&out),
        })
    }

    /// Up to and past the closing delimiter (braces balanced inside).
    fn delimited(&mut self, end: char) -> Result<(), Fail> {
        let mut level = 0u32;
        loop {
            let Some(c) = self.bump() else {
                return Err(self.error(
                    format!("syntax error: at end of input, {EXPECTED_VALUE}"),
                    Skip::Stop,
                ));
            };
            match c {
                '{' => level += 1,
                '}' if level > 0 => level -= 1,
                '}' if end == '}' => return Ok(()),
                c if c == end && level == 0 => return Ok(()),
                _ => {}
            }
        }
    }
}

/// White space: a line end with the spaces before it and the white space
/// after it, or a run of spaces, is a single space; other tabs and
/// no-break spaces stay. Spaces go at the ends.
fn collapse(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if matches!(c[i], ' ' | '\t' | '\n' | '\r') {
            let mut j = i;
            while j < c.len() && matches!(c[j], ' ' | '\t' | '\n' | '\r') {
                j += 1;
            }
            let mut run = &c[i..j];
            // A line end takes the spaces before it and the white space
            // after it.
            let nl = run.iter().position(|&x| x == '\n' || x == '\r');
            if let Some(p) = nl {
                run = &run[..p];
                while run.last() == Some(&' ') {
                    run = &run[..run.len() - 1];
                }
            }
            for (k, &x) in run.iter().enumerate() {
                if x != ' ' || k == 0 || run[k - 1] != ' ' {
                    out.push(x);
                }
            }
            if nl.is_some() {
                out.push(' ');
            }
            i = j;
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out.trim_matches(' ').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The items cover the text, each non-empty, on character boundaries.
    fn check_cover(text: &str, f: &File) {
        let mut at = 0;
        for item in &f.items {
            let s = item.span();
            assert_eq!(s.start, at, "{text:?}: {:?}", f.items);
            assert!(s.end > s.start, "{text:?}");
            assert!(text.is_char_boundary(s.end));
            at = s.end;
        }
        assert_eq!(at, text.len());
    }

    #[test]
    fn spans_of_an_entry() {
        let text = "% x\n@string{ me = \"Ölaf\" }\n@Book{k1,\n  Title = {A {B}} # me # 12,\n  year=jan }\n";
        let f = parse(text);
        check_cover(text, &f);
        assert!(matches!(f.items[0], Item::Text(s) if s.text(text) == "% x\n"));
        let Item::String(s) = &f.items[1] else {
            panic!()
        };
        assert_eq!(s.name.as_ref().unwrap().text, "me");
        assert_eq!(s.value.as_ref().unwrap().text, "Ölaf");
        let e = f.entries().next().unwrap();
        assert_eq!(
            e.span.text(text),
            "@Book{k1,\n  Title = {A {B}} # me # 12,\n  year=jan }"
        );
        assert_eq!((e.ty.text.as_str(), e.ty_lower.as_str()), ("Book", "book"));
        assert_eq!(e.delimiter, Some(Delimiter::Brace));
        assert_eq!(e.key.as_ref().unwrap().span.text(text), "k1");
        let t = &e.fields[0];
        assert_eq!(t.name.text, "Title");
        assert_eq!(t.name_lower, "title");
        assert_eq!(t.span.text(text), "Title = {A {B}} # me # 12");
        assert_eq!(t.value.span.text(text), "{A {B}} # me # 12");
        assert_eq!(t.value.text, "A {B}Ölaf12");
        let kinds: Vec<_> = t.value.pieces.iter().map(|p| p.kind).collect();
        assert_eq!(
            kinds,
            [PieceKind::Braced, PieceKind::Macro, PieceKind::Number]
        );
        assert_eq!(t.value.pieces[0].content.text(text), "A {B}");
        assert_eq!(e.field("YEAR").unwrap().value.text, "1");
        assert_eq!(
            f.position(text, e.key.as_ref().unwrap().span.start),
            Position { line: 3, column: 6 }
        );
        assert_eq!(
            f.position(text, s.value.as_ref().unwrap().span.start + 3),
            Position {
                line: 2,
                column: 16
            }
        );
    }

    #[test]
    fn comments_preambles_parentheses() {
        let text = "@comment{ a {b} @c }junk @preamble(\"x\" # {y})@misc(k, note = \"a}b\")";
        let f = parse(text);
        check_cover(text, &f);
        assert!(
            matches!(&f.items[0], Item::Comment(c) if c.span.text(text) == "@comment{ a {b} @c }")
        );
        assert!(matches!(&f.items[1], Item::Text(s) if s.text(text) == "junk "));
        let Item::Preamble(p) = &f.items[2] else {
            panic!()
        };
        assert_eq!(p.delimiter, Some(Delimiter::Paren));
        assert_eq!(p.value.as_ref().unwrap().text, "xy");
        let e = f.entries().next().unwrap();
        assert_eq!(e.field("note").unwrap().value.text, "a}b");
        assert_eq!(e.error, None);
    }

    /// A broken entry keeps its span to the next `@`, and the entries
    /// after it are read (biber stops at this error).
    #[test]
    fn failed_entry_and_resume() {
        let text = "@book{a, title = {T}, year 1999}\n\n@misc{b, note = {N}}\n@misc{c, x = {";
        let f = parse(text);
        check_cover(text, &f);
        let e: Vec<_> = f.entries().collect();
        assert_eq!(e.len(), 3);
        let err = e[0].error.as_ref().unwrap();
        assert_eq!(err.message, "syntax error: found \"1999\", expected \"=\"");
        assert_eq!(&text[err.offset..err.offset + 4], "1999");
        assert_eq!(e[0].span.text(text), "@book{a, title = {T}, year 1999}\n\n");
        assert_eq!(e[0].fields.len(), 1);
        assert_eq!(e[1].error, None);
        assert_eq!(e[1].field("note").unwrap().value.text, "N");
        assert_eq!(e[2].error.as_ref().unwrap().offset, text.len());
        assert_eq!(e[2].key.as_ref().unwrap().text, "c");

        let mut m = crate::biber::bib::month_macros();
        let d = crate::biber::bib::parse(text, &mut m);
        assert!(d.entries.is_empty());
    }

    #[test]
    fn stray_at_and_empty() {
        for text in [
            "",
            "@",
            "@{",
            "@ book",
            "@book{",
            "@book{a,",
            "@book{a, =}",
            "@string{x}",
            "@preamble{\"a\"",
            "@comment(",
            "é@é{é,é=é}",
            "a@b{c, d = e # \"f\" # {g}} @",
        ] {
            check_cover(text, &parse(text));
        }
    }
}
