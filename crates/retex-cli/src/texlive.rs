//! The TeX Live of a run: its year, tree and the reason for them
//! (`retex_texlive::year`), chosen once at the start of the program and
//! reported by `--version`, `--verbose`, the log's header and the JSON
//! `finished` record; and what TeX Live's package database says about a
//! file that is missing ([`missing_file`]).

use std::sync::OnceLock;

use retex_texlive::year::{self, Request, Selection};

use crate::cmdline::Args;

static SELECTION: OnceLock<Selection> = OnceLock::new();

/// The year asked for: `--tl`, else `RETEX_TL`.
pub fn request(args: &Args) -> Result<Option<Request>, year::Error> {
    let env = std::env::var("RETEX_TL").ok();
    Request::from_sources(args.tl.as_deref(), env.as_deref())
}

/// A kpathsea for questions about the installation (the program's own
/// name and `-cnf-line`s are not needed for those).
pub fn kpathsea() -> Option<retex_kpath::Kpathsea> {
    let mut kopts = retex_kpath::Options::lualatex();
    kopts.cache_dir = Some(crate::cache_dir().join("kpse"));
    retex_kpath::Kpathsea::new(kopts).ok()
}

/// Chooses the TeX Live of the run from `request` and the installed
/// TeX Live.
pub fn select(request: Option<Request>) -> Result<Selection, year::Error> {
    let installed = kpathsea().and_then(|mut k| year::installed(&mut k));
    Selection::choose(request, installed)
}

/// Records the run's choice.
pub fn set(s: Selection) {
    let _ = SELECTION.set(s);
}

/// The run's choice, once made.
pub fn get() -> Option<&'static Selection> {
    SELECTION.get()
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

/// The repository database of `year`, when retex has one:
/// `<cache>/texlive/<year>/tlpdb/texlive.tlpdb` (the network
/// repository's, which lists every package of the year).
fn repository_tlpdb(year: u16) -> std::path::PathBuf {
    crate::texlive_cache()
        .join(year.to_string())
        .join("tlpdb/texlive.tlpdb")
}

/// Looks `name` (a file `\input` or `\usepackage` asked for) up in TeX
/// Live's package database: the repository's, which lists every
/// package of the year, else the installed TeX Live's
/// (`tlpkg/texlive.tlpdb`), which lists the installed packages only.
pub fn missing_file(name: &str) -> Missing {
    use retex_texlive::tlpdb::{Index, relative_search_path};
    let Some(sel) = get().cloned().or_else(|| select(None).ok()) else {
        return Missing::Unknown;
    };
    let Some(mut k) = kpathsea() else {
        return Missing::Unknown;
    };
    let format = retex_kpath::FileFormat::Tex;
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
    if let Some(index) = REPOSITORY.get_or_init(|| read(&repository_tlpdb(year)))
        && index.release().is_none_or(|r| r == year)
    {
        let Some(hit) = index.find(&path, &names) else {
            return Missing::NotInTexLive(format!(
                "no package of TeX Live {year} has a file {name}"
            ));
        };
        let file = hit.path.rsplit('/').next().unwrap_or(file);
        let notes = vec![format!(
            "{file} is in the TeX Live package `{}`",
            hit.package
        )];
        let help = match system.install(file, hit.package, hit.collection) {
            Some((cmd, Some(remark))) => {
                vec![format!("install it: `{cmd}` ({remark})")]
            }
            Some((cmd, None)) => vec![format!("install it: `{cmd}`")],
            None => vec![format!(
                "install the TeX Live package `{}` with the system's package manager",
                hit.package
            )],
        };
        return Missing::Package { notes, help };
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
