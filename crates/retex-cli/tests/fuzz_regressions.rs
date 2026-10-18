//! Inputs found by fuzzing (`crates/retex-fuzz`) that crashed or hung
//! retex: each must now run to its end without a panic, a signal or a
//! timeout. Errors are fine. Inputs run in ini mode, those whose first
//! line is `% format: latex` with the LaTeX format.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The time limit of one input (LuaTeX finishes each in well under a
/// second).
const LIMIT: Duration = Duration::from_secs(20);

#[test]
fn fuzz_inputs_do_not_crash() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/fuzz");
    let mut inputs: Vec<_> = std::fs::read_dir(&data)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "tex"))
        .collect();
    inputs.sort();
    assert!(!inputs.is_empty());
    let mut failures = Vec::new();
    for input in &inputs {
        let name = input.file_stem().unwrap().to_string_lossy().into_owned();
        let dir = std::env::temp_dir().join(format!("retex-fuzzreg-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(input, dir.join("fuzz.tex")).unwrap();
        // Inputs from `retex-fuzz latex` use the LaTeX format.
        let latex = std::fs::read(input)
            .unwrap()
            .starts_with(b"% format: latex");
        let ini: &[&str] = if latex { &[] } else { &["-ini"] };
        let mut child = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(ini)
            .args(["-interaction=batchmode", "fuzz.tex"])
            .env("RETEX_NO_SNAPSHOT", "1")
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let start = Instant::now();
        let status = loop {
            if let Some(st) = child.try_wait().unwrap() {
                break Some(st);
            }
            if start.elapsed() > LIMIT {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let stderr = {
            use std::io::Read;
            let mut s = String::new();
            if let Some(mut e) = child.stderr.take() {
                let _ = e.read_to_string(&mut s);
            }
            s
        };
        match status {
            None => failures.push(format!("{name}: no end after {LIMIT:?}")),
            Some(st)
                if st.code().is_none() || st.code() == Some(101) || stderr.contains("panicked") =>
            {
                failures.push(format!("{name}: {st}\n{stderr}"));
            }
            Some(_) => {}
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
