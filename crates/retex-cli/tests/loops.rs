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
