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
//! The processors are not implemented yet: both return
//! [`Error::Unsupported`]. The differential test harness (`cargo xtask
//! bib`, see `docs/bib.md`) compares them with the installed `bibtex` and
//! `biber` programs through the `bibtool` example.

pub mod biber;
pub mod bibtex;
pub mod collate;
mod files;
mod md5;

pub use files::{DirFiles, FileAccess, FileKind, MemFiles};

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
