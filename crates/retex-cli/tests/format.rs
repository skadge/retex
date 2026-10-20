//! Dumping a format with `-ini … \dump` and using it in a normal run. The
//! date is the job's, not the format's.

use std::process::Command;

#[test]
fn dump_and_load_round_trip() {
    let dir = std::env::temp_dir().join(format!("retex-fmt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("mini.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\def\\hello#1{Hello #1!}\\count42=7 \\toks3={abc}\\chardef\\x=65\n\
         \\catcode`\\@=11 \\def\\a@b{x}\\catcode`\\@=12\n\\patterns{a1b}\\hyphenation{ex-cep-tion}\n\\dump\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.tex"),
        "\\message{[\\hello{World}][\\the\\count42][\\the\\toks3][\\meaning\\x]\
         [\\expandafter\\meaning\\csname a@b\\endcsname][\\the\\catcode`\\{]}\
         \\message{[\\directlua{tex.print(lang.patterns(lang.new(0)))}]}\
         \\message{[\\the\\time/\\the\\day/\\the\\month/\\the\\year]}\\csname end\\endcsname\n",
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_retex");
    let st = Command::new(bin)
        .args(["-ini", "-interaction=nonstopmode", "mini.ini"])
        .env("SOURCE_DATE_EPOCH", "0")
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        dir.join("mini.fmt").exists(),
        "{}",
        String::from_utf8_lossy(&st.stdout)
    );
    let out = Command::new(bin)
        .args([
            "--compat=lualatex",
            "-fmt=mini",
            "-utc",
            "-interaction=nonstopmode",
            "use.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .env("SOURCE_DATE_EPOCH", "1790000000")
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(
        term.contains("[Hello World!][7][abc][\\char\"41][macro:->x][1]")
            && term.contains("[a1b]")
            && term.contains("[853/21/9/2026]"),
        "unexpected output:\n{term}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A format missing from the cache is built from the installed TeX tree,
/// whatever the job's search paths and current directory (l3build
/// restricts `TEXINPUTS` to its sandbox, which may hold other `.ini`
/// files).
#[test]
fn cache_formats_come_from_the_installed_tree() {
    let dir = std::env::temp_dir().join(format!("retex-fmtcache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("luatex.ini"), "\\dump\n").unwrap();
    std::fs::write(
        dir.join("use.tex"),
        "\\message{[\\meaning\\fmtname]}\\end\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "--fmt=luatex",
            "-interaction=nonstopmode",
            "use.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .env("TEXINPUTS", ".")
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("[macro:->plain]"), "{term}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A format of retex's own on the format search path (the current
/// directory first) wins over the format cache: l3build suites build their
/// formats with `luatex -ini` in the test directory. Another engine's
/// format there is skipped.
#[test]
fn formats_on_the_search_path_win_over_the_cache() {
    let dir = std::env::temp_dir().join(format!("retex-fmtpath-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (local, cache) = (dir.join("local"), dir.join("cache"));
    let bin = env!("CARGO_BIN_EXE_retex");
    let dump = |at: &std::path::Path, name: &str, which: &str| {
        std::fs::create_dir_all(at).unwrap();
        std::fs::write(
            at.join(format!("{name}.ini")),
            format!("\\catcode`\\{{=1 \\catcode`\\}}=2 \\def\\which{{{which}}}\\dump\n"),
        )
        .unwrap();
        Command::new(bin)
            .args(["-ini", "-interaction=nonstopmode", &format!("{name}.ini")])
            .current_dir(at)
            .output()
            .unwrap();
        assert!(at.join(format!("{name}.fmt")).exists());
    };
    dump(&local, "mini", "local");
    dump(&cache, "mini", "cache");
    dump(&cache, "other", "cache");
    // Not a retex format: skipped.
    std::fs::write(local.join("other.fmt"), b"luatex format bytes").unwrap();
    std::fs::write(
        local.join("use.tex"),
        "\\message{[\\which]}\\csname end\\endcsname\n",
    )
    .unwrap();
    for (fmt, expected) in [("mini", "[local]"), ("other", "[cache]")] {
        let out = Command::new(bin)
            .args([
                "--compat=lualatex",
                &format!("--fmt={fmt}"),
                "-interaction=nonstopmode",
                "use.tex",
            ])
            .env("RETEX_CACHE", &cache)
            .current_dir(&local)
            .output()
            .unwrap();
        let term = String::from_utf8_lossy(&out.stdout);
        assert!(term.contains(expected), "--fmt={fmt}:\n{term}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A format of LaTeX 2026-06 or later typesets math as LuaTeX 1.24 (TeX
/// Live 2026) does: the italic correction of `f` before another letter of
/// a text font is kept (observed: 8.83337pt with 1.24, 8.05559pt with
/// 1.22).
#[test]
fn latex_release_selects_the_math_of_luatex_1_24() {
    let dir = std::env::temp_dir().join(format!("retex-fmtmath-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bin = env!("CARGO_BIN_EXE_retex");
    for (name, release) in [("old", "2025-11-01"), ("new", "2026/06/01")] {
        std::fs::write(
            dir.join(format!("{name}.ini")),
            format!(
                "\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\$=3\n\
                 \\def\\fmtname{{LaTeX2e}}\\def\\fmtversion{{{release}}}\n\
                 \\font\\r=cmr10 \\font\\s=cmsy10 \\font\\x=cmex10\n\
                 \\textfont0=\\r \\scriptfont0=\\r \\scriptscriptfont0=\\r\n\
                 \\textfont2=\\s \\scriptfont2=\\s \\scriptscriptfont2=\\s\n\
                 \\textfont3=\\x \\scriptfont3=\\x \\scriptscriptfont3=\\x\n\\dump\n"
            ),
        )
        .unwrap();
        let st = Command::new(bin)
            .args(["-ini", "-interaction=nonstopmode", &format!("{name}.ini")])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            dir.join(format!("{name}.fmt")).exists(),
            "{}",
            String::from_utf8_lossy(&st.stdout)
        );
    }
    // And an OpenType operator's nucleus box includes the italic
    // correction (observed: `$\mathop{f}$` with Latin Modern Math is
    // 5.79999pt with 1.24, 4.9pt with 1.22).
    let opentype = Command::new("kpsewhich")
        .arg("latinmodern-math.otf")
        .output()
        .is_ok_and(|o| o.status.success());
    let mut job = String::from("\\setbox0\\hbox{$\\fam0 fo$}\\message{[\\the\\wd0]}\n");
    if opentype {
        job.push_str(
            "\\directlua{tex.enableprimitives('', tex.extraprimitives())\n\
             require('luaotfload-main')\n\
             callback.register('define_font', luaotfload.define_font)}\n\
             \\font\\m={file:latinmodern-math.otf:mode=base;script=math} at 10pt\n\
             \\textfont1=\\m \\Umathchardef\\f=\"0 1 \"1D453\n\
             \\setbox0\\hbox{$\\mathop{\\f}$}\\message{[\\the\\wd0]}\n",
        );
    }
    job.push_str("\\csname end\\endcsname\n");
    std::fs::write(dir.join("use.tex"), job).unwrap();
    for (name, width, op) in [
        ("old", "8.05559pt", "4.9pt"),
        ("new", "8.83337pt", "5.79999pt"),
    ] {
        let out = Command::new(bin)
            .args([
                "--compat=lualatex",
                &format!("-fmt={name}"),
                "-interaction=nonstopmode",
                "use.tex",
            ])
            .env("RETEX_CACHE", &dir)
            .current_dir(&dir)
            .output()
            .unwrap();
        let term = String::from_utf8_lossy(&out.stdout);
        assert!(term.contains(&format!("[{width}]")), "{name}:\n{term}");
        assert!(
            !opentype || term.contains(&format!("[{op}]")),
            "{name}:\n{term}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
