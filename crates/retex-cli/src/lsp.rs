//! `retex lsp`: the language server (retex-lsp) over stdio, for editors.
//!
//! JSON-RPC messages are framed with `Content-Length` headers. The server
//! runs on the main thread; a thread reads stdin, and a thread per build
//! reads its records. A build is a child process, this program with
//! `--message-format=json`, in the main file's directory: memory comes
//! back at its end, and a crash in a build does not take the server down.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc;

use retex_lsp::{BuildId, Input, Output, Server, uri};
use serde_json::Value;

enum Event {
    Input(Input),
    /// stdin closed.
    Closed,
}

/// Reads one framed message; `None` at the end of the input.
fn read_message(r: &mut impl BufRead) -> Option<Value> {
    loop {
        let mut len = None;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((k, v)) = line.split_once(':')
                && k.eq_ignore_ascii_case("content-length")
            {
                len = v.trim().parse::<usize>().ok();
            }
        }
        let Some(len) = len else {
            continue;
        };
        let mut body = vec![0; len];
        r.read_exact(&mut body).ok()?;
        match serde_json::from_slice(&body) {
            Ok(v) => return Some(v),
            // Not JSON: skipped (a parse error would need an id).
            Err(_) => continue,
        }
    }
}

fn write_message(w: &mut impl Write, m: &Value) {
    let body = m.to_string();
    let _ = write!(w, "Content-Length: {}\r\n\r\n{body}", body.len());
    let _ = w.flush();
}

/// The main file of `file`, when it does not say: a `.tex` file with
/// `\documentclass` in its directory or above (three levels), one that
/// inputs it first; else the file itself.
fn find_main(file: &Path) -> PathBuf {
    let mut dir = file.parent();
    for _ in 0..4 {
        let Some(d) = dir else {
            break;
        };
        let mut mains: Vec<(PathBuf, String)> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "tex"))
            .filter_map(|p| {
                let text = std::fs::read_to_string(&p).ok()?;
                text.contains("\\documentclass").then_some((p, text))
            })
            .collect();
        mains.sort();
        let named = |text: &str| {
            let rel = file.strip_prefix(d).unwrap_or(file).with_extension("");
            let rel = rel.to_string_lossy().replace('\\', "/");
            retex_lsp::lint::included_files(text)
                .iter()
                .any(|f| f.trim_start_matches("./").trim_end_matches(".tex") == rel)
        };
        if let Some((p, _)) = mains.iter().find(|(_, t)| named(t)).or(mains.first()) {
            return p.clone();
        }
        dir = d.parent();
    }
    file.to_path_buf()
}

/// Starts a build of `main`; its records come back as events.
fn start_build(id: BuildId, main: &Path, events: &mpsc::Sender<Event>) -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    let dir = main.parent().filter(|d| !d.as_os_str().is_empty())?;
    let mut child = Command::new(exe)
        .arg("--message-format=json")
        .arg("--symbols")
        .arg("--interaction=nonstopmode")
        .arg(main.file_name()?)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let events = events.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else {
                break;
            };
            // Lines that are not records (a document's Lua printing) are
            // skipped.
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && v.get("type").is_some()
            {
                let _ = events.send(Event::Input(Input::Records(id, vec![v])));
            }
        }
        let _ = events.send(Event::Input(Input::Finished(id)));
    });
    Some(child)
}

/// Runs the server until the client says `exit` or closes stdin.
pub fn run() -> ExitCode {
    let (tx, rx) = mpsc::channel();
    let reader = tx.clone();
    std::thread::spawn(move || {
        let mut stdin = BufReader::new(std::io::stdin().lock());
        while let Some(m) = read_message(&mut stdin) {
            if reader.send(Event::Input(Input::Message(m))).is_err() {
                return;
            }
        }
        let _ = reader.send(Event::Closed);
    });
    let mut server = Server::new();
    let mut builds: HashMap<BuildId, Child> = HashMap::new();
    let mut stdout = std::io::stdout().lock();
    let stop = |builds: &mut HashMap<BuildId, Child>| {
        for (_, mut c) in builds.drain() {
            let _ = c.kill();
            let _ = c.wait();
        }
    };
    while let Ok(event) = rx.recv() {
        let input = match event {
            Event::Input(i) => i,
            Event::Closed => break,
        };
        if let Input::Finished(id) = &input
            && let Some(mut c) = builds.remove(id)
        {
            let _ = c.wait();
        }
        let mut queue = server.handle(input);
        while !queue.is_empty() {
            for out in std::mem::take(&mut queue) {
                match out {
                    Output::Message(m) => write_message(&mut stdout, &m),
                    Output::Cancel(id) => {
                        if let Some(mut c) = builds.remove(&id) {
                            let _ = c.kill();
                            let _ = c.wait();
                        }
                    }
                    Output::Build { id, file, main } => {
                        let main = match main.as_deref().and_then(uri::to_path) {
                            Some(m) => PathBuf::from(m),
                            None => match uri::to_path(&file) {
                                Some(f) => find_main(Path::new(&f)),
                                None => continue,
                            },
                        };
                        let main_uri = uri::from_path(&main.to_string_lossy());
                        queue.extend(server.handle(Input::Started {
                            id,
                            main: main_uri,
                            dir: None,
                        }));
                        match start_build(id, &main, &tx) {
                            Some(c) => {
                                builds.insert(id, c);
                            }
                            None => queue.extend(server.handle(Input::Finished(id))),
                        }
                    }
                    Output::Exit(clean) => {
                        stop(&mut builds);
                        return if clean {
                            ExitCode::SUCCESS
                        } else {
                            ExitCode::from(1)
                        };
                    }
                }
            }
        }
    }
    stop(&mut builds);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing() {
        let input = b"Content-Length: 13\r\nContent-Type: x\r\n\r\n{\"a\":[1,2,3]}Content-Length: 2\r\n\r\n{}";
        let mut r = BufReader::new(&input[..]);
        assert_eq!(
            read_message(&mut r),
            Some(serde_json::json!({ "a": [1, 2, 3] }))
        );
        assert_eq!(read_message(&mut r), Some(serde_json::json!({})));
        assert_eq!(read_message(&mut r), None);
        let mut out = Vec::new();
        write_message(&mut out, &serde_json::json!({ "é": 1 }));
        assert_eq!(out, "Content-Length: 8\r\n\r\n{\"é\":1}".as_bytes());
    }
}
