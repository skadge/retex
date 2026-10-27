//! The server for hosts that are not written in Rust (the browser editor's
//! LSP worker, `web/lsp-worker.js`, through `retex-lsp-wasm`): inputs and
//! outputs as JSON.
//!
//! An input is one of
//!
//! * `{"message": m}`: an LSP message from the client;
//! * `{"started": {"id": n, "main": uri, "dir": uri}}`: a build has
//!   started (`dir`, optional: the directory its paths are relative to);
//! * `{"output": {"id": n, "text": t}}`: what a build wrote, its records
//!   among its lines (`--message-format=json`);
//! * `{"finished": n}`: the build has ended.
//!
//! The outputs are a list of `{"message": m}`, `{"build": {"id": n,
//! "file": uri, "main": uri or null}}`, `{"cancel": n}` and `{"exit":
//! clean}`.

use serde_json::{Value, json};

use crate::{Input, Output, Server};

/// The records among the lines of a build's output.
pub fn records(text: &str) -> Vec<Value> {
    text.lines()
        .filter(|l| l.starts_with('{'))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.get("type").is_some())
        .collect()
}

/// The input that `v` writes, if it is one.
pub fn input(v: &Value) -> Option<Input> {
    if let Some(m) = v.get("message") {
        return Some(Input::Message(m.clone()));
    }
    if let Some(s) = v.get("started") {
        return Some(Input::Started {
            id: s.get("id")?.as_u64()?,
            main: s.get("main")?.as_str()?.to_owned(),
            dir: s.get("dir").and_then(Value::as_str).map(str::to_owned),
        });
    }
    if let Some(o) = v.get("output") {
        let id = o.get("id")?.as_u64()?;
        return Some(Input::Records(id, records(o.get("text")?.as_str()?)));
    }
    Some(Input::Finished(v.get("finished")?.as_u64()?))
}

/// An output as JSON.
pub fn output(o: Output) -> Value {
    match o {
        Output::Message(m) => json!({ "message": m }),
        Output::Build { id, file, main } => {
            json!({ "build": { "id": id, "file": file, "main": main } })
        }
        Output::Cancel(id) => json!({ "cancel": id }),
        Output::Exit(clean) => json!({ "exit": clean }),
    }
}

/// Handles one input written as JSON; returns the outputs, as JSON. Text
/// that is not an input gives no outputs.
pub fn handle_json(server: &mut Server, text: &str) -> String {
    let outputs = serde_json::from_str::<Value>(text)
        .ok()
        .as_ref()
        .and_then(input)
        .map(|i| server.handle(i))
        .unwrap_or_default();
    Value::Array(outputs.into_iter().map(output).collect()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_in_json() {
        let mut s = Server::new();
        let call = |s: &mut Server, v: Value| -> Value {
            serde_json::from_str(&handle_json(s, &v.to_string())).unwrap()
        };
        call(
            &mut s,
            json!({ "message": { "jsonrpc": "2.0", "id": 1, "method": "initialize",
                                 "params": { "capabilities": {} } } }),
        );
        let text = "\\documentclass{article}\n\\begin{document}\n\\textbff{x}\n\\end{document}\n";
        let out = call(
            &mut s,
            json!({ "message": { "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": { "uri": "file:///sub/main.tex", "version": 1, "text": text } } } }),
        );
        let build = &out.as_array().unwrap().last().unwrap()["build"];
        assert_eq!(build["main"], "file:///sub/main.tex");
        let id = build["id"].as_u64().unwrap();
        // Built from `/`: the paths are relative to it.
        call(
            &mut s,
            json!({ "started": { "id": id, "main": "file:///sub/main.tex", "dir": "file:///" } }),
        );
        let output = "This is retex\n{\"type\":\"diagnostic\",\"severity\":\"error\",\
            \"message\":\"undefined command \\\\textbff\",\"file\":\"sub/main.tex\",\"line\":3,\
            \"column\":1,\"end_column\":9,\"source\":\"\\\\textbff{x}\",\"help\":[\"did you mean \\\\textbf?\"],\
            \"fixes\":[{\"column\":1,\"end_column\":9,\"replacement\":\"\\\\textbf\"}]}\n\
            {\"type\":\"diagnostic\",\"severity\":\"note\",\"message\":\"hello\"}\n";
        assert!(
            call(&mut s, json!({ "output": { "id": id, "text": output } }))
                .as_array()
                .unwrap()
                .is_empty()
        );
        let out = call(&mut s, json!({ "finished": id }));
        let p = &out[0]["message"]["params"];
        assert_eq!(p["uri"], "file:///sub/main.tex");
        let d = p["diagnostics"].as_array().unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[0]["data"]["kind"], "error");
        assert_eq!(d[0]["data"]["message"], "undefined command \\textbff");
        assert_eq!(d[0]["data"]["fixes"][0]["newText"], "\\textbf");
        assert_eq!(d[0]["data"]["placed"], true);
        // A note without a place: the main file's first line.
        assert_eq!(
            (
                &d[1]["data"]["kind"],
                &d[1]["data"]["placed"],
                &d[1]["severity"]
            ),
            (&json!("note"), &json!(false), &json!(4))
        );
        assert_eq!(handle_json(&mut s, "not json"), "[]");
    }
}
