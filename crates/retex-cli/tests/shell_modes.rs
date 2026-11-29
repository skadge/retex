//! The shell escape of the embedding interface (`Retex::shell`, issue
//! #71): by default only the commands retex answers itself run, so that
//! minted works and no program is started.

use retex::{Retex, ShellEscape};

const MINTED: &str = r"\documentclass{article}
\usepackage{minted}
\begin{document}
\begin{minted}{python}
def f(x):
    return x + 1  # comment
\end{minted}
\end{document}
";

const ECHO: &str = r"\documentclass{article}
\usepackage{shellesc}
\begin{document}
\ShellEscape{echo Shelled > shelled.tex}\IfFileExists{shelled.tex}{\input{shelled}}{Not shelled.}
\end{document}
";

fn errors(o: &retex::Outcome) -> Vec<String> {
    match &o.result {
        Ok(d) => d.errors().map(|e| e.message.clone()).collect(),
        Err(retex::Error::Failed { diagnostics, .. }) => {
            diagnostics.iter().map(|d| d.message.clone()).collect()
        }
        Err(e) => vec![e.to_string()],
    }
}

#[test]
fn minted_works_by_default_and_not_when_off() {
    let default = Retex::new().passes(1).compile_outcome(MINTED);
    assert!(errors(&default).is_empty(), "{:?}", errors(&default));
    assert!(default.result.is_ok());

    let off = Retex::new()
        .passes(1)
        .shell(ShellEscape::Off)
        .compile_outcome(MINTED);
    assert!(
        errors(&off).iter().any(|e| e.contains("minted")),
        "{:?}",
        errors(&off)
    );
}

#[test]
fn in_process_runs_no_program() {
    let doc = Retex::new().passes(1).compile(ECHO).unwrap();
    assert!(
        doc.to_markdown("media")
            .unwrap()
            .text
            .contains("Not shelled.")
    );
    let doc = Retex::new()
        .passes(1)
        .shell(ShellEscape::Restricted)
        .compile(ECHO)
        .unwrap();
    // `echo` is not on TeX Live's restricted list either.
    assert!(
        doc.to_markdown("media")
            .unwrap()
            .text
            .contains("Not shelled.")
    );
}
