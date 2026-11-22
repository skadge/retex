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

/// A confined worker reads and writes in its projects, the TeX trees and
/// the system's directories only.
#[cfg(target_os = "linux")]
#[test]
fn a_confined_worker() {
    let dir = project("confined");
    let outside = std::env::temp_dir().join(format!("retex-worker-secret-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.tex"), "SECRET\n").unwrap();
    let secret = outside.join("secret.tex");
    std::fs::write(
        dir.join("body.tex"),
        format!(
            "\\directlua{{local f = io.open(\"{0}\") tex.print(f and \"READ\" or \"REFUSED\")}}\n\
             \\input{{{0}}}\n",
            secret.display()
        ),
    )
    .unwrap();
    let mut config = WorkerConfig::new();
    config.program = Some(PathBuf::from(env!("CARGO_BIN_EXE_retex")));
    config.downloads = retex::Downloads::Never;
    config.sandbox = Some(retex::Sandbox::new([&dir]));
    let w = match Worker::spawn(config) {
        Ok(w) => w,
        Err(e) if format!("{e:?}").contains("not enabled") => {
            eprintln!("no Landlock here: {e:?}");
            return;
        }
        Err(e) => panic!("{e:?}"),
    };
    assert_ne!(w.confinement(), retex::Confinement::None);
    let outcome = w
        .build(BuildRequest {
            options: Retex::new().synctex(true),
            ..BuildRequest::new(&dir, "paper.tex")
        })
        .unwrap()
        .wait();
    // The file outside is not found (and its text not read); Lua's
    // `io.open` fails on it.
    let Err(retex::Error::Failed { diagnostics, log }) = outcome.result else {
        panic!("the build should fail");
    };
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("secret.tex") && d.message.contains("not found")),
        "{diagnostics:?}"
    );
    assert!(!log.contains("SECRET"), "{log}");
    assert!(!log.contains("READ\n"), "{log}");
    // A project the sandbox does not list.
    let other = project("confined-other");
    let refused = w
        .build(BuildRequest::new(&other, "paper.tex"))
        .unwrap()
        .wait();
    assert!(
        matches!(&refused.result, Err(retex::Error::InvalidArgument(m)) if m.contains("projects")),
        "{:?}",
        refused.result.as_ref().err()
    );
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other);
    let _ = std::fs::remove_dir_all(&outside);
}
