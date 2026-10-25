//! Access to input files: the `.aux`/`.bcf` file, styles, databases.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// The kind of an input, which decides where it is looked for (the
/// kpathsea formats `bst` and `bib` for styles and databases).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// An `.aux` file (the main one or one it includes with `\@input`).
    Aux,
    /// A BibTeX style.
    Bst,
    /// A database (`.bib`, or biber's other data source formats).
    Bib,
    /// biblatex's control file.
    Bcf,
    /// Anything else (a biber configuration file, a data model).
    Other,
}

/// Reads input files by the name a document gives them.
///
/// `name` is as written in the input, with the extension already added
/// where the programs add one (`plain.bst`, `refs.bib`); an implementation
/// looks it up as kpathsea would for `kind` (the current directory first).
pub trait FileAccess {
    /// The contents of the file, and the name under which it was found
    /// (for the log), or `None` if there is no such file.
    fn read(&self, name: &str, kind: FileKind) -> Option<(String, Vec<u8>)>;
}

/// Files in memory, by name (tests, the browser).
#[derive(Debug, Clone, Default)]
pub struct MemFiles {
    files: BTreeMap<String, Vec<u8>>,
}

impl MemFiles {
    /// No files.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds (or replaces) a file.
    pub fn insert(&mut self, name: impl Into<String>, contents: impl Into<Vec<u8>>) {
        self.files.insert(name.into(), contents.into());
    }
}

impl FileAccess for MemFiles {
    fn read(&self, name: &str, _kind: FileKind) -> Option<(String, Vec<u8>)> {
        self.files.get(name).map(|c| (name.to_owned(), c.clone()))
    }
}

/// Files in directories, searched in order whatever their kind (a run's
/// directory, then directories of styles and databases). As kpathsea
/// does, a name not found as it is is looked for without regard to case.
#[derive(Debug, Clone, Default)]
pub struct DirFiles {
    dirs: Vec<PathBuf>,
}

impl DirFiles {
    /// Searches the given directories in order.
    pub fn new(dirs: impl IntoIterator<Item = impl Into<PathBuf>>) -> Self {
        DirFiles {
            dirs: dirs.into_iter().map(Into::into).collect(),
        }
    }
}

impl FileAccess for DirFiles {
    fn read(&self, name: &str, _kind: FileKind) -> Option<(String, Vec<u8>)> {
        let exact = self.dirs.iter().find_map(|d| {
            let path = d.join(name);
            let bytes = std::fs::read(&path).ok()?;
            Some((path.to_string_lossy().into_owned(), bytes))
        });
        exact.or_else(|| {
            let (sub, base) = match name.rsplit_once('/') {
                Some((s, b)) => (Some(s), b),
                None => (None, name),
            };
            self.dirs.iter().find_map(|d| {
                let dir = sub.map_or_else(|| d.clone(), |s| d.join(s));
                std::fs::read_dir(&dir).ok()?.flatten().find_map(|e| {
                    let n = e.file_name();
                    if !n.to_str()?.eq_ignore_ascii_case(base) {
                        return None;
                    }
                    let bytes = std::fs::read(e.path()).ok()?;
                    Some((e.path().to_string_lossy().into_owned(), bytes))
                })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_files_by_name() {
        let mut files = MemFiles::new();
        files.insert("a.bib", "@misc{x}");
        assert_eq!(
            files.read("a.bib", FileKind::Bib),
            Some(("a.bib".to_owned(), b"@misc{x}".to_vec()))
        );
        assert_eq!(files.read("b.bib", FileKind::Bib), None);
    }
}
