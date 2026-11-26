//! Builds a document twice with a worker process that runs this
//! program's own executable ([`retex::worker_entry`]), printing the
//! build's progress; the second build starts from the preamble's
//! snapshot.
//!
//! ```text
//! cargo run -p retex --example worker_progress -- paper.tex
//! ```

use std::path::Path;
use std::process::ExitCode;

use retex::{BuildRequest, Progress, Retex, Worker, WorkerConfig};

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    // In the worker's processes, this program is `retex worker`.
    if let Some(code) = retex::worker_entry() {
        return Ok(code);
    }
    let Some(main) = std::env::args().nth(1) else {
        eprintln!("usage: worker_progress FILE.tex");
        return Ok(ExitCode::from(2));
    };
    let main = std::path::absolute(main)?;
    let dir = main.parent().unwrap_or(Path::new("/")).to_path_buf();
    let name = main
        .file_name()
        .ok_or("no file name")?
        .to_string_lossy()
        .into_owned();

    let mut config = WorkerConfig::new();
    config.program = Some(std::env::current_exe()?);
    let worker = Worker::spawn(config)?;
    println!("worker started, confinement: {:?}", worker.confinement());

    for round in 1..=2 {
        let request = BuildRequest {
            options: Retex::new().synctex(true),
            ..BuildRequest::new(&dir, name.clone())
        };
        let started = std::time::Instant::now();
        let outcome = worker.build(request)?.wait_with_progress(|p| match p {
            Progress::Pass { n, reason } => {
                println!("  pass {n} {}", reason.unwrap_or_default())
            }
            Progress::Pages { shipped, .. } => println!("  {shipped} pages"),
            Progress::Step { what } => println!("  {what}"),
            Progress::Draft { pass, pdf } => {
                println!("  draft of pass {pass}: {} bytes", pdf.len())
            }
            _ => {}
        });
        match outcome.result {
            Ok(doc) => println!(
                "build {round}: {} pages in {:.0?}, {} errors",
                doc.pages(),
                started.elapsed(),
                doc.errors().count()
            ),
            Err(e) => println!("build {round}: {e}"),
        }
    }
    Ok(ExitCode::SUCCESS)
}
