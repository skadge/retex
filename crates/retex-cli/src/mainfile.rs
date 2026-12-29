//! Checks of the document named on the command line, before compiling
//! it (default mode only): that it exists, and that it looks like TeX.

use std::path::{Path, PathBuf};

use retex_engine::diag::{Diagnostic, Severity};

/// Extensions of files that are certainly not TeX documents, with what
/// they are.
const NOT_TEX: &[(&str, &str)] = &[
    ("md", "Markdown"),
    ("markdown", "Markdown"),
    ("rst", "reStructuredText"),
    ("org", "Org"),
    ("adoc", "AsciiDoc"),
    ("html", "HTML"),
    ("htm", "HTML"),
    ("epub", "EPUB"),
    ("pdf", "PDF"),
    ("docx", "Word"),
    ("doc", "Word"),
    ("odt", "OpenDocument"),
    ("odp", "OpenDocument"),
    ("png", "PNG image"),
    ("jpg", "JPEG image"),
    ("jpeg", "JPEG image"),
    ("svg", "SVG image"),
    ("bib", "BibTeX database"),
    ("aux", "auxiliary"),
    ("log", "log"),
];

/// The problem with `name`, the first argument, as a diagnostic; `None`
/// if it can be compiled.
pub fn check(name: &str, kpse: impl FnOnce(&str) -> Option<PathBuf>) -> Option<Diagnostic> {
    let found = [PathBuf::from(name), PathBuf::from(format!("{name}.tex"))]
        .into_iter()
        .find(|p| p.is_file());
    let Some(path) = found.or_else(|| kpse(name)) else {
        return Some(missing(name));
    };
    not_tex(&path)
}

/// The diagnostic for a document that cannot be found.
fn missing(name: &str) -> Diagnostic {
    let mut d = Diagnostic::new(Severity::Error, format!("file `{name}' not found"));
    crate::category::set(&mut d, crate::Category::Files);
    let tried = if Path::new(name).extension().is_some() {
        format!("{name} and {name}.tex")
    } else {
        format!("{name}.tex and {name}")
    };
    d.notes.push(format!(
        "retex looked for {tried} in the current directory and in TeX's input paths"
    ));
    if let Some(similar) = similar(name) {
        d.help.push(format!("did you mean {similar}?"));
    } else {
        d.help
            .push("check the name and the directory you run retex in".into());
    }
    d
}

/// Extensions of TeX sources.
const TEX: &[&str] = &[
    "", "tex", "ltx", "latex", "dtx", "ins", "drv", "lvt", "pvt", "ini",
];

/// Commands that start a line of a TeX document (in some file of it).
const STARTS: &[&str] = &[
    "\\documentclass",
    "\\documentstyle",
    "\\begin{document}",
    "\\input",
    "\\include",
    "\\bye",
    "\\relax",
    "\\def",
    "\\catcode",
    "\\usepackage",
    "\\RequirePackage",
    "\\directlua",
];

/// Why the file at `path` is not a TeX document, if it is not one: a
/// binary file or a file of a known other format; with another extension
/// than TeX's, a file in which no line starts with a TeX command; with
/// TeX's, a file without any command.
fn not_tex(path: &Path) -> Option<Diagnostic> {
    let data = std::fs::read(path).ok()?;
    let head = &data[..data.len().min(8192)];
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let kind = NOT_TEX.iter().find(|(e, _)| *e == ext).map(|(_, k)| *k);
    let text = String::from_utf8_lossy(&data);
    let what = if head.contains(&0) {
        kind.map_or("a binary file".to_string(), |k| format!("a {k} file"))
    } else if let Some(k) = kind {
        format!("a {k} file")
    } else if TEX.contains(&ext.as_str()) {
        if data.is_empty() || text.contains('\\') {
            return None;
        }
        "text without any TeX command".to_string()
    } else {
        let starts = text
            .lines()
            .any(|l| STARTS.iter().any(|c| l.trim_start().starts_with(c)));
        if starts {
            return None;
        }
        format!("a .{ext} file in which no line starts with a TeX command")
    };
    let name = path.to_string_lossy();
    let mut d = Diagnostic::new(
        Severity::Error,
        format!("`{name}' does not look like a TeX document"),
    );
    d.notes.push(format!("it seems to be {what}"));
    if kind == Some("Markdown") {
        d.help.push(format!(
            "convert it to LaTeX first, for example with pandoc: pandoc --standalone {name} -o {}.tex",
            path.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default()
        ));
    } else {
        d.help
            .push("give retex the .tex file of the document".into());
    }
    Some(d)
}

/// A `.tex` file in the directory of `name` whose name differs from it by
/// at most two edits.
fn similar(name: &str) -> Option<String> {
    let p = Path::new(name);
    let dir = p
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stem = p.file_stem()?.to_string_lossy().into_owned();
    let mut best: Option<(usize, String)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let f = PathBuf::from(e.file_name());
        if f.extension().is_none_or(|x| x != "tex") {
            continue;
        }
        let s = f.file_stem()?.to_string_lossy().into_owned();
        let d = distance(&stem, &s);
        if d <= 2 && best.as_ref().is_none_or(|(b, _)| d < *b) {
            // As the user would type it: without `./`, with `/`.
            let dir = dir.to_string_lossy();
            let file = f.to_string_lossy();
            let shown = if dir == "." {
                file.into_owned()
            } else {
                format!("{}/{file}", dir.trim_end_matches(['/', '\\']))
            };
            best = Some((d, shown));
        }
    }
    best.map(|(_, s)| s)
}

/// The Levenshtein distance between `a` and `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance() {
        assert_eq!(distance("paper", "paper"), 0);
        assert_eq!(distance("papr", "paper"), 1);
        assert_eq!(distance("thesis", "theses"), 1);
        assert_eq!(distance("abc", "xyz"), 3);
    }
}
