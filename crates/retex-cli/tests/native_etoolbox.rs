//! The native `\ifblank` and `\notblank` (retex-engine
//! `native/etoolbox.rs`) against etoolbox's TeX code: the same document
//! runs with and without native macros (`RETEX_NO_NATIVE=1`); random
//! arguments of spaces, braces, control sequences and characters, used
//! directly, after `\expandafter`, in `\edef` and in `\write`, must give
//! identical results. Skipped when etoolbox is not installed.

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

fn arg(r: &mut Rng) -> String {
    let mut s = String::new();
    for _ in 0..r.below(4) {
        s.push_str(
            [
                " ", " ", "  ", "{}", "{ }", "x", "\\relax ", "\\par ", "~", "\\space ", "\\S",
                "\\E", "?", "#", "&",
            ][r.below(15) as usize],
        );
    }
    s
}

const HEAD: &str = r"\documentclass{article}
\usepackage{etoolbox}
\makeatletter
\def\E{}
\begingroup\lccode`\ =`a \lowercase{\endgroup\def\S{ }}
\newwrite\out
\begin{document}
\immediate\openout\out=\jobname.res
";

fn run(dir: &Path, native: bool) -> (String, String) {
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
    (
        res + "\n--- log ---\n" + &log,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn native_ifblank_matches_tex_code() {
    if !have("etoolbox.sty") {
        eprintln!("etoolbox not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-etoolbox-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut doc = String::from(HEAD);
    let mut r = Rng(0x0123_4567_89ab_cdef);
    let n = std::env::var("RETEX_IFBLANK_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(400);
    for k in 0..n {
        let a = arg(&mut r);
        let m = if k % 2 == 0 { "ifblank" } else { "notblank" };
        match k % 5 {
            0 | 1 => writeln!(
                doc,
                "\\immediate\\write\\out{{[\\detokenize{{{a}}}] \\{m}{{{a}}}{{T}}{{F}}}}"
            )
            .unwrap(),
            2 => writeln!(
                doc,
                "\\def\\x{{{a}}}\\edef\\y{{\\expandafter\\{m}\\expandafter{{\\x}}{{T}}{{F}}}}\
                 \\immediate\\write\\out{{\\meaning\\y}}"
            )
            .unwrap(),
            3 => writeln!(
                doc,
                "\\{m}{{{a}}}{{\\immediate\\write\\out{{T}}}}{{\\immediate\\write\\out{{F}}}}"
            )
            .unwrap(),
            _ => writeln!(
                doc,
                "\\edef\\y{{\\expandafter\\noexpand\\{m}{{{a}}}{{T}}{{F}}}}\\immediate\\write\\out{{\\meaning\\y}}"
            )
            .unwrap(),
        }
    }
    // A space token of character code `a` is not skipped.
    doc.push_str(
        "\\immediate\\write\\out{\\expandafter\\ifblank\\expandafter{\\S}{T}{F}\\expandafter\\notblank\\expandafter{\\S\\S}{T}{F}}\n",
    );
    doc.push_str("\\immediate\\closeout\\out\n\\end{document}\n");
    let (dn, dr) = (base.join("n"), base.join("r"));
    for d in [&dn, &dr] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("x.tex"), &doc).unwrap();
    }
    let (native, debug) = run(&dn, true);
    let (reference, _) = run(&dr, false);
    if !common::matched(&debug, "ifblank") {
        eprintln!("etoolbox version without the native \\ifblank; skipped");
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    assert!(reference.starts_with('['), "no results:\n{reference:.2000}");
    for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(native.lines().count(), reference.lines().count());
    if std::env::var_os("RETEX_KEEP_TEST").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}
