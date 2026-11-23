//! `retex-fragments` (`retex::fragments`) around a build of its own, as a
//! web host does it with the WebAssembly module: the batch's document
//! written to a file, built with `--message-format=json`, and its results
//! read from the records and the log.

use std::process::Command;

use retex::fragments::{Batch, DiagnosticRef, Fragment, FragmentMode};

#[test]
fn results_from_the_records_of_a_build() {
    let dir = std::env::temp_dir().join(format!("retex-fragments-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let f = |id, source: &str, mode| Fragment {
        id,
        source: source.to_owned(),
        mode,
    };
    let batch = Batch::new(
        "\\documentclass{article}\n\\usepackage{amsmath}\n",
        &[
            f(1, "x^2", FragmentMode::InlineMath),
            f(2, "a +\n\\undefinedmacro b", FragmentMode::DisplayMath),
            f(3, "\\frac{a}{b", FragmentMode::InlineMath),
            f(4, "Some text.", FragmentMode::Text { width_pt: 80.0 }),
        ],
    );
    std::fs::write(dir.join(batch.file_name()), batch.text()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["--message-format=json", "--passes=1", batch.file_name()])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let records: Vec<serde_json::Value> = stdout
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let diagnostics: Vec<&serde_json::Value> = records
        .iter()
        .filter(|r| r["type"] == "diagnostic")
        .collect();
    let finished = records
        .iter()
        .find(|r| r["type"] == "finished")
        .unwrap_or_else(|| panic!("{stdout}"));
    let pages = finished["pages"].as_u64().unwrap_or(0) as u32;
    let log_path = dir.join(finished["log"].as_str().expect("log"));
    let log = std::fs::read_to_string(&log_path).expect("the log");
    let places: Vec<DiagnosticRef> = diagnostics
        .iter()
        .map(|d| {
            DiagnosticRef::new(
                d["file"].as_str(),
                d["line"].as_u64().map(|l| l as u32),
                d["severity"] == "error",
            )
        })
        .collect();
    let results = batch.results(&log, pages, &places);
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(pages, 4, "{stdout}");
    assert_eq!(results.len(), 4);
    assert_eq!(results[0].id, 1);
    assert_eq!(results[0].page, Some(0));
    // As in the worker's test: x^2 is 8.14 pt high and 10.2 pt wide.
    assert!((results[0].height_pt - 8.14).abs() < 0.05, "{results:?}");
    assert!((results[0].width_pt - 10.20).abs() < 0.05, "{results:?}");
    assert!(results[0].diagnostics.is_empty(), "{results:?}");
    // The undefined macro, on the second line of the second fragment.
    assert_eq!(results[1].page, None);
    let d = results[1].diagnostics[0];
    assert_eq!(d.line, 2, "{results:?}");
    let record = diagnostics[d.index];
    assert_eq!(record["severity"], "error");
    assert!(
        record["message"]
            .as_str()
            .is_some_and(|m| m.contains("undefinedmacro")),
        "{record}"
    );
    assert_eq!(results[2].page, None);
    assert!(results[2].refused.is_some());
    assert_eq!(results[3].page, Some(3));
    assert!((results[3].width_pt - 80.0).abs() < 0.01, "{results:?}");
}
