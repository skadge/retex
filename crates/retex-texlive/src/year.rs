//! The TeX Live year of a run, chosen once, first match wins
//! (`docs/design/package-download.md`, section 5):
//!
//! 1. `--tl=YEAR` on the command line, else `RETEX_TL=YEAR` in the
//!    environment, else `texlive.year` in the user's configuration file;
//! 2. the installed TeX Live's year: the `release-texlive.txt` file in
//!    the root of the TeX Live that kpathsea finds (`TEXMFROOT`), or,
//!    when a tree has no such file, the year of the LaTeX kernel's
//!    release date in that tree's `latex.ltx`;
//! 3. [`DEFAULT_YEAR`], when no TeX Live is installed.
//!
//! Without an installed TeX Live, or for a requested year other than the
//! installed one, the run uses retex's own tree of the year
//! ([`Selection::tree`] is `None`, [`Selection::own`] names the tree).

use std::path::{Path, PathBuf};

/// The year used when no TeX Live is installed: the latest TeX Live
/// release. Bumped when TeX Live releases a new year (`RELEASING.md`).
pub const DEFAULT_YEAR: u16 = 2026;

/// The oldest TeX Live year retex is tested with. An installed TeX Live
/// that is older is used anyway, with a warning.
pub const OLDEST_SUPPORTED_YEAR: u16 = 2025;

/// The first TeX Live, which `--tl` accepts no year before.
const FIRST_YEAR: u16 = 1996;

/// Why a year was chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// `--tl` on the command line.
    Flag,
    /// `RETEX_TL` in the environment.
    Env,
    /// The option of the program that embeds retex (`Retex::texlive`).
    Program,
    /// `texlive.year` in the configuration file at this path.
    Config(PathBuf),
    /// The `release-texlive.txt` file at this path.
    ReleaseFile(PathBuf),
    /// The release date of the LaTeX kernel, `date`, in the file
    /// `latex.ltx` of the tree at `root` (which has no
    /// `release-texlive.txt`).
    KernelDate {
        /// The tree's root.
        root: PathBuf,
        /// The kernel's date, as `\fmtversion` gives it (`2025-11-01`).
        date: String,
    },
    /// No TeX Live is installed: [`DEFAULT_YEAR`].
    Default,
    /// No TeX Live is installed: the year of the bundle of TeX Live
    /// packages named (`retex-core-2026`).
    Bundle(String),
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reason::Flag => f.write_str("from --tl"),
            Reason::Env => f.write_str("from RETEX_TL"),
            Reason::Program => f.write_str("from the embedding program's option"),
            Reason::Config(p) => write!(f, "from texlive.year in {}", p.display()),
            Reason::ReleaseFile(p) => write!(f, "from {}", p.display()),
            Reason::KernelDate { root, .. } => write!(
                f,
                "from the LaTeX kernel of {} (no release-texlive.txt)",
                root.display()
            ),
            Reason::Default => f.write_str("no TeX Live installed"),
            Reason::Bundle(b) => write!(f, "no TeX Live installed: the year of {b}"),
        }
    }
}

/// The TeX Live that kpathsea finds, and how its year is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Its year.
    pub year: u16,
    /// Its root (`TEXMFROOT`).
    pub root: PathBuf,
    /// Where the year comes from: [`Reason::ReleaseFile`] or
    /// [`Reason::KernelDate`].
    pub source: Reason,
}

/// A year asked for with `--tl`, `RETEX_TL` or `texlive.year`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The year.
    pub year: u16,
    /// Where it comes from: [`Reason::Flag`], [`Reason::Env`] or
    /// [`Reason::Config`].
    pub source: Reason,
}

impl Request {
    /// The request of a run: `flag` (the value of `--tl`) wins over `env`
    /// (the value of `RETEX_TL`), which wins over `config` (the value of
    /// `texlive.year` and the file it is in); empty values count as unset.
    pub fn from_sources(
        flag: Option<&str>,
        env: Option<&str>,
        config: Option<(&str, &Path)>,
    ) -> Result<Option<Request>, Error> {
        fn given(v: Option<&str>) -> Option<&str> {
            v.map(str::trim).filter(|v| !v.is_empty())
        }
        let (value, source, source_name) = if let Some(v) = flag {
            (v, Reason::Flag, "--tl")
        } else if let Some(v) = given(env) {
            (v, Reason::Env, "RETEX_TL")
        } else if let Some((v, path)) = config.and_then(|(v, p)| given(Some(v)).map(|v| (v, p))) {
            (v, Reason::Config(path.to_owned()), "texlive.year")
        } else {
            return Ok(None);
        };
        parse_year(value)
            .map(|year| Some(Request { year, source }))
            .map_err(|value| Error::BadYear { source_name, value })
    }
}

/// Why no year could be selected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// `--tl`, `RETEX_TL` or `texlive.year` is not a year.
    #[error("{source_name} takes a TeX Live year such as {DEFAULT_YEAR}, not {value:?}")]
    BadYear {
        /// `--tl`, `RETEX_TL` or `texlive.year`.
        source_name: &'static str,
        /// The value given.
        value: String,
    },
}

/// The TeX Live of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    /// The year.
    pub year: u16,
    /// The installed TeX Live's root, when it is the tree used; `None`
    /// when the run uses retex's own tree of the year.
    pub tree: Option<PathBuf>,
    /// retex's own tree of the year, when it is the tree used (set by
    /// the program, which knows where its trees are).
    pub own: Option<PathBuf>,
    /// The tree of the bundle of TeX Live packages used, once extracted
    /// (set by the program): the run's tree when [`Selection::tree`] is
    /// `None`, else searched after the installed TeX Live.
    pub bundle: Option<PathBuf>,
    /// Why this year.
    pub reason: Reason,
    /// The installed TeX Live, if there is one.
    pub installed: Option<Installed>,
}

impl Selection {
    /// Chooses the year from what was asked for and what is installed.
    pub fn choose(request: Option<Request>, installed: Option<Installed>) -> Result<Self, Error> {
        match (request, installed) {
            (Some(r), Some(i)) if r.year == i.year => Ok(Selection {
                year: r.year,
                tree: Some(i.root.clone()),
                own: None,
                bundle: None,
                reason: r.source,
                installed: Some(i),
            }),
            (Some(r), installed) => Ok(Selection {
                year: r.year,
                tree: None,
                own: None,
                bundle: None,
                reason: r.source,
                installed,
            }),
            (None, Some(i)) => Ok(Selection {
                year: i.year,
                tree: Some(i.root.clone()),
                own: None,
                bundle: None,
                reason: i.source.clone(),
                installed: Some(i),
            }),
            (None, None) => Ok(Selection {
                year: DEFAULT_YEAR,
                tree: None,
                own: None,
                bundle: None,
                reason: Reason::Default,
                installed: None,
            }),
        }
    }

    /// Chooses the year as [`Selection::choose`] does, with `bundles` the
    /// years and names of the bundles found, in their order of
    /// precedence (`docs/design/bundles.md`, section 7). Returns the
    /// selection and the index of the bundle used, if any:
    ///
    /// * with an installed TeX Live of the run's year, the first bundle
    ///   of that year, searched after it;
    /// * without an installed TeX Live of the year asked for, the first
    ///   bundle of that year, as the run's tree;
    /// * with nothing installed and no year asked for, the first bundle,
    ///   whose year becomes the run's.
    ///
    /// Otherwise no bundle, and the run uses retex's own tree as
    /// without bundles.
    pub fn choose_with_bundles(
        request: Option<Request>,
        installed: Option<Installed>,
        bundles: &[(u16, String)],
    ) -> Result<(Self, Option<usize>), Error> {
        if request.is_none()
            && installed.is_none()
            && let Some((year, name)) = bundles.first()
        {
            return Ok((
                Selection {
                    year: *year,
                    tree: None,
                    own: None,
                    bundle: None,
                    reason: Reason::Bundle(name.clone()),
                    installed: None,
                },
                Some(0),
            ));
        }
        let s = Selection::choose(request, installed)?;
        let used = bundles.iter().position(|(y, _)| *y == s.year);
        Ok((s, used))
    }

    /// The warnings a run gives once about this choice, also without
    /// `--verbose`: a TeX Live older than [`OLDEST_SUPPORTED_YEAR`], a
    /// year guessed from the LaTeX kernel, and an installed TeX Live
    /// that is not used because another year was asked for.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(i) = &self.installed
            && self.tree.is_none()
        {
            out.push(format!(
                "the installed TeX Live {} ({}) is not used: TeX Live {} ({}) comes from {}",
                i.year,
                i.root.display(),
                self.year,
                self.reason,
                if self.bundle.is_some() {
                    "retex's bundle of TeX Live packages"
                } else {
                    "retex's own tree"
                }
            ));
            return out;
        }
        if let Some(i) = &self.installed {
            if i.year < OLDEST_SUPPORTED_YEAR {
                out.push(format!(
                    "TeX Live {} ({}) is older than the TeX Live years retex is tested with \
                     ({OLDEST_SUPPORTED_YEAR} and later): it is used, but documents may not \
                     typeset as with its lualatex",
                    i.year,
                    i.root.display()
                ));
            }
            if let Reason::KernelDate { root, date } = &i.source {
                out.push(format!(
                    "{} has no release-texlive.txt: TeX Live {} is assumed from the date of its \
                     LaTeX kernel ({date})",
                    root.display(),
                    i.year
                ));
            }
        }
        out
    }
}

impl std::fmt::Display for Selection {
    /// `TeX Live 2025: /usr/share/texlive (from
    /// /usr/share/texlive/release-texlive.txt)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let (None, Some(b)) = (&self.tree, &self.bundle) {
            return write!(
                f,
                "TeX Live {}: {} ({}; retex's bundle of TeX Live packages)",
                self.year,
                b.display(),
                self.reason
            );
        }
        match (&self.tree, &self.own) {
            (Some(t), _) => write!(
                f,
                "TeX Live {}: {} ({})",
                self.year,
                t.display(),
                self.reason
            ),
            (None, Some(o)) => write!(
                f,
                "TeX Live {}: {} ({}: retex's own tree)",
                self.year,
                o.display(),
                self.reason
            ),
            (None, None) => write!(f, "TeX Live {} ({})", self.year, self.reason),
        }
    }
}

/// A year as `--tl` takes it: four digits, from 1996 (the first TeX
/// Live) on. The error is the value.
pub fn parse_year(s: &str) -> Result<u16, String> {
    let t = s.trim();
    match t.parse::<u16>() {
        Ok(y) if t.len() == 4 && y >= FIRST_YEAR => Ok(y),
        _ => Err(s.to_owned()),
    }
}

/// The year in the first line of `release-texlive.txt`: `TeX Live
/// (https://tug.org/texlive) version 2025`.
pub fn parse_release(text: &str) -> Option<u16> {
    let (_, y) = text.lines().next()?.rsplit_once("version ")?;
    parse_year(y).ok()
}

/// The LaTeX kernel's date in `latex.ltx`: the group after
/// `\edef\fmtversion` (`{2025-11-01}`).
pub fn kernel_date(latex_ltx: &str) -> Option<String> {
    let i = latex_ltx.find("\\edef\\fmtversion")?;
    let (_, rest) = latex_ltx[i..].split_once('{')?;
    let (date, _) = rest.split_once('}')?;
    let date = date.trim();
    let year: u16 = date.get(..4)?.parse().ok()?;
    (year >= FIRST_YEAR && date.as_bytes().get(4) == Some(&b'-')).then(|| date.to_owned())
}

/// The TeX Live year of a kernel released on `date`. LaTeX releases come
/// in June and November; distributions take TeX Live from its network
/// repository at the start of the next year, before the next TeX Live
/// (Debian's TeX Live 2025 has the kernel of 2025-11-01), so the kernel's
/// year is the TeX Live's.
pub fn kernel_year(date: &str) -> Option<u16> {
    date.get(..4)?.parse().ok()
}

/// Finds the installed TeX Live: its root is `root` (`TEXMFROOT`), and
/// `latex_ltx` finds the kernel when the root has no
/// `release-texlive.txt`. `None` when neither gives a year.
pub fn installed_from(
    root: Option<&Path>,
    latex_ltx: impl FnOnce() -> Option<PathBuf>,
) -> Option<Installed> {
    if let Some(root) = root {
        let file = root.join("release-texlive.txt");
        if let Some(year) = std::fs::read_to_string(&file)
            .ok()
            .as_deref()
            .and_then(parse_release)
        {
            return Some(Installed {
                year,
                root: root.to_path_buf(),
                source: Reason::ReleaseFile(file),
            });
        }
    }
    let ltx = latex_ltx()?;
    let text = std::fs::read(&ltx).ok()?;
    let date = kernel_date(&String::from_utf8_lossy(&text))?;
    let year = kernel_year(&date)?;
    // Without TEXMFROOT, the tree is the directory holding `texmf-dist`.
    let root = root.map(Path::to_path_buf).unwrap_or_else(|| {
        ltx.ancestors()
            .find(|a| a.file_name().is_some_and(|n| n == "texmf-dist"))
            .and_then(Path::parent)
            .or_else(|| ltx.parent())
            .map(Path::to_path_buf)
            .unwrap_or_default()
    });
    Some(Installed {
        year,
        root: root.clone(),
        source: Reason::KernelDate { root, date },
    })
}

/// Finds the installed TeX Live through kpathsea.
pub fn installed(kpse: &mut retex_kpath::Kpathsea) -> Option<Installed> {
    let root = kpse
        .var_value("TEXMFROOT")
        .filter(|r| !r.is_empty())
        .map(PathBuf::from);
    installed_from(root.as_deref(), || {
        kpse.find_file("latex.ltx", retex_kpath::FileFormat::Tex)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(year: u16) -> Installed {
        Installed {
            year,
            root: "/usr/share/texlive".into(),
            source: Reason::ReleaseFile("/usr/share/texlive/release-texlive.txt".into()),
        }
    }

    #[test]
    fn bundles() {
        let b = |y: u16| (y, format!("retex-core-{y}"));
        let req = |year| {
            Some(Request {
                year,
                source: Reason::Flag,
            })
        };
        // A system TeX Live of the bundle's year: searched after it.
        let (s, i) = Selection::choose_with_bundles(None, Some(inst(2026)), &[b(2026)]).unwrap();
        assert_eq!((s.year, s.tree.is_some(), i), (2026, true, Some(0)));
        // Of another year: unused.
        let (s, i) = Selection::choose_with_bundles(None, Some(inst(2025)), &[b(2026)]).unwrap();
        assert_eq!((s.year, s.tree.is_some(), i), (2025, true, None));
        // No system TeX Live: the first bundle's year.
        let (s, i) = Selection::choose_with_bundles(None, None, &[b(2025), b(2026)]).unwrap();
        assert_eq!((s.year, i), (2025, Some(0)));
        assert_eq!(s.reason, Reason::Bundle("retex-core-2025".into()));
        assert_eq!(
            s.reason.to_string(),
            "no TeX Live installed: the year of retex-core-2025"
        );
        // --tl of the bundle's year, beside a system TeX Live of another.
        let (s, i) =
            Selection::choose_with_bundles(req(2026), Some(inst(2025)), &[b(2025), b(2026)])
                .unwrap();
        assert_eq!((s.year, s.tree.is_none(), i), (2026, true, Some(1)));
        // --tl of a year without a bundle: retex's own tree.
        let (s, i) = Selection::choose_with_bundles(req(2024), None, &[b(2026)]).unwrap();
        assert_eq!((s.year, s.tree.is_none(), i), (2024, true, None));
        // No bundle: as before.
        let (s, i) = Selection::choose_with_bundles(None, None, &[]).unwrap();
        assert_eq!(
            (s.year, &s.reason, i),
            (DEFAULT_YEAR, &Reason::Default, None)
        );
        let mut s = s;
        s.bundle = Some("/c/bundle/0123".into());
        s.reason = Reason::Bundle("retex-core-2026".into());
        assert_eq!(
            s.to_string(),
            "TeX Live 2026: /c/bundle/0123 (no TeX Live installed: the year of \
             retex-core-2026; retex's bundle of TeX Live packages)"
        );
    }

    #[test]
    fn years() {
        assert_eq!(parse_year("2026"), Ok(2026));
        assert_eq!(parse_year(" 2025 "), Ok(2025));
        assert!(parse_year("26").is_err());
        assert!(parse_year("1995").is_err());
        assert!(parse_year("20260").is_err());
        assert!(parse_year("latest").is_err());
    }

    #[test]
    fn release_file() {
        assert_eq!(
            parse_release("TeX Live (https://tug.org/texlive) version 2025\n\nThis file"),
            Some(2025)
        );
        assert_eq!(parse_release("something else"), None);
    }

    #[test]
    fn kernel() {
        let ltx = "%\n\\edef\\fmtversion\n   {2026-06-01}\n\\def\\x{}";
        assert_eq!(kernel_date(ltx).as_deref(), Some("2026-06-01"));
        assert_eq!(kernel_year("2025-11-01"), Some(2025));
        assert_eq!(kernel_date("\\edef\\fmtversion{\\x}"), None);
    }

    #[test]
    fn flag_wins_over_env() {
        let r = Request::from_sources(Some("2025"), Some("2026"), None).unwrap();
        assert_eq!(
            r,
            Some(Request {
                year: 2025,
                source: Reason::Flag,
            })
        );
        let r = Request::from_sources(None, Some("2026"), None).unwrap();
        assert_eq!(
            r,
            Some(Request {
                year: 2026,
                source: Reason::Env,
            })
        );
        assert_eq!(Request::from_sources(None, Some(""), None), Ok(None));
        let e = Request::from_sources(None, Some("new"), None).unwrap_err();
        assert_eq!(
            e.to_string(),
            "RETEX_TL takes a TeX Live year such as 2026, not \"new\""
        );
    }

    #[test]
    fn config_comes_last() {
        let file = Path::new("/home/u/.config/retex/retex.toml");
        let cfg = Some(("2026", file));
        let r = Request::from_sources(None, None, cfg).unwrap().unwrap();
        assert_eq!(r.source, Reason::Config(file.to_owned()));
        assert_eq!(r.year, 2026);
        let r = Request::from_sources(None, Some("2025"), cfg)
            .unwrap()
            .unwrap();
        assert_eq!(r.source, Reason::Env);
        let r = Request::from_sources(Some("2025"), None, cfg)
            .unwrap()
            .unwrap();
        assert_eq!(r.source, Reason::Flag);
        let s = Selection::choose(
            Request::from_sources(None, None, Some(("2025", file))).unwrap(),
            Some(inst(2025)),
        )
        .unwrap();
        assert_eq!(
            s.to_string(),
            "TeX Live 2025: /usr/share/texlive (from texlive.year in /home/u/.config/retex/retex.toml)"
        );
        let e = Request::from_sources(None, None, Some(("x", file))).unwrap_err();
        assert_eq!(
            e.to_string(),
            "texlive.year takes a TeX Live year such as 2026, not \"x\""
        );
    }

    #[test]
    fn choose() {
        let s = Selection::choose(None, Some(inst(2025))).unwrap();
        assert_eq!(
            s.to_string(),
            "TeX Live 2025: /usr/share/texlive (from /usr/share/texlive/release-texlive.txt)"
        );
        assert!(s.warnings().is_empty());
        let s = Selection::choose(
            Some(Request {
                year: 2025,
                source: Reason::Flag,
            }),
            Some(inst(2025)),
        )
        .unwrap();
        assert_eq!(s.reason, Reason::Flag);
        assert_eq!(
            s.to_string(),
            "TeX Live 2025: /usr/share/texlive (from --tl)"
        );
        let mut s = Selection::choose(None, None).unwrap();
        assert_eq!(s.to_string(), "TeX Live 2026 (no TeX Live installed)");
        s.own = Some("/c/texlive/2026".into());
        assert_eq!(
            s.to_string(),
            "TeX Live 2026: /c/texlive/2026 (no TeX Live installed: retex's own tree)"
        );
        // Another year than the installed one: retex's own tree.
        let mut s = Selection::choose(
            Some(Request {
                year: 2026,
                source: Reason::Env,
            }),
            Some(inst(2025)),
        )
        .unwrap();
        assert_eq!((s.year, s.tree.as_ref()), (2026, None));
        s.own = Some("/c/texlive/2026".into());
        assert_eq!(
            s.to_string(),
            "TeX Live 2026: /c/texlive/2026 (from RETEX_TL: retex's own tree)"
        );
        assert_eq!(
            s.warnings(),
            [
                "the installed TeX Live 2025 (/usr/share/texlive) is not used: TeX Live 2026 \
              (from RETEX_TL) comes from retex's own tree"
            ]
        );
        let s = Selection::choose(
            Some(Request {
                year: 2026,
                source: Reason::Flag,
            }),
            None,
        )
        .unwrap();
        assert_eq!((s.year, s.reason), (2026, Reason::Flag));
    }

    #[test]
    fn old_year_warns() {
        let s = Selection::choose(None, Some(inst(2022))).unwrap();
        let w = s.warnings();
        assert_eq!(w.len(), 1);
        assert!(w[0].starts_with("TeX Live 2022 (/usr/share/texlive) is older"));
    }

    #[test]
    fn tree_without_release_file() {
        let dir = std::env::temp_dir().join(format!("retex-texlive-year-{}", std::process::id()));
        let base = dir.join("texmf-dist/tex/latex/base");
        std::fs::create_dir_all(&base).unwrap();
        let ltx = base.join("latex.ltx");
        std::fs::write(&ltx, "\\edef\\fmtversion\n   {2025-11-01}\n").unwrap();
        let i = installed_from(Some(&dir), || Some(ltx.clone())).unwrap();
        assert_eq!(i.year, 2025);
        assert_eq!(
            i.source,
            Reason::KernelDate {
                root: dir.clone(),
                date: "2025-11-01".into()
            }
        );
        let s = Selection::choose(None, Some(i)).unwrap();
        assert!(s.to_string().ends_with("(no release-texlive.txt))"));
        assert_eq!(s.warnings().len(), 1);
        // Without TEXMFROOT, the tree is the directory above texmf-dist.
        let i = installed_from(None, || Some(ltx.clone())).unwrap();
        assert_eq!(i.root, dir);
        // With the file, its year wins.
        std::fs::write(
            dir.join("release-texlive.txt"),
            "TeX Live (https://tug.org/texlive) version 2026\n",
        )
        .unwrap();
        let i = installed_from(Some(&dir), || None).unwrap();
        assert_eq!(i.year, 2026);
        assert_eq!(
            i.source,
            Reason::ReleaseFile(dir.join("release-texlive.txt"))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
