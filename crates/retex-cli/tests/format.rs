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

/// A format of retex's cache is built again when the TeX installation it
/// was made from changes (another TeX Live, an update of the LaTeX
/// kernel): its key, beside it, names the installation's files.
#[test]
#[ignore = "slow: builds the LaTeX format twice"]
fn cache_formats_follow_the_installation() {
    let dir = std::env::temp_dir().join(format!("retex-fmtkey-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("a.tex"),
        "\\documentclass{article}\\begin{document}x\\end{document}\n",
    )
    .unwrap();
    let cache = dir.join("cache");
    let built = |texinputs: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
        cmd.arg("a.tex")
            .env("RETEX_CACHE", &cache)
            .current_dir(&dir);
        if let Some(t) = texinputs {
            cmd.env("TEXINPUTS", t);
        }
        let out = cmd.output().unwrap();
        String::from_utf8_lossy(&out.stderr).contains("building the lualatex format")
    };
    assert!(built(None), "a first run builds the format");
    assert!(!built(None), "the next ones use it");
    // The job's search paths do not change what the format is made of.
    assert!(!built(Some(".:")), "nor do the job's search paths");
    let key = cache.join("lualatex.fmt.key");
    assert!(std::fs::read_to_string(&key).unwrap().contains("latex.ltx"));
    std::fs::write(&key, "/another/texlive/latex.ltx 1 1\n").unwrap();
    assert!(built(None), "another installation builds it again");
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

/// The boxes of a format keep all their nodes: leaders, discretionaries
/// and whatsits were lost.
#[test]
fn boxes_survive_the_format() {
    let dir = std::env::temp_dir().join(format!("retex-fmt-boxes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let show = "\\showboxbreadth=100 \\showboxdepth=100 \\showbox1\n";
    std::fs::write(
        dir.join("boxes.ini"),
        format!(
            "\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\#=6\n\
             \\setbox1\\hbox{{\\vrule width 1pt\\leaders\\hrule\\hskip 10pt\
             \\discretionary{{\\kern1pt}}{{}}{{\\kern2pt}}\\kern 2pt\\special{{x}}\
             \\write-1{{y}}\\hbox dir TRT{{}}}}\n{show}\\dump\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("use.tex"), format!("{show}\\end\n")).unwrap();
    let shown = |args: &[&str], log: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["--compat=lualatex", "-interaction=nonstopmode"])
            .args(args)
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        let log = std::fs::read_to_string(dir.join(log))
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)));
        let start = log.find("> \\box1=").expect("the box");
        let end = log[start..].find("! OK").expect("its end");
        log[start..start + end].to_owned()
    };
    let before = shown(&["-ini", "boxes.ini"], "boxes.log");
    assert!(before.contains("\\special{x}"), "{before}");
    // SyncTeX adds fields to nodes, which a format does not have.
    for sync in ["-synctex=0", "-synctex=1"] {
        let after = shown(&["-fmt=boxes", sync, "use.tex"], "use.log");
        assert_eq!(before, after, "{sync}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The fonts of a format keep their per-character codes, their expansion
/// and the drawing commands of virtual fonts, whose text was missing
/// from the PDF.
#[test]
fn fonts_survive_the_format() {
    let dir = std::env::temp_dir().join(format!("retex-fmt-fonts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("fonts.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\directlua{tex.enableprimitives('',tex.extraprimitives())}\n\
         \\font\\x=cmr10 \\lpcode\\x`A=100 \\rpcode\\x`B=200 \\efcode\\x`C=300\n\
         \\expandglyphsinfont\\x 20 10 5\n\
         \\font\\y=cmr9 \\ignoreligaturesinfont\\y\n\
         \\font\\v=ptmr7t\n\
         \\def\\show{%\n\
           \\setbox1\\hbox{\\y ffi}\\setbox2\\hbox{\\x A}%\n\
           \\hsize=61pt\\parindent=0pt\\hbadness=10000\n\
           \\setbox3\\vbox{\\x\\adjustspacing=2 A A A A A\\par\\global\\count1=\\badness}%\n\
           \\immediate\\write16{fonts: [\\the\\lpcode\\x`A,\\the\\rpcode\\x`B,\\the\\efcode\\x`C,%\n\
             \\the\\wd1,\\the\\wd2,\\the\\count1]}}\n\
         \\localleftbox{\\kern3pt}\\show\\dump\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.tex"),
        "\\show\\outputmode=1\n\\shipout\\hbox{\\v A}\\end\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["--compat=lualatex", "-interaction=nonstopmode"])
            .args(args)
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let shown = |out: &str| {
        let start = out.find("fonts: [").unwrap_or_else(|| panic!("{out}"));
        out[start..].split(']').next().unwrap().to_owned()
    };
    let before = shown(&run(&["-ini", "fonts.ini"]));
    let out = run(&["-fmt=fonts", "use.tex"]);
    assert!(before.starts_with("fonts: [100,200,300,"), "{before}");
    assert_eq!(before, shown(&out));
    assert!(!out.contains("cannot be drawn"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Nodes take the attributes of the registers up to the highest one set
/// in the run: a value from the format alone has no effect (observed in
/// LuaTeX).
#[test]
fn attributes_set_in_the_format() {
    let dir = std::env::temp_dir().join(format!("retex-fmt-attr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("attr.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\directlua{tex.enableprimitives('',tex.extraprimitives())}\n\
         \\attribute5=3\n\
         \\def\\show{\\setbox1\\hbox{\\kern1pt}\\immediate\\write16{\\directlua{\n\
           local b = tex.box[1]\n\
           tex.sprint('[', tostring(node.has_attribute(b, 5)), ',',\n\
             tostring(node.has_attribute(b.head, 5)), ']')}}}\n\\dump\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.tex"),
        "\\show\\attribute2=1 \\show\\attribute7=1 \\show\\end\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["--compat=lualatex", "-interaction=nonstopmode"])
            .args(args)
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    run(&["-ini", "attr.ini"]);
    let out = run(&["-fmt=attr", "use.tex"]);
    let shown: Vec<&str> = out.lines().filter(|l| l.starts_with('[')).collect();
    assert_eq!(shown, ["[nil,nil]", "[nil,nil]", "[3,3]"], "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}
