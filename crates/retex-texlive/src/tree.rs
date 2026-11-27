//! retex's own tree for a TeX Live year, `<cache>/texlive/<year>/`
//! (`docs/design/package-download.md`, section 4):
//!
//! ```text
//! tlpdb/texlive.tlpdb       the repository's package database
//! tlpdb/texlive.tlpdb.sha512, .sha512.asc   its checksum and signature
//! tlpdb/repository          where it came from (packages come from there too)
//! index.bin                 the database's index (tlpdb::Index::to_bytes)
//! texmf-dist/...            the run-time files of the packages installed
//! installed.tsv             package, revision, checksum, time, bytes
//! lock                      held while the tree changes
//! ```
//!
//! In top-up mode (a system TeX Live of the same year), this tree is
//! searched after the whole system search path: a lookup that finds
//! nothing asks the index, and the file is taken from here, after
//! installing its package if need be.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::tlpdb::Index;

/// What went wrong while changing the tree.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Fetching from the repository failed.
    #[error("{0}")]
    Fetch(String),
    /// The network does not answer ([`crate::repo::Error::Unreachable`]).
    #[error("{0}")]
    Unreachable(String),
    /// The database's signature or a checksum does not match.
    #[error("{0}")]
    Integrity(String),
    /// The repository's database is of another TeX Live year.
    #[error("{url} has the package database of TeX Live {found}, not {wanted}")]
    WrongYear {
        /// The repository.
        url: String,
        /// Its year.
        found: String,
        /// The year asked for.
        wanted: u16,
    },
    /// The package is not in the database.
    #[error("no TeX Live package `{0}`")]
    NoPackage(String),
    /// The file system.
    #[error("{path}: {source}")]
    Io {
        /// The file or directory.
        path: PathBuf,
        /// The error.
        source: std::io::Error,
    },
}

#[cfg(feature = "download")]
fn fetch(e: crate::repo::Error) -> Error {
    match e {
        crate::repo::Error::Unreachable { .. } => Error::Unreachable(e.to_string()),
        e => Error::Fetch(e.to_string()),
    }
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// A package in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPackage {
    /// Its name.
    pub name: String,
    /// Its revision.
    pub revision: u32,
    /// The SHA-512 checksum of its archive.
    pub checksum: String,
    /// When it was installed (seconds since 1970).
    pub time: u64,
    /// The size of its archive.
    pub bytes: u64,
}

/// retex's tree of one TeX Live year.
#[derive(Debug, Clone)]
pub struct Tree {
    root: PathBuf,
    year: u16,
}

impl Tree {
    /// The tree of `year` in `cache` (`<cache>/texlive`).
    pub fn new(cache: &Path, year: u16) -> Tree {
        Tree {
            root: cache.join(year.to_string()),
            year,
        }
    }

    /// The tree of `year` at `root` (a bundle being made or extracted).
    pub fn at(root: &Path, year: u16) -> Tree {
        Tree {
            root: root.to_path_buf(),
            year,
        }
    }

    /// Its directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Its year.
    pub fn year(&self) -> u16 {
        self.year
    }

    /// The package database, when there is one.
    pub fn tlpdb(&self) -> PathBuf {
        self.root.join("tlpdb/texlive.tlpdb")
    }

    /// The repository the database came from.
    pub fn repository(&self) -> Option<String> {
        std::fs::read_to_string(self.root.join("tlpdb/repository"))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    /// The file at `path` (`texmf-dist/...`, as the index gives it).
    pub fn file(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    /// The index of the database, from `index.bin` when it was made from
    /// the same database, else parsed (and `index.bin` written).
    pub fn index(&self) -> Option<Index> {
        let db = self.tlpdb();
        let meta = std::fs::metadata(&db).ok()?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let key = format!("{} {mtime}", meta.len());
        let bin = self.root.join("index.bin");
        if let Ok(bytes) = std::fs::read(&bin)
            && let Some(i) = Index::from_bytes(&bytes, &key)
        {
            return Some(i);
        }
        let index = Index::parse(&std::fs::read_to_string(&db).ok()?);
        write_atomically(&bin, &index.to_bytes(&key)).ok();
        Some(index)
    }

    /// The packages installed in the tree.
    pub fn installed(&self) -> Vec<InstalledPackage> {
        let Ok(text) = std::fs::read_to_string(self.root.join("installed.tsv")) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                Some(InstalledPackage {
                    name: (*f.first()?).to_owned(),
                    revision: f.get(1)?.parse().ok()?,
                    checksum: (*f.get(2)?).to_owned(),
                    time: f.get(3)?.parse().ok()?,
                    bytes: f.get(4)?.parse().ok()?,
                })
            })
            .collect()
    }

    fn write_installed(&self, list: &[InstalledPackage]) -> Result<(), Error> {
        let mut text = String::new();
        for p in list {
            text.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\n",
                p.name, p.revision, p.checksum, p.time, p.bytes
            ));
        }
        let path = self.root.join("installed.tsv");
        write_atomically(&path, text.as_bytes()).map_err(io(&path))
    }

    /// Removes `package`'s files (as `index` lists them) and its entry.
    pub fn remove(&self, package: &str, index: &Index) -> Result<(), Error> {
        let _lock = Lock::acquire(&self.root)?;
        if let Some(p) = index.package(package) {
            for f in &p.runfiles {
                let path = self.file(f);
                match std::fs::remove_file(&path) {
                    Ok(()) => remove_empty_parents(&path, &self.root),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(io(&path)(e)),
                }
            }
        }
        let mut list = self.installed();
        list.retain(|p| p.name != package);
        self.write_installed(&list)
    }
}

#[cfg(feature = "download")]
impl Tree {
    /// Fetches the package database of the tree's year from the first of
    /// `repositories` that has it, checks its signature against `keys`
    /// and its checksum, and keeps it with its index.
    pub fn fetch_tlpdb(
        &self,
        repositories: &[crate::repo::Repository],
        keys: &[crate::openpgp::PublicKey],
    ) -> Result<Index, Error> {
        use crate::repo::{self, sha512_hex};
        let mut last = None;
        for r in repositories {
            let sum = match r.get("tlpkg/texlive.tlpdb.sha512") {
                Ok(s) => s,
                // Without a network, the other repositories do not
                // answer either: no more waiting for them.
                Err(e @ repo::Error::Unreachable { .. }) => return Err(fetch(e)),
                Err(e) => {
                    last = Some(fetch(e));
                    continue;
                }
            };
            // A mirror being synchronised may have a new checksum with the
            // old signature or database: the three files again, from
            // another mirror behind a redirector.
            let mut sum = sum;
            let mut attempts = 1;
            let (asc, text) = loop {
                let asc = r.get("tlpkg/texlive.tlpdb.sha512.asc").map_err(fetch)?;
                let failed = match crate::openpgp::verify(&sum, &asc, keys) {
                    Err(e) => format!("{}: {e}", r.url("tlpkg/texlive.tlpdb.sha512.asc")),
                    Ok(()) => {
                        let want = String::from_utf8_lossy(&sum)
                            .split_whitespace()
                            .next()
                            .unwrap_or_default()
                            .to_ascii_lowercase();
                        let url = r.url("tlpkg/texlive.tlpdb.xz");
                        let xz = r.get("tlpkg/texlive.tlpdb.xz").map_err(fetch)?;
                        match repo::unxz(&xz) {
                            Ok(t) if sha512_hex(&t) == want => break (asc, t),
                            Ok(_) => format!("{url}: its checksum is not the signed one"),
                            Err(e) => format!("{url}: {e}"),
                        }
                    }
                };
                if attempts > repo::RETRIES || !r.is_remote() {
                    return Err(Error::Integrity(format!(
                        "{failed}{}",
                        attempts_note(r, attempts)
                    )));
                }
                r.next_mirror();
                repo::pause(attempts);
                attempts += 1;
                sum = r.get("tlpkg/texlive.tlpdb.sha512").map_err(fetch)?;
            };
            let text = String::from_utf8_lossy(&text);
            let index = Index::parse(&text);
            if index.release() != Some(self.year) {
                last = Some(Error::WrongYear {
                    url: r.base().to_owned(),
                    found: index
                        .release()
                        .map_or_else(|| "(none)".to_owned(), |y| y.to_string()),
                    wanted: self.year,
                });
                continue;
            }
            let _lock = Lock::acquire(&self.root)?;
            let dir = self.root.join("tlpdb");
            let put = |name: &str, data: &[u8]| {
                let p = dir.join(name);
                write_atomically(&p, data).map_err(io(&p))
            };
            put("texlive.tlpdb.sha512", &sum)?;
            put("texlive.tlpdb.sha512.asc", &asc)?;
            put("repository", format!("{}\n", r.base()).as_bytes())?;
            put("texlive.tlpdb", text.as_bytes())?;
            // The index of what was just written.
            let _ = std::fs::remove_file(self.root.join("index.bin"));
            return Ok(self.index().unwrap_or(index));
        }
        Err(last.unwrap_or_else(|| Error::Fetch("no repository".to_owned())))
    }

    /// Installs `package` from `repository`: fetches its archive, checks
    /// it against the index's size and checksum, and puts its run-time
    /// files in place. Returns the archive's size (0 when the package
    /// was already installed at that revision).
    pub fn install(
        &self,
        index: &Index,
        package: &str,
        repository: &crate::repo::Repository,
    ) -> Result<u64, Error> {
        use crate::repo::{self, sha512_hex};
        let info = index
            .package(package)
            .ok_or_else(|| Error::NoPackage(package.to_owned()))?;
        let _lock = Lock::acquire(&self.root)?;
        if self
            .installed()
            .iter()
            .any(|p| p.name == package && p.revision == info.revision)
        {
            return Ok(0);
        }
        let rel = format!("archive/{package}.tar.xz");
        let url = repository.url(&rel);
        // A mirror behind a redirector may be at another state than the
        // one the database came from: the archive again, from another.
        let mut attempts = 1;
        let data = loop {
            let data = repository.get(&rel).map_err(fetch)?;
            if (info.size == 0 || data.len() as u64 == info.size)
                && (info.checksum.is_empty() || sha512_hex(&data) == info.checksum)
            {
                break data;
            }
            if attempts > repo::RETRIES || !repository.is_remote() {
                return Err(Error::Integrity(format!(
                    "{url}: not the archive the package database describes (size or \
                     checksum){}",
                    attempts_note(repository, attempts)
                )));
            }
            repository.next_mirror();
            repo::pause(attempts);
            attempts += 1;
        };
        let tar = repo::unxz(&data).map_err(|e| Error::Integrity(format!("{url}: {e}")))?;
        let wanted: std::collections::HashSet<&str> =
            info.runfiles.iter().map(String::as_str).collect();
        let tmp = self
            .root
            .join(format!(".tmp-{}-{package}", retex_kpath::process_id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut files = Vec::new();
        let mut archive = tar::Archive::new(&tar[..]);
        let bad = |e: std::io::Error| Error::Integrity(format!("{url}: {e}"));
        for entry in archive.entries().map_err(bad)? {
            let mut entry = entry.map_err(bad)?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let name = entry
                .path()
                .map_err(bad)?
                .to_string_lossy()
                .replace('\\', "/");
            // Relocatable packages (most) have their files relative to
            // texmf-dist (`tex/latex/...`), others `texmf-dist/...`.
            let path = if let Some(rest) = name.strip_prefix("RELOC/") {
                format!("texmf-dist/{rest}")
            } else if name.starts_with("texmf-dist/") {
                name
            } else {
                format!("texmf-dist/{name}")
            };
            // Only the run-time files the database lists: never
            // binaries, documentation or paths outside the tree.
            if !wanted.contains(path.as_str()) || path.split('/').any(|c| c == "..") {
                continue;
            }
            let dest = tmp.join(&path);
            if let Some(d) = dest.parent() {
                std::fs::create_dir_all(d).map_err(io(d))?;
            }
            let mut out = std::fs::File::create(&dest).map_err(io(&dest))?;
            std::io::copy(&mut entry, &mut out).map_err(io(&dest))?;
            files.push(path);
        }
        for f in &files {
            let dest = self.file(f);
            if let Some(d) = dest.parent() {
                std::fs::create_dir_all(d).map_err(io(d))?;
            }
            std::fs::rename(tmp.join(f), &dest).map_err(io(&dest))?;
        }
        let _ = std::fs::remove_dir_all(&tmp);
        let mut list = self.installed();
        list.retain(|p| p.name != package);
        list.push(InstalledPackage {
            name: package.to_owned(),
            revision: info.revision,
            checksum: info.checksum.to_owned(),
            time: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            bytes: data.len() as u64,
        });
        self.write_installed(&list)?;
        self.after_install(index, package)?;
        Ok(data.len() as u64)
    }
}

#[cfg(feature = "download")]
fn attempts_note(r: &crate::repo::Repository, attempts: u32) -> String {
    crate::repo::attempts_note(r.mirror().as_deref(), attempts)
}

/// Writes `path` through a temporary file and a rename.
pub(crate) fn write_atomically(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension(format!("tmp{}", retex_kpath::process_id()));
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(data)?;
    drop(f);
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn remove_empty_parents(file: &Path, root: &Path) {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d == root || std::fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}

/// The tree's lock: a file made with `create_new`, so that two retex
/// processes (an editor and `--watch`, parallel CI jobs) change the tree
/// one after the other. A lock older than half an hour is taken to be
/// left behind by a process that died. In WebAssembly, every lock is: a
/// host runs one instance of the module on a file system at a time, and
/// a lock found there is one of an instance it stopped.
pub struct Lock(PathBuf);

impl Lock {
    /// Waits for the lock of `root` and takes it.
    pub fn acquire(root: &Path) -> Result<Lock, Error> {
        std::fs::create_dir_all(root).map_err(io(root))?;
        let path = root.join("lock");
        let start = std::time::Instant::now();
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", retex_kpath::process_id());
                    return Ok(Lock(path));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = cfg!(target_family = "wasm")
                        || std::fs::metadata(&path)
                            .and_then(|m| m.modified())
                            .ok()
                            .and_then(|t| t.elapsed().ok())
                            .is_some_and(|age| age.as_secs() > 1800);
                    if stale {
                        let _ = std::fs::remove_file(&path);
                    } else if start.elapsed().as_secs() > 2000 {
                        return Err(io(&path)(e));
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
                Err(e) => return Err(io(&path)(e)),
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(all(test, feature = "download"))]
mod tests {
    use super::*;
    use crate::openpgp;
    use crate::repo::Repository;

    fn test_keys() -> Vec<openpgp::PublicKey> {
        openpgp::parse_keyring(include_bytes!("../testdata/test-key.gpg"))
    }

    fn repo() -> Repository {
        Repository::new(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/repo"))
    }

    fn cache(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("retex-texlive-tree-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn fetch_and_install() {
        let c = cache("install");
        let tree = Tree::new(&c, 2025);
        assert!(tree.index().is_none());
        // TeX Live's key did not sign the test repository.
        let e = tree
            .fetch_tlpdb(&[repo()], &openpgp::texlive_keys())
            .unwrap_err();
        assert!(matches!(e, Error::Integrity(_)), "{e}");
        let index = tree.fetch_tlpdb(&[repo()], &test_keys()).unwrap();
        assert_eq!(index.release(), Some(2025));
        assert_eq!(tree.repository().as_deref(), Some(repo().base()));
        assert!(c.join("2025/index.bin").is_file());
        // Another year.
        let e = Tree::new(&c, 2026)
            .fetch_tlpdb(&[repo()], &test_keys())
            .unwrap_err();
        assert!(matches!(e, Error::WrongYear { .. }), "{e}");

        let bytes = tree.install(&index, "demo", &repo()).unwrap();
        assert!(bytes > 0);
        let sty = tree.file("texmf-dist/tex/latex/demo/demo.sty");
        assert!(
            std::fs::read_to_string(&sty)
                .unwrap()
                .contains("\\def\\demo")
        );
        // Documentation and tlpobj files are not run-time files.
        assert!(!c.join("2025/texmf-dist/doc").exists());
        assert!(!c.join("2025/tlpkg").exists());
        let list = tree.installed();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].name.as_str(), list[0].revision), ("demo", 42));
        // Installed already.
        assert_eq!(tree.install(&index, "demo", &repo()).unwrap(), 0);
        // A checksum that does not match.
        let e = tree.install(&index, "broken", &repo()).unwrap_err();
        assert!(matches!(e, Error::Integrity(_)), "{e}");
        assert!(!c.join("2025/texmf-dist/tex/latex/broken").exists());
        assert!(matches!(
            tree.install(&index, "nosuch", &repo()),
            Err(Error::NoPackage(_))
        ));
        // The index is read back from index.bin.
        let again = tree.index().unwrap();
        assert_eq!(again.package("demo"), index.package("demo"));

        tree.remove("demo", &index).unwrap();
        assert!(!sty.exists());
        assert!(tree.installed().is_empty());
        assert!(!c.join("2025/lock").exists());
        std::fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn an_own_tree_and_its_generated_files() {
        let c = cache("own");
        let tree = Tree::new(&c, 2025);
        let index = tree.fetch_tlpdb(&[repo()], &test_keys()).unwrap();
        assert!(!tree.is_complete());
        for p in crate::generated::BOOTSTRAP {
            tree.install(&index, p, &repo()).unwrap();
        }
        assert!(tree.texmf_cnf().is_file());
        tree.generate(&index).unwrap();
        assert!(tree.is_complete());
        let config = c.join("2025/texmf-var/tex/generic/config");
        let dat = std::fs::read_to_string(config.join("language.dat")).unwrap();
        assert!(dat.starts_with(
            "% Generated by retex from the package database of TeX Live 2025\n% language.us\n"
        ));
        // Every AddHyphen line of the database, installed or not.
        assert!(
            dat.ends_with("% from hyphen-demo:\ndemoish loadhyph-demo.tex\n=demo-x\n"),
            "{dat}"
        );
        let lua = std::fs::read_to_string(config.join("language.dat.lua")).unwrap();
        assert!(
            lua.contains("\t\tpatterns = 'hyph-demo.pat.txt',\n"),
            "{lua}"
        );
        let def = std::fs::read_to_string(config.join("language.def")).unwrap();
        assert!(def.contains("\\addlanguage{demo-x}{loadhyph-demo.tex}{}{2}{3}\n"));
        // The font map has the maps of installed packages only.
        let map = c.join("2025/texmf-var/fonts/map/pdftex/updmap/pdftex.map");
        assert!(!std::fs::read_to_string(&map).unwrap().contains("demo10"));
        tree.install(&index, "demo", &repo()).unwrap();
        let text = std::fs::read_to_string(&map).unwrap();
        assert!(
            text.contains("% demo.map (from demo)\ndemo10 Demo-Regular <demo10.pfb\n"),
            "{text}"
        );
        // The file database lists what was installed.
        let ls_r = std::fs::read_to_string(c.join("2025/texmf-dist/ls-R")).unwrap();
        assert!(
            ls_r.contains("./tex/latex/demo:\ndemo.cfg\ndemo.sty\n"),
            "{ls_r}"
        );
        assert!(ls_r.contains("./web2c:\ntexmf.cnf\n"), "{ls_r}");
        std::fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn a_mirror_out_of_step_then_a_good_one() {
        use crate::testserver::{Reply, Server, repo_file};
        // The first mirror the redirector names has a new checksum with
        // the old signature, and its archives are not the database's.
        let s = Server::start(|path, n| {
            if let Some(rel) = path.strip_prefix("/r/") {
                let m = if n == 0 { "stale" } else { "good" };
                return Reply::Redirect(format!("/{m}/{rel}"));
            }
            let (mirror, rel) = path[1..].split_once('/').unwrap();
            let Some(data) = repo_file(rel) else {
                return Reply::Status(404);
            };
            match (mirror, rel) {
                ("stale", "tlpkg/texlive.tlpdb.sha512") => Reply::Body(
                    String::from_utf8(data)
                        .unwrap()
                        .replacen('f', "e", 1)
                        .into(),
                ),
                ("stale", r) if r.starts_with("archive/") => Reply::Body(b"old".to_vec()),
                _ => Reply::Body(data),
            }
        });
        let c = cache("mirrors");
        let tree = Tree::new(&c, 2025);
        let r = Repository::new(&format!("{}/r", s.base));
        let index = tree
            .fetch_tlpdb(std::slice::from_ref(&r), &test_keys())
            .unwrap();
        assert_eq!(index.release(), Some(2025));
        assert_eq!(r.mirror(), Some(format!("{}/good", s.base)));
        // The redirector is recorded, not the mirror.
        assert_eq!(tree.repository(), Some(r.base().to_owned()));
        let log = s.log();
        assert_eq!(
            log[..4],
            [
                "/r/tlpkg/texlive.tlpdb.sha512",
                "/stale/tlpkg/texlive.tlpdb.sha512",
                "/stale/tlpkg/texlive.tlpdb.sha512.asc",
                "/r/tlpkg/texlive.tlpdb.sha512"
            ]
        );
        assert!(
            log[3..].iter().all(|p| !p.starts_with("/stale/")),
            "{log:?}"
        );
        // An archive: from the good mirror, without the redirector.
        let before = s.log().len();
        assert!(tree.install(&index, "demo", &r).unwrap() > 0);
        assert_eq!(s.log()[before..], ["/good/archive/demo.tar.xz"]);
        // An archive that does not match on the stale mirror: from the
        // good one after a retry.
        r.next_mirror();
        let before = s.log().len();
        assert!(tree.install(&index, "hyphen-base", &r).unwrap() > 0);
        assert_eq!(
            s.log()[before..],
            [
                "/r/archive/hyphen-base.tar.xz",
                "/stale/archive/hyphen-base.tar.xz",
                "/r/archive/hyphen-base.tar.xz",
                "/good/archive/hyphen-base.tar.xz"
            ]
        );
        // Signatures that never match: the error names the mirror.
        let bad = Server::start(|path, _| {
            if let Some(rel) = path.strip_prefix("/r/") {
                return Reply::Redirect(format!("/m/{rel}"));
            }
            let rel = path.strip_prefix("/m/").unwrap_or_default();
            match repo_file(rel) {
                Some(d) if rel == "tlpkg/texlive.tlpdb.sha512" => {
                    Reply::Body(String::from_utf8(d).unwrap().replacen('f', "e", 1).into())
                }
                Some(d) => Reply::Body(d),
                None => Reply::Status(404),
            }
        });
        let r = Repository::new(&format!("{}/r", bad.base));
        let e = Tree::new(&c, 2025)
            .fetch_tlpdb(&[r], &test_keys())
            .unwrap_err()
            .to_string();
        assert!(
            e.ends_with(&format!(
                "(from the mirror {}/m, the last of 4 attempts)",
                bad.base
            )),
            "{e}"
        );
        std::fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn a_changed_database_is_refused() {
        let c = cache("tampered");
        let src = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/repo");
        let copy = c.join("repo");
        std::fs::create_dir_all(copy.join("tlpkg")).unwrap();
        for f in ["texlive.tlpdb.xz", "texlive.tlpdb.sha512.asc"] {
            std::fs::copy(format!("{src}/tlpkg/{f}"), copy.join("tlpkg").join(f)).unwrap();
        }
        let sum = std::fs::read_to_string(format!("{src}/tlpkg/texlive.tlpdb.sha512")).unwrap();
        let changed = sum.replacen('f', "e", 1);
        std::fs::write(copy.join("tlpkg/texlive.tlpdb.sha512"), changed).unwrap();
        let tree = Tree::new(&c, 2025);
        let e = tree
            .fetch_tlpdb(&[Repository::new(&copy.to_string_lossy())], &test_keys())
            .unwrap_err();
        assert!(matches!(e, Error::Integrity(_)), "{e}");
        assert!(!tree.tlpdb().exists());
        std::fs::remove_dir_all(&c).unwrap();
    }
}
