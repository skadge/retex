//! Shared helpers for the differential tests.

#![allow(dead_code)]

use std::io::Read;
use std::path::PathBuf;

use retex_kpath::{FileFormat, Kpathsea, Options};

/// Reads a test data file, decompressing `.gz` files.
pub fn read_data(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    if name.ends_with(".gz") {
        let mut s = String::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_string(&mut s)
            .expect("gunzip");
        s
    } else {
        String::from_utf8(bytes).expect("utf-8")
    }
}

/// A kpathsea instance, or `None` when no TeX installation is found.
pub fn kpse() -> Option<Kpathsea> {
    Kpathsea::new(Options::lualatex()).ok()
}

/// Finds an OpenType font file by name.
pub fn find_font(k: &mut Kpathsea, name: &str) -> Option<PathBuf> {
    k.find_file(name, FileFormat::OpenType)
}
