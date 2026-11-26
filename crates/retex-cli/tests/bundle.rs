//! `retex bundle` on retex-texlive's test repository (a signed package
//! database of TeX Live 2025 with four small packages), and the bundle
//! it makes as `RETEX_BUNDLE`: the lock, `--locked`, the report, and
//! `--version`.

#![cfg(feature = "download")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../retex-texlive/testdata")
}

fn retex(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.args(args)
        .current_dir(dir)
        .env("RETEX_CACHE", dir.join("cache"))
        .env("RETEX_CONFIG", dir.join("retex.toml"))
        .env("RETEX_TEXLIVE_KEYRING", testdata().join("test-key.gpg"))
        .env_remove("RETEX_BUNDLE")
        .env_remove("RETEX_TL");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn bundle_lock_and_locked() {
    let d = std::env::temp_dir().join(format!("retex-bundle-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("licenses")).unwrap();
    std::fs::write(
        d.join("test.txt"),
        "# a test bundle\ntlpkg demo hyphen-base kpathsea\nexclude *.cfg\nfont /x.ttf\n",
    )
    .unwrap();
    let repo = testdata().join("repo");
    let repo = repo.to_str().unwrap();
    let args = [
        "bundle",
        "test.txt",
        "--year",
        "2025",
        "--from",
        repo,
        "--out",
        "out",
        "--message-format=json",
    ];
    let o = retex(&d, &args, &[]);
    assert!(o.status.success(), "{}", text(&o));
    let report: serde_json::Value =
        serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", text(&o)));
    assert_eq!(report["type"], "bundle");
    assert_eq!(report["year"], 2025);
    assert_eq!(report["packages"].as_array().unwrap().len(), 3);
    let lock = std::fs::read_to_string(d.join("test.lock")).unwrap();
    assert!(lock.contains("name = \"test\"\nyear = 2025\n"), "{lock}");
    assert!(lock.contains(&format!(
        "archive-sha256 = \"{}\"",
        report["sha256"].as_str().unwrap()
    )));
    let archive = d.join("out/retex-test-2025.tar.xz");
    assert!(archive.is_file());

    // Again from the lock, elsewhere: the same archive.
    let mut locked = args.to_vec();
    locked[7] = "out2";
    locked.push("--locked");
    let o = retex(&d, &locked, &[]);
    assert!(o.status.success(), "{}", text(&o));
    let again: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(again["sha256"], report["sha256"]);
    assert_eq!(again["lock"], "the archive matches the lock");
    assert_eq!(
        std::fs::read(&archive).unwrap(),
        std::fs::read(d.join("out2/retex-test-2025.tar.xz")).unwrap()
    );
    // A lock of other exclusions.
    std::fs::write(d.join("test.txt"), "tlpkg demo hyphen-base kpathsea\n").unwrap();
    let o = retex(&d, &locked, &[]);
    assert!(!o.status.success());
    assert!(text(&o).contains("exclusions differ"), "{}", text(&o));

    // The bundle as RETEX_BUNDLE: named by --version, extracted by
    // nothing but a run that uses it.
    let a = archive.to_str().unwrap();
    let o = retex(&d, &["--version"], &[("RETEX_BUNDLE", a)]);
    assert!(
        text(&o).contains("bundle: retex-test-2025 (from RETEX_BUNDLE: "),
        "{}",
        text(&o)
    );
    assert!(!d.join("cache/bundle").exists());
    let o = retex(&d, &["--version"], &[("RETEX_BUNDLE", "none")]);
    assert!(!text(&o).contains("bundle:"), "{}", text(&o));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn bundle_usage_and_errors() {
    let d = std::env::temp_dir().join(format!("retex-bundle-cli-e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let o = retex(&d, &["bundle", "--help"], &[]);
    assert!(o.status.success());
    assert!(text(&o).contains("Usage: retex bundle LIST"));
    std::fs::write(d.join("bad.txt"), "sty x\n").unwrap();
    let o = retex(&d, &["bundle", "bad.txt"], &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("unknown directive `sty`"), "{}", text(&o));
    let o = retex(&d, &["bundle"], &[]);
    assert_eq!(o.status.code(), Some(2));
    std::fs::remove_dir_all(&d).unwrap();
}
