//! The pass driver reruns until files read by the job stop changing.

use std::process::Command;

fn setup(dir: &std::path::Path) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("mini.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\\dump\n",
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "mini.ini"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(st.status.success() || dir.join("mini.fmt").exists());
    // Reads test.aux and writes the number of passes seen so far + 1,
    // capped at 3 so the document converges.
    std::fs::write(
        dir.join("doc.tex"),
        "\\immediate\\openin1=test.aux\n\
         \\ifeof1 \\count1=0 \\else \\read1 to \\x \\count1=\\x \\closein1 \\fi\n\
         \\ifnum\\count1<3 \\advance\\count1 1 \\fi\n\
         \\message{[seen \\the\\count1]}\n\
         \\immediate\\openout2=test.aux \\immediate\\write2{\\the\\count1}\\immediate\\closeout2\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
}

#[test]
fn reruns_until_aux_files_converge() {
    let dir = std::env::temp_dir().join(format!("retex-passes-{}", std::process::id()));
    setup(&dir);
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    // Pass 1 writes 1, pass 2 reads 1 and writes 2, pass 3 writes 3,
    // pass 4 reads 3 and writes 3 again: converged.
    assert!(
        term.contains("[seen 3]"),
        "terminal:\n{term}\nstderr:\n{err}"
    );
    assert_eq!(err.matches("rerunning").count(), 3, "stderr:\n{err}");

    // Classic single-pass behaviour.
    std::fs::remove_file(dir.join("test.aux")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--passes=1",
            "--compat=lualatex",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("[seen 1]"), "terminal:\n{term}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runs_bibtex_when_citations_change() {
    if Command::new("bibtex").arg("--version").output().is_err() {
        return; // BibTeX is not installed.
    }
    let dir = std::env::temp_dir().join(format!("retex-bibtex-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("db.bib"),
        "@book{knuth, author = {Donald E. Knuth}, title = {The {\\TeX}book}, \
         publisher = {Addison-Wesley}, year = 1984}\n",
    )
    .unwrap();
    // Writes the .aux lines BibTeX reads and reports whether a .bbl exists.
    let doc = |cite: &str| {
        format!(
            "\\immediate\\openin1=bib.bbl\n\
             \\ifeof1 \\message{{[no bbl]}}\\else \\message{{[bbl]}}\\closein1 \\fi\n\
             \\immediate\\openout2=bib.aux\n\
             \\immediate\\write2{{\\string\\citation{{{cite}}}}}\n\
             \\immediate\\write2{{\\string\\bibstyle{{plain}}}}\n\
             \\immediate\\write2{{\\string\\bibdata{{db}}}}\n\
             \\immediate\\closeout2\n\
             \\csname end\\endcsname\n"
        )
    };
    let run = || {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args([
                "--compat=lualatex",
                "-fmt=mini",
                "-interaction=nonstopmode",
                "bib.tex",
            ])
            .env("RETEX_CACHE", &dir)
            .current_dir(&dir)
            .output()
            .unwrap();
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    std::fs::write(dir.join("bib.tex"), doc("knuth")).unwrap();
    // Pass 1 has no .bbl; BibTeX makes one, so pass 2 sees it.
    let (term, err) = run();
    assert!(term.contains("[bbl]"), "terminal:\n{term}\nstderr:\n{err}");
    assert_eq!(err.matches("running bibtex").count(), 1, "stderr:\n{err}");
    assert!(
        err.contains("rerunning (pass 2) because bib.bbl changed"),
        "stderr:\n{err}"
    );
    // Nothing changed: no BibTeX run, a single pass.
    let (_, err) = run();
    assert!(
        !err.contains("bibtex") && !err.contains("rerunning"),
        "stderr:\n{err}"
    );
    // A new citation runs BibTeX again.
    std::fs::write(dir.join("bib.tex"), doc("knuth,other")).unwrap();
    let (_, err) = run();
    assert_eq!(err.matches("running bibtex").count(), 1, "stderr:\n{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reruns_when_a_file_probed_from_lua_appears() {
    // expl3 (LaTeX's \IfFileExists) tests for the .aux file with
    // kpse.find_file; the driver must notice the file appearing.
    let dir = std::env::temp_dir().join(format!("retex-probe-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("probe.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\
         \\directlua{if kpse.find_file(\"probe.aux\") then texio.write_nl(\"[found]\") else texio.write_nl(\"[absent]\") end}\n\
         \\immediate\\openout2=probe.aux \\immediate\\write2{x}\\immediate\\closeout2\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "probe.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("rerunning (pass 2) because probe.aux changed"),
        "stderr:\n{err}"
    );
    assert!(term.contains("[found]"), "terminal:\n{term}");
    let _ = std::fs::remove_dir_all(&dir);
}
