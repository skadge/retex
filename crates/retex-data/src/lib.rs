//! TeX Live packages for [retex](https://docs.rs/retex) without a TeX
//! Live installation: the archive of retex's bundle `core`, a set of TeX
//! Live packages of one year with their licences.
//!
//! The crate holds data only. retex uses it behind its cargo feature
//! `bundled`: the archive is extracted once into retex's cache, in a
//! directory named by its checksum, and read as a TeX Live tree when no
//! TeX Live of the same year is installed.
//!
//! The version is the TeX Live year: 2026.0.0, then 2026.1.0 for a
//! refresh of the packages within the year, 2027.0.0 for the next year.
//! The archive's `MANIFEST.toml` names every package with its revision,
//! licences and licence files.

#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/data.rs"));

/// Whether this build has the archive. A build of the published crate
/// always has it; a build from retex's Git repository has it only after
/// `retex bundle core.txt --locked --out crates/retex-data`.
pub fn available() -> bool {
    !ARCHIVE.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants() {
        assert_eq!(NAME, "core");
        assert_eq!(FILE_NAME, format!("retex-{NAME}-{YEAR}.tar.xz"));
        assert_eq!(SHA256.len(), 64);
        assert!(PACKAGES.iter().any(|(n, _)| *n == "latex"));
        if available() {
            // An xz stream.
            assert_eq!(&ARCHIVE[..6], b"\xfd7zXZ\0");
        }
    }
}
