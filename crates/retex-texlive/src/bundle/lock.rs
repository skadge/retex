//! The lock of a bundle (`LIST.lock`, `docs/design/bundles.md`,
//! section 6): what a rebuild with `retex bundle --locked` must give.

use super::toml::{self, Writer};

/// A package of the lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    /// Its name.
    pub name: String,
    /// Its revision.
    pub revision: u32,
    /// The SHA-512 checksum of its runfiles container.
    pub container_sha512: String,
}

/// A lock file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lock {
    /// The bundle's name (`core`).
    pub name: String,
    /// Its TeX Live year.
    pub year: u16,
    /// Where the package database came from.
    pub tlpdb_url: String,
    /// The SHA-512 checksum of the package database's text.
    pub tlpdb_sha512: String,
    /// The exclusions.
    pub exclude: Vec<String>,
    /// The SHA-256 checksum of the uncompressed tar.
    pub tar_sha256: String,
    /// The SHA-256 checksum of the archive (`.tar.xz`).
    pub archive_sha256: String,
    /// Its size in bytes.
    pub archive_bytes: u64,
    /// The packages, by name.
    pub packages: Vec<Locked>,
}

impl Lock {
    /// The archive's file name: `retex-core-2026.tar.xz`.
    pub fn archive_name(&self) -> String {
        archive_name(&self.name, self.year)
    }

    /// Reads a lock.
    pub fn parse(text: &str) -> Result<Lock, String> {
        let doc = toml::parse(text)?;
        let t = &doc.top;
        if t.int("format") != Some(1) {
            return Err("not a lock of format 1".to_owned());
        }
        let need = |k: &str| {
            t.str(k)
                .map(str::to_owned)
                .ok_or_else(|| format!("no `{k}`"))
        };
        let mut packages = Vec::new();
        for p in doc.tables("package") {
            packages.push(Locked {
                name: p.str("name").ok_or("a package without a name")?.to_owned(),
                revision: p.int("revision").ok_or("a package without a revision")? as u32,
                container_sha512: p.str("container-sha512").unwrap_or_default().to_owned(),
            });
        }
        Ok(Lock {
            name: need("name")?,
            year: t.int("year").ok_or("no `year`")? as u16,
            tlpdb_url: need("tlpdb-url")?,
            tlpdb_sha512: need("tlpdb-sha512")?,
            exclude: t.list("exclude"),
            tar_sha256: need("tar-sha256")?,
            archive_sha256: need("archive-sha256")?,
            archive_bytes: t.int("archive-bytes").unwrap_or(0) as u64,
            packages,
        })
    }

    /// Its text.
    pub fn to_text(&self) -> String {
        let mut w = Writer::default();
        w.comment(&format!(
            "The lock of the bundle `{}` of TeX Live {}: written by `retex bundle`, checked by\n\
             `retex bundle --locked`. Do not edit; make it again from the list.",
            self.name, self.year
        ))
        .int("format", 1)
        .str("name", &self.name)
        .int("year", i64::from(self.year))
        .str("tlpdb-url", &self.tlpdb_url)
        .str("tlpdb-sha512", &self.tlpdb_sha512)
        .list("exclude", &self.exclude)
        .str("tar-sha256", &self.tar_sha256)
        .str("archive-sha256", &self.archive_sha256)
        .int("archive-bytes", self.archive_bytes as i64);
        for p in &self.packages {
            w.table("package")
                .str("name", &p.name)
                .int("revision", i64::from(p.revision))
                .str("container-sha512", &p.container_sha512);
        }
        w.finish()
    }
}

/// `retex-NAME-YEAR.tar.xz`.
pub fn archive_name(name: &str, year: u16) -> String {
    format!("retex-{name}-{year}.tar.xz")
}

/// The name and year of an archive's file name
/// (`retex-core-2026.tar.xz`).
pub fn parse_archive_name(file: &str) -> Option<(String, u16)> {
    let stem = file.strip_prefix("retex-")?.strip_suffix(".tar.xz")?;
    let (name, year) = stem.rsplit_once('-')?;
    let year = crate::year::parse_year(year).ok()?;
    (!name.is_empty()).then(|| (name.to_owned(), year))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let l = Lock {
            name: "core".into(),
            year: 2026,
            tlpdb_url: "https://mirrors.ctan.org/systems/texlive/tlnet".into(),
            tlpdb_sha512: "ab".into(),
            exclude: vec!["fonts/afm/".into()],
            tar_sha256: "cd".into(),
            archive_sha256: "ef".into(),
            archive_bytes: 9_511_380,
            packages: vec![Locked {
                name: "latex".into(),
                revision: 80868,
                container_sha512: "01".into(),
            }],
        };
        assert_eq!(Lock::parse(&l.to_text()).unwrap(), l);
        assert_eq!(l.archive_name(), "retex-core-2026.tar.xz");
        assert_eq!(
            parse_archive_name("retex-my-papers-2025.tar.xz"),
            Some(("my-papers".to_owned(), 2025))
        );
        assert_eq!(parse_archive_name("retex-2025.tar.xz"), None);
    }
}
