//! minted without Python: retex runs latexminted's work in process
//! (`minted.rs`), and documents of minted 2 get minted 3 through retex's
//! `minted2.sty`, without `-shell-escape`.
//!
//! The installed `latexminted` and `pygmentize` are hidden behind
//! programs of the same names that leave a mark if they are run. Skipped
//! if minted is not installed.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Whether minted 3 is installed (`minted.sty` and `minted2.sty`).
fn have_minted() -> bool {
    Command::new("kpsewhich")
        .args(["minted.sty", "minted2.sty"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().count() == 2)
}

/// A directory for test `name`, with `latexminted` and `pygmentize`
/// that write `ran-<program>` if anything runs them.
fn setup(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("retex-minted-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    for prog in ["latexminted", "pygmentize"] {
        let path = dir.join("bin").join(prog);
        std::fs::write(
            &path,
            format!("#!/bin/sh\ntouch '{}/ran-{prog}'\nexit 1\n", dir.display()),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    dir
}

/// Runs retex on `doc` in `dir`: success, terminal output.
fn typeset(dir: &Path, doc: &str) -> (bool, String) {
    std::fs::write(dir.join("doc.tex"), doc).unwrap();
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "doc.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .env("PATH", path)
        .env_remove("RETEX_MINTED")
        .current_dir(dir)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

/// The files of minted's cache in retex's directory for auxiliary files.
fn cache_files(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for aux in std::fs::read_dir(dir.join(".retex"))
        .into_iter()
        .flatten()
        .flatten()
    {
        for f in std::fs::read_dir(aux.path().join("_minted"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = f.file_name().to_string_lossy().into_owned();
            out.push((name, std::fs::read_to_string(f.path()).unwrap_or_default()));
        }
    }
    out.sort();
    out
}

fn highlighted(dir: &Path) -> String {
    cache_files(dir)
        .into_iter()
        .filter(|(n, _)| n.ends_with(".highlight.minted"))
        .map(|(_, t)| t)
        .collect()
}

fn no_program_ran(dir: &Path) {
    for prog in ["latexminted", "pygmentize"] {
        assert!(!dir.join(format!("ran-{prog}")).exists(), "{prog} was run");
    }
}

const CODE: &str = "int main(void) {\n    return 0;\n}\n";

#[test]
fn minted_highlights_in_process() {
    if !have_minted() {
        eprintln!("minted is not installed: skipped");
        return;
    }
    let dir = setup("v3");
    let (ok, term) = typeset(
        &dir,
        &format!(
            "\\documentclass{{article}}\n\\usepackage{{minted}}\n\\begin{{document}}\n\
             \\begin{{minted}}[linenos]{{c}}\n{CODE}\\end{{minted}}\n\
             Inline \\mintinline{{python}}{{x = 1}}.\n\\end{{document}}\n"
        ),
    );
    assert!(ok && !term.contains("error"), "{term}");
    no_program_ran(&dir);
    let code = highlighted(&dir);
    assert!(
        code.contains("\\PYG{k+kt}{int}\\PYG{+w}{ }\\PYG{n+nf}{main}"),
        "{code}"
    );
    assert!(
        code.contains("\\PYG{n}{x} \\PYG{o}{=} \\PYG{l+m+mi}{1}"),
        "{code}"
    );
    assert!(
        cache_files(&dir)
            .iter()
            .any(|(n, _)| n == "default.style.minted")
    );
    assert!(dir.join("doc.pdf").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// `\inputminted` finds a file in the TeX tree, as latexminted does with
/// kpsewhich (minted itself reports a file found nowhere).
#[test]
fn input_files_from_the_tex_tree() {
    if !have_minted() {
        eprintln!("minted is not installed: skipped");
        return;
    }
    let dir = setup("tree");
    let (ok, term) = typeset(
        &dir,
        "\\documentclass{article}\n\\usepackage{minted}\n\\begin{document}\n\
         \\inputminted[firstline=1,lastline=40]{text}{article.cls}\n\\end{document}\n",
    );
    no_program_ran(&dir);
    assert!(ok && !term.contains("error"), "{term}");
    assert!(highlighted(&dir).contains("article"), "{term}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn minted2_documents_get_minted_3() {
    if !have_minted() {
        eprintln!("minted is not installed: skipped");
        return;
    }
    let dir = setup("v2");
    // Package options of minted 2 that minted 3 refuses are left out.
    let (ok, term) = typeset(
        &dir,
        &format!(
            "\\documentclass{{article}}\n\\usepackage[outputdir=.,finalizecache,newfloat]{{minted2}}\n\
             \\usemintedstyle{{friendly}}\n\\newminted{{c}}{{frame=single}}\n\
             \\begin{{document}}\n\\begin{{listing}}[h]\n\\begin{{ccode}}\n{CODE}\\end{{ccode}}\n\
             \\caption{{A listing}}\n\\end{{listing}}\n\\listoflistings\n\\end{{document}}\n"
        ),
    );
    assert!(ok && !term.contains("error"), "{term}");
    no_program_ran(&dir);
    let code = highlighted(&dir);
    assert!(code.contains("\\PYG{k+kt}{int}"), "{code}");
    assert!(
        cache_files(&dir)
            .iter()
            .any(|(n, _)| n == "friendly.style.minted")
    );
    // retex's minted2.sty was read, from retex's cache.
    let log: String = std::fs::read_dir(dir.join(".retex"))
        .unwrap()
        .flatten()
        .filter_map(|d| std::fs::read_to_string(d.path().join("doc.log")).ok())
        .collect();
    assert!(log.contains("minted 2 on minted 3 (retex)"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_languages() {
    if !have_minted() {
        eprintln!("minted is not installed: skipped");
        return;
    }
    let dir = setup("langs");
    // A language Pygments knows and retex has no lexer for: a warning at
    // the listing (every pass), the code as it is.
    let (ok, term) = typeset(
        &dir,
        "\\documentclass{article}\n\\usepackage{minted}\n\\begin{document}\n\
         \\begin{minted}{ruby}\nputs [1, 2, 3].sum\n\\end{minted}\n\\end{document}\n",
    );
    assert!(ok, "{term}");
    assert!(term.contains("retex has no lexer for ruby"), "{term}");
    assert!(
        term.contains("open an issue \"minted lexer: ruby\""),
        "{term}"
    );
    assert!(
        term.contains("gitlab.com/severin-lemaignan/retex/-/issues"),
        "{term}"
    );
    assert!(term.contains("doc.tex:6"), "{term}");
    no_program_ran(&dir);
    // A name Pygments does not know: minted's error, with its place.
    let (ok, term) = typeset(
        &dir,
        "\\documentclass{article}\n\\usepackage{minted}\n\\begin{document}\n\
         \\begin{minted}{nosuchlang}\nx\n\\end{minted}\n\\end{document}\n",
    );
    assert!(!ok, "{term}");
    assert!(
        term.contains("Pygments lexer \"nosuchlang\" is unknown"),
        "{term}"
    );
    no_program_ran(&dir);
    // A typo of a lexer retex has: the name it was meant to be.
    let (ok, term) = typeset(
        &dir,
        "\\documentclass{article}\n\\usepackage{minted}\n\\begin{document}\n\
         \\begin{minted}{pyhton}\nx\n\\end{minted}\n\\end{document}\n",
    );
    assert!(!ok, "{term}");
    assert!(term.contains("did you mean \"python\"?"), "{term}");
    let _ = std::fs::remove_dir_all(&dir);
}
