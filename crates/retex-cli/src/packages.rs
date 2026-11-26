//! `retex packages`: the TeX Live packages retex downloaded for the year
//! in use (`docs/design/package-download.md`, section 8).
//!
//! * `list`: the packages in retex's tree, with their revision and size;
//! * `which FILE...`: the package holding each file, and whether it is
//!   installed in the system's TeX Live, in retex's tree, or not at all;
//! * `install PACKAGE|FILE...`: installs packages now (CI warm-up);
//! * `update`: downloads the year's package database again;
//! * `prune [--all]`: removes the packages that the system's TeX Live
//!   has now (or all of them).

use std::process::ExitCode;

use retex_texlive::{Index, Tree};

use crate::texlive;

const USAGE: &str = "\
Usage: retex packages list                    the packages retex downloaded
       retex packages which FILE...           the package holding each file
       retex packages install PACKAGE|FILE... download packages now
       retex packages update                  download the package database again
       retex packages prune [--all]           remove the packages the system's
                                              TeX Live has now (--all: every one)
Options: --tl=YEAR (the TeX Live year, as for a build), --offline
";

/// Runs `retex packages ARGS`.
pub fn run(args: &[String]) -> ExitCode {
    let mut tl = None;
    let mut all = false;
    let mut offline = false;
    let mut words = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(y) = a.strip_prefix("--tl=").or_else(|| a.strip_prefix("-tl=")) {
            tl = Some(y.to_owned());
        } else if a == "--tl" || a == "-tl" {
            tl = it.next().cloned();
        } else if a == "--all" {
            all = true;
        } else if a == "--offline" {
            offline = true;
        } else if a == "-h" || a == "--help" {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        } else if a.starts_with('-') {
            eprintln!("retex packages: unknown option {a}\n{USAGE}");
            return ExitCode::from(2);
        } else {
            words.push(a.as_str());
        }
    }
    let selection = texlive::request_from(tl.as_deref()).and_then(texlive::select);
    let selection = match selection {
        Ok(s) => s,
        Err(e) => {
            eprintln!("retex packages: {e}");
            return ExitCode::from(2);
        }
    };
    texlive::set(selection);
    let policy = texlive::decide_policy(offline);
    // retex's own tree (no TeX Live installed, or another year): its
    // texmf.cnf gives the search paths of `which` and `install`.
    if matches!(words.first(), Some(&("which" | "install")))
        && let Err(d) = texlive::prepare_own_tree()
    {
        crate::report::early(&d);
        return ExitCode::from(1);
    }
    let Some(tree) = texlive::tree() else {
        return ExitCode::from(2);
    };
    match words.as_slice() {
        ["list"] => list(&tree),
        ["which", files @ ..] if !files.is_empty() => which(&tree, files, &policy),
        ["install", names @ ..] if !names.is_empty() => install(&tree, names, &policy),
        ["update"] => update(&tree, &policy),
        ["prune"] => prune(&tree, all),
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn list(tree: &Tree) -> ExitCode {
    let mut list = tree.installed();
    if list.is_empty() {
        println!(
            "no packages downloaded for TeX Live {} ({})",
            tree.year(),
            tree.root().display()
        );
        return ExitCode::SUCCESS;
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    for p in &list {
        println!(
            "{:<28} r{:<8} {:>9}",
            p.name,
            p.revision,
            texlive::human_size(p.bytes)
        );
    }
    if let Some(l) = texlive::downloaded_line(tree) {
        println!("{l}");
    }
    ExitCode::SUCCESS
}

/// The index of the year, downloading the database when it is missing
/// and downloads are on.
fn index(tree: &Tree, policy: &texlive::Policy) -> Option<Index> {
    if let Some(i) = tree.index() {
        return Some(i);
    }
    #[cfg(feature = "download")]
    if policy.enabled {
        return match texlive::fetch_tlpdb(tree) {
            Ok(i) => Some(i),
            Err(e) => {
                eprintln!("retex packages: {e}");
                None
            }
        };
    }
    eprintln!(
        "retex packages: no package database of TeX Live {} in {} (package downloads are {})",
        tree.year(),
        tree.root().display(),
        policy.describe()
    );
    None
}

/// The file format of a file name, from its suffix, for the search path.
fn format_of(name: &str) -> retex_kpath::FileFormat {
    use retex_kpath::FileFormat as F;
    match name.rsplit_once('.').map(|(_, e)| e) {
        Some("otf") => F::OpenType,
        Some("ttf" | "ttc") => F::TrueType,
        Some("pfb" | "pfa") => F::Type1,
        Some("tfm") => F::Tfm,
        Some("vf") => F::Vf,
        Some("enc") => F::Enc,
        Some("map") => F::Map,
        Some("lua") => F::Lua,
        Some("bst") => F::Bst,
        Some("ist") => F::Ist,
        _ => F::Tex,
    }
}

fn which(tree: &Tree, files: &[&str], policy: &texlive::Policy) -> ExitCode {
    let Some(index) = index(tree, policy) else {
        return ExitCode::from(1);
    };
    let Some(mut k) = texlive::kpathsea() else {
        return ExitCode::from(1);
    };
    let mut code = ExitCode::SUCCESS;
    for f in files {
        let format = format_of(f);
        let path = k.dist_search_path(format);
        let names = retex_kpath::candidate_names(f, format);
        let Some(hit) = index.find(&path, &names) else {
            println!("{f}: in no package of TeX Live {}", tree.year());
            code = ExitCode::from(1);
            continue;
        };
        let pkg = match hit.collection {
            Some(c) => format!("TeX Live package {} ({c})", hit.package),
            None => format!("TeX Live package {}", hit.package),
        };
        let mine = tree.file(&hit.path);
        let state = if mine.is_file() && texlive::own_tree().is_some() {
            format!("downloaded: {}", mine.display())
        } else if let Some(p) = k.find_file(f, format) {
            format!("installed: {}", p.display())
        } else if mine.is_file() {
            format!("downloaded: {}", mine.display())
        } else {
            "not installed".to_owned()
        };
        println!("{f}: {pkg}, {state}");
    }
    code
}

#[cfg(feature = "download")]
fn install(tree: &Tree, names: &[&str], policy: &texlive::Policy) -> ExitCode {
    if !policy.enabled {
        eprintln!(
            "retex packages: package downloads are {}",
            policy.describe()
        );
        return ExitCode::from(1);
    }
    let Some(index) = index(tree, policy) else {
        return ExitCode::from(1);
    };
    let mut k = texlive::kpathsea();
    let mut code = ExitCode::SUCCESS;
    for name in names {
        // A package's name, else a file's.
        let package = if index.package(name).is_some() {
            Some((name.to_string(), name.to_string()))
        } else {
            k.as_mut().and_then(|k| {
                let format = format_of(name);
                let path = k.dist_search_path(format);
                let names = retex_kpath::candidate_names(name, format);
                index
                    .find(&path, &names)
                    .map(|h| (h.package.to_owned(), name.to_string()))
            })
        };
        let Some((package, file)) = package else {
            eprintln!(
                "retex packages: no TeX Live {} package or file named {name}",
                tree.year()
            );
            code = ExitCode::from(1);
            continue;
        };
        match texlive::install(tree, &index, &package, &file) {
            Ok(0) => println!("{package}: installed already"),
            Ok(n) => println!("{package}: installed ({})", texlive::human_size(n)),
            Err(e) => {
                eprintln!("retex packages: {package}: {e}");
                code = ExitCode::from(1);
            }
        }
    }
    code
}

#[cfg(not(feature = "download"))]
fn install(_: &Tree, _: &[&str], _: &texlive::Policy) -> ExitCode {
    not_compiled_in()
}

#[cfg(feature = "download")]
fn update(tree: &Tree, policy: &texlive::Policy) -> ExitCode {
    if !policy.enabled {
        eprintln!(
            "retex packages: package downloads are {}",
            policy.describe()
        );
        return ExitCode::from(1);
    }
    match texlive::fetch_tlpdb(tree) {
        Ok(i) => {
            println!(
                "TeX Live {}: {} packages, from {}",
                tree.year(),
                i.len(),
                tree.repository().unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("retex packages: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(feature = "download"))]
fn update(_: &Tree, _: &texlive::Policy) -> ExitCode {
    not_compiled_in()
}

#[cfg(not(feature = "download"))]
fn not_compiled_in() -> ExitCode {
    eprintln!(
        "retex packages: downloading packages is not compiled into this retex \
         (cargo feature `download`)"
    );
    ExitCode::from(2)
}

/// Removes the packages whose run-time files are all in the system's
/// TeX Live now (or all, with `all`).
fn prune(tree: &Tree, all: bool) -> ExitCode {
    // The extracted bundles that this run does not use.
    #[cfg(feature = "archive")]
    for dir in retex_texlive::bundle::read::unused(
        &crate::bundles::cache(),
        crate::bundles::active().map(|(b, _)| b.root.as_path()),
    ) {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => println!(
                "{}: removed (an extracted bundle not in use)",
                dir.display()
            ),
            Err(e) => eprintln!("retex packages: {}: {e}", dir.display()),
        }
    }
    let list = tree.installed();
    if list.is_empty() {
        println!("no packages downloaded for TeX Live {}", tree.year());
        return ExitCode::SUCCESS;
    }
    let Some(index) = tree.index() else {
        eprintln!(
            "retex packages: no package database in {}",
            tree.root().display()
        );
        return ExitCode::from(1);
    };
    let dist = texlive::kpathsea()
        .and_then(|k| k.var_value("TEXMFDIST"))
        .map(std::path::PathBuf::from);
    let mut code = ExitCode::SUCCESS;
    for p in &list {
        let shadowed = index.package(&p.name).is_some_and(|info| {
            !info.runfiles.is_empty()
                && info.runfiles.iter().all(|f| {
                    let rel = f.strip_prefix("texmf-dist/").unwrap_or(f);
                    dist.as_ref().is_some_and(|d| d.join(rel).is_file())
                })
        });
        // In retex's own tree, nothing shadows a package.
        if !all && (!shadowed || texlive::own_tree().is_some()) {
            continue;
        }
        match tree.remove(&p.name, &index) {
            Ok(()) => println!("{}: removed", p.name),
            Err(e) => {
                eprintln!("retex packages: {}: {e}", p.name);
                code = ExitCode::from(1);
            }
        }
    }
    code
}
