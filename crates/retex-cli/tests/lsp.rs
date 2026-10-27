//! `retex lsp` driven by a scripted client: a document with a mistyped
//! command and a hint, its diagnostics after the build the server starts,
//! the fix as a code action, then shutdown and exit.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

fn send(w: &mut impl Write, m: &Value) {
    let body = m.to_string();
    write!(w, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    w.flush().unwrap();
}

fn read(r: &mut impl BufRead) -> Option<Value> {
    let mut len = 0;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

/// The URI of a path (ASCII paths only).
fn file_uri(p: &std::path::Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

#[test]
fn a_client_gets_diagnostics_and_fixes() {
    let work = std::env::temp_dir().join(format!("retex-lsp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let text = "\\documentclass{article}\n\\begin{document}\nSome \\textbff{bold} text.\n\n$$x$$\n\\end{document}\n";
    let main = work.join("main.tex");
    std::fs::write(&main, text).unwrap();
    let uri = file_uri(&main);

    let mut child = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["lsp", "--stdio"])
        .env("RETEX_NO_SNAPSHOT", "1")
        .current_dir(&work)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut r = BufReader::new(stdout);
        while let Some(m) = read(&mut r) {
            if tx.send(m).is_err() {
                return;
            }
        }
    });
    // The next message that `pick` accepts (others are skipped).
    let next = |pick: &dyn Fn(&Value) -> bool| -> Value {
        loop {
            let m = rx
                .recv_timeout(Duration::from_secs(120))
                .expect("no answer from the server");
            if pick(&m) {
                return m;
            }
        }
    };

    send(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "capabilities": {}, "rootUri": file_uri(&work) } }),
    );
    let init = next(&|m| m["id"] == 1);
    assert_eq!(
        init["result"]["capabilities"]["textDocumentSync"]["change"],
        2
    );
    send(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }),
    );
    send(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": { "textDocument": { "uri": uri, "languageId": "latex", "version": 1, "text": text } } }),
    );

    // At once: the hint about `$$`, from the text.
    let is_diags = |m: &Value| m["method"] == "textDocument/publishDiagnostics";
    let first = next(&is_diags);
    let diags = first["params"]["diagnostics"].as_array().unwrap();
    assert!(
        diags
            .iter()
            .any(|d| d["code"] == "hint" && d["range"]["start"]["line"] == 4),
        "{first}"
    );
    // After the build: the error too.
    let built = next(&|m| {
        is_diags(m)
            && m["params"]["diagnostics"]
                .as_array()
                .is_some_and(|d| d.iter().any(|d| d["severity"] == 1))
    });
    let error = built["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["severity"] == 1)
        .unwrap()
        .clone();
    assert_eq!(error["range"]["start"]["line"], 2, "{error}");
    assert!(
        error["message"].as_str().unwrap().contains("textbff"),
        "{error}"
    );

    send(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "textDocument/codeAction",
        "params": { "textDocument": { "uri": uri }, "range": error["range"],
                    "context": { "diagnostics": [error] } } }),
    );
    let actions = next(&|m| m["id"] == 2);
    let fix = actions["result"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "quickfix" && a["isPreferred"] == true)
        .unwrap_or_else(|| panic!("no fix: {actions}"))
        .clone();
    assert_eq!(
        fix["edit"]["changes"][&uri][0]["newText"], "\\textbf",
        "{fix}"
    );

    send(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "shutdown" }),
    );
    next(&|m| m["id"] == 3);
    send(&mut stdin, &json!({ "jsonrpc": "2.0", "method": "exit" }));
    let status = child.wait().unwrap();
    assert!(status.success());
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn the_symbols_record() {
    let work = std::env::temp_dir().join(format!("retex-symbols-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join("main.tex"),
        "\\documentclass{article}\n\\newcommand\\mycmd[2][x]{#1#2}\n\\begin{document}\n\
         \\section{Intro}\\label{sec:intro}\nSee~\\ref{sec:intro} and \\cite{knuth84}.\n\
         \\bibliographystyle{plain}\n\\bibliography{refs}\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(
        work.join("refs.bib"),
        "@book{knuth84,\n  author = {Knuth, Donald},\n  title = {The \\TeX book},\n  publisher = {AW},\n  year = 1984,\n}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--message-format=json", "--symbols", "main.tex"])
        .env("RETEX_NO_SNAPSHOT", "1")
        .current_dir(&work)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let records: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let s = records
        .iter()
        .find(|r| r["type"] == "symbols")
        .expect("a symbols record");
    let command = |name: &str| {
        s["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("no \\{name}"))
            .clone()
    };
    let mycmd = command("mycmd");
    assert_eq!(
        (mycmd["arguments"].as_str(), mycmd["line"].as_u64()),
        (Some("om"), Some(2))
    );
    assert_eq!(
        s["files"][mycmd["file"].as_u64().unwrap() as usize]["name"],
        "main.tex"
    );
    assert_eq!(command("section")["arguments"], "som");
    let textbf = command("textbf");
    assert_eq!(
        s["files"][textbf["file"].as_u64().unwrap() as usize]["package"],
        "LaTeX kernel"
    );
    assert!(
        s["environments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == "itemize")
    );
    assert_eq!(
        s["labels"][0],
        json!({ "name": "sec:intro", "number": "1", "page": "1", "title": "" })
    );
    assert_eq!(s["citations"][0]["key"], "knuth84");
    assert_eq!(s["bibliography"][0]["line"], 1);
    let places: Vec<(String, String, u64, u64)> = s["places"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["kind"].as_str().unwrap().to_owned(),
                p["name"].as_str().unwrap().to_owned(),
                p["line"].as_u64().unwrap(),
                p["column"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        places,
        [
            ("section".into(), "Intro".into(), 4, 10),
            ("label".into(), "sec:intro".into(), 4, 23),
            ("ref".into(), "sec:intro".into(), 5, 10),
            ("cite".into(), "knuth84".into(), 5, 31),
            ("bibliography".into(), "refs".into(), 7, 15),
        ]
    );
    // Before the end of the build.
    let at = |t: &str| records.iter().position(|r| r["type"] == t).unwrap();
    assert!(at("symbols") < at("finished"));
    let _ = std::fs::remove_dir_all(&work);
}
