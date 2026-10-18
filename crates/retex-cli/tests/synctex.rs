//! SyncTeX files compared with LuaTeX 1.22's.
//!
//! `tests/data/synctex.tex` (with `synctex-in.tex`) records most kinds of
//! nodes: glyph runs, glue, rules, math, kerns, empty and shifted boxes,
//! leaders, Lua output and `\scantokens` text, a second input file, a box
//! resource, and a page shipped with `\synctex=0`. `synctex.expected` is
//! the file `luatex -ini -synctex=-1` writes for it, with the directory of
//! the document replaced by `DIR`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("retex-synctex-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A directory with the test document.
fn with_document(name: &str) -> PathBuf {
    let d = dir(name);
    for f in ["synctex.tex", "synctex-in.tex"] {
        std::fs::copy(data(f), d.join(f)).unwrap();
    }
    d
}

fn run(program: &str, dir: &Path, args: &[&str]) -> Output {
    Command::new(program)
        .args(args)
        .env("RETEX_NO_SNAPSHOT", "1")
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

fn retex(dir: &Path, args: &[&str]) -> Output {
    run(env!("CARGO_BIN_EXE_retex"), dir, args)
}

/// The file's content with `dir` replaced by `DIR`, and the `!` byte
/// offsets recomputed for the new names.
fn normalized(file: &Path, dir: &Path) -> String {
    let mut data = Vec::new();
    let mut f = std::fs::File::open(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    if file.extension().is_some_and(|e| e == "gz") {
        flate2::read::GzDecoder::new(f)
            .read_to_end(&mut data)
            .unwrap();
    } else {
        f.read_to_end(&mut data).unwrap();
    }
    let text = String::from_utf8(data)
        .unwrap()
        .replace(&dir.display().to_string(), "DIR");
    let (mut out, mut last) = (String::new(), 0);
    for line in text.split_inclusive('\n') {
        if line.starts_with('!') {
            let at = out.len();
            out.push_str(&format!("!{}\n", at - last));
            last = at;
        } else {
            out.push_str(line);
        }
    }
    out
}

#[test]
fn records_match_luatex() {
    let d = with_document("records");
    let out = retex(
        &d,
        &[
            "--compat=lualatex",
            "-ini",
            "-synctex=-1",
            "-interaction=nonstopmode",
            "synctex.tex",
        ],
    );
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(
        term.contains("\nSyncTeX written on synctex.synctex.\n"),
        "{term}"
    );
    let log = std::fs::read_to_string(d.join("synctex.log")).unwrap();
    assert!(!log.contains("SyncTeX"), "the log does not name the file");
    let expected = std::fs::read_to_string(data("synctex.expected")).unwrap();
    assert_eq!(normalized(&d.join("synctex.synctex"), &d), expected);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn compressed_unless_the_option_is_negative() {
    let d = with_document("gz");
    // \synctex set in the document; the file is compressed and the
    // uncompressed one of an earlier run is removed.
    std::fs::write(d.join("synctex.synctex"), "stale").unwrap();
    let doc = std::fs::read_to_string(d.join("synctex.tex")).unwrap();
    let doc = doc.replacen("\n%", "\n\\synctex=1\n%", 1);
    std::fs::write(d.join("synctex.tex"), doc).unwrap();
    retex(&d, &["-ini", "-interaction=nonstopmode", "synctex.tex"]);
    assert!(!d.join("synctex.synctex").exists());
    let expected = std::fs::read_to_string(data("synctex.expected")).unwrap();
    let got = normalized(&d.join("synctex.synctex.gz"), &d);
    // The same records, one line further down in the document.
    assert_eq!(got.lines().count(), expected.lines().count());
    assert!(got.contains("[1,28:0,0:") && got.ends_with("Post scriptum:\n"));
    // -synctex=0 forbids SyncTeX, and a stale file goes.
    retex(
        &d,
        &[
            "-ini",
            "-synctex=0",
            "-interaction=nonstopmode",
            "synctex.tex",
        ],
    );
    assert!(!d.join("synctex.synctex.gz").exists());
    assert!(d.join("synctex.pdf").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn next_to_the_pdf_from_the_last_pass() {
    // A format with LaTeX's hook point, \document, so that later passes
    // resume from a snapshot; the auxiliary files go under .retex/.
    let d = dir("passes");
    std::fs::write(
        d.join("snap.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
         \\directlua{tex.enableprimitives('', tex.extraprimitives())}\n\
         \\outputmode=1 \\def\\document{}\n\\dump\n",
    )
    .unwrap();
    let st = retex(&d, &["-ini", "-interaction=nonstopmode", "snap.ini"]);
    assert!(st.status.success() || d.join("snap.fmt").exists());
    // The page shows the pass number, so that each pass writes a
    // different file; the document converges at pass 3.
    std::fs::write(
        d.join("doc.tex"),
        "\\font\\x=cmr10 \\x\n\\document\n\
         \\immediate\\openin1=test.aux\n\
         \\ifeof1 \\count1=0 \\else \\read1 to \\x \\count1=\\x \\closein1 \\fi\n\
         \\ifnum\\count1<3 \\advance\\count1 1 \\fi\n\
         \\immediate\\openout2=test.aux \\immediate\\write2{\\the\\count1}\\immediate\\closeout2\n\
         \\shipout\\hbox{pass \\the\\count1}\n\
         \\shipout\\hbox to \\count1 pt{}\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-fmt=snap", "-synctex=1", "doc.tex"])
        .env("RETEX_CACHE", &d)
        .current_dir(&d)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("resumes from the snapshot") || err.contains("rerunning"));
    assert!(d.join("doc.pdf").exists(), "stderr:\n{err}");
    let got = normalized(&d.join("doc.synctex.gz"), &d);
    // The last page's empty box is as wide as the last pass's count.
    assert!(got.contains(":196608,0,0\n"), "{got}");
    assert!(got.starts_with("SyncTeX Version:1\nInput:1:DIR/./doc.tex\n"));
    let _ = std::fs::remove_dir_all(&d);
}

/// Writes `synctex.expected` from LuaTeX's file (run with `cargo test --
/// --ignored`; needs `luatex`).
#[test]
#[ignore]
fn regenerate_expected_synctex() {
    let d = with_document("gen");
    run(
        "luatex",
        &d,
        &[
            "-ini",
            "-synctex=-1",
            "-interaction=nonstopmode",
            "synctex.tex",
        ],
    );
    std::fs::write(
        data("synctex.expected"),
        normalized(&d.join("synctex.synctex"), &d),
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(&d);
}
