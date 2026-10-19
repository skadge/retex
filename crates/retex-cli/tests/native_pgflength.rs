//! The native `\pgfmathsetlength` and `\pgfmathaddtolength` (retex-engine
//! `native/pgflength.rs`) against pgf's TeX code: the same document runs
//! with and without native macros (`RETEX_NO_NATIVE=1`); random
//! expressions assigned to and added to dimension registers, quick
//! assignments (`+…`), first tokens that are macros, overflows and groups
//! must give identical registers, macros, PDFs and logs. Skipped when pgf
//! is not installed.

mod common;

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

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn operand(r: &mut Rng) -> String {
    match r.below(9) {
        0 => "\\pgf@x".into(),
        1 => "\\D".into(),
        2 => "0.5\\pgf@y".into(),
        3 => "\\N".into(),
        _ => {
            let unit = ["pt", "bp", "cm", "mm", "in", "em", "", "", "sp"][r.below(9) as usize];
            let v = match r.below(4) {
                0 => format!("{}", r.below(10)),
                1 => format!("{}.{}", r.below(100), r.below(100_000)),
                2 => format!("0.{:05}", r.below(100_000)),
                _ => format!("{}.{}", r.below(40), r.below(10)),
            };
            format!("{v}{unit}")
        }
    }
}

fn expr(r: &mut Rng) -> String {
    let mut s = String::new();
    if r.below(5) == 0 {
        s.push('-');
    }
    s.push_str(&operand(r));
    for _ in 0..r.below(3) {
        s.push_str(["+", "-", "*", "/", " + "][r.below(5) as usize]);
        s.push_str(&operand(r));
    }
    s
}

const HEAD: &str = r"\documentclass{article}
\usepackage{tikz}
\newdimen\D
\def\N{2.5}
\def\P{+3pt}
\def\Q{4pt}
\def\E{}
\makeatletter
\newwrite\out
\def\W{\immediate\write\out{[\the\D][\the\pgf@x][\meaning\pgfmath@next]
  [\meaning\pgfmathresult][\ifpgfmathunitsdeclared u\fi]}}
\def\S#1{\pgfmathsetlength\D{#1}\W}
\def\A#1{\pgfmathaddtolength\D{#1}\W}
\begin{document}
\immediate\openout\out=\jobname.res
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
fn native_pgflength_matches_tex_code() {
    if !have("pgfmathcalc.code.tex") {
        eprintln!("pgf not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-pgflength-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut doc = String::from(HEAD);
    doc.push_str("\\pgf@x=1.25pt \\pgf@y=-3pt\n");
    let mut r = Rng(0x2545_f491_4f6c_dd1d);
    let n = std::env::var("RETEX_PGFLENGTH_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(300);
    for k in 0..n {
        let e = expr(&mut r);
        match k % 4 {
            0 | 1 => writeln!(doc, "\\S{{{e}}}").unwrap(),
            2 => writeln!(doc, "\\A{{{e}}}").unwrap(),
            _ => writeln!(doc, "\\pgfmathsetlength\\pgf@x{{{e}}}\\W").unwrap(),
        }
        if k % 20 == 19 {
            // A paragraph's end resets TeX's count of errors (overflows),
            // which stops the run at 100.
            doc.push_str("\\noindent\\par\n");
        }
    }
    // Quick assignments, first tokens that are macros, overflows, groups,
    // spaces after, and arguments outside the subset.
    doc.push_str(
        r"\S{+2pt}\S{\P}\S{\Q*2}\S{\E 3pt}\S{\N pt}\S{ 4pt}\A{+1pt}
\S{16000pt}\A{16000pt}\W\A{-16000pt}\S{-16383pt}\A{-1000pt}\W
\S{1}\S{2*3}\S{1e2}\S{sin(30)*1cm}\S{max(1pt,2pt)}
{\S{7pt}\A{1pt}}\W
\setbox0\hbox{\pgfmathsetlength\D{5pt} x\pgfmathaddtolength\D{1pt}  y\W}
\S{(1+2)*3pt}\S{1pt/3}\S{-0.00001pt}\S{1sp}\S{\pgf@x*\pgf@x}
\immediate\closeout\out
\end{document}
",
    );
    let (dn, dr) = (base.join("n"), base.join("r"));
    for d in [&dn, &dr] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("x.tex"), &doc).unwrap();
    }
    let (native, debug, pdf_n) = run(&dn, true);
    let (reference, _, pdf_r) = run(&dr, false);
    if !common::matched(&debug, "pgfmathsetlength") {
        eprintln!("pgf version without the native \\pgfmathsetlength; skipped");
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    let natives = debug.matches("pgfmathsetlength native").count();
    assert!(natives > n / 2, "only {natives} native calls");
    assert!(
        reference.contains("[macro:->"),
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
