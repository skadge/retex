//! The TeX tree of the browser version: the packages that documents read,
//! taken from the TeX installation, merged into one `texmf-dist` with its
//! own `texmf.cnf` and `ls-R`.
//!
//! What goes in is listed in `web/tree.txt`: documents typeset natively
//! with `-recorder` (the packages of the files they read go in whole, so
//! that options and commands the documents do not use still work) and
//! directories. The installation's trees (`kpsewhich --expand-path
//! '$TEXMF'`) are merged in their order, the first one's file winning, as
//! kpathsea finds it; trees in the home directory are left out.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util::{self, Result};

/// Where the tree is in the browser's file system.
pub const ROOT: &str = "/texlive/texmf-dist";

/// The files of the tree: their path in it (relative, with `/`) and where
/// they come from.
pub struct Tree {
    pub files: BTreeMap<String, PathBuf>,
}

/// The trees of the installation, in kpathsea's order.
fn installation_trees() -> Result<Vec<PathBuf>> {
    let out = Command::new("kpsewhich")
        .arg("--expand-path=$TEXMF")
        .output()
        .map_err(|e| format!("cannot run kpsewhich (a TeX installation is needed): {e}"))?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim()
        .split(':')
        .map(PathBuf::from)
        .filter(|p| p.is_dir() && !home.as_ref().is_some_and(|h| p.starts_with(h)))
        .collect())
}

/// The directory that holds the package of `rel` (`tex/latex/pgf`,
/// `fonts/opentype/public/lm`), or `rel` itself for other files.
fn package_of(rel: &str) -> String {
    let depth = match rel.split('/').next() {
        Some("tex") => 3,
        Some("fonts") => 4,
        _ => return rel.to_owned(),
    };
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() > depth {
        parts[..depth].join("/")
    } else {
        rel.to_owned()
    }
}

/// The files the document `file` reads, typeset with `retex` in a copy of
/// its directory.
fn recorded(retex: &Path, file: &Path) -> Result<Vec<PathBuf>> {
    let tmp = util::TempDir::new("tree", false)?;
    util::copy_document_dir(file, tmp.path())?;
    let name = file.file_name().ok_or("a document has a name")?;
    let job = file.file_stem().ok_or("a document has a name")?;
    let status = Command::new(retex)
        .args(["-recorder", "-interaction=nonstopmode"])
        .arg(name)
        .current_dir(tmp.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("cannot run {}: {e}", retex.display()))?;
    if !status.success() {
        eprintln!("warning: {} has errors", file_label(file));
    }
    // The recording is with the job's other auxiliary files.
    let mut fls = job.to_os_string();
    fls.push(".fls");
    let mut all = Vec::new();
    walk(tmp.path(), tmp.path(), &mut all)?;
    let fls = all
        .into_iter()
        .find(|(_, p)| p.file_name() == Some(fls.as_os_str()))
        .ok_or_else(|| format!("{}: no -recorder file", file_label(file)))?
        .1;
    inputs(&fls, tmp.path())
}

/// The files the LaTeX format reads, built with `retex` as it builds it in
/// its cache. The documents' recordings leave them out (the format is
/// built before their runs), and not all of them are in packages the
/// documents read (`glyphtounicode.tex`, which the format reads into a
/// macro that every job then runs).
fn format_recorded(retex: &Path) -> Result<Vec<PathBuf>> {
    let tmp = util::TempDir::new("tree-format", false)?;
    let status = Command::new(retex)
        .args([
            "-ini",
            "-recorder",
            "-interaction=nonstopmode",
            "-jobname=lualatex",
        ])
        .arg("lualatex.ini")
        .current_dir(tmp.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("cannot run {}: {e}", retex.display()))?;
    if !status.success() {
        return Err("the LaTeX format has errors".into());
    }
    inputs(&tmp.path().join("lualatex.fls"), tmp.path())
}

/// The files that the `-recorder` file `fls` lists as read, outside the
/// job's directory `dir`.
fn inputs(fls: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let text = fs::read_to_string(fls).map_err(|e| format!("{}: {e}", fls.display()))?;
    Ok(text
        .lines()
        .filter_map(|l| l.strip_prefix("INPUT "))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && !p.starts_with(dir))
        .collect())
}

/// How warnings name `file`: a package or class document by its name.
fn file_label(file: &Path) -> String {
    match file
        .parent()
        .and_then(Path::file_name)
        .and_then(|d| d.to_str())
    {
        Some(d) if d.starts_with("package-") || d.starts_with("class-") => d.replacen('-', " ", 1),
        _ => util::display_path(file),
    }
}

/// Every file under `dir`, with its path relative to `base`.
fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        // Symbolic links are followed (Debian's trees link into others).
        if path.is_dir() {
            walk(base, &path, out)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(base).expect("under its base");
            out.push((rel.to_string_lossy().replace('\\', "/"), path));
        }
    }
    Ok(())
}

/// A document loading the package or class `name` alone.
fn test_document(name: &str, class: bool) -> String {
    if class {
        format!(
            "\\documentclass{{{name}}}\n\\begin{{document}}\n\\title{{Title}}\\author{{Author}}\n\
             \\maketitle\n\\section{{Section}}\nText, $x^2$, \\textbf{{bold}}, \\emph{{emphasis}}.\n\
             \\end{{document}}\n"
        )
    } else {
        format!(
            "\\documentclass{{article}}\n\\usepackage{{{name}}}\n\\begin{{document}}\n\
             Text, $x^2$, \\textbf{{bold}}, \\emph{{emphasis}}.\n\\end{{document}}\n"
        )
    }
}

/// The documents of the editor's examples (`web/examples.js`), each
/// written with its files to a directory under `dir`: their main files.
/// An example is a `main: 'NAME'` followed by its files,
/// `'NAME': String.raw\`TEXT\``.
fn examples(file: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let text = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let main = regex::Regex::new(r"main: '([^']+)'").expect("a regex");
    let source = regex::Regex::new(r"'([^']+)': String\.raw`([^`]*)`").expect("a regex");
    let starts: Vec<_> = main.captures_iter(&text).collect();
    let mut out = Vec::new();
    for (k, m) in starts.iter().enumerate() {
        let start = m.get(0).expect("a match").end();
        let end = starts
            .get(k + 1)
            .map_or(text.len(), |n| n.get(0).expect("a match").start());
        // An example whose files are on the site (`site: 'DIR/'`): the
        // manual, a `doc` of the tree.
        if text[start..end]
            .trim_start_matches(|c: char| c == ',' || c.is_whitespace())
            .starts_with("site:")
        {
            continue;
        }
        let example = dir.join(format!("example-{k}"));
        fs::create_dir_all(&example).map_err(|e| e.to_string())?;
        for f in source.captures_iter(&text[start..end]) {
            fs::write(example.join(&f[1]), &f[2]).map_err(|e| e.to_string())?;
        }
        let main = example.join(&m[1]);
        if !main.is_file() {
            return Err(format!(
                "{}: no file {} in an example",
                file.display(),
                &m[1]
            ));
        }
        out.push(main);
    }
    if out.is_empty() {
        return Err(format!("{}: no examples", file.display()));
    }
    Ok(out)
}

/// The tree that `spec` (`web/tree.txt`) describes, `retex` (a native
/// build) typesetting its documents.
pub fn select(spec: &Path, retex: &Path) -> Result<Tree> {
    let root = util::workspace_root();
    let trees = installation_trees()?;
    if trees.is_empty() {
        return Err("no TeX installation found (kpsewhich --expand-path='$TEXMF')".into());
    }
    let text = fs::read_to_string(spec).map_err(|e| format!("{}: {e}", spec.display()))?;
    let generated = util::TempDir::new("tree-docs", false)?;
    let mut packages = BTreeSet::new();
    let mut docs = Vec::new();
    // Font files from outside the TeX trees: (their path in the tree,
    // where they are).
    let mut fonts = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once(' ') {
            Some(("dir", dir)) => {
                packages.insert(dir.trim().to_owned());
            }
            Some(("doc", pattern)) => {
                let found = util::glob(&root.join(pattern.trim()).to_string_lossy());
                if found.is_empty() {
                    return Err(format!("{}: no document matches {pattern}", spec.display()));
                }
                docs.extend(found);
            }
            Some(("font", pattern)) => {
                let found = util::glob(pattern.trim());
                if found.is_empty() {
                    return Err(format!(
                        "{}: no font matches {pattern} (a package of the system's fonts \
                         may be missing)",
                        spec.display()
                    ));
                }
                for f in found {
                    let kind = match f.extension().and_then(|e| e.to_str()) {
                        Some("otf") => "opentype",
                        _ => "truetype",
                    };
                    let name = f.file_name().ok_or("a font has a name")?.to_string_lossy();
                    fonts.push((format!("fonts/{kind}/system/{name}"), f));
                }
            }
            Some(("examples", file)) => {
                let file = root.join(file.trim());
                docs.extend(examples(&file, generated.path())?);
            }
            Some((kind @ ("package" | "class"), names)) => {
                for name in names.split_whitespace() {
                    let dir = generated.path().join(format!("{kind}-{name}"));
                    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    // Not `{name}.tex`: packages load files of that name (chemfig).
                    let doc = dir.join("test.tex");
                    fs::write(&doc, test_document(name, kind == "class"))
                        .map_err(|e| e.to_string())?;
                    docs.push(doc);
                }
            }
            _ => return Err(format!("{}: cannot read `{line}`", spec.display())),
        }
    }
    eprintln!("  {} documents", docs.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut read: Vec<Result<Vec<PathBuf>>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(doc) = docs.get(i) else { break out };
                        out.push(recorded(retex, doc));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a worker"))
            .collect()
    });
    read.push(format_recorded(retex));
    let mut outside = BTreeSet::new();
    for files in read {
        let files = files.unwrap_or_else(|e| {
            eprintln!("warning: {e}");
            Vec::new()
        });
        for file in files {
            match trees.iter().find_map(|t| file.strip_prefix(t).ok()) {
                Some(rel) => {
                    packages.insert(package_of(&rel.to_string_lossy()));
                }
                // The format retex loads is the browser's own.
                None if file.extension().is_some_and(|e| e == "fmt") => {}
                None if fonts.iter().any(|(_, f)| *f == file) => {}
                None => {
                    outside.insert(file);
                }
            }
        }
    }
    for p in &outside {
        eprintln!(
            "warning: read outside the TeX trees, left out: {}",
            p.display()
        );
    }
    let mut files = BTreeMap::new();
    for package in &packages {
        for tree in &trees {
            let mut found = Vec::new();
            let path = tree.join(package);
            if path.is_file() {
                found.push((package.clone(), path));
            } else {
                walk(tree, &path, &mut found)?;
            }
            for (rel, source) in found {
                files.entry(rel).or_insert(source);
            }
        }
    }
    files.extend(fonts);
    // Generated here.
    files.remove("ls-R");
    files.remove("web2c/texmf.cnf");
    Ok(Tree { files })
}

/// The installation's `texmf.cnf` files, the first one's definitions
/// winning (`kpsewhich -all`).
fn installation_cnf() -> Result<String> {
    let out = Command::new("kpsewhich")
        .args(["-all", "texmf.cnf"])
        .output()
        .map_err(|e| format!("cannot run kpsewhich: {e}"))?;
    let mut text = String::new();
    for file in String::from_utf8_lossy(&out.stdout).lines() {
        let cnf = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        text += &format!("\n% {file}\n{cnf}");
    }
    Ok(text)
}

/// The definitions that put the browser's tree in place of the
/// installation's (kpathsea takes the first definition of a variable).
const CNF: &str = "\
% The TeX tree of retex's browser version (cargo xtask wasm --site),
% then the texmf.cnf files of the installation it was taken from.
TEXMFROOT = /texlive
TEXMFDIST = /texlive/texmf-dist
TEXMFMAIN = /texlive/texmf-dist
TEXMFLOCAL = /texlive/texmf-local
TEXMFSYSCONFIG = /texlive/texmf-config
TEXMFSYSVAR = /cache/texmf-var
TEXMFHOME = /home/texmf
TEXMFVAR = /cache/texmf-var
TEXMFCONFIG = /cache/texmf-config
TEXMFCACHE = /cache/texmf-var
TEXMF = {$TEXMFHOME,!!$TEXMFDIST}
TEXMFDBS = $TEXMFDIST
TEXMFCNF = /texlive/texmf-dist/web2c
OSFONTDIR = /texlive/no-system-fonts
";

/// Totals of a written tree.
pub struct Written {
    pub files: usize,
    pub packs: usize,
    pub packed: usize,
    pub bytes: u64,
}

/// Files up to this size are fetched with the other small files of their
/// directory, in one pack; larger ones (fonts, mostly) alone, as most
/// documents use few of a directory's fonts.
const PACKED: u64 = 64 << 10;

/// Writes `tree` to `dir` (`dir/texlive/texmf-dist/…` for the files
/// fetched alone, `dir/packs/N` for the others) with its `texmf.cnf`, its
/// `ls-R`, and `dir/index.txt`, a line per file for the lazy file system:
/// its size and its path in the browser, then for a packed file its
/// pack's number and its offset in it.
pub fn write(tree: &Tree, dir: &Path) -> Result<Written> {
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut generated: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    generated.insert(
        "web2c/texmf.cnf".into(),
        format!("{CNF}{}", installation_cnf()?).into_bytes(),
    );
    generated.insert(
        "ls-R".into(),
        ls_r(tree.files.keys().chain(generated.keys())),
    );
    let mut contents: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    for (rel, source) in &tree.files {
        let bytes = fs::read(source).map_err(|e| format!("{}: {e}", source.display()))?;
        contents.insert(rel, bytes);
    }
    for (rel, bytes) in &generated {
        contents.insert(rel, bytes.clone());
    }
    let mut packs: BTreeMap<&str, Vec<(&str, &[u8])>> = BTreeMap::new();
    let mut index = String::new();
    let mut written = Written {
        files: 0,
        packs: 0,
        packed: 0,
        bytes: 0,
    };
    let base = dir.join(ROOT.trim_start_matches('/'));
    for (rel, bytes) in &contents {
        written.files += 1;
        written.bytes += bytes.len() as u64;
        if bytes.len() as u64 <= PACKED {
            let parent = rel.rsplit_once('/').map_or("", |(d, _)| d);
            packs.entry(parent).or_default().push((rel, bytes));
            written.packed += 1;
            continue;
        }
        let to = base.join(rel);
        fs::create_dir_all(to.parent().expect("in a directory")).map_err(|e| e.to_string())?;
        fs::write(&to, bytes).map_err(|e| format!("{}: {e}", to.display()))?;
        index += &format!("{} {ROOT}/{rel}\n", bytes.len());
    }
    fs::create_dir_all(dir.join("packs")).map_err(|e| e.to_string())?;
    for (n, members) in packs.values().enumerate() {
        let mut pack = Vec::new();
        for (rel, bytes) in members {
            index += &format!("{} {ROOT}/{rel} {n} {}\n", bytes.len(), pack.len());
            pack.extend_from_slice(bytes);
        }
        let to = dir.join("packs").join(n.to_string());
        fs::write(&to, pack).map_err(|e| format!("{}: {e}", to.display()))?;
        written.packs += 1;
    }
    fs::write(dir.join("index.txt"), index).map_err(|e| e.to_string())?;
    Ok(written)
}

/// The `ls-R` database of `files` (paths relative to the tree's root).
fn ls_r<'a>(files: impl Iterator<Item = &'a String>) -> Vec<u8> {
    let mut dirs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    dirs.entry(String::new()).or_default();
    for rel in files {
        let mut parent = String::new();
        for part in rel.split('/') {
            dirs.entry(parent.clone())
                .or_default()
                .insert(part.to_owned());
            parent = if parent.is_empty() {
                part.to_owned()
            } else {
                format!("{parent}/{part}")
            };
        }
    }
    let mut out =
        String::from("% ls-R -- filename database for kpathsea; do not change this line.\n");
    for (dir, entries) in &dirs {
        out += &format!("./{dir}:\n");
        for e in entries {
            out += e;
            out.push('\n');
        }
        out.push('\n');
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages() {
        assert_eq!(
            package_of("tex/latex/pgf/frontendlayer/tikz.sty"),
            "tex/latex/pgf"
        );
        assert_eq!(
            package_of("fonts/opentype/public/lm/lmroman10-regular.otf"),
            "fonts/opentype/public/lm"
        );
        assert_eq!(
            package_of("tex/generic/config/language.dat"),
            "tex/generic/config"
        );
        assert_eq!(package_of("web2c/texmf.cnf"), "web2c/texmf.cnf");
    }

    #[test]
    fn ls_r_lists_every_directory() {
        let files = ["tex/latex/base/article.cls".to_owned(), "ls-R".to_owned()];
        let text = String::from_utf8(ls_r(files.iter())).unwrap();
        assert!(text.contains("./:\nls-R\ntex\n\n"));
        assert!(text.contains("./tex/latex:\nbase\n\n./tex/latex/base:\narticle.cls\n\n"));
    }
}
