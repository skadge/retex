//! The list file of a bundle (`docs/design/bundles.md`, section 6): the
//! directives of the browser's `web/tree.txt` and three more.
//!
//! | directive | meaning |
//! |---|---|
//! | `doc PATTERN` | documents typeset with `-recorder` (a pattern relative to the list's directory) |
//! | `class NAME…`, `package NAME…` | a document loading each class or package alone |
//! | `dir PATH`, `read PATH` | the packages with run-time files under `texmf-dist/PATH` |
//! | `tlpkg NAME…` | TeX Live packages by name |
//! | `exclude PATTERN…` | run-time files left out: a directory (`fonts/afm/`) or a suffix (`*.pfm`) |
//! | `include FILE` | the lines of another list (relative to this one) |
//! | `font PATH`, `examples FILE`, `blank`, `templates` | used by the browser's tree; a bundle ignores them |
//!
//! Lines are trimmed; empty lines and lines starting with `#` are
//! comments. Any other directive is an error, so that a line retex does
//! not know never shrinks a bundle without notice.

use std::path::{Path, PathBuf};

/// A list, with its includes read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct List {
    /// The `doc` patterns, made absolute from their list's directory.
    pub docs: Vec<PathBuf>,
    /// The `class` names.
    pub classes: Vec<String>,
    /// The `package` names.
    pub packages: Vec<String>,
    /// The `dir` and `read` paths, relative to `texmf-dist`.
    pub dirs: Vec<String>,
    /// The `tlpkg` names.
    pub tlpkgs: Vec<String>,
    /// The `exclude` patterns.
    pub exclude: Vec<String>,
    /// The lines a bundle ignores, with where they are.
    pub ignored: Vec<String>,
}

/// Reads the list at `path` and the lists it includes.
pub fn read(path: &Path) -> Result<List, String> {
    let mut list = List::default();
    read_into(path, &mut list, &mut Vec::new())?;
    Ok(list)
}

fn read_into(path: &Path, list: &mut List, seen: &mut Vec<PathBuf>) -> Result<(), String> {
    let canonical = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if seen.contains(&canonical) {
        return Err(format!("{}: included twice", path.display()));
    }
    seen.push(canonical);
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = || format!("{}:{}", path.display(), n + 1);
        let (directive, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let words: Vec<String> = rest.split_whitespace().map(str::to_owned).collect();
        let one = || -> Result<String, String> {
            match words.as_slice() {
                [w] => Ok(w.clone()),
                _ => Err(format!("{}: `{directive}` takes one argument", at())),
            }
        };
        let some = || -> Result<Vec<String>, String> {
            if words.is_empty() {
                Err(format!("{}: `{directive}` takes names", at()))
            } else {
                Ok(words.clone())
            }
        };
        match directive {
            "doc" => list.docs.push(dir.join(one()?)),
            "class" => list.classes.extend(some()?),
            "package" => list.packages.extend(some()?),
            "dir" | "read" => {
                let d = one()?;
                list.dirs.push(d.trim_matches('/').to_owned());
            }
            "tlpkg" => list.tlpkgs.extend(some()?),
            "exclude" => {
                for p in some()? {
                    check_pattern(&p).map_err(|e| format!("{}: {e}", at()))?;
                    list.exclude.push(p);
                }
            }
            "include" => read_into(&dir.join(one()?), list, seen)?,
            "font" | "examples" | "blank" | "templates" => {
                list.ignored.push(format!("{}: {line}", at()));
            }
            _ => return Err(format!("{}: unknown directive `{directive}`", at())),
        }
    }
    Ok(())
}

/// Whether `p` is a pattern `exclude` takes: a directory ending in `/`
/// or `*.SUFFIX`.
fn check_pattern(p: &str) -> Result<(), String> {
    if let Some(s) = p.strip_prefix('*') {
        if s.is_empty() || s.contains(['*', '/']) {
            return Err(format!("`{p}`: a suffix pattern is `*.ext`"));
        }
        return Ok(());
    }
    if !p.ends_with('/') || p.contains('*') || p.starts_with('/') {
        return Err(format!(
            "`{p}`: an exclusion is a directory under texmf-dist ending in `/`, or `*.ext`"
        ));
    }
    Ok(())
}

/// Whether the run-time file `path` (`texmf-dist/...`) is left out by
/// `patterns`.
pub fn excluded(path: &str, patterns: &[String]) -> bool {
    let rel = path.strip_prefix("texmf-dist/").unwrap_or(path);
    patterns.iter().any(|p| match p.strip_prefix('*') {
        Some(suffix) => rel.ends_with(suffix),
        None => rel.starts_with(p.as_str()),
    })
}

/// The document that loads the class (`class`) or package `name` alone,
/// as the browser's tree writes it (`xtask/src/wasm/tree.rs`).
pub fn test_document(name: &str, class: bool) -> String {
    if class {
        format!(
            "\\documentclass{{{name}}}\n\\begin{{document}}\n\\title{{Title}}\\author{{Author}}\n\
             \\maketitle\n\\section{{Section}}\nText, $x^2$, \\textbf{{bold}}, \\emph{{emphasis}}.\n\
             \\end{{document}}\n"
        )
    } else {
        format!(
            "\\documentclass{{article}}\n\\usepackage{{{name}}}\n\\begin{{document}}\n\
             Text, $x^2$, \\textbf{{bold}}, \\emph{{emphasis}}.\n\\end{{document}}\n"
        )
    }
}

/// The documents a `doc` pattern names: a file, or `*` in the last
/// component (`core/*.tex`), sorted.
pub fn expand(pattern: &Path) -> Result<Vec<PathBuf>, String> {
    let name = pattern
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some((pre, post)) = name.split_once('*') else {
        return if pattern.is_file() {
            Ok(vec![pattern.to_path_buf()])
        } else {
            Err(format!("{}: no such document", pattern.display()))
        };
    };
    let dir = pattern.parent().unwrap_or(Path::new("."));
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .is_some_and(|n| {
                        n.len() >= pre.len() + post.len() && n.starts_with(pre) && n.ends_with(post)
                    })
        })
        .collect();
    out.sort();
    if out.is_empty() {
        return Err(format!("{}: no document matches", pattern.display()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_includes() {
        let d = std::env::temp_dir().join(format!("retex-bundle-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("core")).unwrap();
        std::fs::write(d.join("core/a.tex"), "").unwrap();
        std::fs::write(d.join("core/b.tex"), "").unwrap();
        std::fs::write(
            d.join("core.txt"),
            "# core\ndoc core/*.tex\ntlpkg bibtex hyphen-english\nexclude fonts/afm/ *.pfm\n\
             class article\n",
        )
        .unwrap();
        std::fs::write(
            d.join("papers.txt"),
            "include core.txt\npackage tikz amsmath\ndir bibtex/bst/ieeetran\nfont /x.ttf\n",
        )
        .unwrap();
        let l = read(&d.join("papers.txt")).unwrap();
        assert_eq!(l.tlpkgs, ["bibtex", "hyphen-english"]);
        assert_eq!(l.exclude, ["fonts/afm/", "*.pfm"]);
        assert_eq!(l.classes, ["article"]);
        assert_eq!(l.packages, ["tikz", "amsmath"]);
        assert_eq!(l.dirs, ["bibtex/bst/ieeetran"]);
        assert_eq!(l.ignored.len(), 1);
        let docs = expand(&l.docs[0]).unwrap();
        assert_eq!(docs, [d.join("core/a.tex"), d.join("core/b.tex")]);
        std::fs::write(d.join("bad.txt"), "sty x\n").unwrap();
        let e = read(&d.join("bad.txt")).unwrap_err();
        assert!(e.contains("unknown directive `sty`"), "{e}");
        std::fs::write(d.join("bad.txt"), "exclude fonts/afm\n").unwrap();
        assert!(read(&d.join("bad.txt")).is_err());
        std::fs::write(d.join("loop.txt"), "include loop.txt\n").unwrap();
        assert!(read(&d.join("loop.txt")).unwrap_err().contains("twice"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn exclusions() {
        let p = ["fonts/afm/".to_owned(), "*.pfm".to_owned()];
        assert!(excluded("texmf-dist/fonts/afm/public/lm/lmb10.afm", &p));
        assert!(excluded("texmf-dist/fonts/type1/public/lm/lmr10.pfm", &p));
        assert!(!excluded("texmf-dist/fonts/type1/public/lm/lmr10.pfb", &p));
    }
}
