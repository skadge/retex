//! The library ([`retex::Retex`]): documents compiled in this process, to
//! every output format, one build after another and from several threads.

use retex::{Error, Retex, Severity};

const HELLO: &str = r"\documentclass{article}
\begin{document}
\section{Greeting}
Hello, embedded world! See section~\ref{s}.
\section{Second}\label{s}
\end{document}
";

#[test]
fn compiles_text_to_every_format() {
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
    let doc = Retex::new()
        .compile("\\documentclass{article}\n\\begin{document}\n\\foo bar\n\\end{document}\n")
        .expect("a PDF all the same");
    let e = doc.errors().next().expect("an error");
    assert_eq!(e.severity, Severity::Error);
    assert_eq!(e.line, Some(3));
    assert!(e.message.contains("\\foo"), "{e}");
}

#[test]
fn no_output_is_an_error() {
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
fn renders_pages_to_images() {
    let doc = Retex::new()
        .passes(1)
        .compile(
            "\\documentclass[a4paper]{article}\\pagestyle{empty}\n\\begin{document}\n\
             \\[ \\int_0^1 x^2\\,dx = \\frac13 \\]\n\\newpage\nSecond page.\n\\end{document}\n",
        )
        .expect("build");
    assert_eq!(doc.pages(), 2);
    // A4 (595.28 × 841.89 points) at 72 dpi, rounded up.
    let img = doc.render(0, 72.0).expect("render");
    assert_eq!((img.width, img.height), (596, 842));
    assert_eq!(img.rgba.len(), 596 * 842 * 4);
    assert_eq!(&img.rgba[..4], &[255, 255, 255, 255], "white background");
    let dark = img
        .rgba
        .chunks_exact(4)
        .filter(|p| p[0] < 100 && p[1] < 100 && p[2] < 100)
        .count();
    assert!(dark > 20, "{dark} dark pixels");
    assert_eq!(img.rgb().len(), 596 * 842 * 3);
    // At twice the resolution, twice the size.
    let big = doc.render(1, 144.0).expect("render");
    assert_eq!((big.width, big.height), (1191, 1684));
    // Transparent where nothing is painted, opaque ink.
    let options = retex::RenderOptions::new().dpi(72.0);
    let alpha = doc
        .render_with(0, &options.transparent(true))
        .expect("render");
    assert_eq!(alpha.rgba[3], 0);
    assert!(alpha.rgba.chunks_exact(4).any(|p| p[3] == 255));
    // Cropped: the formula and a margin of 2 points.
    let crop = doc.render_with(0, &options.crop(true)).expect("render");
    assert!(
        crop.width < 200 && crop.height < 60 && crop.width > crop.height,
        "{crop:?}"
    );
    assert_eq!(&crop.rgba[..4], &[255, 255, 255, 255], "the margin");
    // PNG files.
    let png = doc.to_png(0, 36.0).expect("png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(alpha.to_png().expect("png").starts_with(b"\x89PNG"));
    // Every page, and the errors.
    let all = doc.render_all(&options.dpi(36.0)).expect("pages");
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].width, 298);
    assert!(matches!(
        doc.render(2, 72.0),
        Err(Error::NoSuchPage { page: 2, pages: 2 })
    ));
    assert!(matches!(doc.render(0, 0.0), Err(Error::InvalidArgument(_))));
    assert!(matches!(doc.render(0, 1e6), Err(Error::InvalidArgument(_))));
}
