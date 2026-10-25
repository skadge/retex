//! BibTeX: an `.aux` file's citations, formatted by a `.bst` style from
//! `.bib` databases into a `.bbl` file.
//!
//! The target is BibTeX 0.99d as TeX Live ships it, byte for byte on the
//! `.bbl` file: bytes, not characters (UTF-8 input goes through unchanged
//! but is measured and cut as bytes), lines wrapped at 79 columns, a
//! stable sort on the bytes of `sort.key$`. The log keeps BibTeX's
//! warnings and error messages; its statistics are not reproduced.

use crate::{Error, FileAccess, FileKind, Output};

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
    if files.read(&aux, FileKind::Aux).is_none() {
        return Err(Error::NotFound(aux));
    }
    let _ = options;
    Err(Error::Unsupported("BibTeX".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemFiles;

    #[test]
    fn missing_aux_is_reported() {
        let files = MemFiles::new();
        assert_eq!(
            run("doc", &files, &Options::default()),
            Err(Error::NotFound("doc.aux".into()))
        );
    }
}
