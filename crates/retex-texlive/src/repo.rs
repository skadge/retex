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

/// How many more times a file is fetched after a timeout, a failed
/// connection to a mirror, a server error (5xx), a body cut short, or
/// data that does not match its checksum or signature. Each time, a
/// repository behind a redirector is resolved again, to another mirror.
pub const RETRIES: u32 = 3;

/// The pause before retry `attempt` (1 to [`RETRIES`]): 0.5, 1 and 2 s.
pub fn pause(attempt: u32) {
    let unit = if cfg!(test) { 5 } else { 500 };
    let ms = unit << attempt.saturating_sub(1).min(4);
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

/// The mirror each redirecting repository was resolved to in this
/// process: the repository's address, then the mirror's.
static MIRRORS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

fn mirrors() -> std::sync::MutexGuard<'static, Vec<(String, String)>> {
    MIRRORS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A package repository.
///
/// A repository at an HTTP address that redirects its requests (CTAN's
/// `mirrors.ctan.org` sends each request to a mirror chosen at random)
/// is resolved once: the mirror the first request is sent to serves the
/// later requests of the process, so that the package database, its
/// checksum and signature and the packages' archives come from one
/// mirror at one state of its synchronisation. A failure at that mirror
/// (see [`RETRIES`]) or [`Repository::next_mirror`] resolves it again.
/// A repository that answers its requests itself, and a local one, are
/// used as before.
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

    /// The mirror the repository's requests go to, when it redirects
    /// them: the address of the repository on that mirror.
    pub fn mirror(&self) -> Option<String> {
        mirrors()
            .iter()
            .find(|(b, _)| *b == self.base)
            .map(|(_, m)| m.clone())
    }

    /// Whether the repository is reached over the network (not a local
    /// directory or a `file://` URL).
    pub fn is_remote(&self) -> bool {
        self.base.contains("://") && !self.base.starts_with("file://")
    }

    /// Forgets the mirror the repository was resolved to: the next
    /// request goes through the redirector again, which may choose
    /// another mirror.
    pub fn next_mirror(&self) {
        mirrors().retain(|(b, _)| *b != self.base);
    }

    /// Forgets `mirror` if it is still the repository's.
    fn drop_mirror(&self, mirror: &str) {
        mirrors().retain(|(b, m)| !(*b == self.base && m == mirror));
    }

    fn set_mirror(&self, mirror: &str) {
        let mut list = mirrors();
        list.retain(|(b, _)| *b != self.base);
        list.push((self.base.clone(), mirror.to_owned()));
    }

    /// Fetches `rel` (`tlpkg/texlive.tlpdb.sha512`, `archive/pgf.tar.xz`).
    ///
    /// Over HTTP, a timeout, a failed connection to a mirror, a server
    /// error or a body cut short is tried again, up to [`RETRIES`] times,
    /// each time through the redirector (when the repository has one).
    /// When the repository's own address does not answer (its name or
    /// its server cannot be reached), it is not tried again: the network
    /// is likely down, and the caller then stops trying for a while.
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
        let mut attempts = 0;
        loop {
            if attempts > 0 {
                pause(attempts);
            }
            let (error, mirror, again) = match self.get_http(rel) {
                Ok(data) => return Ok(data),
                Err(e) => e,
            };
            attempts += 1;
            if again && attempts <= RETRIES {
                if let Some(m) = &mirror {
                    self.drop_mirror(m);
                }
                continue;
            }
            let note = attempts_note(mirror.as_deref(), attempts);
            return Err(match error {
                Error::NotFound(_) => Error::NotFound(url),
                Error::Unreachable { message, .. } => Error::Unreachable {
                    url,
                    message: format!("{message}{note}"),
                },
                Error::Fetch { message, .. } => Error::Fetch {
                    url,
                    message: format!("{message}{note}"),
                },
            });
        }
    }

    /// One attempt at `rel` over HTTP: at the mirror the repository was
    /// resolved to, else at its own address without following a
    /// redirect, so that the mirror it names is known. A failure comes
    /// with the mirror it happened at and whether to try again.
    #[allow(clippy::type_complexity)]
    fn get_http(&self, rel: &str) -> Result<Vec<u8>, (Error, Option<String>, bool)> {
        if let Some(m) = self.mirror() {
            let url = format!("{m}/{rel}");
            return match http_get(&url, true) {
                Ok(Got::Data(data)) => Ok(data),
                Ok(Got::Redirect(_)) => Err((redirected(&url), Some(m), false)),
                Err(f) => Err((f.error, Some(m), f.again_at_mirror)),
            };
        }
        let url = self.url(rel);
        match http_get(&url, false) {
            Ok(Got::Data(data)) => Ok(data),
            Ok(Got::Redirect(location)) => {
                let mirror = location
                    .strip_suffix(rel)
                    .and_then(|b| b.strip_suffix('/'))
                    .filter(|b| b.contains("://"))
                    .map(str::to_owned);
                if let Some(m) = &mirror {
                    self.set_mirror(m);
                }
                match http_get(&location, true) {
                    Ok(Got::Data(data)) => Ok(data),
                    Ok(Got::Redirect(_)) => Err((redirected(&location), mirror, false)),
                    Err(f) => Err((f.error, mirror, f.again_at_mirror)),
                }
            }
            Err(f) => Err((f.error, None, f.again_at_origin)),
        }
    }
}

/// Where the last of `attempts` went and how many there were, for a
/// message: ` (from the mirror <address>, the last of 4 attempts)`, or
/// nothing for a single attempt at the repository's own address.
pub fn attempts_note(mirror: Option<&str>, attempts: u32) -> String {
    let mut note = Vec::new();
    if let Some(m) = mirror {
        note.push(format!("from the mirror {m}"));
    }
    if attempts > 1 {
        note.push(format!("the last of {attempts} attempts"));
    }
    if note.is_empty() {
        String::new()
    } else {
        format!(" ({})", note.join(", "))
    }
}

fn redirected(url: &str) -> Error {
    Error::Fetch {
        url: url.to_owned(),
        message: "too many redirects".to_owned(),
    }
}

/// What a request returned.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
enum Got {
    /// The file.
    Data(Vec<u8>),
    /// A redirect to this absolute URL (only when redirects are not
    /// followed).
    Redirect(String),
}

/// A failed request: the error, and whether to try again when it
/// happened at a mirror and when at the repository's own address.
struct Failure {
    error: Error,
    again_at_mirror: bool,
    again_at_origin: bool,
}

/// The longest the reply's headers may take to arrive, in seconds.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
const RECV_RESPONSE_SECS: u64 = if cfg!(test) { 1 } else { 20 };

/// The agents that follow redirects and that do not.
#[cfg(not(target_family = "wasm"))]
fn agents() -> &'static (ureq::Agent, ureq::Agent) {
    use std::time::Duration;
    static AGENTS: std::sync::OnceLock<(ureq::Agent, ureq::Agent)> = std::sync::OnceLock::new();
    AGENTS.get_or_init(|| {
        // Short limits for what a working network does in well under a
        // second, so that a run without one is not held up for long (and
        // the caller then stops trying for a while); a long one for the
        // body, whose size is up to hundreds of MB.
        // ring, as DEPENDENCIES.md explains; ureq's own choice is another
        // library since 3.6. rustls deprecates it for having no
        // post-quantum key exchange; what is fetched here is public, and
        // its signature and checksums are checked.
        #[allow(deprecated)]
        let ring = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let agent = |redirects: u32| -> ureq::Agent {
            let tls = ureq::tls::TlsConfig::builder()
                .unversioned_rustls_crypto_provider(ring.clone())
                .build();
            // The tests' servers are on 127.0.0.1, never behind a proxy.
            let proxy = if cfg!(test) {
                None
            } else {
                ureq::Proxy::try_from_env()
            };
            ureq::Agent::config_builder()
                .tls_config(tls)
                .timeout_resolve(Some(Duration::from_secs(RESOLVE_SECS)))
                .timeout_connect(Some(Duration::from_secs(CONNECT_SECS)))
                .timeout_recv_response(Some(Duration::from_secs(RECV_RESPONSE_SECS)))
                .timeout_per_read(Some(Duration::from_secs(60)))
                .timeout_recv_body(Some(Duration::from_secs(1800)))
                .max_redirects(redirects)
                .proxy(proxy)
                .user_agent(concat!("retex/", env!("CARGO_PKG_VERSION")))
                .build()
                .into()
        };
        (agent(10), agent(0))
    })
}

/// Fetches `url`, following redirects or not.
#[cfg(not(target_family = "wasm"))]
fn http_get(url: &str, follow: bool) -> Result<Got, Failure> {
    let (following, not_following) = agents();
    let agent = if follow { following } else { not_following };
    let fail = |error: Error, again_at_mirror: bool, again_at_origin: bool| Failure {
        error,
        again_at_mirror,
        again_at_origin,
    };
    let mut response = agent.get(url).call().map_err(|e| {
        use ureq::Timeout;
        let unreachable = Error::Unreachable {
            url: url.to_owned(),
            message: e.to_string(),
        };
        let other = Error::Fetch {
            url: url.to_owned(),
            message: e.to_string(),
        };
        match e {
            ureq::Error::StatusCode(404) => fail(Error::NotFound(url.to_owned()), false, false),
            ureq::Error::StatusCode(s) if s >= 500 => fail(other, true, true),
            // The name or the server of the repository's own address
            // cannot be reached: no network, or no such server.
            ureq::Error::Timeout(Timeout::Resolve | Timeout::Connect) => {
                fail(unreachable, true, false)
            }
            ureq::Error::Timeout(_) => fail(unreachable, true, true),
            ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
                fail(other, true, false)
            }
            _ => fail(other, false, false),
        }
    })?;
    let status = response.status().as_u16();
    if !follow && (300..400).contains(&status) {
        let location = response
            .headers()
            .get("location")
            .and_then(|l| l.to_str().ok())
            .map(|l| absolute(url, l));
        return match location {
            Some(l) => Ok(Got::Redirect(l)),
            None => Err(fail(
                Error::Fetch {
                    url: url.to_owned(),
                    message: format!("a redirect ({status}) without a location"),
                },
                false,
                false,
            )),
        };
    }
    let mut out = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_BYTES)
        .read_to_end(&mut out)
        .map_err(|e| {
            fail(
                Error::Fetch {
                    url: url.to_owned(),
                    message: e.to_string(),
                },
                true,
                true,
            )
        })?;
    Ok(Got::Data(out))
}

#[cfg(target_family = "wasm")]
fn http_get(url: &str, _follow: bool) -> Result<Got, Failure> {
    Err(Failure {
        error: Error::Fetch {
            url: url.to_owned(),
            message: "no network in this build".to_owned(),
        },
        again_at_mirror: false,
        again_at_origin: false,
    })
}

/// The absolute URL of the redirect `location`, received for `url`.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
fn absolute(url: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_owned();
    }
    let scheme_end = url.find("://").map_or(0, |i| i + 3);
    let host_end = url[scheme_end..]
        .find('/')
        .map_or(url.len(), |i| scheme_end + i);
    if location.starts_with('/') {
        format!("{}{location}", &url[..host_end])
    } else {
        let dir = url
            .rfind('/')
            .filter(|&i| i >= host_end)
            .unwrap_or(host_end);
        format!("{}/{location}", &url[..dir])
    }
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

    use crate::testserver::{Reply, Server, repo_file};
    use std::time::Duration;

    /// A mirror's answer: the test repository's file under `/<mirror>/`.
    fn mirror_file(path: &str) -> Reply {
        let rel = path.splitn(3, '/').nth(2).unwrap_or_default();
        repo_file(rel).map_or(Reply::Status(404), Reply::Body)
    }

    #[test]
    fn a_redirector_is_resolved_once() {
        // Each request to /r/ goes to another mirror.
        let s = Server::start(|path, n| match path.strip_prefix("/r/") {
            Some(rel) => Reply::Redirect(format!("/m{}/{rel}", n % 2)),
            None => mirror_file(path),
        });
        let r = Repository::new(&format!("{}/r", s.base));
        let sum = r.get("tlpkg/texlive.tlpdb.sha512").unwrap();
        assert_eq!(Some(sum), repo_file("tlpkg/texlive.tlpdb.sha512"));
        assert_eq!(r.mirror(), Some(format!("{}/m0", s.base)));
        r.get("tlpkg/texlive.tlpdb.sha512.asc").unwrap();
        r.get("archive/demo.tar.xz").unwrap();
        assert_eq!(
            s.log(),
            [
                "/r/tlpkg/texlive.tlpdb.sha512",
                "/m0/tlpkg/texlive.tlpdb.sha512",
                "/m0/tlpkg/texlive.tlpdb.sha512.asc",
                "/m0/archive/demo.tar.xz"
            ]
        );
        // A file the mirror does not have is not found, without retries.
        let e = r.get("archive/nosuch.tar.xz").unwrap_err();
        assert!(matches!(e, Error::NotFound(_)), "{e}");
        assert_eq!(s.log().len(), 5);
        // Another mirror when asked.
        r.next_mirror();
        r.get("tlpkg/texlive.tlpdb.sha512").unwrap();
        assert_eq!(r.mirror(), Some(format!("{}/m1", s.base)));
    }

    #[test]
    fn a_timeout_then_another_mirror() {
        let s = Server::start(|path, n| match path.strip_prefix("/r/") {
            Some(rel) if n == 0 => Reply::Redirect(format!("/slow/{rel}")),
            Some(rel) => Reply::Redirect(format!("/good/{rel}")),
            None if path.starts_with("/slow/") => Reply::Silence(Duration::from_secs(3)),
            None => mirror_file(path),
        });
        let r = Repository::new(&format!("{}/r", s.base));
        let data = r.get("archive/demo.tar.xz").unwrap();
        assert_eq!(Some(data), repo_file("archive/demo.tar.xz"));
        assert_eq!(r.mirror(), Some(format!("{}/good", s.base)));
        assert_eq!(
            s.log(),
            [
                "/r/archive/demo.tar.xz",
                "/slow/archive/demo.tar.xz",
                "/r/archive/demo.tar.xz",
                "/good/archive/demo.tar.xz"
            ]
        );
    }

    #[test]
    fn server_errors_are_retried_and_the_mirror_named() {
        let s = Server::start(|path, _| match path.strip_prefix("/r/") {
            Some(rel) => Reply::Redirect(format!("/down/{rel}")),
            None => Reply::Status(503),
        });
        let r = Repository::new(&format!("{}/r", s.base));
        let e = r.get("archive/demo.tar.xz").unwrap_err().to_string();
        assert!(
            e.starts_with(&format!("{}/r/archive/demo.tar.xz: ", s.base)),
            "{e}"
        );
        assert!(
            e.ends_with(&format!(
                "(from the mirror {}/down, the last of 4 attempts)",
                s.base
            )),
            "{e}"
        );
        assert_eq!(s.log().len(), 8);
        // A server that answers itself, also retried.
        let r = Repository::new(&format!("{}/plain", s.base));
        let e = r.get("archive/demo.tar.xz").unwrap_err().to_string();
        assert!(e.ends_with("(the last of 4 attempts)"), "{e}");
        assert_eq!(s.log().len(), 12);
    }

    #[test]
    fn a_repository_that_does_not_answer_is_not_retried() {
        // A port nothing listens on: the connection is refused at once.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let r = Repository::new(&format!("http://127.0.0.1:{port}/tlnet"));
        let e = r.get("archive/demo.tar.xz").unwrap_err().to_string();
        assert!(!e.contains("attempts"), "{e}");
        assert_eq!(r.mirror(), None);
    }

    #[test]
    fn redirect_locations() {
        let u = "https://a.org/x/tlnet/archive/p.tar.xz";
        assert_eq!(absolute(u, "https://b.org/y"), "https://b.org/y");
        assert_eq!(absolute(u, "/y/p.tar.xz"), "https://a.org/y/p.tar.xz");
        assert_eq!(
            absolute(u, "q.tar.xz"),
            "https://a.org/x/tlnet/archive/q.tar.xz"
        );
        assert!(!Repository::new("/srv/tlnet").is_remote());
        assert!(!Repository::new("file:///srv/tlnet").is_remote());
        assert!(Repository::new(TLNET).is_remote());
    }

    #[test]
    fn checksums() {
        assert_eq!(&sha512_hex(b"abc")[..16], "ddaf35a193617aba");
    }
}
