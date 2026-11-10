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
