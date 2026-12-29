//! The TeX Live year of a run (`--tl`, `RETEX_TL`, `release-texlive.txt`,
//! the LaTeX kernel's date, the default) and where retex reports it:
//! `--version`, `--verbose`, the log's header, the JSON `finished`
//! record. Each test makes a small TeX tree of its own, found through
//! `TEXMFCNF`, so that the installed TeX Live does not matter.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A TeX tree in a new directory: `texmf.cnf`, and the plain-TeX format
/// `mini.fmt` built with it. `release` is the content of
/// `release-texlive.txt` (none if `None`); `kernel` the date of a
/// `latex.ltx`.
fn tree(name: &str, release: Option<&str>, kernel: Option<&str>) -> PathBuf {
    let d = std::env::temp_dir().join(format!("retex-texlive-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let root = d.join("tl");
    std::fs::create_dir_all(root.join("texmf-dist/web2c")).unwrap();
    std::fs::create_dir_all(d.join("work")).unwrap();
    let r = root.display();
    let sep = if cfg!(windows) { ';' } else { ':' };
    std::fs::write(
        root.join("texmf-dist/web2c/texmf.cnf"),
        format!(
            "TEXMFROOT = {r}\nTEXMFDIST = {r}/texmf-dist\nTEXMF = {r}/texmf-dist\n\
             TEXINPUTS = .{sep}{r}/texmf-dist/tex/{{latex,generic}}//\nTEXFORMATS = .\nTEXMFDBS =\n\
             BSTINPUTS = .{sep}{r}/texmf-dist/bibtex/bst//\nBIBINPUTS = .\n"
        ),
    )
    .unwrap();
    if let Some(text) = release {
        std::fs::write(root.join("release-texlive.txt"), text).unwrap();
    }
    if let Some(date) = kernel {
        let base = root.join("texmf-dist/tex/latex/base");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(
            base.join("latex.ltx"),
            format!("\\edef\\fmtversion\n   {{{date}}}\n"),
        )
        .unwrap();
    }
    std::fs::write(
        d.join("work/mini.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\\dump\n",
    )
    .unwrap();
    std::fs::write(d.join("work/doc.tex"), "Hello.\\end\n").unwrap();
    let out = retex(&d, &["-ini", "-interaction=nonstopmode", "mini.ini"], &[]);
    assert!(d.join("work/mini.fmt").exists(), "{out:?}");
    d
}

fn retex(d: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.args(args)
        .env("TEXMFCNF", d.join("tl/texmf-dist/web2c"))
        .env("RETEX_CACHE", d.join("cache"))
        .env("RETEX_NO_SNAPSHOT", "1")
        .env("RETEX_CONFIG", d.join("retex.toml"))
        .env("RETEX_OFFLINE", "1")
        .env_remove("RETEX_REPOSITORY")
        .env_remove("RETEX_TL")
        .env_remove("TEXINPUTS")
        .current_dir(d.join("work"))
        .stdin(std::process::Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn version(d: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
    let mut a = vec!["--version"];
    a.extend_from_slice(args);
    let out = retex(d, &a, env);
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .nth(1)
        .unwrap_or_default()
        .to_owned()
}

const RELEASE: &str = "TeX Live (https://tug.org/texlive) version 2025\n";

#[test]
fn the_year_and_its_reason_in_version() {
    let d = tree("version", Some(RELEASE), None);
    let root = d.join("tl");
    let r = root.display();
    let file = root.join("release-texlive.txt");
    assert_eq!(
        version(&d, &[], &[]),
        format!("TeX Live 2025: {r} (from {})", file.display())
    );
    assert_eq!(
        version(&d, &["--tl=2025"], &[]),
        format!("TeX Live 2025: {r} (from --tl)")
    );
    assert_eq!(
        version(&d, &[], &[("RETEX_TL", "2025")]),
        format!("TeX Live 2025: {r} (from RETEX_TL)")
    );
    // The option wins over the variable.
    assert_eq!(
        version(&d, &["--tl=2025"], &[("RETEX_TL", "bad")]),
        format!("TeX Live 2025: {r} (from --tl)")
    );
    // The configuration file's texlive.year comes after both.
    let toml = d.join("retex.toml");
    std::fs::write(&toml, "[texlive]\nyear = \"2025\"\n").unwrap();
    assert_eq!(
        version(&d, &[], &[]),
        format!(
            "TeX Live 2025: {r} (from texlive.year in {})",
            toml.display()
        )
    );
    assert_eq!(
        version(&d, &[], &[("RETEX_TL", "2025")]),
        format!("TeX Live 2025: {r} (from RETEX_TL)")
    );
    std::fs::write(&toml, "[texlive]\nyear = \"2026\"\n").unwrap();
    let out = retex(&d, &["-fmt=mini", "doc.tex"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(&format!(
            "TeX Live 2026 (from texlive.year in {})",
            toml.display()
        )),
        "{out:?}"
    );
    // retex config checks the year.
    let out = retex(&d, &["config", "texlive.year", "soon"], &[]);
    assert_eq!(out.status.code(), Some(2));
    let out = retex(&d, &["config", "texlive.year", "2025"], &[]);
    assert!(out.status.success(), "{out:?}");
    assert!(
        std::fs::read_to_string(&toml)
            .unwrap()
            .contains("year = \"2025\"")
    );
    std::fs::remove_file(&toml).unwrap();
    let first = String::from_utf8_lossy(&retex(&d, &["--version"], &[]).stdout)
        .lines()
        .next()
        .unwrap()
        .to_owned();
    assert!(first.contains("(TeX Live 2025; LuaTeX"), "{first}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn another_year_needs_an_own_tree() {
    let d = tree("other", Some(RELEASE), None);
    // Downloads are off in the tests: the own tree of 2026 cannot be made.
    let out = retex(
        &d,
        &["--color=never", "--tl=2026", "-fmt=mini", "doc.tex"],
        &[],
    );
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("error: cannot make retex's own tree of TeX Live 2026 (from --tl)")
            && err.contains("leave out the year to use the installed TeX Live 2025"),
        "{err}"
    );
    // Also in the compatibility mode.
    let out = retex(
        &d,
        &["--compat=lualatex", "-fmt=mini", "doc.tex"],
        &[("RETEX_TL", "2024")],
    );
    assert_eq!(out.status.code(), Some(1));
    let out = retex(&d, &["--tl=next", "-fmt=mini", "doc.tex"], &[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("--tl takes a TeX Live year such as 2026, not \"next\"")
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn verbose_log_and_json_name_the_tex_live() {
    let d = tree("report", Some(RELEASE), None);
    let r = d.join("tl").display().to_string();
    let file = d
        .join("tl")
        .join("release-texlive.txt")
        .display()
        .to_string();
    let line = format!("TeX Live 2025: {r} (from {file})");
    let out = retex(
        &d,
        &["--verbose", "--no-aux-dir", "-fmt=mini", "doc.tex"],
        &[],
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with(&format!("retex: {line}\n")), "{err}");
    let log = std::fs::read_to_string(d.join("work/doc.log")).unwrap();
    // After the banner and the shell escape line, before the command line.
    let lines: Vec<&str> = log.lines().collect();
    let cmd = lines.iter().position(|l| l.starts_with("**")).unwrap();
    assert_eq!(lines[cmd - 1], line, "{log}");
    // Without --verbose, nothing about it on the terminal.
    let out = retex(&d, &["--no-aux-dir", "-fmt=mini", "doc.tex"], &[]);
    assert!(!String::from_utf8_lossy(&out.stderr).contains("TeX Live"));
    let out = retex(
        &d,
        &[
            "--message-format=json",
            "--no-aux-dir",
            "-fmt=mini",
            "doc.tex",
        ],
        &[],
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let finished = stdout.lines().last().unwrap();
    let (json, json_file) = (r.replace('\\', "\\\\"), file.replace('\\', "\\\\"));
    assert!(
        finished.contains(&format!(
            "\"texlive\":{{\"year\":2025,\"tree\":\"{json}\",\"reason\":\"from {json_file}\"}}"
        )),
        "{finished}"
    );
    // The compatibility mode's log stays LuaTeX's.
    let out = retex(&d, &["--compat=lualatex", "-fmt=mini", "doc.tex"], &[]);
    assert!(out.status.success());
    let log = std::fs::read_to_string(d.join("work/doc.log")).unwrap();
    assert!(!log.contains("TeX Live"), "{log}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn unusual_years_are_warned_about_once() {
    // An old TeX Live.
    let d = tree(
        "old",
        Some("TeX Live (https://tug.org/texlive) version 2022\n"),
        None,
    );
    let out = retex(&d, &["--no-aux-dir", "-fmt=mini", "doc.tex"], &[]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.matches("TeX Live 2022").count(), 1, "{err}");
    assert!(err.contains("is older than the TeX Live years retex is tested with"));
    // Nothing with --quiet, for a build and for one that is up to date.
    for _ in 0..2 {
        let out = retex(&d, &["--quiet", "-fmt=mini", "doc.tex"], &[]);
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    }
    // Not in the compatibility mode.
    let out = retex(&d, &["--compat=lualatex", "-fmt=mini", "doc.tex"], &[]);
    assert!(!String::from_utf8_lossy(&out.stderr).contains("older"));
    let _ = std::fs::remove_dir_all(&d);

    // A tree without release-texlive.txt: the year of its LaTeX kernel.
    let d = tree("kernel", None, Some("2025-11-01"));
    let r = d.join("tl").display().to_string();
    assert_eq!(
        version(&d, &[], &[]),
        format!("TeX Live 2025: {r} (from the LaTeX kernel of {r} (no release-texlive.txt))")
    );
    let out = retex(&d, &["--no-aux-dir", "-fmt=mini", "doc.tex"], &[]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains(&format!(
            "{r} has no release-texlive.txt: TeX Live 2025 is assumed from the date of its \
             LaTeX kernel (2025-11-01)"
        )),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn without_tex_live_the_default_year() {
    let d = std::env::temp_dir().join(format!("retex-texlive-{}-none", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("work")).unwrap();
    std::fs::create_dir_all(d.join("tl/texmf-dist/web2c")).unwrap();
    // No texmf.cnf: no TeX Live, retex's own tree.
    let own = d
        .join("cache")
        .join("texlive")
        .join("2026")
        .display()
        .to_string();
    assert_eq!(
        version(&d, &[], &[]),
        format!("TeX Live 2026: {own} (no TeX Live installed: retex's own tree)")
    );
    // A document: one short error, without kpathsea's search path.
    std::fs::write(d.join("work/doc.tex"), "\\documentclass{article}\n").unwrap();
    let out = retex(&d, &["--color=never", "doc.tex"], &[]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.matches("error: no TeX Live found").count(), 1, "{err}");
    assert!(err.contains("install TeX Live"), "{err}");
    // Downloads are off in the tests (RETEX_OFFLINE): no own tree either.
    #[cfg(feature = "download")]
    assert!(
        err.contains("retex cannot make its own TeX Live tree: package downloads are off (from RETEX_OFFLINE)")
            && err.contains("or run again without RETEX_OFFLINE"),
        "{err}"
    );
    assert!(
        !err.contains("kpathsea") && !err.contains("SELFAUTO"),
        "{err}"
    );
    // Also as lualatex.
    let out = retex(&d, &["--compat=lualatex", "doc.tex"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no TeX Live found"));
    let _ = std::fs::remove_dir_all(&d);
}

/// A package database in the form of the network repository's.
const TLPDB: &str = "\
name 00texlive.config
category TLCore
depend release/2025

name collection-pictures
category Collection
depend pgf

name pgf
category Package
revision 79866
runfiles size=2
 RELOC/tex/latex/pgf/frontendlayer/tikz.sty
 RELOC/tex/context/third/pgf/t-tikz.tex
";

fn missing(d: &Path, file: &str) -> String {
    std::fs::write(d.join("work/miss.tex"), format!("\\input {file}\\end\n")).unwrap();
    let out = retex(
        d,
        &["--no-aux-dir", "--color=never", "-fmt=mini", "miss.tex"],
        &[],
    );
    // The messages as one line: they are wrapped to the terminal's width.
    String::from_utf8_lossy(&out.stderr)
        .replace('│', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_missing_file_is_found_in_the_package_database() {
    let d = tree("tlpdb", Some(RELEASE), None);
    // Without a database: tlmgr's search.
    let err = missing(&d, "tikz.sty");
    assert!(
        err.contains("tlmgr search --global --file tikz.sty"),
        "{err}"
    );
    // The repository's database, where retex keeps it.
    let db = d.join("cache/texlive/2025/tlpdb");
    std::fs::create_dir_all(&db).unwrap();
    std::fs::write(db.join("texlive.tlpdb"), TLPDB).unwrap();
    let err = missing(&d, "tikz.sty");
    assert!(
        err.contains("tikz.sty is in the TeX Live package `pgf`"),
        "{err}"
    );
    assert!(!err.contains("tlmgr search"), "{err}");
    // ConTeXt's files are not in LaTeX's search path.
    let err = missing(&d, "t-tikz.tex");
    assert!(
        err.contains("no package of TeX Live 2025 has a file t-tikz.tex"),
        "{err}"
    );
    let err = missing(&d, "nosuch.sty");
    assert!(
        err.contains("no package of TeX Live 2025 has a file nosuch.sty"),
        "{err}"
    );
    // A database of another year is not used.
    std::fs::write(
        db.join("texlive.tlpdb"),
        TLPDB.replace("release/2025", "release/2026"),
    )
    .unwrap();
    let err = missing(&d, "tikz.sty");
    assert!(
        err.contains("tlmgr search --global --file tikz.sty"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_file_missing_from_an_installed_package() {
    let d = tree("installed", Some(RELEASE), None);
    let tlpkg = d.join("tl/tlpkg");
    std::fs::create_dir_all(&tlpkg).unwrap();
    std::fs::write(
        tlpkg.join("texlive.tlpdb"),
        TLPDB.replace("RELOC/", "texmf-dist/"),
    )
    .unwrap();
    let err = missing(&d, "tikz.sty");
    assert!(
        err.contains("belongs to the TeX Live package `pgf`, which")
            && err.contains("tlmgr install --reinstall pgf"),
        "{err}"
    );
    // Not in the installed packages: the database cannot tell.
    let err = missing(&d, "nosuch.sty");
    assert!(
        err.contains("tlmgr search --global --file nosuch.sty"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The test repository of retex-texlive (`testdata/make-repo.sh`): TeX
/// Live 2025's layout with the packages `demo` (`demo.sty`, `demo.cfg`),
/// `demo-bib` (the BibTeX style `demobib.bst`) and `broken` (whose
/// checksum does not match), signed with a test key.
fn online(d: &Path) -> Vec<(&'static str, String)> {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../retex-texlive/testdata");
    vec![
        ("RETEX_OFFLINE", "0".to_owned()),
        ("RETEX_REPOSITORY", data.join("repo").display().to_string()),
        (
            "RETEX_TEXLIVE_KEYRING",
            data.join("test-key.gpg").display().to_string(),
        ),
        ("RETEX_CONFIG", d.join("retex.toml").display().to_string()),
    ]
}

fn env_refs<'a>(v: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    v.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

fn build(d: &Path, file: &str, extra: &[&str], env: &[(&str, &str)]) -> (bool, String) {
    std::fs::write(
        d.join("work/use.tex"),
        format!("\\def\\ProvidesPackage#1[#2]{{}}\\input {file}\\message{{[ok]}}\\end\n"),
    )
    .unwrap();
    let mut args = vec!["--no-aux-dir", "--color=never", "-fmt=mini"];
    args.extend_from_slice(extra);
    args.push("use.tex");
    let out = retex(d, &args, env);
    let err = String::from_utf8_lossy(&out.stderr)
        .replace('│', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (out.status.success(), err)
}

#[cfg(feature = "download")]
#[test]
fn a_missing_package_is_downloaded() {
    let d = tree("download", Some(RELEASE), None);
    let env = online(&d);
    let env = env_refs(&env);
    let (ok, err) = build(&d, "demo.sty", &[], &env);
    assert!(ok, "{err}");
    assert!(
        err.contains("retex: downloading the package database of TeX Live 2025 from"),
        "{err}"
    );
    assert!(
        err.contains("retex: downloading TeX Live package `demo` (1 KB) for demo.sty")
            && err.matches("--offline never downloads packages").count() == 1,
        "{err}"
    );
    assert!(err.contains("--offline never downloads packages"), "{err}");
    let sty = d.join("cache/texlive/2025/texmf-dist/tex/latex/demo/demo.sty");
    assert!(sty.is_file());
    // Beside the installed TeX Live, whose pdftex.map does not list the
    // package's map file, the download tree has a font map of its own
    // with the package's map lines (`execute addMap demo.map`).
    let map = std::fs::read_to_string(
        d.join("cache/texlive/2025/texmf-var/fonts/map/pdftex/updmap/pdftex.map"),
    )
    .unwrap_or_default();
    assert!(
        map.contains("% demo.map (from demo)\ndemo10 Demo-Regular <demo10.pfb\n"),
        "{map}"
    );
    // Found without a download now, also offline, and another file of the
    // package without another download.
    let (ok, err) = build(&d, "demo.cfg", &[], &env);
    assert!(ok && !err.contains("downloading"), "{err}");
    let (ok, err) = build(&d, "demo.sty", &["--offline"], &env);
    assert!(ok && !err.contains("downloading"), "{err}");
    // The compatibility mode uses the downloaded packages too.
    let (ok, err) = build(&d, "demo.sty", &["--compat=lualatex"], &env);
    assert!(ok, "{err}");

    let out = retex(&d, &["--version"], &env);
    let version = String::from_utf8_lossy(&out.stdout);
    assert!(
        version.contains("\npackage downloads: ask (default)\n"),
        "{version}"
    );
    assert!(
        version.contains("packages downloaded for TeX Live 2025: ")
            && version.contains("(1 package, 1 KB)"),
        "{version}"
    );

    // A package whose archive does not match the database.
    std::fs::write(d.join("work/broken.tex"), "\\input broken.sty \\end\n").unwrap();
    let (ok, err) = build(&d, "broken.sty", &[], &env);
    assert!(!ok);
    assert!(
        err.contains("cannot install TeX Live package `broken`")
            && err.contains("not the archive the package database describes"),
        "{err}"
    );
    // The closing summary gives the reason, and how to try again.
    assert!(
        err.contains("the TeX Live package `broken` (for broken.sty), which is not installed")
            && err.contains("not downloaded: ")
            && err.contains("`retex packages install broken` tries again"),
        "{err}"
    );

    // Downloads paused after a network that did not answer.
    let (ok, err) = build(&d, "demo.sty", &["--offline"], &env);
    assert!(ok, "{err}");
    let out = retex(&d, &["packages", "prune", "--all"], &env);
    assert!(out.status.success(), "{out:?}");
    std::fs::write(d.join("cache/texlive/network-down"), "").unwrap();
    let (ok, err) = build(&d, "demo.sty", &[], &env);
    assert!(!ok);
    assert!(
        err.contains("not downloaded: package downloads are paused: the network did not answer")
            && err.contains("`retex packages install demo` tries again"),
        "{err}"
    );
    std::fs::remove_file(d.join("cache/texlive/network-down")).unwrap();
    let _ = std::fs::remove_dir_all(&d);
}

/// BibTeX's style is downloaded as the files TeX opens are (issue #73):
/// BibTeX's lookups go through the same hook.
#[cfg(feature = "download")]
#[test]
fn a_missing_bibtex_style_is_downloaded() {
    let d = tree("bst", Some(RELEASE), None);
    let env = online(&d);
    let env = env_refs(&env);
    std::fs::write(
        d.join("work/refs.bib"),
        "@book{knuth, title = {The TeXbook}}\n",
    )
    .unwrap();
    std::fs::write(
        d.join("work/bib.tex"),
        "\\immediate\\openout2=bib.aux\n\
         \\immediate\\write2{\\string\\citation{knuth}}\n\
         \\immediate\\write2{\\string\\bibstyle{demobib}}\n\
         \\immediate\\write2{\\string\\bibdata{refs}}\n\
         \\immediate\\closeout2\n\\end\n",
    )
    .unwrap();
    let out = retex(
        &d,
        &["--no-aux-dir", "--color=never", "-fmt=mini", "bib.tex"],
        &env,
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("downloading TeX Live package `demo-bib`")
            && !err.contains("demobib.bst` not found"),
        "{err}"
    );
    assert!(
        d.join("cache/texlive/2025/texmf-dist/bibtex/bst/demo-bib/demobib.bst")
            .is_file()
    );
    let bbl = std::fs::read_to_string(d.join("work/bib.bbl")).unwrap_or_default();
    assert!(bbl.contains("\\bibitem{knuth} The TeXbook"), "{bbl}\n{err}");
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(feature = "download")]
#[test]
fn downloads_turned_off() {
    let d = tree("offline", Some(RELEASE), None);
    let env = online(&d);
    let env = env_refs(&env);
    let (ok, err) = build(&d, "demo.sty", &["--offline"], &env);
    assert!(!ok && !err.contains("downloading"), "{err}");
    // The package database is there (from an earlier run): the summary
    // at the end names the package, why it was not downloaded and how
    // to get it.
    let (ok, _) = build(&d, "nosuch.sty", &[], &env);
    assert!(!ok);
    let (_, err) = build(&d, "demo.sty", &["--offline"], &env);
    assert_eq!(err.matches("not downloaded:").count(), 1, "{err}");
    assert!(
        err.contains(
            "retex: the document needs the TeX Live package `demo` (for demo.sty), which is not \
             installed"
        ) && err.contains("not downloaded: package downloads are off (from --offline)")
            && err.contains("help: run again without --offline"),
        "{err}"
    );
    let (_, err) = build(&d, "nosuch.sty", &["--offline"], &env);
    assert!(
        err.contains("nosuch.sty is in no package of TeX Live 2025: check its name"),
        "{err}"
    );
    assert!(!err.contains("not downloaded"), "{err}");
    // A file of the document's own (a name with a directory, an image) is
    // not looked up in TeX Live: the error says where retex looked, and
    // the summary does not list it.
    for (file, looked) in [
        (
            "chapters/nosuch.tex",
            "retex looked for chapters/nosuch.tex next to the document",
        ),
        (
            "robot.pdf",
            "retex looked for robot.pdf next to the document",
        ),
    ] {
        let (ok, err) = build(&d, file, &["--offline"], &env);
        assert!(!ok);
        assert!(err.contains(looked), "{err}");
        assert!(!err.contains("no package of TeX Live"), "{err}");
        assert!(!err.contains("in no package"), "{err}");
    }
    // As a JSON record.
    build(&d, "demo.sty", &["--offline"], &env);
    let out = retex(
        &d,
        &[
            "--offline",
            "--message-format=json",
            "--no-aux-dir",
            "-fmt=mini",
            "use.tex",
        ],
        &env,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let record = stdout
        .lines()
        .find(|l| l.contains("\"missing-packages\""))
        .unwrap_or_default();
    assert!(
        record.contains("\"packages\":[{\"name\":\"demo\"")
            && record.contains("\"files\":[\"demo.sty\"]")
            && record.contains("\"reason\":\"package downloads are off (from --offline)\""),
        "{stdout}"
    );
    // RETEX_OFFLINE.
    let mut off = env.clone();
    off[0] = ("RETEX_OFFLINE", "1");
    let (ok, err) = build(&d, "demo.sty", &[], &off);
    assert!(!ok && !err.contains("downloading"), "{err}");
    assert!(err.contains("run again without RETEX_OFFLINE"), "{err}");
    // The configuration file.
    std::fs::write(d.join("retex.toml"), "[packages]\ndownload = \"never\"\n").unwrap();
    let (ok, err) = build(&d, "demo.sty", &[], &env);
    assert!(!ok && !err.contains("downloading"), "{err}");
    assert!(
        err.contains("allow downloads: `retex config packages.download ask`"),
        "{err}"
    );
    let out = retex(&d, &["--version"], &env);
    let version = String::from_utf8_lossy(&out.stdout);
    let file = d.join("retex.toml").display().to_string();
    assert!(
        version.contains(&format!("package downloads: off (from {file})")),
        "{version}"
    );
    // --offline wins over the file.
    let out = retex(
        &d,
        &["--verbose", "--offline", "-fmt=mini", "use.tex"],
        &env,
    );
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("retex: package downloads: off (from --offline)")
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(feature = "download")]
#[test]
fn the_packages_command() {
    let d = tree("packages", Some(RELEASE), None);
    let env = online(&d);
    let env = env_refs(&env);
    let run = |args: &[&str]| {
        let mut a = vec!["packages"];
        a.extend_from_slice(args);
        let out = retex(&d, &a, &env);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let (_, out) = run(&["list"]);
    assert!(
        out.starts_with("no packages downloaded for TeX Live 2025"),
        "{out}"
    );
    let (code, out) = run(&["which", "demo.sty", "nosuch.sty"]);
    assert_eq!(code, Some(1));
    assert!(
        out.contains("demo.sty: TeX Live package demo (collection-latexextra), not installed"),
        "{out}"
    );
    assert!(
        out.contains("nosuch.sty: in no package of TeX Live 2025"),
        "{out}"
    );
    let (code, out) = run(&["install", "demo.cfg"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(out, "demo: installed (1 KB)\n");
    let (_, out) = run(&["install", "demo"]);
    assert_eq!(out, "demo: installed already\n");
    let (_, out) = run(&["list"]);
    assert!(out.starts_with("demo "), "{out}");
    let (_, out) = run(&["which", "demo.sty"]);
    assert!(out.contains(", downloaded: "), "{out}");
    // Not in the system's TeX Live: kept, unless --all.
    let (_, out) = run(&["prune"]);
    assert_eq!(out, "");
    let (_, out) = run(&["prune", "--all"]);
    assert_eq!(out, "demo: removed\n");
    assert!(
        !d.join("cache/texlive/2025/texmf-dist/tex/latex/demo/demo.sty")
            .exists()
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A directory without a TeX Live (`TEXMFCNF` names an empty directory),
/// with `mini.ini` and `doc.tex` in `work`.
#[cfg(feature = "download")]
fn no_tree(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("retex-texlive-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("work")).unwrap();
    std::fs::create_dir_all(d.join("tl/texmf-dist/web2c")).unwrap();
    std::fs::write(
        d.join("work/mini.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\\dump\n",
    )
    .unwrap();
    d
}

#[cfg(feature = "download")]
#[test]
fn without_tex_live_an_own_tree() {
    let d = no_tree("own");
    let mut env = online(&d);
    // The test repository is TeX Live 2025's.
    env.push(("RETEX_TL", "2025".to_owned()));
    let env = env_refs(&env);
    let own = d.join("cache").join("texlive").join("2025");
    assert_eq!(
        version(&d, &[], &env),
        format!(
            "TeX Live 2025: {} (from RETEX_TL: retex's own tree)",
            own.display()
        )
    );
    // Offline, it cannot be made.
    let out = retex(&d, &["--offline", "-ini", "mini.ini"], &env);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("package downloads are off (from --offline)") && !own.exists(),
        "{err}"
    );
    // The first run makes it: the package database, texmf.cnf and the
    // generated files.
    let out = retex(&d, &["-ini", "-interaction=nonstopmode", "mini.ini"], &env);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains(&format!(
            "retex: TeX Live 2025 from RETEX_TL: making retex's own TeX Live 2025 in {}",
            own.display()
        )) && err.contains("downloading TeX Live package `kpathsea`"),
        "{err}"
    );
    assert!(d.join("work/mini.fmt").is_file(), "{out:?}");
    assert!(own.join("texmf-dist/web2c/texmf.cnf").is_file());
    assert!(
        own.join("texmf-var/tex/generic/config/language.dat.lua")
            .is_file()
    );
    // Files come from it, downloaded as needed, and found offline once
    // there.
    let (ok, err) = build(&d, "demo.sty", &[], &env);
    assert!(ok, "{err}");
    assert!(
        err.contains("downloading TeX Live package `demo`") && !err.contains("making"),
        "{err}"
    );
    assert!(own.join("texmf-dist/tex/latex/demo/demo.sty").is_file());
    let (ok, err) = build(&d, "demo.cfg", &["--offline"], &env);
    assert!(ok && !err.contains("downloading"), "{err}");
    // Generated files are found through the tree's texmf.cnf and ls-R.
    let (ok, err) = build(&d, "language.dat", &["--offline"], &env);
    assert!(ok, "{err}");
    let out = retex(&d, &["packages", "which", "demo.sty"], &env);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains(", downloaded: "), "{text}");
    // Nothing shadows the packages of an own tree.
    let out = retex(&d, &["packages", "prune"], &env);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    let _ = std::fs::remove_dir_all(&d);

    // Another year than the installed TeX Live's: retex's own tree, and
    // a warning that the installed one is not used.
    let d = tree(
        "own-other",
        Some("TeX Live (https://tug.org/texlive) version 2024\n"),
        None,
    );
    let mut env = online(&d);
    env.push(("RETEX_TL", "2025".to_owned()));
    let env = env_refs(&env);
    assert!(version(&d, &[], &env).ends_with("(from RETEX_TL: retex's own tree)"));
    let (ok, err) = build(&d, "demo.sty", &[], &env);
    assert!(ok, "{err}");
    assert!(
        err.contains(&format!(
            "the installed TeX Live 2024 ({}) is not used: TeX Live 2025 (from RETEX_TL) \
             comes from retex's own tree",
            d.join("tl").display()
        )),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_config_command() {
    let d = std::env::temp_dir().join(format!("retex-texlive-{}-config", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let file = d.join("sub/retex.toml");
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .arg("config")
            .args(args)
            .env("RETEX_CONFIG", &file)
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    assert_eq!(run(&["--global", "packages.download"]).0, Some(1));
    assert_eq!(run(&["--global", "packages.download", "never"]).0, Some(0));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[packages]\ndownload = \"never\"\n"
    );
    assert_eq!(run(&["packages.download"]).1, "never\n");
    assert_eq!(run(&["--list"]).1, "packages.download = never\n");
    let (code, _, err) = run(&["packages.download", "sometimes"]);
    assert_eq!(code, Some(2));
    assert!(
        err.contains("packages.download takes ask, always or never"),
        "{err}"
    );
    let (code, _, err) = run(&["no.such", "x"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("unknown setting no.such"), "{err}");
    assert_eq!(run(&["--unset", "packages.download"]).0, Some(0));
    assert_eq!(run(&["--list"]).1, "");
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(not(feature = "download"))]
#[test]
fn without_the_download_feature() {
    let d = tree("nodownload", Some(RELEASE), None);
    let env = online(&d);
    let env = env_refs(&env);
    let (ok, err) = build(&d, "demo.sty", &[], &env);
    assert!(!ok && !err.contains("downloading"), "{err}");
    let out = retex(&d, &["--version"], &env);
    assert!(String::from_utf8_lossy(&out.stdout).contains("package downloads: not compiled in"));
    // Without a TeX Live, no own tree.
    let out = retex(&d, &["doc.tex"], &[("TEXMFCNF", "/nonexistent")]);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(
            "retex cannot make its own TeX Live tree: this retex is built without package \
             downloads"
        ),
        "{out:?}"
    );
    let out = retex(&d, &["packages", "install", "demo"], &env);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not compiled into this retex"));
    let _ = std::fs::remove_dir_all(&d);
}
