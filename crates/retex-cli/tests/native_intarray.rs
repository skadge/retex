//! The native intarray functions (retex-lua `intarray.rs`) against the
//! Lua code of `expl3.lua`: the same document runs with and without
//! natives (`RETEX_NO_NATIVE=1`); random sequences of every intarray
//! operation, the error paths (indices out of range, no intarray), entries
//! that are not integers (set from Lua) and l3regex must give identical
//! results and logs. Intarrays made while a format is built survive in
//! it. Skipped when LaTeX is not installed.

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
    fn int(&mut self) -> i64 {
        self.below(2001) as i64 - 1000
    }
}

/// Fixed cases first: every function, the error paths, entries that are
/// not integers, and a regular expression.
const HEAD: &str = r"\documentclass{article}
\begin{document}
\ExplSyntaxOn
\iow_new:N \g_o_iow
\iow_open:Nn \g_o_iow {\jobname.res}
\cs_set:Npn \W #1 { \iow_now:Ne \g_o_iow {#1} }
\intarray_new:Nn \g_a_intarray {5}
\intarray_gset:Nnn \g_a_intarray {2} {-17}
\intarray_gset:Nnn \g_a_intarray {9} {3}
\intarray_gset:Nnn \g_a_intarray {0} {3}
\__kernel_intarray_gset:Nnn \g_a_intarray {4} {42}
\W { count = \intarray_count:N \g_a_intarray }
\W { item = \intarray_item:Nn \g_a_intarray {2} }
\W { item = \intarray_item:Nn \g_a_intarray {7} }
\W { item = \__kernel_intarray_item:Nn \g_a_intarray {4} }
\W { item = \__kernel_intarray_item:Nn \g_a_intarray {99} }
\W { range = \__kernel_intarray_range_to_clist:Nnn \g_a_intarray {2} {4} }
\W { range = \__kernel_intarray_range_to_clist:Nnn \g_a_intarray {4} {2} }
\__kernel_intarray_gset_range_from_clist:Nnn \g_a_intarray {1} {7,8,,9}
\__kernel_intarray_gset_range_from_clist:Nnn \g_a_intarray {3} {-1 , 2,}
\W { range = \__kernel_intarray_range_to_clist:Nnn \g_a_intarray {1} {5} }
\intarray_show:N \g_a_intarray
\intarray_log:N \g_a_intarray
\intarray_gzero:N \g_a_intarray
\intarray_show:N \g_a_intarray
\intarray_const_from_clist:Nn \c_b_intarray {1,2,3,-4}
\intarray_show:N \c_b_intarray
\__intarray_gset:w 1 \relax 5 \scan_stop:
\W { none = \__kernel_intarray_item:Nn \relax {1} }
\intarray_new:Nn \g_f_intarray {4}
\ExplSyntaxOff
\directlua{
  local function up(f, name)
    for i = 1, 100 do
      local n, v = debug.getupvalue(f, i)
      if n == name then return v end
    end
  end
  local f = lua.get_functions_table()[token.create('__intarray_item:w').mode]
  local n = \the\csname g__intarray_table_int\endcsname
  local t = up(up(f, '__intarray_table'), 'tables')[n]
  t[2] = 2.5
  t[3] = 'x'
}
\ExplSyntaxOn
\W { float = \intarray_item:Nn \g_f_intarray {2} : \intarray_item:Nn \g_f_intarray {3} }
\W { float = \__kernel_intarray_range_to_clist:Nnn \g_f_intarray {1} {4} }
\intarray_show:N \g_f_intarray
\regex_set:Nn \l_tmpa_regex {(a+)b}
\tl_set:Nn \l_tmpa_tl {xaaabyabz}
\regex_replace_all:NnN \l_tmpa_regex {[\1]} \l_tmpa_tl
\W { \tl_to_str:N \l_tmpa_tl }
\regex_replace_all:nnN { ([a-z])\d } { \1- } \l_tmpa_tl
\W { \tl_to_str:N \l_tmpa_tl }
";

fn ops(r: &mut Rng, doc: &mut String) {
    const N: usize = 4;
    for (i, c) in ["a", "b", "c", "d"].iter().enumerate() {
        writeln!(
            doc,
            "\\intarray_new:Nn \\g_r{c}_intarray {{ {} }}",
            1 + i * 3
        )
        .unwrap();
    }
    for _ in 0..400 {
        let a = format!(
            "\\g_r{}_intarray",
            ["a", "b", "c", "d"][r.below(N as u64) as usize]
        );
        let i = r.below(14) as i64 - 1;
        let j = r.below(14) as i64 - 1;
        let v = r.int();
        match r.below(9) {
            0 => writeln!(doc, "\\intarray_gset:Nnn {a} {{{i}}} {{{v}}}"),
            1 => writeln!(doc, "\\W {{ {i} = \\intarray_item:Nn {a} {{{i}}} }}"),
            2 => writeln!(doc, "\\W {{ c = \\intarray_count:N {a} }}"),
            3 => writeln!(
                doc,
                "\\W {{ {} = \\__kernel_intarray_item:Nn {a} {{{}}} }}",
                i.max(1),
                i.max(1)
            ),
            4 => writeln!(
                doc,
                "\\W {{ r = \\__kernel_intarray_range_to_clist:Nnn {a} {{1}} {{ \\intarray_count:N {a} }} }}"
            ),
            5 => writeln!(
                doc,
                "\\__kernel_intarray_gset_range_from_clist:Nnn {a} {{1}} {{ {v}, {i},{j} }}"
            ),
            6 => writeln!(doc, "\\W {{ t = \\__intarray_to_clist:Nn {a} {{;}} }}"),
            7 if r.below(8) == 0 => writeln!(doc, "\\intarray_gzero:N {a}"),
            _ => writeln!(doc, "\\__kernel_intarray_gset:Nnn {a} {{1}} {{{v}}}"),
        }
        .unwrap();
    }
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
    let res = std::fs::read_to_string(dir.join("x.res")).unwrap_or_default();
    let log = std::fs::read_to_string(dir.join("x.log")).unwrap_or_default();
    (
        res + "\n--- log ---\n" + &log,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn native_intarrays_match_lua_code() {
    if !have("latex.ltx") {
        eprintln!("LaTeX not installed; skipped");
        return;
    }
    let base = std::env::temp_dir().join(format!("retex-intarray-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut doc = String::from(HEAD);
    ops(&mut Rng(0x9e37_79b9_7f4a_7c15), &mut doc);
    doc.push_str("\\iow_close:N \\g_o_iow\n\\ExplSyntaxOff\n\\end{document}\n");
    let (dn, dr) = (base.join("n"), base.join("r"));
    for d in [&dn, &dr] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("x.tex"), &doc).unwrap();
    }
    let (native, debug) = run(&dn, true);
    let (reference, _) = run(&dr, false);
    let matched = debug
        .lines()
        .filter(|l| l.starts_with("[native] expl3.lua:") && !l.ends_with("no match"))
        .count();
    if matched < 10 {
        eprintln!(
            "expl3 version without the native intarrays; skipped:\n{}",
            common::native_lines(&debug, "expl3.lua")
        );
        let _ = std::fs::remove_dir_all(&base);
        return;
    }
    for want in [
        "count=5\n",
        "item=-17\n",
        "range=7,8,-1,2,0\n",
        "float=2.5:x\n",
        "float=0,2.5,x,0\n",
        "x[aaa]y[a]z\n",
    ] {
        assert!(native.contains(want), "{want:?} missing:\n{native:.3000}");
    }
    for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(native.lines().count(), reference.lines().count());
    if std::env::var_os("RETEX_KEEP_TEST").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// expl3 keeps its intarrays in the format (`register_luadata`); new ones
/// get numbers after them.
#[test]
fn intarrays_survive_the_format() {
    if !have("latex.ltx") || std::env::var_os("RETEX_TEST_TL").is_some() {
        eprintln!("LaTeX not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-intarray-fmt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // lualatex.ini, with intarrays made just before `\dump`.
    std::fs::write(
        dir.join("ia.ini"),
        "\\input luatexconfig.tex\n\
         \\begingroup\\catcode`\\{=1 \\catcode`\\}=2\n\
         \\global\\everyjob{\\directlua{require(\"lualatexquotejobname.lua\")}}\n\
         \\global\\let\\iadump\\dump \\gdef\\dump{\\input iaadd.tex \\iadump}\n\
         \\endgroup\n\\input latex.ltx\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("iaadd.tex"),
        "\\ExplSyntaxOn\n\
         \\intarray_const_from_clist:Nn \\c_x_intarray {3,1,4,-1,5}\n\
         \\intarray_new:Nn \\g_y_intarray {3}\n\
         \\intarray_gset:Nnn \\g_y_intarray {2} {9}\n\
         \\ExplSyntaxOff\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.tex"),
        "\\ExplSyntaxOn\n\
         \\typeout{[\\intarray_count:N \\c_x_intarray :\
         \\__kernel_intarray_range_to_clist:Nnn \\c_x_intarray {1} {5}]}\n\
         \\intarray_new:Nn \\g_z_intarray {2}\n\
         \\intarray_gset:Nnn \\g_z_intarray {1} {7}\n\
         \\typeout{[\\intarray_item:Nn \\g_y_intarray {2}][\\intarray_item:Nn \\g_z_intarray {1}]\
         [\\intarray_count:N \\g_y_intarray]}\n\
         \\ExplSyntaxOff\n\\csname @@end\\endcsname\n",
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_retex");
    let st = Command::new(bin)
        .args([
            "-ini",
            "-jobname=iafmt",
            "-interaction=nonstopmode",
            "ia.ini",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        dir.join("iafmt.fmt").exists(),
        "{}",
        String::from_utf8_lossy(&st.stdout)
    );
    let out = Command::new(bin)
        .args([
            "--compat=lualatex",
            "-fmt=iafmt",
            "--passes=1",
            "-interaction=nonstopmode",
            "use.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(
        term.contains("[5:3,1,4,-1,5]") && term.contains("[9][7][3]"),
        "unexpected output:\n{term}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
