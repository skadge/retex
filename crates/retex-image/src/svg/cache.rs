//! Conversions of SVG files kept in a directory.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use super::{Converted, find, to_pdf};
use crate::Error;

/// The version of the conversion: files in the cache that another one made
/// are not used. To be raised with a change of what [`to_pdf`] writes.
const REVISION: u32 = 1;

/// The start of a cache file: then the number of notes, and the notes and
/// the PDF file, each after its length.
const CACHE_MAGIC: &[u8; 8] = b"RTXSVG01";

thread_local! {
    static CACHE_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Sets the directory where [`to_pdf_cached`] keeps conversions (on this
/// thread). Without one, files are converted each time.
pub fn set_cache_dir(dir: Option<PathBuf>) {
    CACHE_DIR.with_borrow_mut(|d| *d = dir);
}

/// Whether the conversion of `data` depends on `data` alone: no text (and
/// so no installed font) and no images, which may be other files. What
/// cannot be told (compressed files, entities) counts as depending on
/// something else.
fn self_contained(data: &[u8]) -> bool {
    !data.starts_with(&[0x1f, 0x8b])
        && find(data, b"<!ENTITY").is_none()
        && find(data, b"feImage").is_none()
        && !data
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c == b'<' || c == b':')
            .any(|(i, _)| {
                let name = &data[i + 1..];
                name.starts_with(b"text") || name.starts_with(b"image")
            })
}

/// [`to_pdf`], from the cache if it holds the conversion of the same file
/// (a drawing with many paths can take longer than the rest of the
/// document).
pub fn to_pdf_cached(data: &[u8], dir: Option<&Path>) -> Result<Converted, Error> {
    let cache = CACHE_DIR
        .with_borrow(Clone::clone)
        .filter(|_| self_contained(data));
    let Some(cache) = cache else {
        return to_pdf(data, dir);
    };
    let hash = data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let name = format!("{hash:016x}-{:x}-r{REVISION}.svg.img", data.len());
    let path = cache.join(&name);
    if let Some(c) = std::fs::read(&path).ok().and_then(|b| from_cache(&b)) {
        return Ok(c);
    }
    let c = to_pdf(data, dir)?;
    // Written under a temporary name and renamed, so that concurrent runs
    // never read a partial file; failures are ignored.
    let process = if cfg!(target_family = "wasm") {
        // (No processes, and `id` panics.)
        0
    } else {
        std::process::id()
    };
    let tmp = cache.join(format!("{name}.{process}"));
    if std::fs::create_dir_all(&cache).is_ok()
        && std::fs::write(&tmp, to_cache(&c)).is_ok()
        && std::fs::rename(&tmp, &path).is_err()
    {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(c)
}

fn to_cache(c: &Converted) -> Vec<u8> {
    let mut out = CACHE_MAGIC.to_vec();
    out.extend_from_slice(&(c.warnings.len() as u64).to_le_bytes());
    for part in c
        .warnings
        .iter()
        .map(String::as_bytes)
        .chain([c.pdf.as_slice()])
    {
        out.extend_from_slice(&(part.len() as u64).to_le_bytes());
        out.extend_from_slice(part);
    }
    out
}

fn from_cache(data: &[u8]) -> Option<Converted> {
    fn number(d: &mut &[u8]) -> Option<usize> {
        let (n, rest) = d.split_first_chunk::<8>()?;
        *d = rest;
        usize::try_from(u64::from_le_bytes(*n)).ok()
    }
    fn part<'a>(d: &mut &'a [u8]) -> Option<&'a [u8]> {
        let n = number(d)?;
        let (part, rest) = d.split_at_checked(n)?;
        *d = rest;
        Some(part)
    }
    let mut d = data.strip_prefix(CACHE_MAGIC)?;
    let mut warnings = Vec::new();
    for _ in 0..number(&mut d)? {
        warnings.push(String::from_utf8(part(&mut d)?.to_vec()).ok()?);
    }
    let pdf = part(&mut d)?.to_vec();
    d.is_empty().then_some(Converted { pdf, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions_are_cached_only_when_they_depend_on_the_file_alone() {
        for (svg, alone) in [
            (r#"<svg><path d="M0 0h9v9z"/></svg>"#, true),
            ("<svg><text>a</text></svg>", false),
            ("<s:svg><s:text>a</s:text></s:svg>", false),
            (r#"<svg><image href="a.png"/></svg>"#, false),
            (r#"<!DOCTYPE svg [<!ENTITY a "b">]><svg/>"#, false),
        ] {
            assert_eq!(self_contained(svg.as_bytes()), alone, "{svg}");
        }
        assert!(!self_contained(&[0x1f, 0x8b, 8]));
        let c = Converted {
            pdf: b"%PDF-".to_vec(),
            warnings: vec!["é".to_owned(), String::new()],
        };
        let bytes = to_cache(&c);
        let back = from_cache(&bytes).unwrap();
        assert_eq!((back.pdf, back.warnings), (c.pdf, c.warnings));
        for n in 0..bytes.len() {
            assert!(from_cache(&bytes[..n]).is_none());
        }
    }

    #[test]
    fn cached_conversion_is_the_conversion() {
        let dir = std::env::temp_dir().join(format!("retex-svg-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">
            <path d="M0 0h9v9z" fill="#123456"/></svg>"##;
        let want = to_pdf(svg, None).unwrap().pdf;
        set_cache_dir(Some(dir.clone()));
        let made = to_pdf_cached(svg, None).unwrap().pdf;
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let read = to_pdf_cached(svg, None).unwrap().pdf;
        set_cache_dir(None);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(made == want && read == want);
    }
}
