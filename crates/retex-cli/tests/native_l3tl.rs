//! The native `\__tl_trim_spaces:nn` (retex-engine `native/l3tl.rs`)
//! against expl3's TeX code: the same document runs with and without
//! native macros (`RETEX_NO_NATIVE=1`); random token lists of spaces,
//! braced groups, characters and control sequences, trimmed with
//! `\tl_trim_spaces:n` in an `e`-expansion, `\tl_trim_spaces_apply:nN`,
//! `\tl_trim_spaces:N` and l3clist, must give identical results. Skipped
//! when LaTeX is not installed.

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

fn list(r: &mut Rng) -> String {
    let mut s = String::new();
    for _ in 0..r.below(6) {
        s.push_str(
            [
                "~",
                "~",
                "~~",
                "a",
                "b~c",
                "{}",
                "{~}",
                "{~a~}",
                "\\relax",
                "\\par",
                ",",
                "=",
                "\\S",
                "##",
                "\\c_space_tl",
            ][r.below(15) as usize],
        );
    }
    s
}

const HEAD: &str = r"\documentclass{article}
\begin{document}
\ExplSyntaxOn
\iow_new:N \g_o_iow
\iow_open:Nn \g_o_iow {\jobname.res}
\char_set_lccode:nn { 32 } { `a }
\tex_lowercase:D { \cs_set:Npn \S { ~ } }
\cs_set:Npn \U #1 { \cs_set:Npn \Y {#1} }
\cs_set:Npn \T #1
  {
    \tl_trim_spaces_apply:nN {#1} \U
    \iow_now:Nx \g_o_iow
      {
        [\cs_meaning:N \Y]
        [\tl_trim_spaces:n {#1}]
        [\tl_trim_spaces_apply:nN {#1} \tl_to_str:n]
        [\exp_args:No \tl_to_str:n { \tl_trim_spaces:n {#1} }]
      }
    \tl_set:Nn \l_tmpa_tl {#1}
    \tl_trim_spaces:N \l_tmpa_tl
    \clist_set:Nn \l_tmpa_clist { #1 , #1 }
    \iow_now:Nx \g_o_iow
      {
        [\tl_to_str:N \l_tmpa_tl]
        [\clist_count:N \l_tmpa_clist : \tl_to_str:N \l_tmpa_clist]
      }
  }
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
fn native_trim_spaces_matches_tex_code() {
    if !have("latex.ltx") {
        eprintln!("LaTeX not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-l3tl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut doc = String::from(HEAD);
    let mut r = Rng(0x7f4a_7c15_9e37_79b9);
    let n = std::env::var("RETEX_TRIM_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(400);
    for _ in 0..n {
        writeln!(doc, "\\T{{{}}}", list(&mut r)).unwrap();
    }
    // Space tokens of character code `a` are not trimmed.
    doc.push_str(
        "\\exp_args:Ne \\T { \\S a \\S } \\exp_args:Ne \\T { ~ \\S ~ } \\exp_args:Ne \\T { \\S }\n",
    );
    doc.push_str("\\iow_close:N \\g_o_iow\n\\ExplSyntaxOff\n\\end{document}\n");
    let (dn, dr) = (base.join("n"), base.join("r"));
    for d in [&dn, &dr] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("x.tex"), &doc).unwrap();
    }
    let (native, debug) = run(&dn, true);
    let (reference, _) = run(&dr, false);
    if !common::matched(&debug, "trim_spaces")
        && !common::matched(&debug, "trim_spaces (one argument)")
    {
        eprintln!(
            "expl3 version without the native \\__tl_trim_spaces:nn; skipped:\n{}",
            common::native_lines(&debug, "trim")
        );
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    assert!(
        reference.starts_with("[\\long macro:->"),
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
