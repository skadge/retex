//! The entries of a package database (`texlive.tlpdb`) with what a
//! bundle needs beyond [`crate::Index`]: the documentation and source
//! containers, the licences, and the entry's text, which a bundle keeps
//! in its own `tlpkg/texlive.tlpdb`.

use std::collections::BTreeMap;

/// A container (`.tar.xz`) of a package.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Container {
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-512 checksum, in hexadecimal.
    pub checksum: String,
}

/// One entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// The package's name.
    pub name: String,
    /// Its text, from `name` to the end of its last line.
    pub text: String,
    /// `revision`.
    pub revision: u32,
    /// The runfiles container.
    pub run: Container,
    /// The documentation container, if any.
    pub doc: Option<Container>,
    /// The source container, if any.
    pub src: Option<Container>,
    /// `catalogue-license`, split.
    pub licence: Vec<String>,
    /// The run-time files, under `texmf-dist/` (`RELOC/` mapped).
    pub runfiles: Vec<String>,
    /// The documentation files, under `texmf-dist/`.
    pub docfiles: Vec<String>,
}

/// `path` of a file list, under `texmf-dist/`, without attributes
/// (` details="..."`).
fn tree_path(line: &str) -> Option<String> {
    let file = line.split(" details=").next().unwrap_or(line).trim();
    let file = file.split(" language=").next().unwrap_or(file).trim();
    if let Some(r) = file.strip_prefix("RELOC/") {
        Some(format!("texmf-dist/{r}"))
    } else if file.starts_with("texmf-dist/") {
        Some(file.to_owned())
    } else {
        None
    }
}

/// Reads the entries of `text`, by name.
pub fn parse(text: &str) -> BTreeMap<String, Entry> {
    let mut out = BTreeMap::new();
    let mut cur: Option<Entry> = None;
    // Which file list the indented lines belong to.
    let mut list = "";
    let finish = |e: Option<Entry>, out: &mut BTreeMap<String, Entry>| {
        if let Some(e) = e {
            out.insert(e.name.clone(), e);
        }
    };
    for line in text.lines() {
        if line.is_empty() {
            finish(cur.take(), &mut out);
            continue;
        }
        let Some(e) = cur.as_mut() else {
            if let Some(name) = line.strip_prefix("name ") {
                cur = Some(Entry {
                    name: name.trim().to_owned(),
                    text: format!("{line}\n"),
                    ..Entry::default()
                });
                list = "";
            }
            continue;
        };
        e.text.push_str(line);
        e.text.push('\n');
        if let Some(f) = line.strip_prefix(' ') {
            if let Some(p) = tree_path(f) {
                match list {
                    "runfiles" => e.runfiles.push(p),
                    "docfiles" => e.docfiles.push(p),
                    _ => {}
                }
            }
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        let value = value.trim();
        list = key;
        let num = || value.parse().unwrap_or(0);
        match key {
            "revision" => e.revision = value.parse().unwrap_or(0),
            "containersize" => e.run.size = num(),
            "containerchecksum" => e.run.checksum = value.to_owned(),
            "doccontainersize" => e.doc.get_or_insert_default().size = num(),
            "doccontainerchecksum" => e.doc.get_or_insert_default().checksum = value.to_owned(),
            "srccontainersize" => e.src.get_or_insert_default().size = num(),
            "srccontainerchecksum" => e.src.get_or_insert_default().checksum = value.to_owned(),
            "catalogue-license" => {
                e.licence = value.split_whitespace().map(str::to_owned).collect();
            }
            _ => {}
        }
    }
    finish(cur, &mut out);
    out
}

/// Whether the documentation file `path` is a licence: its name starts
/// with `LICENSE`, `LICENCE`, `COPYING`, `00LICENSE`, `OFL`, `GUST-FONT-LICENSE`
/// or `lppl` (in any case).
pub fn is_licence_file(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    [
        "license",
        "licence",
        "copying",
        "00license",
        "ofl",
        "gust-font-license",
        "lppl",
    ]
    .iter()
    .any(|p| base.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries() {
        let text = "name 00texlive.config\ndepend release/2026\n\nname preview\ncategory Package\n\
                    revision 71662\ncontainersize 6864\ncontainerchecksum aa\n\
                    doccontainersize 33\ndoccontainerchecksum bb\nsrccontainersize 22724\n\
                    srccontainerchecksum cc\ndocfiles size=1\n RELOC/doc/latex/preview/README details=\"Readme\"\n \
                    RELOC/doc/latex/preview/COPYING\nrunfiles size=14\n RELOC/tex/latex/preview/preview.sty\n\
                    catalogue-license gpl3\n";
        let e = parse(text);
        assert_eq!(e.len(), 2);
        let p = &e["preview"];
        assert_eq!(p.revision, 71662);
        assert_eq!(p.run.checksum, "aa");
        assert_eq!(p.src.as_ref().unwrap().size, 22724);
        assert_eq!(p.licence, ["gpl3"]);
        assert_eq!(p.runfiles, ["texmf-dist/tex/latex/preview/preview.sty"]);
        assert_eq!(p.docfiles.len(), 2);
        assert!(p.text.starts_with("name preview\n") && p.text.ends_with("gpl3\n"));
        let licences: Vec<_> = p.docfiles.iter().filter(|f| is_licence_file(f)).collect();
        assert_eq!(licences, ["texmf-dist/doc/latex/preview/COPYING"]);
    }
}
