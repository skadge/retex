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

/// Without -ini, the pdfTeX identity has no format yet: a clear error.
#[test]
fn without_ini_the_pdftex_identity_says_it_has_no_format() {
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--compat=pdflatex", "x.tex"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("works with -ini only so far"), "{err}");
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
