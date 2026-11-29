Compiling a document: its source, its files, and the options of a
build.

A [`Retex`] value is a set of options, built with methods that take
and return it. It is cheap to clone, and one value can compile many
documents: each call of [`Retex::compile`] or [`Retex::compile_file`]
is a build of its own.

# A source given as text

[`Retex::compile`] takes the text of a `.tex` file. The text is written
as `document.tex` (or `<job>.tex`, see [`Retex::job_name`]) into a new
temporary directory, which is the build's directory and, unless
[`Retex::working_dir`] says otherwise, its current directory. The
auxiliary files, the log and the PDF go there too, and the directory
is removed after the build. Diagnostics and SyncTeX data name the
document `document.tex`.

```no_run
use retex::Retex;

let tex = Retex::new().passes(2);
for name in ["Ada Lovelace", "Alan Turing"] {
    let source = format!(
        r"\documentclass{{article}}\begin{{document}}Certificate for {name}.\end{{document}}"
    );
    let doc = tex.compile(&source)?;
    std::fs::write(format!("{}.pdf", name.replace(' ', "-")), doc.pdf())?;
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

Text put into a template this way is TeX source: characters such as
`&`, `%`, `#` and `_` in it need a backslash before them.

# A source file

[`Retex::compile_file`] compiles a file. Its directory is the build's
current directory, so `\input`, `\includegraphics` and
`\bibliography` find the files beside it; the job name is the file's
name without its extension. The build's own files still go to a
temporary directory: nothing is written beside the document.

```no_run
let doc = retex::Retex::new().compile_file("thesis/thesis.tex")?;
std::fs::write("thesis.pdf", doc.pdf())?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

A path that is not a file gives [`Error::Io`](crate::Error::Io)
without a build.

# Files in memory

[`Retex::file`] adds a file that the document reads (a picture, a
`.bib` file, a chapter, a package of its own), written into the build's
directory under the name given before the build starts. The name may
contain directories (`figures/plot.pdf`), which are made as needed.
Files given this way are found with a source given as text as well as
with a working directory, and they are not listed among the files the
build wrote ([`Document::written`](crate::Document::written)).

```no_run
let doc = retex::Retex::new()
    .file("logo.png", std::fs::read("logo.png")?)
    .file("refs.bib", "@book{knuth84, author = {Knuth}, title = {The TeXbook}, year = 1984}")
    .compile(
        r"\documentclass{article}
\usepackage{graphicx}
\begin{document}
\includegraphics[width=2cm]{logo.png} See \cite{knuth84}.
\bibliographystyle{plain}\bibliography{refs}
\end{document}",
    )?;
# let _ = doc;
# Ok::<(), Box<dyn std::error::Error>>(())
```

The bibliography needs BibTeX and further passes; the build runs them
on its own.

# The working directory

[`Retex::working_dir`] sets the directory that relative names are
relative to: the build's current directory while it runs. By default
it is the document file's directory, or for a source given as text the
temporary build directory. A source given as text that reads files of
a project names the project's directory here:

```no_run
let doc = retex::Retex::new()
    .working_dir("/home/me/notes")
    .compile(r"\documentclass{article}\begin{document}\input{today}\end{document}")?;
# let _ = doc;
# Ok::<(), Box<dyn std::error::Error>>(())
```

The current directory belongs to the whole process; the build puts it
back at its end (see [`threads`](super::threads)).

# Job name and passes

[`Retex::job_name`] sets the name of the auxiliary files and of
`\jobname` (default: `document`, or the file's name).

[`Retex::passes`] sets the most passes a build runs (default 5). A
build reruns TeX while the auxiliary files change, and runs BibTeX,
biber and makeindex when the document needs them; `passes(1)` runs TeX
once, as `lualatex` does, which is enough for a document without
cross-references or for a preview.
[`Document::passes`](crate::Document::passes) says how many ran.

# Shell escape

[`Retex::shell`] decides what `\write18` and Lua's `os.execute` may run
([`ShellEscape`]). By default ([`ShellEscape::InProcess`]) they run only
the commands retex answers itself, without starting a program: minted's
`latexminted`, `makeindex` and minted 2's `pygmentize`, so that minted
works; the document sees the restricted mode, and any other command is
refused. [`ShellEscape::Restricted`] allows TeX Live's restricted list
(`shell_escape_commands` of `texmf.cnf`), as `retex doc.tex` does, and
then the programs on it run (`repstopdf`, `extractbb`, `bibtex`, ...);
[`ShellEscape::On`] allows any program, [`ShellEscape::Off`] none.
[`Retex::shell_escape`] is `On` (`true`) or `Off` (`false`). A document
from an untrusted source is better built by a confined
[`Worker`](crate::Worker) (see [`worker`](super::worker)), which runs at
most the commands retex answers itself.

# Keeping the build's files

[`Retex::keep_files`] names a directory for the build's files (the
auxiliary files, the log, the PDF) in place of a temporary one. It is
made if needed and not removed after the build.

```no_run
let doc = retex::Retex::new()
    .keep_files("build")
    .compile_file("paper.tex")?;
// build/paper.aux, build/paper.log and build/paper.pdf stay.
# let _ = doc;
# Ok::<(), Box<dyn std::error::Error>>(())
```

[`clean`](crate::clean) removes the build files that the `retex`
program keeps for a document (`.retex/<job>-<hash>/` beside it); it
does not touch a `keep_files` directory or a worker's build files.

# Other options

* [`Retex::identity`] chooses the engine the build behaves as:
  [`Identity::Auto`](crate::Identity::Auto) (pdflatex's mode for a
  document written for pdflatex, lualatex's otherwise, with retex's own
  messages and log), [`Identity::LuaLatex`](crate::Identity::LuaLatex)
  or [`Identity::PdfLatex`](crate::Identity::PdfLatex) (the engine's
  identity, output and log, as `--compat=lualatex` and
  `--compat=pdflatex` give them).
* [`Retex::halt_on_error`] stops the build at its first error.
* [`Retex::draft_images`] draws images as framed boxes with their
  names (graphicx's `draft` option); the PDF is still written.
* [`Retex::synctex`] and [`Retex::symbols`] keep data for editors (see
  [`editors`](super::editors)); [`Retex::pdfx`] and
  [`Retex::accessible`] are described in [`formats`](super::formats);
  [`Retex::on_progress`] and [`Retex::cancel_token`] in
  [`progress`](super::progress).

[`Retex`]: crate::Retex
[`Retex::compile`]: crate::Retex::compile
[`Retex::compile_file`]: crate::Retex::compile_file
[`Retex::job_name`]: crate::Retex::job_name
[`Retex::working_dir`]: crate::Retex::working_dir
[`Retex::file`]: crate::Retex::file
[`Retex::passes`]: crate::Retex::passes
[`Retex::shell_escape`]: crate::Retex::shell_escape
[`Retex::shell`]: crate::Retex::shell
[`ShellEscape`]: crate::ShellEscape
[`ShellEscape::InProcess`]: crate::ShellEscape::InProcess
[`ShellEscape::Restricted`]: crate::ShellEscape::Restricted
[`ShellEscape::On`]: crate::ShellEscape::On
[`ShellEscape::Off`]: crate::ShellEscape::Off
[`Retex::keep_files`]: crate::Retex::keep_files
[`Retex::identity`]: crate::Retex::identity
[`Retex::halt_on_error`]: crate::Retex::halt_on_error
[`Retex::draft_images`]: crate::Retex::draft_images
[`Retex::synctex`]: crate::Retex::synctex
[`Retex::symbols`]: crate::Retex::symbols
[`Retex::pdfx`]: crate::Retex::pdfx
[`Retex::accessible`]: crate::Retex::accessible
[`Retex::on_progress`]: crate::Retex::on_progress
[`Retex::cancel_token`]: crate::Retex::cancel_token
