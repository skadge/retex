//! The [`Progress`] of a library build, from the records of the program
//! (`--message-format=json`).

use std::path::PathBuf;

use crate::embed::Progress;

/// Whether `pdf` is a whole PDF file: its header and its end marker are
/// there (the next pass may be writing the file already).
fn complete_pdf(pdf: &[u8]) -> bool {
    pdf.starts_with(b"%PDF-") && pdf.trim_ascii_end().ends_with(b"%%EOF")
}

/// Turns the `progress` records of a build into [`Progress`] values. A
/// record of a new pass starts it (its `note` is why it runs); a new
/// `note` within a pass is a step between passes (`running biber`).
#[derive(Default)]
pub(crate) struct ProgressState {
    /// The pass of the last record.
    pass: u32,
    /// The note of the last record.
    note: Option<String>,
    /// The build's output directory, where its drafts are.
    out_dir: PathBuf,
}

impl ProgressState {
    /// The state of a build whose output directory is `out_dir`.
    pub(crate) fn new(out_dir: PathBuf) -> ProgressState {
        ProgressState {
            out_dir,
            ..ProgressState::default()
        }
    }

    pub(crate) fn progress(&mut self, line: &str) -> Vec<Progress> {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            return Vec::new();
        };
        if v["type"].as_str() == Some("draft") {
            let pass = v["pass"].as_u64().unwrap_or(1) as u32;
            return v["output"]
                .as_str()
                .and_then(|name| std::fs::read(self.out_dir.join(name)).ok())
                .filter(|pdf| complete_pdf(pdf))
                .map(|pdf| Progress::Draft { pass, pdf })
                .into_iter()
                .collect();
        }
        if v["type"].as_str() != Some("progress") {
            return Vec::new();
        }
        let num = |k: &str| v[k].as_u64().map(|n| n as u32);
        let text = |k: &str| v[k].as_str().map(str::to_owned);
        let pass = num("pass").unwrap_or(1);
        let note = text("note");
        if pass != self.pass {
            self.pass = pass;
            self.note.clone_from(&note);
            return vec![Progress::Pass {
                n: pass,
                reason: note,
            }];
        }
        if note.is_some() && note != self.note {
            self.note.clone_from(&note);
            return note
                .map(|what| Progress::Step { what })
                .into_iter()
                .collect();
        }
        vec![match text("file") {
            Some(name) => Progress::File { name },
            None => Progress::Pages {
                shipped: num("pages").unwrap_or(0),
                expected: num("expected"),
            },
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::{Progress, ProgressState};

    /// A draft is given when its file is whole, not while the next pass
    /// writes it.
    #[test]
    fn drafts_are_complete() {
        let dir = std::env::temp_dir().join(format!("retex-drafts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = ProgressState::new(dir.clone());
        let whole = "%PDF-1.7\n1 0 obj\n<<>>\nendobj\nstartxref\n9\n%%EOF\n";
        for (content, given) in [
            (whole, true),
            ("", false),
            (&whole[..30], false),
            (&whole[9..], false),
        ] {
            std::fs::write(dir.join("a.pdf"), content).unwrap();
            let got = state.progress(r#"{"type":"draft","pass":1,"output":"a.pdf"}"#);
            match &got[..] {
                [Progress::Draft { pass: 1, pdf }] => assert!(given && pdf == content.as_bytes()),
                [] => assert!(!given, "{content}"),
                _ => panic!("{} records", got.len()),
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
