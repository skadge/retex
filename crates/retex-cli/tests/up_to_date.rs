//! A document whose files have not changed since its last good build is
//! not built again, except with `--force`.

use std::path::{Path, PathBuf};
use std::process::Command;

mod common;

struct Doc(PathBuf);

impl Doc {
    /// A directory with a small format and `doc.tex`, which reads a TeX
    /// file, and a file each with Lua's `io.open` and `dofile`.
    fn new(name: &str) -> Doc {
        let dir = std::env::temp_dir().join(format!("retex-utd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = Doc(dir);
        d.write(
            "mini.ini",
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n\
             \\directlua{tex.enableprimitives('',{'outputmode'})}\n\\dump\n",
        );
        d.run(&["-ini", "-interaction=nonstopmode", "mini.ini"]);
        assert!(d.0.join("mini.fmt").exists());
        d.write("part.tex", "\\vrule width 9pt height 9pt\n");
        d.write("data.csv", "1\n");
        d.write("code.lua", "x = 1\n");
        d.write(
            "doc.tex",
            "\\outputmode=1 \\directlua{local f = io.open('data.csv') f:close() \
             dofile('code.lua') texio.write_nl('Some text')}\n\
             \\shipout\\vbox{\\input part }\n\\csname end\\endcsname\n",
        );
        d
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    fn run(&self, args: &[&str]) -> (bool, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
        cmd.args(args)
            .env("RETEX_CACHE", &self.0)
            .current_dir(&self.0)
            .stdin(std::process::Stdio::null());
        common::tl_env(&mut cmd);
        let out = cmd.output().unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned(),
        )
    }

    /// Whether `retex args` builds; it succeeds in any case.
    fn builds(&self, args: &[&str]) -> bool {
        let (ok, text) = self.run(&[&["-fmt=mini", "-interaction=nonstopmode"], args].concat());
        assert!(ok, "{text}");
        let current = text.contains("doc.pdf is up to date");
        assert!(current != text.contains("wrote doc.pdf"), "{text}");
        !current
    }
}

impl Drop for Doc {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn touch(p: &Path) {
    let f = std::fs::File::options().append(true).open(p).unwrap();
    f.set_modified(std::time::SystemTime::now()).unwrap();
}

#[test]
fn an_unchanged_document_is_not_built() {
    let d = Doc::new("inputs");
    assert!(d.builds(&["doc.tex"]));
    assert!(!d.builds(&["doc.tex"]));
    assert!(d.builds(&["--force", "doc.tex"]));
    assert!(!d.builds(&["doc.tex"]));
    for (file, text) in [
        ("part.tex", "\\vrule width 8pt height 9pt\n"),
        ("data.csv", "2\n"),
        ("code.lua", "x = 2\n"),
    ] {
        // Another time, the same content.
        touch(&d.0.join(file));
        assert!(!d.builds(&["doc.tex"]), "{file}");
        // The same length and another content.
        d.write(file, text);
        assert!(d.builds(&["doc.tex"]), "{file}");
        assert!(!d.builds(&["doc.tex"]), "{file}");
    }
}

#[test]
fn the_output_and_the_options_count() {
    let d = Doc::new("output");
    assert!(d.builds(&["doc.tex"]));
    std::fs::remove_file(d.0.join("doc.pdf")).unwrap();
    assert!(d.builds(&["doc.tex"]));
    d.write("doc.pdf", "not retex's");
    assert!(d.builds(&["doc.tex"]));
    assert!(d.builds(&["--max-expansions=1000000", "doc.tex"]));
    assert!(d.builds(&["doc.tex"]));
    // How messages are shown is not part of the build.
    assert!(!d.builds(&["--color=never", "doc.tex"]));
    // The record is in the output directory, but never beside the sources.
    std::fs::create_dir(d.0.join("out")).unwrap();
    assert!(d.builds(&["-output-directory=out", "doc.tex"]));
    assert!(!d.builds(&["-output-directory=out", "doc.tex"]));
    assert!(d.0.join("out/doc.retex").exists());
    for option in ["-output-directory=.", "--no-aux-dir"] {
        assert!(d.builds(&[option, "doc.tex"]), "{option}");
        assert!(d.builds(&[option, "doc.tex"]), "{option}");
    }
    assert!(!d.0.join("doc.retex").exists());
}

#[test]
fn json_says_that_nothing_was_built() {
    let d = Doc::new("json");
    let args = ["-fmt=mini", "--message-format=json", "doc.tex"];
    let (_, first) = d.run(&args);
    assert!(!first.contains("up_to_date"), "{first}");
    let (ok, text) = d.run(&args);
    let last = text.lines().last().unwrap_or_default();
    assert!(
        ok && last.contains("\"status\":\"ok\"")
            && last.contains("\"passes\":0")
            && last.contains("\"up_to_date\":true"),
        "{text}"
    );
}

#[test]
fn errors_and_compat_always_build() {
    let d = Doc::new("errors");
    let compat = ["--compat=lualatex", "-fmt=mini", "doc.tex"];
    for _ in 0..2 {
        assert!(!d.run(&compat).1.contains("up to date"));
    }
    d.write("part.tex", "\\undefinedcommand\\vrule width 9pt\n");
    for _ in 0..2 {
        let (ok, text) = d.run(&["-fmt=mini", "-interaction=nonstopmode", "doc.tex"]);
        assert!(!ok && text.contains("undefinedcommand"), "{text}");
    }
}
