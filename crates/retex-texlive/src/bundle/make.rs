//! Making a bundle (`retex bundle`, `docs/design/bundles.md`, sections
//! 4 to 6): the packages' run-time files, the generated files, the
//! licences, the GPL packages' sources and the manifest, written as a
//! tar with sorted paths, modification time 0 and owner 0, compressed
//! with xz at preset 9 in one block.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use super::entry::{self, Entry};
use super::list::excluded;
use super::lock::{self, Lock, Locked};
use super::read::sha256_hex;
use crate::repo::{self, Repository, sha512_hex};

/// Where the run-time files come from.
#[derive(Debug, Clone)]
pub enum Source {
    /// The packages' containers, from the repository of the [`Fetcher`].
    Repository,
    /// An installed TeX Live at this root (with `texmf-dist/` and
    /// `tlpkg/texlive.tlpdb`): its files, which are those of the
    /// installed revisions. The documentation and source containers
    /// still come from the repository.
    Installed(PathBuf),
}

/// Fetches containers: from a directory of containers kept from earlier
/// runs, else from a repository (and keeps them in that directory).
#[derive(Debug, Clone)]
pub struct Fetcher {
    /// The repository.
    pub repository: Repository,
    /// The directory of kept containers (`--containers`).
    pub containers: Option<PathBuf>,
}

impl Fetcher {
    /// The container `kind` (`""`, `".doc"` or `".source"`) of `name`
    /// at `revision`, whose SHA-512 checksum must be `checksum`.
    pub fn get(
        &self,
        name: &str,
        kind: &str,
        revision: u32,
        checksum: &str,
    ) -> Result<Vec<u8>, String> {
        if let Some(data) = self.kept(name, kind, revision, checksum) {
            return Ok(data);
        }
        let file = format!("{name}{kind}.r{revision}.tar.xz");
        let rel = format!("archive/{name}{kind}.tar.xz");
        // The checksum comes from the package database the repository
        // served, or from a lock that agrees with it. Another one means a
        // mirror at another state, behind a redirector.
        let mut attempts = 1;
        loop {
            let data = self.repository.get(&rel).map_err(|e| e.to_string())?;
            if sha512_hex(&data) == checksum {
                if let Some(dir) = &self.containers {
                    let _ = std::fs::create_dir_all(dir);
                    let _ = crate::tree::write_atomically(&dir.join(&file), &data);
                }
                return Ok(data);
            }
            if attempts > repo::RETRIES || !self.repository.is_remote() {
                return Err(format!(
                    "{}: not revision {revision} of `{name}` (another checksum){}",
                    self.repository.url(&rel),
                    repo::attempts_note(self.repository.mirror().as_deref(), attempts)
                ));
            }
            self.repository.next_mirror();
            repo::pause(attempts);
            attempts += 1;
        }
    }

    /// The container of [`Fetcher::get`] when the directory of kept
    /// containers has it, with that checksum.
    fn kept(&self, name: &str, kind: &str, revision: u32, checksum: &str) -> Option<Vec<u8>> {
        let dir = self.containers.as_ref()?;
        let data = std::fs::read(dir.join(format!("{name}{kind}.r{revision}.tar.xz"))).ok()?;
        (sha512_hex(&data) == checksum).then_some(data)
    }

    /// The documentation or source container of `name` at a locked
    /// `revision` that the package database no longer describes, from the
    /// directory of kept containers. The lock has no checksum for it: its
    /// own entry must be of that revision, and the checksum of the archive
    /// covers what is taken from it.
    fn kept_of_revision(&self, name: &str, kind: &str, revision: u32) -> Result<Vec<u8>, String> {
        let file = format!("{name}{kind}.r{revision}.tar.xz");
        let data = self
            .containers
            .as_ref()
            .and_then(|dir| std::fs::read(dir.join(&file)).ok())
            .ok_or_else(|| {
                format!(
                    "the repository has another revision of `{name}`, and the directory of \
                     containers (--containers) lacks {file}"
                )
            })?;
        let of_revision = unpack(&data)?.1.is_some_and(|t| {
            t.lines()
                .any(|l| l.strip_prefix("revision ") == Some(revision.to_string().as_str()))
        });
        if of_revision {
            Ok(data)
        } else {
            Err(format!("{file} is not revision {revision} of `{name}`"))
        }
    }
}

/// What to make.
#[derive(Debug, Clone)]
pub struct Input<'a> {
    /// The bundle's name (`core`).
    pub name: &'a str,
    /// Its TeX Live year.
    pub year: u16,
    /// The text of the package database the packages are taken from:
    /// the repository's, or the installed TeX Live's.
    pub tlpdb: &'a str,
    /// Where it comes from (for the manifest and the lock).
    pub tlpdb_url: &'a str,
    /// The repository's package database, for the documentation and
    /// source containers, when `tlpdb` is an installed one.
    pub repository_tlpdb: Option<&'a str>,
    /// The packages.
    pub packages: &'a BTreeSet<String>,
    /// The exclusions.
    pub exclude: &'a [String],
    /// The directory of the generic licence texts (`LPPL-1.3c.txt`, ...).
    pub licences: &'a Path,
    /// Where the run-time files come from.
    pub source: Source,
    /// How containers are fetched.
    pub fetcher: &'a Fetcher,
    /// Where the archive goes.
    pub out: &'a Path,
    /// The lock to follow: its revisions must be the ones found.
    pub locked: Option<&'a Lock>,
    /// Whether each package is also compressed alone, for the report's
    /// sizes ([`PackageReport::xz_bytes`]); this doubles the time.
    pub sizes: bool,
}

/// A package in the report.
#[derive(Debug, Clone, Default)]
pub struct PackageReport {
    /// Its name.
    pub name: String,
    /// Its revision.
    pub revision: u32,
    /// Its runfiles container's checksum.
    pub container_sha512: String,
    /// Its licence identifiers (`catalogue-license`).
    pub licence: Vec<String>,
    /// The licence files of the archive that apply to it.
    pub licence_files: Vec<String>,
    /// The licences of its files, when TeX Live gives none for the
    /// package.
    pub file_licences: Vec<FileLicence>,
    /// The run-time files shipped, and their bytes.
    pub files: usize,
    /// Their size.
    pub bytes: u64,
    /// The run-time files left out.
    pub excluded: usize,
    /// Its size alone, compressed with xz (0 unless [`Input::sizes`]).
    pub xz_bytes: u64,
}

/// The licence of files of a package that has no `catalogue-license`: a
/// `[[files]]` table of `files.toml` in the directory of the licence
/// texts, and of `MANIFEST.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileLicence {
    /// The package.
    pub package: String,
    /// The licence identifier; [`UNKNOWN`] for files no table names.
    pub licence: String,
    /// The licence texts that apply.
    pub licence_files: Vec<String>,
    /// Where the licence comes from (the file's header).
    pub basis: String,
    /// The files, by their paths in the bundle; a path ending in `/`
    /// stands for the files of the directory.
    pub paths: Vec<String>,
}

/// The licence of a file that nothing gives a licence for.
pub const UNKNOWN: &str = "unknown";

/// The tables of `files.toml` in `dir` (none without the file).
fn file_licences(dir: &Path) -> Result<Vec<FileLicence>, String> {
    let path = dir.join("files.toml");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_err(&path)(e)),
    };
    let bad = |e: String| format!("{}: {e}", path.display());
    let doc = super::toml::parse(&text).map_err(bad)?;
    doc.tables("files")
        .map(|t| {
            let need = |k: &str| {
                t.str(k)
                    .map(str::to_owned)
                    .ok_or_else(|| bad(format!("a [[files]] table without `{k}`")))
            };
            Ok(FileLicence {
                package: need("package")?,
                licence: need("licence")?,
                licence_files: t.list("licence-files"),
                basis: need("basis")?,
                paths: t.list("paths"),
            })
        })
        .collect()
}

/// What [`make`] made.
#[derive(Debug, Clone)]
pub struct Report {
    /// The archive.
    pub archive: PathBuf,
    /// The lock that describes it.
    pub lock: Lock,
    /// The size of the uncompressed tar.
    pub tar_bytes: u64,
    /// The files in the archive.
    pub files: usize,
    /// The packages.
    pub packages: Vec<PackageReport>,
    /// What deserves a look (licences without a text, sources that are
    /// not of the bundle's revision).
    pub warnings: Vec<String>,
}

/// The generic licence texts, by `catalogue-license` identifier.
fn generic_licence(id: &str) -> &'static [&'static str] {
    match id {
        // (`lppl1`: float and natbib, under version 1 or any later one.)
        "lppl" | "lppl1" | "lppl1.3" | "lppl1.3a" | "lppl1.3c" => &["LPPL-1.3c.txt"],
        "lppl1.2" => &["LPPL-1.2.txt"],
        "gpl" => &["GPL-2.0.txt", "GPL-3.0.txt"],
        "gpl2" | "gpl2+" => &["GPL-2.0.txt"],
        "gpl3" | "gpl3+" => &["GPL-3.0.txt"],
        "lgpl" | "lgpl2.1" => &["LGPL-2.1.txt"],
        "ofl" => &["OFL-1.1.txt"],
        // The permission notice; each package's copyright line is in its
        // own files.
        "mit" => &["MIT.txt"],
        "gfl" => &["GUST-Font-License.txt"],
        "knuth" => &["Knuth.txt"],
        "pd" => &["Public-Domain.txt"],
        // The FDL covers manuals, which bundles do not ship.
        "fdl" => &[],
        _ => &[],
    }
}

/// Licence texts that a package's `other-free` licence means.
fn other_free(package: &str) -> &'static [&'static str] {
    match package {
        "unicode-data" => &["Unicode-DFS.txt"],
        "ulem" => &["ulem.txt"],
        _ => &[],
    }
}

/// The licences of the files `shipped` of `package`, which has no
/// `catalogue-license`, from `tables`: the package's tables, without the
/// `texmf-dist` files that are not shipped, and the files that no table
/// names as [`UNKNOWN`], with a warning.
fn licences_of(
    package: &str,
    shipped: &BTreeSet<&str>,
    tables: &[FileLicence],
    warnings: &mut Vec<String>,
) -> Vec<FileLicence> {
    let mut left = shipped.clone();
    let mut out = Vec::new();
    for t in tables.iter().filter(|t| t.package == package) {
        let mut t = t.clone();
        t.paths.retain(|p| {
            if p.ends_with('/') {
                let before = left.len();
                left.retain(|f| !f.starts_with(p.as_str()));
                return left.len() < before;
            }
            // The generated files (texmf-var) come from no container.
            left.remove(p.as_str()) || p.starts_with("texmf-var/")
        });
        if !t.paths.is_empty() {
            out.push(t);
        }
    }
    if !left.is_empty() {
        let paths: Vec<String> = left.into_iter().map(str::to_owned).collect();
        warnings.push(format!(
            "`{package}`: no licence is known for {}",
            paths.join(", ")
        ));
        out.push(FileLicence {
            package: package.to_owned(),
            licence: UNKNOWN.to_owned(),
            basis: "neither TeX Live's database nor files.toml gives one".to_owned(),
            paths,
            ..FileLicence::default()
        });
    }
    out
}

/// Whether a licence identifier asks for the source with the program: the
/// GPL and the LGPL, and the first LPPL (float's and natbib's files "may
/// not be distributed without" their source).
fn needs_source(id: &str) -> bool {
    id.starts_with("gpl") || id.starts_with("lgpl") || id == "lppl1"
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

fn put(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(io_err(d))?;
    }
    std::fs::write(path, data).map_err(io_err(path))
}

/// The files of a container by path, and its `tlpkg/tlpobj/` entry.
type Unpacked = (BTreeMap<String, Vec<u8>>, Option<String>);

/// The files of the container `data` (`.tar.xz`) under `texmf-dist/`
/// (`RELOC/` mapped), and its `tlpkg/tlpobj/` entry.
fn unpack(data: &[u8]) -> Result<Unpacked, String> {
    use std::io::Read;
    let tar = repo::unxz(data).map_err(|e| e.to_string())?;
    let mut files = BTreeMap::new();
    let mut tlpobj = None;
    let mut archive = tar::Archive::new(&tar[..]);
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let name = entry
            .path()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        if name.split('/').any(|c| c == "..") {
            continue;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if name.starts_with("tlpkg/tlpobj/") && name.ends_with(".tlpobj") {
            tlpobj = Some(String::from_utf8_lossy(&bytes).into_owned());
            continue;
        }
        let path = if let Some(rest) = name.strip_prefix("RELOC/") {
            format!("texmf-dist/{rest}")
        } else if name.starts_with("texmf-dist/") {
            name
        } else {
            format!("texmf-dist/{name}")
        };
        files.insert(path, bytes);
    }
    Ok((files, tlpobj))
}

/// Compresses `data` with xz, preset 9, one block.
pub fn xz(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut w = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(9))?;
    w.write_all(data)?;
    w.finish()
}

/// Makes the bundle that `input` describes: `retex-NAME-YEAR.tar.xz`
/// and its `.sha256` in `input.out`.
pub fn make(input: &Input) -> Result<Report, String> {
    let label = format!("retex-{}-{}", input.name, input.year);
    let entries = entry::parse(input.tlpdb);
    let repo_entries = input.repository_tlpdb.map(entry::parse);
    let index = crate::Index::parse(input.tlpdb);
    if index.release() != Some(input.year) {
        return Err(format!(
            "{}: the package database of TeX Live {}, not {}",
            input.tlpdb_url,
            index
                .release()
                .map_or_else(|| "(no year)".to_owned(), |y| y.to_string()),
            input.year
        ));
    }
    std::fs::create_dir_all(input.out).map_err(io_err(input.out))?;
    let stage_top = input
        .out
        .join(format!(".stage-{label}-{}", retex_kpath::process_id()));
    let _ = std::fs::remove_dir_all(&stage_top);
    let stage = stage_top.join(&label);
    let result = make_in(
        input,
        &label,
        &stage,
        &entries,
        repo_entries.as_ref(),
        &index,
    );
    let _ = std::fs::remove_dir_all(&stage_top);
    result
}

/// Before anything is fetched: the packages of `lock` whose revision or
/// container checksum in the repository's database (`entries`) is not
/// the lock's, and whose locked container is not in the directory of
/// kept containers, make an error that names them. TeX Live's
/// repository has only the latest revision of each package, so that
/// their locked containers cannot come from it.
fn locked_check(
    input: &Input,
    lock: &Lock,
    entries: &BTreeMap<String, Entry>,
) -> Result<(), String> {
    let mut moved = Vec::new();
    for name in input.packages {
        let Some(p) = lock.packages.iter().find(|p| &p.name == name) else {
            return Err(format!("`{name}` is not in the lock"));
        };
        let current = entries.get(name);
        let same = current.is_some_and(|e| {
            e.revision == p.revision
                && (p.container_sha512.is_empty() || e.run.checksum == p.container_sha512)
        });
        if same
            || input
                .fetcher
                .kept(name, "", p.revision, &p.container_sha512)
                .is_some()
        {
            continue;
        }
        moved.push(match current {
            None => format!("`{name}` (lock r{}, not in the repository)", p.revision),
            Some(e) if e.revision == p.revision => format!(
                "`{name}` (lock r{}, repository r{} with another container checksum)",
                p.revision, e.revision
            ),
            Some(e) => format!(
                "`{name}` (lock r{}, repository r{})",
                p.revision, e.revision
            ),
        });
    }
    if moved.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} has other revisions than the lock: {}. The repository has only the latest \
         revision of each package; the locked containers can come from a directory of \
         containers of those revisions (--containers), from a repository or snapshot of \
         the lock's date (--from), or the bundle from its published archive, the \
         canonical copy",
        input.tlpdb_url,
        moved.join(", ")
    ))
}

#[allow(clippy::too_many_arguments)]
fn make_in(
    input: &Input,
    label: &str,
    stage: &Path,
    entries: &BTreeMap<String, Entry>,
    repo_entries: Option<&BTreeMap<String, Entry>>,
    index: &crate::Index,
) -> Result<Report, String> {
    if let (Source::Repository, Some(lock)) = (&input.source, input.locked) {
        locked_check(input, lock, entries)?;
    }
    let mut warnings = Vec::new();
    let by_file = file_licences(input.licences)?;
    let mut reports = Vec::new();
    let mut tlpdb = format!(
        "name 00texlive.config\ncategory TLCore\ndepend release/{}\n\n",
        input.year
    );
    let mut installed = String::new();
    let mut sources = Vec::new();
    for name in input.packages {
        let entry = entries
            .get(name)
            .ok_or_else(|| format!("no TeX Live package `{name}` in {}", input.tlpdb_url))?;
        let (entry, files) = match &input.source {
            Source::Repository => {
                let (revision, checksum) = match input.locked {
                    Some(l) => {
                        let p = l
                            .packages
                            .iter()
                            .find(|p| &p.name == name)
                            .ok_or_else(|| format!("`{name}` is not in the lock"))?;
                        (p.revision, p.container_sha512.clone())
                    }
                    None => (entry.revision, entry.run.checksum.clone()),
                };
                let data = input
                    .fetcher
                    .get(name, "", revision, &checksum)
                    .map_err(|e| format!("`{name}`: {e}"))?;
                let (files, tlpobj) = unpack(&data).map_err(|e| format!("`{name}`: {e}"))?;
                // A locked revision that the database no longer has: the
                // container's own entry (`tlpkg/tlpobj/`) describes it.
                let own = tlpobj.and_then(|t| entry::parse(&t).remove(name));
                let mut e = if revision == entry.revision {
                    let mut e = entry.clone();
                    if let Some(o) = &own {
                        e.take_licence(o);
                    }
                    e
                } else {
                    own.filter(|e| e.revision == revision && !e.runfiles.is_empty())
                        .ok_or_else(|| {
                            format!("`{name}`: its container of revision {revision} has no entry")
                        })?
                };
                e.run.checksum = checksum;
                e.run.size = data.len() as u64;
                e.describe_container();
                (e, files)
            }
            Source::Installed(root) => {
                if let Some(l) = input.locked
                    && let Some(p) = l.packages.iter().find(|p| &p.name == name)
                    && p.revision != entry.revision
                {
                    return Err(format!(
                        "`{name}`: the lock has revision {}, the installed TeX Live {}",
                        p.revision, entry.revision
                    ));
                }
                let mut files = BTreeMap::new();
                for f in &entry.runfiles {
                    if excluded(f, input.exclude) {
                        continue;
                    }
                    let p = root.join(f);
                    let data = std::fs::read(&p).map_err(|e| {
                        format!(
                            "`{name}`: {}: {e} (is the installation complete?)",
                            p.display()
                        )
                    })?;
                    files.insert(f.clone(), data);
                }
                (entry.clone(), files)
            }
        };
        let wanted: BTreeSet<&str> = entry.runfiles.iter().map(String::as_str).collect();
        let mut report = PackageReport {
            name: name.clone(),
            revision: entry.revision,
            container_sha512: entry.run.checksum.clone(),
            licence: entry.licence.clone(),
            ..PackageReport::default()
        };
        let mut alone = Vec::new();
        let mut shipped = BTreeSet::new();
        for (path, data) in &files {
            // Only the run-time files the entry lists, never binaries.
            if !wanted.contains(path.as_str()) || excluded(path, input.exclude) {
                continue;
            }
            put(&stage.join(path), data)?;
            shipped.insert(path.as_str());
            report.files += 1;
            report.bytes += data.len() as u64;
            alone.extend_from_slice(data);
        }
        report.excluded = entry.runfiles.len() - report.files;
        if input.sizes {
            report.xz_bytes = xz(&alone).map_or(0, |x| x.len() as u64);
        }
        // Licences: the generic texts, then the package's own files.
        if entry.licence.is_empty() {
            report.file_licences = licences_of(name, &shipped, &by_file, &mut warnings);
            for f in &report.file_licences {
                if f.licence != UNKNOWN && !report.licence.contains(&f.licence) {
                    report.licence.push(f.licence.clone());
                }
            }
        }
        let mut generic: Vec<&str> = report
            .file_licences
            .iter()
            .flat_map(|f| f.licence_files.iter().map(String::as_str))
            .collect();
        for id in &entry.licence {
            generic.extend(generic_licence(id));
            if id == "other-free" {
                generic.extend(other_free(name));
            }
        }
        for g in generic {
            let dest = format!("LICENSES/{g}");
            if !stage.join(&dest).is_file() {
                let src = input.licences.join(g);
                let data = std::fs::read(&src).map_err(io_err(&src))?;
                put(&stage.join(&dest), &data)?;
            }
            if !report.licence_files.contains(&dest) {
                report.licence_files.push(dest);
            }
        }
        // The database the documentation and sources are described by.
        let catalog = match (&input.source, repo_entries) {
            (Source::Installed(_), Some(r)) => r.get(name),
            _ => Some(&entry),
        };
        // A locked revision that the database no longer has: its entry, from
        // the run-time container, lists neither documentation nor sources.
        // The database's says whether the package has them.
        let moved = match (&input.source, entries.get(name)) {
            (Source::Repository, Some(now)) if now.revision != entry.revision => Some(now),
            _ => None,
        };
        if let Some(now) = moved
            && now.docfiles.iter().any(|f| entry::is_licence_file(f))
        {
            let data = input
                .fetcher
                .kept_of_revision(name, ".doc", entry.revision)
                .map_err(|e| format!("`{name}`'s documentation: {e}"))?;
            let (docs, _) = unpack(&data).map_err(|e| format!("`{name}`: {e}"))?;
            for (f, d) in docs.iter().filter(|(f, _)| entry::is_licence_file(f)) {
                let base = f.rsplit('/').next().unwrap_or(f);
                let dest = format!("LICENSES/{name}/{base}");
                put(&stage.join(&dest), d)?;
                report.licence_files.push(dest);
            }
        }
        let own: Vec<&String> = catalog
            .map(|c| {
                c.docfiles
                    .iter()
                    .filter(|f| entry::is_licence_file(f))
                    .collect()
            })
            .unwrap_or_default();
        if let (Some(c), false) = (catalog, own.is_empty())
            && let Some(doc) = &c.doc
        {
            if c.revision != entry.revision {
                warnings.push(format!(
                    "`{name}`: its licence files are from revision {}, the bundle has {}",
                    c.revision, entry.revision
                ));
            }
            let data = input
                .fetcher
                .get(name, ".doc", c.revision, &doc.checksum)
                .map_err(|e| format!("`{name}`'s documentation: {e}"))?;
            let (docs, _) = unpack(&data).map_err(|e| format!("`{name}`: {e}"))?;
            for f in own {
                let base = f.rsplit('/').next().unwrap_or(f);
                if let Some(d) = docs.get(f.as_str()) {
                    let dest = format!("LICENSES/{name}/{base}");
                    put(&stage.join(&dest), d)?;
                    report.licence_files.push(dest);
                }
            }
        }
        if report.licence_files.is_empty() && !entry.licence.is_empty() {
            warnings.push(format!(
                "`{name}` ({}): no licence text in the bundle",
                entry.licence.join(" ")
            ));
        }
        // The source of the packages whose licence asks for it.
        if entry.licence.iter().any(|l| needs_source(l))
            && let Some(c) = catalog
            && let Some(src) = &c.src
        {
            if c.revision != entry.revision {
                warnings.push(format!(
                    "`{name}`: its sources are from revision {}, the bundle has {}",
                    c.revision, entry.revision
                ));
            }
            let data = input
                .fetcher
                .get(name, ".source", c.revision, &src.checksum)
                .map_err(|e| format!("`{name}`'s sources: {e}"))?;
            let dest = format!("sources/{name}.source.r{}.tar.xz", c.revision);
            put(&stage.join(&dest), &data)?;
            sources.push(dest);
        }
        if let Some(now) = moved
            && now.src.is_some()
            && entry.licence.iter().any(|l| needs_source(l))
        {
            let data = input
                .fetcher
                .kept_of_revision(name, ".source", entry.revision)
                .map_err(|e| format!("`{name}`'s sources: {e}"))?;
            let dest = format!("sources/{name}.source.r{}.tar.xz", entry.revision);
            put(&stage.join(&dest), &data)?;
            sources.push(dest);
        }
        tlpdb.push_str(&run_time_entry(&entry.text));
        tlpdb.push('\n');
        installed.push_str(&format!(
            "{name}\t{}\t{}\t0\t{}\n",
            entry.revision, entry.run.checksum, entry.run.size
        ));
        reports.push(report);
    }
    let tree = crate::Tree::at(stage, input.year);
    if !tree.texmf_cnf().is_file() {
        return Err("a bundle needs the package `kpathsea` (texmf.cnf)".to_owned());
    }
    if !stage
        .join("texmf-dist/tex/generic/config/language.us")
        .is_file()
    {
        return Err("a bundle needs the package `hyphen-base` (language.us)".to_owned());
    }
    // The generated files, as for retex's own tree: the font map from the
    // bundle's packages, the languages from the whole database.
    let installed_tsv = stage.join("installed.tsv");
    put(&installed_tsv, installed.as_bytes())?;
    tree.generate(index).map_err(|e| e.to_string())?;
    std::fs::remove_file(&installed_tsv).map_err(io_err(&installed_tsv))?;
    put(&stage.join("tlpkg/texlive.tlpdb"), tlpdb.as_bytes())?;
    put(
        &stage.join("MANIFEST.toml"),
        manifest(input, &reports, &sources).as_bytes(),
    )?;
    // The tar.
    let mut paths = Vec::new();
    walk(stage, "", &mut paths).map_err(io_err(stage))?;
    paths.sort();
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    let set = |h: &mut tar::Header, kind: tar::EntryType, mode: u32, size: u64| {
        h.set_entry_type(kind);
        h.set_mode(mode);
        h.set_size(size);
        h.set_uid(0);
        h.set_gid(0);
        h.set_mtime(0);
    };
    set(&mut header, tar::EntryType::Directory, 0o755, 0);
    builder
        .append_data(&mut header, format!("{label}/"), std::io::empty())
        .map_err(|e| e.to_string())?;
    let mut files = 0;
    for (rel, is_dir) in &paths {
        let mut header = tar::Header::new_gnu();
        if *is_dir {
            set(&mut header, tar::EntryType::Directory, 0o755, 0);
            builder
                .append_data(&mut header, format!("{label}/{rel}/"), std::io::empty())
                .map_err(|e| e.to_string())?;
        } else {
            let p = stage.join(rel);
            let data = std::fs::read(&p).map_err(io_err(&p))?;
            set(
                &mut header,
                tar::EntryType::Regular,
                0o644,
                data.len() as u64,
            );
            builder
                .append_data(&mut header, format!("{label}/{rel}"), &data[..])
                .map_err(|e| e.to_string())?;
            files += 1;
        }
    }
    let tar = builder.into_inner().map_err(|e| e.to_string())?;
    let tar_sha256 = sha256_hex(&tar);
    let archive = xz(&tar).map_err(|e| e.to_string())?;
    let archive_sha256 = sha256_hex(&archive);
    let file = lock::archive_name(input.name, input.year);
    let path = input.out.join(&file);
    crate::tree::write_atomically(&path, &archive).map_err(io_err(&path))?;
    let sum = input.out.join(format!("{file}.sha256"));
    put(&sum, format!("{archive_sha256}  {file}\n").as_bytes())?;
    let lock = Lock {
        name: input.name.to_owned(),
        year: input.year,
        tlpdb_url: input.tlpdb_url.to_owned(),
        tlpdb_sha512: sha512_hex(input.tlpdb.as_bytes()),
        exclude: input.exclude.to_vec(),
        tar_sha256,
        archive_sha256,
        archive_bytes: archive.len() as u64,
        packages: reports
            .iter()
            .map(|r| Locked {
                name: r.name.clone(),
                revision: r.revision,
                container_sha512: r.container_sha512.clone(),
            })
            .collect(),
    };
    Ok(Report {
        archive: path,
        lock,
        tar_bytes: tar.len() as u64,
        files,
        packages: reports,
        warnings,
    })
}

/// The lines of a package's entry that a bundle's database keeps: its
/// name, revision, container, licence, `execute` lines and run-time
/// files (not its descriptions, documentation and source files).
fn run_time_entry(text: &str) -> String {
    let mut out = String::new();
    let mut keep_block = false;
    for line in text.lines() {
        if line.starts_with(' ') {
            if keep_block {
                out.push_str(line);
                out.push('\n');
            }
            continue;
        }
        let key = line.split(' ').next().unwrap_or_default();
        keep_block = key == "runfiles";
        if matches!(
            key,
            "name"
                | "category"
                | "revision"
                | "containersize"
                | "containerchecksum"
                | "execute"
                | "catalogue-license"
                | "runfiles"
        ) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// The paths under `dir` (relative, with `/`), and whether each is a
/// directory.
fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, bool)>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        let r = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        if e.file_type()?.is_dir() {
            out.push((r.clone(), true));
            walk(&e.path(), &r, out)?;
        } else {
            out.push((r, false));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "make_tests.rs"]
mod tests;

/// The text of `MANIFEST.toml`.
fn manifest(input: &Input, packages: &[PackageReport], sources: &[String]) -> String {
    let mut w = super::toml::Writer::default();
    w.comment(&format!(
        "retex-{}-{}: TeX Live packages of TeX Live {}, made by `retex bundle`.\n\
         Each package's complete containers are in TeX Live's repository (tlnet, or the\n\
         historic archive's tlnet-final for a past year): archive/NAME.tar.xz,\n\
         NAME.doc.tar.xz and NAME.source.tar.xz.",
        input.name, input.year, input.year
    ))
    .int("format", super::FORMAT)
    .str("name", input.name)
    .int("year", i64::from(input.year))
    // A locked build has the lock's packages, wherever their database
    // was fetched from this time (another mirror, a local copy): its
    // archive is the lock's, with the lock's address of the database.
    .str(
        "tlpdb-url",
        input
            .locked
            .map_or(input.tlpdb_url, |l| l.tlpdb_url.as_str()),
    )
    .list("exclude", input.exclude)
    .list("sources", sources);
    for p in packages {
        w.table("package")
            .str("name", &p.name)
            .int("revision", i64::from(p.revision))
            .str("container-sha512", &p.container_sha512)
            .list("licence", &p.licence)
            .list("licence-files", &p.licence_files)
            .int("files", p.files as i64)
            .int("bytes", p.bytes as i64)
            .int("excluded", p.excluded as i64);
    }
    for f in packages.iter().flat_map(|p| &p.file_licences) {
        let texts: Vec<String> = f
            .licence_files
            .iter()
            .map(|t| format!("LICENSES/{t}"))
            .collect();
        w.table("files")
            .str("package", &f.package)
            .str("licence", &f.licence)
            .list("licence-files", &texts)
            .str("basis", &f.basis)
            .list("paths", &f.paths);
    }
    w.finish()
}
