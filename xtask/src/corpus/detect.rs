//! Finding the main file of an unpacked source and tagging it.
//!
//! The main file is a `.tex` file that has both `\documentclass` (or
//! `\documentstyle`) and `\begin{document}` outside comments. arXiv's
//! `00README.json` (`"usage": "toplevel"`) or `00README.XXX`
//! (`FILE toplevelfile`) names it when there are several. Otherwise files
//! nearer the root win, then the usual names (`main`, `ms`, `paper`, ...),
//! then the larger file.
//!
//! Tags are derived from the sources: the document class, notable packages
//! (`\usepackage` and `\RequirePackage`), heavy TikZ use, expl3 code, a
//! shipped bibliography (`bbl`) and many figures.

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

/// Packages worth a tag of their own (tag = package name).
const NOTABLE_PACKAGES: &[&str] = &[
    "tikz",
    "pgfplots",
    "tikz-cd",
    "circuitikz",
    "forest",
    "pstricks",
    "xy",
    "biblatex",
    "natbib",
    "fontspec",
    "unicode-math",
    "polyglossia",
    "babel",
    "microtype",
    "siunitx",
    "tcolorbox",
    "listings",
    "minted",
    "algorithm2e",
    "algorithmicx",
    "cleveref",
    "mhchem",
    "chemfig",
    "physics",
    "pgfgantt",
    "tabularray",
    "subcaption",
    "subfig",
    "hyperref",
    "xcolor",
    "mathtools",
    "amsthm",
    "thmtools",
    "tocloft",
    "imakeidx",
    "makeidx",
    "glossaries",
];

/// Removes `%` comments (an unescaped `%` to the end of the line).
pub fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let bytes = line.as_bytes();
        let mut end = bytes.len();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 1,
                b'%' => {
                    end = i;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        out.push_str(&line[..end.min(line.len())]);
        out.push('\n');
    }
    out
}

fn read_lossy(path: &Path) -> String {
    fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// Files below `dir` (relative paths, sorted), hidden entries skipped.
pub fn list_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => walk(root, &p, out),
                Ok(t) if t.is_file() => {
                    if let Ok(rel) = p.strip_prefix(root) {
                        out.push(rel.to_path_buf());
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The main file named by arXiv's `00README.json` or `00README.XXX`.
fn readme_toplevel(dir: &Path) -> Option<String> {
    let json = read_lossy(&dir.join("00README.json"));
    if !json.is_empty()
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&json)
        && let Some(sources) = v.get("sources").and_then(|s| s.as_array())
    {
        for s in sources {
            if s.get("usage").and_then(|u| u.as_str()) == Some("toplevel")
                && let Some(f) = s.get("filename").and_then(|f| f.as_str())
            {
                return Some(f.to_string());
            }
        }
    }
    let xxx = read_lossy(&dir.join("00README.XXX"));
    xxx.lines().find_map(|l| {
        let mut w = l.split_whitespace();
        let (f, kind) = (w.next()?, w.next()?);
        (kind == "toplevelfile").then(|| f.to_string())
    })
}

/// Candidate main files, best first.
pub fn find_main(dir: &Path) -> Vec<String> {
    if let Some(f) = readme_toplevel(dir)
        && dir.join(&f).is_file()
    {
        return vec![f];
    }
    let class = Regex::new(r"\\document(class|style)\s*(\[[^\]]*\])?\s*\{").expect("valid regex");
    let mut found: Vec<(usize, usize, u64, String)> = Vec::new();
    for rel in list_files(dir) {
        if !has_ext(&rel, &["tex", "ltx", "dtx"]) {
            continue;
        }
        let text = strip_comments(&read_lossy(&dir.join(&rel)));
        if !class.is_match(&text) || !text.contains("\\begin{document}") {
            continue;
        }
        let depth = rel.components().count();
        let stem = rel
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let usual = [
            "main",
            "ms",
            "paper",
            "article",
            "manuscript",
            "thesis",
            "root",
        ]
        .iter()
        .position(|n| *n == stem)
        .unwrap_or(99);
        let size = fs::metadata(dir.join(&rel)).map(|m| m.len()).unwrap_or(0);
        found.push((
            depth,
            usual,
            u64::MAX - size,
            rel.to_string_lossy().replace('\\', "/"),
        ));
    }
    found.sort();
    found.into_iter().map(|f| f.3).collect()
}

/// Tags of a source tree with main file `main`.
pub fn detect_tags(dir: &Path, main: &str) -> Vec<String> {
    let files = list_files(dir);
    let mut tags = Vec::new();
    let main_text = strip_comments(&read_lossy(&dir.join(main)));
    let class = Regex::new(r"\\document(?:class|style)\s*(?:\[[^\]]*\])?\s*\{\s*([^}\s]+)\s*\}")
        .expect("valid regex");
    if let Some(c) = class.captures(&main_text) {
        tags.push(c[1].to_lowercase());
    }
    // All TeX sources of the tree (the document's own packages too).
    let mut text = String::new();
    for f in files
        .iter()
        .filter(|f| has_ext(f, &["tex", "ltx", "sty", "cls", "dtx"]))
    {
        text.push_str(&strip_comments(&read_lossy(&dir.join(f))));
    }
    let uses = Regex::new(r"\\(?:usepackage|RequirePackage)\s*(?:\[[^\]]*\])?\s*\{([^}]*)\}")
        .expect("valid regex");
    let mut packages: Vec<String> = Vec::new();
    for c in uses.captures_iter(&text) {
        packages.extend(c[1].split(',').map(|p| p.trim().to_string()));
    }
    if text.contains("\\usetikzlibrary") || text.contains("\\begin{tikzpicture}") {
        packages.push("tikz".into());
    }
    for p in NOTABLE_PACKAGES {
        if packages.iter().any(|q| q == p) {
            tags.push((*p).to_string());
        }
    }
    let count = |needle: &str| text.matches(needle).count();
    if count("\\begin{tikzpicture}") + count("\\begin{axis}") + count("\\tikz") >= 15 {
        tags.push("tikz-heavy".into());
    }
    if count("\\ExplSyntaxOn") > 0 || count("\\ProvidesExplPackage") > 0 {
        tags.push("expl3".into());
    }
    if count("\\includegraphics") >= 10 {
        tags.push("figures".into());
    }
    if files.iter().any(|f| has_ext(f, &["bbl"])) {
        tags.push("bbl".into());
    }
    if has_ext(Path::new(main), &["dtx"]) {
        tags.push("dtx".into());
    }
    tags.dedup();
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments() {
        assert_eq!(strip_comments("a % b\nc \\% d % e\n"), "a \nc \\% d \n");
    }

    #[test]
    fn main_and_tags() {
        let dir = std::env::temp_dir().join(format!("retex-xtask-detect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sec")).unwrap();
        fs::write(
            dir.join("paper.tex"),
            "\\documentclass[a4paper]{revtex4-2}\n\\usepackage{tikz,natbib}\n\
             %\\usepackage{fontspec}\n\\begin{document}\\input{sec/a}\\end{document}\n",
        )
        .unwrap();
        fs::write(
            dir.join("sec/a.tex"),
            "% \\documentclass{article}\n\\begin{document}\n",
        )
        .unwrap();
        fs::write(dir.join("other.tex"), "\\documentclass{article}\n").unwrap();
        fs::write(dir.join("paper.bbl"), "").unwrap();
        assert_eq!(find_main(&dir), vec!["paper.tex"]);
        assert_eq!(
            detect_tags(&dir, "paper.tex"),
            vec!["revtex4-2", "tikz", "natbib", "bbl"]
        );
        fs::write(dir.join("00README.XXX"), "sec/a.tex toplevelfile\n").unwrap();
        assert_eq!(find_main(&dir), vec!["sec/a.tex"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
