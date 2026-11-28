//! TeX Live's package database, `texlive.tlpdb`, read as an index from
//! file names to the packages that hold them.
//!
//! The format (documented in the TeX Live guide and the tlmgr manual,
//! and seen in the file itself): records separated by blank lines; in a
//! record, lines `key value`; `name` starts a package, `category` says
//! whether it is a `Package`, a `Collection`, a `Scheme`..., `depend`
//! names another package, and `runfiles size=N` is followed by the
//! package's run-time files, one per line, each indented by a space:
//! `texmf-dist/tex/latex/pgf/frontendlayer/tikz.sty` in an installed
//! database, `RELOC/tex/...` in the network repository's. The record
//! `00texlive.config` has `depend release/2026`.
//!
//! Only run-time files under `texmf-dist/` are indexed: they are what
//! the search paths of `texmf.cnf` reach. A lookup goes through the
//! search path of the file's format mapped onto `texmf-dist`
//! ([`relative_search_path`]), so that a file is found where kpathsea
//! would find it in a full installation: `\input{t-tikz}` does not name
//! pgf for its ConTeXt file, because `tex/context/` is not in LaTeX's
//! search path (`docs/design/package-download.md`, section 3).

//!
//! The index keeps, per package, what installing it needs: its revision,
//! the size and SHA-512 checksum of its archive (`containersize`,
//! `containerchecksum`) and its run-time files. It has a compact binary
//! form ([`Index::to_bytes`]), cached beside the database, which loads
//! without parsing the 17 MB of text.

use std::collections::HashMap;

/// A string in the index's string table: offset and length.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Str(u32, u32);

/// One package of the database.
#[derive(Debug, Clone, Default)]
struct Package {
    name: Str,
    /// The collection that depends on it (the first, in the database's
    /// order), as an index into the packages; `u32::MAX`: none.
    collection: u32,
    revision: u32,
    size: u64,
    checksum: Str,
    /// Its run-time files: a range of `Index::package_files`.
    files: (u32, u32),
}

/// A run-time file.
#[derive(Debug, Clone, Copy)]
struct Entry {
    base: Str,
    dir: u32,
    package: u32,
}

/// The index of a `texlive.tlpdb`.
#[derive(Debug, Default)]
pub struct Index {
    release: Option<u16>,
    strings: String,
    packages: Vec<Package>,
    /// Directories of files, relative to `texmf-dist`.
    dirs: Vec<Str>,
    /// The files, sorted by name (in the database's order for equal
    /// names).
    entries: Vec<Entry>,
    /// Indices into `entries`, grouped by package.
    package_files: Vec<u32>,
    /// The `execute` lines that make generated files (`AddHyphen`,
    /// `addMap`, `addMixedMap`), in the database's order: the package
    /// and the line without `execute `.
    executes: Vec<(u32, Str)>,
}

/// Where a file is in TeX Live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit<'a> {
    /// The package holding the file.
    pub package: &'a str,
    /// The collection holding the package, if any (`collection-pictures`).
    pub collection: Option<&'a str>,
    /// The file's path in the tree: `texmf-dist/tex/...`.
    pub path: String,
}

/// What the database says about a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageInfo<'a> {
    /// Its name.
    pub name: &'a str,
    /// Its revision (`0` when not given).
    pub revision: u32,
    /// The size of its archive, in bytes (`0` when not given).
    pub size: u64,
    /// The SHA-512 checksum of its archive, in hexadecimal (empty when
    /// not given).
    pub checksum: &'a str,
    /// Its collection.
    pub collection: Option<&'a str>,
    /// Its run-time files under `texmf-dist/`: `texmf-dist/tex/...`.
    pub runfiles: Vec<String>,
}

/// Builds the string table.
#[derive(Default)]
struct Strings {
    text: String,
    ids: HashMap<String, Str>,
}

impl Strings {
    fn add(&mut self, s: &str) -> Str {
        if let Some(&id) = self.ids.get(s) {
            return id;
        }
        let id = Str(self.text.len() as u32, s.len() as u32);
        self.text.push_str(s);
        self.ids.insert(s.to_owned(), id);
        id
    }

    /// A string that is not shared (checksums): not remembered.
    fn add_unique(&mut self, s: &str) -> Str {
        let id = Str(self.text.len() as u32, s.len() as u32);
        self.text.push_str(s);
        id
    }
}

impl Index {
    fn str(&self, s: Str) -> &str {
        self.strings
            .get(s.0 as usize..(s.0 + s.1) as usize)
            .unwrap_or("")
    }

    /// Reads the text of a `texlive.tlpdb`. Lines it does not know are
    /// skipped: the format gains keys over the years.
    pub fn parse(text: &str) -> Index {
        let mut strings = Strings::default();
        let mut release = None;
        let mut packages: Vec<Package> = Vec::new();
        let mut names: Vec<&str> = Vec::new();
        let mut dirs: Vec<Str> = Vec::new();
        let mut dir_ids: HashMap<&str, u32> = HashMap::new();
        let mut entries: Vec<Entry> = Vec::new();
        let mut executes: Vec<(u32, Str)> = Vec::new();
        // Each collection's `depend` lines.
        let mut depends: Vec<(u32, Vec<&str>)> = Vec::new();
        let mut current: Option<u32> = None;
        let mut collection = false;
        let mut in_runfiles = false;
        for line in text.lines() {
            if let Some(file) = line.strip_prefix(' ') {
                if !in_runfiles {
                    continue;
                }
                let Some(pkg) = current else { continue };
                // Run-time files have no attributes; others may
                // (` path details="..."`).
                let file = file.split(" details=").next().unwrap_or(file).trim();
                let rel = if let Some(r) = file.strip_prefix("RELOC/") {
                    r
                } else if let Some(r) = file.strip_prefix("texmf-dist/") {
                    r
                } else {
                    continue;
                };
                let (dir, base) = rel.rsplit_once('/').unwrap_or(("", rel));
                let next = dirs.len() as u32;
                let dir = *dir_ids.entry(dir).or_insert_with(|| {
                    dirs.push(strings.add(dir));
                    next
                });
                entries.push(Entry {
                    base: strings.add(base),
                    dir,
                    package: pkg,
                });
                continue;
            }
            in_runfiles = false;
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            let pkg = current.map(|p| &mut packages[p as usize]);
            match (key, pkg) {
                ("", _) => {
                    current = None;
                    collection = false;
                }
                ("name", _) => {
                    current = Some(packages.len() as u32);
                    packages.push(Package {
                        name: strings.add(value),
                        collection: u32::MAX,
                        ..Package::default()
                    });
                    names.push(value);
                    collection = false;
                }
                ("category", Some(_)) => collection = value == "Collection",
                ("revision", Some(p)) => p.revision = value.trim().parse().unwrap_or(0),
                ("containersize", Some(p)) => p.size = value.trim().parse().unwrap_or(0),
                ("containerchecksum", Some(p)) => p.checksum = strings.add_unique(value.trim()),
                ("depend", Some(_)) => {
                    let pkg = current.unwrap_or_default();
                    if let Some(year) = value.strip_prefix("release/")
                        && names[pkg as usize] == "00texlive.config"
                    {
                        release = crate::year::parse_year(year).ok();
                    } else if collection {
                        match depends.last_mut() {
                            Some((p, d)) if *p == pkg => d.push(value),
                            _ => depends.push((pkg, vec![value])),
                        }
                    }
                }
                ("runfiles", Some(_)) => in_runfiles = true,
                ("execute", Some(_))
                    if ["AddHyphen", "addMap", "addMixedMap"]
                        .contains(&value.split_whitespace().next().unwrap_or_default()) =>
                {
                    executes.push((current.unwrap_or_default(), strings.add_unique(value)));
                }
                _ => {}
            }
        }
        let ids: HashMap<&str, u32> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (*n, i as u32))
            .collect();
        for (coll, deps) in &depends {
            for d in deps {
                if let Some(&id) = ids.get(d)
                    && packages[id as usize].collection == u32::MAX
                {
                    packages[id as usize].collection = *coll;
                }
            }
        }
        let text = strings.text;
        let key = |e: &Entry| &text[e.base.0 as usize..(e.base.0 + e.base.1) as usize];
        entries.sort_by(|a, b| key(a).cmp(key(b)));
        let mut by_package: Vec<(u32, u32)> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.package, i as u32))
            .collect();
        by_package.sort_unstable();
        let mut package_files = Vec::with_capacity(by_package.len());
        let mut start = 0;
        for (p, pkg) in packages.iter_mut().enumerate() {
            while package_files.len() < by_package.len()
                && by_package[package_files.len()].0 == p as u32
            {
                package_files.push(by_package[package_files.len()].1);
            }
            pkg.files = (start as u32, (package_files.len() - start) as u32);
            start = package_files.len();
        }
        Index {
            release,
            strings: text,
            packages,
            dirs,
            entries,
            package_files,
            executes,
        }
    }

    /// The TeX Live year of the database (`depend release/2026` of
    /// `00texlive.config`).
    pub fn release(&self) -> Option<u16> {
        self.release
    }

    /// The number of packages, collections and schemes.
    pub fn len(&self) -> usize {
        self.packages.len()
    }

    /// Whether the database has no package at all.
    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    fn package_id(&self, name: &str) -> Option<usize> {
        self.packages.iter().position(|p| self.str(p.name) == name)
    }

    fn collection_name(&self, p: &Package) -> Option<&str> {
        (p.collection != u32::MAX).then(|| self.str(self.packages[p.collection as usize].name))
    }

    /// The collection holding `package`.
    pub fn collection_of(&self, package: &str) -> Option<&str> {
        let p = &self.packages[self.package_id(package)?];
        self.collection_name(p)
    }

    fn path(&self, e: &Entry) -> String {
        let dir = self.str(self.dirs[e.dir as usize]);
        let base = self.str(e.base);
        if dir.is_empty() {
            format!("texmf-dist/{base}")
        } else {
            format!("texmf-dist/{dir}/{base}")
        }
    }

    /// What the database says about `package`.
    pub fn package(&self, package: &str) -> Option<PackageInfo<'_>> {
        let p = &self.packages[self.package_id(package)?];
        let (start, len) = (p.files.0 as usize, p.files.1 as usize);
        Some(PackageInfo {
            name: self.str(p.name),
            revision: p.revision,
            size: p.size,
            checksum: self.str(p.checksum),
            collection: self.collection_name(p),
            runfiles: self.package_files[start..start + len]
                .iter()
                .map(|&e| self.path(&self.entries[e as usize]))
                .collect(),
        })
    }

    /// The files named `base` (the last component of a path).
    fn named(&self, base: &str) -> &[Entry] {
        let from = self.entries.partition_point(|e| self.str(e.base) < base);
        let to = from + self.entries[from..].partition_point(|e| self.str(e.base) == base);
        &self.entries[from..to]
    }

    /// The first file among `names` (tried in order for each element)
    /// in the first element of `search_path` that has one, as kpathsea
    /// looks a file up. The elements are relative to `texmf-dist`, as
    /// [`relative_search_path`] gives them; a name may have directories
    /// (`pgf/utilities/pgfutil-common.tex`).
    pub fn find(&self, search_path: &[String], names: &[String]) -> Option<Hit<'_>> {
        for elt in search_path {
            for name in names {
                let (sub, base) = match name.rsplit_once('/') {
                    Some((s, b)) => (Some(s), b),
                    None => (None, name.as_str()),
                };
                for e in self.named(base) {
                    let full = self.str(self.dirs[e.dir as usize]);
                    let dir = match sub {
                        None => full,
                        Some(s) if full == s => "",
                        Some(s) => match full.strip_suffix(s) {
                            Some(d) if d.ends_with('/') => &d[..d.len() - 1],
                            _ => continue,
                        },
                    };
                    if dir_matches(elt, dir) {
                        let p = &self.packages[e.package as usize];
                        return Some(Hit {
                            package: self.str(p.name),
                            collection: self.collection_name(p),
                            path: self.path(e),
                        });
                    }
                }
            }
        }
        None
    }

    /// The OpenType or TrueType file of the font family `name`, as
    /// fontspec asks for one (`\setmainfont{TeX Gyre Pagella}`), and its
    /// package. The database lists files, not font names: a file matches
    /// when its name without spaces, dashes and case is the family's
    /// (`DejaVuSansMono.ttf` for `DejaVu Sans Mono`), or is the family's
    /// followed by style words (`texgyrepagella-regular.otf`,
    /// `FiraSans-Regular.otf`). Of the packages with such files, the one
    /// with the most; between equal ones, the first by name.
    pub fn font_package(&self, name: &str) -> Option<Hit<'_>> {
        let want = squash(name);
        if want.len() < 3 {
            return None;
        }
        // By package: the number of matching files and the first one.
        let mut found: Vec<(u32, usize, &Entry)> = Vec::new();
        for e in &self.entries {
            let base = self.str(e.base);
            let Some((stem, ext)) = base.rsplit_once('.') else {
                continue;
            };
            if !matches!(ext.to_ascii_lowercase().as_str(), "otf" | "ttf" | "ttc") {
                continue;
            }
            let dir = self.str(self.dirs[e.dir as usize]);
            if !(dir.starts_with("fonts/opentype/") || dir.starts_with("fonts/truetype/")) {
                continue;
            }
            let have = squash(stem);
            if !have.strip_prefix(want.as_str()).is_some_and(is_style) {
                continue;
            }
            match found.iter_mut().find(|f| f.0 == e.package) {
                Some(f) => f.1 += 1,
                None => found.push((e.package, 1, e)),
            }
        }
        let name_of = |id: u32| self.str(self.packages[id as usize].name);
        let (package, _, e) = found
            .into_iter()
            .min_by(|a, b| b.1.cmp(&a.1).then_with(|| name_of(a.0).cmp(name_of(b.0))))?;
        let p = &self.packages[package as usize];
        Some(Hit {
            package: self.str(p.name),
            collection: self.collection_name(p),
            path: self.path(e),
        })
    }

    /// The index in binary form, with `key` (what it was made from: the
    /// database's checksum) to check when it is read back.
    pub fn to_bytes(&self, key: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.strings.len() + 16 * self.entries.len());
        out.extend_from_slice(MAGIC);
        let put = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
        put(&mut out, key.len() as u32);
        out.extend_from_slice(key.as_bytes());
        put(&mut out, u32::from(self.release.unwrap_or(0)));
        put(&mut out, self.strings.len() as u32);
        out.extend_from_slice(self.strings.as_bytes());
        put(&mut out, self.packages.len() as u32);
        for p in &self.packages {
            for v in [
                p.name.0,
                p.name.1,
                p.collection,
                p.revision,
                p.size as u32,
                (p.size >> 32) as u32,
                p.checksum.0,
                p.checksum.1,
                p.files.0,
                p.files.1,
            ] {
                put(&mut out, v);
            }
        }
        put(&mut out, self.dirs.len() as u32);
        for d in &self.dirs {
            put(&mut out, d.0);
            put(&mut out, d.1);
        }
        put(&mut out, self.entries.len() as u32);
        for e in &self.entries {
            for v in [e.base.0, e.base.1, e.dir, e.package] {
                put(&mut out, v);
            }
        }
        put(&mut out, self.package_files.len() as u32);
        for &f in &self.package_files {
            put(&mut out, f);
        }
        put(&mut out, self.executes.len() as u32);
        for &(p, line) in &self.executes {
            put(&mut out, p);
            put(&mut out, line.0);
            put(&mut out, line.1);
        }
        out
    }

    /// Reads the binary form back, if it was made from `key` and is
    /// sound.
    pub fn from_bytes(data: &[u8], key: &str) -> Option<Index> {
        let mut r = Reader(data.strip_prefix(MAGIC)?);
        let k = r.u32()? as usize;
        if r.take(k)? != key.as_bytes() {
            return None;
        }
        let release = r.u32()?;
        let n = r.u32()? as usize;
        let strings = String::from_utf8(r.take(n)?.to_vec()).ok()?;
        let n = r.u32()? as usize;
        let mut packages = Vec::with_capacity(n);
        for _ in 0..n {
            let v: Vec<u32> = (0..10).map(|_| r.u32()).collect::<Option<_>>()?;
            packages.push(Package {
                name: Str(v[0], v[1]),
                collection: v[2],
                revision: v[3],
                size: u64::from(v[4]) | u64::from(v[5]) << 32,
                checksum: Str(v[6], v[7]),
                files: (v[8], v[9]),
            });
        }
        let n = r.u32()? as usize;
        let dirs = (0..n)
            .map(|_| Some(Str(r.u32()?, r.u32()?)))
            .collect::<Option<Vec<_>>>()?;
        let n = r.u32()? as usize;
        let entries = (0..n)
            .map(|_| {
                Some(Entry {
                    base: Str(r.u32()?, r.u32()?),
                    dir: r.u32()?,
                    package: r.u32()?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let n = r.u32()? as usize;
        let package_files = (0..n).map(|_| r.u32()).collect::<Option<Vec<_>>>()?;
        let n = r.u32()? as usize;
        let executes = (0..n)
            .map(|_| Some((r.u32()?, Str(r.u32()?, r.u32()?))))
            .collect::<Option<Vec<_>>>()?;
        // Every reference must be in range, so that lookups cannot panic.
        let ok_str = |s: Str| {
            (s.0 as usize + s.1 as usize) <= strings.len()
                && strings.is_char_boundary(s.0 as usize)
                && strings.is_char_boundary((s.0 + s.1) as usize)
        };
        let sound = packages.iter().all(|p| {
            ok_str(p.name)
                && ok_str(p.checksum)
                && (p.collection == u32::MAX || (p.collection as usize) < packages.len())
                && (p.files.0 as usize + p.files.1 as usize) <= package_files.len()
        }) && dirs.iter().all(|&d| ok_str(d))
            && entries.iter().all(|e| {
                ok_str(e.base)
                    && (e.dir as usize) < dirs.len()
                    && (e.package as usize) < packages.len()
            })
            && package_files.iter().all(|&f| (f as usize) < entries.len())
            && executes
                .iter()
                .all(|&(p, l)| (p as usize) < packages.len() && ok_str(l));
        sound.then_some(Index {
            release: u16::try_from(release).ok().filter(|&y| y != 0),
            strings,
            packages,
            dirs,
            entries,
            package_files,
            executes,
        })
    }

    /// The `execute` lines that make generated files (`AddHyphen`,
    /// `addMap` and `addMixedMap`), in the database's order: the package
    /// and the line without `execute ` (`addMap cm.map`).
    pub fn executes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.executes
            .iter()
            .map(|&(p, l)| (self.str(self.packages[p as usize].name), self.str(l)))
    }

    /// The names of the packages, in the database's order.
    pub fn package_names(&self) -> impl Iterator<Item = &str> {
        self.packages.iter().map(|p| self.str(p.name))
    }
}

/// The start of the binary form.
const MAGIC: &[u8] = b"retex-tlpdb-index 2\n";

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let v = self.0.get(..n)?;
        self.0 = &self.0[n..];
        Some(v)
    }

    fn u32(&mut self) -> Option<u32> {
        let b = self.take(4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// Whether the directory `dir` is one that the search path element
/// `pattern` covers, both relative to the same tree: equal, or, where
/// the pattern has `//`, with any directories (none included) there.
pub fn dir_matches(pattern: &str, dir: &str) -> bool {
    fn comps(s: &str) -> Vec<&str> {
        s.split('/').filter(|c| !c.is_empty()).collect()
    }
    let parts: Vec<&str> = pattern.split("//").collect();
    let d = comps(dir);
    if parts.len() == 1 {
        return comps(pattern) == d;
    }
    let first = comps(parts[0]);
    if !d.starts_with(&first) {
        return false;
    }
    let mut pos = first.len();
    for mid in &parts[1..parts.len() - 1] {
        let m = comps(mid);
        if m.is_empty() {
            continue;
        }
        match (pos..=d.len()).find(|&i| d.len() - i >= m.len() && d[i..i + m.len()] == m[..]) {
            Some(i) => pos = i + m.len(),
            None => return false,
        }
    }
    let last = comps(parts[parts.len() - 1]);
    last.is_empty() || (d.len() >= pos + last.len() && d.ends_with(&last))
}

/// The search path of `format` relative to `TEXMFDIST`
/// ([`retex_kpath::Kpathsea::dist_search_path`]).
pub fn relative_search_path(
    kpse: &mut retex_kpath::Kpathsea,
    format: retex_kpath::FileFormat,
) -> Vec<String> {
    kpse.dist_search_path(format)
}

/// `name` in lower case, without what is not a letter or a digit.
fn squash(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Whether `rest` (squashed) is style words only, or nothing: what
/// follows a family's name in the name of one of its files.
fn is_style(rest: &str) -> bool {
    const WORDS: [&str; 22] = [
        "regular",
        "roman",
        "book",
        "normal",
        "medium",
        "semibold",
        "demibold",
        "extrabold",
        "ultrabold",
        "bold",
        "italic",
        "oblique",
        "slanted",
        "extralight",
        "ultralight",
        "light",
        "thin",
        "black",
        "heavy",
        "upright",
        "it",
        "bf",
    ];
    if rest.is_empty() {
        return true;
    }
    WORDS
        .iter()
        .any(|w| rest.strip_prefix(w).is_some_and(is_style))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TLPDB: &str = "\
name 00texlive.config
category TLCore
depend minrelease/2016
depend release/2026

name collection-pictures
category Collection
revision 1
depend pgf
depend tikz-cd

name collection-context
category Collection
depend context

name pgf
category Package
revision 79866
depend atveryend
execute addMap pgf.map
execute AddFormat name=x
execute AddHyphen name=pgfish file=loadhyph-pgf.tex
containersize 1234
containerchecksum abc
runfiles size=4
 RELOC/tex/generic/pgf/utilities/pgfutil-common.tex
 RELOC/tex/latex/pgf/frontendlayer/tikz.sty
 RELOC/tex/context/third/pgf/t-tikz.tex
docfiles size=1
 RELOC/doc/generic/pgf/pgfmanual.pdf details=\"The manual\"

name context
category ConTeXt
runfiles size=1
 texmf-dist/tex/context/base/t-tikz.tex

name tikz-cd
category Package
runfiles size=1
 texmf-dist/tex/latex/tikz-cd/tikz-cd.sty
binfiles arch=x86_64-linux size=1
 bin/x86_64-linux/tikzcd

name dup
category Package
runfiles size=1
 texmf-dist/tex/plain/dup/tikz-cd.sty
";

    fn latex_path() -> Vec<String> {
        [
            "tex/lualatex//",
            "tex/latex//",
            "tex/luatex//",
            "tex/generic//",
            "tex//",
        ]
        .map(String::from)
        .to_vec()
    }

    #[test]
    fn packages_collections_release() {
        let i = Index::parse(TLPDB);
        assert_eq!(i.release(), Some(2026));
        assert_eq!(i.len(), 7);
        assert_eq!(i.collection_of("pgf"), Some("collection-pictures"));
        assert_eq!(i.collection_of("tikz-cd"), Some("collection-pictures"));
        assert_eq!(i.collection_of("dup"), None);
    }

    #[test]
    fn found_through_the_search_path() {
        let i = Index::parse(TLPDB);
        let names = vec!["tikz.sty".to_owned()];
        assert_eq!(
            i.find(&latex_path(), &names),
            Some(Hit {
                package: "pgf",
                collection: Some("collection-pictures"),
                path: "texmf-dist/tex/latex/pgf/frontendlayer/tikz.sty".into(),
            })
        );
        // Only documentation and binaries name these.
        assert_eq!(i.find(&latex_path(), &["pgfmanual.pdf".into()]), None);
        assert_eq!(i.find(&latex_path(), &["tikzcd".into()]), None);
        // ConTeXt's directories are not in LaTeX's search path...
        let t = vec!["t-tikz.tex".to_owned()];
        assert_eq!(i.find(&latex_path()[..4], &t), None);
        // ... but `tex//` holds them all: the first in the database.
        assert_eq!(i.find(&latex_path(), &t).unwrap().package, "pgf");
        // The element order decides between equal names.
        let cd = vec!["tikz-cd.sty".to_owned()];
        assert_eq!(i.find(&latex_path(), &cd).unwrap().package, "tikz-cd");
        let plain = vec!["tex/plain//".to_owned(), "tex/latex//".to_owned()];
        assert_eq!(i.find(&plain, &cd).unwrap().package, "dup");
        // A name with directories.
        let n = vec!["pgf/utilities/pgfutil-common.tex".to_owned()];
        assert_eq!(i.find(&latex_path(), &n).unwrap().package, "pgf");
        let n = vec!["other/pgfutil-common.tex".to_owned()];
        assert_eq!(i.find(&latex_path(), &n), None);
    }

    const FONTS: &str = "\
name tex-gyre
category Package
runfiles size=4
 texmf-dist/fonts/opentype/public/tex-gyre/texgyrepagella-regular.otf
 texmf-dist/fonts/opentype/public/tex-gyre/texgyrepagella-bolditalic.otf
 texmf-dist/fonts/opentype/public/tex-gyre/texgyreheros-regular.otf
 texmf-dist/fonts/type1/public/tex-gyre/qplr.pfb

name tex-gyre-math
category Package
runfiles size=1
 texmf-dist/fonts/opentype/public/tex-gyre-math/texgyrepagella-math.otf

name dejavu
category Package
runfiles size=2
 texmf-dist/fonts/truetype/public/dejavu/DejaVuSans.ttf
 texmf-dist/fonts/truetype/public/dejavu/DejaVuSansMono.ttf

name fira
category Package
runfiles size=2
 texmf-dist/fonts/opentype/bboxtype/FiraSans/FiraSans-Regular.otf
 texmf-dist/fonts/opentype/bboxtype/FiraSans/FiraSans-LightItalic.otf

name other
category Package
runfiles size=2
 texmf-dist/fonts/opentype/other/FiraSans-Regular.otf
 texmf-dist/tex/latex/other/texgyrepagella.otf
";

    #[test]
    fn fonts_by_family_name() {
        let i = Index::parse(FONTS);
        let package = |name: &str| i.font_package(name).map(|h| h.package);
        assert_eq!(package("TeX Gyre Pagella"), Some("tex-gyre"));
        assert_eq!(
            i.font_package("TeX Gyre Pagella").unwrap().path,
            "texmf-dist/fonts/opentype/public/tex-gyre/texgyrepagella-bolditalic.otf"
        );
        assert_eq!(package("TeX Gyre Pagella Math"), Some("tex-gyre-math"));
        assert_eq!(package("TeX Gyre Heros"), Some("tex-gyre"));
        assert_eq!(package("DejaVu Sans Mono"), Some("dejavu"));
        assert_eq!(package("DejaVu Sans"), Some("dejavu"));
        // More files than the other package's one.
        assert_eq!(package("FiraSans"), Some("fira"));
        assert_eq!(package("Fira Sans"), Some("fira"));
        // A prefix that is not followed by style words, a Type 1 font, a
        // file outside the font directories.
        assert_eq!(package("Fira"), None);
        assert_eq!(package("TeX Gyre"), None);
        assert_eq!(package("qplr"), None);
        assert_eq!(package("Lm"), None);
    }

    #[test]
    fn package_details() {
        let i = Index::parse(TLPDB);
        let p = i.package("pgf").unwrap();
        assert_eq!(p.revision, 79866);
        assert_eq!(p.checksum, "abc");
        assert_eq!(p.size, 1234);
        // In the order of the files' names.
        assert_eq!(
            p.runfiles,
            [
                "texmf-dist/tex/generic/pgf/utilities/pgfutil-common.tex",
                "texmf-dist/tex/context/third/pgf/t-tikz.tex",
                "texmf-dist/tex/latex/pgf/frontendlayer/tikz.sty",
            ]
        );
        assert!(i.package("nosuch").is_none());
        assert_eq!(i.package("dup").unwrap().runfiles.len(), 1);
    }

    #[test]
    fn binary_form() {
        let i = Index::parse(TLPDB);
        let bytes = i.to_bytes("key");
        assert!(Index::from_bytes(&bytes, "other").is_none());
        assert!(Index::from_bytes(&bytes[..bytes.len() - 1], "key").is_none());
        let j = Index::from_bytes(&bytes, "key").unwrap();
        assert_eq!(j.release(), Some(2026));
        let names = vec!["tikz.sty".to_owned()];
        assert_eq!(j.find(&latex_path(), &names), i.find(&latex_path(), &names));
        assert_eq!(j.package("pgf"), i.package("pgf"));
        assert_eq!(
            j.executes().collect::<Vec<_>>(),
            i.executes().collect::<Vec<_>>()
        );
    }

    #[test]
    fn execute_lines() {
        let i = Index::parse(TLPDB);
        // Only those that make generated files.
        assert_eq!(
            i.executes().collect::<Vec<_>>(),
            [
                ("pgf", "addMap pgf.map"),
                ("pgf", "AddHyphen name=pgfish file=loadhyph-pgf.tex")
            ]
        );
    }

    #[test]
    fn directory_patterns() {
        assert!(dir_matches("tex/latex//", "tex/latex"));
        assert!(dir_matches("tex/latex//", "tex/latex/pgf/frontendlayer"));
        assert!(!dir_matches("tex/latex//", "tex/latexextra"));
        assert!(!dir_matches("tex/latex//", "tex/generic/pgf"));
        assert!(dir_matches("tex/latex", "tex/latex"));
        assert!(!dir_matches("tex/latex", "tex/latex/pgf"));
        assert!(dir_matches("fonts//opentype", "fonts/x/y/opentype"));
        assert!(!dir_matches("fonts//opentype", "fonts/opentype/x"));
        assert!(dir_matches("fonts//type1//", "fonts/x/type1/public/lm"));
        assert!(dir_matches("//", "anything/at/all"));
        assert!(dir_matches("", ""));
        assert!(!dir_matches("", "tex"));
    }
}
