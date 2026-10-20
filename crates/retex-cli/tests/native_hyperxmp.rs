//! The native `\hyxmp@add@to@xml` (retex-engine `native/hyperxmp.rs`)
//! against hyperxmp's TeX code: the same document runs with and without
//! native macros (`RETEX_NO_NATIVE=1`), and the XML it builds, the
//! `\lccode`s, counters and macros inside and after each call must be
//! identical, as must the PDF and the log. Skipped when hyperxmp is not
//! installed.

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
\usepackage{hyperref}
\usepackage{hyperxmp}
\hypersetup{
  pdftitle={A Title with Ünïcödé, _underscores_ and \& symbols},
  pdfauthor={Ann Author, Bob Bauthor},
  pdfkeywords={one, two, three},
  pdflang={en-US},
  pdfcopyright={Copyright (C) 2026 by Nobody},
  pdfcontactemail={ann@example.org},
}
\makeatletter
\newwrite\out \immediate\openout\out=\jobname.res
\def\W#1{\immediate\write\out{#1}}
\def\codes{\the\lccode`A,\the\lccode`a,\the\lccode`\_,\the\lccode3,\the\lccode21,%
  \the\lccode`\ ,\the\lccode255,\the\lccode256,\the\lccode300,\the\lccode 1000,%
  \the\lccode 2000,\the\lccode 3000,\the\lccode 4000,\the\lccode 66,%
  \the\lccode 65535,\the\lccode 65536,\the\lccode 70000}
\def\state{[\codes] [\the\@hyxmp@count,\the\@tempcntb] [\meaning\iterate]
  [\meaning\hyxmp@new@xml]}
\makeatother
\begin{document}
\makeatletter
\W{start \state}
\hyxmp@add@to@xml{Plain_Text ABC}
\W{top \state}
\hyxmp@add@to@xml{[\codes] [\the\@hyxmp@count,\the\@tempcntb] [\meaning\iterate]}
\W{inside [\meaning\hyxmp@new@xml]}
{\lccode 4000=1 \hyxmp@add@to@xml{\directlua{tex.setlccode('global', 66, 3)
  tex.setlccode('global', 4000, 5)}[\codes]}\W{lua [\meaning\hyxmp@new@xml]}}
\W{after lua \state}
{\lccode`A=5 \lccode 300=7 \lccode 2000=9 \global\lccode 3000=11
 \@hyxmp@count=3 \@tempcntb=4 \def\iterate{x}%
 \hyxmp@add@to@xml{\space In_group \relax}\W{in \state}
 \begingroup\hyxmp@add@to@xml{Nested}\W{nested \state}\endgroup
 \W{after nested \state}}
\W{after \state}
{\hyxmp@unicodetexfalse \hyxmp@add@to@xml{Eight bit}\W{8bit \state}}
\W{after 8bit \state}
{\afterassignment\relax \hyxmp@add@to@xml{After assignment}\W{aa \state}}
$\hyxmp@add@to@xml{Math}\W{math \state}$
\setbox0\hbox{\hyxmp@add@to@xml{In a box}\W{box \state}}
\edef\x{\noexpand\hyxmp@add@to@xml{Edef}}\x
\W{xml [\meaning\hyxmp@xml]}
\W{end \state}
\makeatother
Some text.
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
    let pdf = std::fs::read(dir.join("x.pdf")).unwrap_or_default();
    let log = std::fs::read_to_string(dir.join("x.log")).unwrap_or_default();
    let _ = String::from_utf8_lossy(&out.stderr);
    (
        res + "\n--- log ---\n" + &log,
        String::from_utf8_lossy(&out.stderr).into_owned(),
        pdf,
    )
}

#[test]
#[ignore = "slow (40 s): cargo xtask ci --full"]
fn native_hyperxmp_matches_tex_code() {
    let keep = std::env::var_os("RETEX_KEEP_TEST").is_some();
    if !have("hyperxmp.sty") || !have("hyperref.sty") {
        eprintln!("hyperxmp not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-hyperxmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (dn, dr) = (base.join("n"), base.join("r"));
    for d in [&dn, &dr] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("x.tex"), DOC).unwrap();
    }
    let ((native, debug, pdf_n), (reference, _, pdf_r)) = std::thread::scope(|s| {
        let n = s.spawn(|| run(&dn, true));
        let r = run(&dr, false);
        (n.join().unwrap(), r)
    });
    if !common::macro_matched(&debug, "hyxmp@add@to@xml") {
        eprintln!("hyperxmp version without a native \\hyxmp@add@to@xml; skipped");
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    assert!(reference.contains("end ["), "no results:\n{reference}");
    for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(native.lines().count(), reference.lines().count());
    assert!(pdf_n == pdf_r, "the PDFs differ");
    if !keep {
        let _ = std::fs::remove_dir_all(&base);
    }
}
