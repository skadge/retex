//! The native LaTeX kernel macros (retex-engine `native/latex.rs`) against
//! their TeX code: the same document runs with and without native macros
//! (`RETEX_NO_NATIVE=1`); results, the state left behind and the log must
//! be identical. Skipped when LaTeX is not installed.

mod common;

use std::path::Path;
use std::process::Command;

fn have(file: &str) -> bool {
    Command::new("kpsewhich")
        .arg(file)
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

const DOC: &str = r"\documentclass{article}
\begin{document}
\makeatletter
\newwrite\out \immediate\openout\out=\jobname.res
\def\S#1{\immediate\write\out{#1: [\meaning\reserved@a][\meaning\reserved@b]
  [\meaning\reserved@c][\meaning\reserved@d][\meaning\@let@token]}}
\def\A{\@ifnextchar[{\S{a}\@gobble}{\S{b}}}
\def\B#1{\@ifnextchar*{\S{star}\@gobble}{\S{nostar}}#1}
\def\C{\@ifnextchar{ }{\S{s}}{\S{t}}}
\def\D{\@ifnextchar\relax{\S{relax}}{\S{other}}}
\def\E{\kernel@ifnextchar[\@firstofone\@gobble}
\def\F#1{\@ifnextchar#1{\S{yes}}{\S{no}}}
\long\def\BODY{
\A[x] \A x \A  [x] \A{[}
\B{*} \B{x} \B{ *}
\C x \C{}
\D\relax \D\par \D{}
\E[{\S{e1}}] \E x
\F{=}= \F{a}b \F{\A}\A[q] \F{\@sptoken}\@sptoken
\expandafter\A\@sptoken x
\def\G{\@ifnextchar(\H\I}\def\H(##1){\S{paren ##1}}\def\I{\S{noparen}}
\G(1) \G (2) \G x
{\let\reserved@a\relax \A[y] \S{in}}\S{out}
{\afterassignment\relax\A[z]}
\@ifstar{\S{star2}}{\S{nostar2}}* \@ifstar{\S{star3}}{\S{nostar3}}x
\newcommand\opt[2][d]{\S{opt ##1 ##2}}\def\O{\opt{a}\opt[b]{c}\opt [e]{f}}\O
}
\BODY
\immediate\write\out{--- direct}
\A[x] \A x \C x \E[{\S{e1}}] \O
\immediate\closeout\out
\end{document}
";

fn run(dir: &Path, native: bool) -> (String, String, Vec<u8>) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.args([
        "--no-aux-dir",
        "--passes=1",
        "-interaction=nonstopmode",
        "x.tex",
    ])
    .current_dir(dir)
    .env("SOURCE_DATE_EPOCH", "0")
    .env("RETEX_NATIVE_DEBUG", "1");
    if !native {
        cmd.env("RETEX_NO_NATIVE", "1");
    }
    common::tl_env(&mut cmd);
    let out = cmd.output().unwrap();
    let res = std::fs::read_to_string(dir.join("x.res")).unwrap_or_default();
    let log = std::fs::read_to_string(dir.join("x.log")).unwrap_or_default();
    let pdf = std::fs::read(dir.join("x.pdf")).unwrap_or_default();
    (
        res + "\n--- log ---\n" + &log,
        String::from_utf8_lossy(&out.stderr).into_owned(),
        pdf,
    )
}

#[test]
fn native_latex_kernel_matches_tex_code() {
    if !have("latex.ltx") {
        eprintln!("LaTeX not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-latex-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (dn, dr) = (base.join("n"), base.join("r"));
    for d in [&dn, &dr] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("x.tex"), DOC).unwrap();
    }
    let (native, debug, pdf_n) = run(&dn, true);
    let (reference, _, pdf_r) = run(&dr, false);
    if !common::matched(&debug, "ifnextchar") {
        eprintln!("LaTeX version without the native \\@ifnextchar; skipped");
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    assert!(
        reference.contains("opt b c"),
        "no results:\n{reference:.2000}"
    );
    for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(native.lines().count(), reference.lines().count());
    assert!(pdf_n == pdf_r, "the PDFs differ");
    if std::env::var_os("RETEX_KEEP_TEST").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}
