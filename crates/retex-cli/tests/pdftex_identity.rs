//! `--compat=pdftex -ini`: the pdfTeX identity of
//! docs/design/pdftex-compat.md, phase 1, against what `pdftex -ini -etex`
//! prints for the same probe (pdfTeX 1.40.28).

use std::process::Command;

#[test]
fn ini_has_pdftex_primitives_names_and_identity() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-id-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("probe.tex"),
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\show#1{\immediate\write16{[#1]}}
\show{version \the\pdftexversion, revision \pdftexrevision}
\show{directlua \ifdefined\directlua defined\else undefined\fi}
\show{pdfextension \ifdefined\pdfextension defined\else undefined\fi}
\show{pdfpagewidth \meaning\pdfpagewidth}
\show{pdfoutput \meaning\pdfoutput\space = \the\pdfoutput}
\show{expanded \meaning\expanded; eTeXversion \the\eTeXversion}
\show{defaults \the\pdfcompresslevel, \the\pdfdecimaldigits, \the\pdfhorigin, \the\pdfpxdimen, \the\pdfminorversion}
\csname end\endcsname
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=pdftex",
            "-ini",
            "-interaction=batchmode",
            "probe.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("probe.log")).unwrap_or_default();
    let lines: Vec<&str> = log.lines().filter(|l| l.starts_with('[')).collect();
    assert_eq!(
        lines,
        [
            "[version 140, revision 28]",
            "[directlua undefined]",
            "[pdfextension undefined]",
            "[pdfpagewidth \\pdfpagewidth]",
            "[pdfoutput \\pdfoutput= 0]",
            "[expanded \\expanded; eTeXversion 2]",
            "[defaults 9, 3, 72.27pt, 1.00375pt, 4]",
        ],
        "{}\n{log}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(log.starts_with("This is retex, Version"));
    assert!(
        log.lines()
            .next()
            .unwrap()
            .contains("(pdfTeX 1.40.28 compatible)")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without -ini, the pdfTeX identity builds and loads pdflatex's format
/// (`pdflatex.ini`), and a LaTeX document runs as many passes as it
/// needs: LaTeX tests for the `.aux` file with `\pdffilesize`, which the
/// pass driver hears of.
#[test]
fn pdflatex_format_and_passes() {
    if Command::new("kpsewhich")
        .arg("pdflatex.ini")
        .output()
        .map_or(true, |o| o.stdout.is_empty())
    {
        eprintln!("skipped: no pdflatex.ini");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pdflatex-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("d.tex"),
        r"\documentclass{article}
\begin{document}
\section{One}\label{s}
See section~\ref{s}: \the\pdftexversion, \meaning\pdfstrcmp.
\end{document}
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "d.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{term}");
    assert!(term.contains("(pdfTeX 1.40.28 compatible)"), "{term}");
    // Two passes: the second reads the .aux the first wrote.
    assert_eq!(term.matches("Transcript written").count(), 2, "{term}");
    let log = std::fs::read_to_string(dir.join("d.log")).unwrap();
    assert!(!log.contains("No file d.aux"), "{log}");
    assert!(log.contains("l3backend-pdftex.def"), "{log}");
    assert!(
        std::fs::read(dir.join("d.pdf"))
            .unwrap()
            .starts_with(b"%PDF-")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Run as `pdflatex` (a link), retex is pdflatex: the pdfTeX identity
/// with its format, a single pass, and pdfTeX's lines after the banner
/// in the terminal and the log (pdfTeX 1.40.28).
#[cfg(unix)]
#[test]
fn program_name_pdflatex_and_its_log() {
    if Command::new("kpsewhich")
        .arg("pdflatex.ini")
        .output()
        .map_or(true, |o| o.stdout.is_empty())
    {
        eprintln!("skipped: no pdflatex.ini");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pdflatex-name-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("pdflatex");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_retex"), &program).unwrap();
    std::fs::write(
        dir.join("d.tex"),
        r"\documentclass{article}
\begin{document}
\the\pdftexversion
\end{document}
",
    )
    .unwrap();
    let out = Command::new(&program)
        .args(["-interaction=nonstopmode", "d.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .env_remove("shell_escape")
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{term}");
    let first: Vec<&str> = term.lines().take(3).collect();
    assert!(first[0].ends_with("(pdfTeX 1.40.28 compatible)"), "{term}");
    assert_eq!(
        first[1..],
        [" restricted \\write18 enabled.", "entering extended mode"],
        "{term}"
    );
    assert_eq!(term.matches("Transcript written").count(), 1, "{term}");
    let log = std::fs::read_to_string(dir.join("d.log")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(
        lines[1..5],
        [
            "entering extended mode",
            " restricted \\write18 enabled.",
            " %&-line parsing enabled.",
            "**d.tex",
        ],
        "{log}"
    );
    assert!(
        log.contains(" ) \nHere is how much of TeX's memory you used:\n"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// In the default mode, a document with an editor's `% !TEX program =
/// pdflatex` line runs in the pdfTeX identity, which the summary line
/// names with its reason; without it, the same document runs as a
/// lualatex document.
#[test]
fn default_mode_chooses_pdflatex_from_the_document() {
    if Command::new("kpsewhich")
        .arg("pdflatex.ini")
        .output()
        .map_or(true, |o| o.stdout.is_empty())
    {
        eprintln!("skipped: no pdflatex.ini");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pdflatex-auto-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let body = r"\documentclass{article}
\begin{document}
\ifdefined\pdftexversion pdfTeX \the\pdftexversion\else LuaTeX\fi
\end{document}
";
    std::fs::write(
        dir.join("p.tex"),
        format!("% !TEX program = pdflatex\n{body}"),
    )
    .unwrap();
    std::fs::write(dir.join("l.tex"), body).unwrap();
    let run = |name: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["--color=never", name])
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{err}");
        err
    };
    let p = run("p.tex");
    assert!(
        p.contains(", as pdflatex (% !TEX program = pdflatex, p.tex:1)"),
        "{p}"
    );
    let l = run("l.tex");
    assert!(!l.contains("as pdflatex"), "{l}");
    let text = |name: &str| {
        let pdf = std::fs::read(dir.join(name)).unwrap();
        // The default mode's banner names the engine retex stands in for.
        String::from_utf8_lossy(&pdf).contains("(pdfTeX 1.40.28 compatible))")
    };
    assert!(text("p.pdf"));
    assert!(!text("l.pdf"));
    // The default mode's producer is retex (#109).
    let producer = format!("/Producer (retex-{})", env!("CARGO_PKG_VERSION"));
    for name in ["p.pdf", "l.pdf"] {
        let pdf = std::fs::read(dir.join(name)).unwrap();
        assert!(String::from_utf8_lossy(&pdf).contains(&producer), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// With `\DocumentMetadata`, LaTeX writes a producer of its own from the
/// engine's name and version, in the Info dictionary and in the XMP
/// packet: retex's name in the default mode, LaTeX's in the compatibility
/// mode; the author's stays in both (#109).
#[test]
fn producer_with_document_metadata() {
    let dir = std::env::temp_dir().join(format!("retex-producer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |setup: &str| {
        format!(
            "\\DocumentMetadata{{}}\n\\documentclass{{article}}\n\\usepackage{{hyperref}}\n\
             {setup}\n\\begin{{document}}\nx\n\\end{{document}}\n"
        )
    };
    std::fs::write(dir.join("auto.tex"), doc("")).unwrap();
    std::fs::write(dir.join("own.tex"), doc("\\hypersetup{pdfproducer={Me}}")).unwrap();
    let run = |args: &[&str], name: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(args)
            .arg(format!("{name}.tex"))
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let pdf = std::fs::read(dir.join(format!("{name}.pdf"))).unwrap();
        String::from_utf8_lossy(&pdf).into_owned()
    };
    let names = |pdf: &str, producer: &str| {
        (
            pdf.contains(&format!("/Producer ({producer}")),
            pdf.contains(&format!("<pdf:Producer>{producer}")),
        )
    };
    let retex = format!("retex-{}", env!("CARGO_PKG_VERSION"));
    let pdf = run(&[], "auto");
    assert_eq!(names(&pdf, &retex), (true, true));
    assert_eq!(names(&pdf, "luahbtex-"), (false, false));
    let pdf = run(&[], "own");
    assert_eq!(names(&pdf, &retex), (false, false));
    assert!(names(&pdf, "Me").1);
    let pdf = run(&["--compat=lualatex"], "auto");
    assert_eq!(names(&pdf, "luahbtex-"), (true, true));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A document whose own package uses a pdfTeX primitive that lualatex
/// lacks, with no signal in its sources, runs again as pdflatex after
/// its first pass fails; the next build starts as pdflatex.
#[test]
fn default_mode_runs_again_as_pdflatex() {
    if Command::new("kpsewhich")
        .arg("pdflatex.ini")
        .output()
        .map_or(true, |o| o.stdout.is_empty())
    {
        eprintln!("skipped: no pdflatex.ini");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pdflatex-rerun-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("mystyle.sty"),
        r"\ProvidesPackage{mystyle}
\def\same#1#2{\ifnum\pdfstrcmp{#1}{#2}=0 same\else different\fi}
",
    )
    .unwrap();
    std::fs::write(
        dir.join("doc.tex"),
        r"\documentclass{article}
\usepackage{mystyle}
\begin{document}
A and A: \same{A}{A}.
\end{document}
",
    )
    .unwrap();
    let run = || {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["--color=never", "--force", "doc.tex"])
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{err}");
        err
    };
    let why = ", as pdflatex (\\pdfstrcmp undefined in LuaTeX, doc.tex:4)";
    let first = run();
    assert!(first.contains(why), "{first}");
    assert!(!first.contains("error"), "{first}");
    let second = run();
    assert!(second.contains(why), "{second}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The build that runs again as pdflatex is the one reported: the
/// errors of the pass in LuaTeX's mode are not counted, an error shown
/// before the switch is said to be of LuaTeX's mode, and the pdfTeX
/// primitive that caused the switch is not reported as an error.
#[test]
fn the_build_as_pdflatex_is_the_one_reported() {
    if Command::new("kpsewhich")
        .arg("pdflatex.ini")
        .output()
        .map_or(true, |o| o.stdout.is_empty())
    {
        eprintln!("skipped: no pdflatex.ini");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pdflatex-report-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("doc.tex"),
        r"\documentclass{article}
\undefinedbeforemap
\PackageWarning{mine}{a warning}
\usepackage{graphicx}
\pdfmapfile{+nosuch-regular.map}
\graphicspath{{images/}}
\begin{document}
Text.
\includegraphics{intro/robots.pdf}
\end{document}
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--color=never", "doc.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        err.contains("as pdflatex (\\pdfmapfile undefined in LuaTeX, doc.tex:5)"),
        "{err}"
    );
    assert!(!err.contains("undefined command \\pdfmapfile"), "{err}");
    assert!(
        err.contains(
            "retex: building again as pdflatex (\\pdfmapfile undefined in LuaTeX, doc.tex:5); \
             the error above comes from LuaTeX's mode and is not counted"
        ),
        "{err}"
    );
    // The build as pdflatex reports its own errors, the one shown during
    // the pass in LuaTeX's mode included.
    assert_eq!(
        err.matches("undefined command \\undefinedbeforemap")
            .count(),
        2,
        "{err}"
    );
    assert!(
        err.contains("wrote doc.pdf with 2 errors and 2 warnings"),
        "{err}"
    );
    assert!(!err.contains("in no package"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// pdfTeX's expandable utilities in the pdfTeX identity: the lines are
/// those `pdftex -ini -etex` (1.40.28) prints for the same probe.
#[test]
fn pdftex_utilities_print_what_pdftex_prints() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-util-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("u.tex"),
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\show#1{\immediate\write16{[#1]}}
\def\a{abc}
\show{strcmp \pdfstrcmp{abc}{abd} \pdfstrcmp{b}{a} \pdfstrcmp{\a}{abc}}
\show{escstr \pdfescapestring{(a)\string\b}}
\show{escname \pdfescapename{a b#c/d}}
\show{eschex \pdfescapehex{AZ} unhex \pdfunescapehex{414243}}
\show{md5 \pdfmdfivesum{retex}}
\show{size \pdffilesize{nothere.tex}|}
\show{shell \the\pdfshellescape}
\csname end\endcsname
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdftex", "-ini", "-interaction=batchmode", "u.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("u.log")).unwrap_or_default();
    let lines: Vec<&str> = log.lines().filter(|l| l.starts_with('[')).collect();
    assert_eq!(
        lines,
        [
            "[strcmp -1 1 0]",
            r"[escstr \(a\)\\b]",
            "[escname a#20b#23#23c#2Fd]",
            "[eschex 415A unhex ABC]",
            "[md5 69C829B8DCC2789D28BF7634678D1D38]",
            "[size |]",
            "[shell 2]",
        ],
        "{}\n{log}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// pdfTeX's primitives that LuaTeX writes as one of its primitives and a
/// keyword (`\pdfannot` for `\pdfextension annot`): pdfTeX's names, and
/// they work. The lines are those `pdftex -ini -etex` prints.
#[test]
fn pdftex_keyword_primitives_work_under_their_names() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-alias-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("a.tex"),
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\show#1{\immediate\write16{[#1]}}
\show{annot \meaning\pdfannot; compress \meaning\pdfcompresslevel; lastobj \meaning\pdflastobj}
\pdfcompresslevel=3 \pdfobjcompresslevel=0
\show{compresslevel \the\pdfcompresslevel}
\pdfoutput=1 \pdfpagewidth=200pt \pdfpageheight=100pt
\immediate\pdfobj{<< /A 1 >>}\show{lastobj \the\pdflastobj}
\shipout\hbox{\pdfliteral{0 0 m 10 10 l S}x\pdfannot width 10pt height 10pt depth 0pt {/Subtype /Text}}
\csname end\endcsname
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdftex", "-ini", "-interaction=batchmode", "a.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("a.log")).unwrap_or_default();
    let lines: Vec<&str> = log
        .lines()
        .filter(|l| (l.starts_with('[') && l.contains(' ')) || l.starts_with('!'))
        .collect();
    assert_eq!(
        lines,
        [
            r"[annot \pdfannot; compress \pdfcompresslevel; lastobj \pdflastobj]",
            "[compresslevel 3]",
            "[lastobj 1]",
            "[0] )",
        ],
        "{}\n{log}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pdf = std::fs::read(dir.join("a.pdf")).unwrap();
    assert!(
        pdf.windows(13).any(|w| w == b"/Subtype /Tex"),
        "no annotation"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs `retex --compat=pdftex -ini` on a file `name` holding `text` and
/// returns the lines of its log from the one that opens the file to the
/// last before the output summary, without trailing spaces.
fn pdftex_ini_log(name: &str, text: &[u8]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = format!("{name}.tex");
    std::fs::write(dir.join(&file), text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdftex", "-ini", "-interaction=batchmode", &file])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read(dir.join(format!("{name}.log"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let log: String = log.iter().map(|&b| char::from(b)).collect();
    let lines: Vec<String> = log
        .lines()
        .skip_while(|l| !l.starts_with("(./"))
        .take_while(|l| !l.starts_with("Output written") && !l.starts_with("No pages"))
        .map(|l| l.trim_end().to_owned())
        .collect();
    assert!(
        !lines.is_empty(),
        "{}\n{log}",
        String::from_utf8_lossy(&out.stderr)
    );
    lines
}

/// Compares log lines with the lines `pdftex -ini -etex` (1.40.28, without
/// a TCX file) writes for the same probe.
fn assert_lines(got: &[String], expected: &str) {
    let expected: Vec<&str> = expected.lines().collect();
    assert_eq!(got, expected, "\n{}", got.join("\n"));
}

/// An ISO-8859-1 file in the pdfTeX identity: every byte is a character,
/// printed in `^^` notation outside 32 to 126 (in messages, `\write`,
/// `\meaning`, `\string` and error contexts), and codes are 0 to 255.
#[test]
fn latin1_input_prints_as_pdftex_prints_it() {
    let hi: String = (0x80..=0xFFu8).map(char::from).collect();
    let ctrl: String = (1..32u8)
        .filter(|c| ![9, 10, 13].contains(c))
        .map(char::from)
        .collect();
    let text = r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6 \catcode`\^=7
\scrollmode
\def\m#1{\immediate\write16{[#1]}}
\m{hi:HI}
\message{ctrl:CTRL}
\m{line \the\inputlineno}
\catcode`\é=11 \def\café{coffee}\m{\meaning\café\space\expandafter\string\csname café\endcsname}
\m{\number`\é\space\number`\^^ff}
\lccode`\É=`\é \uccode`\é=`\É \uppercase{\m{é ü}}\lowercase{\m{É}}
\catcode`\é=13 \defé{E-ACUTE}\m{é \meaningé}
\escapechar=`\é \m{\string\relax}\escapechar=`\\ \catcode`\é=12
\m{\pdfescapehex{é} \pdfmdfivesum{é}}
\m{tab:xTABTAB}
HIA\undefinedA HIB
\char300
\m{\the\mathcode`a}
\csname end\endcsname
"
    .replace("TAB", "\t")
    .replace("HIA", &hi.chars().take(20).collect::<String>())
    .replace("HIB", &hi.chars().skip(20).take(20).collect::<String>())
    .replace("HI", &hi)
    .replace("CTRL", &ctrl);
    // ISO-8859-1: one byte per character.
    let bytes: Vec<u8> = text.chars().map(|c| c as u8).collect();
    let lines = pdftex_ini_log("latin1", &bytes);
    assert_lines(
        &lines,
        r"(./latin1.tex
[hi:^^80^^81^^82^^83^^84^^85^^86^^87^^88^^89^^8a^^8b^^8c^^8d^^8e^^8f^^90^^91^^9
2^^93^^94^^95^^96^^97^^98^^99^^9a^^9b^^9c^^9d^^9e^^9f^^a0^^a1^^a2^^a3^^a4^^a5^^
a6^^a7^^a8^^a9^^aa^^ab^^ac^^ad^^ae^^af^^b0^^b1^^b2^^b3^^b4^^b5^^b6^^b7^^b8^^b9^
^ba^^bb^^bc^^bd^^be^^bf^^c0^^c1^^c2^^c3^^c4^^c5^^c6^^c7^^c8^^c9^^ca^^cb^^cc^^cd
^^ce^^cf^^d0^^d1^^d2^^d3^^d4^^d5^^d6^^d7^^d8^^d9^^da^^db^^dc^^dd^^de^^df^^e0^^e
1^^e2^^e3^^e4^^e5^^e6^^e7^^e8^^e9^^ea^^eb^^ec^^ed^^ee^^ef^^f0^^f1^^f2^^f3^^f4^^
f5^^f6^^f7^^f8^^f9^^fa^^fb^^fc^^fd^^fe^^ff]

ctrl:^^A^^B^^C^^D^^E^^F^^G^^H^^K^^L^^N^^O^^P^^Q^^R^^S^^T^^U^^V^^W^^X^^Y^^Z^^[^^
\^^]^^^^^_
[line 6]
! Undefined control sequence.
<write> [\meaning \caf^^e9 \space
                                  \expandafter \string \csname caf^^e9\endcs...
...
l.7 ...xpandafter\string\csname caf^^e9\endcsname}

The control sequence at the end of the top line
of your error message was never \def'ed. If you have
misspelled it (e.g., `\hobx'), type `I' and the correct
spelling (e.g., `I\hbox'). Otherwise just continue,
and I'll forget about whatever was undefined.

[macro:->coffee\caf^^e9]
! Undefined control sequence.
<write> [\number `\^^e9 \space
                               \number `\^^ff]
...
l.8 \m{\number`\^^e9\space\number`\^^ff}

The control sequence at the end of the top line
of your error message was never \def'ed. If you have
misspelled it (e.g., `\hobx'), type `I' and the correct
spelling (e.g., `I\hbox'). Otherwise just continue,
and I'll forget about whatever was undefined.

[233255]
[^^c9 ^^fc]
[^^e9]
[E-ACUTE macro:->E-ACUTE]
[^^e9relax]
[E9 3406877694691DDD1DFB0ACA54681407]
[tab:x^^I^^I]
! Undefined control sequence.
l.14 ...^8c^^8d^^8e^^8f^^90^^91^^92^^93\undefinedA
                                                   ^^94^^95^^96^^97^^98^^99^...
The control sequence at the end of the top line
of your error message was never \def'ed. If you have
misspelled it (e.g., `\hobx'), type `I' and the correct
spelling (e.g., `I\hbox'). Otherwise just continue,
and I'll forget about whatever was undefined.

! Bad character code (300).
l.15 \char300

A character number must be between 0 and 255.
I changed this one to zero.

[29025]
[0] )",
    );
}

/// A UTF-8 file in the pdfTeX identity: each byte of a multi-byte
/// character is a character of its own, and `^^^^` is not LuaTeX's
/// notation. The lines are those `pdftex -ini -etex` writes.
#[test]
fn utf8_input_is_read_as_bytes() {
    let text = r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6 \catcode`\^=7
\scrollmode
\def\m#1{\immediate\write16{[#1]}}
\m{café ü €}
\message{àéîõü çñß ÀÉÎÕÜ ÇÑ € œŒ æÆ øØ åÅ — “” ‘’ «» … § ¶ ° ± × ÷}
\m{\number`é}
\m{^^^^00e9}
\csname end\endcsname
";
    let lines = pdftex_ini_log("utf8", text.as_bytes());
    assert_lines(
        &lines,
        r"(./utf8.tex
[caf^^c3^^a9 ^^c3^^bc ^^e2^^82^^ac]

^^c3^^a0^^c3^^a9^^c3^^ae^^c3^^b5^^c3^^bc ^^c3^^a7^^c3^^b1^^c3^^9f ^^c3^^80^^c3^
^89^^c3^^8e^^c3^^95^^c3^^9c ^^c3^^87^^c3^^91 ^^e2^^82^^ac ^^c5^^93^^c5^^92 ^^c3
^^a6^^c3^^86 ^^c3^^b8^^c3^^98 ^^c3^^a5^^c3^^85 ^^e2^^80^^94 ^^e2^^80^^9c^^e2^^8
0^^9d ^^e2^^80^^98^^e2^^80^^99 ^^c2^^ab^^c2^^bb ^^e2^^80^^a6 ^^c2^^a7 ^^c2^^b6
^^c2^^b0 ^^c2^^b1 ^^c3^^97 ^^c3^^b7
[195^^a9]
[^^^^00e9]
 )",
    );
}

/// `-8bit` makes every byte printable, as with `pdftex -ini -8bit`.
#[test]
fn eight_bit_option_prints_bytes() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-8bit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("b.tex"),
        b"\\catcode`\\{=1 \\catcode`\\}=2 \\immediate\\write16{[\xe9\x01]}\\csname end\\endcsname\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=pdftex",
            "-ini",
            "-8bit",
            "-interaction=batchmode",
            "b.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read(dir.join("b.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        log.windows(4).any(|w| w == b"[\xe9\x01]"),
        "{}",
        String::from_utf8_lossy(&log)
    );
}

/// Runs `src` as `name.tex` under `retex --compat=pdftex -ini` and
/// returns the log, then the standard error.
fn run_ini(name: &str, src: &str) -> String {
    run_ini_with(name, src, &[])
}

/// [`run_ini`] with files of the repository (`tests/gate/m0.pdf`) copied
/// next to the probe.
fn run_ini_with(name: &str, src: &str, files: &[&str]) -> String {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.tex")), src).unwrap();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for f in files {
        let from = repo.join(f);
        std::fs::copy(&from, dir.join(from.file_name().unwrap())).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=pdftex",
            "-ini",
            "-interaction=batchmode",
            &format!("{name}.tex"),
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    format!("{log}\n{}", String::from_utf8_lossy(&out.stderr))
}

/// The probe's lines that start with `[`.
fn shown(log: &str) -> Vec<&str> {
    log.lines().filter(|l| l.starts_with('[')).collect()
}

/// `\pdfmatch` and `\pdflastmatch`: the lines `pdftex -ini -etex`
/// (1.40.28) prints for the same probe, its warning for an invalid
/// pattern and its error for a negative match number.
#[test]
fn pdfmatch_matches_as_pdftex() {
    let log = run_ini(
        "m",
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\show#1{\immediate\write16{[#1]}}
\def\l#1{\pdflastmatch#1}
\def\t#1#2{\show{#1 | #2 => \pdfmatch{#1}{#2} : \l0 , \l1 , \l2 , \l3}}
\t{ab(cd)*ef(gh)(ij)}{abefghij}
\t{(a|ab)(c|bcd)(d*)}{abcd}
\t{[[:digit:]]+x}{ab123x}
\t{(a|b)*c}{abac}
\t{((a)|b)+}{ab}
\t{x}{abc}
\t{(}{abc}
\t{a$}{ba}
\show{icase \pdfmatch icase{ABC}{xabcx} \l0}
\show{subcount \pdfmatch subcount 2 {(a)(b)(c)}{abc} \l0 \l1 \l2}
\show{neg \l{-1}}
\csname end\endcsname
",
    );
    assert_eq!(
        shown(&log),
        [
            "[ab(cd)*ef(gh)(ij) | abefghij => 1 : 0->abefghij, -1->, 4->gh, 6->ij]",
            "[(a|ab)(c|bcd)(d*) | abcd => 1 : 0->abcd, 0->a, 1->bcd, 4->]",
            "[[[:digit:]]+x | ab123x => 1 : 2->123x, -1->, -1->, -1->]",
            "[(a|b)*c | abac => 1 : 0->abac, 2->a, -1->, -1->]",
            "[((a)|b)+ | ab => 1 : 0->ab, 1->b, 0->a, -1->]",
            "[x | abc => 0 : -1->, -1->, -1->, -1->]",
            "[( | abc => -1 : -1->, -1->, -1->, -1->]",
            "[a$ | ba => 1 : 1->a, -1->, -1->, -1->]",
            "[icase 1 1->abc]",
            "[subcount 1 0->abc0->a-1->]",
            "[neg 0->abc]",
        ],
        "{log}"
    );
    assert!(
        log.contains("\n\n\npdfTeX warning: pdftex: \\pdfmatch: Unmatched ( or \\(\n[( | abc"),
        "{log}"
    );
    assert!(log.contains("! Bad match number (-1).\n"), "{log}");
}

/// The timer, `\pdffiledump`, the conditionals and `\pdfprimitive` with
/// pdfTeX's names: the lines `pdftex -ini -etex` prints.
#[test]
fn pdftex_conditionals_timer_and_file_dump() {
    let log = run_ini(
        "u2",
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\show#1{\immediate\write16{[#1]}}
\show{elapsed \ifnum\pdfelapsedtime<655360 small\else big\fi}
\pdfresettimer
\show{reset \ifnum\pdfelapsedtime<65536 small\else big\fi}
\show{dump \pdffiledump offset 2 length 5 {u2.tex}|\pdffiledump{u2.tex}|}
\show{dumpneg \pdffiledump length -3{u2.tex}|}
\show{abs \ifpdfabsnum -5>3 y\else n\fi \ifpdfabsdim -5pt<3pt y\else n\fi \unless\ifpdfabsnum-2=2 y\else n\fi}
\show{prim \ifpdfprimitive\pdfpagewidth y\else n\fi \ifpdfprimitive\relax y\else n\fi \ifpdfprimitive\undefined y\else n\fi}
\let\pdfpagewidth\relax
\show{prim3 \ifpdfprimitive\pdfpagewidth y\else n\fi}
\pdfprimitive\pdfpagewidth=100pt
\show{prim4 \the\pdfprimitive\pdfpagewidth}
\show{meanings \meaning\ifpdfabsnum, \meaning\pdfelapsedtime, \meaning\pdffiledump}
\show{abs \ifdefined\ifabsnum y\else n\fi}
\csname end\endcsname
",
    );
    assert_eq!(
        shown(&log),
        [
            "[elapsed small]",
            "[reset small]",
            "[dump 6174636F64||]",
            "[dumpneg |]",
            "[abs ynn]",
            "[prim yyn]",
            "[prim3 n]",
            "[prim4 100.0pt]",
            r"[meanings \ifpdfabsnum, \pdfelapsedtime, \pdffiledump]",
            "[abs n]",
        ],
        "{log}"
    );
    assert!(log.contains("! Bad dump length (-3).\n"), "{log}");
}

/// pdfTeX's parameters, with the values `\the` gives in `pdftex -ini
/// -etex`, its commands as whatsits, and the `/ID` of `\pdftrailerid`
/// (the MD5 of the texts, as in pdfTeX's PDF).
#[test]
fn pdftex_parameters_and_output_commands() {
    let names = [
        "pdfmajorversion",
        "pdfminorversion",
        "pdfdecimaldigits",
        "pdfcompresslevel",
        "pdfimageresolution",
        "pdfgamma",
        "pdfimagegamma",
        "pdfimagehicolor",
        "pdfomitcharset",
        "pdfomitinfodict",
        "pdfinfoomitdate",
        "pdfsuppressptexinfo",
        "pdfsuppresswarningdupdest",
        "pdfsuppresswarningdupmap",
        "pdfsuppresswarningpagegroup",
        "pdfptexuseunderscore",
        "pdftracingfonts",
        "tracingstacklevels",
        "pdfadjustinterwordglue",
        "pdfprependkern",
        "pdfappendkern",
        "pdfeachlineheight",
        "pdfeachlinedepth",
        "pdffirstlineheight",
        "pdflastlinedepth",
        "pdfignoreddimen",
        "pdfhorigin",
        "pdfpxdimen",
    ];
    let mut src = String::from(
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\t#1{\immediate\write16{[\string#1=\the#1]}}
",
    );
    for n in names {
        src.push_str(&format!("\\t\\{n}\n"));
    }
    src.push_str(
        r"\pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdftrailerid{abc}\pdftrailerid{xyz}
\pdfsuppressptexinfo=-1 \pdfinfoomitdate=1
\setbox0\hbox{\pdffakespace\pdfinterwordspaceon\pdfinterwordspaceoff\pdfrunninglinkon\pdfrunninglinkoff}
\showboxdepth=1 \showboxbreadth=10 \showbox0
\shipout\hbox{x}
\csname end\endcsname
",
    );
    let dir = std::env::temp_dir().join(format!("retex-pdftex-par-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("par.tex"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=pdftex",
            "-ini",
            "-interaction=batchmode",
            "par.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("par.log")).unwrap_or_default();
    let pdf = std::fs::read(dir.join("par.pdf")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let values = [
        "1",
        "4",
        "3",
        "9",
        "72",
        "1000",
        "2200",
        "1",
        "0",
        "0",
        "0",
        "0",
        "0",
        "0",
        "0",
        "0",
        "0",
        "0",
        "0",
        "0",
        "0",
        "-1000.0pt",
        "-1000.0pt",
        "-1000.0pt",
        "-1000.0pt",
        "-1000.0pt",
        "72.27pt",
        "1.00375pt",
    ];
    let expected: Vec<String> = names
        .iter()
        .zip(values)
        .map(|(n, v)| format!("[\\{n}={v}]"))
        .collect();
    assert_eq!(
        shown(&log)
            .into_iter()
            .filter(|l| l.contains('='))
            .collect::<Vec<_>>(),
        expected,
        "{}\n{log}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        log.contains(
            "\\pdffakespace\n.\\pdfinterwordspaceon\n.\\pdfinterwordspaceoff\n\
             .\\pdfrunninglinkon\n.\\pdfrunninglinkoff\n"
        ),
        "{log}"
    );
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(
        pdf.contains("<70FB874A43097A25234382390C0BAEB3> <70FB874A43097A25234382390C0BAEB3>"),
        "{pdf}"
    );
    assert!(!pdf.contains("CreationDate") && !pdf.contains("PTEX.Full"));
}

/// `\pdfximagebbox` and `\pdflastximagecolordepth`: what `pdftex -ini
/// -etex` prints for a PNG, a JPEG and a PDF, and its fatal error for a
/// coordinate number out of range.
#[test]
fn pdftex_image_bbox_and_colour_depth() {
    let log = run_ini_with(
        "img",
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\show#1{\immediate\write16{[#1]}}
\pdfoutput=1
\def\b{\the\pdflastximagecolordepth: \pdfximagebbox\pdflastximage 1, \pdfximagebbox\pdflastximage 2, \pdfximagebbox\pdflastximage 3, \pdfximagebbox\pdflastximage 4}
\show{none \the\pdflastximagecolordepth}
\pdfximage{palette.png}\show{palette \b}
\pdfximage{cmyk.jpg}\show{cmyk \b}
\pdfximage{m0.pdf}\show{m0 \b}
\show{bad \pdfximagebbox\pdflastximage 5|}
\csname end\endcsname
",
        &[
            "tests/gate/fonts-graphics/palette.png",
            "tests/gate/fonts-graphics/cmyk.jpg",
            "tests/gate/m0.pdf",
        ],
    );
    assert_eq!(
        shown(&log),
        [
            "[none 0]",
            "[palette 4: 0.0pt, 0.0pt, 0.0pt, 0.0pt]",
            "[cmyk 8: 0.0pt, 0.0pt, 0.0pt, 0.0pt]",
            "[m0 0: 0.0pt, 0.0pt, 597.50829pt, 845.0471pt]",
        ],
        "{log}"
    );
    assert!(
        log.contains("! pdfTeX error (pdfximagebbox): invalid parameter.\n"),
        "{log}"
    );
    assert!(
        log.contains("\n!  ==> Fatal error occurred, no output PDF file produced!"),
        "{log}"
    );
}

/// pdfTeX's spacing codes, line metrics and `\pdfignoreddimen`: the
/// values, box dimensions, glue and kerns `pdftex -ini -etex` shows for
/// the same probe (where retex shows a glue or a kern as LuaTeX does,
/// only the amounts are compared).
#[test]
fn pdftex_spacing_codes_and_line_metrics() {
    let log = run_ini(
        "sp",
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\show#1{\immediate\write16{[#1]}}
\tracingonline1 \showboxdepth100 \showboxbreadth100
\font\f=cmr10 \f \hsize=100pt \parfillskip=0pt plus 1fil \baselineskip=12pt \tolerance=10000
\knbscode\f`.=200 \stbscode\f`.=1500 \shbscode\f`.=-2000 \knbccode\f`?=150 \knaccode\f`(=-50 \knbscode\f 200=7
{\knbscode\f`b=5 }
\show{codes \the\knbscode\f`. \the\stbscode\f`. \the\shbscode\f`. \the\knbccode\f`? \the\knaccode\f`( \the\knbscode\f 200 \the\knbscode\f`b \the\knbscode\f`a}
\pdfignoreddimen=-5pt \setbox0\vbox{\showthe\prevdepth}\pdfignoreddimen=-1000pt
\setbox0\vbox{\pdffirstlineheight=20pt \pdflastlinedepth=7pt \pdfeachlineheight=9pt \pdfeachlinedepth=4pt
aaa aaa aaa aaa aaa aaa aaa aaa aaa aaa aaa aaa aaa aaa aaa aaa aaa\par}
\showbox0
\setbox0\vbox{\pdflastlinedepth=0pt aaa\par\showthe\prevdepth}
\pdfadjustinterwordglue=1 \stbscode\f`.=100 \shbscode\f`.=-100 \sfcode`,=3000
\pdfprependkern=1 \pdfappendkern=1 \knbccode\f`z=500 \knaccode\f`z=200 \knaccode\f`x=100
\setbox0\hbox{a. b, ?(? xz zz}
\showbox0
\csname end\endcsname
",
    );
    assert!(log.contains("\n[codes 2001000-1000150-50750]\n"), "{log}");
    for line in [
        "> -5.0pt.",
        "\\vbox(66.0+0.0)x100.0",
        ".\\hbox(20.0+4.0)x100.0, glue set 1.74998",
        ".\\hbox(9.0+4.0)x100.0, glue set 1.74998",
        ".\\hbox(9.0+7.0)x100.0, glue set 66.66658fil",
        "> 0.0pt.",
        " 5.33333 plus 2.66666 minus 0.11111\n.\\f b",
        " 3.33333 plus 1.66666 minus 1.11111\n.\\kern 1.5 (for \\pdfprependkern/\\pdfappendkern)\n.\\f ?",
        ".\\f (\n.\\kern 1.0 (for \\pdfprependkern/\\pdfappendkern)\n.\\f ?",
        ".\\f x\n.\\kern 6.00002 (for \\pdfprependkern/\\pdfappendkern)\n.\\f z\n\
         .\\kern 2.0 (for \\pdfprependkern/\\pdfappendkern)\n",
        ".\\f z\n.\\kern 7.00002 (for \\pdfprependkern/\\pdfappendkern)\n.\\f z\n",
    ] {
        assert!(log.contains(line), "{line}\n{log}");
    }
}

/// `\tracingstacklevels`: `~` and a dot per input level before a traced
/// macro, `~~` and the name only from that many levels on, as `pdftex
/// -ini -etex` prints them.
#[test]
fn pdftex_tracing_stack_levels() {
    let log = run_ini(
        "sl",
        r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\a{\b}\def\b{\c x}\def\c{\d}\def\d{y}
\def\e#1{\f{#1}}\def\f#1{\g{#1}}\def\g#1{z#1}
\tracingmacros=1 \tracingonline=1
\tracingstacklevels=2
\a \e1
\tracingstacklevels=10
\e2
\tracingstacklevels=0
\csname end\endcsname
",
    );
    let expected = "\n~.\\a ->\\b \n~~\\b \n~~\\c \n~~\\d \n\n~.\\e #1->\\f {#1}\n#1<-1\n\
                    ~~\\f \n~~\\g \n\n~.\\e #1->\\f {#1}\n#1<-2\n\n~..\\f #1->\\g {#1}\n\
                    #1<-2\n\n~..\\g #1->z#1\n#1<-2\n";
    assert!(log.contains(expected), "{log}");
}

/// pdfTeX's `\write18` runs its text as a command line, as the shell
/// escape mode allows, and logs what it did: the lines are those
/// `pdftex -ini` (1.40.28) writes for the same file.
#[test]
fn write18_runs_commands_as_pdftex_does() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-w18-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("w.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\
         \\immediate\\write18{kpsewhich --version}\n\
         \\immediate\\write18{echo hi > made.txt}\n\
         \\end\n",
    )
    .unwrap();
    for (mode, kpse, echo, made) in [
        (
            "-shell-restricted",
            "executed safely (allowed)",
            "disabled (restricted)",
            false,
        ),
        ("-shell-escape", "executed", "executed", true),
        ("-no-shell-escape", "disabled", "disabled", false),
    ] {
        let _ = std::fs::remove_file(dir.join("made.txt"));
        Command::new(env!("CARGO_BIN_EXE_retex"))
            .args([
                "--compat=pdftex",
                "-ini",
                mode,
                "-interaction=nonstopmode",
                "w.tex",
            ])
            .current_dir(&dir)
            .output()
            .unwrap();
        let log = std::fs::read_to_string(dir.join("w.log")).unwrap();
        let want = format!(
            "runsystem(kpsewhich --version)...{kpse}.\n\nrunsystem(echo hi > made.txt)...{echo}.\n\n"
        );
        assert!(log.contains(&want), "{mode}: {log}");
        assert_eq!(dir.join("made.txt").exists(), made, "{mode}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// pdfTeX's `/Widths`: thousandths of the font size as `Tf` writes it (4
/// decimals), rounded to a tenth. ec-lmr10's "b" (0.5555 em) is 555.6
/// in pdflatex's PDF, where LuaTeX writes 555.5.
#[test]
fn pdftex_widths_of_type1_fonts() {
    let have = |f: &str| {
        Command::new("kpsewhich")
            .arg(f)
            .output()
            .is_ok_and(|o| !o.stdout.is_empty())
    };
    if !have("ec-lmr10.tfm") || !have("lmr10.pfb") {
        eprintln!("skipped: Latin Modern is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pdftex-widths-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("w.tex"),
        "\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\documentclass{article}\n\
         \\usepackage[T1]{fontenc}\n\\usepackage{lmodern}\n\\begin{document}\nab\n\\end{document}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "w.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let pdf = std::fs::read(dir.join("w.pdf"))
        .unwrap_or_else(|_| panic!("no PDF: {}", String::from_utf8_lossy(&out.stdout)));
    let pdf = String::from_utf8_lossy(&pdf);
    // The widths end with "a" and "b": 500 and 555.6 (the page number
    // "1" comes first).
    assert!(pdf.contains(" 500 555.6]"), "{pdf}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// pdflatex's hyphenation: the 8-bit patterns (French in T1: `hé-té-ro-
/// gènes`, printed with ^^ codes) and TeX82's rule that a word is
/// hyphenated only after glue, so not the first word of a paragraph
/// (LuaTeX hyphenates it). The breaks are pdflatex's.
#[test]
fn pdflatex_hyphenation_8bit_and_after_glue() {
    let have = |f: &str| {
        Command::new("kpsewhich")
            .arg(f)
            .output()
            .is_ok_and(|o| !o.stdout.is_empty())
    };
    if !have("hyph-fr.tex") || !have("ec-lmr10.tfm") {
        eprintln!("skipped: French patterns or Latin Modern missing");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pdftex-hyph-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("h.tex"),
        "\\documentclass{article}\n\\usepackage[utf8]{inputenc}\n\\usepackage[T1]{fontenc}\n\
         \\usepackage{lmodern}\n\\usepackage[french]{babel}\n\\begin{document}\n\
         \\showhyphens{hétérogènes caractéristiques}\n\
         \\parbox{1cm}{anticonstitutionnellement}\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "h.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    // The log has the T1 codes as they are, as TeX Live's pdflatex
    // writes them (cp227.tcx).
    let log = String::from_utf8_lossy(&std::fs::read(dir.join("h.log")).unwrap()).into_owned();
    assert!(
        log.contains("h\u{fffd}-t\u{fffd}-ro-g\u{fffd}nes ca-rac-t\u{fffd}-ris-tiques"),
        "{log}"
    );
    // The first word of the \parbox's paragraph overflows unhyphenated.
    assert!(log.contains("Overfull \\hbox"), "{log}");
    assert!(log.contains("anticonstitutionnellement"), "{log}");
    assert!(!log.contains("an-ti-cons"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// pdfTeX's left protrusion stops at glue, even an empty `\hskip0pt`
/// (LaTeX's `\@hangfrom` puts one before a section number); a box or a
/// zero kern does not stop it. The positions are pdflatex's.
#[test]
fn pdftex_protrusion_stops_at_glue() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-prot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("p.tex"),
        "\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\documentclass{article}\n\
         \\pagestyle{empty}\n\\begin{document}\n\\pdfprotrudechars=2 \\lpcode\\font`1=500\n\
         \\setlength\\parindent{0pt}\\hsize=3in\n\
         \\noindent\\hbox{1}\\ boxed line of text here that fills.\\par\n\
         \\noindent\\hbox{\\hskip0pt 1}\\ boxed with a zero skip first.\\par\n\
         \\noindent\\hskip0pt 1 zero skip before, no box.\\par\n\
         \\noindent\\hbox{\\kern0pt 1}\\ boxed with a zero kern first.\\par\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "p.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let pdf = String::from_utf8_lossy(&std::fs::read(dir.join("p.pdf")).unwrap()).into_owned();
    // The lines' starts: `Td` moves from the previous one, from the
    // origin after `BT`, in thousandths of a bp.
    let mut starts = Vec::new();
    let mut x = 0i64;
    for l in pdf.lines() {
        if l == "BT" {
            x = 0;
        } else if let Some(i) = l.find(" Td") {
            let dx: f64 = l[..i].split(' ').next().unwrap().parse().unwrap();
            x += (dx * 1000.0).round() as i64;
            starts.push(x);
        }
    }
    assert_eq!(starts, [128787, 133768, 133768, 128787], "{pdf}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// TeX82's explicit hyphen: it stays a character, kerned with the letter
/// before it (Times' `r-`), with a break after it; LuaTeX's discretionary
/// lost the kern. pdflatex writes `(user)20(-centric)`.
#[test]
fn explicit_hyphens_are_kerned_as_in_tex82() {
    let have = |f: &str| {
        Command::new("kpsewhich")
            .arg(f)
            .output()
            .is_ok_and(|o| !o.stdout.is_empty())
    };
    if !have("ptmr7t.tfm") {
        eprintln!("skipped: Times (psnfss) is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pdftex-exhyph-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("h.tex"),
        "\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\documentclass{article}\n\
         \\usepackage{times}\n\\pagestyle{empty}\n\\begin{document}\nuser-centric\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "h.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let pdf = String::from_utf8_lossy(&std::fs::read(dir.join("h.pdf")).unwrap()).into_owned();
    assert!(pdf.contains("(user)20(-centric)"), "{pdf}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// TeX82 forms ligatures and kerns within a run of characters of its main
/// loop only: in `{F}ormation` the brace ends the run, and Times' `F`
/// and `o` are not kerned. pdflatex writes `(Formation)` for it and
/// `(F)15(ormation)` for `Formation`.
#[test]
fn kerns_stay_within_a_run_of_characters() {
    let have = |f: &str| {
        Command::new("kpsewhich")
            .arg(f)
            .output()
            .is_ok_and(|o| !o.stdout.is_empty())
    };
    if !have("ptmr7t.tfm") {
        eprintln!("skipped: Times (psnfss) is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pdftex-runs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("k.tex"),
        "\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\documentclass{article}\n\
         \\usepackage{times}\n\\pagestyle{empty}\n\\begin{document}\n\
         {F}ormation\n\n Formation\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "k.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let pdf = String::from_utf8_lossy(&std::fs::read(dir.join("k.pdf")).unwrap()).into_owned();
    assert!(pdf.contains("[(Formation)]TJ"), "{pdf}");
    assert!(pdf.contains("[(F)15(ormation)]TJ"), "{pdf}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// TeX82 hyphenates at most the first word after each glue, and only when
/// a glue, penalty or the like follows it: in `KLS$_{-}$Pythagorean$_{-}$
/// Theorem.html.` no word is hyphenated, and pdflatex leaves the line
/// overfull with `[(Theorem.h)28(tml.)]TJ`, where LuaTeX's rule breaks
/// `The-orem` onto a second line (arXiv 1604.03808v1 got a fourth page).
#[test]
fn only_the_first_word_after_a_glue_is_hyphenated() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-hyphword-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("w.tex"),
        "\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\documentclass[12pt]{article}\n\
         \\setlength{\\textwidth}{6.5in}\n\\pagestyle{empty}\n\\begin{document}\n\\footnotesize\n\
         \\noindent [5] http:$/\\!/$jwilson.coe.uga.edu/EMAT6680Fa2012/Smith/6690/\
         pythagorean$\\%$20theorem/KLS$_{-}$Pythagorean$_{-}$Theorem.html.\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "w.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let pdf = String::from_utf8_lossy(&std::fs::read(dir.join("w.pdf")).unwrap()).into_owned();
    assert!(pdf.contains("[(Theorem.h)28(tml.)]TJ"), "{pdf}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two TeX82 details of pdflatex's output: `\/` after `''` in italics is
/// the italic correction of the ligature ” (0.69612pt in cmti10), which
/// TeX82 has formed by then; and widths are thousandths of the size
/// pdfTeX takes (cmbxti10's "A" is 865.5, not 865.6).
#[test]
fn italic_correction_of_a_ligature_and_widths() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-icr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("i.tex"),
        "\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\documentclass{article}\n\
         \\pagestyle{empty}\n\\begin{document}\n\\showboxdepth=10 \\showboxbreadth=100\n\
         \\setbox0\\hbox{\\textit{employees.''} Managing}\\showbox0\n\
         \\textbf{\\textit{A}}\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "i.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("i.log")).unwrap();
    // An explicit kern, as TeX82 shows it.
    assert!(log.contains("\\kern 0.69612"), "{log}");
    let pdf = String::from_utf8_lossy(&std::fs::read(dir.join("i.pdf")).unwrap()).into_owned();
    assert!(pdf.contains("[865.5]"), "{pdf}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// TeX82 (§1260) loads a font once per name and size: a second `\font`
/// of cmtt9 is the first, so LaTeX's `\hyphenchar\font=-1` for it holds
/// for both (forest's documentation hyphenated its code listings).
#[test]
fn fonts_of_the_same_name_and_size_are_shared() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-fontshare-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("f.tex"),
        "\\documentclass{article}\n\\begin{document}\n\
         \\font\\a=cmtt9 \\hyphenchar\\a=-1 \\font\\b=cmtt9 \\showthe\\hyphenchar\\b\n\
         \\font\\c=cmtt9 at 10pt \\showthe\\hyphenchar\\c\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "f.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("f.log")).unwrap();
    let shown: Vec<&str> = log.lines().filter(|l| l.starts_with("> ")).collect();
    assert_eq!(shown, ["> -1.", "> 45."], "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// TeX82 (§707) looks for a delimiter in the fonts of the current size and
/// then of the larger ones, the small variant before the large one: a
/// `\left(` in a script-style numerator takes cmr10's `(`, where LuaTeX
/// (current size only) takes a cmex variant and the line is higher.
#[test]
fn delimiters_are_searched_in_larger_sizes() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-delim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("delim.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\showboxdepth=1 \\showboxbreadth=10\n\
         \\setbox0\\hbox{$\\frac{a\\left(b^2+c^2\\right)^2}{d}$}\\showbox0\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "-interaction=nonstopmode", "delim.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("delim.log")).unwrap();
    // pdflatex's box; with cmex's variant it is 15.85007pt high.
    assert!(log.contains("\\hbox(13.84996+3.44841)x39.45326"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// pdfTeX's dates: `SOURCE_DATE_EPOCH` gives the PDF dates in UTC; `\time`
/// and the like take it (in UTC too) only with `FORCE_SOURCE_DATE=1`. The
/// Info dictionary is pdfTeX's, one entry a line.
#[test]
fn source_date_and_info_as_pdftex() {
    let dir = std::env::temp_dir().join(format!("retex-pdftex-date-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        "\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\documentclass{article}\n\
         \\begin{document}\n\\typeout{TIME=\\the\\time\\space YEAR=\\the\\year}x\n\\end{document}\n",
    )
    .unwrap();
    let run = |force: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
        cmd.args(["--compat=pdflatex", "-interaction=nonstopmode", "t.tex"])
            .env("RETEX_CACHE", dir.join("cache"))
            .env("SOURCE_DATE_EPOCH", "1700000000")
            .env_remove("FORCE_SOURCE_DATE")
            .current_dir(&dir);
        if force {
            cmd.env("FORCE_SOURCE_DATE", "1");
        }
        let out = cmd.output().unwrap();
        let term = String::from_utf8_lossy(&out.stdout).into_owned();
        let pdf = String::from_utf8_lossy(&std::fs::read(dir.join("t.pdf")).unwrap()).into_owned();
        (term, pdf)
    };
    let (term, pdf) = run(true);
    assert!(term.contains("TIME=1333 YEAR=2023"), "{term}");
    assert!(
        pdf.contains(
            "<<\n/Producer (pdfTeX-1.40.28)\n/Creator (TeX)\n/CreationDate (D:20231114221320Z)\n"
        ),
        "{pdf}"
    );
    assert!(pdf.contains("/PTEX.Fullbanner (This is pdfTeX, "), "{pdf}");
    let (term, pdf) = run(false);
    assert!(!term.contains("YEAR=2023"), "{term}");
    assert!(pdf.contains("/CreationDate (D:20231114221320Z)"), "{pdf}");
    let _ = std::fs::remove_dir_all(&dir);
}
