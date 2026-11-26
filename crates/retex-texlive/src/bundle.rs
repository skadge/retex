//! Bundles of TeX Live packages (`docs/design/bundles.md`): an archive
//! `retex-NAME-YEAR.tar.xz` of chosen packages of one TeX Live year,
//! with their licences, which retex reads as a TeX Live tree when no
//! TeX Live is installed.
//!
//! The archive holds one directory, `retex-NAME-YEAR/`:
//!
//! ```text
//! MANIFEST.toml        name, year, package database, packages, licences
//! LICENSES/            the licence texts
//! sources/             the source containers of the GPL packages
//! tlpkg/texlive.tlpdb  the entries of the bundle's packages
//! texmf-dist/          their run-time files, and ls-R
//! texmf-var/           language.dat, language.dat.lua, language.def,
//!                      pdftex.map and ls-R, made from the year's
//!                      whole package database
//! ```
//!
//! [`list`] reads the list files that describe a bundle, [`lock`] the
//! lock that a rebuild must match. With the feature `archive`, [`read`]
//! extracts an archive into the cache; with `download`, [`make`] makes
//! one.

use std::path::{Path, PathBuf};

pub mod entry;
pub mod list;
pub mod lock;
#[cfg(feature = "download")]
pub mod make;
#[cfg(feature = "archive")]
pub mod read;
pub mod toml;

/// The format of the bundles this retex reads and writes
/// (`format` in `MANIFEST.toml`).
pub const FORMAT: i64 = 1;

/// A bundle's tree, extracted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    /// Its directory.
    pub root: PathBuf,
    /// Its name (`core`).
    pub name: String,
    /// Its TeX Live year.
    pub year: u16,
    /// The packages, with their revisions.
    pub packages: Vec<(String, u32)>,
    /// A key of its contents (16 hexadecimal digits, from its manifest),
    /// which names the directory of the formats built from it.
    pub key: String,
}

/// Why a directory is not a bundle.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    /// It has no `MANIFEST.toml`.
    #[error("{0}: no MANIFEST.toml (not a bundle of TeX Live packages)")]
    NoManifest(PathBuf),
    /// Its manifest cannot be read.
    #[error("{0}: {1}")]
    BadManifest(PathBuf, String),
}

impl Bundle {
    /// The bundle at `root`, from its `MANIFEST.toml`.
    pub fn open(root: &Path) -> Result<Bundle, OpenError> {
        let path = root.join("MANIFEST.toml");
        let text =
            std::fs::read_to_string(&path).map_err(|_| OpenError::NoManifest(root.to_owned()))?;
        let bad = |m: String| OpenError::BadManifest(path.clone(), m);
        let doc = toml::parse(&text).map_err(bad)?;
        let format = doc.top.int("format").unwrap_or(0);
        if format != FORMAT {
            return Err(bad(format!(
                "a bundle of format {format}; this retex reads format {FORMAT}"
            )));
        }
        let name = doc.top.str("name").ok_or_else(|| bad("no name".into()))?;
        let year = doc
            .top
            .int("year")
            .and_then(|y| u16::try_from(y).ok())
            .ok_or_else(|| bad("no year".into()))?;
        let packages = doc
            .tables("package")
            .filter_map(|p| Some((p.str("name")?.to_owned(), p.int("revision")? as u32)))
            .collect();
        Ok(Bundle {
            root: root.to_owned(),
            name: name.to_owned(),
            year,
            packages,
            key: format!("{:016x}", fnv1a(text.as_bytes())),
        })
    }

    /// `retex-core-2026`.
    pub fn label(&self) -> String {
        format!("retex-{}-{}", self.name, self.year)
    }

    /// The entries of its packages, as a package database: their
    /// run-time files, also those the bundle leaves out.
    pub fn index(&self) -> Option<crate::Index> {
        let text = std::fs::read_to_string(self.root.join("tlpkg/texlive.tlpdb")).ok()?;
        Some(crate::Index::parse(&text))
    }

    /// Whether its tree can be the TeX Live tree of a run: it has
    /// `texmf.cnf`, the generated files and the file databases.
    pub fn is_complete(&self) -> bool {
        crate::Tree::at(&self.root, self.year).is_complete()
    }
}

/// The 64-bit FNV-1a hash of `data`.
fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}
