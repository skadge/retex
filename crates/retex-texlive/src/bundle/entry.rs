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

impl Entry {
    /// Gives the text the size and checksum of the run-time container,
    /// which the entry in the container itself does not have: a bundle's
    /// database is then the same whether an entry comes from the
    /// repository's database or, for a revision it no longer has, from
    /// the container.
    pub fn describe_container(&mut self) {
        let lines: Vec<&str> = self
            .text
            .lines()
            .filter(|l| !l.starts_with("containersize ") && !l.starts_with("containerchecksum "))
            .collect();
        let files = ["docfiles", "srcfiles", "binfiles", "runfiles"];
        let at = lines
            .iter()
            .position(|l| {
                l.split(' ').next().is_some_and(|k| {
                    files.contains(&k)
                        || k.starts_with("doccontainer")
                        || k.starts_with("srccontainer")
                        || k.starts_with("catalogue-")
                })
            })
            .unwrap_or(lines.len());
        let mut text = String::new();
        for l in &lines[..at] {
            text.push_str(&format!("{l}\n"));
        }
        text.push_str(&format!(
            "containersize {}\ncontainerchecksum {}\n",
            self.run.size, self.run.checksum
        ));
        for l in &lines[at..] {
            text.push_str(&format!("{l}\n"));
        }
        self.text = text;
    }

    /// Takes the licence of `other`, the entry in the package's container,
    /// when it has one. The database of TeX Live 2026 lost its
    /// `catalogue-` lines in December 2026; the containers have them, and
    /// a lock fixes the containers, not the database.
    pub fn take_licence(&mut self, other: &Entry) {
        if other.licence.is_empty() {
            return;
        }
        self.licence.clone_from(&other.licence);
        let mut text: String = self
            .text
            .lines()
            .filter(|l| !l.starts_with("catalogue-license "))
            .flat_map(|l| [l, "\n"])
            .collect();
        text.push_str(&format!("catalogue-license {}\n", other.licence.join(" ")));
        self.text = text;
    }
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

    #[test]
    fn the_licence_of_the_container_is_taken() {
        let mut db = parse("name a\nrevision 3\nrunfiles size=1\n texmf-dist/a.sty\n")
            .remove("a")
            .unwrap();
        let own = parse("name a\nrevision 3\ncatalogue-license lppl1.3c gpl2\n")
            .remove("a")
            .unwrap();
        db.take_licence(&parse("name a\nrevision 3\n").remove("a").unwrap());
        assert!(db.licence.is_empty());
        db.take_licence(&own);
        db.take_licence(&own);
        assert_eq!(db.licence, ["lppl1.3c", "gpl2"]);
        assert_eq!(
            db.text.matches("catalogue-license lppl1.3c gpl2\n").count(),
            1
        );
        assert!(db.text.contains(" texmf-dist/a.sty\n"));
    }

    #[test]
    fn the_container_is_described_alike() {
        // The entry of the database, and the one in the container.
        let mut db = parse(
            "name a\nrevision 3\nexecute addMap a.map\ncontainersize 7\n\
             containerchecksum ab\nrunfiles size=1\n texmf-dist/a.sty\n",
        )
        .remove("a")
        .unwrap();
        let mut own =
            parse("name a\nrevision 3\nexecute addMap a.map\nrunfiles size=1\n texmf-dist/a.sty\n")
                .remove("a")
                .unwrap();
        let before = db.text.trim_end().to_owned();
        for e in [&mut db, &mut own] {
            e.run.size = 7;
            e.run.checksum = "ab".to_owned();
            e.describe_container();
        }
        assert_eq!(db.text.trim_end(), before);
        assert_eq!(own.text, db.text);
    }
}
