//! biber: biblatex's `.bcf` control file and its data sources processed
//! into biblatex's `.bbl` file (format 3.3, as biber 2.21 writes it for
//! biblatex 3.21).
//!
//! The control file is XML, described by biber's `bcf.rng` schema. Planned
//! first: BibTeX-format data sources in UTF-8, LaTeX decoding of the
//! fields, name parsing and hashes, dates, sorting templates, labels
//! (alphabetic labels, `extradate`, uniqueness), cross-references, sets
//! and the `.bbl` writer. The collation of sort keys (biber uses the
//! Unicode Collation Algorithm with locale tailorings) is an open
//! decision, see `docs/bib.md`.

use crate::{Error, FileAccess, FileKind, Output};

/// Options of a run (the command-line options that change the output;
/// those of the document are in the control file).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Overrides the sorting locale of the control file (`--sortlocale`).
    pub sort_locale: Option<String>,
}

/// Processes `<job>.bcf`.
pub fn run(job: &str, files: &dyn FileAccess, options: &Options) -> Result<Output, Error> {
    let bcf = format!("{job}.bcf");
    if files.read(&bcf, FileKind::Bcf).is_none() {
        return Err(Error::NotFound(bcf));
    }
    let _ = options;
    Err(Error::Unsupported("biber".into()))
}
