//! `ls-R` filename databases and on-disk directory expansion.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One parsed `ls-R` database.
#[derive(Debug)]
pub struct LsR {
    /// The tree root, without trailing slash.
    root: String,
    /// Directories, as absolute paths with a trailing slash.
    dirs: Vec<String>,
    /// File name → indices into `dirs`, in database order.
    files: HashMap<String, Vec<u32>>,
}

impl LsR {
    /// Parses the content of the `ls-R` file at the root of `root`.
    pub fn parse(root: &str, bytes: &[u8]) -> LsR {
        let text = String::from_utf8_lossy(bytes);
        let mut db = LsR {
            root: root.to_owned(),
            dirs: Vec::new(),
            files: HashMap::new(),
        };
        let mut current: Option<u32> = None;
        for line in text.lines() {
            if line.is_empty() || line.starts_with('%') {
                continue;
            }
            if let Some(dir) = line.strip_suffix(':') {
                // Directory lines are relative to the root (`./…`) or
                // absolute. Hidden directories are skipped, as in kpathsea.
                let rel = dir.strip_prefix("./").unwrap_or(dir);
                let abs = if dir.starts_with('/') {
                    dir.trim_end_matches('/').to_owned()
                } else if rel == "." || rel.is_empty() {
                    root.to_owned()
                } else {
                    format!("{root}/{}", rel.trim_end_matches('/'))
                };
                let hidden = rel.split('/').any(|c| c.starts_with('.') && c != ".");
                current = if hidden {
                    None
                } else {
                    db.dirs.push(format!("{abs}/"));
                    Some((db.dirs.len() - 1) as u32)
                };
                continue;
            }
            if let Some(idx) = current {
                if line == "." || line == ".." {
                    continue;
                }
                db.files.entry(line.to_owned()).or_default().push(idx);
            }
        }
        db
    }

    /// Whether this database is responsible for path element `elt`.
    pub fn covers(&self, elt: &str) -> bool {
        elt.starts_with(&self.root)
            && matches!(elt.as_bytes().get(self.root.len()), None | Some(b'/'))
    }

    /// Finds `name` (which may contain directory components) in a directory
    /// matching the path element `elt`.
    pub fn lookup(&self, name: &str, elt: &str) -> Option<PathBuf> {
        let (subdir, base) = match name.rfind('/') {
            Some(i) => (&name[..=i], &name[i + 1..]),
            None => ("", name),
        };
        let dirs = self.files.get(base)?;
        dirs.iter()
            .map(|&i| self.dirs[i as usize].as_str())
            .find(|dir| {
                dir.strip_suffix(subdir)
                    .is_some_and(|parent| elt_matches(elt, parent))
            })
            .map(|dir| PathBuf::from(format!("{dir}{base}")))
    }
}

/// Whether directory `dir` (absolute, with trailing slash) matches the
/// path element `elt`, where `//` stands for any sequence of directories.
pub fn elt_matches(elt: &str, dir: &str) -> bool {
    let elt = if elt.ends_with('/') {
        elt.to_owned()
    } else {
        format!("{elt}/")
    };
    match_parts(&elt, dir)
}

fn match_parts(pattern: &str, dir: &str) -> bool {
    match pattern.find("//") {
        None => pattern == dir,
        Some(i) => {
            // Literal prefix up to and including the first slash of `//`.
            let prefix = &pattern[..=i];
            let rest = &pattern[i + 2..];
            let Some(tail) = dir.strip_prefix(prefix) else {
                return false;
            };
            if rest.is_empty() {
                return true;
            }
            // Try every directory boundary in `tail` as the start of `rest`.
            let mut start = 0;
            loop {
                if match_parts(&format!("/{rest}"), &format!("/{}", &tail[start..])) {
                    return true;
                }
                match tail[start..].find('/') {
                    Some(j) => start += j + 1,
                    None => return false,
                }
            }
        }
    }
}

/// Cache of on-disk directory expansions for path elements not covered by a
/// database.
#[derive(Debug, Default)]
pub struct DirCache {
    expanded: HashMap<String, Vec<String>>,
}

impl DirCache {
    /// The directories that path element `elt` stands for, in search order.
    pub fn expand(&mut self, elt: &str) -> Vec<String> {
        if let Some(v) = self.expanded.get(elt) {
            return v.clone();
        }
        let mut out = Vec::new();
        expand_elt(elt, &mut out);
        self.expanded.insert(elt.to_owned(), out.clone());
        out
    }
}

fn expand_elt(elt: &str, out: &mut Vec<String>) {
    match elt.find("//") {
        None => {
            if Path::new(elt).is_dir() {
                out.push(elt.to_owned());
            }
        }
        Some(i) => {
            let base = &elt[..i];
            let base = if base.is_empty() { "/" } else { base };
            let rest = &elt[i + 2..];
            let mut subdirs = Vec::new();
            collect_subdirs(Path::new(base), &mut subdirs);
            for dir in subdirs {
                if rest.is_empty() {
                    out.push(dir);
                } else {
                    expand_elt(&format!("{dir}/{rest}"), out);
                }
            }
        }
    }
}

/// Collects `dir` and all its subdirectories, depth first, in name order.
fn collect_subdirs(dir: &Path, out: &mut Vec<String>) {
    if !dir.is_dir() {
        return;
    }
    out.push(dir.to_string_lossy().into_owned());
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    children.sort();
    for child in children {
        collect_subdirs(&child, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_matching() {
        assert!(elt_matches("/t/tex//", "/t/tex/latex/base/"));
        assert!(elt_matches("/t/tex//", "/t/tex/"));
        assert!(!elt_matches("/t/tex/", "/t/tex/latex/"));
        assert!(elt_matches("/t/tex/", "/t/tex/"));
        assert!(elt_matches("/t//base/", "/t/a/b/base/"));
        assert!(!elt_matches("/t//base/", "/t/a/b/based/"));
        assert!(!elt_matches("/t/tex//", "/t/texmf/"));
    }

    #[test]
    fn lsr_lookup() {
        let db = LsR::parse(
            "/r",
            b"% ls-R\n./:\ntex\n\n./tex/latex/base:\narticle.cls\n\n./tex/.git:\narticle.cls\n",
        );
        assert!(db.covers("/r/tex//"));
        assert!(!db.covers("/rx/tex//"));
        assert_eq!(
            db.lookup("article.cls", "/r/tex//"),
            Some(PathBuf::from("/r/tex/latex/base/article.cls"))
        );
        assert_eq!(
            db.lookup("base/article.cls", "/r/tex//"),
            Some(PathBuf::from("/r/tex/latex/base/article.cls"))
        );
        assert_eq!(db.lookup("article.cls", "/r/fonts//"), None);
    }
}
