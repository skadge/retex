//! `retex bundle LIST`: makes a bundle of TeX Live packages, the archive
//! `retex-NAME-YEAR.tar.xz` that retex reads as a TeX Live tree when no
//! TeX Live is installed (`docs/design/bundles.md`, section 6).
//!
//! The packages are those of the list's `tlpkg` and `dir` lines and
//! those holding the files its documents read, typeset by this retex
//! with `-recorder` and with every file found by its kpathsea recorded
//! (`RETEX_RECORD_FILES`), which adds what Lua finds. The documents are
//! typeset in retex's own tree of the bundle's year, with packages
//! downloaded from the bundle's repository and the installed TeX Live
//! hidden (with `--from installed`, in the installed TeX Live): the
//! files read are those of the kernel and packages that go into the
//! bundle, the format's build included. With `--locked`, the packages
//! and revisions are the lock's, and the archive must have the lock's
//! checksums; with `--relock` the packages and revisions are the lock's
//! too, and the lock is written again.
//!
//! The archive is then checked: the documents are typeset with it alone
//! (no other TeX tree, no downloads, a cache of their own, so that the
//! format is built from it), each within a time limit. The lock is
//! written only when every document is typeset without errors.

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
  --relock                the lock's packages and revisions, and the lock
                          written again (after a change of the exclusions,
                          of the licence texts or of retex bundle)
  --out DIR               where the archive goes (default: .)
  --name NAME             the bundle's name (default: LIST's file name)
  --licences DIR          the generic licence texts (default: licenses/
                          beside LIST)
  --sizes                 also compress each package alone, for the report
  --timeout SECS          the time limit of each document's run (default 600)
  --message-format=json   the report as one JSON object
";

/// The time limit of a document's run, by default.
const DEFAULT_TIMEOUT: u64 = 600;

#[derive(Default)]
struct Options {
    list: Option<PathBuf>,
    year: Option<u16>,
    from: Option<String>,
    containers: Option<PathBuf>,
    lock: Option<PathBuf>,
    locked: bool,
    relock: bool,
    out: Option<PathBuf>,
    name: Option<String>,
    licences: Option<PathBuf>,
    sizes: bool,
    json: bool,
    timeout: Option<u64>,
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
            "--relock" => o.relock = true,
            "--out" => o.out = Some(value(key)?.into()),
            "--name" => o.name = Some(value(key)?),
            "--licences" | "--licenses" => o.licences = Some(value(key)?.into()),
            "--sizes" => o.sizes = true,
            "--timeout" => {
                o.timeout = Some(
                    value(key)?
                        .parse()
                        .map_err(|_| "--timeout takes a number of seconds".to_owned())?,
                );
            }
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
    if o.locked && o.relock {
        return Err("--locked and --relock exclude each other".to_owned());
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
    let locked = if o.locked || o.relock {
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
        if !o.relock && l.exclude != list.exclude {
            return Err(format!(
                "{}: the lock's exclusions differ from the list's; make the lock again \
                 (retex bundle --relock, or without --locked)",
                lock_path.display()
            ));
        }
    }
    let out = o.out.clone().unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let out = std::fs::canonicalize(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let work = out.join(format!(".retex-bundle-{}", retex_kpath::process_id()));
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
    if let Some(m) = Repository::new(&repo_url).mirror() {
        say(o, &format!("from the mirror {m}"));
    }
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
    let docs = documents(list, work)?;
    let packages: BTreeSet<String> = match locked {
        Some(l) => l.packages.iter().map(|p| p.name.clone()).collect(),
        None => {
            let entries = retex_texlive::bundle::entry::parse(&tlpdb);
            // The documents in the year's own tree, from the repository
            // the packages come from, unless they come from the
            // installed TeX Live.
            let own = (!installed).then_some(OwnTree { year, repository });
            select(o, list, list_dir, &entries, &docs, work, own.as_ref())?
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
    verify(o, &docs, list_dir, &report.archive, year, work, o.locked)?;
    let lock_note;
    match locked {
        Some(l) if !o.relock => {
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
        _ => {
            let mut lock = report.lock.clone();
            // The manifest has the lock's address of the database.
            if let Some(l) = locked {
                lock.tlpdb_url.clone_from(&l.tlpdb_url);
            }
            std::fs::write(lock_path, lock.to_text())
                .map_err(|e| format!("{}: {e}", lock_path.display()))?;
            lock_note = format!("lock written: {}", lock_path.display());
        }
    }
    print_report(o, &report, &lock_note);
    Ok(())
}

/// The documents of the list: its `doc` patterns, and a document for
/// each of its `class` and `package` lines, generated in `work`.
fn documents(list: &List, work: &Path) -> Result<Vec<PathBuf>, String> {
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
    Ok(docs)
}

/// The tree the documents are recorded in when the packages come from a
/// repository: retex's own tree of `year`, downloading from
/// `repository` (the year's tlnet when `None`).
struct OwnTree<'a> {
    year: u16,
    repository: Option<&'a str>,
}

/// The time limit of a document's run.
fn doc_timeout(o: &Options) -> std::time::Duration {
    std::time::Duration::from_secs(o.timeout.unwrap_or(DEFAULT_TIMEOUT))
}

/// Runs `cmd` until it ends or `limit` is over (then it is killed):
/// its exit status, `None` for a run killed, and its standard error.
fn run_limited(
    cmd: &mut std::process::Command,
    limit: std::time::Duration,
) -> Result<(Option<std::process::ExitStatus>, String), String> {
    use std::io::Read;
    let mut child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run {:?}: {e}", cmd.get_program()))?;
    let mut stderr = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = stderr.as_mut() {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break Some(s);
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    Ok((status, reader.join().unwrap_or_default()))
}

/// Typesets `docs` with retex (this program) and the archive `archive`
/// alone: no installed TeX Live (an empty `TEXMFCNF` directory), no other
/// bundle, no downloads, a new cache (the format is built from the
/// archive) and an empty `HOME`, each document within the time limit.
/// Fails, naming the documents, when one of them has errors, writes no
/// PDF or does not end in time.
fn verify(
    o: &Options,
    docs: &[PathBuf],
    list_dir: &Path,
    archive: &Path,
    year: u16,
    work: &Path,
    locked: bool,
) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("this program's path: {e}"))?;
    let root = work.join("verify");
    let _ = std::fs::remove_dir_all(&root);
    let (cache, home, cnf) = (
        root.join("cache"),
        root.join("home"),
        root.join("no-texmf-cnf"),
    );
    for d in [&cache, &home, &cnf] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let limit = doc_timeout(o);
    let mut failed = Vec::new();
    let mut format_broken = false;
    for (n, doc) in docs.iter().enumerate() {
        let shown = doc
            .strip_prefix(list_dir)
            .unwrap_or(doc)
            .display()
            .to_string();
        say(
            o,
            &format!("checking the archive: {shown} ({}/{})", n + 1, docs.len()),
        );
        let dir = root.join(format!("doc-{n}"));
        copy_dir(doc.parent().unwrap_or(Path::new(".")), &dir)?;
        let file = doc.file_name().ok_or("a document without a name")?;
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg(format!("--tl={year}"))
            .args(["--offline", "-interaction=nonstopmode"])
            .arg(file)
            .current_dir(&dir)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &home)
            .env("TEXMFCNF", &cnf)
            .env("RETEX_CACHE", &cache)
            .env("RETEX_BUNDLE", archive)
            .env("RETEX_OFFLINE", "1")
            .env("RETEX_NO_SNAPSHOT", "1");
        if let Some(v) = std::env::var_os("SOURCE_DATE_EPOCH") {
            cmd.env("SOURCE_DATE_EPOCH", v);
        }
        let (status, stderr) = run_limited(&mut cmd, limit)?;
        // The warning of a format built broken (the first document's run
        // builds it), with its notes.
        let mut lines = stderr.lines();
        while let Some(l) = lines.next() {
            if l.contains("format is broken") {
                say(o, l.trim_start_matches("warning: "));
                for note in lines.by_ref().take_while(|n| n.starts_with("  ")) {
                    say(o, note.trim_start_matches([' ', '\u{2502}']).trim());
                }
                format_broken = true;
            }
        }
        let problem = match status {
            None => Some(format!("did not end within {} s", limit.as_secs())),
            Some(s) if !s.success() => Some(format!(
                "failed ({s}): {}",
                stderr
                    .lines()
                    .filter(|l| l.starts_with("error") || l.contains("Emergency stop"))
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("; ")
            )),
            Some(_) => None,
        };
        if let Some(p) = problem {
            say(o, &format!("{shown} {p}"));
            failed.push(format!("{shown} {p}"));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    if failed.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the archive {} does not typeset the list's documents on its own{}{}: {}",
        archive.display(),
        if format_broken {
            " (the format built from it is broken, see above)"
        } else {
            ""
        },
        if locked {
            ""
        } else {
            ", so the lock is not written"
        },
        failed.join("; ")
    ))
}

/// The packages of the list: its `tlpkg` names, the packages with files
/// under its `dir` paths, and those holding the files its documents
/// read (typeset in `own`, else in the installed TeX Live).
#[allow(clippy::too_many_arguments)]
fn select(
    o: &Options,
    list: &List,
    list_dir: &Path,
    entries: &BTreeMap<String, retex_texlive::bundle::entry::Entry>,
    docs: &[PathBuf],
    work: &Path,
    own: Option<&OwnTree<'_>>,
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
    // retex's cache for the runs: kept between runs of `retex bundle`
    // (the font names of a whole TeX Live take minutes to index), but
    // without the format, which the first document builds again so that
    // its files are recorded.
    let cache = work.parent().unwrap_or(work).join(".retex-bundle-cache");
    remove_formats(&cache);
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
        let files = record(
            &exe,
            doc,
            &work.join(format!("doc-{n}")),
            &cache,
            own,
            doc_timeout(o),
        )?;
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
/// format's files are recorded in the first document's run), in the
/// year's own tree `own` if given, within `limit`.
fn record(
    exe: &Path,
    doc: &Path,
    dir: &Path,
    cache: &Path,
    own: Option<&OwnTree<'_>>,
    limit: std::time::Duration,
) -> Result<Vec<PathBuf>, String> {
    copy_dir(doc.parent().unwrap_or(Path::new(".")), dir)?;
    let file = doc.file_name().ok_or("a document without a name")?;
    let job = doc
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let recorded = dir.join(".retex-recorded");
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["--force", "-recorder", "-interaction=nonstopmode"])
        .current_dir(dir)
        .env("RETEX_RECORD_FILES", &recorded)
        .env("RETEX_CACHE", cache)
        .env("RETEX_NO_SNAPSHOT", "1");
    if let Some(t) = own {
        // The installed TeX Live hidden (kpathsea finds no texmf.cnf), no
        // bundle: the year's own tree, which downloads what the runs
        // read, the format's build included.
        let cnf = cache.join("no-texmf-cnf");
        std::fs::create_dir_all(&cnf).map_err(|e| format!("{}: {e}", cnf.display()))?;
        cmd.arg(format!("--tl={}", t.year))
            .env("TEXMFCNF", &cnf)
            .env("RETEX_BUNDLE", "none")
            .env("RETEX_DOWNLOAD_ANSWER", "yes")
            .env_remove("RETEX_OFFLINE")
            .env_remove("RETEX_TL");
        if let Some(r) = t.repository {
            cmd.env("RETEX_REPOSITORY", r);
        }
    }
    cmd.arg(file);
    match run_limited(&mut cmd, limit)?.0 {
        None => {
            return Err(format!(
                "{} did not end within {} s (--timeout)",
                doc.display(),
                limit.as_secs()
            ));
        }
        Some(s) if !s.success() => {
            eprintln!("retex bundle: warning: {} has errors", doc.display());
        }
        Some(_) => {}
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
    out.retain(|p| kept(p, dir, cache));
    out.sort();
    out.dedup();
    Ok(out)
}

/// Removes the formats under `dir`, at any depth: they are in
/// subdirectories of retex's cache (`fmt/<key>/`, `texlive-<year>/`), and
/// one left there would spare the first document the format's build, whose
/// files would then not be recorded (`unicode-data`, read only by the
/// build, went missing from the bundle).
fn remove_formats(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.filter_map(Result::ok) {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            remove_formats(&p);
        } else if p.extension().is_some_and(|x| x == "fmt") {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// Whether a file recorded in a run in `dir` with the cache `cache` is
/// one of a TeX tree: not the document's own, and in the cache only in
/// the own tree of a year (`<cache>/texlive/YEAR/texmf-dist/...`), not a
/// format or a file database.
fn kept(p: &Path, dir: &Path, cache: &Path) -> bool {
    p.is_absolute()
        && !p.starts_with(dir)
        && (!p.starts_with(cache) || p.starts_with(cache.join("texlive")))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The files a run read in the year's own tree (downloaded into the
    /// cache) count; the cache's other files and the document's do not.
    /// LaTeX 2026 reads glyphtounicode.tex (package `pdftex`) when its
    /// format is built, which a run in the own tree records there.
    #[test]
    fn files_of_the_own_tree_are_kept() {
        // A root that is absolute on Windows too.
        let root = Path::new(if cfg!(windows) { r"C:\w" } else { "/w" });
        let cache = &root.join(".retex-bundle-cache");
        let dir = &root.join(".retex-bundle-1/doc-0");
        let g2u = cache.join("texlive/2026/texmf-dist/tex/generic/pdftex/glyphtounicode.tex");
        assert!(kept(&g2u, dir, cache));
        assert_eq!(
            tree_path(&g2u).as_deref(),
            Some("texmf-dist/tex/generic/pdftex/glyphtounicode.tex")
        );
        assert!(kept(
            &root.join("texlive/texmf-dist/tex/latex/base/latex.ltx"),
            dir,
            cache
        ));
        assert!(!kept(&cache.join("2.5.2/fmt/lualatex.fmt"), dir, cache));
        assert!(!kept(
            &cache.join("bundle/abc/texmf-dist/x.sty"),
            dir,
            cache
        ));
        assert!(!kept(&dir.join("doc.aux"), dir, cache));
        assert!(!kept(Path::new("relative.tex"), dir, cache));
    }
}
