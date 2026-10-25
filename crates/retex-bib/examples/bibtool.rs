//! The processors as programs, for the differential test harness (`cargo
//! xtask bib run --retex`):
//!
//! ```text
//! bibtool bibtex [-min-crossrefs=N] JOB    reads JOB.aux
//! bibtool biber [--sortlocale=L] [--output-safechars] [--input-encoding=E] JOB
//!                                         reads JOB.bcf
//! ```
//!
//! Inputs are read from the current directory, then from the directories
//! of `$BIBTOOL_PATH` (separated by `:`); `JOB.bbl` and `JOB.blg` are
//! written in the current directory. The exit status is BibTeX's (0 to 3).

use std::process::ExitCode;

use retex_bib::{DirFiles, Output, biber, bibtex};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("bibtool: {e}");
            ExitCode::from(3)
        }
    }
}

fn run(args: &[String]) -> Result<u8, String> {
    let usage = "usage: bibtool bibtex [-min-crossrefs=N] JOB | bibtool biber [--sortlocale=L] JOB";
    let (tool, rest) = args.split_first().ok_or(usage)?;
    let mut job = None;
    let mut bibtex_options = bibtex::Options::default();
    let mut biber_options = biber::Options::default();
    for a in rest {
        if let Some(n) = a
            .strip_prefix("-min-crossrefs=")
            .or_else(|| a.strip_prefix("--min-crossrefs="))
        {
            bibtex_options.min_crossrefs = n.parse().map_err(|_| format!("bad option {a}"))?;
        } else if let Some(l) = a.strip_prefix("--sortlocale=") {
            biber_options.sort_locale = Some(l.to_owned());
        } else if a == "--output-safechars" {
            biber_options.output_safechars = true;
        } else if let Some(l) = a.strip_prefix("--input-encoding=") {
            biber_options.input_encoding = Some(l.to_owned());
        } else if a.starts_with('-') {
            return Err(format!("unknown option {a}\n{usage}"));
        } else {
            job = Some(a.trim_end_matches(".aux").trim_end_matches(".bcf"));
        }
    }
    let job = job.ok_or(usage)?;
    let mut dirs = vec![std::path::PathBuf::from(".")];
    if let Ok(path) = std::env::var("BIBTOOL_PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    let files = DirFiles::new(dirs);
    let output = match tool.as_str() {
        "bibtex" => bibtex::run(job, &files, &bibtex_options),
        "biber" => biber::run(job, &files, &biber_options),
        _ => return Err(usage.into()),
    }
    .map_err(|e| e.to_string())?;
    write(job, &output)?;
    Ok(output.status.code() as u8)
}

fn write(job: &str, output: &Output) -> Result<(), String> {
    if let Some(bbl) = &output.bbl {
        std::fs::write(format!("{job}.bbl"), bbl).map_err(|e| e.to_string())?;
    }
    std::fs::write(format!("{job}.blg"), &output.blg).map_err(|e| e.to_string())
}
