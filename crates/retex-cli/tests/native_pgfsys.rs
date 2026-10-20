//! The native `\pgf@sys@bp` and `\pgfsysprotocol@literal` (retex-engine
//! `native/pgfsys.rs`) against pgf's TeX code: the same document runs
//! with and without native macros (`RETEX_NO_NATIVE=1`); random paths
//! (coordinates in several units, large and negative values), buffered
//! protocols and direct calls must give identical PDFs, logs and protocol
//! state. Skipped when pgf is not installed.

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

fn coord(r: &mut Rng) -> String {
    let unit = ["pt", "bp", "cm", "mm", "in", "pt", "pt"][r.below(7) as usize];
    let sign = if r.below(3) == 0 { "-" } else { "" };
    let v = match r.below(4) {
        0 => format!("{}", r.below(10)),
        1 => format!("{}.{}", r.below(100), r.below(100_000)),
        2 => format!("0.{:05}", r.below(100_000)),
        _ if unit == "pt" => format!("{}.{}", r.below(16000), r.below(10)),
        _ => format!("{}.{}", r.below(300), r.below(10)),
    };
    format!("{sign}{v}{unit}")
}

const HEAD: &str = r"\documentclass{article}
\usepackage{tikz}
\begin{document}
\makeatletter
\newwrite\out \immediate\openout\out=\jobname.res
\def\W{\immediate\write\out{[\meaning\pgfsysprotocol@currentprotocol]
  [\meaning\pgfsysprotocol@temp]}}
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
fn native_pgfsys_matches_tex_code() {
    if !have("pgfsys.code.tex") {
        eprintln!("pgf not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-pgfsys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut doc = String::from(HEAD);
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let n = std::env::var("RETEX_PGFSYS_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(60);
    for _ in 0..n {
        doc.push_str("\\begin{pgfpicture}");
        for k in 0..1 + r.below(6) {
            let (a, b) = (coord(&mut r), coord(&mut r));
            if k == 0 {
                write!(doc, "\\pgfpathmoveto{{\\pgfpoint{{{a}}}{{{b}}}}}").unwrap();
            } else if r.below(2) == 0 {
                write!(doc, "\\pgfpathlineto{{\\pgfpoint{{{a}}}{{{b}}}}}").unwrap();
            } else {
                let (c, d) = (coord(&mut r), coord(&mut r));
                write!(
                    doc,
                    "\\pgfpathcurveto{{\\pgfpoint{{{a}}}{{{b}}}}}{{\\pgfpoint{{{c}}}{{{d}}}}}{{\\pgfpoint{{{a}}}{{{d}}}}}"
                )
                .unwrap();
            }
        }
        // A paragraph end resets TeX's count of errors (dimensions too
        // large), which stops the run at 100.
        doc.push_str("\\pgfusepath{stroke}\\W\\end{pgfpicture}\\par\n");
    }
    // Direct calls, buffered and not, and arguments outside the subset.
    doc.push_str(
        r"\def\D#1{\pgf@sys@bp{#1}\W}\def\L#1{\pgfsysprotocol@literal{#1}\W}
\setbox0\hbox{\pgfsysprotocol@bufferedtrue
\D{1pt}\D{-2.5bp}\D{3cm}\D{\pgf@y}\D{16383.99pt}\D{12em}\D{1.5\pgf@x}
\L{q}\L{1 0 0 1 0 0 cm}\L{}\L{a b}
\pgfsysprotocol@bufferedfalse\L{Q}\W
\D{2pt}\L{n}\D{1sp}\D{0.00001pt}\L{S}}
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
    if !common::matched(&debug, "pgfsys") {
        eprintln!("pgf version without the native protocol macros; skipped");
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    assert!(
        reference.contains("[macro:->"),
        "no results:\n{reference:.2000}"
    );
    let bp = debug.matches("pgfsys bp native").count();
    assert!(bp > n as usize, "only {bp} native \\pgf@sys@bp calls");
    for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(native.lines().count(), reference.lines().count());
    assert!(pdf_n == pdf_r, "the PDFs differ");
    if std::env::var_os("RETEX_KEEP_TEST").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}
