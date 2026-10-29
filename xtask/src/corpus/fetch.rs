//! Downloading and unpacking corpus archives, and the arXiv API.
//!
//! Downloads use `curl` (as `cargo xtask pgf` does), with a descriptive
//! User-Agent. Requests to arXiv (sources and API) are at least
//! [`ARXIV_DELAY`] apart, as arXiv's terms of use ask. Each archive is
//! checked against its SHA-256 (`sha256sum`) and unpacked once into
//! `<cache>/src/<key>/`, keyed by its source, so entries sharing an
//! archive share the tree. The archive itself is then deleted.
//!
//! Archives are untrusted: they are unpacked with `tar`/`unzip`/`gzip`
//! (which refuse absolute and `..` member names), symbolic links are
//! removed afterwards, and nothing in them is ever executed by this module.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use regex::Regex;

use super::manifest::Source;
use crate::util::Result;

/// Least time between two requests to arXiv.
pub const ARXIV_DELAY: Duration = Duration::from_secs(3);

/// Default size limit of a download, in bytes.
pub const DEFAULT_MAX_SIZE: u64 = 60_000_000;

/// The User-Agent of every request.
fn user_agent() -> String {
    format!(
        "retex-corpus/{} (conformance-test fetcher of the retex TeX engine; {})",
        env!("CARGO_PKG_VERSION"),
        "https://gitlab.com/severin-lemaignan/retex"
    )
}

/// Serializes the arXiv requests of this process.
static ARXIV_LOCK: Mutex<()> = Mutex::new(());

/// Milliseconds since the Unix epoch.
fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Waits until the next arXiv request is allowed and records it. The time
/// of the last request is kept in the cache (`arxiv-last-request`), so the
/// delay also holds between successive xtask processes.
fn arxiv_pace() {
    let _guard = ARXIV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache_dir();
    let _ = fs::create_dir_all(&cache);
    let stamp = cache.join("arxiv-last-request");
    let last: u128 = fs::read_to_string(&stamp)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let wait = (last + ARXIV_DELAY.as_millis()).saturating_sub(now_ms());
    if wait > 0 {
        std::thread::sleep(Duration::from_millis(wait.min(60_000) as u64));
    }
    let _ = fs::write(&stamp, now_ms().to_string());
}

/// The corpus cache: `$RETEX_CORPUS_DIR`, or `retex-corpus` in the
/// platform's cache directory (`$XDG_CACHE_HOME` or `~/.cache`,
/// `~/Library/Caches` on macOS, `%LOCALAPPDATA%` on Windows), like
/// retex's own cache but not tied to a retex version or a checkout.
pub fn cache_dir() -> PathBuf {
    let var = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
    if let Some(d) = var("RETEX_CORPUS_DIR") {
        return d.into();
    }
    let platform = if cfg!(windows) {
        var("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| Path::new(&h).join("Library/Caches"))
    } else {
        var("HOME").map(|h| Path::new(&h).join(".cache"))
    };
    var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or(platform)
        .unwrap_or_else(std::env::temp_dir)
        .join("retex-corpus")
}

/// Downloads `url` to `dest` with curl (at most `max_size` bytes).
fn download(url: &str, dest: &Path, max_size: u64) -> Result<()> {
    let out = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--location"])
        .args(["--retry", "3", "--retry-delay", "30"])
        .arg("--user-agent")
        .arg(user_agent())
        .arg("--max-filesize")
        .arg(max_size.to_string())
        .arg("-o")
        .arg(dest)
        .arg(url)
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if out.status.code() == Some(63) {
        let _ = fs::remove_file(dest);
        return Err(format!("{url}: larger than {max_size} bytes (--max-size)"));
    }
    if !out.status.success() {
        let _ = fs::remove_file(dest);
        return Err(format!(
            "download of {url} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// SHA-256 of a file, with `sha256sum`.
pub fn sha256(path: &Path) -> Result<String> {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|e| format!("cannot run sha256sum: {e}"))?;
    let digest = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    if !out.status.success() || digest.len() != 64 {
        return Err(format!("sha256sum failed on {}", path.display()));
    }
    Ok(digest)
}

fn run_tool(cmd: &mut Command, what: &str) -> Result<()> {
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {:?}: {e}", cmd.get_program()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{what} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

fn magic(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut buf = vec![0; 512];
    let mut f = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let n = f.read(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(n);
    Ok(buf)
}

fn is_tar(head: &[u8]) -> bool {
    head.get(257..262) == Some(b"ustar")
}

/// Unpacks an archive into the empty directory `dir`, by content: tar
/// (plain, gzip or xz), zip, or a single gzipped file (arXiv's form of a
/// one-file submission, which becomes `main.tex`).
pub fn unpack(archive: &Path, dir: &Path) -> Result<()> {
    let head = magic(archive)?;
    let tar = |flag: &str| {
        let mut c = Command::new("tar");
        c.arg(flag)
            .arg(archive)
            .arg("-C")
            .arg(dir)
            .args(["--no-same-owner", "--no-same-permissions"]);
        c
    };
    if head.starts_with(&[0x1f, 0x8b]) {
        let plain = archive.with_extension("ungz");
        let out = fs::File::create(&plain).map_err(|e| e.to_string())?;
        let status = Command::new("gzip")
            .arg("-dc")
            .arg(archive)
            .stdout(out)
            .status()
            .map_err(|e| format!("cannot run gzip: {e}"))?;
        if !status.success() {
            let _ = fs::remove_file(&plain);
            return Err(format!("{}: gzip failed", archive.display()));
        }
        let inner = magic(&plain)?;
        let result = if is_tar(&inner) {
            let mut c = Command::new("tar");
            c.arg("-xf")
                .arg(&plain)
                .arg("-C")
                .arg(dir)
                .args(["--no-same-owner", "--no-same-permissions"]);
            run_tool(&mut c, "tar")
        } else if inner.starts_with(b"%PDF") {
            Err("the archive is a PDF (no TeX source)".into())
        } else {
            fs::copy(&plain, dir.join("main.tex"))
                .map(|_| ())
                .map_err(|e| e.to_string())
        };
        let _ = fs::remove_file(&plain);
        result?;
    } else if head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        run_tool(&mut tar("-xJf"), "tar")?;
    } else if head.starts_with(b"PK\x03\x04") {
        run_tool(
            Command::new("unzip")
                .arg("-q")
                .arg(archive)
                .arg("-d")
                .arg(dir),
            "unzip",
        )?;
    } else if is_tar(&head) {
        run_tool(&mut tar("-xf"), "tar")?;
    } else if head.starts_with(b"%PDF") {
        return Err("the archive is a PDF (no TeX source)".into());
    } else {
        return Err(format!("{}: unknown archive format", archive.display()));
    }
    sanitize_tree(dir)
}

/// Unpacks the zip files of a TeX Live documentation tree where they are:
/// some packages ship their manual's sources as a zip (profcollege).
fn unpack_inner_zips(dir: &Path) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            unpack_inner_zips(&path)?;
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            run_tool(
                Command::new("unzip")
                    .args(["-q", "-n"])
                    .arg(&path)
                    .arg("-d")
                    .arg(dir),
                "unzip",
            )?;
            sanitize_tree(dir)?;
        }
    }
    Ok(())
}

/// Removes symbolic links and makes everything readable and writable by
/// the owner (some archives hold read-only files and directories).
fn sanitize_tree(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_symlink() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if ty.is_dir() { 0o755 } else { 0o644 };
            fs::set_permissions(&path, fs::Permissions::from_mode(mode))
                .map_err(|e| e.to_string())?;
        }
        if ty.is_dir() {
            sanitize_tree(&path)?;
        }
    }
    Ok(())
}

/// The unpacked tree of a source, if present and made from an archive with
/// hash `sha256`.
pub fn cached(cache: &Path, source: &Source, sha256: &str) -> Option<PathBuf> {
    let dir = cache.join("src").join(source.key());
    let stamp = cache.join("src").join(format!("{}.sha256", source.key()));
    (dir.is_dir() && fs::read_to_string(stamp).is_ok_and(|s| s.trim() == sha256)).then_some(dir)
}

/// Downloads and unpacks a source unless it is cached. With `expected`,
/// the archive must have that SHA-256. Returns the tree and the hash.
pub fn ensure(
    cache: &Path,
    source: &Source,
    expected: Option<&str>,
    max_size: u64,
) -> Result<(PathBuf, String)> {
    if let Some(h) = expected
        && let Some(dir) = cached(cache, source, h)
    {
        return Ok((dir, h.to_string()));
    }
    let src = cache.join("src");
    let downloads = cache.join("downloads");
    fs::create_dir_all(&src).map_err(|e| format!("{}: {e}", src.display()))?;
    fs::create_dir_all(&downloads).map_err(|e| format!("{}: {e}", downloads.display()))?;
    let key = source.key();
    let archive = downloads.join(format!("{key}.download"));
    let url = source.url();
    if matches!(source, Source::Arxiv(_)) {
        arxiv_pace();
    }
    println!("  fetching {url}");
    download(&url, &archive, max_size)?;
    let digest = sha256(&archive)?;
    if let Some(h) = expected
        && h != digest
    {
        let _ = fs::remove_file(&archive);
        return Err(format!(
            "{url}: sha256 {digest} does not match the manifest's {h}"
        ));
    }
    let dir = src.join(&key);
    let tmp = src.join(format!("{key}.tmp"));
    for d in [&dir, &tmp] {
        if d.exists() {
            fs::remove_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
    }
    fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut result = unpack(&archive, &tmp);
    if result.is_ok() && matches!(source, Source::TexLive(_)) {
        result = unpack_inner_zips(&tmp.join("doc"));
    }
    let _ = fs::remove_file(&archive);
    if let Err(e) = result {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("{url}: {e}"));
    }
    fs::rename(&tmp, &dir).map_err(|e| e.to_string())?;
    fs::write(src.join(format!("{key}.sha256")), format!("{digest}\n"))
        .map_err(|e| e.to_string())?;
    Ok((dir, digest))
}

/// The tree of an entry with `also`: its archive, with the files of the
/// others next to its main file (their directories dropped), keyed by
/// `name`, if present and made from archives with these hashes.
pub fn cached_merged(cache: &Path, name: &str, parts: &[(Source, String)]) -> Option<PathBuf> {
    let dir = cache.join("src").join(format!("merged-{name}"));
    let stamp = cache.join("src").join(format!("merged-{name}.sha256"));
    let hashes: Vec<&str> = parts.iter().map(|(_, h)| h.as_str()).collect();
    (dir.is_dir() && fs::read_to_string(stamp).is_ok_and(|s| s.trim() == hashes.join(" ")))
        .then_some(dir)
}

/// Downloads and unpacks the archives `parts` (each with its SHA-256) and
/// merges them: the first's tree, with the files of the others in its
/// directory `next_to` (TeX Live's `.doc` and `.source` archives keep a
/// package's manual and its `.dtx` in different directories).
pub fn ensure_merged(
    cache: &Path,
    name: &str,
    parts: &[(Source, String)],
    next_to: &Path,
    max_size: u64,
) -> Result<PathBuf> {
    if let Some(dir) = cached_merged(cache, name, parts) {
        return Ok(dir);
    }
    let src = cache.join("src");
    let dir = src.join(format!("merged-{name}"));
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (i, (source, sha256)) in parts.iter().enumerate() {
        let (tree, _) = ensure(cache, source, Some(sha256), max_size)?;
        if i == 0 {
            copy_tree(&tree, &dir, false)?;
        } else {
            let to = dir.join(next_to);
            fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
            copy_tree(&tree, &to, true)?;
        }
    }
    let hashes: Vec<&str> = parts.iter().map(|(_, h)| h.as_str()).collect();
    fs::write(
        src.join(format!("merged-{name}.sha256")),
        format!("{}\n", hashes.join(" ")),
    )
    .map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Copies the files of `from` into `to`, replacing those there; `flat`:
/// all of them into `to` itself.
fn copy_tree(from: &Path, to: &Path, flat: bool) -> Result<()> {
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let dest = to.join(entry.file_name());
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            if flat {
                copy_tree(&entry.path(), to, true)?;
                continue;
            }
            fs::create_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
            copy_tree(&entry.path(), &dest, false)?;
        } else {
            fs::copy(entry.path(), &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
    }
    Ok(())
}

/// Removes the unpacked tree of a source.
pub fn remove(cache: &Path, source: &Source) {
    let src = cache.join("src");
    let _ = fs::remove_dir_all(src.join(source.key()));
    let _ = fs::remove_file(src.join(format!("{}.sha256", source.key())));
}

/// Metadata of an arXiv paper, from the API.
#[derive(Clone, Debug, Default)]
pub struct ArxivPaper {
    /// Identifier with version.
    pub id: String,
    /// Title, whitespace collapsed.
    pub title: String,
    /// Primary category (`math.AG`).
    pub category: String,
    /// Publication date of version 1 (`2017-06-12`).
    pub published: String,
}

/// Percent-encodes a query-string value.
fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn xml_text(s: &str) -> String {
    let s = s
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parses the entries of an arXiv API (Atom) response.
pub fn parse_atom(xml: &str) -> Vec<ArxivPaper> {
    let entry = Regex::new(r"(?s)<entry>(.*?)</entry>").expect("valid regex");
    let id = Regex::new(r"<id>https?://arxiv\.org/abs/([^<]+)</id>").expect("valid regex");
    let title = Regex::new(r"(?s)<title>(.*?)</title>").expect("valid regex");
    let cat = Regex::new(r#"<arxiv:primary_category[^>]*term="([^"]+)""#).expect("valid regex");
    let published = Regex::new(r"<published>(\d{4}-\d\d-\d\d)").expect("valid regex");
    entry
        .captures_iter(xml)
        .filter_map(|c| {
            let body = &c[1];
            Some(ArxivPaper {
                id: id.captures(body)?[1].to_string(),
                title: title
                    .captures(body)
                    .map(|t| xml_text(&t[1]))
                    .unwrap_or_default(),
                category: cat
                    .captures(body)
                    .map(|t| t[1].to_string())
                    .unwrap_or_default(),
                published: published
                    .captures(body)
                    .map(|t| t[1].to_string())
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// Runs an arXiv API query (`query` is the query string after `?`).
fn arxiv_api(query: &str) -> Result<Vec<ArxivPaper>> {
    arxiv_pace();
    let url = format!("https://export.arxiv.org/api/query?{query}");
    let out = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--location"])
        .args(["--retry", "3", "--retry-delay", "30"])
        .arg("--user-agent")
        .arg(user_agent())
        .arg(&url)
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "arXiv API request failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(parse_atom(&String::from_utf8_lossy(&out.stdout)))
}

/// Looks up papers by id (with or without version; the API answers with
/// the latest version when none is given).
pub fn arxiv_lookup(ids: &[String]) -> Result<Vec<ArxivPaper>> {
    let mut out = Vec::new();
    for chunk in ids.chunks(50) {
        out.extend(arxiv_api(&format!(
            "id_list={}&max_results={}",
            url_encode(&chunk.join(",")),
            chunk.len()
        ))?);
    }
    Ok(out)
}

/// Searches arXiv (`query` in the API's syntax, e.g.
/// `cat:math.AG AND submittedDate:[201801010000 TO 201812312359]`).
pub fn arxiv_search(query: &str, max: usize, start: usize) -> Result<Vec<ArxivPaper>> {
    arxiv_api(&format!(
        "search_query={}&start={start}&max_results={max}",
        url_encode(query)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atom() {
        let xml = r#"<feed><entry>
    <id>http://arxiv.org/abs/1706.03762v7</id>
    <published>2017-06-12T17:57:34Z</published>
    <title>Attention Is All
      You Need &amp; More</title>
    <arxiv:primary_category xmlns:arxiv="http://arxiv.org/schemas/atom" term="cs.CL" scheme="x"/>
  </entry></feed>"#;
        let p = parse_atom(xml);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].id, "1706.03762v7");
        assert_eq!(p[0].title, "Attention Is All You Need & More");
        assert_eq!(p[0].category, "cs.CL");
        assert_eq!(p[0].published, "2017-06-12");
    }

    #[test]
    fn encoding() {
        assert_eq!(url_encode("cat:math.AG AND x"), "cat%3Amath.AG%20AND%20x");
    }

    #[test]
    fn unpack_single_gzip_file() {
        let dir = std::env::temp_dir().join(format!("retex-xtask-unpack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("out")).unwrap();
        let tex = dir.join("paper");
        fs::write(&tex, "\\documentclass{article}\n").unwrap();
        let ok = Command::new("gzip")
            .arg("-k")
            .arg(&tex)
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            unpack(&dir.join("paper.gz"), &dir.join("out")).unwrap();
            assert!(dir.join("out/main.tex").is_file());
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
