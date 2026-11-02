//! The TeX Live of a run: its year, tree and the reason for them
//! (`retex_texlive::year`), chosen once at the start of the program and
//! reported by `--version`, `--verbose`, the log's header and the JSON
//! `finished` record.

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
