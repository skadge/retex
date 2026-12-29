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
    // Not the default 60 s for fragments: under Wine on a loaded
    // machine, a first batch with its format takes longer. The limit
    // itself is tested in embed.rs.
    config.fragments_timeout = Some(std::time::Duration::from_secs(1200));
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
    let mut drafts = 0;
    let first = w
        .build(request(Vec::new()))
        .unwrap()
        .wait_with_progress(|p| match p {
            retex::Progress::Pass { n, .. } => passes.push(n),
            retex::Progress::Draft { pass, pdf } => {
                assert_eq!(pass, 1);
                assert!(pdf.starts_with(b"%PDF") && pdf.trim_ascii_end().ends_with(b"%%EOF"));
                drafts += 1;
            }
            _ => {}
        });
    // (None where the second pass began to write the file before it was
    // read, on a busy machine.)
    assert!(drafts <= 1);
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
    // Cancelled from another thread while this one waits.
    let canceller = handle.canceller();
    let stop = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        canceller.cancel();
        Instant::now()
    });
    let cancelled = handle.wait();
    let started = stop.join().unwrap();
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

/// A build longer than its time limit is cancelled by the worker.
#[test]
fn a_worker_build_over_its_time_limit() {
    let dir = project("timeout");
    let w = worker();
    let long = BuildRequest {
        options: Retex::new().timeout(Duration::from_secs(3)),
        overlay: vec![(
            "body.tex".to_owned(),
            "\\count255=0 \\def\\step{\\advance\\count255 by 1 \\ifnum\\count255<2000000000 \
             \\expandafter\\step\\fi}\\step\n"
                .to_owned(),
        )],
        ..BuildRequest::new(&dir, "paper.tex")
    };
    let started = Instant::now();
    let outcome = w.build(long).unwrap().wait();
    assert!(outcome.timed_out);
    assert!(outcome.cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(40),
        "{:?}",
        started.elapsed()
    );
    let Err(retex::Error::Failed { diagnostics, .. }) = outcome.result else {
        panic!("not a failed build");
    };
    assert!(
        diagnostics.iter().any(|d| d.message.contains("time limit")),
        "{diagnostics:?}"
    );
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A batch of fragments with one that never ends stops at the batch's
/// time limit.
#[test]
fn fragments_over_their_time_limit() {
    use retex::{Fragment, FragmentMode};
    let dir = project("fragments-timeout");
    let mut config = WorkerConfig::new();
    config.program = Some(PathBuf::from(env!("CARGO_BIN_EXE_retex")));
    config.fragments_timeout = Some(Duration::from_secs(20));
    let w = Worker::spawn(config).expect("worker");
    let endless = Fragment {
        id: 1,
        source: "\\count255=0 \\loop\\advance\\count255 by 1 \\iftrue\\repeat".into(),
        mode: FragmentMode::Text { width_pt: 100.0 },
    };
    let started = Instant::now();
    let r = w.fragments(&dir, "", &[endless]);
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
    let Err(retex::Error::Failed { diagnostics, .. }) = r else {
        panic!("not a failed batch");
    };
    assert!(
        diagnostics.iter().any(|d| d.message.contains("time limit")),
        "{diagnostics:?}"
    );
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
/// the system's directories only. Where the sandbox cannot be set up
/// (Linux without Landlock, Wine), the test is skipped, unless
/// `RETEX_REQUIRE_SANDBOX` is set (on a machine where it should work).
#[test]
fn a_confined_worker() {
    let dir = project("confined");
    let outside = std::env::temp_dir().join(format!("retex-worker-secret-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.tex"), "SECRET\n").unwrap();
    // Forward slashes, which TeX and Lua read on Windows too.
    let secret = outside
        .join("secret.tex")
        .to_string_lossy()
        .replace('\\', "/");
    std::fs::write(
        dir.join("body.tex"),
        format!(
            "\\directlua{{local f = io.open(\"{0}\") tex.print(f and \"READ\" or \"REFUSED\")}}\n\
             \\input{{{0}}}\n",
            secret
        ),
    )
    .unwrap();
    let mut config = WorkerConfig::new();
    config.program = Some(PathBuf::from(env!("CARGO_BIN_EXE_retex")));
    config.downloads = retex::Downloads::Never;
    config.sandbox = Some(retex::Sandbox::new([&dir]));
    let w = match Worker::spawn(config) {
        Ok(w) => w,
        Err(e)
            if format!("{e:?}").contains(if cfg!(target_os = "linux") {
                "not enabled"
            } else {
                "the worker's sandbox"
            }) && std::env::var_os("RETEX_REQUIRE_SANDBOX").is_none() =>
        {
            eprintln!("no sandbox here, test skipped: {e:?}");
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_dir_all(&outside);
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

/// Fragments: each on a tight page, with its metrics and its own
/// diagnostics; a second batch after the same preamble is quick.
#[test]
fn fragments() {
    use retex::{Fragment, FragmentMode};
    let dir = project("fragments");
    let w = worker();
    let f = |id, source: &str, mode| Fragment {
        id,
        source: source.to_owned(),
        mode,
    };
    let batch = [
        f(10, "x^2", FragmentMode::InlineMath),
        f(11, "\\int_0^1 f\\,dx", FragmentMode::DisplayMath),
        f(12, "a +\n\\undefinedmacro b", FragmentMode::InlineMath),
        f(
            13,
            "Some text that wraps over a few lines here.",
            FragmentMode::Text { width_pt: 100.0 },
        ),
        f(14, "\\frac{a}{b", FragmentMode::InlineMath),
        f(15, "y", FragmentMode::InlineMath),
    ];
    let (doc, typeset) = w
        .fragments(
            &dir,
            "\\documentclass{article}\n\\usepackage{amsmath}\n",
            &batch,
        )
        .expect("fragments");
    assert_eq!(typeset.len(), 6);
    assert_eq!(doc.pages(), 6);
    let ids: Vec<u64> = typeset.iter().map(|t| t.id).collect();
    assert_eq!(ids, [10, 11, 12, 13, 14, 15]);
    // x^2 is 8.14 pt high (lualatex's preview reports 533465 sp) and
    // 10.2 pt wide.
    assert!(
        (typeset[0].height_pt - 8.14).abs() < 0.05,
        "{:?}",
        typeset[0]
    );
    assert!(
        (typeset[0].width_pt - 10.20).abs() < 0.05,
        "{:?}",
        typeset[0]
    );
    assert_eq!(typeset[0].page, Some(0));
    assert!(typeset[1].depth_pt > 4.0, "{:?}", typeset[1]);
    // The error is the third fragment's, on its second line.
    assert_eq!(typeset[2].page, None);
    let e = &typeset[2].diagnostics[0];
    assert_eq!(e.line, Some(2), "{e:?}");
    assert!(e.file.is_none());
    assert!(
        (typeset[3].width_pt - 100.0).abs() < 0.01,
        "{:?}",
        typeset[3]
    );
    assert_eq!(typeset[4].page, None);
    assert!(typeset[4].diagnostics[0].message.contains("unbalanced"));
    assert_eq!(typeset[5].page, Some(5));
    assert!(
        typeset
            .iter()
            .filter(|t| t.id != 12 && t.id != 14)
            .all(|t| t.diagnostics.is_empty())
    );

    // Fifty formulas after the same preamble, from its snapshot.
    let many: Vec<Fragment> = (0..50)
        .map(|i| {
            f(
                i,
                &format!("\\sum_{{k=0}}^{{{i}}} k^2 = \\frac{{n(n+1)(2n+1)}}{{6}}"),
                FragmentMode::DisplayMath,
            )
        })
        .collect();
    let started = Instant::now();
    let (doc, typeset) = w
        .fragments(
            &dir,
            "\\documentclass{article}\n\\usepackage{amsmath}\n",
            &many,
        )
        .expect("fragments");
    let took = started.elapsed();
    assert_eq!(doc.pages(), 50);
    assert!(typeset.iter().all(|t| t.page.is_some()));
    eprintln!("50 display formulas: {took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The protocol directly: overlaid files in subfolders, files only in the
/// overlay, an overlaid main file and `.bib`; at the end of stdin the
/// build still finishes.
#[test]
fn protocol_overlays_and_end_of_input() {
    let dir = project("protocol");
    std::fs::create_dir_all(dir.join("chapters")).unwrap();
    std::fs::write(dir.join("chapters/intro.tex"), "INTRO-ON-DISK\n").unwrap();
    std::fs::write(
        dir.join("refs.bib"),
        "@book{k, author={A. Author}, title={Disk}, year={2000}, publisher={P}}\n",
    )
    .unwrap();
    let main = "\\documentclass{article}\n\\usepackage[backend=biber]{biblatex}\n\
                \\addbibresource{refs.bib}\n\\begin{document}\nMAIN \\input{chapters/intro} \
                \\input{chapters/new} \\cite{k}\n\\printbibliography\n\\end{document}\n";
    let request = serde_json::json!({
        "type": "build", "id": "a", "dir": dir.to_string_lossy(), "main": "paper.tex",
        "files": {
            "paper.tex": main,
            "chapters/intro.tex": "INTRO-OVERLAID\n",
            "chapters/new.tex": "NEW-FILE\n",
            "refs.bib": "@book{k, author={A. Author}, title={Overlaid}, year={2000}, publisher={P}}\n",
        }
    });
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_retex"))
        .arg("worker")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{request}").unwrap();
    } // stdin closed here
    let out = child.wait_with_output().unwrap();
    let records: Vec<serde_json::Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let done = records.iter().find(|r| r["type"] == "done").expect("done");
    assert_eq!(done["status"], "ok", "{records:?}");
    assert_eq!(done["id"], "a");
    let outputs = records.iter().find(|r| r["type"] == "outputs").unwrap();
    let pdf = std::fs::read(outputs["pdf"].as_str().unwrap()).unwrap();
    let log = std::fs::read_to_string(outputs["log"].as_str().unwrap()).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    assert!(log.contains("overlay/paper/chapters/intro.tex"), "{log}");
    assert!(log.contains("overlay/paper/chapters/new.tex"), "{log}");
    let bbl = std::fs::read_to_string(dir.join(".retex/worker-paper/paper.bbl")).unwrap();
    assert!(bbl.contains("Overlaid"), "{bbl}");
    // The project's files are unchanged.
    assert!(
        std::fs::read_to_string(dir.join("refs.bib"))
            .unwrap()
            .contains("Disk")
    );
    assert!(!dir.join("chapters/new.tex").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The build option `checkpoints`: `false` takes no page checkpoints, a
/// number at most that many (#106).
#[test]
#[cfg(target_os = "linux")] // page checkpoints
fn the_checkpoints_of_a_worker_build() {
    use std::io::{BufRead, Write};
    let dir = project("checkpoints");
    let pages: String = (1..=30).map(|p| format!("Page {p}.\\newpage\n")).collect();
    std::fs::write(
        dir.join("long.tex"),
        format!("\\documentclass{{article}}\n\\begin{{document}}\n{pages}\\end{{document}}\n"),
    )
    .unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_retex"))
        .arg("worker")
        .env("RETEX_CHECKPOINT_MS", "0")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    // The checkpoint processes of the project (named in process lists).
    let checkpoints = || {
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
    let mut build = |id: u32, checkpoints: serde_json::Value| {
        let request = serde_json::json!({
            "type": "build", "id": id, "dir": dir.to_string_lossy(), "main": "long.tex",
            "options": {"checkpoints": checkpoints},
        });
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
        for line in stdout.by_ref() {
            let r: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
            if r["type"] == "done" {
                assert_eq!(r["status"], "ok", "{r}");
                return;
            }
        }
        panic!("no done record");
    };
    build(1, serde_json::json!(false));
    assert_eq!(checkpoints(), 0);
    build(2, serde_json::json!(4));
    let n = checkpoints();
    // At most 4, and the final one.
    assert!((1..=5).contains(&n), "{n} checkpoints");
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file overlaid for the first time shadows the project's file of that
/// name, also when the snapshot or a page checkpoint read the project's:
/// they are not reused then.
#[test]
fn a_new_overlay_shadows_the_project_file() {
    let dir = project("shadow");
    std::fs::write(dir.join("macros.sty"), "\\def\\who{DISK-MACRO}\n").unwrap();
    std::fs::write(
        dir.join("paper.tex"),
        "\\documentclass{article}\n\\usepackage{macros}\n\\begin{document}\n\\who{} \\input{body}\n\\end{document}\n",
    )
    .unwrap();
    let w = worker();
    let build = |overlay: Vec<(&str, &str)>| {
        let request = BuildRequest {
            overlay: overlay
                .into_iter()
                .map(|(n, t)| (n.to_owned(), t.to_owned()))
                .collect(),
            ..BuildRequest::new(&dir, "paper.tex")
        };
        let doc = w.build(request).unwrap().wait().result.expect("a PDF");
        // Time for the page checkpoints of the build to be taken.
        std::thread::sleep(Duration::from_millis(1500));
        doc
    };
    let log_has = |doc: &retex::Document, s: &str| doc.log().contains(s);
    let doc = build(vec![]);
    assert!(log_has(&doc, "(./body.tex"), "{}", doc.log());
    // A body file overlaid: read after the snapshot, before page 1.
    let doc = build(vec![("body.tex", "\\undefinedcommand Y\n")]);
    assert_eq!(doc.errors().count(), 1, "{:?}", doc.diagnostics());
    // A package overlaid: read before the snapshot.
    let doc = build(vec![
        ("body.tex", "\\undefinedcommand Y\n"),
        ("macros.sty", "\\def\\who{\\alsoundefined X}\n"),
    ]);
    assert_eq!(doc.errors().count(), 2, "{:?}", doc.diagnostics());
    // Both saved: the overlay is empty and the project's files count.
    let doc = build(vec![]);
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A worker build with a PDF/X beside the PDF.
#[test]
fn a_worker_pdfx() {
    let dir = project("pdfx");
    let w = worker();
    let doc = w
        .build(BuildRequest {
            options: Retex::new().pdfx(retex::PdfX::X4).crop_marks(true),
            ..BuildRequest::new(&dir, "paper.tex")
        })
        .unwrap()
        .wait()
        .result
        .expect("a PDF");
    assert!(doc.pdfx().expect("a PDF/X").starts_with(b"%PDF"));
    assert!(!doc.pdfx_rules().is_empty());
    // Every check of the PDF/X, as for a build in the process.
    assert_eq!(doc.checks().len(), 27, "{:?}", doc.checks());
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `\include` of a file in a subfolder (#74): the worker's output folder
/// for the job is retex's own, so `sub/x.aux` is written there, its
/// folder made as needed.
#[test]
fn an_include_from_a_subfolder() {
    let dir = std::env::temp_dir().join(format!("retex-worker-include-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("3_Paratexte")).unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\nMain.\n\\include{3_Paratexte/titre}\n\
         \\end{document}\n",
    )
    .unwrap();
    std::fs::write(dir.join("3_Paratexte/titre.tex"), "The title page.\n").unwrap();
    let w = worker();
    let done = w.build(BuildRequest::new(&dir, "main.tex")).unwrap().wait();
    let doc = done.result.expect("a PDF");
    assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
    assert!(
        doc.written()
            .iter()
            .any(|(n, _)| n == "3_Paratexte/titre.aux"),
        "{:?}",
        doc.written().iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
    // Nothing is written next to the document's own file.
    assert!(!dir.join("3_Paratexte/titre.aux").exists());
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A package kept in a folder of the project, found through the build's
/// search path (`texinputs`) or the project's `latexmkrc` (#84), after
/// the overlaid files.
#[test]
fn a_search_path_per_build() {
    let dir = std::env::temp_dir().join(format!("retex-worker-texinputs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("style/theme")).unwrap();
    std::fs::write(
        dir.join("style/theme/mypkg.sty"),
        "\\ProvidesPackage{mypkg}\\newcommand\\hello{Hello}\n",
    )
    .unwrap();
    let main =
        "\\documentclass{article}\\usepackage{mypkg}\\begin{document}\\hello\\end{document}\n";
    std::fs::write(dir.join("main.tex"), main).unwrap();
    let w = worker();
    let errors = |r: BuildRequest| match w.build(r).unwrap().wait().result {
        Ok(doc) => doc.errors().count(),
        Err(_) => usize::MAX,
    };
    // Not found without the folder.
    assert_ne!(errors(BuildRequest::new(&dir, "main.tex")), 0);
    // Given for the build, with the main file overlaid (searched first).
    let request = BuildRequest {
        // The list separator is `;` on Windows.
        options: Retex::new().texinputs(if cfg!(windows) {
            "./style//;"
        } else {
            "./style//:"
        }),
        overlay: vec![("main.tex".to_owned(), main.replace("\\hello", "\\hello!"))],
        ..BuildRequest::new(&dir, "main.tex")
    };
    assert_eq!(errors(request), 0);
    // From the latexmkrc, which starts a new child.
    std::fs::write(
        dir.join("latexmkrc"),
        "ensure_path('TEXINPUTS', './style//');\n",
    )
    .unwrap();
    assert_eq!(errors(BuildRequest::new(&dir, "main.tex")), 0);
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A database in a folder of the project, found through the `BIBINPUTS`
/// of a `latexmkrc` written after the first build.
#[test]
fn the_bibliography_path_of_the_latexmkrc() {
    let dir = std::env::temp_dir().join(format!("retex-worker-bibinputs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bib")).unwrap();
    std::fs::write(
        dir.join("bib/refs.bib"),
        "@book{k, author = {Ann Author}, title = {Title}, publisher = {P}, year = 2020}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\cite{k}\n\
         \\bibliographystyle{plain}\n\\bibliography{refs}\n\\end{document}\n",
    )
    .unwrap();
    let w = worker();
    let undefined = || {
        let doc = w.build(BuildRequest::new(&dir, "main.tex")).unwrap().wait();
        let doc = doc.result.unwrap();
        doc.diagnostics()
            .iter()
            .any(|d| d.message.contains("undefined citation"))
    };
    assert!(undefined());
    std::fs::write(
        dir.join("latexmkrc"),
        "ensure_path('BIBINPUTS', './bib//');\n",
    )
    .unwrap();
    assert!(!undefined());
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A build with an engine named reports its result in the default mode,
/// and an error does not stop it at TeX's prompt, which would read the
/// worker's requests (#85).
#[test]
fn a_worker_build_with_an_engine_named() {
    let dir = std::env::temp_dir().join(format!("retex-worker-identity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("bad.tex"),
        "\\documentclass{article}\n\\begin{document}\nHello \\undefinedcommand.\n\\end{document}\n",
    )
    .unwrap();
    let w = worker();
    for identity in [retex::Identity::PdfLatex, retex::Identity::LuaLatex] {
        let request = |main: &str| BuildRequest {
            options: Retex::new().identity(identity),
            ..BuildRequest::new(&dir, main)
        };
        let done = w.build(request("main.tex")).unwrap().wait();
        let doc = done.result.expect("a PDF");
        assert_eq!(doc.errors().count(), 0, "{:?}", doc.diagnostics());
        assert!(doc.pdf().starts_with(b"%PDF"));
        let started = Instant::now();
        let done = w.build(request("bad.tex")).unwrap().wait();
        assert!(started.elapsed() < Duration::from_secs(120));
        let errors = match &done.result {
            Ok(doc) => doc.errors().count(),
            Err(retex::Error::Failed { diagnostics, .. }) => diagnostics
                .iter()
                .filter(|d| d.severity == retex::Severity::Error)
                .count(),
            Err(e) => panic!("{e}"),
        };
        assert_eq!(errors, 1, "{identity:?}");
    }
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A build whose format cannot be built ends with `done` and the status
/// `failed`, with the format build's error, and the child process serves
/// the next build (#107: the worker and its child waited on each other).
/// The TeX Live is a tree with a release file and `latex.ltx` but no
/// `lualatex.ini`.
#[test]
#[cfg(target_os = "linux")]
fn a_format_that_cannot_be_built() {
    use std::io::{BufRead, Write};
    let root = std::env::temp_dir().join(format!("retex-worker-noformat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let tl = root.join("texlive");
    let base = tl.join("texmf-dist/tex/latex/base");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(
        tl.join("release-texlive.txt"),
        "TeX Live (https://tug.org/texlive) version 2025\n",
    )
    .unwrap();
    std::fs::write(
        base.join("latex.ltx"),
        "\\edef\\fmtversion\n   {2025-11-01}\n",
    )
    .unwrap();
    std::fs::write(
        tl.join("texmf.cnf"),
        format!(
            "TEXMFROOT = {}\nTEXMFDIST = $TEXMFROOT/texmf-dist\nTEXMF = {{$TEXMFDIST}}\n\
             TEXINPUTS = .;$TEXMF/tex//\n",
            tl.display()
        ),
    )
    .unwrap();
    let dir = root.join("doc");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n",
    )
    .unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_retex"))
        .arg("worker")
        .env("TEXMFCNF", &tl)
        .env("RETEX_CACHE", root.join("cache"))
        .env("RETEX_BUNDLE", "none")
        .env("RETEX_OFFLINE", "1")
        .env_remove("RETEX_TL")
        .env_remove("TEXMFHOME")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    // The records, read by a thread so that a hang fails the test.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line)
                && tx.send(v).is_err()
            {
                break;
            }
        }
    });
    for id in 1..=2 {
        let request = serde_json::json!({
            "type": "build", "id": id, "dir": dir.to_string_lossy(), "main": "main.tex",
        });
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
        let mut records = Vec::new();
        loop {
            let Ok(r) = rx.recv_timeout(Duration::from_secs(120)) else {
                let _ = child.kill();
                panic!("build {id}: no done record: {records:?}");
            };
            let done = r["type"] == "done";
            records.push(r);
            if done {
                break;
            }
        }
        let done = records.last().unwrap();
        assert_eq!(done["id"], id);
        assert_eq!(done["status"], "failed", "{records:?}");
        let message = records
            .iter()
            .filter(|r| r["type"] == "diagnostic" && r["severity"] == "error")
            .filter_map(|r| r["message"].as_str())
            .find(|m| m.contains("the lualatex format failed"))
            .unwrap_or_else(|| panic!("{records:?}"));
        // The log it names exists.
        let log = message.split_once("; see ").unwrap().1;
        let log = std::fs::read_to_string(log).unwrap_or_else(|e| panic!("{log}: {e}"));
        assert!(log.contains("lualatex.ini"), "{log}");
    }
    drop(stdin);
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&root);
}
