//! The native pgfkeys macros (retex-engine `native/pgfkeys.rs`, and pgf's
//! copies of `\@ifnextchar` in `native/latex.rs`) against their TeX code:
//! the same document runs with and without native macros
//! (`RETEX_NO_NATIVE=1`); results, the state left behind, the log and the
//! PDF must be identical. Skipped when TikZ is not installed.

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
\usepackage{tikz}
\begin{document}
\makeatletter
\newwrite\out \immediate\openout\out=\jobname.res
\def\M#1{[\expandafter\meaning\csname#1\endcsname]}
\def\S#1{\immediate\write\out{#1: \the\currentiflevel\space\expandafter\string\lastnamedcs
  \M{pgfkeyscurrentkey}\M{pgfkeyscurrentkeyRAW}\M{pgfkeyscurrentname}%
  \M{pgfkeyscurrentvalue}[\the\pgfkeys@pathtoks][\the\pgfkeys@temptoks]%
  \M{pgfkeys@possiblespace}\M{pgfkeys@possibleslash}\M{pgfkeys@code}%
  \M{pgfkeys@temp}\M{ifpgfkeysaddeddefaultpath}\M{pgfkeysdefaultpath}%
  \M{pgfutil@reserved@a}\M{pgfutil@reserved@b}\M{pgfutil@reserved@c}%
  \M{pgfutil@reserved@d}\M{pgfutil@let@token}}}
\long\def\T#1{\immediate\write\out{#1}}
\pgfkeys{/t/.is family, /t/.cd,
  a/.code={\S{a=#1}}, b/.style={a=#1,a={x}}, c/.initial=0,
  d/.store in=\dval, e/.default=dflt, e/.code={\S{e=#1}},
  f/.value required, f/.code=\S{f=#1},
  g/.code 2 args={\S{g #1|#2}},
  /t/.unknown/.code={\S{unknown \pgfkeyscurrentname=#1}},
  /t/sub/.is family,
  /t/x/y/z/.code={\S{xyz=#1}},
  r/.code={\T{r[\detokenize{#1}]}},
  p/.code={\futurelet\nexttok\shownext}}
\def\shownext{\T{next: \meaning\nexttok, \the\currentiflevel}}
\def\kk{a}
\long\def\BODY{
\pgfkeys{/t/.cd, a=1, a = 2 , a= {3} , a={ 4 }, a=  {{5}}  , a={{6}},
  a={x=y}, a = {,}, ,, a, c=5, c, d={q r}, e, e=E, g={1}{2}, b=bb,
  zzz=9, zzz, /t/sub/zz=1, /t/x/y/z=deep, x/y/z={de ep}}
\S{after}
\pgfkeys{/t/.cd, h/.try=1, a/.try=2, {a}=7, a=\relax, a={##}, \kk=8, \kk ,
  r= { {a} } , r={{{a}}}, r= {{a}}, r={ a }, r=, r= , r={}, r={ }, r={{}},
  r=\@sptoken, r= {a}{b} , r={a} {b}, r=\par, r= a b }
\pgfqkeys{/t}{a=q1,  a  =  q2, p, p=1}
\pgfkeys{/t/.cd, a/.default=dd, a, p/.default=pd, p}
\pgfkeys{/t/a=abs, t/a=rel, /t/c, /t/c=13, /t/c}
\T{c is \pgfkeysvalueof{/t/c}, d is \dval}
\begingroup \pgfkeys{/t/c=99, /t/a=grp} \S{in}\endgroup \S{out}
\T{c is \pgfkeysvalueof{/t/c}}
\pgfkeys{/t/f}
\pgfkeys{/nope/x=1}
\pgfkeys{/t/a/.code=\S{redefined ##1}, /t/a=r}
\pgfkeys{/t/.cd, a/.append code=\S{appended}, a=ap}
\pgfutil@ifnextchar[{\S{y1}\@gobble}{\S{n1}}[ \pgfutil@ifnextchar[{\S{y2}}{\S{n2}}x
\pgfutil@ifnextchar[{\S{y3}\@gobble}{\S{n3}}  [ \pgfutil@ifnextchar a{\S{y4}}{\S{n4}}{a}
\pgf@keys@utilifnextchar[{\S{y5}\@gobble}{\S{n5}}[
\pgfkeys@spdef\x{ {a} }\S{spdef1}\pgfkeys@spdef\x{{{a}}}\S{spdef2}
\pgfkeys@spdef\x{}\S{spdef3}\pgfkeys@spdef\x{ }\S{spdef4}
\pgfkeys@spdef\x{  }\S{spdef5}\pgfkeys@spdef\x{{a} {b}}\S{spdef6}
\def\pgfkeyscurrentkey{/a/b/c}\pgfkeys@split@path\S{split1}
\def\pgfkeyscurrentkey{abc}\pgfkeys@split@path\S{split2}
\def\pgfkeyscurrentkey{/abc}\pgfkeys@split@path\S{split3}
\def\pgfkeyscurrentkey{{a}/{b}/{{c}}}\pgfkeys@split@path\S{split4}
\def\pgfkeyscurrentkey{a//b}\pgfkeys@split@path\S{split5}
\def\pgfkeyscurrentkey{a b/ c /d e}\pgfkeys@split@path\S{split6}
\def\pgfkeyscurrentkey{}\pgfkeys@split@path\S{split7}
\def\pgfkeyscurrentkey{rel}\pgfkeys@add@path@as@needed\S{path1}
\def\pgfkeyscurrentkey{/abs}\pgfkeys@add@path@as@needed\S{path2}
\def\pgfkeyscurrentkey{}\pgfkeys@add@path@as@needed\S{path3}
\def\pgfkeyscurrentkey{{x}}\pgfkeys@add@path@as@needed\S{path4}
\tikzset{every node/.style={inner sep=2pt}}
\tikz\node[draw,fill=red,minimum width=1cm,rotate=10]{A};
\tikz[x=2cm,y=1cm,line width=1pt]\draw[->,blue!50] (0,0) -- (1,1) node[midway,above]{m};
\S{tikz}
}
\BODY
\T{--- direct}
\pgfkeys{/t/.cd, a=1, a = 2 , b=bb, zzz=9, c=7}
\S{direct}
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
fn native_pgfkeys_matches_tex_code() {
    if !have("pgfkeys.code.tex") || !have("tikz.sty") {
        eprintln!("TikZ not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-pgfkeys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (dn, dr) = (base.join("n"), base.join("r"));
    for d in [&dn, &dr] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("x.tex"), DOC).unwrap();
    }
    let (native, debug, pdf_n) = run(&dn, true);
    let (reference, _, pdf_r) = run(&dr, false);
    if !common::matched(&debug, "pgfkeys keys") || !common::matched(&debug, "pgfkeys spdef") {
        eprintln!(
            "pgf version without the native pgfkeys macros; skipped\n{}",
            common::native_lines(&debug, "pgfkeys")
        );
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    for what in [
        "pgfkeys add path",
        "pgfkeys split path",
        "pgfutil ifnextchar",
        "pgfkeys ifnextchar",
    ] {
        assert!(common::matched(&debug, what), "{what} not matched");
    }
    assert!(
        reference.contains("direct: "),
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
