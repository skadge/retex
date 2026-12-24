//! The native LaTeX kernel macros (retex-engine `native/latex.rs`) against
//! their TeX code: the same document runs with and without native macros
//! (`RETEX_NO_NATIVE=1`); results, the state left behind and the log must
//! be identical. Skipped when LaTeX is not installed.

use crate::common;
use crate::common::have;
use crate::run_with_pdf;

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
    let (native, debug, pdf_n) = run_with_pdf(&dn, true);
    let (reference, _, pdf_r) = run_with_pdf(&dr, false);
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
