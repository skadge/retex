//! The TeX Live of a run: its year, tree and the reason for them
//! (`retex_texlive::year`), chosen once at the start of the program and
//! reported by `--version`, `--verbose`, the log's header and the JSON
//! `finished` record; and what TeX Live's package database says about a
//! file that is missing ([`missing_file`]); whether missing packages are
//! downloaded ([`Policy`]), and the lookup hook that downloads them into
//! retex's tree of the year ([`install_hook`]).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use retex_texlive::year::{self, Request, Selection};

use crate::cmdline::Args;
use retex_texlive::Tree;

static SELECTION: OnceLock<Selection> = OnceLock::new();

/// The year asked for: `--tl`, else `RETEX_TL`, else `texlive.year`
/// in the configuration file.
pub fn request(args: &Args) -> Result<Option<Request>, year::Error> {
    request_from(args.tl.as_deref())
}

/// The year asked for, with `flag` the value of `--tl`.
pub fn request_from(flag: Option<&str>) -> Result<Option<Request>, year::Error> {
    let env = std::env::var("RETEX_TL").ok();
    let config = crate::config::get("texlive.year").zip(crate::config::path());
    Request::from_sources(
        flag,
        env.as_deref(),
        config.as_ref().map(|(v, p)| (v.as_str(), p.as_path())),
    )
}

/// A kpathsea for questions about the installation (the program's own
/// name and `-cnf-line`s are not needed for those).
pub fn kpathsea() -> Option<retex_kpath::Kpathsea> {
    let mut kopts = retex_kpath::Options::lualatex();
    kopts.cache_dir = Some(crate::cache_dir().join("kpse"));
    retex_kpath::Kpathsea::new(kopts).ok()
}

/// As [`kpathsea`], with the packages TeX Live has and the system lacks
/// downloaded when a file of theirs is looked for.
pub fn kpathsea_with_downloads() -> Option<retex_kpath::Kpathsea> {
    let mut k = kpathsea()?;
    install_hook(&mut k);
    Some(k)
}

/// Chooses the TeX Live of the run from `request`, the installed TeX
/// Live and the bundles of TeX Live packages found
/// (`crate::bundles`). The bundle chosen is extracted on its first use;
/// one that cannot be used is left out, with a warning.
pub fn select(request: Option<Request>) -> Result<Selection, year::Error> {
    let installed = kpathsea().and_then(|mut k| year::installed(&mut k));
    let found = crate::bundles::candidates();
    let years: Vec<(u16, String)> = found.iter().map(|c| (c.year, c.label())).collect();
    let (mut s, used) = Selection::choose_with_bundles(request.clone(), installed.clone(), &years)?;
    if let Some(i) = used {
        let c = &found[i];
        match crate::bundles::activate(c) {
            Ok(b) => {
                s.bundle = Some(b.root.clone());
                crate::bundles::set_active(b, c.clone());
            }
            Err(e) => {
                bundle_warning(format!("the bundle {} is not used: {e}", c.describe()));
                s = Selection::choose(request, installed)?;
            }
        }
    }
    Ok(with_own_tree(s))
}

/// Warnings about bundles, given with the selection's.
static BUNDLE_WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn bundle_warning(w: String) {
    BUNDLE_WARNINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(w);
}

/// The warnings of the selection (`Selection::warnings`) and of the
/// bundles found.
pub fn warnings(s: &Selection) -> Vec<String> {
    let mut out = s.warnings();
    out.extend(crate::bundles::warnings());
    out.append(&mut BUNDLE_WARNINGS.lock().unwrap_or_else(|e| e.into_inner()));
    out
}

/// Whether the run's tree is a bundle of TeX Live packages (no TeX Live
/// of its year is installed).
pub fn bundle_is_root() -> bool {
    get().is_some_and(|s| s.tree.is_none() && s.bundle.is_some())
}

/// Whether packages downloaded go to retex's tree of the year beside the
/// run's root tree (an installed TeX Live, in top-up mode, or a bundle),
/// whose font map does not list their map files.
pub fn downloads_beside_root() -> bool {
    get().is_some_and(|s| s.own.is_none())
}

/// Whether the run uses no installed TeX Live: its tree is a bundle or
/// retex's own tree, whose generated `language.dat` lists every language
/// of the package database, installed or not.
pub fn tree_is_generated() -> bool {
    get().is_some_and(|s| s.tree.is_none() && (s.bundle.is_some() || s.own.is_some()))
}

/// The TeX Live packages of the run's tree, when it uses no installed
/// TeX Live: the bundle's, and those downloaded into retex's tree of
/// the year.
pub fn installed_packages() -> std::collections::HashSet<String> {
    let mut out: std::collections::HashSet<String> = tree()
        .map(|t| t.installed().into_iter().map(|p| p.name).collect())
        .unwrap_or_default();
    if let Some((b, _)) = crate::bundles::active() {
        out.extend(b.packages.iter().map(|(n, _)| n.clone()));
    }
    out
}

/// Whether downloads of packages are on in this run (they may still be
/// asked for, or paused).
pub fn downloads_enabled() -> bool {
    cfg!(feature = "download") && policy().enabled
}

/// `s`, with retex's own tree of its year when it uses no installed
/// TeX Live and no bundle.
pub fn with_own_tree(mut s: Selection) -> Selection {
    if s.tree.is_none() && s.bundle.is_none() {
        s.own = Some(
            Tree::new(&crate::texlive_cache(), s.year)
                .root()
                .to_path_buf(),
        );
    }
    s
}

/// retex's own tree of the run's year, when the run uses it (no TeX
/// Live installed, or another year asked for).
pub fn own_tree() -> Option<Tree> {
    let s = get()?;
    s.own.as_ref()?;
    Some(Tree::new(&crate::texlive_cache(), s.year))
}

/// `~/.cache/retex/...` for a path in the home directory.
#[cfg_attr(not(feature = "download"), allow(dead_code))]
pub fn shown_path(p: &std::path::Path) -> String {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    match home.and_then(|h| p.strip_prefix(h).ok().map(std::path::Path::to_path_buf)) {
        Some(rest) if !cfg!(windows) => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

/// Makes the run's own tree ready, when it uses one: the tree is
/// created on first use (the package database, the packages of
/// [`retex_texlive::generated::BOOTSTRAP`] and the generated files), and
/// every kpathsea of the process is set to it. The error is the
/// diagnostic to show when the tree cannot be made.
pub fn prepare_own_tree() -> Result<(), Box<retex_engine::diag::Diagnostic>> {
    // A bundle is a complete tree: nothing to download first.
    if let Some(s) = get()
        && s.tree.is_none()
        && let Some(b) = &s.bundle
    {
        retex_kpath::set_tree(Some(b.clone()));
        return Ok(());
    }
    let Some(tree) = own_tree() else {
        return Ok(());
    };
    if !tree.is_complete() {
        make_own_tree(&tree)?;
    }
    retex_kpath::set_tree(Some(tree.root().to_path_buf()));
    Ok(())
}

/// Creates the own tree `tree`.
fn make_own_tree(tree: &Tree) -> Result<(), Box<retex_engine::diag::Diagnostic>> {
    let p = policy();
    if !p.enabled {
        return Err(no_own_tree(&not_downloaded("").unwrap_or_default()));
    }
    #[cfg(feature = "download")]
    {
        if let Some(left) = paused() {
            return Err(no_own_tree(&format!(
                "package downloads are paused: {}",
                pause_reason(left)
            )));
        }
        let sel = get();
        let why = match sel.map(|s| &s.reason) {
            Some(year::Reason::Default) | None => "no TeX Live installed".to_owned(),
            Some(r) => format!("TeX Live {} {r}", tree.year()),
        };
        if !confirm(|| {
            format!(
                "{why}: retex can make its own TeX Live {} in {}, downloading packages \
                 as documents need them",
                tree.year(),
                shown_path(tree.root())
            )
        }) {
            return Err(no_own_tree(&not_downloaded("").unwrap_or_default()));
        }
        let config = crate::report::config();
        if config.format != crate::report::Format::Json && !config.quiet {
            let _hold = crate::progress::hold(false);
            eprintln!(
                "retex: {why}: making retex's own TeX Live {} in {} (packages are \
                 downloaded as documents need them; --offline never downloads packages)",
                tree.year(),
                shown_path(tree.root())
            );
            crate::progress::offline_hint_given();
        }
        let failed = |e: retex_texlive::tree::Error| no_own_tree(&e.to_string());
        let index = match tree.index().filter(|i| i.release() == Some(tree.year())) {
            Some(i) => i,
            None => fetch_tlpdb(tree).map_err(failed)?,
        };
        for (package, file) in retex_texlive::generated::BOOTSTRAP
            .iter()
            .zip(["texmf.cnf", "language.us"])
        {
            install(tree, &index, package, file).map_err(failed)?;
        }
        tree.generate(&index).map_err(failed)
    }
    #[cfg(not(feature = "download"))]
    {
        let _ = tree;
        Err(no_own_tree(&not_downloaded("").unwrap_or_default()))
    }
}

/// The error of a run that uses no installed TeX Live and cannot make
/// its own tree, for the reason `why`.
fn no_own_tree(why: &str) -> Box<retex_engine::diag::Diagnostic> {
    let sel = get();
    let mut d = match sel.and_then(|s| s.installed.as_ref()) {
        // Another year than the installed one was asked for.
        Some(i) => {
            use retex_engine::diag::{Diagnostic, Severity};
            let s = sel.map_or(String::new(), |s| format!("{} ({})", s.year, s.reason));
            let mut d = Diagnostic::new(
                Severity::Error,
                format!("cannot make retex's own tree of TeX Live {s}"),
            );
            d.help.push(format!(
                "leave out the year to use the installed TeX Live {} ({})",
                i.year,
                i.root.display()
            ));
            d
        }
        None => no_texlive(),
    };
    d.notes
        .push(format!("retex cannot make its own TeX Live tree: {why}"));
    if let Some(h) = enable_downloads(&policy()) {
        d.help.push(format!("or {h}"));
    }
    Box::new(d)
}

/// How to turn on downloads that `p` turns off, or that the user
/// declined at the question, if either.
fn enable_downloads(p: &Policy) -> Option<String> {
    if p.enabled {
        return declined().then(|| {
            "run again and answer yes, or allow downloads for good: \
             `retex config packages.download always`"
                .to_owned()
        });
    }
    match p.source.as_str() {
        "not compiled in" | NO_REPOSITORY => None,
        "--offline" => Some("run again without --offline".to_owned()),
        "RETEX_OFFLINE" => Some("run again without RETEX_OFFLINE".to_owned()),
        file => Some(format!(
            "allow downloads: `retex config packages.download ask` (or `always`; in {file})"
        )),
    }
}

/// The TeX Live options of the builds of the embedding API, as the
/// first build of the process gave them: the year, downloads and bundle.
type EmbeddedKey = (Option<u16>, crate::Downloads, Option<std::path::PathBuf>);

/// The TeX Live of a process's builds through `Retex`, chosen at its
/// first build as `run_main` chooses it for the program
/// (`docs/design/bundles.md`, section 7): the year, the bundle, the
/// download policy (no question is asked), top-up downloads and retex's
/// own tree. A later build with other options is refused, since
/// kpathsea's tree is the process's.
pub fn prepare_embedded(
    year: Option<u16>,
    downloads: crate::Downloads,
    bundle: Option<std::path::PathBuf>,
) -> Result<(), crate::Error> {
    static EMBEDDED: OnceLock<(EmbeddedKey, Result<(), Box<retex_engine::diag::Diagnostic>>)> =
        OnceLock::new();
    let key = (year, downloads, bundle);
    let (first, result) = EMBEDDED.get_or_init(|| (key.clone(), setup_embedded(&key)));
    if *first != key {
        return Err(crate::Error::InvalidArgument(format!(
            "the TeX Live of this process was chosen by its first build ({}); a build with \
             other TeX Live options ({}) needs another process",
            describe_key(first),
            describe_key(&key)
        )));
    }
    result.clone().map_err(|d| crate::Error::Failed {
        diagnostics: vec![crate::Diagnostic {
            severity: crate::Severity::Error,
            message: d.message.clone(),
            origin: None,
            file: None,
            line: None,
            column: None,
            source: None,
            notes: d.notes.clone(),
            help: d.help.clone(),
            end_column: None,
            category: None,
            fixes: Vec::new(),
        }],
        log: String::new(),
    })
}

fn describe_key(k: &EmbeddedKey) -> String {
    format!(
        "texlive {}, downloads {:?}, bundle {}",
        k.0.map_or_else(|| "unset".to_owned(), |y| y.to_string()),
        k.1,
        k.2.as_ref()
            .map_or_else(|| "unset".to_owned(), |p| p.display().to_string())
    )
}

fn setup_embedded(key: &EmbeddedKey) -> Result<(), Box<retex_engine::diag::Diagnostic>> {
    use retex_engine::diag::{Diagnostic, Severity};
    // The program chose already (a program that runs `run_main` too).
    if get().is_some() {
        return Ok(());
    }
    let fail = |e: year::Error| Box::new(Diagnostic::new(Severity::Error, e.to_string()));
    crate::bundles::set_explicit(key.2.clone());
    let request = match key.0 {
        Some(year) => Some(Request {
            year,
            source: year::Reason::Program,
        }),
        None => request_from(None).map_err(fail)?,
    };
    let s = select(request).map_err(fail)?;
    set(s);
    match key.1 {
        crate::Downloads::Never => {
            decide_policy(true);
        }
        crate::Downloads::Always => {
            let _ = POLICY.set(Policy {
                enabled: cfg!(feature = "download"),
                ask: false,
                source: if cfg!(feature = "download") {
                    "the embedding program's option".to_owned()
                } else {
                    "not compiled in".to_owned()
                },
            });
        }
        _ => {
            decide_policy(false);
        }
    }
    allow_prompt(false);
    enable_top_up();
    prepare_own_tree()
}

/// Records the run's choice.
pub fn set(s: Selection) {
    let _ = SELECTION.set(s);
}

/// The run's choice, once made.
pub fn get() -> Option<&'static Selection> {
    SELECTION.get()
}

/// The version of LuaTeX retex stands in for (as `\luatexversion`): 124
/// (LuaTeX 1.24) with TeX Live 2026 and later, 122 (LuaTeX 1.22) with
/// TeX Live 2025. Before the run's TeX Live is chosen (`--luaonly`), the
/// year is the installed TeX Live's, else retex's default.
pub fn luatex_version() -> u32 {
    let year = match get() {
        Some(s) => s.year,
        None => kpathsea()
            .and_then(|mut k| year::installed(&mut k))
            .map_or(year::DEFAULT_YEAR, |i| i.year),
    };
    if year >= 2026 { 124 } else { 122 }
}

/// The line of the log's header in the default output mode.
pub fn log_line() -> Option<String> {
    get().map(ToString::to_string)
}

/// The `texlive` object of the JSON records: `year`, `tree` (or `null`)
/// and `reason`.
pub fn json() -> Option<String> {
    let s = get()?;
    let tree = s.tree.as_ref().map(|t| t.display().to_string());
    Some(
        crate::json::Object::fields()
            .num("year", Some(f64::from(s.year)))
            .opt_str("tree", tree.as_deref())
            .str("reason", &s.reason.to_string())
            .finish(),
    )
}

/// The error of a run that finds no TeX Live: one diagnostic, with what
/// was searched and how to install one, instead of kpathsea's search path.
pub fn no_texlive() -> retex_engine::diag::Diagnostic {
    use retex_engine::diag::{Diagnostic, Severity};
    let mut d = Diagnostic::new(Severity::Error, "no TeX Live found".to_owned());
    d.notes.push(
        "retex takes the LaTeX kernel, packages and fonts from a TeX Live installation".to_owned(),
    );
    match std::env::var("TEXMFCNF").ok().filter(|v| !v.is_empty()) {
        Some(v) => d.notes.push(format!(
            "TEXMFCNF is set to `{v}`, where retex found no TeX Live"
        )),
        None => d.notes.push(
            "no texmf.cnf with a LaTeX kernel was found beside kpsewhich (on PATH) or in \
             the usual places (/usr/share/texlive, /usr/local/share/texmf, /etc/texmf)"
                .to_owned(),
        ),
    }
    let system =
        retex_texlive::System::detect(None, retex_texlive::system::os_release().as_deref());
    d.help.push(match system.texlive_install() {
        Some(cmd) => format!("install TeX Live: `{cmd}`"),
        None => "install TeX Live (https://tug.org/texlive), or the TeX Live packages of \
                 the system"
            .to_owned(),
    });
    d
}

/// What TeX Live's package database says about a file that was not
/// found.
pub enum Missing {
    /// A package holds it: notes and help for the diagnostic.
    Package {
        /// What the database says.
        notes: Vec<String>,
        /// How to install the package.
        help: Vec<String>,
    },
    /// The complete database of the year has no such file: the note.
    NotInTexLive(String),
    /// No database to ask, or one that cannot tell.
    Unknown,
}

/// Looks `name` (a file `\input` or `\usepackage` asked for) up in TeX
/// Live's package database: the repository's, which lists every
/// package of the year, else the installed TeX Live's
/// (`tlpkg/texlive.tlpdb`), which lists the installed packages only.
pub fn missing_file(name: &str) -> Missing {
    missing_file_as(name, retex_kpath::FileFormat::Tex)
}

/// As [`missing_file`], for the TFM font `name` (`ec-lmr10`).
pub fn missing_font(name: &str) -> Missing {
    missing_file_as(name, retex_kpath::FileFormat::Tfm)
}

fn missing_file_as(name: &str, format: retex_kpath::FileFormat) -> Missing {
    use retex_texlive::tlpdb::{Index, relative_search_path};
    let Some(sel) = get().cloned().or_else(|| select(None).ok()) else {
        return Missing::Unknown;
    };
    let Some(mut k) = kpathsea() else {
        return Missing::Unknown;
    };
    let path = relative_search_path(&mut k, format);
    let names = retex_kpath::candidate_names(name, format);
    let file = name.rsplit('/').next().unwrap_or(name);
    let year = sel.year;
    let system = retex_texlive::System::detect(
        sel.tree.as_deref(),
        retex_texlive::system::os_release().as_deref(),
    );
    // Parsed once per run: a document may miss several files.
    static REPOSITORY: OnceLock<Option<Index>> = OnceLock::new();
    static INSTALLED: OnceLock<Option<Index>> = OnceLock::new();
    let read = |p: &std::path::Path| {
        std::fs::read_to_string(p)
            .ok()
            .map(|text| Index::parse(&text))
    };
    if let Some(index) =
        REPOSITORY.get_or_init(|| retex_texlive::Tree::new(&crate::texlive_cache(), year).index())
        && index.release().is_none_or(|r| r == year)
    {
        // A font family (fontspec's name): its file.
        let family = || {
            (format == retex_kpath::FileFormat::Tfm)
                .then(|| index.font_package(name))
                .flatten()
        };
        let Some(hit) = index.find(&path, &names).or_else(family) else {
            note_lacking(name, None);
            return Missing::NotInTexLive(format!(
                "no package of TeX Live {year} has a file {name}"
            ));
        };
        let file = hit.path.rsplit('/').next().unwrap_or(file);
        note_lacking(file, Some((hit.package, hit.collection)));
        let notes = vec![format!(
            "{file} is in the TeX Live package `{}`",
            hit.package
        )];
        let mut help = match system.install(file, hit.package, hit.collection) {
            Some((cmd, Some(remark))) => {
                vec![format!("install it: `{cmd}` ({remark})")]
            }
            Some((cmd, None)) => vec![format!("install it: `{cmd}`")],
            None => vec![format!(
                "install the TeX Live package `{}` with the system's package manager",
                hit.package
            )],
        };
        let p = policy();
        if !p.enabled {
            help.push(format!(
                "or let retex download it: package downloads are {}",
                p.describe()
            ));
        }
        return Missing::Package { notes, help };
    }
    // Without the year's database: the bundle's names the packages it
    // has in part (Latin Modern without its Type 1 fonts).
    if let Some((b, _)) = crate::bundles::active()
        && let Some(index) = crate::bundles::index()
        && let Some(hit) = index.find(&path, &names)
    {
        let file = hit.path.rsplit('/').next().unwrap_or(file);
        note_lacking(file, Some((hit.package, hit.collection)));
        let mut help = Vec::new();
        let p = policy();
        if p.enabled {
            help.push(format!(
                "connect to the network: retex then downloads the TeX Live package `{}`",
                hit.package
            ));
        } else {
            help.push(format!(
                "let retex download the TeX Live package `{}`: package downloads are {}",
                hit.package,
                p.describe()
            ));
        }
        help.push(format!(
            "or install it now: `retex packages install {}`",
            hit.package
        ));
        return Missing::Package {
            notes: vec![format!(
                "{file} is in the TeX Live package `{}`, which retex's bundle {} has only \
                 in part",
                hit.package,
                b.label()
            )],
            help,
        };
    }
    if let Some(tree) = &sel.tree {
        let db = tree.join("tlpkg/texlive.tlpdb");
        if let Some(index) = INSTALLED.get_or_init(|| read(&db))
            && let Some(hit) = index.find(&path, &names)
        {
            let sudo = matches!(system, retex_texlive::System::TexLive { sudo: true });
            return Missing::Package {
                notes: vec![format!(
                    "{} belongs to the TeX Live package `{}`, which {} lists as installed, \
                     but the file is not there",
                    tree.join(&hit.path).display(),
                    hit.package,
                    db.display()
                )],
                help: vec![format!(
                    "reinstall the package: `{}tlmgr install --reinstall {}`",
                    if sudo { "sudo " } else { "" },
                    hit.package
                )],
            };
        }
    }
    Missing::Unknown
}

/// A TeX Live package a build lacked, and the files it was needed for.
struct Lacking {
    package: String,
    collection: Option<String>,
    files: Vec<String>,
}

/// What the build lacked: TeX Live packages, and files that no package
/// of the year has (`None`).
static LACKING: std::sync::Mutex<Vec<(Option<Lacking>, String)>> =
    std::sync::Mutex::new(Vec::new());

/// Why packages were not installed in this run: package name (empty for
/// the package database) and reason.
static FAILURES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Notes that the build lacked `file`, which `package` (in `collection`)
/// holds, or no package when `None`.
/// Forgets the missing files recorded so far (those of a pass that is
/// abandoned).
pub fn forget_lacking() {
    LACKING.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

fn note_lacking(file: &str, package: Option<(&str, Option<&str>)>) {
    let mut l = LACKING.lock().unwrap_or_else(|e| e.into_inner());
    match package {
        None => {
            if !l.iter().any(|(p, f)| p.is_none() && f == file) {
                l.push((None, file.to_owned()));
            }
        }
        Some((name, collection)) => {
            if let Some(p) = l
                .iter_mut()
                .filter_map(|(p, _)| p.as_mut())
                .find(|p| p.package == name)
            {
                if !p.files.iter().any(|f| f == file) {
                    p.files.push(file.to_owned());
                }
                return;
            }
            l.push((
                Some(Lacking {
                    package: name.to_owned(),
                    collection: collection.map(str::to_owned),
                    files: vec![file.to_owned()],
                }),
                String::new(),
            ));
        }
    }
}

#[cfg_attr(not(feature = "download"), allow(dead_code))]
fn note_failure(package: &str, why: &str) {
    let mut f = FAILURES.lock().unwrap_or_else(|e| e.into_inner());
    if !f.iter().any(|(p, _)| p == package) {
        f.push((package.to_owned(), why.to_owned()));
    }
}

/// Why `package` was not downloaded in this run, when known.
fn not_downloaded(package: &str) -> Option<String> {
    let p = policy();
    if p.source == "not compiled in" {
        return Some(
            "this retex is built without package downloads (the cargo feature `download`)"
                .to_owned(),
        );
    }
    if p.source == NO_REPOSITORY {
        return Some(
            "the WebAssembly module downloads packages only from a directory its host \
             serves (RETEX_REPOSITORY), and none is set"
                .to_owned(),
        );
    }
    if !p.enabled {
        return Some(format!("package downloads are {}", p.describe()));
    }
    if declined() {
        return Some("package downloads were declined for this run".to_owned());
    }
    let failures = FAILURES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, why)) = failures.iter().find(|(p, _)| p == package) {
        return Some(why.clone());
    }
    #[cfg(feature = "download")]
    if let Some(left) = paused() {
        return Some(format!(
            "package downloads are paused: {}",
            pause_reason(left)
        ));
    }
    failures
        .iter()
        .find(|(p, _)| p.is_empty())
        .map(|(_, why)| why.clone())
}

/// The closing summary of a build that lacked files of TeX Live: which
/// packages, for which files, why they were not downloaded and how to get
/// them.
pub struct Summary {
    /// Lines for the terminal.
    pub lines: Vec<String>,
    /// The `missing-packages` record of `--message-format=json`.
    pub json: crate::json::Object,
}

/// The summary of the build (see [`Summary`]), which empties the record
/// of the build; `None` when nothing was lacking.
pub fn summary() -> Option<Summary> {
    let lacking = std::mem::take(&mut *LACKING.lock().unwrap_or_else(|e| e.into_inner()));
    if lacking.is_empty() {
        return None;
    }
    let year = get().map_or(year::DEFAULT_YEAR, |s| s.year);
    let packages: Vec<&Lacking> = lacking.iter().filter_map(|(p, _)| p.as_ref()).collect();
    let nowhere: Vec<String> = lacking
        .iter()
        .filter(|(p, _)| p.is_none())
        .map(|(_, f)| f.clone())
        .collect();
    let mut lines = Vec::new();
    let mut json_packages = Vec::new();
    let mut install = None;
    let policy = policy();
    if !packages.is_empty() {
        let list: Vec<String> = packages
            .iter()
            .map(|p| format!("`{}` (for {})", p.package, p.files.join(", ")))
            .collect();
        let (s, are) = if packages.len() == 1 {
            ("", "is")
        } else {
            ("s", "are")
        };
        lines.push(format!(
            "the document needs the TeX Live package{s} {}, which {are} not installed",
            join_and(&list)
        ));
        // The reasons, each once.
        let mut reasons: Vec<String> = Vec::new();
        for p in &packages {
            let why = not_downloaded(&p.package);
            json_packages.push(
                crate::json::Object::fields()
                    .str("name", &p.package)
                    .opt_str("collection", p.collection.as_deref())
                    .strs("files", &p.files)
                    .opt_str("reason", why.as_deref())
                    .finish(),
            );
            if let Some(w) = why
                && !reasons.contains(&w)
            {
                reasons.push(w);
            }
        }
        for r in &reasons {
            lines.push(format!("  not downloaded: {r}"));
        }
        let names: Vec<&str> = packages.iter().map(|p| p.package.as_str()).collect();
        let mut help = Vec::new();
        if policy.enabled {
            help.push(format!(
                "`retex packages install {}` tries again",
                names.join(" ")
            ));
        } else if let Some(h) = enable_downloads(&policy) {
            help.push(h);
        }
        let sel = get();
        let system = retex_texlive::System::detect(
            sel.and_then(|s| s.tree.as_deref()),
            retex_texlive::system::os_release().as_deref(),
        );
        let wanted: Vec<(&str, &str, Option<&str>)> = packages
            .iter()
            .map(|p| {
                (
                    p.files[0].as_str(),
                    p.package.as_str(),
                    p.collection.as_deref(),
                )
            })
            .collect();
        install = system.install_all(&wanted);
        let them = if packages.len() == 1 { "it" } else { "them" };
        match &install {
            Some((cmd, remark)) => help.push(format!(
                "install {them} with the system's package manager: `{cmd}`{}",
                remark
                    .as_ref()
                    .map_or(String::new(), |r| format!("\n({r})"))
            )),
            None => help.push(format!(
                "install {them} with the system's package manager or tlmgr"
            )),
        }
        for (i, h) in help.iter().enumerate() {
            for (j, l) in h.lines().enumerate() {
                lines.push(match (i, j) {
                    (0, 0) => format!("  help: {l}"),
                    (_, 0) => format!("        or {l}"),
                    _ => format!("        {l}"),
                });
            }
        }
    }
    for f in &nowhere {
        let line = format!(
            "{f} is in no package of TeX Live {year}: check its name, or put the file next \
             to the document"
        );
        lines.push(if lines.is_empty() {
            line
        } else {
            format!("  {line}")
        });
    }
    let json = crate::json::Object::new("missing-packages")
        .num("year", Some(f64::from(year)))
        .raw("packages", &format!("[{}]", json_packages.join(",")))
        .strs("not-in-texlive", &nowhere)
        .str("downloads", &policy.describe())
        .opt_str("install", install.as_ref().map(|(c, _)| c.as_str()));
    Some(Summary { lines, json })
}

/// `a`, `a and b`, `a, b and c`.
fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// Whether missing TeX Live packages are downloaded in this run, and why.
#[derive(Debug, Clone)]
pub struct Policy {
    /// Downloads are on.
    pub enabled: bool,
    /// With downloads on: the user is asked first, on a terminal
    /// (`packages.download = "ask"`, the default; see [`confirm`]).
    pub ask: bool,
    /// Where the choice comes from: `default`, `--offline`,
    /// `RETEX_OFFLINE`, the configuration file, `not
    /// compiled in`.
    pub source: String,
}

impl Policy {
    /// `ask (default)`, `on (from FILE)`, `off (from --offline)`, `not
    /// compiled in`.
    pub fn describe(&self) -> String {
        if self.source == "not compiled in" {
            return self.source.clone();
        }
        if self.source == NO_REPOSITORY {
            return "off (no repository directory in RETEX_REPOSITORY)".to_owned();
        }
        let state = match (self.enabled, self.ask) {
            (false, _) => "off",
            (true, true) => "ask",
            (true, false) => "on",
        };
        if self.source == "default" {
            format!("{state} (default)")
        } else {
            format!("{state} (from {})", self.source)
        }
    }
}

static POLICY: OnceLock<Policy> = OnceLock::new();

/// The source of the policy of a WebAssembly module whose host serves no
/// repository: downloads are off.
const NO_REPOSITORY: &str = "no repository";

/// Whether the configured repository is a directory (or a `file://`
/// URL): the only kind the WebAssembly module, which has no network,
/// reads. Its host serves the directory, fetching each file it is asked
/// for from a mirror.
fn local_repository() -> bool {
    #[cfg(feature = "download")]
    let local =
        configured_repository().is_some_and(|r| !r.contains("://") || r.starts_with("file://"));
    #[cfg(not(feature = "download"))]
    let local = false;
    local
}

/// Whether a value of `RETEX_OFFLINE` turns downloads off: anything but
/// empty, `0`, `false`, `no` and `off` (in any case).
pub fn offline_value(v: &str) -> bool {
    let v = v.trim().to_ascii_lowercase();
    !matches!(v.as_str(), "" | "0" | "false" | "no" | "off")
}

/// Decides whether this run downloads packages: `--offline` and
/// `RETEX_OFFLINE` turn it off, then the configuration file
/// (`packages.download`) decides, else retex asks ([`confirm`]). The
/// compatibility mode downloads as the default mode does.
pub fn decide_policy(offline: bool) -> Policy {
    let setting = crate::config::get("packages.download").map(|v| {
        let file = crate::config::path().map_or_else(String::new, |p| p.display().to_string());
        (v, file)
    });
    let mut p = policy_of(
        cfg!(feature = "download"),
        offline,
        std::env::var("RETEX_OFFLINE").is_ok_and(|v| offline_value(&v)),
        setting,
    );
    if cfg!(target_os = "wasi") && p.enabled && !local_repository() {
        p = Policy {
            enabled: false,
            ask: false,
            source: NO_REPOSITORY.to_owned(),
        };
    }
    if p.ask {
        // Before any pass forks: the answer is shared with them.
        match std::env::var(ANSWER_VAR)
            .ok()
            .filter(|v| !v.is_empty())
            .and_then(|v| Answer::parse(&v))
        {
            Some(a) => remember(matches!(a, Answer::Yes | Answer::Always)),
            None => {
                let _ = answer_cell();
            }
        }
    }
    let _ = POLICY.set(p.clone());
    p
}

/// The policy of a run, from whether retex is built with downloads,
/// `--offline`, `RETEX_OFFLINE`, and `packages.download` with the file
/// that sets it. `auto`, the value that turned downloads on before
/// `ask` existed, is `always`; a value retex does not know is the
/// default, `ask`.
fn policy_of(
    compiled: bool,
    offline: bool,
    env_offline: bool,
    setting: Option<(String, String)>,
) -> Policy {
    let off = |source: &str| Policy {
        enabled: false,
        ask: false,
        source: source.to_owned(),
    };
    if !compiled {
        return off("not compiled in");
    }
    if offline {
        return off("--offline");
    }
    if env_offline {
        return off("RETEX_OFFLINE");
    }
    match setting {
        Some((v, file)) => Policy {
            enabled: v != "never",
            ask: !matches!(v.as_str(), "always" | "auto" | "never"),
            source: file,
        },
        None => Policy {
            enabled: true,
            ask: true,
            source: "default".to_owned(),
        },
    }
}

/// An answer to the download question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Download, in this run.
    Yes,
    /// Do not download, in this run.
    No,
    /// Download, and set `packages.download` to `always`.
    Always,
    /// Do not download, and set `packages.download` to `never`.
    Never,
}

impl Answer {
    /// `yes`, `y` or an empty line; `no`, `n`; `always`, `a`; `never`
    /// (in any case).
    pub fn parse(s: &str) -> Option<Answer> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "y" | "yes" => Some(Answer::Yes),
            "n" | "no" => Some(Answer::No),
            "a" | "always" => Some(Answer::Always),
            "never" => Some(Answer::Never),
            _ => None,
        }
    }
}

/// The variable that gives a restarted `--watch` the answer of the
/// build before (`yes` or `no`).
const ANSWER_VAR: &str = "RETEX_DOWNLOAD_ANSWER";

/// The run's answer: 0 not asked, 1 yes, 2 no. On Unix it is shared with
/// the processes the run forks for its passes (see
/// [`crate::snapshot::shared_byte`]), so that a run asks once.
fn answer_cell() -> &'static AtomicU8 {
    #[cfg(unix)]
    if let Some(c) = crate::snapshot::shared_byte() {
        return c;
    }
    static LOCAL: AtomicU8 = AtomicU8::new(0);
    &LOCAL
}

fn remember(yes: bool) {
    answer_cell().store(if yes { 1 } else { 2 }, Ordering::Relaxed);
}

/// The answer given in this run: `Some(true)` for yes.
fn answered() -> Option<bool> {
    match answer_cell().load(Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Whether the user said no to downloads in this run.
fn declined() -> bool {
    answered() == Some(false)
}

/// The variable and value that give a restarted `--watch` the answer
/// of this run, once there is one.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn answer_env() -> Option<(&'static str, &'static str)> {
    answered().map(|yes| (ANSWER_VAR, if yes { "yes" } else { "no" }))
}

static PROMPT: AtomicBool = AtomicBool::new(false);

/// Lets this run ask on the terminal (see [`may_prompt`]). It is off
/// unless the build turns it on, so that `retex packages`, the language
/// server's builds and the browser never wait for an answer.
pub fn allow_prompt(on: bool) {
    PROMPT.store(on, Ordering::Relaxed);
}

/// Whether a build may ask on the terminal: in the default output mode,
/// with messages for a person (not `--message-format=json`), without an
/// `-interaction` mode that never waits for the terminal (`batchmode`,
/// `nonstopmode`, `scrollmode`), and with stdin and stderr terminals.
pub fn may_prompt(
    friendly: bool,
    json: bool,
    interaction: Option<retex_engine::error::Interaction>,
    terminals: bool,
) -> bool {
    friendly
        && !json
        && matches!(
            interaction,
            None | Some(retex_engine::error::Interaction::ErrorStop)
        )
        && terminals
}

/// What to do about a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Download,
    Skip,
    Ask,
}

/// The decision about a download under `p`, given the run's answer so
/// far and whether the run may ask. With `ask` and no terminal to ask
/// on, retex downloads, as its default did before `ask` existed: scripts,
/// CI and editors that build without a terminal work as before.
fn decide(p: &Policy, answered: Option<bool>, prompt: bool) -> Decision {
    if !p.enabled {
        return Decision::Skip;
    }
    if !p.ask {
        return Decision::Download;
    }
    match answered {
        Some(true) => Decision::Download,
        Some(false) => Decision::Skip,
        None if prompt => Decision::Ask,
        None => Decision::Download,
    }
}

/// Whether to download now, asking once in the run when the policy says
/// so. `context` says what is missing (a line, without `retex: `).
/// `always` and `never` are written to the configuration file.
#[cfg_attr(not(feature = "download"), allow(dead_code))]
fn confirm(context: impl FnOnce() -> String) -> bool {
    confirm_or_system(context, None)
}

/// [`confirm`], when the system's package manager can install what is
/// missing (`system`, its command): that is offered first, and retex's
/// own download is the alternative, which Enter does not choose.
#[cfg_attr(not(feature = "download"), allow(dead_code))]
fn confirm_or_system(context: impl FnOnce() -> String, system: Option<&str>) -> bool {
    match decide(&policy(), answered(), PROMPT.load(Ordering::Relaxed)) {
        Decision::Download => return true,
        Decision::Skip => return false,
        Decision::Ask => {}
    }
    // The progress line is cleared and stays so while the question waits.
    let _hold = crate::progress::hold(false);
    let answer = ask(
        &mut std::io::stdin().lock(),
        &mut std::io::stderr().lock(),
        &context(),
        system,
    );
    let yes = matches!(answer, Some(Answer::Yes | Answer::Always));
    remember(yes);
    let value = match answer {
        Some(Answer::Always) => "always",
        Some(Answer::Never) => "never",
        _ => return yes,
    };
    match crate::config::path() {
        Some(file) => match crate::config::write(&file, "packages.download", Some(value)) {
            Ok(()) => eprintln!(
                "retex: packages.download = \"{value}\" written to {}",
                shown_path(&file)
            ),
            Err(e) => eprintln!(
                "retex: cannot write packages.download to {}: {e}",
                file.display()
            ),
        },
        None => eprintln!(
            "retex: packages.download is not written: no configuration directory (HOME is not set)"
        ),
    }
    yes
}

/// Asks whether to download, after the line `context`: the answer read
/// from `input`, asked for again (three times in all) after a line that
/// is no answer. `None` at the end of the input, which counts as no.
/// With `system`, the command of the system's package manager that
/// installs what is missing, that command comes first, and Enter means
/// no (a TeX Live of the distribution is best completed by it: shared,
/// and updated with it).
fn ask(
    input: &mut impl std::io::BufRead,
    out: &mut impl std::io::Write,
    context: &str,
    system: Option<&str>,
) -> Option<Answer> {
    let _ = writeln!(out, "retex: {context}");
    if let Some(cmd) = system {
        let _ = writeln!(
            out,
            "retex: the system's package manager installs it: `{cmd}`"
        );
    }
    for _ in 0..3 {
        let question = if system.is_some() {
            "retex: or download it for retex only? [yes/no/always/never] (Enter: no) "
        } else {
            "retex: download missing TeX Live packages? [yes/no/always/never] (Enter: yes) "
        };
        let _ = write!(out, "{question}");
        let _ = out.flush();
        let mut line = String::new();
        if matches!(input.read_line(&mut line), Ok(0) | Err(_)) {
            let _ = writeln!(out);
            return None;
        }
        if system.is_some() && line.trim().is_empty() {
            return Some(Answer::No);
        }
        if let Some(a) = Answer::parse(&line) {
            return Some(a);
        }
        let _ = writeln!(
            out,
            "retex: yes and no answer for this run, always and never for later runs too"
        );
    }
    None
}

/// The run's policy (decided with the defaults if not yet).
pub fn policy() -> Policy {
    POLICY
        .get()
        .cloned()
        .unwrap_or_else(|| decide_policy(false))
}

/// retex's tree of the year in use: searched after the system's TeX Live
/// of that year (top-up mode), or the only tree (own-tree mode).
pub fn tree() -> Option<Tree> {
    let s = get()?;
    Some(Tree::new(&crate::texlive_cache(), s.year))
}

/// The font file of the family `name` (fontspec's
/// `\setmainfont{TeX Gyre Pagella}`) in the year's package database, and
/// its package, for downloading the package
/// ([`retex_texlive::Index::font_package`]); `None` without a database
/// or a match.
pub fn font_file(name: &str) -> Option<(String, String)> {
    let found = |index: &retex_texlive::Index| {
        index.font_package(name).map(|h| {
            let file = h.path.rsplit('/').next().unwrap_or(&h.path).to_owned();
            (file, h.package.to_owned())
        })
    };
    #[cfg(feature = "download")]
    {
        let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Some(index)) = st.as_ref().and_then(|s| s.index.as_ref()) {
            return found(index);
        }
    }
    found(&tree()?.index()?)
}

/// The directory of the formats built from retex's own tree of the year,
/// when the run uses it: beside those of the installed TeX Live, so that
/// runs with and without `--tl` do not rebuild each other's.
pub fn format_dir() -> Option<std::path::PathBuf> {
    if bundle_is_root()
        && let Some((b, _)) = crate::bundles::active()
    {
        return Some(crate::cache_dir().join("fmt").join(&b.key));
    }
    let t = own_tree()?;
    Some(crate::cache_dir().join(format!("texlive-{}", t.year())))
}

/// `packages downloaded for TeX Live 2025: DIR (3 packages, 2.1 MB)`,
/// when there are any.
pub fn downloaded_line(tree: &Tree) -> Option<String> {
    let list = tree.installed();
    if list.is_empty() {
        return None;
    }
    let bytes: u64 = list.iter().map(|p| p.bytes).sum();
    Some(format!(
        "packages downloaded for TeX Live {}: {} ({} package{}, {})",
        tree.year(),
        tree.root().display(),
        list.len(),
        if list.len() == 1 { "" } else { "s" },
        human_size(bytes)
    ))
}

/// `1.2 MB`, `45 KB`.
pub fn human_size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else {
        format!("{} KB", bytes.div_ceil(1000))
    }
}

/// The repository packages of `year` come from: `RETEX_REPOSITORY`, else
/// `packages.repository` of the configuration file.
#[cfg(feature = "download")]
pub fn configured_repository() -> Option<String> {
    std::env::var("RETEX_REPOSITORY")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| crate::config::get("packages.repository"))
}

/// The most a run downloads, in bytes (`docs/design/package-download.md`,
/// section 3): probes of names that exist in TeX Live must not fetch
/// without end.
#[cfg(feature = "download")]
const RUN_LIMIT: u64 = 200_000_000;

/// How long downloads stay off after the network did not answer.
#[cfg(feature = "download")]
const PAUSE: std::time::Duration = std::time::Duration::from_secs(600);

/// The file whose modification time says when the network last did not
/// answer: `network-down` beside the trees of the years. Runs in the next [`PAUSE`] do
/// not try to download (an editor that runs retex at each save would
/// otherwise wait for the network's timeouts each time).
#[cfg(feature = "download")]
fn pause_file() -> std::path::PathBuf {
    crate::texlive_cache().join("network-down")
}

/// The time left before downloads are tried again, if they are paused.
#[cfg(feature = "download")]
fn paused() -> Option<std::time::Duration> {
    let since = std::fs::metadata(pause_file())
        .and_then(|m| m.modified())
        .ok()?
        .elapsed()
        .unwrap_or_default();
    PAUSE.checked_sub(since).filter(|d| !d.is_zero())
}

/// Notes the outcome of a fetch: a network that does not answer pauses
/// downloads, anything that reached the repository ends the pause.
#[cfg(feature = "download")]
fn note_network<T>(
    r: Result<T, retex_texlive::tree::Error>,
) -> Result<T, retex_texlive::tree::Error> {
    use retex_texlive::tree::Error;
    let file = pause_file();
    match &r {
        Err(Error::Unreachable(_)) => {
            let _ = file
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&file, b""));
        }
        Err(Error::Fetch(_)) => {}
        _ => {
            let _ = std::fs::remove_file(&file);
        }
    }
    r
}

/// Why downloads are paused: `the network did not answer 2 min ago;
/// retex tries again in 8 min`.
#[cfg(feature = "download")]
fn pause_reason(left: std::time::Duration) -> String {
    let ago = (PAUSE - left).as_secs() / 60;
    let ago = if ago == 0 {
        "less than a minute ago".to_owned()
    } else {
        format!("{ago} min ago")
    };
    format!(
        "the network did not answer {ago}; retex tries again in {} min",
        left.as_secs().div_ceil(60)
    )
}

/// The warning of a run in which downloads are paused.
#[cfg(feature = "download")]
fn paused_warning(left: std::time::Duration, what: &str) -> String {
    format!(
        "{what} is not downloaded: {} (`retex packages install` tries now)",
        pause_reason(left)
    )
}

/// A note for a file that is not found while downloads are paused, or
/// after the user declined them.
pub fn pause_note() -> Option<String> {
    #[cfg(feature = "download")]
    if policy().enabled {
        if declined() {
            return Some("package downloads were declined for this run".to_owned());
        }
        return paused()
            .map(|left| format!("package downloads are paused: {}", pause_reason(left)));
    }
    None
}

/// The state of the download hook in this process.
#[cfg(feature = "download")]
struct State {
    tree: Tree,
    /// The index, once loaded (`Some(None)`: there is none).
    index: Option<Option<retex_texlive::Index>>,
    /// Whether the database was fetched in this run already.
    fetched: bool,
    /// Packages that failed to install in this run.
    failed: std::collections::HashSet<String>,
    downloaded: u64,
    limit_reported: bool,
    pause_reported: bool,
}

#[cfg(feature = "download")]
static STATE: std::sync::Mutex<Option<State>> = std::sync::Mutex::new(None);

/// Tells the user what is downloaded: a line on stderr, or a
/// `package-download` record with `--message-format=json`.
#[cfg(feature = "download")]
fn notice(package: Option<&str>, year: u16, bytes: u64, file: &str, from: &str) {
    if crate::report::config().format == crate::report::Format::Json {
        crate::json::Object::new("package-download")
            .opt_str("package", package)
            .num("year", Some(f64::from(year)))
            .num("bytes", Some(bytes as f64))
            .str("file", file)
            .str("repository", from)
            .emit();
        return;
    }
    // Under the progress line, on a terminal: a first run in own-tree
    // mode downloads dozens of small packages.
    let what = match package {
        Some(p) => format!("{p} ({}) for {file}", human_size(bytes)),
        None => format!("the package database of TeX Live {year}"),
    };
    if crate::progress::downloading(&what, package.is_some(), from) || crate::report::config().quiet
    {
        return;
    }
    let _hold = crate::progress::hold(false);
    // Where from, and how not to, once per run.
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let first = !SAID.swap(true, std::sync::atomic::Ordering::Relaxed);
    match package {
        Some(p) if !first => eprintln!(
            "retex: downloading TeX Live package `{p}` ({}) for {file}",
            human_size(bytes)
        ),
        Some(p) => eprintln!(
            "retex: downloading TeX Live package `{p}` ({}) for {file} from {from}; \
             --offline never downloads packages",
            human_size(bytes)
        ),
        None => eprintln!(
            "retex: downloading the package database of TeX Live {year} from {from}; \
             --offline never downloads packages"
        ),
    }
}

#[cfg(feature = "download")]
fn warn(message: String) {
    let _hold = crate::progress::hold(false);
    crate::report::early(&retex_engine::diag::Diagnostic::new(
        retex_engine::diag::Severity::Warning,
        message,
    ));
}

/// Fetches the package database of `tree`'s year, saying so.
#[cfg(feature = "download")]
pub fn fetch_tlpdb(tree: &Tree) -> Result<retex_texlive::Index, retex_texlive::tree::Error> {
    use retex_texlive::repo::Repository;
    let repos = Repository::for_year(
        tree.year(),
        retex_texlive::DEFAULT_YEAR,
        configured_repository().as_deref(),
    );
    let keys = match std::env::var_os("RETEX_TEXLIVE_KEYRING") {
        Some(p) => std::fs::read(&p)
            .map(|b| retex_texlive::openpgp::parse_keyring(&b))
            .unwrap_or_default(),
        None => retex_texlive::openpgp::texlive_keys(),
    };
    let from = repos.first().map_or("", |r| r.base());
    notice(None, tree.year(), 0, "texlive.tlpdb", from);
    let index = note_network(tree.fetch_tlpdb(&repos, &keys));
    crate::progress::downloaded(None);
    index
}

/// Installs `package` in `tree` from the repository its database came
/// from, saying so.
#[cfg(feature = "download")]
pub fn install(
    tree: &Tree,
    index: &retex_texlive::Index,
    package: &str,
    file: &str,
) -> Result<u64, retex_texlive::tree::Error> {
    use retex_texlive::repo::Repository;
    let base = tree
        .repository()
        .or_else(configured_repository)
        .unwrap_or_else(|| retex_texlive::repo::TLNET.to_owned());
    let repo = Repository::new(&base);
    let size = index.package(package).map_or(0, |p| p.size);
    notice(Some(package), tree.year(), size, file, repo.base());
    // A mirror behind the redirector that is out of step is retried
    // there, from other mirrors.
    let installed = note_network(tree.install(index, package, &repo));
    crate::progress::downloaded(installed.is_ok().then_some(size));
    // Beside an installed TeX Live or a bundle, the download tree's font
    // map has the map lines of the packages installed there (see
    // `downloaded_font_map`).
    if installed.is_ok() && downloads_beside_root() {
        let _ = tree.write_font_map(index);
    }
    installed
}

/// The font map of the packages downloaded beside the run's root tree
/// (an installed TeX Live or a bundle), whose `pdftex.map` has only its
/// own packages' map lines. The map is written again when packages were
/// installed after it (or by a version of retex that wrote none in
/// top-up mode).
pub fn downloaded_font_map() -> Option<String> {
    if !downloads_beside_root() {
        return None;
    }
    let t = tree()?;
    let path = t
        .root()
        .join("texmf-var/fonts/map/pdftex/updmap/pdftex.map");
    let modified = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let installed = modified(&t.root().join("installed.tsv"))?;
    if modified(&path).is_none_or(|m| m < installed)
        && let Some(index) = t.index()
    {
        let _ = t.write_font_map(&index);
    }
    std::fs::read_to_string(path).ok()
}

static TOP_UP: OnceLock<()> = OnceLock::new();

/// Turns on top-up mode for the engines of this process (in both output
/// modes).
pub fn enable_top_up() {
    let _ = TOP_UP.set(());
}

/// Sets the lookup hook of `kpse` that takes files from retex's tree of
/// the year, and downloads their packages when downloads are on (in
/// top-up mode only).
pub fn install_hook(kpse: &mut retex_kpath::Kpathsea) {
    if TOP_UP.get().is_none() {
        return;
    }
    let Some(tree) = tree() else { return };
    #[cfg(feature = "download")]
    {
        let enabled = policy().enabled;
        {
            let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
            if st.is_none() {
                *st = Some(State {
                    tree,
                    index: None,
                    fetched: false,
                    failed: Default::default(),
                    downloaded: 0,
                    limit_reported: false,
                    pause_reported: false,
                });
            }
        }
        kpse.set_miss_hook(Box::new(move |miss| {
            if let Some(f) = crate::bundles::find(miss.dist_path, miss.candidates) {
                return Some(f);
            }
            let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let st = guard.as_mut()?;
            if st.index.is_none() {
                st.index = Some(st.tree.index());
            }
            if matches!(st.index, Some(None)) && enabled && !st.fetched {
                st.fetched = true;
                // Quietly: most misses are probes of optional files; a
                // file the document needs gets a note (`pause_note`).
                if paused().is_some() {
                    return None;
                }
                let year = st.tree.year();
                if !confirm(|| {
                    format!(
                        "{} is not installed; the package database of TeX Live {year} \
                         (a download of about 3 MB) names the package that has it",
                        miss.name
                    )
                }) {
                    return None;
                }
                match fetch_tlpdb(&st.tree) {
                    Ok(i) => st.index = Some(Some(i)),
                    Err(e) => {
                        let why = format!(
                            "cannot download TeX Live {}'s package database: {e}",
                            st.tree.year()
                        );
                        note_failure("", &why);
                        warn(why);
                    }
                }
            }
            let index = st.index.as_ref()?.as_ref()?;
            let hit = index.find(miss.dist_path, miss.candidates)?;
            let file = st.tree.file(&hit.path);
            if file.is_file() {
                return Some(file);
            }
            if !enabled || st.failed.contains(hit.package) {
                return None;
            }
            let package = hit.package.to_owned();
            let name = hit.path.rsplit('/').next().unwrap_or(miss.name).to_owned();
            if let Some(left) = paused() {
                if !st.pause_reported {
                    st.pause_reported = true;
                    warn(paused_warning(
                        left,
                        &format!("TeX Live package `{package}` (for {name})"),
                    ));
                }
                return None;
            }
            if st.downloaded >= RUN_LIMIT {
                note_failure(
                    &package,
                    &format!(
                        "retex downloaded {} of TeX Live packages in this run, its limit",
                        human_size(st.downloaded)
                    ),
                );
                if !st.limit_reported {
                    st.limit_reported = true;
                    warn(format!(
                        "retex downloaded {} of TeX Live packages in this run, its limit; \
                         `{package}` (for {name}) and later ones are not downloaded \
                         (`retex packages install {package}` installs it)",
                        human_size(st.downloaded)
                    ));
                }
                return None;
            }
            // A TeX Live of the distribution: its package manager first.
            let system = retex_texlive::System::detect(
                get().and_then(|s| s.tree.as_deref()),
                retex_texlive::system::os_release().as_deref(),
            );
            let by_system = match system {
                retex_texlive::System::Debian
                | retex_texlive::System::Fedora
                | retex_texlive::System::Arch => system
                    .install(&name, &package, hit.collection)
                    .map(|(cmd, _)| cmd),
                _ => None,
            };
            if !confirm_or_system(
                || {
                    let size = index
                        .package(&package)
                        .map_or(String::new(), |p| format!(" ({})", human_size(p.size)));
                    format!(
                        "{name} is in the TeX Live package `{package}`{size}, which is not installed"
                    )
                },
                by_system.as_deref(),
            ) {
                return None;
            }
            match install(&st.tree, index, &package, &name) {
                Ok(n) => {
                    st.downloaded += n;
                    if file.is_file() {
                        return Some(file);
                    }
                    let why = format!(
                        "TeX Live package `{package}` is installed in {}, but has no {}",
                        st.tree.root().display(),
                        file.display()
                    );
                    note_failure(&package, &why);
                    warn(why);
                    st.failed.insert(package);
                    None
                }
                Err(e) => {
                    note_failure(&package, &e.to_string());
                    warn(format!("cannot install TeX Live package `{package}`: {e}"));
                    st.failed.insert(package);
                    None
                }
            }
        }));
    }
    #[cfg(not(feature = "download"))]
    {
        // Packages installed by a retex with downloads are still found.
        let mut index: Option<Option<retex_texlive::Index>> = None;
        kpse.set_miss_hook(Box::new(move |miss| {
            if let Some(f) = crate::bundles::find(miss.dist_path, miss.candidates) {
                return Some(f);
            }
            let index = index.get_or_insert_with(|| tree.index()).as_ref()?;
            let hit = index.find(miss.dist_path, miss.candidates)?;
            let file = tree.file(&hit.path);
            file.is_file().then_some(file)
        }));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn offline_values() {
        for v in ["1", "true", "yes", "on", "TRUE"] {
            assert!(super::offline_value(v), "{v}");
        }
        for v in ["", "0", "false", "No", "off"] {
            assert!(!super::offline_value(v), "{v}");
        }
    }

    use super::{Answer, Decision, Policy, ask, decide, may_prompt, policy_of};
    use retex_engine::error::Interaction;

    fn setting(v: &str) -> Option<(String, String)> {
        Some((v.to_owned(), "/home/u/.config/retex/retex.toml".to_owned()))
    }

    #[test]
    fn policies() {
        let p = policy_of(true, false, false, None);
        assert!(p.enabled && p.ask);
        assert_eq!(p.describe(), "ask (default)");
        for (v, enabled, asks, shown) in [
            ("ask", true, true, "ask"),
            ("always", true, false, "on"),
            // retex before `ask`.
            ("auto", true, false, "on"),
            ("never", false, false, "off"),
            // Unknown: the default.
            ("sometimes", true, true, "ask"),
        ] {
            let p = policy_of(true, false, false, setting(v));
            assert_eq!((p.enabled, p.ask), (enabled, asks), "{v}");
            assert_eq!(
                p.describe(),
                format!("{shown} (from /home/u/.config/retex/retex.toml)")
            );
        }
        // The option and the variable win over the setting.
        let p = policy_of(true, true, true, setting("always"));
        assert!(!p.enabled);
        assert_eq!(p.describe(), "off (from --offline)");
        let p = policy_of(true, false, true, setting("always"));
        assert_eq!(p.describe(), "off (from RETEX_OFFLINE)");
        assert_eq!(
            policy_of(false, false, false, setting("always")).describe(),
            "not compiled in"
        );
    }

    #[test]
    fn decisions() {
        let asks = policy_of(true, false, false, None);
        // Not asked yet: asks on a terminal, downloads without one.
        assert_eq!(decide(&asks, None, true), Decision::Ask);
        assert_eq!(decide(&asks, None, false), Decision::Download);
        // Asked: the answer holds for the rest of the run.
        for prompt in [true, false] {
            assert_eq!(decide(&asks, Some(true), prompt), Decision::Download);
            assert_eq!(decide(&asks, Some(false), prompt), Decision::Skip);
        }
        let always = policy_of(true, false, false, setting("always"));
        assert_eq!(decide(&always, None, true), Decision::Download);
        let never = policy_of(true, false, false, setting("never"));
        assert_eq!(decide(&never, None, true), Decision::Skip);
        let off = Policy {
            enabled: false,
            ask: false,
            source: "--offline".to_owned(),
        };
        assert_eq!(decide(&off, Some(true), true), Decision::Skip);
    }

    #[test]
    fn prompting() {
        assert!(may_prompt(true, false, None, true));
        assert!(may_prompt(true, false, Some(Interaction::ErrorStop), true));
        assert!(!may_prompt(true, false, None, false));
        assert!(!may_prompt(false, false, None, true));
        assert!(!may_prompt(true, true, None, true));
        for i in [
            Interaction::Batch,
            Interaction::NonStop,
            Interaction::Scroll,
        ] {
            assert!(!may_prompt(true, false, Some(i), true), "{i:?}");
        }
    }

    #[test]
    fn answers() {
        for (s, a) in [
            ("\n", Answer::Yes),
            ("y\n", Answer::Yes),
            (" YES \n", Answer::Yes),
            ("n\n", Answer::No),
            ("no", Answer::No),
            ("a\n", Answer::Always),
            ("Always\n", Answer::Always),
            ("never\n", Answer::Never),
        ] {
            assert_eq!(Answer::parse(s), Some(a), "{s:?}");
        }
        assert_eq!(Answer::parse("v"), None);
        assert_eq!(Answer::parse("maybe"), None);
    }

    #[test]
    fn asking() {
        let run = |input: &str| {
            let mut out = Vec::new();
            let a = ask(&mut input.as_bytes(), &mut out, "x.sty is missing", None);
            (a, String::from_utf8(out).unwrap())
        };
        let q = "retex: download missing TeX Live packages? [yes/no/always/never] (Enter: yes) ";
        let (a, out) = run("never\n");
        assert_eq!(a, Some(Answer::Never));
        assert_eq!(out, format!("retex: x.sty is missing\n{q}"));
        // Asked again after a line that is no answer.
        let (a, out) = run("maybe\nalways\n");
        assert_eq!(a, Some(Answer::Always));
        assert_eq!(out.matches(q).count(), 2, "{out}");
        // Three times at most; the end of the input is no answer.
        assert_eq!(run("1\n2\n3\nyes\n").0, None);
        assert_eq!(run("").0, None);
        assert_eq!(run("\n").0, Some(Answer::Yes));
        // With the system's command: offered first, Enter is no.
        let mut out = Vec::new();
        let a = ask(
            &mut "\n".as_bytes(),
            &mut out,
            "x.sty is in the TeX Live package `x`",
            Some("sudo apt install texlive-latex-extra"),
        );
        assert_eq!(a, Some(Answer::No));
        let out = String::from_utf8(out).unwrap();
        assert!(
            out.contains("installs it: `sudo apt install texlive-latex-extra`\nretex: or download it for retex only? [yes/no/always/never] (Enter: no) "),
            "{out}"
        );
        let mut out = Vec::new();
        let a = ask(
            &mut "yes\n".as_bytes(),
            &mut out,
            "x",
            Some("sudo dnf install 'tex(x.sty)'"),
        );
        assert_eq!(a, Some(Answer::Yes));
    }
}
