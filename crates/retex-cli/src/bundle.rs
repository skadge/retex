//! `retex bundle LIST`: makes a bundle of TeX Live packages, the archive
//! `retex-NAME-YEAR.tar.xz` that retex reads as a TeX Live tree when no
//! TeX Live is installed (`docs/design/bundles.md`, section 6).
//!
//! The packages are those of the list's `tlpkg` and `dir` lines and
//! those holding the files its documents read, typeset by this retex
//! with `-recorder` and with every file found by its kpathsea recorded
//! (`RETEX_RECORD_FILES`), which adds what Lua finds. With `--locked`,
//! the packages and revisions are the lock's, and the archive must have
//! the lock's checksums.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use retex_texlive::bundle::list::{self, List};
use retex_texlive::bundle::lock::Lock;
use retex_texlive::bundle::make::{self, Fetcher, Source};
use retex_texlive::repo::Repository;

const USAGE: &str = "\
Usage: retex bundle LIST [options]
Makes retex-NAME-YEAR.tar.xz, the TeX Live packages that LIST names and
that its documents read, with their licences, and the lock LIST.lock.
Options:
  --year YEAR             the TeX Live year (default: the lock's, else the
                          installed TeX Live's with --from installed, else
                          the latest)
  --from REPOSITORY       the repository (a URL or directory with tlnet's
                          layout; default: the year's tlnet or tlnet-final)
  --from installed        the package database and files of the installed
                          TeX Live (a TUG installation of the same year)
  --containers DIR        keep fetched containers in DIR and take them from it
  --lock FILE             the lock (default: LIST with the extension .lock)
  --locked                the lock's packages and revisions; fails unless
                          the archive has the lock's checksums
  --out DIR               where the archive goes (default: .)
  --name NAME             the bundle's name (default: LIST's file name)
  --licences DIR          the generic licence texts (default: licenses/
                          beside LIST)
  --sizes                 also compress each package alone, for the report
  --message-format=json   the report as one JSON object
";

#[derive(Default)]
struct Options {
    list: Option<PathBuf>,
    year: Option<u16>,
    from: Option<String>,
    containers: Option<PathBuf>,
    lock: Option<PathBuf>,
    locked: bool,
    out: Option<PathBuf>,
    name: Option<String>,
    licences: Option<PathBuf>,
    sizes: bool,
    json: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (key, inline) = match a.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k, Some(v.to_owned())),
            _ => (a.as_str(), None),
        };
        let mut value = |what: &str| {
            inline
                .clone()
                .or_else(|| it.next().cloned())
                .ok_or_else(|| format!("{what} takes a value"))
        };
        match key {
            "--year" => {
                o.year = Some(retex_texlive::year::parse_year(&value(key)?).map_err(|v| {
                    format!(
                        "--year takes a TeX Live year such as {}, not {v:?}",
                        retex_texlive::DEFAULT_YEAR
                    )
                })?);
            }
            "--from" => o.from = Some(value(key)?),
            "--containers" => o.containers = Some(value(key)?.into()),
            "--lock" => o.lock = Some(value(key)?.into()),
            "--locked" => o.locked = true,
            "--out" => o.out = Some(value(key)?.into()),
            "--name" => o.name = Some(value(key)?),
            "--licences" | "--licenses" => o.licences = Some(value(key)?.into()),
            "--sizes" => o.sizes = true,
            "--message-format" => match value(key)?.as_str() {
                "json" => o.json = true,
                "human" => o.json = false,
                v => return Err(format!("--message-format takes json or human, not {v}")),
            },
            k if k.starts_with('-') => return Err(format!("unknown option {k}")),
            _ if o.list.is_none() => o.list = Some(a.into()),
            _ => return Err(format!("one list only, not also {a}")),
        }
    }
    Ok(o)
}

/// Runs `retex bundle ARGS`.
pub fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let o = match parse(args) {
        Ok(o) if o.list.is_some() => o,
        Ok(_) => {
            eprint!("retex bundle: no list\n{USAGE}");
            return ExitCode::from(2);
        }
        Err(e) => {
            eprint!("retex bundle: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match bundle(&o) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("retex bundle: {e}");
            ExitCode::from(1)
        }
    }
}

/// Says what is being done, unless the report is JSON.
fn say(o: &Options, text: &str) {
    if !o.json {
        eprintln!("retex bundle: {text}");
    }
}

fn bundle(o: &Options) -> Result<(), String> {
    let started = std::time::Instant::now();
    let list_path = o.list.clone().unwrap_or_default();
    let list = list::read(&list_path)?;
    for line in &list.ignored {
        say(
            o,
            &format!("{line}: used by the browser's tree only; ignored"),
        );
    }
    let list_dir = list_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let name = o.name.clone().unwrap_or_else(|| {
        list_path
            .file_stem()
            .map_or_else(|| "bundle".to_owned(), |s| s.to_string_lossy().into_owned())
    });
    let lock_path = o
        .lock
        .clone()
        .unwrap_or_else(|| list_path.with_extension("lock"));
    let locked = if o.locked {
        let text = std::fs::read_to_string(&lock_path)
            .map_err(|e| format!("{}: {e}", lock_path.display()))?;
        Some(Lock::parse(&text).map_err(|e| format!("{}: {e}", lock_path.display()))?)
    } else {
        None
    };
    if let Some(l) = &locked {
        if l.name != name {
            return Err(format!(
                "{}: the lock of `{}`, not `{name}`",
                lock_path.display(),
                l.name
            ));
        }
        if l.exclude != list.exclude {
            return Err(format!(
                "{}: the lock's exclusions differ from the list's; make the lock again \
                 (retex bundle without --locked)",
                lock_path.display()
            ));
        }
    }
    let out = o.out.clone().unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let out = std::fs::canonicalize(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let work = out.join(format!(".retex-bundle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let result = bundle_in(
        o,
        &list,
        &list_dir,
        &name,
        &lock_path,
        locked.as_ref(),
        &out,
        &work,
    );
    let _ = std::fs::remove_dir_all(&work);
    if result.is_ok() {
        say(
            o,
            &format!("done in {:.1} s", started.elapsed().as_secs_f64()),
        );
    }
    result
}

/// The package database of `year` from `repository` (or the year's
/// repositories), signature checked, kept in `work`.
fn fetch_tlpdb(
    year: u16,
    repository: Option<&str>,
    work: &Path,
) -> Result<(String, String), String> {
    let repos = Repository::for_year(year, retex_texlive::DEFAULT_YEAR, repository);
    let keys = match std::env::var_os("RETEX_TEXLIVE_KEYRING") {
        Some(p) => std::fs::read(&p)
            .map(|b| retex_texlive::openpgp::parse_keyring(&b))
            .unwrap_or_default(),
        None => retex_texlive::openpgp::texlive_keys(),
    };
    let tree = retex_texlive::Tree::at(&work.join("tlpdb"), year);
    tree.fetch_tlpdb(&repos, &keys).map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(tree.tlpdb())
        .map_err(|e| format!("{}: {e}", tree.tlpdb().display()))?;
    Ok((text, tree.repository().unwrap_or_default()))
}

#[allow(clippy::too_many_arguments)]
fn bundle_in(
    o: &Options,
    list: &List,
    list_dir: &Path,
    name: &str,
    lock_path: &Path,
    locked: Option<&Lock>,
    out: &Path,
    work: &Path,
) -> Result<(), String> {
    let installed = o.from.as_deref() == Some("installed");
    let installed_root = if installed {
        let i = crate::texlive::kpathsea()
            .and_then(|mut k| retex_texlive::year::installed(&mut k))
            .ok_or("--from installed: no installed TeX Live found")?;
        Some(i)
    } else {
        None
    };
    let year = o
        .year
        .or(locked.map(|l| l.year))
        .or(installed_root.as_ref().map(|i| i.year))
        .unwrap_or(retex_texlive::DEFAULT_YEAR);
    // The database the packages come from, and the repository's.
    let repository = o.from.as_deref().filter(|_| !installed);
    say(
        o,
        &format!("fetching the package database of TeX Live {year}"),
    );
    let (repo_text, repo_url) = fetch_tlpdb(year, repository, work)?;
    let (tlpdb, tlpdb_url, source) = match &installed_root {
        Some(i) => {
            let db = i.root.join("tlpkg/texlive.tlpdb");
            let text = std::fs::read_to_string(&db).map_err(|_| {
                format!(
                    "--from installed: {} has no package database (tlpkg/texlive.tlpdb): \
                     the packages and revisions of a bundle come from one, which a \
                     distribution's TeX Live does not have",
                    i.root.display()
                )
            })?;
            if i.year != year {
                return Err(format!(
                    "--from installed: the installed TeX Live is of {}, not {year}",
                    i.year
                ));
            }
            (
                text,
                db.display().to_string(),
                Source::Installed(i.root.clone()),
            )
        }
        None => (repo_text.clone(), repo_url.clone(), Source::Repository),
    };
    let packages: BTreeSet<String> = match locked {
        Some(l) => l.packages.iter().map(|p| p.name.clone()).collect(),
        None => {
            let entries = retex_texlive::bundle::entry::parse(&tlpdb);
            select(o, list, list_dir, &entries, work)?
        }
    };
    say(
        o,
        &format!("{} packages of TeX Live {year}", packages.len()),
    );
    let fetcher = Fetcher {
        repository: Repository::new(&repo_url),
        containers: o.containers.clone(),
    };
    let licences = o
        .licences
        .clone()
        .unwrap_or_else(|| list_dir.join("licenses"));
    let report = make::make(&make::Input {
        name,
        year,
        tlpdb: &tlpdb,
        tlpdb_url: &tlpdb_url,
        repository_tlpdb: installed.then_some(repo_text.as_str()),
        packages: &packages,
        exclude: &list.exclude,
        licences: &licences,
        source,
        fetcher: &fetcher,
        out,
        locked,
        sizes: o.sizes,
    })?;
    for w in &report.warnings {
        say(o, &format!("warning: {w}"));
    }
    let lock_note;
    match locked {
        Some(l) => {
            if report.lock.tar_sha256 != l.tar_sha256 {
                return Err(format!(
                    "the archive's contents differ from the lock's (tar SHA-256 {}, the lock \
                     has {}): {} is left for comparison",
                    report.lock.tar_sha256,
                    l.tar_sha256,
                    report.archive.display()
                ));
            }
            if report.lock.archive_sha256 != l.archive_sha256 {
                lock_note = format!(
                    "the contents are the lock's, but the compressed archive differs (SHA-256 \
                     {}, the lock has {}): another xz encoder",
                    report.lock.archive_sha256, l.archive_sha256
                );
                say(o, &format!("warning: {lock_note}"));
            } else {
                lock_note = "the archive matches the lock".to_owned();
            }
        }
        None => {
            std::fs::write(lock_path, report.lock.to_text())
                .map_err(|e| format!("{}: {e}", lock_path.display()))?;
            lock_note = format!("lock written: {}", lock_path.display());
        }
    }
    print_report(o, &report, &lock_note);
    Ok(())
}

/// The packages of the list: its `tlpkg` names, the packages with files
/// under its `dir` paths, and those holding the files its documents
/// read.
fn select(
    o: &Options,
    list: &List,
    list_dir: &Path,
    entries: &BTreeMap<String, retex_texlive::bundle::entry::Entry>,
    work: &Path,
) -> Result<BTreeSet<String>, String> {
    let mut packages = BTreeSet::new();
    for p in &list.tlpkgs {
        if !entries.contains_key(p) {
            return Err(format!("no TeX Live package `{p}` (a tlpkg line)"));
        }
        packages.insert(p.clone());
    }
    let mut owner: BTreeMap<&str, &str> = BTreeMap::new();
    // The packages with a file of that name in that area of the tree, for
    // the files recorded in a tree of another state of the year (a file
    // that moved to another package or directory: `nameref.sty` left
    // `hyperref` for a package of its own during TeX Live 2026).
    let mut by_name: BTreeMap<(String, String), BTreeSet<&str>> = BTreeMap::new();
    for (n, e) in entries {
        // Architecture-specific packages (`kpathsea.x86_64-linux`) hold
        // binaries.
        if n.contains('.') || n.starts_with("00") {
            continue;
        }
        for f in &e.runfiles {
            owner.entry(f.as_str()).or_insert(n.as_str());
            by_name
                .entry(area_and_name(f))
                .or_default()
                .insert(n.as_str());
        }
    }
    for d in &list.dirs {
        let prefix = format!("texmf-dist/{d}/");
        let before = packages.len();
        for (f, p) in &owner {
            if f.starts_with(&prefix) {
                packages.insert((*p).to_owned());
            }
        }
        if packages.len() == before && !owner.keys().any(|f| f.starts_with(&prefix)) {
            say(o, &format!("warning: no package has files under {d}/"));
        }
    }
    // The documents.
    let mut docs = Vec::new();
    for pattern in &list.docs {
        docs.extend(list::expand(pattern)?);
    }
    let generated = work.join("generated");
    for (names, class) in [(&list.classes, true), (&list.packages, false)] {
        for n in names {
            let dir = generated.join(format!("{}-{n}", if class { "class" } else { "package" }));
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let doc = dir.join("doc.tex");
            std::fs::write(&doc, list::test_document(n, class)).map_err(|e| e.to_string())?;
            docs.push(doc);
        }
    }
    // retex's cache for the runs: kept between runs of `retex bundle`
    // (the font names of a whole TeX Live take minutes to index), but
    // without the format, which the first document builds again so that
    // its files are recorded.
    let cache = work.parent().unwrap_or(work).join(".retex-bundle-cache");
    if let Ok(rd) = std::fs::read_dir(&cache) {
        for e in rd.filter_map(Result::ok) {
            if e.file_name().to_string_lossy().contains(".fmt") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let exe = std::env::current_exe().map_err(|e| format!("this program's path: {e}"))?;
    let mut unowned = BTreeSet::new();
    let total = docs.len();
    for (n, doc) in docs.iter().enumerate() {
        say(
            o,
            &format!(
                "typesetting {} ({}/{total})",
                doc.strip_prefix(list_dir).unwrap_or(doc).display(),
                n + 1
            ),
        );
        let files = record(&exe, doc, &work.join(format!("doc-{n}")), &cache)?;
        for f in files {
            let Some(rel) = tree_path(&f) else {
                continue;
            };
            match owner.get(rel.as_str()) {
                Some(p) => {
                    packages.insert((*p).to_owned());
                }
                None => match by_name.get(&area_and_name(&rel)) {
                    Some(set) if set.len() == 1 => {
                        let p = set.iter().next().copied().unwrap_or_default();
                        if packages.insert(p.to_owned()) {
                            say(o, &format!("note: {rel} is in `{p}` at another path"));
                        }
                    }
                    _ => {
                        unowned.insert(rel);
                    }
                },
            }
        }
    }
    for f in &unowned {
        // The generated files and file databases are in no package.
        if !(f.ends_with("/ls-R") || f.contains("texmf-var/") || f.ends_with(".fmt")) {
            say(o, &format!("note: {f} is in no package"));
        }
    }
    Ok(packages)
}

/// The area of a run-time file (`tex/latex`, `fonts/tfm`) and its name.
fn area_and_name(path: &str) -> (String, String) {
    let rel = path.strip_prefix("texmf-dist/").unwrap_or(path);
    let mut parts = rel.split('/');
    let area = format!(
        "{}/{}",
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default()
    );
    let name = rel.rsplit('/').next().unwrap_or(rel).to_owned();
    (area, name)
}

/// The path of a file of a TeX tree as the package database lists it:
/// `texmf-dist/...` (Debian's `/usr/share/texmf/...` taken as such).
fn tree_path(path: &Path) -> Option<String> {
    let s = path.to_string_lossy().replace('\\', "/");
    if let Some(i) = s.rfind("/texmf-dist/") {
        return Some(s[i + 1..].to_owned());
    }
    if let Some(i) = s.rfind("/texmf-var/") {
        return Some(s[i + 1..].to_owned());
    }
    s.strip_prefix("/usr/share/texmf/")
        .map(|r| format!("texmf-dist/{r}"))
}

/// The files that `doc` reads, typeset by `exe` in a copy of its
/// directory in `dir`, with `cache` as retex's cache (so that the
/// format's files are recorded in the first document's run).
fn record(exe: &Path, doc: &Path, dir: &Path, cache: &Path) -> Result<Vec<PathBuf>, String> {
    copy_dir(doc.parent().unwrap_or(Path::new(".")), dir)?;
    let file = doc.file_name().ok_or("a document without a name")?;
    let job = doc
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let recorded = dir.join(".retex-recorded");
    let status = std::process::Command::new(exe)
        .args(["-recorder", "-interaction=nonstopmode"])
        .arg(file)
        .current_dir(dir)
        .env("RETEX_RECORD_FILES", &recorded)
        .env("RETEX_CACHE", cache)
        .env("RETEX_NO_SNAPSHOT", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("cannot run {}: {e}", exe.display()))?;
    if !status.success() {
        eprintln!("retex bundle: warning: {} has errors", doc.display());
    }
    let mut out: Vec<PathBuf> = std::fs::read_to_string(&recorded)
        .unwrap_or_default()
        .lines()
        .map(PathBuf::from)
        .collect();
    // The -recorder file is with the job's other auxiliary files
    // (`.retex/JOB-HASH/` in the default output mode).
    let fls = find_file(dir, &format!("{job}.fls"))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    out.extend(
        fls.lines()
            .filter_map(|l| l.strip_prefix("INPUT "))
            .map(PathBuf::from),
    );
    out.retain(|p| p.is_absolute() && !p.starts_with(dir) && !p.starts_with(cache));
    out.sort();
    out.dedup();
    Ok(out)
}

/// The first file named `name` under `dir`.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.filter_map(Result::ok) {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if e.file_name() == name {
            return Some(p);
        }
    }
    None
}

/// Copies the files and directories in `src` (not hidden ones, not
/// links) to `dst`.
fn copy_dir(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    for e in std::fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let ty = e.file_type().map_err(|e| e.to_string())?;
        let to = dst.join(e.file_name());
        if ty.is_dir() {
            copy_dir(&e.path(), &to)?;
        } else if ty.is_file() {
            std::fs::copy(e.path(), &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
    }
    Ok(())
}

fn print_report(o: &Options, r: &make::Report, lock_note: &str) {
    if o.json {
        let packages: Vec<serde_json::Value> = r
            .packages
            .iter()
            .map(|p| {
                serde_json::json!({
                    "name": p.name, "revision": p.revision, "files": p.files,
                    "bytes": p.bytes, "excluded": p.excluded, "xz_bytes": p.xz_bytes,
                    "licence": p.licence, "licence_files": p.licence_files,
                })
            })
            .collect();
        let v = serde_json::json!({
            "type": "bundle",
            "archive": r.archive.display().to_string(),
            "name": r.lock.name, "year": r.lock.year,
            "sha256": r.lock.archive_sha256, "tar_sha256": r.lock.tar_sha256,
            "bytes": r.lock.archive_bytes, "tar_bytes": r.tar_bytes, "files": r.files,
            "packages": packages, "warnings": r.warnings, "lock": lock_note,
        });
        println!("{v}");
        return;
    }
    let width = r.packages.iter().map(|p| p.name.len()).max().unwrap_or(7);
    println!(
        "{:width$}  {:>8}  {:>5}  {:>10}  {:>9}  licence",
        "package", "revision", "files", "bytes", "xz alone"
    );
    for p in &r.packages {
        println!(
            "{:width$}  {:>8}  {:>5}  {:>10}  {:>9}  {}",
            p.name,
            p.revision,
            p.files,
            p.bytes,
            if o.sizes {
                p.xz_bytes.to_string()
            } else {
                "-".to_owned()
            },
            if p.licence.is_empty() {
                "(none given)".to_owned()
            } else {
                p.licence.join(" ")
            }
        );
    }
    println!(
        "{}: {} packages, {} files, {} bytes uncompressed, {} bytes\nSHA-256 {}\n{lock_note}",
        r.archive.display(),
        r.packages.len(),
        r.files,
        r.tar_bytes,
        r.lock.archive_bytes,
        r.lock.archive_sha256
    );
}
