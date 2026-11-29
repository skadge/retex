retex is a TeX engine compatible with LuaTeX, written in Rust. This
crate is the `retex` program and the library that embeds it: a Rust
program compiles LaTeX documents in its own process or in a worker
process, and receives the PDF, the diagnostics and the other output
formats (SVG, images of the pages, ODT, DOCX, ODP, PPTX, HTML,
Markdown, PDF/X) as values.

The [guide] describes the library by task, with examples. The user
manual describes the program, the documents it accepts and the output
formats in more detail:
[HTML](https://severin-lemaignan.gitlab.io/retex/retex-manual.html),
[PDF](https://severin-lemaignan.gitlab.io/retex/retex-manual.pdf)
(its chapter "retex in programs" covers Python and Rust). It is also in
French ([PDF](https://severin-lemaignan.gitlab.io/retex/retex-manual-fr.pdf)),
German ([PDF](https://severin-lemaignan.gitlab.io/retex/retex-manual-de.pdf)),
Italian ([PDF](https://severin-lemaignan.gitlab.io/retex/retex-manual-it.pdf))
and Spanish ([PDF](https://severin-lemaignan.gitlab.io/retex/retex-manual-es.pdf)).

# Requirements

A build reads the LaTeX kernel, the packages and the fonts from an
installed TeX Live (2025 or 2026), found as kpathsea finds it: through
`kpsewhich` on the `PATH` and its `texmf.cnf`, or in the usual places
(`/usr/share/texlive`, `/usr/local/share/texmf`); or from a bundle of
TeX Live packages (the cargo feature `bundled`, or an archive made by
`retex bundle`), see the guide's chapter
[`texlive`](crate::guide::texlive). The environment
variables of kpathsea and LuaTeX apply (`TEXINPUTS`, `TEXMFHOME`,
`openout_any`, ...). Programs such as `lualatex`, `bibtex`, `biber` and
`makeindex` are not needed: retex runs BibTeX, biber and makeindex in
process.

The first build of a process that finds no LaTeX format in retex's
cache makes one from the TeX Live tree (a few seconds) and keeps it;
[`Retex::prepare`] makes it (lualatex's and pdflatex's) ahead of time,
on a thread of the program's choosing, and `retex prepare` from the
command line.
The cache is in the platform's cache directory (`~/.cache/retex/<version>`
on Linux, `~/Library/Caches/retex/<version>` on macOS,
`%LOCALAPPDATA%\retex\<version>` on Windows), or in the directory that
`RETEX_CACHE` names.

With the `download` feature (on by default), a file that the TeX tree
lacks is looked up in TeX Live's package database and its package
downloaded into the cache; without an installed TeX Live and without a
bundle, a build makes a tree of its own there from downloaded
packages; [`Retex::texlive`], `RETEX_TL` and the configuration file
choose the TeX Live year. Builds in the calling process ([`Retex`]),
the `retex` program and the [`Worker`]'s builds do this alike.
`RETEX_OFFLINE=1` and [`Retex::downloads`] turn downloads off, and a
build without the feature has no network code and names the package of
a missing file in its diagnostic.

pdfTeX loads hyphenation patterns only when it builds its format. From
a bundle or retex's own tree, the pdflatex format
([`Identity::PdfLatex`], or a document written for pdflatex) has the
languages of the installed packages. A build that asks for another
language downloads its package and starts again with a new format,
once per language (a pdflatex format takes about 30 s to build); with
downloads off, the document gets a warning ("the pdflatex format has no
hyphenation patterns for ngerman") that names the package.

# A first build

```no_run
let doc = retex::Retex::new().compile(
    r"\documentclass{article}
\begin{document}
Hello, world! $e^{i\pi} + 1 = 0$
\end{document}",
)?;
std::fs::write("hello.pdf", doc.pdf())?;
for error in doc.errors() {
    eprintln!("{error}"); // document.tex:3: error: ...
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

[`Retex::compile`] runs every pass the document needs (up to five),
with BibTeX, biber and makeindex between them, as `retex doc.tex` does
on the command line. The [`Document`] holds the PDF, the build's
[`Diagnostic`]s, its log, and converts to the other formats. A build
that writes no PDF returns [`Error::Failed`] with its diagnostics; a
build with errors that still writes a PDF returns the document, whose
[`Document::errors`] lists them.

# `Retex` or `Worker`

The crate offers two ways to build, which return the same
[`Document`], [`Diagnostic`] and [`Progress`] types.

[`Retex`] builds in the calling process. It suits scripts, batch
conversions, servers that build one document at a time, and tests.
Builds in a process run one at a time, and each sets the process's
current directory to the document's directory while it runs (see
[`guide::threads`]). Every pass runs from the start.

[`Worker`] starts a separate process (`retex worker`) and sends it
build requests. It suits editors, IDEs and services that build
documents they did not write:

* the worker keeps a snapshot of the process at `\begin{document}`
  between builds (on Linux and macOS), so a rebuild after a change in
  the body takes tens of milliseconds instead of a full build;
* unsaved editor buffers are overlaid on the project's files
  ([`BuildRequest::overlay`]);
* a new build request cancels the running build, and a cancelled pass
  that does not stop within 2 seconds is killed;
* the process can be confined by the operating system to the
  project's directories ([`Sandbox`]: Landlock on Linux, Seatbelt on
  macOS, an AppContainer on Windows), running at most the commands
  retex answers itself in the shell escape;
* its builds download missing packages as [`WorkerConfig::downloads`]
  says, and use the TeX Live year set for it;
* a crash or a runaway document ends the worker's process, not the
  host's; several workers build several projects in parallel.

[`Retex::spawn`] gives an in-process build the same [`BuildHandle`] as
a worker build, so a host can start with `Retex` and move to `Worker`
without changing how it reads results. The [`guide::worker`] chapter
describes the worker; [`guide::fragments`] describes the typesetting of
formulas and short texts for other programs.

# Cargo features

| Feature | Default | What it does |
|---|---|---|
| `download` | on | Downloads missing TeX Live packages into the cache (an HTTP client, xz and tar readers, signature checks). Without it, retex has no network code. |
| `jxl` | on | JPEG XL images in documents (through `jxl-oxide`). |

```toml
[dependencies]
retex = { version = "2", default-features = false }   # neither feature
```

# Platforms

Linux on x86-64 is where the test suite runs. Windows (x86-64) and
macOS (x86-64 and Apple silicon) have release programs; they are
checked from Linux by cross-compilation, and Windows also under Wine.
On Windows a worker cannot keep snapshots (there is no `fork`), so every
build runs from the start. The worker's confinement on macOS and
Windows has been compiled and checked on Linux but not yet run on those
systems. The minimum Rust version is 1.88.

The library itself is for native targets. In the browser retex runs as
a WebAssembly module, the `retex` program built for `wasm32-wasip1`;
several crates that a browser host links (`retex-synctex`,
`retex-fragments`, `retex-lsp`) build for `wasm32-unknown-unknown`
(see [`guide::wasm`]).

# The guide

1. [`guide::compiling`]: sources as text or files, files in memory,
   the working directory, job names, passes, shell escape, build files.
2. [`guide::results`]: [`Document`], [`Outcome`], [`Error`],
   diagnostics and their fixes, the log.
3. [`guide::formats`]: SVG, images of pages and PNG files, the office
   and HTML formats, Markdown, PDF/X and print checks, accessible PDF.
4. [`guide::fragments`]: formulas, TikZ pictures and short texts as
   SVG or PNG for other programs, with their metrics; batches.
5. [`guide::progress`]: progress reports, drafts, cancelling, builds on
   a thread of their own.
6. [`guide::worker`]: the worker process, overlays, confinement.
7. [`guide::editors`]: SyncTeX, symbols, the language server, quick
   fixes, previews.
8. [`guide::threads`]: what is `Send` and `Sync`, builds from several
   threads, process-wide state.
9. [`guide::wasm`]: retex in the browser.
10. [`guide::stability`]: which crates and types follow semantic
    versioning.

The examples in `examples/` of the crate's repository are complete
programs: `compile.rs` (a file to PDF, with its diagnostics),
`fragment_svg.rs` (a formula to SVG and PNG, with its metrics) and
`worker_progress.rs` (a worker run from the host's own executable,
with progress).

# The command line

[`cli_main`] is the `retex` program: it reads the process's arguments,
which follow `luatex`'s conventions (options start with one or two
dashes: `-ini`, `--interaction=nonstopmode`, `-jobname=x`; the
remaining arguments form the first input line).
[`worker_entry`] lets a program that embeds retex serve as its own
worker process.
