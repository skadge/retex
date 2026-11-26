//! The bundles of TeX Live packages a run can use
//! (`docs/design/bundles.md`, section 7), first found first:
//!
//! 1. the program's option (`Retex::bundle`, the Python module's
//!    `retex_data` path);
//! 2. `RETEX_BUNDLE`: an archive or an extracted tree (`none` turns
//!    bundles off);
//! 3. the archive compiled into the program (the cargo feature
//!    `bundled`);
//! 4. `retex-NAME-YEAR.tar.xz` next to the executable, or in
//!    `../share/retex/` relative to it;
//! 5. the trees `/usr/share/retex/texlive-YEAR/` (the Debian package)
//!    and `/usr/local/share/retex/texlive-YEAR/`.
//!
//! An archive is extracted once into `<cache-root>/bundle/<checksum>/`
//! and read as a tree from there.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use retex_texlive::bundle::Bundle;
use retex_texlive::bundle::lock::parse_archive_name;

/// What a bundle is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An archive file.
    Archive(PathBuf),
    /// The archive compiled into the program.
    #[cfg_attr(not(feature = "bundled"), allow(dead_code))]
    Compiled,
    /// An extracted tree.
    Tree(PathBuf),
}

/// A bundle found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Its name (`core`).
    pub name: String,
    /// Its TeX Live year.
    pub year: u16,
    /// What it is.
    pub kind: Kind,
    /// Why it was found (`RETEX_BUNDLE`, `next to the program`).
    pub origin: String,
}

impl Candidate {
    /// `retex-core-2026`.
    pub fn label(&self) -> String {
        format!("retex-{}-{}", self.name, self.year)
    }

    /// `retex-core-2026 (from RETEX_BUNDLE: /srv/retex-core-2026.tar.xz)`.
    pub fn describe(&self) -> String {
        match &self.kind {
            Kind::Archive(p) | Kind::Tree(p) => {
                format!("{} ({}: {})", self.label(), self.origin, p.display())
            }
            Kind::Compiled => format!("{} ({})", self.label(), self.origin),
        }
    }
}

/// The bundle that the embedding program chose (`Retex::bundle`).
static EXPLICIT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Sets the bundle of the program's option, searched first.
pub fn set_explicit(path: Option<PathBuf>) {
    *EXPLICIT.lock().unwrap_or_else(|e| e.into_inner()) = path;
}

/// The bundle at `path` (an archive or a tree), if it is one.
fn at(path: &Path, origin: &str) -> Result<Candidate, String> {
    if path.is_dir() {
        let b = Bundle::open(path).map_err(|e| e.to_string())?;
        return Ok(Candidate {
            name: b.name,
            year: b.year,
            kind: Kind::Tree(path.to_owned()),
            origin: origin.to_owned(),
        });
    }
    if !path.is_file() {
        return Err(format!("{}: no such file or directory", path.display()));
    }
    let file = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (name, year) = parse_archive_name(&file).ok_or_else(|| {
        format!(
            "{}: a bundle's archive is named retex-NAME-YEAR.tar.xz",
            path.display()
        )
    })?;
    Ok(Candidate {
        name,
        year,
        kind: Kind::Archive(path.to_owned()),
        origin: origin.to_owned(),
    })
}

/// The archives (`retex-*-YEAR.tar.xz`) and trees (`texlive-YEAR/`) in
/// `dir`, sorted, newest year first.
fn in_dir(dir: &Path, origin: &str) -> Vec<Candidate> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Candidate> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let p = e.path();
            let wanted = (name.starts_with("retex-") && name.ends_with(".tar.xz"))
                || (name.starts_with("texlive-") && p.is_dir());
            wanted.then(|| at(&p, origin).ok()).flatten()
        })
        .collect();
    out.sort_by(|a, b| b.year.cmp(&a.year).then(a.label().cmp(&b.label())));
    out
}

/// The warnings about bundles that cannot be used, once per run.
static WARNED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Notes a problem with a bundle, for [`warnings`].
fn warn(message: String) {
    let mut w = WARNED.lock().unwrap_or_else(|e| e.into_inner());
    if !w.contains(&message) {
        w.push(message);
    }
}

/// The problems met with bundles in this run (each once).
pub fn warnings() -> Vec<String> {
    std::mem::take(&mut *WARNED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The bundles found, in their order of precedence.
pub fn candidates() -> Vec<Candidate> {
    let mut out = Vec::new();
    let explicit = EXPLICIT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(p) = explicit {
        match at(&p, "the program's option") {
            Ok(c) => out.push(c),
            Err(e) => warn(format!("the bundle of the program's option: {e}")),
        }
    }
    match std::env::var_os("RETEX_BUNDLE").filter(|v| !v.is_empty()) {
        Some(v) if v == "none" => return out,
        Some(v) => match at(Path::new(&v), "from RETEX_BUNDLE") {
            Ok(c) => out.push(c),
            Err(e) => warn(format!("RETEX_BUNDLE: {e}")),
        },
        None => {}
    }
    #[cfg(feature = "bundled")]
    if retex_data::available() {
        out.push(Candidate {
            name: retex_data::NAME.to_owned(),
            year: retex_data::YEAR,
            kind: Kind::Compiled,
            origin: "compiled in".to_owned(),
        });
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        out.extend(in_dir(&dir, "next to the program"));
        out.extend(in_dir(&dir.join("../share/retex"), "next to the program"));
    }
    for dir in ["/usr/share/retex", "/usr/local/share/retex"] {
        out.extend(in_dir(Path::new(dir), "installed"));
    }
    out
}

/// Where archives are extracted: `bundle` beside the trees of the years
/// (`<cache-root>/bundle`, or inside `RETEX_CACHE`).
#[cfg(feature = "archive")]
pub fn cache() -> PathBuf {
    let t = crate::texlive_cache();
    t.parent().unwrap_or(&t).join("bundle")
}

/// The expected checksum of an archive file: its `.sha256` beside it.
#[cfg(feature = "archive")]
fn expected_sum(archive: &Path) -> Option<String> {
    let mut p = archive.as_os_str().to_owned();
    p.push(".sha256");
    let text = std::fs::read_to_string(PathBuf::from(p)).ok()?;
    text.split_whitespace().next().map(str::to_owned)
}

/// The tree of `c`, extracting an archive on its first use.
pub fn activate(c: &Candidate) -> Result<Bundle, String> {
    let b = match &c.kind {
        Kind::Tree(p) => Bundle::open(p).map_err(|e| e.to_string())?,
        #[cfg(feature = "archive")]
        Kind::Archive(p) => {
            notice(c);
            retex_texlive::bundle::read::extract_file(p, expected_sum(p).as_deref(), &cache())
                .map_err(|e| e.to_string())?
        }
        #[cfg(feature = "bundled")]
        Kind::Compiled => {
            notice(c);
            retex_texlive::bundle::read::extract(
                retex_data::ARCHIVE,
                Some(retex_data::SHA256),
                &cache(),
            )
            .map_err(|e| e.to_string())?
        }
        #[allow(unreachable_patterns)]
        _ => {
            return Err(
                "this retex reads no archives (the cargo feature `download` or \
                        `bundled`); an extracted tree works"
                    .to_owned(),
            );
        }
    };
    if b.year != c.year || b.name != c.name {
        return Err(format!(
            "{}: the bundle inside is {}",
            c.describe(),
            b.label()
        ));
    }
    if !b.is_complete() {
        return Err(format!(
            "{}: the tree lacks texmf.cnf or its generated files",
            b.root.display()
        ));
    }
    Ok(b)
}

/// The tree of `c` if it is extracted already (for `--version`, which
/// extracts nothing).
pub fn extracted(c: &Candidate) -> Option<Bundle> {
    match &c.kind {
        Kind::Tree(p) => Bundle::open(p).ok(),
        #[cfg(feature = "archive")]
        Kind::Archive(p) => {
            let data = std::fs::read(p).ok()?;
            let sum = retex_texlive::bundle::read::sha256_hex(&data);
            Bundle::open(&cache().join(&sum[..16])).ok()
        }
        #[cfg(feature = "bundled")]
        Kind::Compiled => Bundle::open(&cache().join(&retex_data::SHA256[..16])).ok(),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

/// Says, once and in the default output mode, that an archive is
/// extracted (only its first use does it).
#[cfg(feature = "archive")]
fn notice(c: &Candidate) {
    if extracted(c).is_some() {
        return;
    }
    if crate::report::config().format != crate::report::Format::Json {
        eprintln!(
            "retex: extracting the TeX Live packages of {} into {} (once)",
            c.describe(),
            crate::texlive::shown_path(&cache())
        );
    }
}

/// The bundle this run uses, and the candidate it comes from.
static ACTIVE: OnceLock<(Bundle, Candidate)> = OnceLock::new();

/// Records the bundle of the run.
pub fn set_active(b: Bundle, c: Candidate) {
    let _ = ACTIVE.set((b, c));
}

/// The bundle of the run, if it uses one.
pub fn active() -> Option<&'static (Bundle, Candidate)> {
    ACTIVE.get()
}

/// The package database of the run's bundle: its packages' run-time
/// files, also those it leaves out.
pub fn index() -> Option<&'static retex_texlive::Index> {
    static INDEX: OnceLock<Option<retex_texlive::Index>> = OnceLock::new();
    INDEX
        .get_or_init(|| active().and_then(|(b, _)| b.index()))
        .as_ref()
}

/// The file of the run's bundle that a lookup of `candidates` in the
/// search path `dist_path` (relative to `texmf-dist`) finds, when the
/// bundle is searched after an installed TeX Live.
pub fn find(dist_path: &[String], candidates: &[String]) -> Option<PathBuf> {
    let (b, _) = active()?;
    let hit = index()?.find(dist_path, candidates)?;
    let f = b.root.join(&hit.path);
    f.is_file().then_some(f)
}

/// The bundle lines of `--version`: the bundle used and why, or why the
/// bundles found are not.
pub fn version_lines(selection: Option<&retex_texlive::Selection>) -> Vec<String> {
    let found = candidates();
    let mut lines = Vec::new();
    let used = selection.and_then(|s| found.iter().position(|c| c.year == s.year));
    for (i, c) in found.iter().enumerate() {
        let state = match (Some(i) == used, selection) {
            (true, Some(s)) if s.tree.is_some() => {
                "searched after the installed TeX Live".to_owned()
            }
            (true, _) => match extracted(c) {
                Some(b) => format!("in {}", b.root.display()),
                None => "not extracted yet".to_owned(),
            },
            (false, Some(s)) if s.year == c.year => {
                "not used: a bundle of the same year comes first".to_owned()
            }
            (false, Some(s)) => format!("not used: the run's TeX Live is of {}", s.year),
            (false, None) => "not used".to_owned(),
        };
        lines.push(format!("bundle: {}, {state}", c.describe()));
    }
    lines.extend(warnings().into_iter().map(|w| format!("bundle: {w}")));
    lines
}
