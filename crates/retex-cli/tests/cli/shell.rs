//! Shell escape modes: `status.shell_escape`, `os.execute` and `io.popen`.
//!
//! The expected values were observed with LuaTeX 1.22 (`luatex -ini`) on
//! the same input.

use std::process::Command;

/// Runs `retex -ini` with option `opt` (if any) on a file that reports the
/// shell escape behaviour in the log; returns the report lines.
fn run(tag: &str, opt: Option<&str>) -> Vec<String> {
    run_with(tag, opt, &[])
}

/// [`run`] with environment variables `env`.
fn run_with(tag: &str, opt: Option<&str>, env: &[(&str, &str)]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("retex-shell-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r#"\catcode`\{=1 \catcode`\}=2
\directlua{
local function show(l, ...) local t = table.pack(...) local s = {}
  for i = 1, t.n do s[i] = tostring(t[i]) end
  texio.write_nl("log", "SH " .. l .. " " .. t.n .. ":" .. table.concat(s, ","))
end
show("status", status.shell_escape)
show("execute()", os.execute())
show("execute ls", os.execute("ls"))
show("execute kpsewhich", os.execute("kpsewhich no-such-file-xyz.tex"))
show("execute injected", os.execute("kpsewhich no-such-file-xyz.tex; true"))
local f, e = io.popen("echo hi")
show("popen echo", f and "file" or e)
show("end")
}
\end
"#,
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.arg("-ini");
    if let Some(o) = opt {
        cmd.arg(o);
    }
    cmd.args(["-interaction=nonstopmode", "t.tex"])
        .envs(env.iter().copied())
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("t.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    log.lines()
        .filter_map(|l| l.strip_prefix("SH "))
        .map(str::to_owned)
        .collect()
}

#[test]
#[cfg(unix)] // Unix commands (ls, sh)
fn restricted_by_default() {
    assert_eq!(
        run("default", None),
        [
            "status 1:2",
            "execute() 1:2",
            "execute ls 2:nil,Command execution disabled via shell_escape='p'",
            "execute kpsewhich 1:256",
            // The words are quoted, so "; true" is passed to kpsewhich.
            "execute injected 1:512",
            "popen echo 1:specific command execution disabled",
            "end 0:)",
        ]
    );
}

#[test]
#[cfg(unix)] // Unix commands (ls, sh)
fn enabled() {
    assert_eq!(
        run("on", Some("-shell-escape")),
        [
            "status 1:1",
            "execute() 1:1",
            "execute ls 1:0",
            "execute kpsewhich 1:256",
            "execute injected 1:0",
            "popen echo 1:file",
            "end 0:)",
        ]
    );
}

#[test]
fn disabled() {
    assert_eq!(
        run("off", Some("-no-shell-escape")),
        [
            "status 1:0",
            "execute() 1:0",
            "execute ls 2:nil,All command execution disabled.",
            "execute kpsewhich 2:nil,All command execution disabled.",
            "execute injected 2:nil,All command execution disabled.",
            "popen echo 1:all command execution is disabled",
            "end 0:)",
        ]
    );
}

/// The first lines of [`run`]'s report: the mode and `os.execute()`.
fn mode(tag: &str, opt: Option<&str>, env: &[(&str, &str)]) -> Vec<String> {
    run_with(tag, opt, env).into_iter().take(2).collect()
}

#[test]
fn mode_from_the_environment() {
    // Observed with LuaTeX: `t`, `y`, `1` and words starting so enable,
    // `p` restricts, anything else disables; options win.
    for (value, m) in [("t", 1), ("yes", 1), ("1", 1), ("p", 2), ("P", 0), ("f", 0)] {
        let status = format!("status 1:{m}");
        let execute = format!("execute() 1:{m}");
        assert_eq!(
            mode(&format!("env-{value}"), None, &[("shell_escape", value)]),
            [status, execute],
            "shell_escape={value}"
        );
    }
    assert_eq!(
        mode(
            "env-opt",
            Some("-shell-restricted"),
            &[("shell_escape", "f")]
        ),
        ["status 1:2", "execute() 1:2"]
    );
}

#[cfg(unix)]
/// Runs `retex -ini` with option `opt` on a file that reads pipes
/// (`\openin1=|"cmd"`); returns the `PIPE` lines of the log.
fn run_pipes(tag: &str, opt: Option<&str>) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("retex-pipe-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.tex"), PIPE_TEST).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.arg("-ini");
    if let Some(o) = opt {
        cmd.arg(o);
    }
    cmd.args(["-interaction=nonstopmode", "t.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("t.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    log.lines()
        .filter_map(|l| l.strip_prefix("PIPE "))
        .map(str::to_owned)
        .collect()
}

#[cfg(unix)]
const PIPE_TEST: &str = r#"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\t#1{\openin1=#1
\ifeof1 \immediate\write-1{PIPE eof}\else
\read1 to\x \immediate\write-1{PIPE [\meaning\x]}\fi \closein1}
\t{|"kpsewhich -var-value=TEXMFDOTDIR"}
\t{"|kpsewhich -var-value=TEXMFDOTDIR"}
\t{|"echo hi"}
\end
"#;

#[test]
#[cfg(unix)] // Unix commands (ls, sh)
fn pipes_follow_the_shell_escape_mode() {
    assert_eq!(
        run_pipes("default", None),
        ["[macro:->. ]", "[macro:->. ]", "eof"]
    );
    assert_eq!(
        run_pipes("on", Some("-shell-escape")),
        ["[macro:->. ]", "[macro:->. ]", "[macro:->hi ]"]
    );
    assert_eq!(
        run_pipes("off", Some("-no-shell-escape")),
        ["eof", "eof", "eof"]
    );
}

#[test]
fn restricted_commands_with_single_quotes_are_refused() {
    // Observed: in restricted mode luatex refuses a command line with a
    // single quote anywhere; double quotes are fine.
    let dir = std::env::temp_dir().join(format!("retex-shell-{}-quote", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("q.tex"),
        r#"\catcode`\{=1 \catcode`\}=2
\directlua{
local a, b = os.execute([[kpsewhich 'article.cls']])
texio.write_nl("log", "SH execute " .. tostring(a) .. "," .. tostring(b))
local f, m = io.popen([[kpsewhich arti'cle.cls]])
texio.write_nl("log", "SH popen " .. tostring(f) .. "," .. tostring(m))
f = io.popen([[kpsewhich "article.cls"]])
texio.write_nl("log", "SH double " .. tostring(f ~= nil))
}
\end
"#,
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-ini",
            "-shell-restricted",
            "-interaction=nonstopmode",
            "q.tex",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("q.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let lines: Vec<&str> = log.lines().filter_map(|l| l.strip_prefix("SH ")).collect();
    assert_eq!(
        lines,
        [
            "execute nil,Quoting error in system command line.",
            "popen nil,bad command line quoting",
            "double true)",
        ]
    );
}

/// `os.spawn` runs a program without a shell (gregoriotex runs gregorio
/// so): its exit code, the restricted list in the default mode, and no
/// command injection. Observed with `luatex -ini` on the same input.
#[test]
#[cfg(unix)] // ls
fn spawn_runs_programs_without_a_shell() {
    let dir = std::env::temp_dir().join(format!("retex-shell-{}-spawn", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r#"\catcode`\{=1 \catcode`\}=2
\directlua{
local function show(l, ...) local t = table.pack(...) local s = {}
  for i = 1, t.n do s[i] = tostring(t[i]) end
  texio.write_nl("log", "SH " .. l .. " " .. t.n .. ":" .. table.concat(s, ","))
end
show("spawn table", os.spawn({"kpsewhich", "no-such-file-xyz.tex"}))
show("spawn string", os.spawn("kpsewhich 'no-such-file-xyz.tex'"))
show("spawn found", os.spawn({"kpsewhich", "plain.tex"}))
show("spawn ls", os.spawn({"ls"}))
show("spawn injected", os.spawn("kpsewhich x.tex; true"))
show("end")
}
\end
"#,
    )
    .unwrap();
    let report = |opt: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
        cmd.arg("-ini");
        if let Some(o) = opt {
            cmd.arg(o);
        }
        cmd.args(["-interaction=nonstopmode", "t.tex"])
            .current_dir(&dir)
            .output()
            .unwrap();
        let log = std::fs::read_to_string(dir.join("t.log")).unwrap_or_default();
        log.lines()
            .filter_map(|l| l.strip_prefix("SH "))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let mut want = vec![
        "spawn table 1:1",
        "spawn string 1:1",
        "spawn found 1:0",
        "spawn ls 2:nil,Command execution disabled via shell_escape='p'",
        "spawn injected 1:2",
        "end 0:)",
    ];
    assert_eq!(report(None), want);
    want[3] = "spawn ls 1:0";
    assert_eq!(report(Some("-shell-escape")), want);
    let _ = std::fs::remove_dir_all(&dir);
}

/// On Windows the commands run with cmd.exe: the variables retex sets
/// for them (`os.setenv`, TEXMF_OUTPUT_DIRECTORY) are set in its syntax,
/// os.type is "windows", and pyluatex's `start /B` gives the output of
/// the program it starts.
#[test]
#[cfg(windows)]
fn commands_run_with_cmd_exe() {
    let dir = std::env::temp_dir().join(format!("retex-shell-{}-cmd", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("out")).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r#"\catcode`\{=1 \catcode`\}=2
\directlua{
local function show(l, v) texio.write_nl("log", "SH " .. l .. " " .. tostring(v)) end
local function first(cmd)
  local f = io.popen(cmd, "r") local l = f and f:read("*l") if f then f:close() end return l
end
show("type", os.type)
show("dir", first("set TEXMF_OUTPUT_DIRECTORY"))
os.setenv("RETEX_T", "a & b")
show("setenv", first("set RETEX_T"))
show("start", first("start /B cmd /c echo 4242"))
show("status", os.execute("exit 3"))
show("end", "")
}
\end
"#,
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-ini",
            "-shell-escape",
            "-output-directory=out",
            "-interaction=nonstopmode",
            "t.tex",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("out/t.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let lines: Vec<&str> = log.lines().filter_map(|l| l.strip_prefix("SH ")).collect();
    assert_eq!(
        lines,
        [
            "type windows",
            "dir TEXMF_OUTPUT_DIRECTORY=out",
            "setenv RETEX_T=a & b",
            "start 4242",
            "status 768",
            "end )",
        ]
    );
}
