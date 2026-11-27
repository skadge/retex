//! Expansions that never end (`retex_engine::loops`): a macro that
//! expands to itself is an error, and a long run of macro expansions
//! without progress stops the pass. TeX loops forever on both.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A directory of the test's own.
fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("retex-loops-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs retex with `args` in `dir`, killed after `limit` (a hang fails
/// the test instead of stopping the test run). Returns the terminal
/// output and whether the run succeeded.
fn run(dir: &Path, args: &[&str], limit: Duration) -> (String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(args)
        .current_dir(dir)
        .env("RETEX_CACHE", dir.join("cache"))
        .env_remove("RETEX_MAX_EXPANSIONS")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("retex {args:?} did not end within {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (text, out.status.success())
}

/// Runs IniTeX on `body` (after the catcodes of braces and `#`, with
/// e-TeX's primitives) and
/// returns the log.
fn ini(name: &str, body: &str, extra: &[&str]) -> String {
    let d = dir(name);
    std::fs::write(
        d.join("t.tex"),
        format!(
            "\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\#=6\n\
             \\directlua{{tex.enableprimitives('', tex.extraprimitives('etex'))}}\n\
             {body}\n\\end\n"
        ),
    )
    .unwrap();
    let mut args = vec!["-ini", "-interaction=nonstopmode"];
    args.extend_from_slice(extra);
    args.push("t.tex");
    let (term, _) = run(&d, &args, Duration::from_secs(120));
    let log = std::fs::read_to_string(d.join("t.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    assert!(!log.is_empty(), "no log; terminal:\n{term}");
    log
}

#[test]
fn a_macro_that_expands_to_itself_is_an_error() {
    let log = ini("self", "\\def\\a{\\a}\\a\\message{[after]}", &[]);
    assert!(log.contains("! Macro \\a expands to itself."), "{log}");
    assert!(
        log.contains("The replacement text of \\a is \\a alone"),
        "{log}"
    );
    // The macro is ignored and the run goes on.
    assert!(log.contains("[after]"), "{log}");
}

#[test]
fn a_cycle_of_macros_is_an_error() {
    let log = ini(
        "cycle",
        "\\def\\a{\\b}\\def\\b{\\c}\\def\\c{\\a}\\a\\message{[after]}",
        &[],
    );
    assert!(
        log.contains("! Macro \\a expands to itself through \\b, \\c."),
        "{log}"
    );
    assert!(log.contains("[after]"), "{log}");
}

#[test]
fn a_self_expanding_macro_in_a_token_list_names_the_list() {
    let log = ini(
        "everypar",
        "\\def\\a{\\a}\\everypar{\\a}\\font\\f=cmr10 \\f \\indent x\\par",
        &[],
    );
    assert!(log.contains("! Macro \\a expands to itself."), "{log}");
    assert!(log.contains("It was read from \\everypar."), "{log}");
}

#[test]
fn single_expansions_and_comparisons_are_not_loops() {
    let log = ini(
        "once",
        // `\expandafter` expands once, `\ifx` and `\meaning` do not
        // expand, an `\edef` stops at a `\protected` macro.
        "\\def\\a{\\a}\
         \\expandafter\\def\\expandafter\\x\\expandafter{\\a}\
         \\ifx\\x\\a \\message{[same]}\\fi\
         \\message{[\\meaning\\a]}\
         \\def\\p{\\q}\\protected\\def\\q{\\p}\\edef\\y{\\p}\\message{[\\meaning\\y]}",
        &[],
    );
    assert!(!log.contains("expands to itself"), "{log}");
    assert!(log.contains("[same]"), "{log}");
    assert!(log.contains("[macro:->\\a ]"), "{log}");
    assert!(log.contains("[macro:->\\q ]"), "{log}");
}

#[test]
fn expansion_without_progress_stops_the_pass() {
    let log = ini(
        "watchdog",
        "\\def\\a{\\b\\a}\\def\\b{}\\a",
        &["--max-expansions=200000"],
    );
    assert!(
        log.contains("! Expansion loop (no command in 200000 macro expansions)."),
        "{log}"
    );
    assert!(log.contains("\\b (50%), \\a (50%)"), "{log}");
    assert!(log.contains("--max-expansions=N"), "{log}");
}

/// In the default mode, the build ends with the pass that loops (the
/// next would only loop again), and the diagnostic names the macros.
#[test]
fn an_expansion_loop_ends_the_build() {
    let d = dir("build");
    std::fs::write(
        d.join("doc.tex"),
        "\\documentclass{article}\n\\def\\a{\\b\\a}\\def\\b{}\n\
         \\begin{document}\nHello.\\label{x}\\a\n\\end{document}\n",
    )
    .unwrap();
    let (term, ok) = run(
        &d,
        &["--max-expansions=1000000", "doc.tex"],
        Duration::from_secs(300),
    );
    let _ = std::fs::remove_dir_all(&d);
    assert!(!ok, "{term}");
    assert!(
        term.contains("error: Expansion loop (no command in 1000000 macro expansions)"),
        "{term}"
    );
    assert!(term.contains("\\b (50%), \\a (50%)"), "{term}");
    assert!(term.contains("1 pass"), "{term}");
}

#[test]
fn a_loop_that_executes_commands_is_progress() {
    // 300000 iterations of a loop, each of a few macro expansions and an
    // assignment: far more expansions than the limit, with progress.
    let log = ini(
        "progress",
        "\\countdef\\n=1 \\n=0\
         \\def\\step{\\advance\\n 1 \\ifnum\\n<300000 \\expandafter\\step\\fi}\\step\
         \\message{[\\the\\n]}",
        &["--max-expansions=100000"],
    );
    assert!(!log.contains("Expansion loop"), "{log}");
    assert!(log.contains("[300000]"), "{log}");
}

#[test]
fn no_limit_with_zero() {
    // An expansion-only stretch longer than a small limit, which a limit
    // of 0 lets through.
    let body = "\\def\\first#1{#1}\\def\\gobble#1{}\
                \\def\\a#1{\\ifnum#1>0 \\expandafter\\first\\else\\expandafter\\gobble\\fi\
                {\\expandafter\\a\\expandafter{\\the\\numexpr#1-1}}}\
                \\edef\\x{\\a{50000}}\\message{[done]}";
    let log = ini("nolimit", body, &["--max-expansions=0"]);
    assert!(log.contains("[done]"), "{log}");
    let log = ini("limit", body, &["--max-expansions=10000"]);
    assert!(log.contains("! Expansion loop"), "{log}");
}

#[test]
fn an_expl3_variable_holding_no_value() {
    // A LaTeX document: \q_no_value from a failed \file_get:nnN, used as
    // text, is an error that names the variable; compared, it is not.
    let d = dir("expl3");
    std::fs::write(
        d.join("doc.tex"),
        "\\documentclass{article}\n\
         \\ExplSyntaxOn\n\
         \\file_get:nnN { no-such-file-retex } { } \\l_tmpa_tl\n\
         \\quark_if_no_value:NT \\l_tmpa_tl { \\typeout{[no~value]} }\n\
         \\cs_if_eq:NNT \\q_no_value \\q_no_value { \\typeout{[ifx]} }\n\
         \\ExplSyntaxOff\n\
         \\begin{document}\n\
         \\csname l_tmpa_tl\\endcsname\n\
         \\end{document}\n",
    )
    .unwrap();
    let (term, ok) = run(
        &d,
        &["--compat=lualatex", "-interaction=nonstopmode", "doc.tex"],
        Duration::from_secs(300),
    );
    let log = std::fs::read_to_string(d.join("doc.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    assert!(!ok, "{term}");
    assert!(log.contains("[no value]"), "{log}");
    assert!(log.contains("[ifx]"), "{log}");
    assert!(
        log.contains("! Macro \\q_no_value expands to itself."),
        "{log}"
    );
    assert!(
        log.contains("The variable \\l_tmpa_tl holds \\q_no_value and was used as text."),
        "{log}"
    );
    assert_eq!(log.matches("expands to itself").count(), 1, "{log}");
}

/// A format whose `\everyjob` holds a self-expanding macro is reported
/// when it is dumped, with the files the run did not find; its jobs then
/// stop at the error.
#[test]
fn a_format_with_a_loop_in_everyjob() {
    let d = dir("format");
    std::fs::write(
        d.join("broken.ini"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\
         \\openin1=retex-no-such-file \\ifeof1 \\def\\data{\\novalue}\\fi\n\
         \\def\\novalue{\\novalue}\\everyjob{\\data}\\dump\n",
    )
    .unwrap();
    let (term, _) = run(
        &d,
        &["-ini", "-interaction=nonstopmode", "broken.ini"],
        Duration::from_secs(60),
    );
    // The lines of the log joined: they are broken at 79 characters.
    let log = std::fs::read_to_string(d.join("broken.log"))
        .unwrap_or_default()
        .replace('\n', "");
    assert!(
        log.contains(
            "Warning: \\everyjob holds \\data, whose replacement text is \\novalue, \
             which expands to itself; every job would begin with an error."
        ),
        "{log}\n{term}"
    );
    assert!(
        log.contains("Files looked for and not found: retex-no-such-file."),
        "{log}"
    );
    std::fs::write(d.join("job.tex"), "\\message{[job]}\\end\n").unwrap();
    let (term, _) = run(
        &d,
        &[
            "--compat=lualatex",
            "-fmt=broken",
            "-interaction=nonstopmode",
            "job.tex",
        ],
        Duration::from_secs(60),
    );
    let log = std::fs::read_to_string(d.join("job.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    assert!(
        log.contains("! Macro \\novalue expands to itself."),
        "{log}\n{term}"
    );
    assert!(
        log.contains("It was read from the replacement text of \\data."),
        "{log}"
    );
    assert!(log.contains("[job]"), "{log}");
}

/// `SIGTERM` and `SIGINT` stop the pass at its next interrupt check: the
/// log is written up to there, then the process ends by the signal.
#[cfg(unix)]
#[test]
fn a_terminated_run_writes_its_log() {
    use std::os::unix::process::ExitStatusExt;
    // A loop with progress, which only a signal ends.
    let d = dir("sigterm");
    std::fs::write(
        d.join("t.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\message{[before]}\n\
         \\def\\step{\\advance\\count1 by 1 \\step}\\step\n\\end\n",
    )
    .unwrap();
    for (mode, signal) in [
        ("-interaction=nonstopmode", "TERM"),
        ("--interactive", "INT"),
        // Killed without a chance to stop: the log is still written up to
        // the loop, which flushes it as it goes.
        ("-interaction=nonstopmode", "KILL"),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["-ini", mode, "t.tex"])
            .current_dir(&d)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let killed = Command::new("kill")
            .args([format!("-{signal}"), child.id().to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
        let started = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "no end");
            std::thread::sleep(Duration::from_millis(20));
        };
        let log = std::fs::read_to_string(d.join("t.log")).unwrap_or_default();
        assert!(log.contains("[before]"), "{signal}: {log}");
        let expected = match signal {
            "TERM" => 15,
            "INT" => 2,
            _ => 9,
        };
        if expected != 9 {
            assert!(log.contains("the build was cancelled"), "{signal}: {log}");
        }
        assert_eq!(status.signal(), Some(expected), "{signal}: {status:?}");
    }
    let _ = std::fs::remove_dir_all(&d);
}
