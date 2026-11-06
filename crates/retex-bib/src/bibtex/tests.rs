//! Unit tests of whole runs on small inputs.

use super::*;
use crate::MemFiles;

#[test]
fn missing_aux_is_reported() {
    let files = MemFiles::new();
    assert_eq!(
        run("doc", &files, &Options::default()),
        Err(Error::NotFound("doc.aux".into()))
    );
}

/// A run of the style `bst` on one entry.
fn run_style(bst: &str) -> Output {
    let mut files = MemFiles::new();
    files.insert("doc.aux", "\\citation{*}\n\\bibstyle{s}\n\\bibdata{d}\n");
    files.insert("s.bst", bst);
    files.insert("d.bib", "@book{a, title={T}}\n");
    run("doc", &files, &Options::default()).unwrap()
}

/// Styles that run away end with a fatal error instead of taking all
/// the memory (found by fuzzing): a stack that grows, an output that
/// grows, a function that calls itself.
#[test]
fn runaway_styles_are_stopped() {
    for (body, what) in [
        ("{#1} {\"x\"} while$", "literal-stack size"),
        ("\"x\" {#1} {duplicate$ *} while$", "buffer size"),
        (
            "{#1} {\"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\" write$ newline$} while$",
            "output size",
        ),
    ] {
        let out = run_style(&format!(
            "ENTRY{{title}}{{}}{{}}\nREAD\nFUNCTION{{f}}{{ {body} }}\nEXECUTE{{f}}\n"
        ));
        assert_eq!(out.status, Status::Fatal, "{what}");
        let blg = String::from_utf8_lossy(&out.blg);
        assert!(blg.contains(&format!("exceeded BibTeX's {what}")), "{blg}");
    }
    // `book` calls the function of the entry's type: itself.
    let out =
        run_style("ENTRY{title}{}{}\nFUNCTION{book}{ call.type$ }\nREAD\nITERATE{call.type$}\n");
    let blg = String::from_utf8_lossy(&out.blg);
    assert_eq!(out.status, Status::Fatal, "{blg}");
    assert!(blg.contains("depth of nested function calls"), "{blg}");
}

/// A loop that does not end stops after `limits::CALLS` calls.
#[test]
#[ignore = "slow: a billion function calls"]
fn endless_loops_are_stopped() {
    let out =
        run_style("ENTRY{title}{}{}\nREAD\nFUNCTION{f}{ {#1} {#0 pop$} while$ }\nEXECUTE{f}\n");
    assert_eq!(out.status, Status::Fatal);
    assert!(String::from_utf8_lossy(&out.blg).contains("number of function calls"));
}
