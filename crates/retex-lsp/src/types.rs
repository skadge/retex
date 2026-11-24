//! The answers of the server's typed queries ([`Server::completion`],
//! [`Server::hover`], [`Server::definition`] and the others), for hosts
//! that embed the server in process and would otherwise build and parse
//! JSON-RPC messages.
//!
//! These are the crate's own types, not those of an LSP crate, so that
//! such a crate's version changes stay out of retex's API. The JSON
//! handlers of [`Server::handle`] serialise them, so both give the same
//! answers.
//!
//! # Positions
//!
//! A [`Position`]'s `character` counts characters (Unicode scalar
//! values, what [`str::chars`] counts, LSP's `utf-32`) from the start of
//! the line, whatever position encoding an LSP client negotiated with
//! `initialize`. In a document the server has open, the count is in its
//! current text; in another file (a package, a `.bib` file), in the text
//! the build read. A host whose positions count UTF-16 code units or
//! bytes converts them with [`Encoding::chars`] and
//! [`Encoding::units`](crate::text::Encoding::units).
//!
//! [`Server::completion`]: crate::Server::completion
//! [`Server::hover`]: crate::Server::hover
//! [`Server::definition`]: crate::Server::definition
//! [`Server::handle`]: crate::Server::handle
//! [`Encoding::chars`]: crate::text::Encoding::chars

/// A place in a document: a line (from 0) and a character offset in it
/// (from 0, in characters: see the module's documentation).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    /// The line, from 0.
    pub line: u32,
    /// The character offset in the line, from 0.
    pub character: u32,
}

impl Position {
    /// Character `character` of line `line`, both from 0.
    pub const fn new(line: u32, character: u32) -> Position {
        Position { line, character }
    }
}

/// The text between two positions, the end excluded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Range {
    /// The first character.
    pub start: Position,
    /// The position after the last character.
    pub end: Position,
}

impl Range {
    /// The text from `start` to `end`.
    pub const fn new(start: Position, end: Position) -> Range {
        Range { start, end }
    }

    /// Characters `start..end` of line `line`.
    pub(crate) fn on_line(line: u32, start: usize, end: usize) -> Range {
        Range::new(
            Position::new(line, start as u32),
            Position::new(line, end as u32),
        )
    }
}

/// A range in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Location {
    /// The file's URI, spelt as the client spelt it if it named the file.
    pub uri: String,
    /// The text in it.
    pub range: Range,
}

impl Location {
    /// `range` in the file `uri`.
    pub fn new(uri: impl Into<String>, range: Range) -> Location {
        Location {
            uri: uri.into(),
            range,
        }
    }
}

/// A change of a document's text: `range` replaced by `new_text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    /// The text replaced (empty to insert).
    pub range: Range,
    /// The text that replaces it.
    pub new_text: String,
}

impl TextEdit {
    /// `range` replaced by `new_text`.
    pub fn new(range: Range, new_text: impl Into<String>) -> TextEdit {
        TextEdit {
            range,
            new_text: new_text.into(),
        }
    }
}

/// What a completion inserts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CompletionKind {
    /// A macro (`\textbf`).
    Macro,
    /// Another command: a primitive, a register, a character.
    Command,
    /// An environment's name, after `\begin{` or `\end{`.
    Environment,
    /// A label, in the argument of `\ref` and the commands like it.
    Label,
    /// A key of the bibliography, in the argument of a `\cite` command.
    Citation,
}

/// A completion: what the text before the cursor may be completed to.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompletionItem {
    /// What a list of completions shows (`\textbf`, `sec:intro`).
    pub label: String,
    /// What it is.
    pub kind: CompletionKind,
    /// A line shown beside the label: a command's arguments
    /// (`\textbf{…}`), a label's number and title, an entry's author,
    /// year and title.
    pub detail: String,
    /// A longer description, in Markdown (a command's definition).
    pub documentation: Option<String>,
    /// The text that the typed characters are matched against, if not
    /// the label (a command's name without its backslash).
    pub filter_text: Option<String>,
    /// The text that replaces `range`.
    pub insert_text: String,
    /// Whether `insert_text` is an LSP snippet, with tab stops `$1`,
    /// `$2` in the arguments. The server gives snippets only to a client
    /// that said in `initialize` that it takes them
    /// (`completionItem.snippetSupport`).
    pub snippet: bool,
    /// The text that `insert_text` replaces: what has been typed of the
    /// name, up to the position of the request.
    pub range: Range,
}

/// What [`Server::hover`](crate::Server::hover) says about a command, a
/// label or a citation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Hover {
    /// The description, in Markdown.
    pub markdown: String,
    /// The text described: the command's name with its backslash, or
    /// the label or key.
    pub range: Option<Range>,
}

/// What a [`DocumentSymbol`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SymbolKind {
    /// A sectioning command (`\chapter`, `\section`, `\paragraph`).
    Section,
}

/// An entry of a document's outline.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DocumentSymbol {
    /// The title (`Introduction`).
    pub name: String,
    /// The command (`\section`).
    pub detail: String,
    /// What it is.
    pub kind: SymbolKind,
    /// The lines it spans: from its command to the line before the next
    /// entry of the same or a higher level (character 0 of each).
    pub range: Range,
    /// The title in the command's argument.
    pub selection_range: Range,
    /// The entries of lower levels it contains.
    pub children: Vec<DocumentSymbol>,
}

/// How serious a [`Diagnostic`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Severity {
    /// An error of the build.
    Error,
    /// A warning of the build.
    Warning,
    /// A hint about the source (the lint, `retex_lsp::lint`, or a build's
    /// `hint` records).
    Hint,
    /// What the document wrote (`\typeout`, `\show`).
    Note,
}

/// A change that fixes a [`Diagnostic`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Fix {
    /// What it does, for a menu: the title retex gave it (`Use \textbf`),
    /// else `Change to “…”` or `Remove it`.
    pub title: String,
    /// The change: on the diagnostic's line, or on another line (a
    /// `\usepackage` added to the preamble).
    pub edit: TextEdit,
    /// The document of the change when it is not the diagnostic's (the
    /// main file, for a package that a chapter's command needs), as the
    /// client spells its URI.
    pub uri: Option<String>,
}

/// A diagnostic of a document: what the server publishes for it with
/// `textDocument/publishDiagnostics`, in parts.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Diagnostic {
    /// The text it is about, or its whole line (see `spanned`). Lines
    /// follow the edits since the build.
    pub range: Range,
    /// How serious it is.
    pub severity: Severity,
    /// Who reports it (`LaTeX`, `Package hyperref`); `None` for the
    /// engine or the lint.
    pub origin: Option<String>,
    /// The message, on one line.
    pub message: String,
    /// Explanations of the cause.
    pub notes: Vec<String>,
    /// Help, one item per suggestion.
    pub help: Vec<String>,
    /// The changes that would fix it, the likeliest first; none once its
    /// line has been edited since the build.
    pub fixes: Vec<Fix>,
    /// Whether the build gave its line (else it is on the file's first).
    pub placed: bool,
    /// Whether `range` is the text it is about, not its whole line.
    pub spanned: bool,
}

/// What a [`CodeAction`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CodeActionKind {
    /// One fix of one diagnostic (LSP's `quickfix`).
    QuickFix,
    /// The first fix of every hint of the document, one per line (LSP's
    /// `source.fixAll`).
    FixAll,
}

/// A change of a document that the host may apply.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CodeAction {
    /// What it does, for a menu.
    pub title: String,
    /// What kind of action it is.
    pub kind: CodeActionKind,
    /// The changes, in the document of the request, in the order of its
    /// lines.
    pub edits: Vec<TextEdit>,
    /// Changes of other documents (their URI as the client spells it): a
    /// `\usepackage` added to the main file for a command of a chapter.
    pub elsewhere: Vec<(String, TextEdit)>,
    /// The diagnostic a quick fix fixes.
    pub diagnostic: Option<Diagnostic>,
    /// Whether it is the diagnostic's likeliest fix.
    pub preferred: bool,
}
