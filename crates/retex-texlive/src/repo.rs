//! TeX Live's package repositories (`docs/design/package-download.md`,
//! section 2): `tlpkg/texlive.tlpdb.xz` with its signed SHA-512
//! checksum, and `archive/<package>.tar.xz`.
//!
//! The current year is in tlnet (`systems/texlive/tlnet/` of a CTAN
//! mirror, through the `mirrors.ctan.org` redirector); a past year in
//! the historic archive's `<year>/tlnet-final/`. A repository given by
//! the user (`RETEX_REPOSITORY`, `packages.repository`) may be an
//! `https://`, `http://` or `file://` URL or a local directory with the
//! same layout (a private mirror, a TeX Live DVD).

use std::io::Read;

/// The current year's repository, through CTAN's redirector.
pub const TLNET: &str = "https://mirrors.ctan.org/systems/texlive/tlnet";

/// The historic archive, where each past year has `tlnet-final`.
pub const HISTORIC: &str = "https://ftp.math.utah.edu/pub/tex/historic/systems/texlive";

/// The longest a name lookup may take, in seconds.
pub const RESOLVE_SECS: u64 = 3;

/// The longest a connection may take to open, in seconds.
pub const CONNECT_SECS: u64 = 3;

/// The most a package database or a package archive may weigh: TeX
/// Live's largest archives are below 400 MB.
const MAX_BYTES: u64 = 1 << 30;

/// What went wrong while fetching.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file is not in the repository (HTTP 404, or no such file).
    #[error("{0}: not found")]
    NotFound(String),
    /// The network does not answer: a name lookup, connection or reply
    /// that timed out (as on a network that drops packets).
    #[error("{url}: {message}")]
    Unreachable {
        /// What was fetched.
        url: String,
        /// Why it failed.
        message: String,
    },
    /// Another network or file system failure.
    #[error("{url}: {message}")]
    Fetch {
        /// What was fetched.
        url: String,
        /// Why it failed.
        message: String,
    },
}

/// A package repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    base: String,
}

impl Repository {
    /// A repository at `base`: a URL or a directory.
    pub fn new(base: &str) -> Repository {
        Repository {
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    /// The repositories to try for `year`, in order: the one configured,
    /// alone; else for a year before `current` (the latest TeX Live
    /// retex knows) the historic archive's `tlnet-final` and then tlnet
    /// (before that year is frozen), and for later years tlnet and then
    /// the historic archive (for a retex older than the TeX Live year).
    pub fn for_year(year: u16, current: u16, configured: Option<&str>) -> Vec<Repository> {
        if let Some(c) = configured.filter(|c| !c.is_empty()) {
            return vec![Repository::new(c)];
        }
        let historic = Repository::new(&format!("{HISTORIC}/{year}/tlnet-final"));
        let tlnet = Repository::new(TLNET);
        if year < current {
            vec![historic, tlnet]
        } else {
            vec![tlnet, historic]
        }
    }

    /// Its address, as given.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The URL or path of `rel` in the repository.
    pub fn url(&self, rel: &str) -> String {
        format!("{}/{rel}", self.base)
    }

    /// Fetches `rel` (`tlpkg/texlive.tlpdb.sha512`, `archive/pgf.tar.xz`).
    pub fn get(&self, rel: &str) -> Result<Vec<u8>, Error> {
        let url = self.url(rel);
        let local = if let Some(p) = url.strip_prefix("file://") {
            Some(p.to_owned())
        } else if url.contains("://") {
            None
        } else {
            Some(url.clone())
        };
        if let Some(path) = local {
            return std::fs::read(&path).map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Error::NotFound(url.clone())
                } else {
                    Error::Fetch {
                        url: url.clone(),
                        message: e.to_string(),
                    }
                }
            });
        }
        http_get(&url)
    }
}

#[cfg(not(target_family = "wasm"))]
fn http_get(url: &str) -> Result<Vec<u8>, Error> {
    use std::time::Duration;
    // Short limits for what a working network does in well under a
    // second, so that a run without one is not held up for long (and
    // the caller then stops trying for a while); a long one for the
    // body, whose size is up to hundreds of MB.
    let config = ureq::Agent::config_builder()
        .timeout_resolve(Some(Duration::from_secs(RESOLVE_SECS)))
        .timeout_connect(Some(Duration::from_secs(CONNECT_SECS)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(1800)))
        .proxy(ureq::Proxy::try_from_env())
        .user_agent(concat!("retex/", env!("CARGO_PKG_VERSION")))
        .build();
    let agent: ureq::Agent = config.into();
    let fail = |message: String| Error::Fetch {
        url: url.to_owned(),
        message,
    };
    let mut response = agent.get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(404) => Error::NotFound(url.to_owned()),
        e @ ureq::Error::Timeout(_) => Error::Unreachable {
            url: url.to_owned(),
            message: e.to_string(),
        },
        e => fail(e.to_string()),
    })?;
    let mut out = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_BYTES)
        .read_to_end(&mut out)
        .map_err(|e| fail(e.to_string()))?;
    Ok(out)
}

#[cfg(target_family = "wasm")]
fn http_get(url: &str) -> Result<Vec<u8>, Error> {
    Err(Error::Fetch {
        url: url.to_owned(),
        message: "no network in this build".to_owned(),
    })
}

/// Decompresses xz data (`.tar.xz`, `.tlpdb.xz`).
pub fn unxz(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    lzma_rust2::XzReader::new(data, true)
        .take(MAX_BYTES * 4)
        .read_to_end(&mut out)?;
    Ok(out)
}

/// The SHA-512 checksum of `data`, in lowercase hexadecimal.
pub fn sha512_hex(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha512::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repositories_of_a_year() {
        let r = Repository::for_year(2025, 2026, None);
        assert_eq!(
            r[0].base(),
            "https://ftp.math.utah.edu/pub/tex/historic/systems/texlive/2025/tlnet-final"
        );
        assert_eq!(r[1].base(), TLNET);
        assert_eq!(Repository::for_year(2026, 2026, None)[0].base(), TLNET);
        let r = Repository::for_year(2026, 2026, Some("/srv/tlnet/"));
        assert_eq!(r, vec![Repository::new("/srv/tlnet")]);
        assert_eq!(
            r[0].url("archive/pgf.tar.xz"),
            "/srv/tlnet/archive/pgf.tar.xz"
        );
    }

    #[test]
    fn local_repositories() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/repo");
        for base in [dir.to_owned(), format!("file://{dir}")] {
            let r = Repository::new(&base);
            let xz = r.get("tlpkg/texlive.tlpdb.xz").unwrap();
            let text = unxz(&xz).unwrap();
            assert!(text.starts_with(b"name 00texlive.config\n"));
            assert!(matches!(
                r.get("archive/nosuch.tar.xz"),
                Err(Error::NotFound(_))
            ));
        }
    }

    #[test]
    fn checksums() {
        assert_eq!(&sha512_hex(b"abc")[..16], "ddaf35a193617aba");
    }
}
