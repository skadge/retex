//! Access to input files: the `.idx` files, the style, the document's log.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// The kind of an input, which decides where it is looked for (kpathsea's
/// `ist` format for styles, the current directory for the rest).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// An input file of index entries (`.idx`, or a glossary's `.glo`).
    Idx,
    /// A style file (`.ist`, or the default `.mst` of the input).
    Ist,
    /// The document's log, read for `-p any`, `odd` and `even`.
    Log,
}

/// Reads input files by the name the command line gives them.
///
/// `name` is as given, with the extension already added where makeindex
/// adds one (`job.idx`); an implementation looks it up as makeindex would
/// for `kind`: styles through kpathsea (the current directory first), the
/// others in the current directory.
pub trait FileAccess {
    /// The contents of the file, and the name under which it was found
    /// (makeindex shows a style's path in its transcript), or `None` if
    /// there is no such file.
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
/// directory, then directories of styles). A style found in a directory
/// is named by its path (`./gind.ist` in the current directory), as
/// kpathsea names it.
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
    fn read(&self, name: &str, kind: FileKind) -> Option<(String, Vec<u8>)> {
        let dirs: &[PathBuf] = if kind == FileKind::Ist || std::path::Path::new(name).is_absolute()
        {
            &self.dirs
        } else {
            &self.dirs[..self.dirs.len().min(1)]
        };
        dirs.iter().find_map(|d| {
            let path = d.join(name);
            let bytes = std::fs::read(&path).ok()?;
            let shown = if kind == FileKind::Ist {
                path.to_string_lossy().into_owned()
            } else {
                name.to_owned()
            };
            Some((shown, bytes))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_files_by_name() {
        let mut files = MemFiles::new();
        files.insert("a.idx", "\\indexentry{a}{1}");
        assert_eq!(
            files.read("a.idx", FileKind::Idx),
            Some(("a.idx".to_owned(), b"\\indexentry{a}{1}".to_vec()))
        );
        assert_eq!(files.read("b.idx", FileKind::Idx), None);
    }
}
