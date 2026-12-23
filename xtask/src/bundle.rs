//! `cargo xtask bundle-check [ARCHIVE]`: the bundle's documents typeset
//! with nothing but the bundle visible (`docs/design/bundles.md`,
//! section 8).
//!
//! The archive is the one of `crates/retex-data/core.lock`: without
//! ARCHIVE, `retex bundle crates/retex-data/core.txt --locked` makes it
//! from the lock's repository; an ARCHIVE given must have the lock's
//! SHA-256 (`--any-archive` takes another, an archive under test). An
//! archive made otherwise (`--from installed`) may hold files the lock's
//! does not, and pass where the lock's archive fails. Each run of retex
//! has a time limit (`--timeout`, 300 seconds by default): a document
//! that does not end fails.
//!
//! retex runs in `bwrap` with the system's programs and libraries, the
//! archive and its own binary, and the TeX trees hidden by empty `tmpfs`
//! mounts (`/usr/share/texlive`, `/usr/share/texmf`, `/var/lib/texmf`,
//! `/etc/texmf`), without network and with a cleared environment. The
//! documents of `crates/retex-data/core/` go through `cargo xtask oracle`
//! with that sandbox as the candidate engine, against `lualatex` of the
//! installed TeX Live. Then `crates/retex-data/checks/t1.tex`, which
//! needs Latin Modern's Type 1 fonts, must fail offline with an error
//! naming the package `lm`; with `--online`, the same sandbox with the
//! network must download `lm` and typeset it. `checks/pdflatex.tex`, in
//! the pdfTeX identity, must typeset offline (its format is built with
//! the bundle's languages only); with `--online`,
//! `checks/pdflatex-german.tex` must download German's patterns and
//! build the format again with them. The archive's `MANIFEST.toml` must
//! give a licence for every package and file.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util::{self, Args, Result, TempDir};

const USAGE: &str = "usage: cargo xtask bundle-check [ARCHIVE] [--retex BIN] [--online] [--keep] \
                     [--timeout SECS] [--any-archive]";

/// The time limit of each run of retex, by default.
const DEFAULT_TIMEOUT: u64 = 300;

/// The wrapper that runs `retex` in the sandbox.
fn wrapper(retex: &Path, archive: &Path, cache: &Path, network: bool, timeout: u64) -> String {
    let file = archive
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // The TeX trees and bundles of the system, hidden where they exist
    // (bwrap cannot make a mount point in the read-only /usr).
    let hidden: String = [
        "/usr/share/texlive",
        "/usr/share/texmf",
        "/var/lib/texmf",
        "/etc/texmf",
        "/usr/local/share/texmf",
        "/usr/local/share/retex",
        "/usr/share/retex",
        "/usr/local/texlive",
    ]
    .iter()
    .filter(|d| Path::new(d).is_dir())
    .map(|d| format!("--tmpfs {d} "))
    .collect();
    format!(
        "#!/bin/sh\n\
         # retex with the bundle {file} and no TeX Live (cargo xtask bundle-check)\n\
         exec timeout --kill-after=10 {timeout} bwrap --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib64 /lib64 \\\n\
         \x20 --symlink usr/bin /bin --ro-bind /etc /etc --proc /proc --dev /dev --tmpfs /tmp \\\n\
         \x20 {hidden}\\\n\
         \x20 --ro-bind '{retex}' /sandbox/bin/retex --ro-bind '{archive}' /sandbox/{file} \\\n\
         \x20 --bind '{cache}' /sandbox/cache --bind \"$PWD\" \"$PWD\" --chdir \"$PWD\" \\\n\
         \x20 {net}--clearenv --setenv PATH /usr/bin --setenv HOME /sandbox/cache/home \\\n\
         \x20 --setenv RETEX_CACHE /sandbox/cache --setenv RETEX_BUNDLE /sandbox/{file} \\\n\
         \x20 --setenv SOURCE_DATE_EPOCH \"${{SOURCE_DATE_EPOCH:-{epoch}}}\" \\\n\
         \x20 --setenv FORCE_SOURCE_DATE \"${{FORCE_SOURCE_DATE:-1}}\" \\\n\
         \x20 --setenv max_print_line \"${{max_print_line:-79}}\" \\\n\
         \x20 /sandbox/bin/retex \"$@\"\n",
        retex = retex.display(),
        archive = archive.display(),
        cache = cache.display(),
        // With the network, the name lookup's configuration, which
        // systemd's /etc/resolv.conf links into /run.
        net = if !network {
            "--unshare-net ".to_owned()
        } else if Path::new("/run/systemd/resolve").is_dir() {
            "--ro-bind /run/systemd/resolve /run/systemd/resolve ".to_owned()
        } else {
            String::new()
        },
        epoch = util::SOURCE_DATE_EPOCH,
    )
}

fn write_wrapper(dir: &Path, name: &str, text: &str) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(name);
    std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| e.to_string())?;
    Ok(p)
}

/// Runs `wrapper` on `doc` in a copy of its directory; returns the exit
/// status, the standard error and whether a PDF was written.
fn typeset(wrapper: &Path, doc: &Path, args: &[&str]) -> Result<(bool, String, bool)> {
    let tmp = TempDir::new("bundle-check", false)?;
    util::copy_document_dir(doc, tmp.path())?;
    let name = doc.file_name().ok_or("a document has a name")?;
    let out = Command::new(wrapper)
        .args(args)
        .arg(name)
        .current_dir(tmp.path())
        .output()
        .map_err(|e| format!("{}: {e}", wrapper.display()))?;
    let mut pdf = PathBuf::from(name);
    pdf.set_extension("pdf");
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        tmp.path().join(pdf).is_file(),
    ))
}

/// The value of `key = "..."` in the lock `text`.
fn lock_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.trim_start().strip_prefix('='))
        .map(|v| v.trim().trim_matches('"'))
}

/// Fails unless `archive` has the SHA-256 of the lock `lock`.
fn check_locked(archive: &Path, lock: &Path) -> Result<()> {
    let text = std::fs::read_to_string(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    let want = lock_value(&text, "archive-sha256")
        .ok_or_else(|| format!("{}: no archive-sha256", lock.display()))?;
    let out = Command::new("sha256sum")
        .arg(archive)
        .output()
        .map_err(|e| format!("sha256sum: {e}"))?;
    let have = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned();
    if have != want {
        return Err(format!(
            "{} is not the archive of {} (SHA-256 {have}, the lock has {want}): leave ARCHIVE \
             out to make the lock's archive, or pass --any-archive to check this one",
            archive.display(),
            lock.display()
        ));
    }
    Ok(())
}

/// The archive of the lock `lock`, made by `retex bundle --locked` in
/// `dir` from the lock's repository.
fn locked_archive(
    retex: &Path,
    root: &Path,
    lock: &Path,
    dir: &Path,
    timeout: u64,
) -> Result<PathBuf> {
    let list = root.join("crates/retex-data/core.txt");
    let out = dir.join("archive");
    println!("bundle-check: making the archive of {}", lock.display());
    let status = Command::new(retex)
        .arg("bundle")
        .arg(&list)
        .arg("--locked")
        .arg("--lock")
        .arg(lock)
        .arg("--out")
        .arg(&out)
        .args(["--timeout", &timeout.to_string()])
        .status()
        .map_err(|e| format!("{}: {e}", retex.display()))?;
    if !status.success() {
        return Err(format!("retex bundle {} --locked failed", list.display()));
    }
    let text = std::fs::read_to_string(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    let name = lock_value(&text, "name").unwrap_or("core");
    let year = lock_value(&text, "year").unwrap_or_default();
    Ok(out.join(format!("retex-{name}-{year}.tar.xz")))
}

/// The lines of the archive's `MANIFEST.toml` that leave a licence out:
/// a package without one, and files marked `unknown`.
fn missing_licences(manifest: &str) -> Vec<String> {
    let mut name = "";
    let mut out = Vec::new();
    for l in manifest.lines() {
        if let Some(n) = l
            .strip_prefix("name = ")
            .or_else(|| l.strip_prefix("package = "))
        {
            name = n.trim_matches('"');
        } else if l == "licence = []" {
            out.push(format!("`{name}`: no licence"));
        } else if l == "licence = \"unknown\"" {
            out.push(format!("`{name}`: files of unknown licence"));
        }
    }
    out
}

/// The `MANIFEST.toml` of `archive`.
fn manifest(archive: &Path) -> Result<String> {
    let out = Command::new("tar")
        .arg("-xJOf")
        .arg(archive)
        .args([
            "--wildcards",
            "--no-wildcards-match-slash",
            "*/MANIFEST.toml",
        ])
        .output()
        .map_err(|e| format!("tar: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(format!("{}: no MANIFEST.toml", archive.display()));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

/// Runs the command; returns whether every check passed.
pub fn run(mut args: Args) -> Result<bool> {
    let root = util::workspace_root();
    let retex = args
        .value(&["--retex"])?
        .map_or_else(|| root.join("target/release/retex"), PathBuf::from);
    let online = args.flag("--online");
    let keep = args.flag("--keep");
    let any_archive = args.flag("--any-archive");
    let timeout = match args.value(&["--timeout"])? {
        Some(t) => t
            .parse()
            .map_err(|_| "--timeout takes a number of seconds".to_owned())?,
        None => DEFAULT_TIMEOUT,
    };
    let given = match args.positional()?.as_slice() {
        [a] => Some(PathBuf::from(a)),
        [] => None,
        _ => return Err(USAGE.to_owned()),
    };
    let retex = std::fs::canonicalize(&retex).map_err(|e| format!("{}: {e}", retex.display()))?;
    if Command::new("bwrap").arg("--version").output().is_err() {
        return Err("bundle-check needs bwrap (bubblewrap)".to_owned());
    }
    let tmp = TempDir::new("bundle-sandbox", keep)?;
    let lock = root.join("crates/retex-data/core.lock");
    let archive = match given {
        Some(a) => {
            let a = std::fs::canonicalize(&a).map_err(|e| format!("{}: {e}", a.display()))?;
            if !any_archive {
                check_locked(&a, &lock)?;
            }
            a
        }
        None => locked_archive(&retex, &root, &lock, tmp.path(), timeout)?,
    };
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(cache.join("home")).map_err(|e| e.to_string())?;
    let offline = write_wrapper(
        tmp.path(),
        "retex",
        &wrapper(&retex, &archive, &cache, false, timeout),
    )?;
    let mut ok = true;

    for m in missing_licences(&manifest(&archive)?) {
        eprintln!("bundle-check: MANIFEST.toml: {m} (crates/retex-data/licenses/files.toml)");
        ok = false;
    }

    // Nothing else is visible: `--version` names the bundle as the tree.
    let v = Command::new(&offline)
        .arg("--version")
        .output()
        .map_err(|e| e.to_string())?;
    let version = String::from_utf8_lossy(&v.stdout);
    println!("{version}");

    // The documents, against lualatex of the installed TeX Live.
    let docs = root.join("crates/retex-data/core");
    // The logs differ in their line breaks (the bundle's tree is at
    // another path than the reference's): not compared.
    let mut oracle = vec![
        "--no-log".to_owned(),
        "--engine".to_owned(),
        offline.display().to_string(),
        docs.join("*.tex").display().to_string(),
    ];
    if keep {
        oracle.push("--keep".to_owned());
    }
    if !crate::oracle::run(Args::new(oracle))? {
        eprintln!("bundle-check: the documents typeset from the bundle differ from lualatex's");
        ok = false;
    }

    // A T1 document offline: an error naming the package.
    let t1 = root.join("crates/retex-data/checks/t1.tex");
    let (_, stderr, pdf) = typeset(&offline, &t1, &[])?;
    let named = stderr.contains("`lm`");
    println!(
        "t1.tex offline: {} PDF; the error names lm: {named}\n{stderr}",
        if pdf { "a" } else { "no" }
    );
    if !named {
        ok = false;
    }
    // As pdflatex offline: the format has the bundle's languages.
    let pdflatex = root.join("crates/retex-data/checks/pdflatex.tex");
    let (status, stderr, pdf) = typeset(&offline, &pdflatex, &[])?;
    println!("pdflatex.tex offline: status ok {status}, PDF {pdf}\n{stderr}");
    if !(status && pdf) {
        eprintln!("bundle-check: pdflatex.tex did not typeset offline");
        ok = false;
    }
    if online {
        let net = write_wrapper(
            tmp.path(),
            "retex-net",
            &wrapper(&retex, &archive, &cache, true, timeout),
        )?;
        let (status, stderr, pdf) = typeset(&net, &t1, &[])?;
        println!("t1.tex online: status ok {status}, PDF {pdf}\n{stderr}");
        let lm = cache.join("texlive/2026/texmf-dist/fonts/type1/public/lm/lmr10.pfb");
        if !(status && pdf && lm.is_file()) {
            eprintln!("bundle-check: t1.tex did not download lm and typeset");
            ok = false;
        }
        // German as pdflatex: the patterns downloaded, the format built
        // again with them.
        let german = root.join("crates/retex-data/checks/pdflatex-german.tex");
        let (status, stderr, pdf) = typeset(&net, &german, &[])?;
        println!("pdflatex-german.tex online: status ok {status}, PDF {pdf}\n{stderr}");
        if !(status && pdf && stderr.contains("hyphenation patterns of")) {
            eprintln!(
                "bundle-check: pdflatex-german.tex did not download German's patterns and typeset"
            );
            ok = false;
        }
    }
    Ok(ok)
}

#[cfg(test)]
mod tests {
    use super::missing_licences;

    #[test]
    fn licences_left_out_are_found() {
        let ok = "name = \"core\"\n[[package]]\nname = \"a\"\nlicence = [\"pd\"]\n\
                  [[files]]\npackage = \"a\"\nlicence = \"pd\"\n";
        assert!(missing_licences(ok).is_empty());
        let bad = "[[package]]\nname = \"a\"\nlicence = []\n\
                   [[files]]\npackage = \"b\"\nlicence = \"unknown\"\n";
        assert_eq!(
            missing_licences(bad),
            ["`a`: no licence", "`b`: files of unknown licence"]
        );
    }
}
