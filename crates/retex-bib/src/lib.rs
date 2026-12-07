//! A part of [retex](https://docs.rs/retex). Programs use the
//! [`retex`](https://docs.rs/retex) crate; the items of this one may
//! change in any release, but for the modules that editors of `.bib`
//! files use ([`syntax`], [`names`], [`latex`] and [`types`]), which
//! change only in a minor release, noted in retex's change log.
//!
//! Bibliography processing for retex: BibTeX ([`bibtex`]) and biber
//! ([`biber`]).
//!
//! BibTeX reads the citations, the style and the databases named in an
//! `.aux` file, runs the `.bst` style's program over the database entries
//! and writes the `.bbl` file that LaTeX reads back. biber reads the
//! `.bcf` control file written by biblatex, processes the data sources it
//! names (sorting, labels, uniqueness, name parsing) and writes biblatex's
//! `.bbl` file (format 3.3).
//!
//! Both run in process: inputs are read through [`FileAccess`], so that
//! the processors also work where no external program can be started (the
//! browser, WASI). Outputs are returned in an [`Output`]; the caller
//! writes them.
//!
//! The differential test harness (`cargo xtask bib`, see `docs/manual/chapters/testing.tex`)
//! compares them with the installed `bibtex` and `biber` programs through
//! the `bibtool` example.
//!
//! For editors of `.bib` files: [`entries`] lists a file's entries;
//! [`syntax`] reads a file into items that cover its text, with the byte
//! range of every part, so that an editor can change a field as a small
//! edit of the text; [`names`] parses name lists; [`latex`] decodes
//! values for display and search and folds them to ASCII for citation
//! keys; [`types`] gives the fields that each entry type requires. This
//! crate writes no `.bib` file.

pub mod biber;
pub mod bibtex;
pub mod collate;
mod files;
pub mod latex;
mod md5;
pub mod names;
pub mod syntax;
pub mod types;

pub use files::{DirFiles, FileAccess, FileKind, MemFiles};

/// An entry of a `.bib` file, as editors show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The entry type, in lower case (`article`).
    pub kind: String,
    /// The citation key.
    pub key: String,
    /// The line of the key (1-based).
    pub line: u32,
    /// The title, author (or editor) and year fields, as written (white
    /// space collapsed, `@string` macros expanded).
    pub title: Option<String>,
    /// See `title`.
    pub author: Option<String>,
    /// See `title` (or the year of `date`).
    pub year: Option<String>,
}

/// The entries of a `.bib` file, read as biber reads them.
pub fn entries(text: &str) -> Vec<Entry> {
    let mut macros = biber::bib::month_macros();
    biber::bib::parse(text, &mut macros)
        .entries
        .into_iter()
        .map(|e| {
            let field = |names: &[&str]| {
                names.iter().find_map(|n| {
                    e.fields
                        .iter()
                        .find(|(k, _)| k == n)
                        .map(|(_, v)| v.clone())
                })
            };
            Entry {
                title: field(&["title"]),
                author: field(&["author", "editor"]),
                year: field(&["year"])
                    .or_else(|| field(&["date"]).map(|d| d.chars().take(4).collect())),
                kind: e.ty,
                key: e.key,
                line: e.line,
            }
        })
        .collect()
}

/// What a run produced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    /// The `.bbl` file, if one was written (a fatal error can stop a run
    /// before it, or leave it incomplete).
    pub bbl: Option<Vec<u8>>,
    /// The log (`.blg` file), bytes as the programs write them (BibTeX
    /// copies its inputs' bytes).
    pub blg: Vec<u8>,
    /// The warnings and errors, also in the log.
    pub diagnostics: Vec<Diagnostic>,
    /// The outcome, as the exit status of the programs reports it.
    pub status: Status,
}

impl Output {
    /// The number of diagnostics of a severity.
    pub fn count(&self, severity: Severity) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    }
}

/// The outcome of a run, from best to worst (BibTeX's history levels;
/// the exit status is [`Status::code`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// No warnings or errors.
    #[default]
    Spotless,
    /// Warnings only.
    Warnings,
    /// Errors that the run recovered from.
    Errors,
    /// An error that stopped the run.
    Fatal,
}

impl Status {
    /// The exit status of BibTeX for this outcome: 0 for no errors
    /// (warnings included), 2 for errors, 3 for a fatal error.
    pub fn code(self) -> i32 {
        match self {
            Status::Spotless | Status::Warnings => 0,
            Status::Errors => 2,
            Status::Fatal => 3,
        }
    }
}

/// Severity of a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Something the user may want to check (a missing field, an
    /// undefined citation).
    Warning,
    /// Something wrong in an input, skipped or repaired.
    Error,
}

/// A warning or an error, with its place in an input when there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Its severity.
    pub severity: Severity,
    /// The message, without the place.
    pub message: String,
    /// The input file name, as it was looked up.
    pub file: Option<String>,
    /// The line number in that file (1-based).
    pub line: Option<u32>,
}

/// Why a run could not produce an [`Output`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The main input (the `.aux` or `.bcf` file) was not found.
    #[error("cannot find {0}")]
    NotFound(String),
    /// The main input is not what it should be (a control file that is
    /// not XML).
    #[error("{0}")]
    Invalid(String),
    /// Something this implementation does not do (yet).
    #[error("not supported yet: {0}")]
    Unsupported(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_codes_order_as_bibtex_history() {
        assert_eq!(Status::Spotless.code(), 0);
        assert_eq!(Status::Warnings.code(), 0);
        assert_eq!(Status::Fatal.code(), 3);
        assert!(Status::Warnings < Status::Errors);
    }
}

#[cfg(test)]
mod entry_tests {
    #[test]
    fn entries_with_lines() {
        let text = "@string{k = \"Knuth\"}\n\n@Book{knuth84,\n  author = k # {, Donald},\n  title = {The {\\TeX}book},\n  date = {1984-01},\n}\n@misc{x, title={X}}\n";
        let e = super::entries(text);
        assert_eq!(e.len(), 2);
        assert_eq!(
            (e[0].kind.as_str(), e[0].key.as_str(), e[0].line),
            ("book", "knuth84", 3)
        );
        assert_eq!(e[0].author.as_deref(), Some("Knuth, Donald"));
        assert_eq!(e[0].title.as_deref(), Some("The {\\TeX}book"));
        assert_eq!(e[0].year.as_deref(), Some("1984"));
        assert_eq!(
            (e[1].key.as_str(), e[1].line, e[1].author.as_deref()),
            ("x", 8, None)
        );
    }
}
