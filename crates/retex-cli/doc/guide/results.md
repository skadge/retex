The result of a build: the document, its diagnostics, and what a
failed build leaves.

# The document

A build that writes a PDF returns a [`Document`], even when TeX
reported errors on the way (as `lualatex` in `nonstopmode` writes a
PDF after errors). It holds:

* the PDF ([`Document::pdf`]) and its number of pages
  ([`Document::pages`]);
* the build's [`Diagnostic`]s ([`Document::diagnostics`], and the
  errors alone in [`Document::errors`]);
* the log of the last pass ([`Document::log`]);
* the number of passes that ran ([`Document::passes`]) and how long the
  build took, in seconds ([`Document::seconds`]);
* the other files the build wrote ([`Document::written`]: `.aux`,
  `.toc`, `.bbl`, `.ind`, ..., by name relative to the build's
  directory) and, when asked for, SyncTeX data, the symbols record and
  a PDF/X ([`Document::outputs`]).

The other output formats are made from the document on request (see
[`formats`](super::formats)).

# Diagnostics

A [`Diagnostic`] is an error, warning, note or hint of TeX, of LaTeX
or a package, of BibTeX or biber, or of retex's checks of the source,
with its place: [`Diagnostic::file`] (relative to the document's
directory when it is in it), [`Diagnostic::line`] (from 1) and the
columns of the span it marks. [`Diagnostic::origin`] says who reports
it (`LaTeX`, `Package hyperref`, `BibTeX`; `None` for TeX itself),
[`Diagnostic::notes`] and [`Diagnostic::help`] say more about it and
how to fix it. Its `Display` form is the one the program prints,
`file:line: severity: message`.

[`Severity`] is ordered from [`Severity::Hint`] to
[`Severity::Error`], so a filter keeps what is at least a warning:

```
use retex::{Retex, Severity};

let doc = Retex::new().passes(1).compile(
    "\\documentclass{article}\n\\begin{document}\n\\textbff{Bold}\n\\end{document}\n",
)?;
let error = doc.errors().next().expect("an undefined command");
assert_eq!(error.line, Some(3));
assert!(error.message.contains("\\textbff"));
for d in doc.diagnostics().iter().filter(|d| d.severity >= Severity::Warning) {
    eprintln!("{d}");
}
// The fix replaces columns 1 to 9 of line 3: `\textbff` becomes `\textbf`.
let fix = &error.fixes[0];
assert_eq!(fix.replacement, "\\textbf");
assert_eq!((fix.column, fix.end_column), (1, 9));
# Ok::<(), retex::Error>(())
```

A [`Fix`] is an edit of the diagnostic's own line: the characters from
column [`Fix::column`] to before [`Fix::end_column`] (from 1) become
[`Fix::replacement`]. [`Fix::title`] names it in
a few words for a menu (`Use \textbf`). Fixes of other lines (a
`\usepackage` added to the preamble) are given by the language server
only (see [`editors`](super::editors)).

# Errors

[`Error`] says why there is no document:

* [`Error::Failed`]: the build wrote no PDF (a fatal error, an `\input`
  file that is not found, `\stop` before any page, a cancelled build); its
  `diagnostics` and the `log` of its last pass say why. Its `Display`
  form names the first error.
* [`Error::Io`]: a file could not be read or written (the document
  file, the build directory).
* [`Error::NoSuchPage`] and [`Error::InvalidArgument`]: a conversion
  asked for a page the document does not have, or a resolution out of
  range.
* [`Error::Internal`]: retex itself failed. A panic of the engine is
  caught on the build's thread and reported this way; the process goes
  on.

```no_run
match retex::Retex::new().compile_file("paper.tex") {
    Ok(doc) => std::fs::write("paper.pdf", doc.pdf())?,
    Err(retex::Error::Failed { diagnostics, log }) => {
        for d in &diagnostics {
            eprintln!("{d}");
        }
        eprintln!("{} lines of log", log.lines().count());
    }
    Err(e) => return Err(e.into()),
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

# The outcome of a failed build

[`Retex::compile_outcome`] and [`Retex::compile_file_outcome`] return
an [`Outcome`] in place of a `Result`: its `result` is what `compile`
returns, its `outputs` are the [`Outputs`] of the build whether it
succeeded or not (the symbols record and the `.aux` file of a build
that stopped with a fatal error, for an editor), and `cancelled` says
whether the build was cancelled (see [`progress`](super::progress)).
The worker's builds and [`Retex::spawn`] give an `Outcome` too.

```no_run
let outcome = retex::Retex::new()
    .symbols(true)
    .compile_outcome("\\documentclass{article}\n\\newcommand\\mine{x}\n\\stop\n");
assert!(outcome.result.is_err());
let symbols = outcome.outputs.symbols(); // the commands defined so far
# let _ = symbols;
```

# The log

[`Document::log`] is the text of the log file of the last pass. With
the default [`Identity::Auto`](crate::Identity::Auto) it is retex's
log; with [`Identity::LuaLatex`](crate::Identity::LuaLatex) or
[`Identity::PdfLatex`](crate::Identity::PdfLatex) it is the log the
engine of that name writes, for tools that read such logs. The
diagnostics are the structured form of the same information and are
the better source for a program.

[`Document`]: crate::Document
[`Document::pdf`]: crate::Document::pdf
[`Document::pages`]: crate::Document::pages
[`Document::diagnostics`]: crate::Document::diagnostics
[`Document::errors`]: crate::Document::errors
[`Document::log`]: crate::Document::log
[`Document::passes`]: crate::Document::passes
[`Document::seconds`]: crate::Document::seconds
[`Document::written`]: crate::Document::written
[`Document::outputs`]: crate::Document::outputs
[`Diagnostic`]: crate::Diagnostic
[`Diagnostic::file`]: crate::Diagnostic::file
[`Diagnostic::line`]: crate::Diagnostic::line
[`Diagnostic::origin`]: crate::Diagnostic::origin
[`Diagnostic::notes`]: crate::Diagnostic::notes
[`Diagnostic::help`]: crate::Diagnostic::help
[`Severity`]: crate::Severity
[`Severity::Hint`]: crate::Severity::Hint
[`Severity::Error`]: crate::Severity::Error
[`Fix`]: crate::Fix
[`Fix::column`]: crate::Fix::column
[`Fix::end_column`]: crate::Fix::end_column
[`Fix::replacement`]: crate::Fix::replacement
[`Fix::title`]: crate::Fix::title
[`Error`]: crate::Error
[`Error::Failed`]: crate::Error::Failed
[`Error::Io`]: crate::Error::Io
[`Error::NoSuchPage`]: crate::Error::NoSuchPage
[`Error::InvalidArgument`]: crate::Error::InvalidArgument
[`Error::Internal`]: crate::Error::Internal
[`Retex::compile_outcome`]: crate::Retex::compile_outcome
[`Retex::compile_file_outcome`]: crate::Retex::compile_file_outcome
[`Retex::spawn`]: crate::Retex::spawn
[`Outcome`]: crate::Outcome
[`Outputs`]: crate::Outputs
