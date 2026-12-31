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
            "--verbose",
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
    // Each pass shows its output, as lualatex run four times.
    assert_eq!(term.matches("[seen ").count(), 4, "terminal:\n{term}");

    // Without --verbose, the output is Lua\TeX's alone.
    std::fs::remove_file(dir.join("test.aux")).unwrap();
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
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("retex:"), "stderr:\n{err}");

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

/// A scratch file written and read back within the pass (the ProfCollege
/// manual's `.listing`, written for every code example) is the pass's own
/// output: its contents changing during the pass is no reason to rerun.
#[test]
fn files_written_then_read_in_a_pass_are_not_dependencies() {
    let dir = std::env::temp_dir().join(format!("retex-passes-scratch-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("scratch.tex"),
        "\\immediate\\openout2=scratch.tmp \\immediate\\write2{\\message{[A]}}\\immediate\\closeout2\n\
         \\input scratch.tmp\n\
         \\immediate\\openout2=scratch.tmp \\immediate\\write2{\\message{[B]}}\\immediate\\closeout2\n\
         \\input scratch.tmp\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "scratch.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        term.contains("[A]") && term.contains("[B]"),
        "terminal:\n{term}"
    );
    assert!(!err.contains("rerunning"), "stderr:\n{err}");
    assert!(!err.contains("do not converge"), "stderr:\n{err}");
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
                "--verbose",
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

/// A database edited alone: BibTeX runs before the first pass, from the
/// `.aux` file of the last build, and the pass reads the new `.bbl` file:
/// no pass is spent on the old one (#76). An edit of the database with a
/// new citation runs BibTeX before the pass and again after it.
#[test]
fn bibtex_runs_before_the_first_pass_when_only_the_database_changed() {
    if Command::new("bibtex").arg("--version").output().is_err() {
        return; // BibTeX is not installed.
    }
    let dir = std::env::temp_dir().join(format!("retex-bibfirst-{}", std::process::id()));
    setup(&dir);
    let db = |title: &str| {
        format!(
            "@book{{knuth, author = {{Donald E. Knuth}}, title = {{{title}}}, \
             publisher = {{Addison-Wesley}}, year = 1984}}\n\
             @book{{other, author = {{A. Other}}, title = {{Other}}, \
             publisher = {{P}}, year = 2000}}\n"
        )
    };
    let doc = |cite: &str| {
        format!(
            "\\immediate\\openin1=bib.bbl\n\
             \\ifeof1 \\else \\closein1 \\fi\n\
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
                "--verbose",
                "-fmt=mini",
                "-interaction=nonstopmode",
                "bib.tex",
            ])
            .env("RETEX_CACHE", &dir)
            .current_dir(&dir)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let bbl = || std::fs::read_to_string(dir.join("bib.bbl")).unwrap_or_default();
    std::fs::write(dir.join("db.bib"), db("First")).unwrap();
    std::fs::write(dir.join("bib.tex"), doc("knuth")).unwrap();
    // The first build: no files of a last build, BibTeX after pass 1.
    let err = run();
    assert!(err.contains("rerunning (pass 2)"), "stderr:\n{err}");
    // The database alone: BibTeX first, one pass.
    std::fs::write(dir.join("db.bib"), db("Second")).unwrap();
    let err = run();
    assert_eq!(err.matches("running bibtex").count(), 1, "stderr:\n{err}");
    assert!(!err.contains("rerunning"), "stderr:\n{err}");
    assert!(bbl().contains("Second"), "{}", bbl());
    // The database and a citation: BibTeX before and after pass 1.
    std::fs::write(dir.join("db.bib"), db("Third")).unwrap();
    std::fs::write(dir.join("bib.tex"), doc("knuth,other")).unwrap();
    let err = run();
    assert_eq!(err.matches("running bibtex").count(), 2, "stderr:\n{err}");
    assert!(
        bbl().contains("Third") && bbl().contains("Other"),
        "{}",
        bbl()
    );
    // A single pass asked for: nothing runs before it.
    std::fs::write(dir.join("db.bib"), db("Fourth")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "--verbose",
            "--passes=1",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "bib.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("running bibtex"), "stderr:\n{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runs_makeindex_when_index_entries_change() {
    let dir = std::env::temp_dir().join(format!("retex-makeindex-{}", std::process::id()));
    setup(&dir);
    // Writes index entries as makeidx's \makeindex does and reports
    // whether a .ind file exists.
    let doc = |entries: &str| {
        format!(
            "\\immediate\\openin1=idx.ind\n\
             \\ifeof1 \\message{{[no ind]}}\\else \\message{{[ind]}}\\closein1 \\fi\n\
             \\immediate\\openout2=idx.idx\n\
             {entries}\
             \\immediate\\closeout2\n\
             \\csname end\\endcsname\n"
        )
    };
    let entry = |e: &str| format!("\\immediate\\write2{{\\string\\indexentry{{{e}}}{{1}}}}\n");
    let run = || {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args([
                "--compat=lualatex",
                "--verbose",
                "-fmt=mini",
                "-interaction=nonstopmode",
                "idx.tex",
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
    std::fs::write(dir.join("idx.tex"), doc(&entry("alpha"))).unwrap();
    // Pass 1 has no .ind; makeindex makes one, so pass 2 sees it.
    let (term, err) = run();
    assert!(term.contains("[ind]"), "terminal:\n{term}\nstderr:\n{err}");
    assert_eq!(
        err.matches("running makeindex").count(),
        1,
        "stderr:\n{err}"
    );
    assert!(
        err.contains("rerunning (pass 2) because idx.ind changed"),
        "stderr:\n{err}"
    );
    let ind = std::fs::read_to_string(dir.join("idx.ind")).unwrap();
    assert!(ind.contains("alpha"), "{ind}");
    // Nothing changed: no makeindex run, a single pass.
    let (_, err) = run();
    assert!(
        !err.contains("makeindex") && !err.contains("rerunning"),
        "stderr:\n{err}"
    );
    // A new entry runs makeindex again.
    std::fs::write(dir.join("idx.tex"), doc(&(entry("alpha") + &entry("beta")))).unwrap();
    let (_, err) = run();
    assert_eq!(
        err.matches("running makeindex").count(),
        1,
        "stderr:\n{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The index of documentation made with the doc package is made with
/// doc's style (`gind.ist`: `=` separates the sort key); in the
/// compatibility mode, what makeindex rejects does not change the exit
/// status, as with lualatex.
#[test]
fn makeindex_uses_doc_style_and_keeps_lualatex_exit_status() {
    let dir = std::env::temp_dir().join(format!("retex-makeindex-doc-{}", std::process::id()));
    setup(&dir);
    let run = |entries: &str| {
        std::fs::write(
            dir.join("idx.tex"),
            format!(
                "\\input doc.sty\n\\immediate\\openout2=idx.idx\n{entries}\
                 \\immediate\\closeout2\n\\csname end\\endcsname\n"
            ),
        )
        .unwrap();
        let _ = std::fs::remove_file(dir.join("idx.ind"));
        Command::new(env!("CARGO_BIN_EXE_retex"))
            .args([
                "--compat=lualatex",
                "-fmt=mini",
                "-interaction=nonstopmode",
                "idx.tex",
            ])
            .env("RETEX_CACHE", &dir)
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    // A stand-in for doc.sty: only its name matters.
    std::fs::write(dir.join("doc.sty"), "\\relax\n").unwrap();
    let entry = |e: &str| format!("\\immediate\\write2{{\\string\\indexentry{{{e}}}{{1}}}}\n");
    let out = run(&entry("key=shown"));
    let ind = std::fs::read_to_string(dir.join("idx.ind")).unwrap();
    assert!(
        ind.contains("shown") && !ind.contains("key=shown"),
        "{ind}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Four levels: makeindex rejects the entry.
    let out = run(&entry("a>b>c>d>e"));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("makeindex"), "stderr:\n{err}");
    assert_eq!(out.status.code(), Some(0), "stderr:\n{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// In the default mode, an index tool the document runs itself (imakeidx
/// runs `makeindex <job>.idx`) works in the hidden directory where the
/// `.idx` file is, in process, its messages go to the log, and the pass
/// driver leaves the `.ind` file it made alone.
#[test]
fn index_tools_run_in_the_hidden_directory() {
    let dir = std::env::temp_dir().join(format!("retex-imakeidx-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("ix.tex"),
        "\\immediate\\openout2=ix.idx\n\
         \\immediate\\write2{\\string\\indexentry{alpha}{1}}\n\
         \\immediate\\closeout2\n\
         \\directlua{os.execute('makeindex ix.idx')}\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-fmt=mini", "ix.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let term = String::from_utf8_lossy(&out.stdout);
    let aux: Vec<_> = std::fs::read_dir(dir.join(".retex"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    let ind = std::fs::read_to_string(aux[0].join("ix.ind")).unwrap_or_default();
    assert!(ind.contains("alpha"), "stdout:\n{term}\nstderr:\n{err}");
    let ilg = std::fs::read_to_string(aux[0].join("ix.ilg")).unwrap_or_default();
    assert!(ilg.contains("[retex "), "{ilg}");
    assert!(!dir.join("ix.ind").exists());
    assert!(
        !err.contains("running makeindex") && !err.contains("Scanning input"),
        "stderr:\n{err}"
    );
    assert!(!term.contains("Scanning input"), "stdout:\n{term}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file written in a subdirectory (`\include{chapters/one}` writes
/// `chapters/one.aux`) goes to the same subdirectory of the hidden
/// directory, made as needed, and is read back from there.
#[test]
fn files_of_subdirectories_in_the_hidden_directory() {
    let dir = std::env::temp_dir().join(format!("retex-subdir-{}", std::process::id()));
    setup(&dir);
    std::fs::create_dir_all(dir.join("chapters")).unwrap();
    std::fs::write(
        dir.join("sub.tex"),
        "\\immediate\\openin1=chapters/one.aux\n\
         \\ifeof1 \\message{[absent]}\\else \\read1 to \\x \\message{[read \\x]}\\closein1 \\fi\n\
         \\immediate\\openout2=chapters/one.aux \\immediate\\write2{seen}\\immediate\\closeout2\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-fmt=mini", "sub.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{term}\nstderr:\n{err}");
    assert!(!dir.join("chapters/one.aux").exists());
    let aux: Vec<_> = std::fs::read_dir(dir.join(".retex"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    let written = std::fs::read_to_string(aux[0].join("chapters/one.aux")).unwrap_or_default();
    assert_eq!(written.trim(), "seen");
    // The second pass read what the first wrote.
    let log = std::fs::read_to_string(aux[0].join("sub.log")).unwrap_or_default();
    assert!(log.contains("[read seen"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file the document writes (pdfx writes its patched XMP packet) is
/// embedded from the hidden directory by `\pdfextension obj file`.
#[test]
fn objects_embed_files_written_in_the_hidden_directory() {
    let dir = std::env::temp_dir().join(format!("retex-objfile-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("emb.tex"),
        "\\directlua{tex.enableprimitives('', tex.extraprimitives())}\n\
         \\outputmode=1 \\pdfvariable compresslevel=0\n\
         \\immediate\\openout2=meta.xmpi \\immediate\\write2{retex-embedded}\\immediate\\closeout2\n\
         \\immediate\\pdfextension obj stream file{meta.xmpi}\n\
         \\pdfextension catalog{/Metadata \\pdffeedback lastobj 0 R}\n\
         \\shipout\\hbox{}\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-fmt=mini", "emb.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{term}\nstderr:\n{err}");
    assert!(!dir.join("meta.xmpi").exists());
    let pdf = std::fs::read(dir.join("emb.pdf")).unwrap();
    assert!(
        pdf.windows(14).any(|w| w == b"retex-embedded"),
        "stderr:\n{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// doc's change history (`.glo`) is made into `.gls` with `gglo.ist`,
/// in process.
#[test]
fn makeindex_makes_the_change_history_of_doc() {
    let dir = std::env::temp_dir().join(format!("retex-makeindex-glo-{}", std::process::id()));
    setup(&dir);
    std::fs::write(dir.join("doc.sty"), "\\relax\n").unwrap();
    std::fs::write(
        dir.join("g.tex"),
        "\\input doc.sty\n\\immediate\\openout2=g.glo\n\
         \\immediate\\write2{\\string\\glossaryentry{v1.0=v1.0>General:>First}{1}}\n\
         \\immediate\\closeout2\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "g.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let gls = std::fs::read_to_string(dir.join("g.gls")).unwrap_or_default();
    assert!(
        gls.contains("theglossary") && gls.contains("First"),
        "{gls}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.join("g.glg").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The glossaries of the glossaries package are made as makeglossaries
/// makes them, from what the package wrote to the `.aux` file: one
/// makeindex run per glossary, with the package's style and letter
/// order; an empty glossary gets `\null`.
#[test]
fn makeindex_makes_the_glossaries_of_the_glossaries_package() {
    let dir = std::env::temp_dir().join(format!("retex-makeglossaries-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("g.ist"),
        "keyword \"\\\\glossaryentry\"\n\
         preamble \"\\\\begin{theglossary}\\n\"\npostamble \"\\n\\\\end{theglossary}\\n\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("g.tex"),
        "\\immediate\\openout2=g.aux\n\
         \\immediate\\write2{\\string\\@newglossary{main}{glg}{gls}{glo}}\n\
         \\immediate\\write2{\\string\\@newglossary{acronym}{alg}{acr}{acn}}\n\
         \\immediate\\write2{\\string\\@istfilename{g.ist}}\n\
         \\immediate\\write2{\\string\\@glsorder{letter}}\n\
         \\immediate\\closeout2\n\
         \\immediate\\openout2=g.acn\n\
         \\immediate\\write2{\\string\\glossaryentry{alpha beta}{1}}\n\
         \\immediate\\write2{\\string\\glossaryentry{alphabet}{1}}\n\
         \\immediate\\closeout2\n\
         \\immediate\\openout2=g.glo \\immediate\\closeout2\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "g.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let acr = std::fs::read_to_string(dir.join("g.acr")).unwrap_or_default();
    // Letter order: "alphabet" before "alpha beta".
    let (a, b) = (acr.find("alphabet"), acr.find("alpha beta"));
    assert!(
        acr.contains("theglossary") && a.is_some() && b.is_some() && a < b,
        "{acr}\n{err}"
    );
    assert!(dir.join("g.alg").is_file());
    assert_eq!(
        std::fs::read_to_string(dir.join("g.gls")).unwrap_or_default(),
        "\\null\n",
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// nomencl's list (`.nlo` into `.nls` with `nomencl.ist`) and the further
/// indexes of the index package (`\newindex{names}{ndx}{nnd}{...}`, its
/// extensions in `\idx@names`, its entries through the `.aux` file).
#[test]
fn makeindex_makes_nomencl_and_index_package_lists() {
    let dir = std::env::temp_dir().join(format!("retex-makeindex-more-{}", std::process::id()));
    setup(&dir);
    std::fs::write(dir.join("nomencl.sty"), "\\relax\n").unwrap();
    std::fs::write(
        dir.join("n.tex"),
        "\\input nomencl.sty\n\
         \\immediate\\openout2=n.nlo\n\
         \\immediate\\write2{\\string\\nomenclatureentry{a$x$@[{$x$}]\\string\\begingroup The unknown|nompageref}{1}}\n\
         \\immediate\\closeout2\n\
         \\expandafter\\def\\csname idx@names\\endcsname{ndx:nnd:thepage}\n\
         \\immediate\\openout2=n.aux\n\
         \\immediate\\write2{\\string\\@writefile{names}{\\string\\indexentry{Knuth}{1}}}\n\
         \\immediate\\closeout2\n\
         \\immediate\\openout2=n.ndx\n\
         \\immediate\\write2{\\string\\indexentry{Knuth}{1}}\n\
         \\immediate\\closeout2\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "n.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let nls = std::fs::read_to_string(dir.join("n.nls")).unwrap_or_default();
    assert!(
        nls.contains("thenomenclature") && nls.contains("The unknown"),
        "{nls}\n{err}"
    );
    assert!(dir.join("n.nlg").is_file());
    let nnd = std::fs::read_to_string(dir.join("n.nnd")).unwrap_or_default();
    assert!(nnd.contains("\\item Knuth"), "{nnd}\n{err}");
    assert!(dir.join("n-ndx.ilg").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

/// With xindex (`xindex.sty` loaded), xindex makes the index, its Lua
/// script run by retex's own Lua: its letter groups are in the `.ind`.
#[test]
fn xindex_makes_the_index_when_the_document_loads_it() {
    let found = Command::new("kpsewhich")
        .arg("xindex.lua")
        .output()
        .is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
    if !found {
        return; // xindex is not installed.
    }
    let dir = std::env::temp_dir().join(format!("retex-xindex-{}", std::process::id()));
    setup(&dir);
    std::fs::write(dir.join("xindex.sty"), "\\relax\n").unwrap();
    std::fs::write(
        dir.join("x.tex"),
        "\\input xindex.sty\n\\immediate\\openout2=x.idx\n\
         \\immediate\\write2{\\string\\indexentry{Bar}{1}}\n\
         \\immediate\\write2{\\string\\indexentry{Bar!Baz}{1}}\n\
         \\immediate\\closeout2\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "x.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let ind = std::fs::read_to_string(dir.join("x.ind")).unwrap_or_default();
    assert!(
        ind.contains("\\textbf{B}") && ind.contains("Bar"),
        "{ind}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `latexmkrc` next to the document gives the command that makes the
/// index (`$makeindex`, with latexmk's `%O`, `%D` and `%S`): here
/// makeindex with the project's style, run by retex's own makeindex.
#[test]
fn latexmkrc_makeindex_makes_the_index() {
    let dir = std::env::temp_dir().join(format!("retex-latexmkrc-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("latexmkrc"),
        "# the project's index\n$makeindex = 'makeindex -s my.ist %O -o %D %S';\n",
    )
    .unwrap();
    std::fs::write(dir.join("my.ist"), "preamble \"\\\\begin{myindex}\\n\"\n").unwrap();
    std::fs::write(
        dir.join("k.tex"),
        "\\immediate\\openout2=k.idx\n\\immediate\\write2{\\string\\indexentry{Bar}{1}}\n\
         \\immediate\\closeout2\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--compat=lualatex",
            "-fmt=mini",
            "-interaction=nonstopmode",
            "k.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let ind = std::fs::read_to_string(dir.join("k.ind")).unwrap_or_default();
    assert!(
        ind.starts_with("\\begin{myindex}") && ind.contains("Bar"),
        "{ind}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `latexmkrc`'s `$bibtex` that names a program not installed: retex's
/// own BibTeX makes the bibliography, and a warning says so.
#[test]
fn latexmkrc_bibtex_falls_back_when_its_program_is_missing() {
    let dir = std::env::temp_dir().join(format!("retex-latexmkrc-bib-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("latexmkrc"),
        "$bibtex = 'retex-no-such-bibtex -W %O %S';\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("db.bib"),
        "@book{knuth, author = {Donald E. Knuth}, title = {The {\\TeX}book}, \
         publisher = {Addison-Wesley}, year = 1984}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.tex"),
        "\\immediate\\openout2=b.aux\n\
         \\immediate\\write2{\\string\\citation{knuth}}\n\
         \\immediate\\write2{\\string\\bibstyle{plain}}\n\
         \\immediate\\write2{\\string\\bibdata{db}}\n\
         \\immediate\\closeout2\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-fmt=mini",
            "-interaction=nonstopmode",
            "--no-aux-dir",
            "b.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let bbl = std::fs::read_to_string(dir.join("b.bbl")).unwrap_or_default();
    assert!(bbl.contains("Knuth"), "{bbl}\n{err}");
    assert!(
        err.contains("the bibliography needs retex-no-such-bibtex, which is not installed"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The `latexmkrc`'s `BIBINPUTS` and `BSTINPUTS` find the databases and
/// the styles, set by `ensure_path` or in the environment; a line that
/// retex does not read gets a warning.
#[test]
fn latexmkrc_search_paths_of_the_bibliography() {
    let dir = std::env::temp_dir().join(format!("retex-latexmkrc-paths-{}", std::process::id()));
    setup(&dir);
    for d in ["bib/more", "bst"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::write(
        dir.join("bib/more/db.bib"),
        "@book{knuth, title = {The {\\TeX}book}}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("bst/own.bst"),
        "ENTRY { title } { } { }\nFUNCTION {book} { \"Own: \" title * write$ newline$ }\n\
         READ\nITERATE {call.type$}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.tex"),
        "\\immediate\\openout2=b.aux\n\
         \\immediate\\write2{\\string\\citation{knuth}}\n\
         \\immediate\\write2{\\string\\bibstyle{own}}\n\
         \\immediate\\write2{\\string\\bibdata{db}}\n\
         \\immediate\\closeout2\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let build = |rc: &str| {
        let _ = std::fs::remove_file(dir.join("b.bbl"));
        std::fs::write(dir.join("latexmkrc"), rc).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args([
                "-fmt=mini",
                "-interaction=nonstopmode",
                "--no-aux-dir",
                "b.tex",
            ])
            .env("RETEX_CACHE", &dir)
            .env_remove("BIBINPUTS")
            .env_remove("BSTINPUTS")
            .current_dir(&dir)
            .output()
            .unwrap();
        (
            std::fs::read_to_string(dir.join("b.bbl")).unwrap_or_default(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (bbl, err) = build("");
    assert!(!bbl.contains("Own:"), "{bbl}\n{err}");
    let sep = if cfg!(windows) { ";" } else { ":" };
    for rc in [
        "ensure_path('BIBINPUTS', './bib//');\nensure_path('BSTINPUTS', './bst//');\n".to_owned(),
        format!(
            "$ENV{{'BIBINPUTS'}} = './bib//{sep}' . $ENV{{'BIBINPUTS'}};\n\
             $ENV{{BSTINPUTS}} = \"./bst//{sep}$ENV{{BSTINPUTS}}\";\n"
        ),
    ] {
        let (bbl, err) = build(&rc);
        assert!(bbl.contains("Own: The {\\TeX}book"), "{rc}{bbl}\n{err}");
        assert!(!err.contains("does not read"), "{err}");
    }
    let (_, err) = build("\n$ENV{'BIBINPUTS'} = join(':', @folders);\n");
    assert!(
        err.contains("this line sets BIBINPUTS in a way retex does not read")
            && err.contains("latexmkrc:2"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The `latexmkrc`'s `LUAINPUTS` finds the Lua files of a project's folder,
/// for `require` and `kpse.find_file`.
#[test]
fn latexmkrc_search_path_of_lua_files() {
    let dir = std::env::temp_dir().join(format!("retex-latexmkrc-lua-{}", std::process::id()));
    setup(&dir);
    std::fs::create_dir_all(dir.join("scripts/more")).unwrap();
    std::fs::write(
        dir.join("scripts/more/ownmodule.lua"),
        "texio.write_nl('log', '[own module]')\nreturn {}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("l.tex"),
        "\\directlua{\n\
         texio.write_nl('log', '[found ' .. tostring(kpse.find_file('ownmodule', 'lua')) .. ']')\n\
         pcall(require, 'ownmodule')}\n\\csname end\\endcsname\n",
    )
    .unwrap();
    let build = |rc: &str, options: &[&str]| {
        std::fs::write(dir.join("latexmkrc"), rc).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["-fmt=mini", "-interaction=nonstopmode", "--no-aux-dir"])
            .args(options)
            .arg("l.tex")
            .env("RETEX_CACHE", &dir)
            .env_remove("LUAINPUTS")
            .current_dir(&dir)
            .output()
            .unwrap();
        (
            std::fs::read_to_string(dir.join("l.log")).unwrap_or_default(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (log, err) = build("", &[]);
    assert!(log.contains("[found nil]"), "{log}\n{err}");
    let sep = if cfg!(windows) { ";" } else { ":" };
    let set = "ensure_path('LUAINPUTS', './scripts//');\n";
    for rc in [
        set.to_owned(),
        format!("$ENV{{'LUAINPUTS'}} = './scripts//{sep}' . $ENV{{'LUAINPUTS'}};\n"),
    ] {
        let (log, err) = build(&rc, &[]);
        assert!(log.contains("[own module]"), "{rc}{log}\n{err}");
        assert!(!log.contains("[found nil]"), "{rc}{log}\n{err}");
        assert!(!err.contains("does not read"), "{err}");
    }
    let (log, _) = build(set, &["--no-latexmkrc"]);
    assert!(log.contains("[found nil]"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The `latexmkrc`'s `TEXFONTS` finds the fonts of a project's folder.
#[test]
fn latexmkrc_search_path_of_the_fonts() {
    let dir = std::env::temp_dir().join(format!("retex-latexmkrc-fonts-{}", std::process::id()));
    setup(&dir);
    std::fs::create_dir_all(dir.join("fonts/more")).unwrap();
    // A font metrics file without characters: the lengths of its parts,
    // the checksum and the design size (10pt), one empty width, height,
    // depth and italic correction, seven parameters.
    let mut tfm: Vec<u8> = [19u16, 2, 1, 0, 1, 1, 1, 1, 0, 0, 0, 7]
        .iter()
        .flat_map(|n| n.to_be_bytes())
        .collect();
    tfm.extend([0, 0, 0, 0, 0, 0xA0, 0, 0]);
    tfm.extend([0; 11 * 4]);
    std::fs::write(dir.join("fonts/more/ownfont.tfm"), tfm).unwrap();
    std::fs::write(
        dir.join("f.tex"),
        "\\font\\own=ownfont \\message{[\\fontname\\own]}\\csname end\\endcsname\n",
    )
    .unwrap();
    let build = |rc: &str, options: &[&str]| {
        std::fs::write(dir.join("latexmkrc"), rc).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["-fmt=mini", "-interaction=nonstopmode", "--no-aux-dir"])
            .args(options)
            .arg("f.tex")
            .env("RETEX_CACHE", &dir)
            .env_remove("TEXFONTS")
            .env_remove("TFMFONTS")
            .current_dir(&dir)
            .output()
            .unwrap();
        (
            std::fs::read_to_string(dir.join("f.log")).unwrap_or_default(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (log, err) = build("", &[]);
    assert!(!log.contains("[ownfont]"), "{log}\n{err}");
    let sep = if cfg!(windows) { ";" } else { ":" };
    let set = "ensure_path('TEXFONTS', './fonts//');\n";
    for rc in [
        set.to_owned(),
        format!("$ENV{{'TEXFONTS'}} = './fonts//{sep}' . $ENV{{'TEXFONTS'}};\n"),
    ] {
        let (log, err) = build(&rc, &[]);
        assert!(log.contains("[ownfont]"), "{rc}{log}\n{err}");
        assert!(!err.contains("does not read"), "{err}");
    }
    let (log, _) = build(set, &["--no-latexmkrc"]);
    assert!(!log.contains("[ownfont]"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// BibTeX runs on each `.aux` file with a bibliography of its own: one
/// apart from the job's (multibib, bibunits), and one of `\include` only
/// with chapterbib.
#[test]
fn bibtex_runs_on_each_bibliography() {
    if Command::new("bibtex").arg("--version").output().is_err() {
        return; // BibTeX is not installed.
    }
    let dir = std::env::temp_dir().join(format!("retex-bibunits-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("db.bib"),
        "@book{knuth, author = {Donald E. Knuth}, title = {The {\\TeX}book}, \
         publisher = {Addison-Wesley}, year = 1984}\n",
    )
    .unwrap();
    std::fs::write(dir.join("chapterbib.sty"), "\\relax\n").unwrap();
    let aux = |name: &str, extra: &str| {
        format!(
            "\\immediate\\openout2={name}.aux\n{extra}\
             \\immediate\\write2{{\\string\\citation{{knuth}}}}\n\
             \\immediate\\write2{{\\string\\bibstyle{{plain}}}}\n\
             \\immediate\\write2{{\\string\\bibdata{{db}}}}\n\
             \\immediate\\closeout2\n"
        )
    };
    let doc = |chapterbib: bool| {
        format!(
            "{}{}{}\\csname end\\endcsname\n",
            if chapterbib {
                "\\input chapterbib.sty\n"
            } else {
                ""
            },
            aux("u", "\\immediate\\write2{\\string\\@input{ch.aux}}\n"),
            aux("B", "") + &aux("ch", ""),
        )
    };
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_retex"))
            .args([
                "--compat=lualatex",
                "--verbose",
                "-fmt=mini",
                "-interaction=nonstopmode",
                "u.tex",
            ])
            .env("RETEX_CACHE", &dir)
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    std::fs::write(dir.join("u.tex"), doc(false)).unwrap();
    let err = String::from_utf8_lossy(&run().stderr).into_owned();
    assert!(
        dir.join("u.bbl").is_file() && dir.join("B.bbl").is_file(),
        "{err}"
    );
    assert!(!dir.join("ch.bbl").exists(), "{err}");
    std::fs::write(dir.join("u.tex"), doc(true)).unwrap();
    let err = String::from_utf8_lossy(&run().stderr).into_owned();
    assert!(dir.join("ch.bbl").is_file(), "{err}");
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
            "--verbose",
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

#[test]
#[cfg(unix)] // snapshots need fork
fn later_passes_resume_from_the_preamble_snapshot() {
    let dir = std::env::temp_dir().join(format!("retex-snapshot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // A format with LaTeX's hook point, \document.
    std::fs::write(
        dir.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\directlua{tex.enableprimitives('', tex.extraprimitives())}\n\
         \\def\\document{\\message{[document]}}\n\\dump\n",
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "snap.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(st.status.success() || dir.join("snap.fmt").exists());
    // The preamble opens a stream that the body keeps writing to; the body
    // converges like the document of `reruns_until_aux_files_converge`.
    std::fs::write(
        dir.join("doc.tex"),
        "\\immediate\\openout3=pre.txt \\immediate\\write3{preamble}\n\
         \\outputmode=1 \\setbox0\\hbox{x}\\immediate\\saveboxresource0\n\
         \\message{[preamble]}\n\
         \\document\n\
         \\immediate\\openin1=test.aux\n\
         \\ifeof1 \\count1=0 \\else \\read1 to \\x \\count1=\\x \\closein1 \\fi\n\
         \\ifnum\\count1<3 \\advance\\count1 1 \\fi\n\
         \\immediate\\write3{body \\the\\count1}\\immediate\\closeout3\n\
         \\immediate\\openout2=test.aux \\immediate\\write2{\\the\\count1}\\immediate\\closeout2\n\
         \\shipout\\hbox{\\useboxresource\\lastsavedboxresourceindex}\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let run = |snapshots: bool| {
        for f in ["test.aux", "pre.txt", "doc.log", "doc.pdf"] {
            let _ = std::fs::remove_file(dir.join(f));
        }
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
        cmd.args(["--no-aux-dir", "-fmt=snap", "doc.tex"])
            .env("RETEX_CACHE", &dir)
            .env("RETEX_DEBUG_PASSES", "1")
            .env("SOURCE_DATE_EPOCH", "1700000000")
            .current_dir(&dir);
        if !snapshots {
            cmd.env("RETEX_NO_SNAPSHOT", "1");
        }
        let out = cmd.output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
        // The PDF, opened in the preamble for the form, is written once.
        let pdf = std::fs::read(dir.join("doc.pdf")).unwrap_or_default();
        assert_eq!(pdf.windows(5).filter(|w| w == b"%PDF-").count(), 1);
        (err, read("doc.log"), read("pre.txt"), read("test.aux"))
    };
    let (err, log, pre, aux) = run(true);
    assert_eq!(
        err.matches("resumes from the snapshot").count(),
        3,
        "stderr:\n{err}"
    );
    assert_eq!(pre, "preamble\nbody 3\n");
    assert_eq!(aux, "3\n");
    let (err2, log2, pre2, aux2) = run(false);
    assert!(!err2.contains("resumes"), "stderr:\n{err2}");
    assert_eq!((log, pre, aux), (log2, pre2, aux2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Packages expand `\document` in the preamble to patch it (auxhook): the
/// snapshot is taken where the document's own file begins the document.
#[test]
#[cfg(unix)] // snapshots need fork
fn snapshot_at_the_documents_own_begin_document() {
    let dir = std::env::temp_dir().join(format!("retex-snapshot-pkg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\def\\document{}\n\\dump\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "snap.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    std::fs::write(dir.join("pkg.tex"), "\\edef\\x{\\document}\n").unwrap();
    // The preamble after the package records each time it runs; the body
    // needs three passes.
    std::fs::write(
        dir.join("doc.tex"),
        "\\input pkg\n\
         \\directlua{local f = io.open('runs.txt', 'a') f:write('p') f:close()}\n\
         \\document\n\
         \\immediate\\openin1=test.aux\n\
         \\ifeof1 \\count1=0 \\else \\read1 to \\x \\count1=\\x \\closein1 \\fi\n\
         \\ifnum\\count1<2 \\advance\\count1 1 \\fi\n\
         \\immediate\\openout2=test.aux \\immediate\\write2{\\the\\count1}\\immediate\\closeout2\n\
         \\shipout\\hbox{}\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--no-aux-dir", "-fmt=snap", "doc.tex"])
        .env("RETEX_CACHE", &dir)
        .env("RETEX_DEBUG_PASSES", "1")
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        err.matches("resumes from the snapshot").count(),
        2,
        "stderr:\n{err}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("runs.txt")).unwrap(),
        "p",
        "stderr:\n{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A preamble that connects to a server and a body that talks to it, as
/// pyluatex does with its Python process (issue #27): the connection
/// belongs to one pass, which ends the conversation. Later passes cannot
/// resume from a snapshot that holds it; each runs in full and connects
/// again.
#[test]
#[cfg(unix)] // snapshots need fork
fn no_snapshot_with_a_socket_open_in_the_preamble() {
    use std::io::{BufRead, BufReader, Write};
    let dir = std::env::temp_dir().join(format!("retex-snapshot-socket-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\def\\document{}\n\\dump\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "snap.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    // The server: answers each line of a connection with the connection's
    // number until the line `bye`, then closes the connection.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for (n, conn) in listener.incoming().enumerate() {
            let Ok(conn) = conn else { continue };
            std::thread::spawn(move || {
                let mut out = conn.try_clone().unwrap();
                for line in BufReader::new(conn).lines() {
                    let Ok(line) = line else { break };
                    if line == "bye" {
                        break;
                    }
                    let _ = writeln!(out, "answer {}", n + 1);
                }
            });
        }
    });
    // The body needs three passes and records each answer.
    std::fs::write(
        dir.join("doc.tex"),
        format!(
            "\\directlua{{tcp = require('socket').tcp() assert(tcp:connect('127.0.0.1', {port}))}}\n\
             \\document\n\
             \\immediate\\openin1=test.aux\n\
             \\ifeof1 \\count1=0 \\else \\read1 to \\x \\count1=\\x \\closein1 \\fi\n\
             \\ifnum\\count1<2 \\advance\\count1 1 \\fi\n\
             \\immediate\\openout2=test.aux \\immediate\\write2{{\\the\\count1}}\\immediate\\closeout2\n\
             \\directlua{{local nl = string.char(10)\n\
               tcp:send('ask' .. nl)\n\
               local f = io.open('answers.txt', 'a')\n\
               f:write(tostring(tcp:receive('*l')) .. nl) f:close()\n\
               tcp:send('bye' .. nl)}}\n\
             \\shipout\\hbox{{}}\n\
             \\csname end\\endcsname\n"
        ),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--no-aux-dir", "--socket", "-fmt=snap", "doc.tex"])
        .env("RETEX_CACHE", &dir)
        .env("RETEX_DEBUG_PASSES", "1")
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("resumes from the snapshot"), "stderr:\n{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("answers.txt")).unwrap_or_default(),
        "answer 1\nanswer 2\nanswer 3\n",
        "stderr:\n{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[cfg(unix)] // snapshots need fork
fn watch_rebuilds_from_the_snapshot() {
    let dir = std::env::temp_dir().join(format!("retex-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\def\\document{}\n\\dump\n",
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "snap.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(st.status.success() || dir.join("snap.fmt").exists());
    let doc = |preamble: &str, body: &str| {
        format!(
            "\\def\\pre{{{preamble}}}\n\\document\n\
             \\immediate\\openout2=out.txt \\immediate\\write2{{\\pre/{body}}}\\immediate\\closeout2\n\
             \\csname end\\endcsname\n"
        )
    };
    std::fs::write(dir.join("doc.tex"), doc("p1", "b1")).unwrap();
    let err_file = dir.join("stderr.txt");
    let mut child = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--watch",
            "--verbose",
            "--no-aux-dir",
            "-fmt=snap",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .env("RETEX_DEBUG_PASSES", "1")
        // No page checkpoints: this test is about the preamble snapshot.
        .env("RETEX_CHECKPOINT_MS", "100000000")
        .current_dir(&dir)
        .stderr(std::fs::File::create(&err_file).unwrap())
        .spawn()
        .unwrap();
    let wait_for = |n: usize| {
        for _ in 0..300 {
            let err = std::fs::read_to_string(&err_file).unwrap_or_default();
            if err.matches("watching").count() >= n {
                return err;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!(
            "timeout; stderr:\n{}",
            std::fs::read_to_string(&err_file).unwrap()
        );
    };
    let out = || std::fs::read_to_string(dir.join("out.txt")).unwrap_or_default();
    wait_for(1);
    assert_eq!(out(), "p1/b1\n");
    // A body edit: the rebuild resumes from the snapshot.
    std::fs::write(dir.join("doc.tex"), doc("p1", "b2")).unwrap();
    let err = wait_for(2);
    assert!(err.contains("resumes from the snapshot"), "stderr:\n{err}");
    assert_eq!(out(), "p1/b2\n");
    // A preamble edit: the program starts again.
    std::fs::write(dir.join("doc.tex"), doc("p2", "b2")).unwrap();
    let err = wait_for(3);
    assert!(err.contains("snapshot not usable"), "stderr:\n{err}");
    assert_eq!(out(), "p2/b2\n");
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fatal error removes the PDF file, which was open at the snapshot
/// when the preamble wrote to it: the next build starts again instead of
/// resuming into the missing file ("cannot reopen output files").
#[test]
fn watch_rebuilds_after_a_fatal_error() {
    let dir = std::env::temp_dir().join(format!("retex-watch-fatal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\directlua{tex.enableprimitives('', tex.extraprimitives())}\n\
         \\def\\document{}\n\\dump\n",
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "snap.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(st.status.success() || dir.join("snap.fmt").exists());
    // The preamble writes a PDF object; reading the terminal in a
    // nonstop mode is a fatal error.
    let doc = |body: &str| {
        format!(
            "\\outputmode=1 \\immediate\\pdfextension obj {{(x)}}\n\\document\n\
             {body}\n\\csname end\\endcsname\n"
        )
    };
    std::fs::write(dir.join("doc.tex"), doc("\\shipout\\hbox{}")).unwrap();
    let err_file = dir.join("stderr.txt");
    let child = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--watch",
            "--verbose",
            "--no-aux-dir",
            "-fmt=snap",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .env("RETEX_DEBUG_PASSES", "1")
        .env("RETEX_CHECKPOINT_MS", "100000000")
        .current_dir(&dir)
        .stdin(std::process::Stdio::null())
        .stderr(std::fs::File::create(&err_file).unwrap())
        .spawn()
        .unwrap();
    /// Stops retex however the test ends.
    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let child = Stop(child);
    let wait_for = |n: usize| {
        for _ in 0..300 {
            let err = std::fs::read_to_string(&err_file).unwrap_or_default();
            if err.matches("watching").count() >= n || err.contains("abnormally") {
                return err;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!(
            "timeout; stderr:\n{}",
            std::fs::read_to_string(&err_file).unwrap()
        );
    };
    wait_for(1);
    assert!(dir.join("doc.pdf").exists());
    std::fs::write(dir.join("doc.tex"), doc("\\read16 to \\x")).unwrap();
    wait_for(2);
    assert!(!dir.join("doc.pdf").exists());
    std::fs::write(dir.join("doc.tex"), doc("\\shipout\\hbox{}")).unwrap();
    let err = wait_for(3);
    drop(child);
    assert!(!err.contains("abnormally"), "stderr:\n{err}");
    // Without snapshots (they need fork), every build starts from the top.
    if cfg!(unix) {
        assert!(err.contains("snapshot not usable"), "stderr:\n{err}");
    }
    assert!(dir.join("doc.pdf").exists(), "stderr:\n{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--watch` takes a checkpoint where the document begins and after each
/// page: an edit resumes from the last one before it, with the output
/// files cut back to that point.
#[test]
#[cfg(target_os = "linux")] // page checkpoints
fn watch_rebuilds_from_page_checkpoints() {
    let dir = std::env::temp_dir().join(format!("retex-watch-pages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\def\\document{}\n\\dump\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "snap.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    // Each page writes its name to out.txt when it is shipped out.
    let doc = |pages: [&str; 4]| {
        let mut d = "\\document\n\\immediate\\openout2=out.txt\n\
                     \\def\\page#1{\\shipout\\hbox{\\write2{#1}}}\n"
            .to_owned();
        for p in pages {
            d.push_str(&format!("\\page{{{p}}}\n"));
        }
        d + "\\csname end\\endcsname\n"
    };
    std::fs::write(dir.join("doc.tex"), doc(["a", "b", "c", "d"])).unwrap();
    let err_file = dir.join("stderr.txt");
    let child = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--watch",
            "--verbose",
            "--no-aux-dir",
            "-fmt=snap",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .env("RETEX_DEBUG_PASSES", "1")
        .env("RETEX_CHECKPOINT_MS", "0")
        .current_dir(&dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::fs::File::create(&err_file).unwrap())
        .spawn()
        .unwrap();
    /// Stops retex (and so its checkpoints) however the test ends.
    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let child = Stop(child);
    let wait_for = |n: usize| {
        for _ in 0..300 {
            let err = std::fs::read_to_string(&err_file).unwrap_or_default();
            if err.matches("watching").count() >= n {
                return err;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!(
            "timeout; stderr:\n{}",
            std::fs::read_to_string(&err_file).unwrap()
        );
    };
    let out = || std::fs::read_to_string(dir.join("out.txt")).unwrap_or_default();
    wait_for(1);
    assert_eq!(out(), "a\nb\nc\nd\n");
    // An edit of the last page: the rebuild resumes after the third.
    std::fs::write(dir.join("doc.tex"), doc(["a", "b", "c", "D"])).unwrap();
    let err = wait_for(2);
    assert!(err.contains("resumes after page 3"), "stderr:\n{err}");
    assert_eq!(out(), "a\nb\nc\nD\n");
    // An edit of the second page: the checkpoints after it are not usable.
    std::fs::write(dir.join("doc.tex"), doc(["a", "B", "c", "D"])).unwrap();
    let err = wait_for(3);
    assert!(err.contains("resumes after page 1"), "stderr:\n{err}");
    assert_eq!(out(), "a\nB\nc\nD\n");
    // An edit of the first page: the rebuild resumes where the document
    // begins (after `\document` and its line).
    std::fs::write(dir.join("doc.tex"), doc(["A", "B", "c", "D"])).unwrap();
    let err = wait_for(4);
    assert!(
        err.contains("resumes where the document begins"),
        "stderr:\n{err}"
    );
    assert_eq!(out(), "A\nB\nc\nD\n");
    drop(child);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A pass keeps at most `RETEX_CHECKPOINTS` page checkpoints, and so do
/// the builds after an edit (#106); the build still resumes from one.
#[test]
#[cfg(target_os = "linux")] // page checkpoints
fn watch_keeps_a_bounded_number_of_checkpoints() {
    let dir = std::env::temp_dir().join(format!("retex-watch-cap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\def\\document{}\n\\dump\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "snap.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    // Each page writes its name to out.txt when it is shipped out.
    let doc = |last: &str| {
        let mut d = "\\document\n\\immediate\\openout2=out.txt\n\
                     \\def\\page#1{\\shipout\\hbox{\\write2{#1}}}\n"
            .to_owned();
        for p in 1..40 {
            d.push_str(&format!("\\page{{{p}}}\n"));
        }
        d + &format!("\\page{{{last}}}\n\\csname end\\endcsname\n")
    };
    let pages = |last: &str| (1..40).map(|p| format!("{p}\n")).collect::<String>() + last + "\n";
    std::fs::write(dir.join("doc.tex"), doc("40")).unwrap();
    let err_file = dir.join("stderr.txt");
    let child = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--watch",
            "--verbose",
            "--no-aux-dir",
            "-fmt=snap",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .env("RETEX_DEBUG_PASSES", "1")
        .env("RETEX_CHECKPOINT_MS", "0")
        .env("RETEX_CHECKPOINTS", "8")
        .current_dir(&dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::fs::File::create(&err_file).unwrap())
        .spawn()
        .unwrap();
    /// Stops retex (and so its checkpoints) however the test ends.
    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let child = Stop(child);
    let wait_for = |n: usize| {
        for _ in 0..300 {
            let err = std::fs::read_to_string(&err_file).unwrap_or_default();
            if err.matches("watching").count() >= n {
                return err;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!(
            "timeout; stderr:\n{}",
            std::fs::read_to_string(&err_file).unwrap()
        );
    };
    // The checkpoint processes working in `dir` (named in process lists).
    let checkpoints = || {
        // Those dropped exit as their connection closes.
        std::thread::sleep(std::time::Duration::from_millis(300));
        std::fs::read_dir("/proc")
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                let p = e.path();
                std::fs::read_to_string(p.join("comm")).is_ok_and(|c| c.trim() == "retex-checkpt")
                    && std::fs::read_link(p.join("cwd")).is_ok_and(|c| c == dir)
            })
            .count()
    };
    let out = || std::fs::read_to_string(dir.join("out.txt")).unwrap_or_default();
    wait_for(1);
    assert_eq!(out(), pages("40"));
    // The pass's 8 and its final checkpoint.
    let n = checkpoints();
    assert!((2..=9).contains(&n), "{n} checkpoints");
    // An edit of the last page: the rebuild resumes from a checkpoint.
    std::fs::write(dir.join("doc.tex"), doc("X")).unwrap();
    let err = wait_for(2);
    assert!(err.contains("resumes after page"), "stderr:\n{err}");
    assert_eq!(out(), pages("X"));
    let n = checkpoints();
    assert!((2..=9).contains(&n), "{n} checkpoints");
    drop(child);
    let _ = std::fs::remove_dir_all(&dir);
}

/// After an edit, from the first page where the state is again the last
/// build's, `--watch` writes the PDF from the two builds at once, then
/// checks it against the rebuild's own: the same as a fresh build's.
#[test]
#[cfg(target_os = "linux")] // page checkpoints
fn watch_splices_the_pages_after_the_edit() {
    splices_the_pages_after_the_edit(0);
}

/// The same with the pages' objects in an object stream, which is still
/// being filled when the last build's final checkpoint is taken: the PDF
/// written from the two builds had no object for the pages after the edit.
#[test]
#[cfg(target_os = "linux")] // page checkpoints
fn watch_splices_the_pages_in_an_object_stream() {
    splices_the_pages_after_the_edit(2);
}

/// Edits a document under `--watch`, with `\pdfvariable objcompresslevel`
/// set to `level`.
#[cfg(target_os = "linux")]
fn splices_the_pages_after_the_edit(level: u32) {
    let dir =
        std::env::temp_dir().join(format!("retex-watch-splice-{level}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\directlua{tex.enableprimitives('', tex.extraprimitives())}\n\
         \\def\\document{}\n\\dump\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "snap.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    // Each page is a rule as wide as its number says. The pages have one
    // size: their objects wait in the object stream, and the state would
    // not be the last build's again if an edit changed them.
    let doc = |pages: [u32; 5]| {
        let mut d = format!(
            "\\outputmode=1\n\\pdfvariable minorversion=7\n\
             \\pdfvariable objcompresslevel={level}\n\\document\n\
             \\def\\page#1{{\\shipout\\hbox to 9pt{{\\vrule width #1pt height 1pt\\hss}}}}\n"
        );
        for p in pages {
            d.push_str(&format!("\\page{{{p}}}\n"));
        }
        d + "\\csname end\\endcsname\n"
    };
    std::fs::write(dir.join("doc.tex"), doc([1, 2, 3, 4, 5])).unwrap();
    let err_file = dir.join("stderr.txt");
    let child = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "--watch",
            "--verbose",
            "--no-aux-dir",
            "-fmt=snap",
            "doc.tex",
        ])
        .env("RETEX_CACHE", &dir)
        .env("RETEX_DEBUG_PASSES", "1")
        .env("RETEX_CHECKPOINT_MS", "0")
        .env("SOURCE_DATE_EPOCH", "1700000000")
        .current_dir(&dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::fs::File::create(&err_file).unwrap())
        .spawn()
        .unwrap();
    /// Stops retex (and so its checkpoints) however the test ends.
    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let child = Stop(child);
    let wait_for = |n: usize| {
        for _ in 0..300 {
            let err = std::fs::read_to_string(&err_file).unwrap_or_default();
            if err.matches("watching").count() >= n {
                return err;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!(
            "timeout; stderr:\n{}",
            std::fs::read_to_string(&err_file).unwrap()
        );
    };
    wait_for(1);
    // An edit of the second page: the state is the last build's again
    // once its content is written, after the third.
    std::fs::write(dir.join("doc.tex"), doc([1, 7, 3, 4, 5])).unwrap();
    let err = wait_for(2);
    assert!(
        err.contains("the pages after page 3 as in the last build"),
        "stderr:\n{err}"
    );
    assert!(!err.contains("differ from this build's"), "stderr:\n{err}");
    drop(child);
    let watched = std::fs::read(dir.join("doc.pdf")).unwrap();
    let streams = watched.windows(7).any(|w| w == b"/ObjStm");
    assert_eq!(streams, level > 0);
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".retex"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    // A fresh build of the edited document.
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--no-aux-dir", "-fmt=snap", "doc.tex"])
        .env("RETEX_CACHE", &dir)
        .env("SOURCE_DATE_EPOCH", "1700000000")
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(watched == std::fs::read(dir.join("doc.pdf")).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

/// With stderr on a terminal, the progress line's thread runs; the process
/// holding the snapshot must stop it before forking each rebuild (a
/// forked pass joined a thread it did not have, and panicked, or hung).
#[test]
#[cfg(target_os = "linux")] // util-linux's script
fn watch_rebuilds_with_the_progress_line() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("retex-watch-tty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\def\\document{}\n\\dump\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "snap.ini"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let doc = |body: &str| {
        format!(
            "\\document\n\\immediate\\openout2=out.txt \\immediate\\write2{{{body}}}\
             \\immediate\\closeout2\n\\csname end\\endcsname\n"
        )
    };
    std::fs::write(dir.join("doc.tex"), doc("b0")).unwrap();
    // `script` (util-linux) runs retex on a pseudo-terminal and copies
    // what it shows to its standard output.
    // retex is limited to a minute, should a failing test leave it behind.
    let bin = env!("CARGO_BIN_EXE_retex");
    let Ok(mut child) = Command::new("script")
        .args([
            "-qec",
            &format!("exec timeout 60 {bin} --watch --verbose --no-aux-dir -fmt=snap doc.tex"),
            "/dev/null",
        ])
        .env("RETEX_CACHE", &dir)
        .env("TERM", "xterm")
        .current_dir(&dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        eprintln!("no `script` command; skipped");
        return;
    };
    let master = child.stdout.take().unwrap();
    /// Stops `script` (and so retex) however the test ends.
    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let child = Stop(child);
    let screen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let reader = {
        let screen = screen.clone();
        let mut master = master;
        std::thread::spawn(move || {
            let mut buf = [0; 4096];
            while let Ok(n) = master.read(&mut buf) {
                if n == 0 {
                    break;
                }
                screen
                    .lock()
                    .unwrap()
                    .push_str(&String::from_utf8_lossy(&buf[..n]));
            }
        })
    };
    let wait_for = |n: usize| {
        for _ in 0..300 {
            let s = screen.lock().unwrap().clone();
            assert!(!s.contains("panicked") && !s.contains("abnormally"), "{s}");
            if s.matches("watching").count() >= n {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("timeout; stderr:\n{}", screen.lock().unwrap());
    };
    wait_for(1);
    for i in 1..=3 {
        // Edits at least a second apart, for file systems with coarse
        // modification times.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(dir.join("doc.tex"), doc(&format!("b{i}"))).unwrap();
        wait_for(i + 1);
        let out = std::fs::read_to_string(dir.join("out.txt")).unwrap_or_default();
        assert_eq!(out, format!("b{i}\n"));
    }
    drop(child);
    drop(reader);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn auxiliary_files_go_to_a_hidden_directory() {
    let dir = std::env::temp_dir().join(format!("retex-auxdir-{}", std::process::id()));
    setup(&dir);
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-fmt=mini", "doc.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    // Nothing next to the document but the hidden directory.
    assert!(
        !dir.join("test.aux").exists() && !dir.join("doc.log").exists(),
        "stderr:\n{err}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join(".retex/.gitignore")).unwrap(),
        "*\n"
    );
    let aux: Vec<_> = std::fs::read_dir(dir.join(".retex"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    assert_eq!(aux.len(), 1);
    let name = aux[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("doc-"), "{name}");
    // Later passes read back what earlier ones wrote there.
    assert_eq!(
        std::fs::read_to_string(aux[0].join("test.aux")).unwrap(),
        "3\n"
    );
    let log = std::fs::read_to_string(aux[0].join("doc.log")).unwrap();
    assert!(log.contains("[seen 3]"), "log:\n{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file the document writes and then embeds with `\pdfobj file` (as
/// pdfx does with its XMP packet) is found in the hidden directory.
#[test]
fn pdf_objects_embed_files_of_the_hidden_directory() {
    let dir = std::env::temp_dir().join(format!("retex-objfile-outdir-{}", std::process::id()));
    setup(&dir);
    std::fs::write(
        dir.join("obj.tex"),
        "\\directlua{tex.enableprimitives('', tex.extraprimitives('luatex'))}\n\
         \\outputmode=1\n\
         \\immediate\\openout3=meta.xmpi \\immediate\\write3{written-by-the-document}\n\
         \\immediate\\closeout3\n\
         \\immediate\\pdfextension obj uncompressed stream file{meta.xmpi}\n\
         \\shipout\\hbox{}\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-fmt=mini", "obj.tex"])
        .env("RETEX_CACHE", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr:\n{err}");
    assert!(!dir.join("meta.xmpi").exists());
    let pdf = std::fs::read(dir.join("obj.pdf")).unwrap();
    assert!(
        pdf.windows(23).any(|w| w == b"written-by-the-document"),
        "stderr:\n{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// arXiv papers ship their `.bbl` file without the databases: BibTeX
/// would replace it by an empty bibliography.
#[test]
fn keeps_a_shipped_bbl_without_databases() {
    let dir = std::env::temp_dir().join(format!("retex-shipped-bbl-{}", std::process::id()));
    setup(&dir);
    let bbl =
        "\\begin{thebibliography}{1}\n\\bibitem{knuth} D. E. Knuth.\n\\end{thebibliography}\n";
    std::fs::write(dir.join("bib.bbl"), bbl).unwrap();
    // A missing database, and the .bbl file named as one: BibTeX would
    // look for bib.bbl.bib.
    for db in ["missing", "bib.bbl"] {
        std::fs::write(
            dir.join("bib.tex"),
            format!(
                "\\immediate\\openout2=bib.aux\n\
                 \\immediate\\write2{{\\string\\citation{{knuth}}}}\n\
                 \\immediate\\write2{{\\string\\bibstyle{{plain}}}}\n\
                 \\immediate\\write2{{\\string\\bibdata{{{db}}}}}\n\
                 \\immediate\\closeout2\n\
                 \\csname end\\endcsname\n"
            ),
        )
        .unwrap();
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
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("bibtex"), "{db}: stderr:\n{err}");
        assert_eq!(std::fs::read_to_string(dir.join("bib.bbl")).unwrap(), bbl);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
