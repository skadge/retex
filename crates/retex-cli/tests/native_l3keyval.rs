//! The native `\keyval_parse:nnn` (retex-engine `native/l3keyval.rs`)
//! against expl3's TeX code: the same document runs with and without
//! native macros (`RETEX_NO_NATIVE=1`); for random key–value lists (spaces,
//! braces, commas and equals signs of category 12 and 13, blank items,
//! errors), the result under full expansion, in main control, through
//! `\keys_set:nn`, and after single expansion steps must be identical, as
//! must the log. Skipped when LaTeX is not installed.

mod common;

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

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
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[self.below(v.len() as u64) as usize]
    }
}

const COMMA_A: &str = r"\char_generate:nn{44}{13}";
const EQUAL_A: &str = r"\char_generate:nn{61}{13}";

fn space(r: &mut Rng) -> &'static str {
    r.pick(&["", "", "", "~", "~~"])
}

fn text(r: &mut Rng) -> String {
    match r.below(12) {
        0 => "{}".into(),
        1 => "{~}".into(),
        2 => "{{x}}".into(),
        3 => "{~y~}".into(),
        4 => "{a=b}".into(),
        5 => "{a,b}".into(),
        6 => "x~y".into(),
        7 => r"\relax".into(),
        8 => "{x}y".into(),
        _ => r.pick(&["a", "key", "b1", "zz", "1", ".", "-"]).into(),
    }
}

fn item(r: &mut Rng) -> String {
    let mut s = String::new();
    s.push_str(space(r));
    match r.below(10) {
        0 => {}
        1..=4 => s.push_str(&text(r)),
        _ => {
            s.push_str(&text(r));
            s.push_str(space(r));
            s.push_str(if r.below(4) == 0 { EQUAL_A } else { "=" });
            s.push_str(space(r));
            if r.below(3) > 0 {
                s.push_str(&text(r));
            }
            if r.below(15) == 0 {
                s.push('=');
                s.push_str(&text(r));
            }
        }
    }
    s.push_str(space(r));
    s
}

fn list(r: &mut Rng) -> String {
    let mut s = String::new();
    for k in 0..r.below(6) {
        if k > 0 {
            s.push_str(if r.below(4) == 0 { COMMA_A } else { "," });
        }
        s.push_str(&item(r));
    }
    s
}

const PREAMBLE: &str = r"\documentclass{article}
\begin{document}
\ExplSyntaxOn
\iow_new:N \g_o_iow
\iow_open:Nn \g_o_iow {\jobname.out}
\char_gset_active_eq:nN {44} \scan_stop:
\char_gset_active_eq:nN {61} \scan_stop:
\cs_new_protected:Npn \fa #1 { \iow_now:Nx \g_o_iow { fa:[\tl_to_str:n {#1}] } }
\cs_new_protected:Npn \fb #1#2 { \iow_now:Nx \g_o_iow { fb:[\tl_to_str:n {#1}][\tl_to_str:n {#2}] } }
\keys_define:nn { kvtest }
  {
    unknown .code:n =
      \iow_now:Nx \g_o_iow { key:[\l_keys_key_str][\tl_to_str:n {#1}] }
  }
\cs_new_protected:Npn \T #1
  {
    \tl_set:Nx \l_tmpa_tl { \keyval_parse:nnn { \fa } { \fb } {#1} }
    \iow_now:Nx \g_o_iow { e:[\tl_to_str:N \l_tmpa_tl] }
    \iow_now:Nx \g_o_iow
      { o:[\exp_args:No \tl_to_str:n { \keyval_parse:nnn { \fa } { \fb } {#1} }] }
    \keyval_parse:nnn { \fa } { \fb } {#1}
    \keys_set:nn { kvtest } {#1}
    \iow_now:Nx \g_o_iow { --- }
  }
";

fn have_latex() -> bool {
    Command::new("kpsewhich")
        .arg("latex.ltx")
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

fn run(dir: &Path, native: bool) -> (String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.args([
        "--passes=1",
        "--no-aux-dir",
        "-interaction=nonstopmode",
        "kv.tex",
    ])
    .env("SOURCE_DATE_EPOCH", "0")
    .env("RETEX_NATIVE_DEBUG", "1")
    .current_dir(dir);
    if !native {
        cmd.env("RETEX_NO_NATIVE", "1");
    }
    common::tl_env(&mut cmd);
    let out = cmd.output().unwrap();
    let res = std::fs::read_to_string(dir.join("kv.out")).unwrap_or_default();
    let log = std::fs::read_to_string(dir.join("kv.log")).unwrap_or_default();
    (
        res + "\n--- log ---\n" + &log,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn native_keyval_parse_matches_the_tex_code() {
    if !have_latex() {
        eprintln!("LaTeX not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-l3keyval-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut chunks: Vec<Vec<String>> = vec![
        [
            "",
            "a",
            "a,b",
            "a=b",
            "a=b=c",
            "=b",
            ",,~,",
            "{}",
            "{}=x",
            "~{~a~}~=~{~b~}~",
            "a={b,c},d={e=f}",
            "{{a}}={{b}}",
            r"\fa=1",
            "a=,b=",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
    ];
    let mut r = Rng(0x0dd5_eed5_1234_5678);
    // RETEX_L3KEYVAL_CASES=<n> for a longer run (with `--release`).
    let random: usize = std::env::var("RETEX_L3KEYVAL_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(300);
    let lists: Vec<String> = (0..random).map(|_| list(&mut r)).collect();
    chunks.extend(lists.chunks(30).map(|c| c.to_vec()));
    let (mut total, mut declined) = (0, 0);
    let ks: Vec<usize> = (0..chunks.len()).collect();
    let runs = common::par_map(&ks, |&k| {
        let chunk = &chunks[k];
        let mut doc = String::from(PREAMBLE);
        for l in chunk {
            writeln!(doc, r"\exp_args:Ne \T {{ {l} }}").unwrap();
        }
        doc.push_str(
            r"\iow_now:Nx \g_o_iow { done }
\iow_close:N \g_o_iow
\ExplSyntaxOff
\end{document}
",
        );
        let (dn, dr) = (base.join(format!("n{k}")), base.join(format!("r{k}")));
        for d in [&dn, &dr] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("kv.tex"), &doc).unwrap();
        }
        let (native, debug) = run(&dn, true);
        let (reference, _) = run(&dr, false);
        (native, debug, reference)
    });
    for (k, (native, debug, reference)) in runs.into_iter().enumerate() {
        let chunk = &chunks[k];
        assert!(
            reference.contains("done\n"),
            "document {k}: {reference:.3000}"
        );
        if !common::matched(&debug, "keyval") {
            eprintln!("expl3 version without a native \\keyval_parse:nnn; skipped");
            let _ = std::fs::remove_dir_all(&base);
            return;
        }
        declined += debug.matches("keyval_parse declines").count();
        total += chunk.len();
        for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
            assert_eq!(a, b, "document {k}, line {}", i + 1);
        }
        assert_eq!(native.lines().count(), reference.lines().count());
    }
    assert!(declined < total, "the native code never ran");
    eprintln!("{total} lists, {declined} declined calls");
    if std::env::var_os("RETEX_KEEP_TEST").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}
