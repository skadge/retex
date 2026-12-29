//! The library ([`retex::Retex`]): documents compiled in this process, to
//! every output format, one build after another and from several threads.

use retex::{Error, Retex, Severity};

/// One test of this file at a time: a build changes the process's current
/// directory, which `compiles_text_to_every_format` checks is put back
/// (the library runs one build at a time, but the tests read the
/// directory outside its builds).
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

const HELLO: &str = r"\documentclass{article}
\begin{document}
\section{Greeting}
Hello, embedded world! See section~\ref{s}.
\section{Second}\label{s}
\end{document}
";

#[test]
fn compiles_text_to_every_format() {
    let _serial = serial();
    let cwd = std::env::current_dir().unwrap();
    let doc = Retex::new().compile(HELLO).expect("build");
    assert_eq!(
        std::env::current_dir().unwrap(),
        cwd,
        "current directory put back"
    );
    assert!(doc.pdf().starts_with(b"%PDF-"));
    assert_eq!(doc.pages(), 1);
    // The reference needs a second pass.
    assert_eq!(doc.passes(), 2);
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
    assert!(doc.log().contains("Output written"), "{}", doc.log());
    let svg = doc.to_svg().expect("svg");
    assert!(svg.contains("<svg"), "{svg:.200}");
    let odt = doc.to_odt().expect("odt");
    assert!(odt.starts_with(b"PK"));
    let html = doc.to_html().expect("html");
    assert!(html.contains("embedded world"), "{html:.400}");
    assert!(html.contains("@font-face"));
    let options = retex::WebOptions::new()
        .layout(retex::Layout::Simple)
        .css("p{color:green}");
    let html = doc.to_html_with(&options).expect("html");
    assert!(!html.contains("@font-face") && html.contains("<style>\np{color:green}"));
    let fonts = |epub: Vec<u8>| {
        let files = retex_odf::unzip(&epub).expect("epub");
        files.iter().any(|(name, _)| name.ends_with(".woff"))
    };
    let options = retex::WebOptions::new().layout(retex::Layout::Accurate);
    assert!(!fonts(doc.to_epub().expect("epub")));
    assert!(fonts(doc.to_epub_with(&options).expect("epub")));
    let md = doc.to_markdown("media").expect("markdown");
    assert!(md.text.contains("# "), "{}", md.text);
    assert!(
        md.text
            .contains("Hello, embedded world! See section [2](#s)."),
        "{}",
        md.text
    );
}

#[test]
fn errors_are_diagnostics() {
    let _serial = serial();
    let doc = Retex::new()
        .compile("\\documentclass{article}\n\\begin{document}\n\\foo bar\n\\end{document}\n")
        .expect("a PDF all the same");
    let e = doc.errors().next().expect("an error");
    assert_eq!(e.severity, Severity::Error);
    assert_eq!(e.line, Some(3));
    assert!(e.message.contains("\\foo"), "{e}");
}

/// The category of a message, in Rust as in the JSON records: a program can
/// group the messages without reading them.
#[test]
fn diagnostics_have_a_category() {
    let _serial = serial();
    let doc = Retex::new()
        .compile(
            "\\documentclass{article}\n\\begin{document}\n\\hbox to 3cm{a very long line that \
             does not fit at all in it}\n\n\\ref{nowhere}\n\\end{document}\n",
        )
        .expect("build");
    let of = |text: &str| {
        let d = doc.diagnostics().iter().find(|d| d.message.contains(text));
        d.unwrap_or_else(|| panic!("no {text}: {:?}", doc.diagnostics()))
            .category
    };
    assert_eq!(of("into the margin"), Some(retex::Category::Layout));
    assert_eq!(of("nowhere"), Some(retex::Category::References));
    assert_eq!(retex::Category::Layout.id(), "layout");
}

#[test]
fn no_output_is_an_error() {
    let _serial = serial();
    match Retex::new()
        .passes(1)
        .compile("\\documentclass{article}\n\\input{missing-file}\n")
    {
        Err(Error::Failed { diagnostics, .. }) => {
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.message.contains("missing-file")),
                "{diagnostics:?}"
            );
        }
        other => panic!("{other:?}"),
    }
}

/// Lua's `os.exit` stops an embedded build with an error, not the program
/// (this test process).
#[test]
fn lua_os_exit_stops_the_build() {
    let _serial = serial();
    match Retex::new()
        .passes(1)
        .compile("\\documentclass{article}\n\\begin{document}\nA.\n\\directlua{os.exit(3)}\n\\end{document}\n")
    {
        Err(Error::Failed { diagnostics, .. }) => {
            let d = diagnostics
                .iter()
                .find(|d| d.message.contains("os.exit(3)"))
                .unwrap_or_else(|| panic!("{diagnostics:?}"));
            assert_eq!(d.line, Some(4), "{d}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn builds_from_threads_and_files() {
    let _serial = serial();
    let dir = std::env::temp_dir().join(format!("retex-embed-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("part.tex"), "From a file next to it.").unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\\begin{document}\\input{part}\\end{document}\n",
    )
    .unwrap();
    let main = dir.join("main.tex");
    let threads: Vec<_> = (0..3)
        .map(|i| {
            let main = main.clone();
            std::thread::spawn(move || {
                let r = Retex::new().passes(1);
                let doc = if i % 2 == 0 {
                    r.compile_file(&main)
                } else {
                    r.file("extra.tex", "Given with the build.").compile(
                        "\\documentclass{article}\\begin{document}\\input{extra}\\end{document}",
                    )
                };
                doc.expect("build").pages()
            })
        })
        .collect();
    for t in threads {
        assert_eq!(t.join().unwrap(), 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn includes_files_of_subdirectories() {
    let _serial = serial();
    // `\include{parts/one}` writes `parts/one.aux` in the build's
    // directory, where `parts/` is made as needed.
    let dir = std::env::temp_dir().join(format!("retex-embed-include-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    std::fs::write(dir.join("parts/one.tex"), "Included from a subdirectory.").unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\\begin{document}Main.\\include{parts/one}\\end{document}\n",
    )
    .unwrap();
    let doc = Retex::new()
        .compile_file(dir.join("main.tex"))
        .expect("build");
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
    assert_eq!(doc.pages(), 2);
    let md = doc.to_markdown("media").expect("markdown");
    assert!(
        md.text.contains("Included from a subdirectory."),
        "{}",
        md.text
    );
    // Nothing written next to the document.
    assert!(!dir.join("parts/one.aux").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn synctex_symbols_and_written_files() {
    let _serial = serial();
    let doc = Retex::new()
        .synctex(true)
        .symbols(true)
        .compile(HELLO)
        .expect("build");
    let sync = String::from_utf8_lossy(doc.synctex().expect("synctex")).into_owned();
    assert!(sync.starts_with("SyncTeX Version:1"), "{sync:.200}");
    let symbols = doc.symbols().expect("symbols");
    assert_eq!(symbols["type"], "symbols");
    assert!(symbols.to_string().contains("\"s\""), "{symbols}");
    let names: Vec<&str> = doc.written().iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"document.aux"), "{names:?}");
    assert!(
        !names
            .iter()
            .any(|n| n.ends_with(".pdf") || n.ends_with(".log")),
        "{names:?}"
    );
    // Not asked for: none.
    let plain = Retex::new().compile(HELLO).expect("build");
    assert!(plain.synctex().is_none() && plain.symbols().is_none());
}

#[test]
fn a_failed_build_has_its_outputs() {
    let _serial = serial();
    let outcome = Retex::new()
        .symbols(true)
        .compile_outcome("\\documentclass{article}\n\\newcommand\\mine{x}\n\\stop\n");
    assert!(matches!(outcome.result, Err(Error::Failed { .. })));
    assert!(outcome.outputs.symbols().is_some());
}

#[test]
fn fixes_of_diagnostics() {
    let _serial = serial();
    let doc = Retex::new()
        .compile("\\documentclass{article}\n\\begin{document}\n\\textbff{x}\n\\end{document}\n")
        .expect("a PDF all the same");
    let e = doc.errors().next().expect("an error");
    let fix = e.fixes.first().unwrap_or_else(|| panic!("a fix: {e:?}"));
    assert_eq!(fix.replacement, "\\textbf", "{e:?}");
    assert_eq!((fix.column, fix.end_column), (1, 9), "{e:?}");
    assert_eq!(e.end_column, Some(9), "{e:?}");
}

#[test]
fn progress_of_a_build() {
    use retex::Progress;
    let _serial = serial();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let s = seen.clone();
    Retex::new()
        .on_progress(move |p| s.lock().unwrap().push(p))
        .compile(HELLO)
        .expect("build");
    let seen = seen.lock().unwrap();
    let passes: Vec<u32> = seen
        .iter()
        .filter_map(|p| match p {
            Progress::Pass { n, .. } => Some(*n),
            _ => None,
        })
        .collect();
    assert_eq!(passes, [1, 2], "{seen:?}");
    assert!(
        seen.iter()
            .any(|p| matches!(p, Progress::Pages { shipped: 1, .. })),
        "{seen:?}"
    );
}

#[test]
fn identity_and_halt_on_error() {
    use retex::Identity;
    let _serial = serial();
    let doc = Retex::new()
        .identity(Identity::PdfLatex)
        .compile(HELLO)
        .expect("build");
    assert!(doc.log().contains("pdfTeX"), "{}", doc.log());
    let doc = Retex::new()
        .identity(Identity::LuaLatex)
        .compile(HELLO)
        .expect("build");
    assert!(doc.log().starts_with("This is retex"), "{}", doc.log());
    let two = "\\documentclass{article}\n\\begin{document}\n\\foo x\n\\baz y\n\\end{document}\n";
    let all = Retex::new().compile(two).expect("a PDF all the same");
    assert_eq!(all.errors().count(), 2, "{:?}", all.diagnostics());
    let first = match Retex::new().halt_on_error(true).compile(two) {
        Ok(d) => d.errors().count(),
        Err(Error::Failed { diagnostics, .. }) => diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count(),
        Err(e) => panic!("{e}"),
    };
    assert_eq!(first, 1);
}

#[test]
fn draft_images_are_boxes() {
    let _serial = serial();
    let png = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/hero/hero.png"
    ));
    let Ok(png) = png else {
        eprintln!("no sample image, skipped");
        return;
    };
    let doc = "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\
               \\includegraphics[width=3cm]{pic.png}\n\\end{document}\n";
    let image = |draft: bool| {
        let d = Retex::new()
            .file("pic.png", png.clone())
            .draft_images(draft)
            .compile(doc)
            .expect("build");
        String::from_utf8_lossy(d.pdf()).contains("/Subtype /Image")
    };
    assert!(image(false));
    assert!(!image(true));
}

#[test]
fn clean_removes_the_command_lines_build_files() {
    let _serial = serial();
    let dir = std::env::temp_dir().join(format!("retex-embed-clean-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("paper.tex"), HELLO).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_retex"))
        .arg("paper.tex")
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let builds = || {
        std::fs::read_dir(dir.join(".retex"))
            .unwrap()
            .filter(|e| e.as_ref().is_ok_and(|e| e.path().is_dir()))
            .count()
    };
    assert_eq!(builds(), 1);
    retex::clean(dir.join("paper.tex"), None).unwrap();
    assert_eq!(builds(), 0);
    // Nothing left to remove: no error.
    retex::clean(dir.join("paper.tex"), None).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// SyncTeX from a library build, read with `retex::synctex`: each line
/// of text found in the PDF, and the middle of its rectangle back to the
/// same line, or a line of the same paragraph.
#[test]
fn synctex_round_trip() {
    let _serial = serial();
    let doc = "\\documentclass{article}\n\\begin{document}\n\
               First paragraph, first line of the source,\n\
               and its second line, long enough to fill the line of the page\n\
               and to go on to a second line of output.\n\
               \n\
               Second paragraph on its own source line.\n\
               \n\
               Third paragraph, after a blank line.\n\\end{document}\n";
    let built = Retex::new().synctex(true).compile(doc).expect("build");
    let sync = retex::synctex::Synctex::parse(built.synctex().expect("synctex")).expect("parsed");
    assert!(
        sync.files().any(|f| f == "document.tex"),
        "{:?}",
        sync.files().collect::<Vec<_>>()
    );
    let paragraph = |line: u32| match line {
        3..=5 => 1,
        7 => 2,
        9 => 3,
        _ => 0,
    };
    for line in [3, 4, 5, 7, 9] {
        let rects = sync.forward("document.tex", line, None);
        let (page, r) = *rects
            .first()
            .unwrap_or_else(|| panic!("line {line}: no rectangle"));
        let place = sync
            .inverse(page, r.x + r.width / 2.0, r.y + r.height / 2.0)
            .unwrap_or_else(|| panic!("line {line}: no place"));
        assert_eq!(place.file, "document.tex");
        assert_eq!(
            paragraph(place.line),
            paragraph(line),
            "line {line} came back as {}",
            place.line
        );
    }
}

/// A build cancelled from another thread stops at once.
#[test]
fn cancelling_a_build() {
    let _serial = serial();
    let token = retex::CancelToken::new();
    let t = token.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        t.cancel();
    });
    // A loop of many millions of macro expansions: minutes without the
    // cancel.
    let long = "\\documentclass{article}\n\\begin{document}\nx\n\\count255=0\n\
                \\def\\step{\\advance\\count255 by 1 \\ifnum\\count255<2000000000 \\expandafter\\step\\fi}\n\
                \\step\n\\end{document}\n";
    let started = std::time::Instant::now();
    let outcome = Retex::new().cancel_token(token).compile_outcome(long);
    canceller.join().unwrap();
    assert!(outcome.cancelled, "{:?}", outcome.result.as_ref().err());
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    // The next build is not affected.
    Retex::new().compile(HELLO).expect("build");
}

/// A build longer than its time limit is cancelled, with its log up to
/// there and an error that names the limit.
#[test]
fn a_build_over_its_time_limit() {
    let _serial = serial();
    let long = "\\documentclass{article}\n\\begin{document}\nx\n\\count255=0\n\
                \\def\\step{\\advance\\count255 by 1 \\ifnum\\count255<2000000000 \\expandafter\\step\\fi}\n\
                \\step\n\\end{document}\n";
    // Without a limit, or within it, a build is not affected; it also
    // builds the format, which under Wine takes longer than the bound
    // below.
    let doc = Retex::new()
        .timeout(std::time::Duration::from_secs(600))
        .compile(HELLO)
        .expect("build");
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
    let started = std::time::Instant::now();
    let outcome = Retex::new()
        .timeout(std::time::Duration::from_secs(2))
        .compile_outcome(long);
    assert!(outcome.timed_out);
    assert!(outcome.cancelled);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    let Err(Error::Failed { diagnostics, log }) = outcome.result else {
        panic!(
            "not a failed build: {:?}",
            outcome.result.map(|d| d.pages())
        );
    };
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("time limit") && d.message.contains("2 s")),
        "{diagnostics:?}"
    );
    // The log goes up to where the build stopped (on a slow machine,
    // under Wine, that can be before `\step`, in the class's loading).
    assert!(log.contains("**document.tex"), "{log}");
    assert!(log.contains("the build was cancelled"), "{log}");
}

/// A long computation in Lua stops too.
#[test]
fn cancelling_a_build_in_lua() {
    let _serial = serial();
    let token = retex::CancelToken::new();
    let t = token.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        t.cancel();
    });
    let long = "\\documentclass{article}\n\\begin{document}\nx\n\
                \\directlua{local n = 0 while true do n = n + 1 end}\n\\end{document}\n";
    let started = std::time::Instant::now();
    let outcome = Retex::new().cancel_token(token).compile_outcome(long);
    canceller.join().unwrap();
    assert!(outcome.cancelled, "{:?}", outcome.result.as_ref().err());
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

/// A build in process started with `spawn`: progress, cancelling, the
/// outcome, as a worker's build handle gives them.
#[test]
fn spawned_builds() {
    let _serial = serial();
    let mut passes = Vec::new();
    let mut drafts = Vec::new();
    let outcome = Retex::new()
        .spawn("\\documentclass{article}\n\\begin{document}\nSee \\ref{x}.\\label{x}\n\\end{document}\n")
        .wait_with_progress(|p| match p {
            retex::Progress::Pass { n, .. } => passes.push(n),
            retex::Progress::Draft { pass, pdf } => drafts.push((pass, pdf)),
            _ => {}
        });
    assert!(!outcome.cancelled);
    assert!(outcome.result.expect("a PDF").pdf().starts_with(b"%PDF"));
    assert_eq!(passes, [1, 2]);
    // The first pass's PDF, as a draft before the second pass.
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].0, 1);
    assert!(drafts[0].1.starts_with(b"%PDF"));
    // Cancelled from another thread, through the handle.
    let long = "\\documentclass{article}\n\\begin{document}\nx\n\\count255=0\n\
                \\def\\step{\\advance\\count255 by 1 \\ifnum\\count255<2000000000 \\expandafter\\step\\fi}\n\
                \\step\n\\end{document}\n";
    let handle = Retex::new().spawn(long);
    let canceller = handle.canceller();
    let stop = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        canceller.cancel();
        std::time::Instant::now()
    });
    let outcome = handle.wait();
    let started = stop.join().unwrap();
    assert!(outcome.cancelled);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    // A file.
    let dir = std::env::temp_dir().join(format!("retex-spawn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("f.tex"), HELLO).unwrap();
    let outcome = Retex::new().spawn_file(dir.join("f.tex")).wait();
    assert!(outcome.result.is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

/// SyncTeX with an included file: a click in its last paragraph (whose
/// lines TeX ends in the including file) goes to the included file; a
/// preamble line has no place in the PDF.
#[test]
fn synctex_of_an_included_file() {
    let _serial = serial();
    let dir = std::env::temp_dir().join(format!("retex-synctex-input-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sections")).unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\n\\section{One}\n\
         \\input{sections/intro}\n\\section{Two}\nText of the second section.\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("sections/intro.tex"),
        "A first paragraph of the introduction, long enough to fill a line or two\n\
         of text in the article.\n\n\
         The last paragraph of the introduction, which ends in the including file\n\
         because no blank line follows it here.\n",
    )
    .unwrap();
    let built = Retex::new()
        .synctex(true)
        .compile_file(dir.join("main.tex"))
        .expect("build");
    let sync = retex::synctex::Synctex::parse(built.synctex().expect("synctex")).unwrap();
    // Every point of every rectangle of the included file's lines, from
    // left to right.
    for line in [1, 2, 4, 5] {
        for (page, r) in sync.forward("sections/intro.tex", line, None) {
            for k in 1..10 {
                let x = r.x + r.width * k as f32 / 10.0;
                let place = sync
                    .inverse(page, x, r.y + r.height / 2.0)
                    .unwrap_or_else(|| panic!("line {line}: no place"));
                assert_eq!(
                    place.file, "sections/intro.tex",
                    "line {line} at {x}: {place:?}"
                );
            }
        }
    }
    // `\usepackage` is not in the PDF.
    assert!(
        sync.forward("main.tex", 2, None).is_empty(),
        "{:?}",
        sync.forward("main.tex", 2, None)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A PDF/X beside the PDF, with its print checks as data.
#[test]
fn pdfx_and_print_checks() {
    let _serial = serial();
    let dir = std::env::temp_dir().join(format!("retex-pdfx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // A picture of 40 by 30 pixels set 8 cm wide: about 13 ppi.
    let mut png = Vec::new();
    {
        let mut e = png::Encoder::new(&mut png, 40, 30);
        e.set_color(png::ColorType::Rgb);
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[200u8; 40 * 30 * 3]).unwrap();
    }
    std::fs::write(dir.join("small.png"), png).unwrap();
    std::fs::write(
        dir.join("d.tex"),
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\nText.\n\
         \\includegraphics[width=8cm]{small.png}\n\\end{document}\n",
    )
    .unwrap();
    let doc = Retex::new()
        .pdfx(retex::PdfX::X4)
        .bleed_mm(3.0)
        .compile_file(dir.join("d.tex"))
        .expect("build");
    assert!(doc.pdfx().expect("a PDF/X").starts_with(b"%PDF"));
    assert!(!doc.pdfx_rules().is_empty());
    let low = doc
        .print_checks()
        .iter()
        .find(|c| c.kind == "low-resolution")
        .unwrap_or_else(|| panic!("{:?}", doc.print_checks()));
    assert_eq!(low.page, 0);
    assert!(low.value < 20.0 && low.limit == Some(150.0), "{low:?}");
    assert_eq!(
        low.image.as_deref().map(|i| i.ends_with("small.png")),
        Some(true),
        "{low:?}"
    );
    assert_eq!(low.line, Some(5), "{low:?}");
    assert!(low.area.width > 200.0, "{low:?}");
    // Every check, passed ones included.
    let checks = doc.checks();
    let count = |s: retex::CheckSection| checks.iter().filter(|c| c.section == s).count();
    assert_eq!(count(retex::CheckSection::Standard), 11, "{checks:?}");
    assert_eq!(count(retex::CheckSection::Print), 16, "{checks:?}");
    let low = checks
        .iter()
        .find(|c| c.id == "low-resolution")
        .expect("the check");
    assert_eq!(low.status, retex::CheckStatus::Warning, "{low:?}");
    assert_eq!(low.print_checks.len(), 1, "{low:?}");
    assert_eq!(
        low.findings.first().and_then(|d| d.line),
        Some(5),
        "{low:?}"
    );
    let fonts = checks.iter().find(|c| c.id == "fonts").expect("the check");
    assert_eq!(fonts.status, retex::CheckStatus::Passed, "{fonts:?}");
    assert!(fonts.findings.is_empty() && fonts.reason.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The accessibility checks of a tagged PDF as data: every check, with
/// its findings in the source.
#[test]
fn accessibility_checks() {
    let _serial = serial();
    let dir = std::env::temp_dir().join(format!("retex-a11y-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("d.tex"),
        "\\documentclass{article}\n\\usepackage{tikz}\n\\title{T}\n\\begin{document}\n\
         \\maketitle\n\\begin{tikzpicture}\\draw (0,0)--(1,1);\\end{tikzpicture}\n\
         \\end{document}\n",
    )
    .unwrap();
    let doc = Retex::new()
        .accessible(true)
        .compile_file(dir.join("d.tex"))
        .expect("build");
    let checks = doc.checks();
    let ids: Vec<&str> = checks.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "tagged",
            "language",
            "title",
            "image-alt-text",
            "tikz-alt-text",
            "mathml",
            "tagging"
        ],
        "{checks:?}"
    );
    assert!(
        checks
            .iter()
            .all(|c| c.section == retex::CheckSection::Accessibility)
    );
    let status = |id: &str| checks.iter().find(|c| c.id == id).unwrap().status;
    assert_eq!(status("tagged"), retex::CheckStatus::Passed);
    assert_eq!(status("title"), retex::CheckStatus::Passed);
    assert_eq!(status("image-alt-text"), retex::CheckStatus::Passed);
    assert_eq!(status("tikz-alt-text"), retex::CheckStatus::Warning);
    let tikz = checks.iter().find(|c| c.id == "tikz-alt-text").unwrap();
    assert_eq!(tikz.findings.len(), 1, "{tikz:?}");
    assert_eq!(tikz.findings[0].line, Some(6), "{tikz:?}");
    assert_eq!(tikz.findings[0].file.as_deref(), Some("d.tex"), "{tikz:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// TeX's search path for one build (`Retex::texinputs`, #84): a package
/// in a folder of the project is found, and the next build without it
/// searches the usual path again.
#[test]
fn a_search_path_for_one_build() {
    let _s = serial();
    let dir = std::env::temp_dir().join(format!("retex-embed-texinputs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("style/theme")).unwrap();
    std::fs::write(
        dir.join("style/theme/mypkg.sty"),
        "\\ProvidesPackage{mypkg}\\newcommand\\hello{Hello}\n",
    )
    .unwrap();
    let main = dir.join("main.tex");
    std::fs::write(
        &main,
        "\\documentclass{article}\\usepackage{mypkg}\\begin{document}\\hello\\end{document}\n",
    )
    .unwrap();
    let doc = Retex::new()
        // The list separator is `;` on Windows.
        .texinputs(if cfg!(windows) {
            "./style//;"
        } else {
            "./style//:"
        })
        .compile_file(&main)
        .expect("a PDF");
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
    let again = Retex::new().compile_file(&main);
    assert!(
        !matches!(&again, Ok(d) if d.errors().count() == 0),
        "the search path of the build before was kept"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A document for pdfTeX (`\pdfpagewidth`) built with LuaLaTeX named is
/// not re-run as pdfTeX: the error under LuaLaTeX is reported (#86).
#[test]
fn an_engine_named_is_kept() {
    let _s = serial();
    let source = "\\documentclass{article}\n\\pdfpagewidth=210mm\n\\begin{document}\nHello.\n\\end{document}\n";
    let outcome = Retex::new()
        .identity(retex::Identity::LuaLatex)
        .compile_outcome(source);
    let errors = match &outcome.result {
        Ok(doc) => doc.errors().count(),
        Err(Error::Failed { diagnostics, .. }) => diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count(),
        Err(e) => panic!("{e}"),
    };
    assert!(errors > 0, "re-run as pdfTeX");
    // Without an engine named, it is (the identity's choice).
    let doc = Retex::new().compile(source).expect("a PDF");
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
}

/// The hints about the source are in the diagnostics of the library too,
/// each build with those of its own document.
#[test]
fn hints_are_diagnostics() {
    let _serial = serial();
    let dir = std::env::temp_dir().join(format!("retex-embed-hints-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |body: &str| {
        format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n")
    };
    std::fs::write(dir.join("one.tex"), doc("$$x$$")).unwrap();
    std::fs::write(dir.join("two.tex"), doc("Text.\n\n$$y$$")).unwrap();
    std::fs::write(dir.join("three.tex"), doc("Text.")).unwrap();
    let hints = |name: &str| -> Vec<Option<u32>> {
        Retex::new()
            .compile_file(dir.join(name))
            .expect("build")
            .diagnostics()
            .iter()
            .filter(|d| d.severity == Severity::Hint)
            .map(|d| d.line)
            .collect()
    };
    assert_eq!(hints("one.tex"), [Some(3)]);
    assert_eq!(hints("two.tex"), [Some(5)]);
    assert_eq!(hints("three.tex"), []);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The installed font file `name`.
fn font_file(name: &str) -> Vec<u8> {
    let out = std::process::Command::new("kpsewhich")
        .arg(name)
        .output()
        .expect("kpsewhich");
    let path = String::from_utf8(out.stdout).unwrap();
    std::fs::read(path.trim()).expect(name)
}

/// TeXCraft #248: the exports read the features of the fonts the document
/// was typeset with. Here one in its directory that is not installed
/// (Libertine under another name), and instances of a variable font,
/// whose names in the PDF (`Name:1`) are not a font file's and do not say
/// that one is bold.
#[test]
fn exports_read_the_documents_fonts() {
    let _serial = serial();
    let dir = std::env::temp_dir().join(format!("retex-fonts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut font = font_file("LinLibertine_R.otf");
    let wide = |s: &str| s.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let pairs: [(Vec<u8>, Vec<u8>); 2] = [
        (wide("LinLibertine"), wide("ZinZibertine")),
        (b"LinLibertine".to_vec(), b"ZinZibertine".to_vec()),
    ];
    for (from, to) in pairs {
        while let Some(at) = font.windows(from.len()).position(|w| w == from) {
            font[at..at + to.len()].copy_from_slice(&to);
        }
    }
    std::fs::write(dir.join("Local.otf"), font).unwrap();
    std::fs::write(dir.join("Var.ttf"), font_file("JunicodeVF-Roman.ttf")).unwrap();
    let html = |options: &str| {
        let main = dir.join("main.tex");
        let text = format!(
            "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\
             \\setmainfont{options}\n\\begin{{document}}\n\
             Words of the text, set in the regular font of this document, with\n\
             \\textsc{{Small Capitals}} and \\textbf{{heavy}} ones.\n\\end{{document}}\n"
        );
        std::fs::write(&main, text).unwrap();
        let doc = Retex::new().compile_file(&main).expect("build");
        // The list of the fonts' files is only in the PDF converted.
        assert!(!doc.pdf().windows(10).any(|w| w == b"RetexFonts"));
        (doc.to_html().expect("html"), doc.to_odt().expect("odt"))
    };
    let small = ">Small Capitals</span> and ";
    let (local, _) = html("{Local.otf}[Path=./]");
    assert!(local.contains(small), "{local:.3000}");
    let (variable, odt) = html(
        "{Var.ttf}[Path=./, UprightFeatures={RawFeature={axis={wght=460}}},\n\
         BoldFont=Var.ttf, BoldFeatures={RawFeature={axis={wght=700}}},\n\
         SmallCapsFeatures={Letters=SmallCaps}]",
    );
    assert!(variable.contains(small), "{variable:.3000}");
    assert!(
        variable.contains("<strong>heavy</strong>"),
        "{variable:.3000}"
    );
    // The font of the bold says that it is (or LibreOffice thickens it).
    let mut weights: Vec<u8> = retex_odf::unzip(&odt)
        .expect("odt")
        .iter()
        .filter(|(name, _)| name.starts_with("Fonts/"))
        .map(|(_, font)| {
            let entry = font.windows(4).position(|w| w == b"OS/2").unwrap() + 8;
            let offset = u32::from_be_bytes(font[entry..entry + 4].try_into().unwrap());
            font[offset as usize + 63] & 0x60
        })
        .collect();
    weights.sort_unstable();
    assert_eq!(weights, [0x20, 0x40], "a bold font and a regular one");
    std::fs::remove_dir_all(&dir).unwrap();
}
