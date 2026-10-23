//! The native l3regex operations (retex-engine `native/l3regex.rs`)
//! against l3regex's TeX code: the same documents run with and without
//! natives (`RETEX_NO_NATIVE=1`) and must give identical logs. After each
//! operation the log gets everything the operation leaves behind: the
//! result (tokens with their categories, through Lua), the global
//! variables l3regex sets, the auxiliary macros of the mapping functions,
//! `\lastnamedcs` and the first entries of l3regex's intarrays. Fixed
//! cases cover every operation, long token lists (`\tl_build_…` levels),
//! chains of matches (nested replays), empty matches, the replacement
//! escapes, regex cases, and the paths that decline (errors, unbalanced
//! results); random cases mix regexes of the supported syntax (and some
//! that decline) with token lists of every category. Skipped when LaTeX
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
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[self.below(v.len())]
    }
}

/// Writes a token list with every category (Lua: `token.scan_toks`).
const DUMP_LUA: &str = r"function rxtoks(t)
  local out = {}
  for _, k in ipairs(t) do
    if k.csname then
      if k.active then out[#out+1] = '~' .. k.csname
      else out[#out+1] = '\\' .. k.csname .. ' ' end
    else
      out[#out+1] = k.cmdname:sub(1,2) .. ':' .. k.mode
    end
  end
  texio.write_nl('log', '  [' .. table.concat(out, ' ') .. ']')
end
";

const HEAD: &str = r"\documentclass{article}
\directlua{dofile('rxdump.lua')}
\ExplSyntaxOn
\cs_new_protected:Npn \rxshowtoks:N #1
  {
    \iow_log:e { \token_to_str:N #1 ~ \cs_if_exist:NTF #1
      { \token_if_long_macro:NTF #1 {long} {} \token_if_protected_macro:NTF #1 {prot} {} } {undef} }
    \cs_if_exist:NT #1 { \exp_after:wN \rxtoksaux \exp_after:wN { #1 } }
  }
\cs_new:Npn \rxtoksaux { \directlua { rxtoks(token.scan_toks()) } }
\cs_new_protected:Npn \rxdump:n #1
  {
    \tex_xdef:D \rxlast { \exp_after:wN \exp_not:N \tex_lastnamedcs:D }
    \iow_log:e { ==~ #1 ~ last:~ \exp_after:wN \token_to_str:N \rxlast }
    \iow_log:e { success:~ \token_to_meaning:N \g__regex_success_bool }
    \rxshowtoks:N \g__regex_tmp_tl
    \rxshowtoks:N \l_tmpa_tl
    \rxshowtoks:N \l_tmpa_seq
    \iow_log:e { int:~ \int_use:N \l_tmpa_int }
    \iow_log:e { tmp:~ \token_to_meaning:N \__regex_tmp:w }
    \iow_log:e { balance:~ \token_to_meaning:N \g__regex_balance_tl }
    \iow_log:e { case:~ \int_use:N \g__regex_case_int }
    \rxshowtoks:N \g__regex_case_balance_tl
    \rxshowtoks:N \g__regex_case_replacement_tl
    \iow_log:e { one:~ \token_to_meaning:N \__regex_replacement_balance_one_match:n }
    \rxshowtoks:N \g__tl_analysis_result_tl
    \iow_log:e { map:~ \int_use:N \g__kernel_prg_map_int }
    \int_step_inline:nn { 7 }
      {
        \if_cs_exist:w __tl_analysis_map_inline_##1:wNw \cs_end:
          \iow_log:e { ana##1:~ \exp_after:wN \token_to_meaning:N \cs:w __tl_analysis_map_inline_##1:wNw \cs_end: }
        \fi:
        \if_cs_exist:w __tl_map_##1:w \cs_end:
          \iow_log:e { tlmap##1:~ \exp_after:wN \token_to_meaning:N \cs:w __tl_map_##1:w \cs_end: }
        \fi:
        \if_cs_exist:w __int_map_##1:w \cs_end:
          \iow_log:e { intmap##1:~ \exp_after:wN \token_to_meaning:N \cs:w __int_map_##1:w \cs_end: }
        \fi:
      }
    \clist_map_inline:nn
      { state_active, thread_info, submatch_prev, submatch_begin, submatch_end, submatch_case, balance }
      {
        \iow_log:e { ##1 :~ \exp_args:Nc \__kernel_intarray_range_to_clist:Nnn
          { g__regex_##1_intarray } {1} {60} }
      }
  }
\char_set_active_eq:nN { `b } \relax
\tl_new:N \l_in_tl
\tl_new:N \l_my_tl
\tl_set:Nn \l_my_tl { u{v}\relax }
\regex_new:N \l_x_regex
\cs_generate_variant:Nn \regex_count:nnN { nV }
\cs_generate_variant:Nn \regex_extract_all:nnN { nV }
\cs_generate_variant:Nn \regex_extract_once:nnN { nV }
\cs_generate_variant:Nn \regex_split:nnN { nV }
\cs_generate_variant:Nn \regex_extract_all:NnN { NV }
\cs_new_protected:Npn \rxres:n #1 { \iow_log:e { res ~ #1 :~ \tl_to_str:N \l_tmpa_tl } }
";

/// Fixed cases: (expl3 code, label).
const FIXED: &[(&str, &str)] = &[
    (
        r"\tl_set:Nn \l_tmpa_tl { ab~cd{e}\relax f }
          \regex_replace_all:nnN { ([a-z]+)\ (\w) } { \1-\2 } \l_tmpa_tl \rxres:n {ra}",
        "replace_all",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { xaaabyabz }
          \regex_replace_all:nnN { (a+)b } { [\1] } \l_tmpa_tl \rxres:n {brackets}",
        "brackets",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { ab~cd }
          \regex_replace_once:nnN { (c)(d) } { [\2\c{textbf}\1\cA x\cB\{\cE\}\u{l_my_tl}\g{1}] } \l_tmpa_tl",
        "replace_once escapes",
    ),
    (
        r"\regex_match:nnTF { c\cB. } { ab{c{}} } { \iow_log:n {T} } { \iow_log:n {F} }",
        "match catcode",
    ),
    (
        r"\regex_extract_all:nnN { \w+ } { ab~cd~ef } \l_tmpa_seq",
        "extract_all",
    ),
    (
        r"\regex_extract_once:nnN { (\w)(\w)? } { a~cd } \l_tmpa_seq",
        "extract_once",
    ),
    (
        r"\regex_split:nnN { \s* } { ab~cd } \l_tmpa_seq",
        "split empty",
    ),
    (
        r"\regex_split:nnN { , } { a,b,,c, } \l_tmpa_seq",
        "split commas",
    ),
    (
        r"\regex_count:nnN { a*? } { baaab } \l_tmpa_int",
        "count lazy",
    ),
    (
        r"\regex_count:nnN { (?:a|ab)(?:c|bcd)? } { abcdabcabcd } \l_tmpa_int",
        "count alt",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa b }
          \regex_replace_once:nnN { ax|c } { B } \l_tmpa_tl",
        "long no match",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa b }
          \regex_match:nVTF { b } \l_tmpa_tl { } { }",
        "long match",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa b }
          \regex_count:nVN { a } \l_tmpa_tl \l_tmpa_int",
        "long count",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { abababababababababababababababababababababababc }
          \regex_replace_all:nnN { (ab)*?c|a } { x } \l_tmpa_tl \rxres:n {lazy}",
        "lazy",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { abdabcbcdcabdbcxbcd }
          \regex_replace_all:nnN { a(bc)?|b(cd)?|c } { [\0] } \l_tmpa_tl \rxres:n {replays}",
        "nested replays",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { aXbXXc }
          \regex_replace_all:nnN { X* } { - } \l_tmpa_tl \rxres:n {empty}",
        "empty matches",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { foo~bar }
          \regex_replace_all:nnN { o\K(o) } { [\0\1] } \l_tmpa_tl \rxres:n {K}",
        "K",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { abcabc }
          \regex_replace_all:nnN { (?|(a)|b(c)) } { <\1> } \l_tmpa_tl \rxres:n {reset}",
        "resetting",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { aaaa~bbb }
          \regex_replace_all:nnN { (a){2,3}?|(b){0,2}? } { [\1\2] } \l_tmpa_tl \rxres:n {groups}",
        "group repeats",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { \alpha \beta x \gamma }
          \regex_replace_all:nnN { \c{alpha|gamma} } { \c{delta} } \l_tmpa_tl \rxres:n {cs}",
        "exact cs",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { Hello~World }
          \regex_replace_all:nnN { (?i)[a-k]+|\bw } { * } \l_tmpa_tl \rxres:n {caseless}",
        "caseless",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { a{b}c }
          \regex_replace_all:nnN { \cB. } { \cE\} } \l_tmpa_tl",
        "unbalanced result",
    ),
    (
        r"\regex_extract_all:nnN { \cB.. } { a{b}c } \l_tmpa_seq",
        "unbalanced submatch",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { abc }
          \regex_replace_all:nnN { (b } { x } \l_tmpa_tl",
        "regex error",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { abc }
          \regex_replace_all:nnN { b } { \3 } \l_tmpa_tl",
        "replacement error",
    ),
    (
        r"\regex_match_case:nnTF { {a} {\iow_log:n {A}} {b} {\iow_log:n {B}} } { xb } { } { }",
        "match case",
    ),
    (
        r"\tl_set:Nn \l_tmpa_tl { abcb }
          \regex_replace_case_all:nN { {b} {B} {c} {[\0]} } \l_tmpa_tl \rxres:n {casereplace}",
        "replace case",
    ),
    (
        r"\regex_set:Nn \l_x_regex { (a)|b }
          \clist_map_inline:nn { ab, ba, xx }
            {
              \regex_extract_all:NnN \l_x_regex {#1} \l_tmpa_seq \rxdump:n {in~map~#1}
              \tl_set:Nn \l_tmpa_tl {#1}
              \regex_replace_all:nnN { (a)|b } { [\1] } \l_tmpa_tl \rxdump:n {in~map~#1}
            }",
        "after map",
    ),
    (
        r"\regex_set:Nn \l_x_regex { [^\cE.]+ | \c[^LO]. }
          \tl_set:Nn \l_tmpa_tl { ab{c}\relax $ }
          \regex_replace_all:NnN \l_x_regex { (\0) } \l_tmpa_tl",
        "regex variable",
    ),
];

const PIECES: &[&str] = &[
    "a",
    "b",
    "c",
    "x",
    "y",
    "A",
    "B",
    "Z",
    "0",
    "1",
    "5",
    "~",
    "\\exp_not:N \\relax",
    "\\exp_not:N \\foo",
    "\\exp_not:N \\alpha",
    "\\exp_not:N \\beta",
    "\\exp_not:N \\textbf",
    "\\c_left_brace_str",
    "\\c_right_brace_str",
    "\\char_generate:nn {32}{12}",
    "\\char_generate:nn {`a}{12}",
    "\\char_generate:nn {`b}{13}",
    "\\char_generate:nn {`x}{3}",
    "\\char_generate:nn {`&}{4}",
    "\\char_generate:nn {`^}{7}",
    "\\char_generate:nn {`_}{8}",
    "\\char_generate:nn {`\\#}{6}",
    "\\char_generate:nn {`q}{10}",
    "-",
    "+",
    ".",
    ",",
    "(",
    ")",
    "[",
    "]",
    "*",
    "?",
    "/",
    "=",
    ":",
    "\\c_percent_str",
    "\\iow_char:N \\^^J",
    "\\iow_char:N \\\\",
    "\\c_dollar_str",
    "é",
    "\\exp_not:c {a~b}",
    "\\exp_not:c {}",
    "\\char_generate:nn {0}{12}",
    "\\char_generate:nn {`\\}}{12}",
    "\\char_generate:nn {`\\{}{11}",
];

const ATOMS: &[&str] = &[
    "a",
    "b",
    "c",
    "x",
    "\\d",
    "\\w",
    "\\s",
    "\\W",
    "\\D",
    "\\h",
    "\\S",
    ".",
    "[a-c]",
    "[^a-c]",
    "[ab\\d]",
    "[\\w\\-]",
    "[[:alpha:]]",
    "[[:^digit:]]",
    "[[:punct:]]",
    "\\cL.",
    "\\cO.",
    "\\cB.",
    "\\cE.",
    "\\cC.",
    "\\cA.",
    "\\c[LO].",
    "\\c[^L].",
    "[^\\cE.]",
    "[\\cL\\d]",
    "\\cLa",
    "\\cOa",
    "\\cDb",
    "\\c{relax}",
    "\\c{alpha|beta}",
    "\\c{foo}",
    "\\c{text(bf|it)}",
    "\\ ",
    "\\~",
    "\\{",
    "\\}",
    "\\-",
    "\\+",
    "\\.",
    "\\$",
    "\\#",
    "\\%",
    "\\^",
    "\\_",
    "\\&",
    "\\x{61}",
    "\\x41",
    "\\n",
    "é",
    "(?i)a",
    "(?i)[a-c]",
    "\\N",
    "\\v",
    "\\cS.",
    "\\cP.",
    "\\cU.",
    "\\cT.",
    "\\cM.",
];

const QUANTS: &[&str] = &[
    "", "", "", "?", "*", "+", "*?", "+?", "??", "{2}", "{1,}", "{0,2}", "{1,3}?", "{0}", "{2,}?",
];

const REPLS: &[&str] = &[
    "x",
    "Y",
    "-",
    "\\0",
    "\\1",
    "\\2",
    "\\3",
    "\\g{1}",
    "\\g{0}",
    "\\c{relax}",
    "\\c{textbf}",
    "\\cO x",
    "\\cL y",
    "\\cA z",
    "\\cB\\{",
    "\\cE\\}",
    "\\cS q",
    "\\cM\\$",
    "\\cT\\&",
    "\\cU\\^",
    "\\cD\\_",
    "\\cP\\#",
    "\\u{l_my_tl}",
    "\\{",
    "\\}",
    "\\ ",
    "\\%",
    "\\n",
    "[",
    "]",
    "\\cC x",
    "é",
    "\\x{41}",
];

fn input(r: &mut Rng) -> String {
    let mut s = String::from("\\tl_set:Ne \\l_in_tl { ");
    let mut depth = 0;
    for _ in 0..r.below(13) {
        let p = r.below(100);
        if p < 8 {
            s.push_str("{ \\if_false: } \\fi: ");
            depth += 1;
        } else if p < 14 && depth > 0 {
            s.push_str("\\if_false: { \\fi: } ");
            depth -= 1;
        } else {
            s.push_str(r.pick(PIECES));
            s.push(' ');
        }
    }
    for _ in 0..depth {
        s.push_str("\\if_false: { \\fi: } ");
    }
    s.push('}');
    s
}

fn regex(r: &mut Rng, d: u32) -> String {
    let mut s = String::new();
    for _ in 0..1 + r.below(4) {
        let p = r.below(100);
        if p < 15 && d < 2 {
            s.push_str(r.pick(&["(", "(", "(?:", "(?|"]));
            for k in 0..1 + r.below(3) {
                if k > 0 {
                    s.push('|');
                }
                s.push_str(&regex(r, d + 1));
            }
            s.push(')');
            s.push_str(r.pick(QUANTS));
        } else if p < 22 {
            s.push_str(r.pick(&["^", "$", "\\A", "\\Z", "\\z", "\\b", "\\B", "\\G"]));
        } else if p < 24 && d == 0 {
            s.push_str("\\K");
        } else {
            s.push_str(r.pick(ATOMS));
            s.push_str(r.pick(QUANTS));
        }
    }
    s
}

fn replacement(r: &mut Rng) -> String {
    let mut s = String::new();
    for _ in 0..r.below(6) {
        s.push_str(r.pick(REPLS));
        s.push(' ');
    }
    s
}

fn document(seed: u64, n: usize) -> String {
    let mut doc = String::from(HEAD);
    if seed == 0 {
        for (code, label) in FIXED {
            writeln!(doc, "{code}\n\\rxdump:n {{{label}}}").unwrap();
        }
    }
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for k in 0..n {
        doc.push_str(&input(&mut r));
        doc.push('\n');
        let re = regex(&mut r, 0);
        let op = r.below(12);
        let label = match op {
            0 => {
                writeln!(
                    doc,
                    "\\regex_match:nVTF {{ {re} }} \\l_in_tl {{ \\iow_log:n {{T}} }} {{ \\iow_log:n {{F}} }}"
                )
                .unwrap();
                "match"
            }
            1 => {
                writeln!(
                    doc,
                    "\\regex_set:Nn \\l_x_regex {{ {re} }}\n\\regex_match:NVTF \\l_x_regex \\l_in_tl {{ \\iow_log:n {{T}} }} {{ \\iow_log:n {{F}} }}"
                )
                .unwrap();
                "match_N"
            }
            2 => {
                writeln!(doc, "\\regex_count:nVN {{ {re} }} \\l_in_tl \\l_tmpa_int").unwrap();
                "count"
            }
            3..=5 => {
                let f = ["extract_once", "extract_all", "split"][op - 3];
                writeln!(doc, "\\regex_{f}:nVN {{ {re} }} \\l_in_tl \\l_tmpa_seq").unwrap();
                f
            }
            6 => {
                writeln!(
                    doc,
                    "\\regex_set:Nn \\l_x_regex {{ {re} }}\n\\regex_extract_all:NVN \\l_x_regex \\l_in_tl \\l_tmpa_seq"
                )
                .unwrap();
                "extract_all_N"
            }
            7 => {
                writeln!(
                    doc,
                    "\\tl_set_eq:NN \\l_tmpa_tl \\l_in_tl\n\\regex_set:Nn \\l_x_regex {{ {re} }}\n\\regex_replace_all:NnN \\l_x_regex {{ {} }} \\l_tmpa_tl",
                    replacement(&mut r)
                )
                .unwrap();
                "replace_all_N"
            }
            10 | 11 => {
                let f = ["replace_case_once:nNTF", "replace_case_all:nNTF"][op - 10];
                let mut cases = String::new();
                for _ in 0..1 + r.below(3) {
                    let re = regex(&mut r, 1);
                    write!(cases, "{{{re}}} {{{}}} ", replacement(&mut r)).unwrap();
                }
                writeln!(
                    doc,
                    "\\tl_set_eq:NN \\l_tmpa_tl \\l_in_tl\n\\regex_{f} {{ {cases} }} \\l_tmpa_tl {{ \\iow_log:n {{T}} }} {{ \\iow_log:n {{F}} }}"
                )
                .unwrap();
                f
            }
            _ => {
                let f = ["replace_once", "replace_all"][op - 8];
                writeln!(
                    doc,
                    "\\tl_set_eq:NN \\l_tmpa_tl \\l_in_tl\n\\regex_{f}:nnN {{ {re} }} {{ {} }} \\l_tmpa_tl",
                    replacement(&mut r)
                )
                .unwrap();
                f
            }
        };
        writeln!(doc, "\\rxdump:n {{{seed}-{k}~{label}}}").unwrap();
    }
    doc.push_str("\\ExplSyntaxOff\n\\begin{document}\nx\n\\end{document}\n");
    doc
}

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
    let log = std::fs::read_to_string(dir.join("x.log")).unwrap_or_default();
    (log, String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn native_l3regex_matches_tex_code() {
    if !have("latex.ltx") {
        eprintln!("LaTeX not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-l3regex-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let seeds: Vec<u64> = (0..8).collect();
    let results = common::par_map(&seeds, |&seed| {
        let doc = document(seed, 150);
        let (dn, dr) = (base.join(format!("n{seed}")), base.join(format!("r{seed}")));
        for d in [&dn, &dr] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("x.tex"), &doc).unwrap();
            std::fs::write(d.join("rxdump.lua"), DUMP_LUA).unwrap();
        }
        let (native, debug) = run(&dn, true);
        let (reference, _) = run(&dr, false);
        (seed, native, reference, debug)
    });
    for (seed, native, reference, debug) in results {
        if !common::matched(&debug, "l3regex") {
            eprintln!(
                "expl3 version without the native l3regex; skipped:\n{}",
                common::native_lines(&debug, "regex")
            );
            let _ = std::fs::remove_dir_all(&base);
            return;
        }
        let declines = debug.matches("l3regex declines").count();
        let ops = native.matches("\n== ").count();
        assert!(ops >= 150, "seed {seed}: only {ops} operations logged");
        assert!(
            declines * 2 < ops,
            "seed {seed}: {declines} of {ops} operations declined:\n{}",
            common::native_lines(&debug, "l3regex")
        );
        if seed == 0 {
            for want in [
                "res ra: ab-cd{e}\\relax f",
                "res brackets: x[aaa]y[a]z",
                "res lazy: x\n",
                "res empty: -a--b--c-",
                "res K: fo[oo] bar",
                "res reset: <a><c><a><c>",
                "res cs: \\delta \\beta x\\delta ",
                "res caseless: *llo *orl*",
                "res casereplace: aB[c]B",
            ] {
                assert!(native.contains(want), "{want:?} missing");
            }
        }
        for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
            assert_eq!(a, b, "seed {seed}, line {}", i + 1);
        }
        assert_eq!(native.lines().count(), reference.lines().count());
    }
    if std::env::var_os("RETEX_KEEP_TEST").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}
