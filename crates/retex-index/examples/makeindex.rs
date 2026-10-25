//! retex-index as a program with makeindex's command line, for the
//! differential test harness (`cargo xtask index`): reads its inputs in
//! the current directory (styles also in the directories of
//! `INDEXSTYLE`), writes the `.ind` and `.ilg` files there, and exits
//! with makeindex's status.

use std::io::{Read, Write};
use std::process::ExitCode;

use retex_index::{DirFiles, Error, FileAccess, FileKind, Invocation, MemFiles, USAGE};

/// The directory files, with the standard input as `stdin` (`-i`).
struct Files {
    dirs: DirFiles,
    stdin: Option<MemFiles>,
}

impl FileAccess for Files {
    fn read(&self, name: &str, kind: FileKind) -> Option<(String, Vec<u8>)> {
        if let Some(m) = &self.stdin
            && kind == FileKind::Idx
        {
            return m.read(name, kind);
        }
        self.dirs.read(name, kind)
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fail = |msg: &str| {
        eprint!("{msg}\n{USAGE}");
        ExitCode::from(1)
    };
    let mut inv = match Invocation::parse(&args) {
        Ok(i) => i,
        Err(e) => return fail(&e.to_string()),
    };
    let mut dirs = vec![std::path::PathBuf::from(".")];
    if let Some(v) = std::env::var_os("INDEXSTYLE") {
        dirs.extend(std::env::split_paths(&v).filter(|p| !p.as_os_str().is_empty()));
    }
    let stdin = (inv.stdin || inv.options.inputs.is_empty()).then(|| {
        let mut data = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut data);
        let mut m = MemFiles::new();
        m.insert("stdin", data);
        inv.options.inputs = vec!["stdin".into()];
        if inv.options.output.is_none() {
            inv.options.output = Some("stdout".into());
        }
        if inv.options.transcript.is_none() {
            inv.options.transcript = Some("stderr".into());
        }
        m
    });
    let files = Files {
        dirs: DirFiles::new(dirs),
        stdin,
    };
    let out = match retex_index::run(&files, &inv.options) {
        Ok(o) => o,
        Err(Error::NotFound(m) | Error::Usage(m)) => return fail(&m),
    };
    let write = |name: &str, data: &[u8]| match name {
        "stdout" => {
            let _ = std::io::stdout().write_all(data);
        }
        "stderr" => {
            let _ = std::io::stderr().write_all(data);
        }
        _ => {
            if let Err(e) = std::fs::write(name, data) {
                eprintln!("cannot write {name}: {e}");
            }
        }
    };
    if let Some((name, data)) = &out.ind {
        write(name, data);
    }
    write(&out.ilg.0, &out.ilg.1);
    let _ = std::io::stderr().write_all(&out.terminal);
    ExitCode::from(out.status.code() as u8)
}
