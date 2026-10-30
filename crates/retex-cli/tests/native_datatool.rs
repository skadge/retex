//! The native `\__datatool_if_starts_or_ends_with:nnTF` (retex-engine
//! `native/datatool.rs`) against datatool's TeX code: the same document
//! runs with and without native macros (`RETEX_NO_NATIVE=1`); random
//! arguments of characters, spaces, groups and control sequences, with
//! the result, the token lists and the integers the code sets, and
//! `\DTLparse` of currency values, must give identical results. Skipped
//! when datatool is not installed.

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

/// A random argument from a few pieces, so that prefixes and suffixes
/// often match.
fn arg(r: &mut Rng) -> String {
    let mut s = String::new();
    for _ in 0..r.below(5) {
        s.push_str(
            [
                "a", "b", "a", " ", " ", "{a}", "{ }", "{}", "\\relax ", "\\$", "EUR", "~", "1",
                "#", "\\S", "{a b}",
            ][r.below(16) as usize],
        );
    }
    s
}

const HEAD: &str = r"\documentclass{article}
\usepackage{datatool-base}
\begingroup\lccode`\ =`a \lowercase{\endgroup\def\S{ }}
\newwrite\out
\ExplSyntaxOn
\cs_new_protected:Npn \T #1#2
  {
    \__datatool_if_starts_or_ends_with:nnTF {#1} {#2}
      { \immediate\write\out{Y} } { \immediate\write\out{N} }
    \immediate\write\out
      {
        [\tl_to_str:N \l__datatool_prefix_tl |
        \tl_to_str:N \l__datatool_suffix_tl |
        \int_use:N \l__datatool_prefix_int |
        \int_use:N \l__datatool_suffix_int]
      }
  }
\ExplSyntaxOff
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
fn native_starts_or_ends_with_matches_tex_code() {
    if !have("datatool-base.sty") {
        eprintln!("datatool not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-datatool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut doc = String::from(HEAD);
    let mut r = Rng(0x0fed_cba9_8765_4321);
    let n = std::env::var("RETEX_DATATOOL_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(400);
    for k in 0..n {
        let a = arg(&mut r);
        let b = if k % 3 == 0 {
            // A piece of `a`: a prefix or suffix more often than not.
            let cut = r.below(a.len() as u64 + 1) as usize;
            let cut = (0..=cut).rev().find(|&c| a.is_char_boundary(c)).unwrap();
            if k % 2 == 0 {
                a[..cut].to_string()
            } else {
                a[cut..].to_string()
            }
        } else {
            arg(&mut r)
        };
        // Pieces may split a group or a control sequence name: braces
        // must stay balanced, and a cut `\relax` is just other text.
        if b.matches('{').count() != b.matches('}').count() || b.ends_with('\\') {
            continue;
        }
        writeln!(doc, "\\T{{{a}}}{{{b}}}").unwrap();
    }
    for v in [
        "\\$1,234.50",
        "12.3",
        "1.5EUR",
        "\\$ 3",
        "\\pounds2",
        "-\\$4",
    ] {
        writeln!(
            doc,
            "\\DTLparse\\x{{{v}}}\\immediate\\write\\out{{\\meaning\\x}}"
        )
        .unwrap();
    }
    doc.push_str("\\immediate\\closeout\\out\n\\end{document}\n");
    let (dn, dr) = (base.join("n"), base.join("r"));
    for d in [&dn, &dr] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("x.tex"), &doc).unwrap();
    }
    let (native, debug) = run(&dn, true);
    let (reference, _) = run(&dr, false);
    if !common::matched(&debug, "datatool starts or ends with") {
        eprintln!(
            "datatool version without the native starts-or-ends-with; skipped\n{}",
            common::native_lines(&debug, "datatool")
        );
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    assert!(
        reference.starts_with('Y') || reference.starts_with('N'),
        "no results:\n{reference:.2000}"
    );
    for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(native.lines().count(), reference.lines().count());
    if std::env::var_os("RETEX_KEEP_TEST").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}
