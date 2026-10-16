//! The `retex` command-line program.
//!
//! The command line follows `luatex`'s conventions: options start with one
//! or two dashes (`-ini`, `--interaction=nonstopmode`, `-jobname=x`), and
//! the remaining arguments form the first input line.

use std::process::ExitCode;

use retex_engine::Engine;
use retex_engine::error::Interaction;
use retex_engine::init::{Options, Outcome};

/// Parsed command-line arguments.
#[derive(Debug, Default)]
struct Args {
    ini: bool,
    interaction: Option<Interaction>,
    job_name: Option<String>,
    output_dir: Option<String>,
    fmt: Option<String>,
    file_line_error: bool,
    rest: Vec<String>,
}

fn parse_args(raw: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args::default();
    let mut rest_started = false;
    for arg in raw {
        if rest_started || !arg.starts_with('-') || arg == "-" {
            rest_started = true;
            a.rest.push(arg);
            continue;
        }
        let opt = arg.trim_start_matches('-');
        let (key, value) = match opt.split_once('=') {
            Some((k, v)) => (k, Some(v.to_owned())),
            None => (opt, None),
        };
        match key {
            "ini" => a.ini = true,
            "interaction" => {
                a.interaction = Some(match value.as_deref() {
                    Some("batchmode") => Interaction::Batch,
                    Some("nonstopmode") => Interaction::NonStop,
                    Some("scrollmode") => Interaction::Scroll,
                    Some("errorstopmode") => Interaction::ErrorStop,
                    other => return Err(format!("bad interaction mode {other:?}")),
                })
            }
            "jobname" => a.job_name = value,
            "output-directory" => a.output_dir = value,
            "fmt" => a.fmt = value,
            "file-line-error" => a.file_line_error = true,
            "no-file-line-error" => a.file_line_error = false,
            // Accepted for compatibility; no effect yet.
            "utc" | "shell-escape" | "no-shell-escape" | "shell-restricted" | "recorder"
            | "halt-on-error" | "synctex" | "lua" | "progname" | "output-format" | "draftmode"
            | "nosocket" | "socket" | "8bit" | "etex" => {}
            _ => return Err(format!("unknown option -{key}")),
        }
    }
    Ok(a)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("retex: {e}");
            return ExitCode::from(2);
        }
    };
    let epoch = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .filter(|_| std::env::var("FORCE_SOURCE_DATE").is_ok_and(|v| v == "1"))
        .and_then(|v| v.parse().ok());
    let opts = Options {
        ini: args.ini,
        interaction: args.interaction.unwrap_or(Interaction::ErrorStop),
        job_name: args.job_name,
        output_dir: args.output_dir.map(Into::into),
        first_line: args.rest.join(" "),
        file_line_error: args.file_line_error,
        epoch,
        line_lengths: (79, 79, 50),
    };
    let _ = args.fmt;
    let stdout = std::io::stdout();
    let mut engine = Engine::new(&opts, Box::new(std::io::BufWriter::new(stdout)));
    match retex_kpath::Kpathsea::new(retex_kpath::Options::lualatex()) {
        Ok(k) => engine.kpse = Some(k),
        Err(e) => eprintln!("retex: kpathsea: {e}"),
    }
    if let Err(e) = retex_lua::LuaTexHost::attach(&mut engine) {
        eprintln!("retex: cannot initialize Lua: {e}");
    }
    match engine.run() {
        Outcome::Ended | Outcome::Dumped => {
            if engine.err.history <= retex_engine::error::History::WarningIssued {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Outcome::Aborted => ExitCode::from(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luatex_style_options() {
        let a = parse_args(
            [
                "-ini",
                "--interaction=nonstopmode",
                "-jobname=x",
                "\\input",
                "f",
            ]
            .into_iter()
            .map(String::from),
        )
        .unwrap();
        assert!(a.ini);
        assert_eq!(a.interaction, Some(Interaction::NonStop));
        assert_eq!(a.job_name.as_deref(), Some("x"));
        assert_eq!(a.rest, vec!["\\input", "f"]);
    }
}
