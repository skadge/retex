//! The native `\XC@col@rlet` (`\colorlet`, retex-engine `native/xcolor.rs`)
//! against xcolor's TeX code: the same document runs with and without
//! native macros (`RETEX_NO_NATIVE=1`); the colours defined, their scope,
//! `\xglobal@`, `\lastnamedcs`, the log and the PDF must be identical.
//! Skipped when xcolor is not installed.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

fn have(file: &str) -> bool {
    Command::new("kpsewhich")
        .arg(file)
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

const HEAD: &str = r"\documentclass{article}
\usepackage{xcolor}
\begin{document}
\makeatletter
\newwrite\out \immediate\openout\out=\jobname.res
\def\W#1{\immediate\write\out{#1}}
\def\S#1{\W{#1: [\expandafter\meaning\csname\@backslashchar color@#1\endcsname]
  [\meaning\xglobal@] [\L]}}
\def\C#1#2{\colorlet{#1}{#2}\edef\L{\expandafter\string\lastnamedcs}\R\S{#1}}
\def\R{\edef\L{\L|\meaning\reserved@a|\meaning\reserved@b|\meaning\reserved@c
  |\meaning\reserved@d|\meaning\@let@token}}
\def\nm{b}\def\cl{blue}\newcount\n \n=3 \def\cname{c3}
\colorlet{c3}{red}
";

/// `\color` with a name, in many states.
const COLOR_BODY: &str = r"\def\K#1{\color{#1}\edef\L{\expandafter\string\lastnamedcs}\R
  \W{K #1: [\meaning\current@color] [\meaning\XC@@tmp]
  [\expandafter\meaning\csname\@backslashchar color@.\endcsname]
  [\meaning\XC@current@color] [\meaning\ifXC@@tst] [\L] [\the\dimen@]
  [\expandafter\meaning\csname\@backslashchar color@#1\endcsname]
  [\ifdefined\XC@countmixins\the\XC@countmixins\fi] [\meaning\iterate]
  [\expandafter\meaning\csname\@backslashchar color@XC@mixtmp\endcsname]}}
\K{red!50!blue} a \K{black!30} b \K{cyan!20} c \K{red!50!black!50} d
\K{blue!50!cyan} e \K{red!0.5} f {\dimen@=3pt \K{red!50!green} g}
\K{red} x \K{a} y \K{o o} z {\K{blue} w} v \K{.} u \K{red!50} t \K{undefinedcolor} s
\def\KK{\color[rgb]{0,1,0}}\KK r {\K{c3} q} p
\def\KS{\color {red}}\KS o \def\KT{\color\cl}\KT n
{\blendcolors{!50!white}\K{red} m} {\blendcolors*{!20!black}\K{blue} l}
{\tracingcolors=3 \K{red} k} {\tracingcolors=2 \K{blue} j}
{\afterassignment\relax\K{red} i}
\setbox0\hbox{\K{red}h}\box0
\textcolor{a}{text} \textcolor{blue}{more}
";

const BODY: &str = r"\C{a}{red}
\colorlet{\nm}{\cl}\edef\L{\expandafter\string\lastnamedcs}\S{b}
\C{c}{\csname cl\endcsname}
\C{d\the\n}{c\the\n}
\C{e}{\csname cname\endcsname}
{\C{f}{green}}\S{f}
{\xglobal\C{g}{green}}\S{g}
{\globalcolorstrue\C{h}{a}}\S{h}
\C{i}{red!50}
\C{j}{.}
\C{k}{undefinedcolor}
\colorlet[named]{l}{red}\S{l}
\colorlet{m}[cmyk]{red}\S{m}
\C{n}{-red}
\C{a}{blue}
\C{o o}{red}
\C{p/q.r}{o o}
\C{s}{ red}
\C{t}{red }
\C{u}{}
{\tracingcolors=2 \C{v}{red}}
{\tracingcolors=1 \C{w}{red}}
{\afterassignment\relax\C{x}{red}}
\setbox0\hbox{\C{y}{red}}\S{y}
{\let\xglobal@\relax \C{z}{red}}
\C{A}{B}
\C{red}{blue}
\C{B}{red}
\colorlet {D} {red}\R\S{D}
\colorlet{E}\cl\R\S{E}
\colorlet\nm{red}\R\S{b}
\colorlet{F} {red}\relax\R\S{F}
\C{red}{B}
\C{m1}{red!50}\C{m2}{red!30!blue}\C{m3}{black!25}\C{m4}{red!50!black}
\C{m5}{.}\C{m6}{a!12.5!b}\C{m7}{gray!50!red}\C{m8}{cyan!50!magenta}
\C{m9}{cyan!50}\C{m10}{cyan!50!red}\C{m11}{red!50!blue!50!green!20}
\C{m12}{m11!33.333!m3}\C{m13}{red!0.1}\C{m14}{red!99.99!blue}
\C{m15}{white!50!black}\C{m16}{black!50!white}\C{m17}{green!50!black!50}
\C{m18}{red!50!undefinedcolor}\C{m19}{red!100}\C{m20}{red!0!blue}
\C{m21}{-red!50}\C{m22}{red!-50}\C{m23}{o o!50!red}\C{m24}{m 24!50}
\color{red!50!blue} x\C{m25}{.}\color{black!12} y\C{m26}{.!50!white}
{\globalcolorstrue\C{m27}{red!50}}\S{m27}{\xglobal\C{m28}{red!50}}\S{m28}
\definecolor{dd}{rgb}{0.123456,0.5,1}\C{m29}{dd!50}\C{m30}{dd}
\definecolor{ee}{gray}{0.33333}\C{m31}{ee!50!dd}\C{m32}{dd!50!ee}
\definecolor{ff}{cmyk}{0.1,0.2,0.3,0.4}\C{m33}{ff!50}\C{m34}{ff!50!ee}
\def\N#1#2{\colorlet[named]{#1}{#2}\edef\L{\expandafter\string\lastnamedcs}\R\S{#1}}
\N{n1}{red}\N{n2}{dd}\N{n3}{red!50}\N{n4}{undefinedcolor}\N{n5}{.}
\definecolor[named]{nn}{rgb}{0.5,0.25,1}\N{n6}{nn}\N{n7}{nn!50}
\def\P#1#2{\expandafter\colorlet\expandafter[\@firstofone{named}]{#1}{#2}\R\S{#1}}
\P{n8}{blue}
\textcolor{a}{text} \color{b} more text \color{o o} and \color{z} more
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
fn native_colorlet_matches_tex_code() {
    if !have("xcolor.sty") {
        eprintln!("xcolor not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-xcolor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for tikz in [false, true] {
        compare(&base, tikz);
    }
    if std::env::var_os("RETEX_KEEP_TEST").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}

fn compare(base: &Path, tikz: bool) {
    let mut doc = String::from(HEAD);
    if tikz {
        // pgf's xxcolor: \XC@mcolor applies colour mixins.
        doc = doc.replace(
            "\\usepackage{xcolor}",
            "\\usepackage{tikz}\\usepackage{xxcolor}",
        );
    }
    doc.push_str(BODY);
    doc.push_str(COLOR_BODY);
    if tikz {
        doc.push_str("\\begin{colormixin}{50!white}");
        doc.push_str(COLOR_BODY);
        doc.push_str("\\begin{colormixin}{30!black}");
        doc.push_str(COLOR_BODY);
        doc.push_str("\\end{colormixin}\\end{colormixin}");
    }
    // The same in a group, and with many names.
    writeln!(doc, "{{{BODY}}}").unwrap();
    for i in 0..200 {
        writeln!(
            doc,
            "\\C{{n{i}}}{{{}}}",
            ["red", "blue", "a", "o o", "n7"][i % 5]
        )
        .unwrap();
    }
    doc.push_str("\\immediate\\closeout\\out\n\\end{document}\n");
    let base = base.join(if tikz { "tikz" } else { "xcolor" });
    let (dn, dr) = (base.join("n"), base.join("r"));
    for d in [&dn, &dr] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("x.tex"), &doc).unwrap();
    }
    let (native, debug, pdf_n) = run(&dn, true);
    let (reference, _, pdf_r) = run(&dr, false);
    if !debug.contains("\\XC@col@rlet: (120, 0xa186489d731cf3fe) matched")
        || !debug.contains("xcolor dependencies: 0x0ea0408aa0212562 matched")
    {
        eprintln!("xcolor version without a native \\colorlet; skipped");
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    let ran = debug.matches("XC@col@rlet native").count();
    assert!(ran > 200, "the native code ran {ran} times");
    let ran = debug.matches("[native] color native").count();
    assert!(ran > 10, "the native \\color ran {ran} times");
    assert!(
        reference.contains("n199: ["),
        "no results:\n{reference:.3000}"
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
