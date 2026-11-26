//! Writes the constants of the archive from `core.lock`, and includes
//! the archive `retex-core-YEAR.tar.xz` when it is in the crate's
//! directory (always in the published crate; in a Git checkout only
//! after `retex bundle core.txt --locked --out crates/retex-data`).

use std::path::Path;

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let dir = Path::new(&dir);
    println!("cargo::rerun-if-changed=core.lock");
    let lock = std::fs::read_to_string(dir.join("core.lock")).expect("core.lock");
    let mut name = String::new();
    let mut year = String::new();
    let mut sha256 = String::new();
    let mut packages: Vec<(String, String)> = Vec::new();
    let mut in_package = false;
    for line in lock.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            in_package = true;
            packages.push((String::new(), String::new()));
            continue;
        }
        let Some((k, v)) = line.split_once(" = ") else {
            continue;
        };
        let v = v.trim_matches('"').to_owned();
        match (in_package, k) {
            (false, "name") => name = v,
            (false, "year") => year = v,
            (false, "archive-sha256") => sha256 = v,
            (true, "name") => packages.last_mut().expect("a package").0 = v,
            (true, "revision") => packages.last_mut().expect("a package").1 = v,
            _ => {}
        }
    }
    assert!(
        !name.is_empty() && !year.is_empty() && sha256.len() == 64,
        "core.lock lacks the name, the year or the archive's checksum"
    );
    let file = format!("retex-{name}-{year}.tar.xz");
    let archive = dir.join(&file);
    println!("cargo::rerun-if-changed={file}");
    // A published crate always has the archive: cargo writes
    // Cargo.toml.orig into the package it makes.
    let packaged = dir.join("Cargo.toml.orig").is_file();
    let bytes = if archive.is_file() {
        format!("include_bytes!({:?})", archive.display().to_string())
    } else if packaged {
        panic!("the package of retex-data has no {file}");
    } else {
        "&[]".to_owned()
    };
    let list: Vec<String> = packages
        .iter()
        .map(|(n, r)| format!("({n:?}, {r})"))
        .collect();
    let code = format!(
        "/// The archive (`{file}`), or nothing in a build from a Git checkout that has\n\
         /// not made it (see [`available`]).\n\
         pub const ARCHIVE: &[u8] = {bytes};\n\
         /// The bundle's name.\npub const NAME: &str = {name:?};\n\
         /// Its TeX Live year.\npub const YEAR: u16 = {year};\n\
         /// The archive's file name.\npub const FILE_NAME: &str = {file:?};\n\
         /// The SHA-256 checksum of [`ARCHIVE`], in lowercase hexadecimal.\n\
         pub const SHA256: &str = {sha256:?};\n\
         /// The TeX Live packages in the archive, with their revisions.\n\
         pub const PACKAGES: &[(&str, u32)] = &[{}];\n",
        list.join(", ")
    );
    let out = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(Path::new(&out).join("data.rs"), code).expect("OUT_DIR is writable");
}
