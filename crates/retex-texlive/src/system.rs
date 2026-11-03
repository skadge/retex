//! What a user can install to get a TeX Live package, by the system's
//! own means (`docs/design/package-download.md`, section 6). retex
//! only says it; it never runs a package manager.
//!
//! * Debian and Ubuntu package TeX Live by collection: `texlive-pictures`
//!   holds `collection-pictures`, with a few exceptions
//!   ([`debian_package`]). Debian moves some packages between its binary
//!   packages, so the advice says "probably" and names `apt-file`.
//! * Fedora has one package per TeX Live package, and every file is
//!   provided as `tex(<file>)`.
//! * Arch packages TeX Live by collection, named after it
//!   (`texlive-pictures`, `texlive-latexextra`).
//! * A TeX Live installed by TUG's installer (MacTeX and BasicTeX
//!   included) has `tlpkg/texlive.tlpdb` and `tlmgr`.

use std::path::Path;

/// How packages are installed on this system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    /// Debian, Ubuntu and their derivatives: `apt`.
    Debian,
    /// Fedora and Red Hat systems: `dnf`.
    Fedora,
    /// Arch Linux and its derivatives: `pacman`.
    Arch,
    /// TeX Live's own installation: `tlmgr`, with `sudo` if the tree
    /// belongs to root.
    TexLive {
        /// Whether `tlmgr` needs `sudo`.
        sudo: bool,
    },
    /// Something else: only the TeX Live package is named.
    Other,
}

impl System {
    /// The system of a TeX Live at `tree`: TeX Live's own installation
    /// when the tree has `tlpkg/texlive.tlpdb`, otherwise the
    /// distribution that `os_release` (the text of `/etc/os-release`)
    /// names in `ID` or `ID_LIKE`.
    pub fn detect(tree: Option<&Path>, os_release: Option<&str>) -> System {
        if let Some(t) = tree
            && t.join("tlpkg/texlive.tlpdb").is_file()
        {
            return System::TexLive {
                sudo: owned_by_root(t),
            };
        }
        let mut ids = Vec::new();
        for line in os_release.unwrap_or_default().lines() {
            if let Some((k, v)) = line.split_once('=')
                && (k == "ID" || k == "ID_LIKE")
            {
                ids.extend(
                    v.trim_matches(['"', '\''])
                        .split_whitespace()
                        .map(str::to_owned),
                );
            }
        }
        let has = |names: &[&str]| ids.iter().any(|i| names.contains(&i.as_str()));
        if has(&["debian", "ubuntu"]) {
            System::Debian
        } else if has(&["fedora", "rhel", "centos"]) {
            System::Fedora
        } else if has(&["arch"]) {
            System::Arch
        } else {
            System::Other
        }
    }

    /// The command that installs `package` (holding `file`, in the
    /// collection `collection`), and a remark on it; `None` when this
    /// system has no known way.
    pub fn install(
        self,
        file: &str,
        package: &str,
        collection: Option<&str>,
    ) -> Option<(String, Option<String>)> {
        match self {
            System::Debian => {
                let deb = debian_package(collection?)?;
                Some((
                    format!("sudo apt install {deb}"),
                    Some(format!(
                        "probably the Debian package with `{package}`; `apt-file search {file}` \
                         tells for sure"
                    )),
                ))
            }
            System::Fedora => Some((format!("sudo dnf install 'tex({file})'"), None)),
            System::Arch => Some((
                format!("sudo pacman -S {}", arch_package(collection?)?),
                None,
            )),
            System::TexLive { sudo } => Some((
                format!("{}tlmgr install {package}", if sudo { "sudo " } else { "" }),
                None,
            )),
            System::Other => None,
        }
    }
}

impl System {
    /// One command that installs all of `wanted` (file, package,
    /// collection), and a remark on it; `None` when this system has no
    /// known way for one of them.
    pub fn install_all(
        self,
        wanted: &[(&str, &str, Option<&str>)],
    ) -> Option<(String, Option<String>)> {
        if wanted.is_empty() {
            return None;
        }
        let mut names: Vec<String> = Vec::new();
        let mut add = |n: String| {
            if !names.contains(&n) {
                names.push(n);
            }
        };
        for &(file, package, collection) in wanted {
            match self {
                System::Debian => add(debian_package(collection?)?),
                System::Fedora => add(format!("'tex({file})'")),
                System::Arch => add(arch_package(collection?)?),
                System::TexLive { .. } => add(package.to_owned()),
                System::Other => return None,
            }
        }
        let list = names.join(" ");
        Some(match self {
            System::Debian => (
                format!("sudo apt install {list}"),
                Some(format!(
                    "probably; `apt-file search {}` tells for sure",
                    wanted[0].0
                )),
            ),
            System::Fedora => (format!("sudo dnf install {list}"), None),
            System::Arch => (format!("sudo pacman -S {list}"), None),
            System::TexLive { sudo } => (
                format!("{}tlmgr install {list}", if sudo { "sudo " } else { "" }),
                None,
            ),
            System::Other => return None,
        })
    }

    /// The command that installs a TeX Live with which lualatex typesets
    /// an ordinary LaTeX document (LuaTeX and the recommended LaTeX
    /// packages and fonts), on a system without one; `None` when this
    /// system has no known way.
    pub fn texlive_install(self) -> Option<&'static str> {
        match self {
            System::Debian => Some("sudo apt install texlive-luatex texlive-latex-recommended"),
            System::Fedora => Some(
                "sudo dnf install texlive-collection-luatex texlive-collection-latexrecommended",
            ),
            System::Arch => Some("sudo pacman -S texlive-luatex texlive-latexrecommended"),
            System::TexLive { .. } | System::Other => None,
        }
    }
}

/// The text of `/etc/os-release` (or `/usr/lib/os-release`), on Linux.
pub fn os_release() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    ["/etc/os-release", "/usr/lib/os-release"]
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
}

#[cfg(unix)]
fn owned_by_root(p: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).is_ok_and(|m| m.uid() == 0)
}

#[cfg(not(unix))]
fn owned_by_root(_: &Path) -> bool {
    false
}

/// Debian's binary package for a TeX Live collection: `texlive-` and
/// the collection's name, except for these (observed in Debian's
/// archive: `apt-cache show`).
pub fn debian_package(collection: &str) -> Option<String> {
    let c = collection.strip_prefix("collection-")?;
    let name = match c {
        "basic" => "texlive-base",
        "latex" => "texlive-latex-base",
        "latexrecommended" => "texlive-latex-recommended",
        "latexextra" => "texlive-latex-extra",
        "fontsrecommended" => "texlive-fonts-recommended",
        "fontsextra" => "texlive-fonts-extra",
        "fontutils" => "texlive-font-utils",
        "bibtexextra" => "texlive-bibtex-extra",
        "mathscience" => "texlive-science",
        "plaingeneric" => "texlive-plain-generic",
        "formatsextra" => "texlive-formats-extra",
        "binextra" => "texlive-extra-utils",
        "context" => "context",
        "texworks" | "wintools" => return None,
        _ => {
            return Some(match c.strip_prefix("lang") {
                Some(lang) => format!("texlive-lang-{lang}"),
                None => format!("texlive-{c}"),
            });
        }
    };
    Some(name.to_owned())
}

/// Arch's package for a TeX Live collection: `texlive-` and the
/// collection's name.
pub fn arch_package(collection: &str) -> Option<String> {
    let c = collection.strip_prefix("collection-")?;
    (!matches!(c, "texworks" | "wintools")).then(|| format!("texlive-{c}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distributions() {
        let ubuntu = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n";
        assert_eq!(System::detect(None, Some(ubuntu)), System::Debian);
        let mint = "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n";
        assert_eq!(System::detect(None, Some(mint)), System::Debian);
        assert_eq!(System::detect(None, Some("ID=fedora\n")), System::Fedora);
        let manjaro = "ID=manjaro\nID_LIKE=arch\n";
        assert_eq!(System::detect(None, Some(manjaro)), System::Arch);
        assert_eq!(System::detect(None, Some("ID=gentoo\n")), System::Other);
        assert_eq!(System::detect(None, None), System::Other);
    }

    #[test]
    fn tlmgr_for_tex_live_s_own_installation() {
        let dir = std::env::temp_dir().join(format!("retex-texlive-sys-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("tlpkg")).unwrap();
        std::fs::write(dir.join("tlpkg/texlive.tlpdb"), "").unwrap();
        // The tree wins over the distribution.
        let s = System::detect(Some(&dir), Some("ID=debian\n"));
        assert_eq!(s, System::TexLive { sudo: false });
        assert_eq!(
            s.install("tikz.sty", "pgf", None).unwrap().0,
            "tlmgr install pgf"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn commands() {
        let c = Some("collection-pictures");
        let (cmd, remark) = System::Debian.install("tikz.sty", "pgf", c).unwrap();
        assert_eq!(cmd, "sudo apt install texlive-pictures");
        assert_eq!(
            remark.unwrap(),
            "probably the Debian package with `pgf`; `apt-file search tikz.sty` tells for sure"
        );
        assert_eq!(
            System::Fedora.install("tikz.sty", "pgf", c).unwrap().0,
            "sudo dnf install 'tex(tikz.sty)'"
        );
        assert_eq!(
            System::Arch.install("tikz.sty", "pgf", c).unwrap().0,
            "sudo pacman -S texlive-pictures"
        );
        assert_eq!(
            System::TexLive { sudo: true }
                .install("tikz.sty", "pgf", c)
                .unwrap()
                .0,
            "sudo tlmgr install pgf"
        );
        assert_eq!(System::Other.install("tikz.sty", "pgf", c), None);
        let both = [
            ("tikz.sty", "pgf", c),
            ("pgfcore.sty", "pgf", c),
            ("xcolor.sty", "xcolor", Some("collection-latexrecommended")),
        ];
        assert_eq!(
            System::Debian.install_all(&both).unwrap().0,
            "sudo apt install texlive-pictures texlive-latex-recommended"
        );
        assert_eq!(
            System::TexLive { sudo: false }
                .install_all(&both)
                .unwrap()
                .0,
            "tlmgr install pgf xcolor"
        );
        assert_eq!(
            System::Fedora.install_all(&both[..1]).unwrap().0,
            "sudo dnf install 'tex(tikz.sty)'"
        );
        assert_eq!(System::Debian.install_all(&[("x.sty", "x", None)]), None);
        assert_eq!(System::Debian.install("x.sty", "x", None), None);
    }

    #[test]
    fn debian_names() {
        for (c, d) in [
            ("collection-basic", "texlive-base"),
            ("collection-latexextra", "texlive-latex-extra"),
            ("collection-mathscience", "texlive-science"),
            ("collection-langgerman", "texlive-lang-german"),
            ("collection-langcjk", "texlive-lang-cjk"),
            ("collection-pictures", "texlive-pictures"),
            ("collection-luatex", "texlive-luatex"),
            ("collection-context", "context"),
        ] {
            assert_eq!(debian_package(c).as_deref(), Some(d));
        }
        assert_eq!(debian_package("collection-texworks"), None);
        assert_eq!(debian_package("pgf"), None);
        assert_eq!(
            arch_package("collection-latexextra").as_deref(),
            Some("texlive-latexextra")
        );
    }
}
