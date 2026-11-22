//! The worker process ([`retex::Worker`], `retex worker`): builds of a
//! project on request, with unsaved buffers overlaid, the preamble
//! snapshot kept between builds, and cancelling.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use retex::{BuildRequest, Retex, Worker, WorkerConfig};

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("retex-worker-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("paper.tex"),
        "\\documentclass{article}\n\\begin{document}\nSee \\ref{s}.\n\\input{body}\n\
         \\section{End}\\label{s}\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(dir.join("body.tex"), "The body as saved.\n").unwrap();
    dir
}

fn worker() -> Worker {
    let mut config = WorkerConfig::new();
    config.program = Some(PathBuf::from(env!("CARGO_BIN_EXE_retex")));
    Worker::spawn(config).expect("worker")
}

fn text(pdf: &[u8]) -> String {
    // The text of the page through the SVG conversion is enough here.
    String::from_utf8_lossy(pdf).into_owned()
}

#[test]
fn builds_overlays_and_cancels() {
    let dir = project("main");
    let w = worker();
    let options = Retex::new().synctex(true).symbols(true);
    let request = |overlay: Vec<(String, String)>| BuildRequest {
        overlay,
        options: options.clone(),
        ..BuildRequest::new(&dir, "paper.tex")
    };

    // A first build: two passes for the reference.
    let mut passes = Vec::new();
    let first = w
        .build(request(Vec::new()))
        .unwrap()
        .wait_with_progress(|p| {
            if let retex::Progress::Pass { n, .. } = p {
                passes.push(n);
            }
        });
    assert!(!first.cancelled);
    let doc = first.result.expect("a PDF");
    assert!(doc.pdf().starts_with(b"%PDF"));
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
    assert_eq!(passes, [1, 2]);
    assert!(doc.symbols().is_some());
    let sync = retex::synctex::Synctex::parse(doc.synctex().expect("synctex")).unwrap();
    assert!(
        sync.files().any(|f| f == "paper.tex"),
        "{:?}",
        sync.files().collect::<Vec<_>>()
    );
    assert!(doc.written().iter().any(|(n, _)| n == "paper.aux"));
    let _ = text(doc.pdf());

    // An unsaved buffer: the overlaid text is typeset, the file on disk
    // is unchanged, and names are the project's.
    let started = Instant::now();
    let second = w
        .build(request(vec![(
            "body.tex".to_owned(),
            "The body \\undefinedcommand as typed.\n".to_owned(),
        )]))
        .unwrap()
        .wait();
    let quick = started.elapsed();
    let doc = second.result.expect("a PDF");
    let e = doc.errors().next().expect("the error of the buffer");
    assert_eq!(e.file.as_deref(), Some("body.tex"), "{e:?}");
    assert_eq!(e.line, Some(1));
    assert_eq!(
        std::fs::read_to_string(dir.join("body.tex")).unwrap(),
        "The body as saved.\n"
    );
    let sync = retex::synctex::Synctex::parse(doc.synctex().unwrap()).unwrap();
    assert!(
        sync.files().any(|f| f == "body.tex"),
        "{:?}",
        sync.files().collect::<Vec<_>>()
    );
    // From the snapshot: well under a full build (generous for CI).
    assert!(quick < Duration::from_secs(5), "{quick:?}");

    // A long build, cancelled.
    let handle = w
        .build(request(vec![(
            "body.tex".to_owned(),
            "\\count255=0 \\def\\step{\\advance\\count255 by 1 \\ifnum\\count255<2000000000 \
             \\expandafter\\step\\fi}\\step\n"
                .to_owned(),
        )]))
        .unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let started = Instant::now();
    handle.cancel();
    let cancelled = handle.wait();
    assert!(cancelled.cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "{:?}",
        started.elapsed()
    );

    // And the next build works, from the file on disk again.
    let after = w.build(request(Vec::new())).unwrap().wait();
    let doc = after.result.expect("a PDF");
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A new build while one runs cancels it.
#[test]
fn a_new_build_cancels_the_running_one() {
    let dir = project("replace");
    let w = worker();
    let long = BuildRequest {
        overlay: vec![(
            "body.tex".to_owned(),
            "\\count255=0 \\def\\step{\\advance\\count255 by 1 \\ifnum\\count255<2000000000 \
             \\expandafter\\step\\fi}\\step\n"
                .to_owned(),
        )],
        ..BuildRequest::new(&dir, "paper.tex")
    };
    let first = w.build(long).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let second = w.build(BuildRequest::new(&dir, "paper.tex")).unwrap();
    assert!(first.wait().cancelled);
    let doc = second.wait().result.expect("a PDF");
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}
