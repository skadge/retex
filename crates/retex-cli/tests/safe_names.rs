//! `openout_any` and `openin_any`: which files `\openout`, `\openin`,
//! `\input`, `io.open` and `kpse.*_name_ok` may open.
//!
//! The expected behaviour was observed with LuaTeX 1.22 (TeX Live 2025)
//! on the same input.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    dir: PathBuf,
    log: String,
    stderr: String,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Runs `retex -ini` on `body` with the environment variables `env`.
fn run(tag: &str, body: &str, env: &[(&str, &str)]) -> Run {
    let dir = std::env::temp_dir().join(format!("retex-safe-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("job")).unwrap();
    let job = dir.join("job");
    std::fs::write(
        job.join("t.tex"),
        format!("\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\#=6\n{body}\n\\end\n"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .envs(env.iter().copied())
        .current_dir(&job)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(job.join("t.log")).unwrap_or_default();
    Run {
        dir,
        log,
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// The reports `OUT ...` of the log, each up to the end of its line (but
/// for the parenthesis that closes the file).
fn lines(log: &str) -> Vec<&str> {
    log.lines()
        .filter_map(|l| l.split_once("OUT ").map(|(_, r)| r.trim_end_matches(')')))
        .collect()
}

#[test]
fn paranoid_openout_refuses_parent_directories() {
    let r = run(
        "up",
        r"\immediate\openout1=../up \immediate\write1{x}\immediate\closeout1",
        &[],
    );
    assert!(
        r.stderr
            .contains(": Not writing to ../up.tex (openout_any = p; no extended check).\n"),
        "{}",
        r.stderr
    );
    assert!(
        r.log.contains("! I can't write on file `../up.tex'."),
        "{}",
        r.log
    );
    assert!(r.log.contains("Please type another output file name"));
    assert!(!r.log.contains("Press Enter"));
    assert!(!r.dir.join("up.tex").exists());
}

#[test]
fn any_allows_dotted_names() {
    let r = run(
        "any",
        r"\immediate\openout1=.dot.txt \immediate\write1{x}\immediate\closeout1",
        &[("openout_any", "a")],
    );
    assert!(r.dir.join("job/.dot.txt").exists(), "{}", r.log);
}

#[test]
fn restricted_openout_refuses_dotted_names_only() {
    let r = run(
        "restricted",
        r"\immediate\openout1=../up.txt \immediate\write1{x}\immediate\closeout1
\immediate\openout2=.dot.txt",
        &[("openout_any", "r")],
    );
    assert!(r.dir.join("up.txt").exists(), "{}", r.log);
    assert!(
        r.stderr
            .contains("Not writing to .dot.txt (openout_any = r;")
    );
    assert!(!r.dir.join("job/.dot.txt").exists());
}

#[test]
fn paranoid_openin_and_input() {
    let r = run(
        "openin",
        r"\openin5=/etc/hostname \ifeof5 \message{OUT eof}\else \message{OUT open}\fi
\input /etc/hostname",
        &[("openin_any", "p")],
    );
    assert_eq!(lines(&r.log), ["eof"]);
    assert!(
        r.stderr
            .contains("Not reading from /etc/hostname (openin_any = p; no extended check)."),
        "{}",
        r.stderr
    );
    assert!(r.log.contains("! I can't find file `/etc/hostname'."));
}

#[test]
fn lua_checks() {
    let r = run(
        "lua",
        r#"\directlua{
local function show(s, v) texio.write_nl("log", "OUT " .. s .. " " .. tostring(v)) end
show("out ../x", kpse.out_name_ok("../x"))
show("out x", kpse.out_name_ok("x"))
show("outx var", kpse.out_name_ok_silent_extended(kpse.var_value("TEXMFVAR") .. "/x"))
show("out var", kpse.out_name_ok_silent_extended("/tmp/x"))
show("in /tmp/x", kpse.in_name_ok("/tmp/x"))
show("inx /tmp/x", kpse.in_name_ok_silent_extended("/tmp/x"))
local f, e = io.open("../io.txt", "w")
show("io.open ../io.txt", tostring(f) .. " " .. tostring(e))
f, e = io.open("missing.txt")
show("io.open missing.txt", tostring(f) .. " " .. tostring(e))
show("lines", table.concat({tostring(pcall(io.lines, ".x"))}, " "))
}"#,
        &[("openin_any", "r"), ("openout_any", "p")],
    );
    assert_eq!(
        lines(&r.log),
        [
            "out ../x false",
            "out x true",
            "outx var true",
            "out var false",
            "in /tmp/x true",
            "inx /tmp/x true",
            "io.open ../io.txt nil nil",
            "io.open missing.txt nil nil",
            "lines false",
        ]
    );
    assert!(!Path::new(&r.dir).join("io.txt").exists());
}
