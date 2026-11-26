//! Reading a bundle: the archive is extracted once into the cache, in a
//! directory named by its SHA-256 checksum, and then read as an ordinary
//! tree (`docs/design/bundles.md`, section 5).

use std::io::Read;
use std::path::{Path, PathBuf};

use super::Bundle;
use crate::tree::{Error, Lock};

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The SHA-256 checksum of `data`, in lowercase hexadecimal.
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The most an archive may hold once decompressed (a bundle of all of
/// TeX Live would be about 5 GB).
const MAX_TAR: u64 = 8 << 30;

/// Extracts the bundle archive `data` into `<cache>/<checksum>/` (the
/// first 16 hexadecimal digits of its SHA-256), unless it is there
/// already, and opens it. When `expected` is given, the archive's
/// checksum must be that one.
///
/// Concurrent processes are safe: the archive is extracted into a
/// temporary directory beside the final one, under the lock file of
/// `cache`, and renamed into place. Files get the modification time 0
/// (1970), as in the archive, so that the format's key stays the same
/// for a bundle. Only directories and regular files are extracted, and
/// only below the archive's top directory.
pub fn extract(data: &[u8], expected: Option<&str>, cache: &Path) -> Result<Bundle, Error> {
    let sum = sha256_hex(data);
    if let Some(e) = expected
        && !e.eq_ignore_ascii_case(&sum)
    {
        return Err(Error::Integrity(format!(
            "the bundle's archive has the SHA-256 checksum {sum}, not {e}"
        )));
    }
    let dest = cache.join(&sum[..16]);
    if let Ok(b) = Bundle::open(&dest) {
        return Ok(b);
    }
    let _lock = Lock::acquire(cache)?;
    // Made by another process while this one waited.
    if let Ok(b) = Bundle::open(&dest) {
        return Ok(b);
    }
    let tmp = cache.join(format!(".tmp-{}-{}", &sum[..16], retex_kpath::process_id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(io(&tmp))?;
    let result = unpack(data, &tmp);
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    // A directory left by an extraction that did not finish.
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&tmp, &dest).map_err(io(&dest))?;
    Bundle::open(&dest).map_err(|e| Error::Integrity(e.to_string()))
}

fn unpack(data: &[u8], dir: &Path) -> Result<(), Error> {
    let bad = |e: std::io::Error| Error::Integrity(format!("the bundle's archive: {e}"));
    let xz = lzma_rust2::XzReader::new(data, true).take(MAX_TAR);
    let mut archive = tar::Archive::new(xz);
    let mut top: Option<String> = None;
    for entry in archive.entries().map_err(bad)? {
        let mut entry = entry.map_err(bad)?;
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        let name = entry
            .path()
            .map_err(bad)?
            .to_string_lossy()
            .replace('\\', "/");
        let mut parts = name.split('/').filter(|c| !c.is_empty() && *c != ".");
        let Some(first) = parts.next() else { continue };
        match &top {
            None => top = Some(first.to_owned()),
            Some(t) if t == first => {}
            Some(t) => {
                return Err(Error::Integrity(format!(
                    "the bundle's archive has {name} outside its directory {t}/"
                )));
            }
        }
        let rest: Vec<&str> = parts.collect();
        if rest.iter().any(|c| *c == ".." || c.contains(':')) || name.starts_with('/') {
            return Err(Error::Integrity(format!(
                "the bundle's archive has the path {name}"
            )));
        }
        if rest.is_empty() {
            continue;
        }
        let dest = rest.iter().fold(dir.to_path_buf(), |p, c| p.join(c));
        if kind.is_dir() {
            std::fs::create_dir_all(&dest).map_err(io(&dest))?;
            continue;
        }
        if let Some(d) = dest.parent() {
            std::fs::create_dir_all(d).map_err(io(d))?;
        }
        let mut out = std::fs::File::create(&dest).map_err(io(&dest))?;
        std::io::copy(&mut entry, &mut out).map_err(io(&dest))?;
        out.set_modified(std::time::UNIX_EPOCH).map_err(io(&dest))?;
    }
    if top.is_none() {
        return Err(Error::Integrity("the bundle's archive is empty".to_owned()));
    }
    Ok(())
}

/// The bundle archive at `path`, read and extracted into `cache` (see
/// [`extract`]).
pub fn extract_file(path: &Path, expected: Option<&str>, cache: &Path) -> Result<Bundle, Error> {
    let data = std::fs::read(path).map_err(io(path))?;
    extract(&data, expected, cache).map_err(|e| match e {
        Error::Integrity(m) => Error::Integrity(format!("{}: {m}", path.display())),
        e => e,
    })
}

/// The bundle trees in `cache` other than `keep`: those `retex packages
/// prune` removes.
pub fn unused(cache: &Path, keep: Option<&Path>) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(cache) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir() && Some(p.as_path()) != keep)
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| !n.to_string_lossy().starts_with('.'))
        })
        .collect();
    out.sort();
    out
}
