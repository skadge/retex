//! The native l3fp implementations (`retex-engine/src/native/l3fp.rs`)
//! against l3fp's TeX code: the same LaTeX document, with and without
//! `RETEX_NO_NATIVE`, must write the same results. The document evaluates
//! random expressions of the native subset (with ties, extreme exponents
//! and random spaces), edge cases, and expressions outside the subset
//! (which must fall back to TeX), with every kind of expansion. In the
//! native run, a copy of `\__fp_parse:n` and `\__fp_to_decimal_dispatch:w`
//! with one more expansion step (a different definition, so TeX code)
//! checks the results token by token, category codes included. Skipped
//! when LaTeX is not installed.

mod common;

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

/// A small deterministic generator (xorshift64*).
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
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len() as u64) as usize]
    }
    fn digits(&mut self, n: u64) -> String {
        (0..n)
            .map(|_| char::from(b'0' + self.below(10) as u8))
            .collect()
    }
}

/// Spaces, sometimes (l3fp ignores them everywhere).
fn sp(r: &mut Rng) -> &'static str {
    if r.chance(15) {
        r.pick(&[" ", "  "])
    } else {
        ""
    }
}

fn literal(r: &mut Rng) -> String {
    let mut s = match r.below(10) {
        0 | 1 => r
            .pick(&[
                "0", "1", "2", "3", "7", "10", "100", "0.5", "0.1", "00", "0.0", ".5", "5.",
            ])
            .to_string(),
        2..=4 => {
            // 16 digits and a tie, or nearly.
            let mut s = (1 + r.below(9)).to_string() + &r.digits(15);
            s += r.pick(&["5", "50", "500000000001", "49999", "51", "4", "6", "5000"]);
            let dot = r.below(s.len() as u64 + 1) as usize;
            if dot < s.len() {
                s.insert(dot, '.');
            }
            s
        }
        _ => {
            let ip = r.below(9);
            let ip = r.digits(ip);
            let fp = r.below(11);
            let fp = r.digits(fp);
            match (ip.is_empty(), fp.is_empty()) {
                (true, true) => "1".into(),
                (_, true) => ip,
                _ => format!("{ip}.{fp}"),
            }
        }
    };
    if r.chance(30) {
        let e: i64 = match r.below(3) {
            0 => r.below(41) as i64 - 20,
            1 => r.below(801) as i64 - 400,
            _ => r.below(20021) as i64 - 10010,
        };
        let sign = if e < 0 { "" } else { r.pick(&["", "+"]) };
        s = format!("{s}{}{sign}{e}", r.pick(&["e", "E"]));
    }
    // Spaces inside the number.
    let mut out = String::new();
    for c in s.chars() {
        out.push(c);
        if r.chance(3) {
            out.push(' ');
        }
    }
    out
}

fn expr(r: &mut Rng, depth: u32, out: &mut String) {
    let k = r.below(100);
    out.push_str(sp(r));
    if depth == 0 || k < 30 {
        out.push_str(&literal(r));
    } else if k < 40 {
        out.push_str(r.pick(&["-", "+", "-", "--"]));
        expr_atom(r, depth - 1, out);
    } else if k < 50 {
        out.push('(');
        expr(r, depth - 1, out);
        out.push(')');
    } else if k < 60 {
        // Ties in products and quotients.
        out.push_str(&((1 + r.below(9)).to_string() + &r.digits(15)));
        out.push_str(r.pick(&["*", "/"]));
        out.push_str(r.pick(&["4", "8", "0.4", "2.5", "1.6", "0.5", "0.125", "3", "1.5"]));
    } else if k < 70 {
        // Functions; zeros of both signs for the ties of min and max.
        let f = r.pick(&["abs", "min", "max", "round", "round", "max", "min", "sqrt"]);
        out.push_str(f);
        out.push('(');
        let n = match f {
            "abs" | "sqrt" => 1,
            "round" => 1 + r.below(2),
            _ => 1 + r.below(4),
        };
        for i in 0..n {
            if i > 0 {
                out.push(',');
                out.push_str(sp(r));
            }
            if f == "round" && i == 1 {
                let places = r.below(41) as i64 - 20;
                out.push_str(&places.to_string());
            } else if f != "round" && r.chance(30) {
                out.push_str(r.pick(&["0", "-0", "+0", "0*-1", "1-1"]));
            } else {
                expr(r, depth - 1, out);
            }
        }
        out.push(')');
    } else if k < 76 {
        // Variables and constants (\T sets \l_tmpb_fp itself).
        out.push_str(r.pick(&[
            "\\l_tmpa_fp",
            "\\l_va_fp",
            "\\l_vb_fp",
            "\\l_vz_fp",
            "\\l_vn_fp",
            "\\c_pi_fp",
            "\\c_one_fp",
            "\\c_zero_fp",
        ]));
    } else if k < 82 {
        // Comparisons, chained sometimes.
        expr_atom(r, depth - 1, out);
        for _ in 0..1 + r.below(2) {
            out.push_str(r.pick(&[
                "<", ">", "=", "<=", ">=", "!=", "!<", "!>", "<>", "==", "=<",
            ]));
            out.push_str(sp(r));
            expr_atom(r, depth - 1, out);
        }
    } else if k < 86 {
        expr_atom(r, depth - 1, out);
        out.push_str(r.pick(&["&&", "||"]));
        expr_atom(r, depth - 1, out);
    } else if k < 89 {
        expr_atom(r, depth - 1, out);
        out.push('?');
        expr_atom(r, depth - 1, out);
        out.push(':');
        expr_atom(r, depth - 1, out);
    } else if k < 91 {
        out.push('!');
        expr_atom(r, depth - 1, out);
    } else {
        // Operands of a binary operator are parenthesized, except for
        // literals: the precedences are tested by the literals' chains.
        expr_atom(r, depth - 1, out);
        out.push_str(sp(r));
        out.push_str(r.pick(&["+", "-", "*", "/"]));
        if r.chance(10) {
            out.push('-');
        }
        expr_atom(r, depth - 1, out);
        if r.chance(30) {
            out.push_str(r.pick(&["+", "-", "*", "/"]));
            out.push_str(&literal(r));
        }
    }
    out.push_str(sp(r));
}

fn expr_atom(r: &mut Rng, depth: u32, out: &mut String) {
    if depth == 0 || r.chance(50) {
        out.push_str(&literal(r));
    } else {
        out.push('(');
        expr(r, depth, out);
        out.push(')');
    }
}

const EDGE: &[&str] = &[
    "0",
    "-0",
    "0*-1",
    "1-1",
    "-1+1",
    "-0-0",
    "-0+-0",
    "0+-0",
    "0/-3",
    "-(0)",
    "+-0",
    "1234567890123456.5",
    "1234567890123457.5",
    "1234567890123456.5000000000000000000000001",
    "0.99999999999999995",
    "0.99999999999999994999",
    "9999999999999999.5",
    "1+5e-16",
    "1+1.5e-15",
    "1-5e-17",
    "1-5.0000001e-17",
    "1.000000000000001/4",
    "1.000000000000003/4",
    "1e16+1",
    "1e16-1",
    "1-1e-30",
    "1/3",
    "2/3",
    "1/3*3",
    "2/-3*4",
    "1-2-3",
    "1/2/3",
    "1 000 . 5",
    "5.e3",
    ". 5",
    "-.5",
    "1e1 0",
    "1e0003",
    "1e-0",
    "123456789012345678901234567890",
    "0.000000000000000000000000000001234567890123456789",
    "1e9989",
    "-1e-9989",
    "9.999999999999999e9989",
    "1e9990",
    "1e9991",
    "1e9999",
    "1e10000",
    "9.9999999999999999e9999",
    "1e-9989",
    "1e-9990",
    "1e-10001",
    "1e-10002",
    "1e5000*1e5000",
    "1e5000*1e4999",
    "1e-5000*1e-5000",
    "1e-5000/1e5001",
    "1e9999*10",
    "1e-9999/1e5",
    "1e99999",
    "1e-99999",
    "0e99999",
    "1e1000000000",
    "1/0",
    "-1/0",
    "0/0",
    "1/(1-1)",
    "1/-0",
    // Outside the subset: the TeX code runs.
    "2(3)",
    "(2)3",
    "(1)(2)",
    "2 3",
    "1.2.3",
    "1..2",
    "1e5e3",
    "1e+-3",
    "1e--3",
    "1em",
    "2pt",
    "2**3",
    "2^3",
    "1<2",
    "1=1",
    "1!=2",
    "1?2:3",
    // Functions.
    "abs(-0)",
    "abs(-3.5)",
    "-abs(-2)",
    "abs(-3)*2",
    "abs(min(-1,-2))",
    "max(-0,0)",
    "max(0,-0)",
    "min(0,-0)",
    "min(-0,0)",
    "max(-1,-0,0,-0)",
    "min(1,0,-0,0)",
    "max(1)",
    "min(3,1,2)",
    "max(2,3)*min(4,5)",
    "round(2.5)",
    "round(3.5)",
    "round(-2.5)",
    "round(0.5)",
    "round(-0.5)",
    "round(-0.4)",
    "round(2.345, 2)",
    "round(1.2355,3)",
    "round(15,-1)",
    "round(25,-1)",
    "round(5, -1)",
    "round(123.456,-5)",
    "round(9999999999999999,-1)",
    "round(0.000123456789,20)",
    "round(1,1000)",
    "round(1,-1000)",
    "round(1,1001)",
    "round((1+2)/7, 2+1)",
    "round(2.5, -0)",
    "round(0)",
    "round(-0, 3)",
    "round(0.4)+1",
    "-round(0.4)",
    "--round(0.4)",
    "+round(0.4)",
    "(round(-0.4))",
    "round(0.4)*2",
    "max(round(0.4),1)",
    "abs(round(-0.4))",
    "round(round(0.4))",
    // Functions outside the subset.
    "abs 3",
    "abs (1)",
    "a b s(1)",
    "ABS(1)",
    "max()",
    "abs(1,2)",
    "round(1,2,3)",
    "round(1.5, 0.5)",
    "round(1, 1e9)",
    "trunc(1.5)",
    "2abs(1)",
    "abs(1)(2)",
    "(1,2)",
    "sqrt(2)",
    "sqrt(-0)",
    "sqrt(0)",
    "sqrt(-1)",
    "sqrt(4)*2",
    "sqrt(1e-9999)",
    "sqrt(1e9989)",
    "sqrt(round(0.4))",
    "sqrt(9999999999999999)",
    "sqrt(1.000000000000001)",
    "sin(1)",
    "exp(1)",
    "pi",
    "deg",
    "nan",
    "inf",
    "-inf",
    "1+inf",
    "\\c_pi_fp",
    "\\c_one_fp*3",
    "\\l_tmpa_fp+1",
    "\\l_tmpa_int+1",
    "\\fp_eval:n{1/3}*3",
    "\\pi/2",
];

/// The tests of each expression: the internal value, `\fp_eval:n` under
/// e-, f- and full (number) expansion, `\fpeval`, `\fp_use:N`, and single
/// expansion steps.
const PREAMBLE: &str = r"\documentclass{article}
\begin{document}
\ExplSyntaxOn
\iow_new:N \g_o_iow
\iow_open:Nn \g_o_iow {\jobname.out}
\fp_set:Nn \l_tmpa_fp { 1.5 }
\fp_new:N \l_va_fp \fp_set:Nn \l_va_fp { 123456789.123456789 }
\fp_new:N \l_vb_fp \fp_set:Nn \l_vb_fp { 1/3 }
\fp_new:N \l_vz_fp \fp_set:Nn \l_vz_fp { -0 }
\fp_new:N \l_vn_fp \fp_set:Nn \l_vn_fp { -7e300 }
\int_new:N \g_cmp_int
\int_set:Nn \l_tmpa_int { 7 }
\cs_new:Npn \refparse #1
  {
    \exp:w \exp_end_continue_f:w
    \exp:w
      \group_align_safe_begin:
      \exp_after:wN \group_align_safe_end:
      \exp_after:wN \__fp_parse_after:ww
      \exp:w
        \__fp_parse_operand:Nw \c__fp_prec_end_int
        \__fp_parse_expand:w #1
        \s__fp_expr_mark \__fp_parse_infix_end:N
      \s__fp_expr_stop
    \exp_end:
  }
\cs_new:Npn \refdispatch #1
  {
    \exp:w \exp_end_continue_f:w
    \__fp_change_func_type:NNN #1 \__fp_to_decimal:w \__fp_to_decimal_recover:w #1
  }
\cs_new:Npn \refeval #1
  { \exp_after:wN \refdispatch \exp:w \exp_end_continue_f:w \refparse {#1} }
\int_new:N \g_bad_int
\cs_new_protected:Npn \T #1
  {
    \tl_set:Nx \l_tmpa_tl { \exp_not:f { \__fp_parse:n {#1} } }
    \tl_set:Nf \l_tmpb_tl { \fp_eval:n {#1} }
    \fp_set:Nn \l_tmpb_fp {#1}
    \iow_now:Nx \g_o_iow
      {
        [\tl_to_str:n {#1}] ~ \tl_to_str:N \l_tmpa_tl
        ~|~ \fp_eval:n {#1}
        ~|~ \tl_to_str:N \l_tmpb_tl
        ~|~ \fpeval {#1}
        ~|~ \fp_use:N \l_tmpb_fp
        ~|~ \exp_args:No \tl_to_str:n { \__fp_parse:n {#1} }
        ~|~ \exp_args:No \tl_to_str:n { \fp_eval:n {#1} }
        ~|~ \exp_after:wN \exp_after:wN \exp_after:wN \tl_to_str:n
          \exp_after:wN \exp_after:wN \exp_after:wN { \fp_eval:n {#1} }
      }
    \tl_set:Nx \l_tmpb_tl { \exp_not:f { \refparse {#1} } }
    \tl_if_eq:NNF \l_tmpa_tl \l_tmpb_tl
      {
        \int_gincr:N \g_bad_int
        \iow_now:Nx \g_o_iow { BAD: ~ \tl_to_str:n {#1} }
      }
    \iow_now:Nx \g_o_iow
      {
        cmp:~\fp_compare:nTF {#1} {T} {F}
        \fp_compare:nNnTF {#1} < {1} {<} {}
        \fp_compare:nNnTF {#1} = {\l_tmpa_fp} {=} {}
        \fp_compare:nNnTF {\l_vb_fp} > {#1} {>} {}
      }
    \tl_set:Nx \l_tmpa_tl { \fp_eval:n {#1} }
    \tl_set:Nx \l_tmpb_tl { \refeval {#1} }
    \tl_if_eq:NNF \l_tmpa_tl \l_tmpb_tl
      {
        \int_gincr:N \g_bad_int
        \iow_now:Nx \g_o_iow { BAD: ~ \tl_to_str:n {#1} }
      }
  }
";

const POSTAMBLE: &str = r"\ExplSyntaxOn
\iow_now:Nx \g_o_iow { mismatches: ~ \int_use:N \g_bad_int }
\iow_now:Nx \g_o_iow { number: ~ \int_eval:n { \fp_eval:n { 1.5 * 4 } + 1 } }
\iow_close:N \g_o_iow
\ExplSyntaxOff
\end{document}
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
        "fp.tex",
    ])
    .env("SOURCE_DATE_EPOCH", "0")
    .env("RETEX_NATIVE_DEBUG", "1")
    .current_dir(dir);
    if !native {
        cmd.env("RETEX_NO_NATIVE", "1");
    }
    common::tl_env(&mut cmd);
    let out = cmd.output().unwrap();
    let res = std::fs::read_to_string(dir.join("fp.out")).unwrap_or_else(|_| {
        panic!(
            "no output:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (res, String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn native_l3fp_matches_the_tex_code() {
    if !have_latex() {
        eprintln!("LaTeX not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-l3fp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut doc = String::from(PREAMBLE);
    for e in EDGE {
        writeln!(doc, "\\T{{{e}}}\\noindent\\par").unwrap();
    }
    let deep = |n: usize| format!("{}1{}", "(".repeat(n), ")".repeat(n));
    for n in [100, 101, 300] {
        writeln!(doc, "\\T{{{}}}\\noindent\\par", deep(n)).unwrap();
    }
    let mut r = Rng(0x5eed_1234_abcd_0001);
    // RETEX_L3FP_CASES=<n> for a longer run (with `--release`).
    let random = std::env::var("RETEX_L3FP_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(300);
    for _ in 0..random {
        let mut s = String::new();
        let depth = [1, 2, 3, 4, 6][r.below(5) as usize];
        expr(&mut r, depth, &mut s);
        writeln!(doc, "\\T{{{s}}}\\noindent\\par").unwrap();
    }
    // Outside expl3 syntax: real spaces, and LaTeX's \fpeval.
    doc.push_str("\\ExplSyntaxOff\n");
    for e in [
        "1 + 2 * 3",
        " - ( 0.5 - 0.25 ) / 4e2 ",
        "1 000 000 * 3",
        "round( 2.5 , 1 )",
    ] {
        writeln!(doc, "\\T{{{e}}}\\noindent\\par").unwrap();
    }
    // Category 12 letters.
    for e in ["1e3*2", "round(2.5)", "max(1, 2E1)"] {
        writeln!(
            doc,
            "\\ExplSyntaxOn\\exp_args:Ne\\T{{\\tl_to_str:n{{{e}}}}}\\ExplSyntaxOff"
        )
        .unwrap();
    }
    doc.push_str(POSTAMBLE);
    // The two runs side by side, each in a directory of its own.
    let (dt, dn) = (dir.join("t"), dir.join("n"));
    for d in [&dt, &dn] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("fp.tex"), &doc).unwrap();
    }
    let ((tex, _), (native, debug)) = std::thread::scope(|s| {
        let t = s.spawn(|| run(&dt, false));
        let n = run(&dn, true);
        (t.join().unwrap(), n)
    });
    let lines = 2 * (EDGE.len() + 3 + random + 4 + 3) + 2;
    assert_eq!(
        tex.lines().count(),
        lines,
        "last line: {:.300}",
        tex.lines().last().unwrap_or("")
    );
    for (i, (a, b)) in tex.lines().zip(native.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    if common::macro_matched(&debug, "__fp_parse:n")
        && common::macro_matched(&debug, "__fp_to_decimal_dispatch:w")
    {
        assert!(
            native.contains("mismatches: 0\n"),
            "{:.300}",
            native.lines().rev().nth(1).unwrap_or("")
        );
    } else {
        eprintln!("l3fp's definitions differ from the native ones: only the fallback was tested");
    }
    assert!(native.contains("number: 7\n"));
    let _ = std::fs::remove_dir_all(&dir);
}
