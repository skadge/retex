//! The build's identity for `retex --version`: `+<commit>` after the
//! version when retex is built from a Git checkout that is not at the
//! version's release tag (a development build), nothing otherwise (a
//! release, or a crate from crates.io, which has no Git history).

use std::path::PathBuf;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn main() {
    let version = env!("CARGO_PKG_VERSION");
    let mut build = String::new();
    // retex's own checkout: this file is tracked in it (a crate unpacked
    // from crates.io may sit inside some other repository).
    let ours = git(&["ls-files", "--error-unmatch", "build.rs"]).is_some();
    if let Some(commit) = git(&["rev-parse", "--short=7", "HEAD"]).filter(|_| ours) {
        let tagged = git(&["describe", "--exact-match", "--tags", "HEAD"])
            .is_some_and(|t| t.lines().any(|t| t == version));
        if !tagged {
            build = format!("+{commit}");
        }
        // Built again when HEAD moves: a commit, a checkout, a tag.
        if let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) {
            let dir = PathBuf::from(dir);
            println!("cargo:rerun-if-changed={}", dir.join("HEAD").display());
            if let Some(common) = git(&["rev-parse", "--git-common-dir"]) {
                let common = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(common);
                println!(
                    "cargo:rerun-if-changed={}",
                    common.join("packed-refs").display()
                );
                println!(
                    "cargo:rerun-if-changed={}",
                    common.join("refs/tags").display()
                );
                if let Some(head) = git(&["symbolic-ref", "-q", "HEAD"]) {
                    println!("cargo:rerun-if-changed={}", common.join(head).display());
                }
            }
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-env=RETEX_BUILD={build}");
}
