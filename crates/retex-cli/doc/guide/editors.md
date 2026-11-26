What an editor or IDE takes from a build besides the PDF: positions
between source and PDF, the document's symbols, quick fixes and quick
previews. Editors build through a [`Worker`](crate::Worker) (see
[`worker`](super::worker)); the options below work the same in
process.

# SyncTeX

[`Retex::synctex`] keeps the build's SyncTeX data
([`Document::synctex`], uncompressed). The crate
[`retex::synctex`](crate::synctex) (`retex-synctex`) reads it in both
directions:

* [`Synctex::forward`](crate::synctex::Synctex::forward) goes from a
  line of a source file to the rectangles of its text on the pages;
* [`Synctex::inverse`](crate::synctex::Synctex::inverse) goes from a
  point of a page to a file and a line.

Pages are numbered from 0, positions are PDF points from the top left
corner of the page, and files are named as the document names them
(`chapters/intro.tex`); `forward` also matches a file by the end of its
name. A file a worker overlaid is named as the project's file.

```no_run
use retex::synctex::Synctex;

let doc = retex::Retex::new().synctex(true).compile_file("thesis/thesis.tex")?;
let sync = Synctex::parse(doc.synctex().expect("asked for"))?;
// From the source to the PDF: line 42 of the introduction.
for (page, r) in sync.forward("chapters/intro.tex", 42, None) {
    println!("page {page}: {} x {} pt at ({}, {})", r.width, r.height, r.x, r.y);
}
// From a click on page 3 back to the source.
if let Some(place) = sync.inverse(2, 200.0, 300.0) {
    println!("{}:{}", place.file, place.line);
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

`retex-synctex` builds for `wasm32-unknown-unknown`, for an editor in
the browser.

# Symbols

[`Retex::symbols`] keeps the `symbols` record of the build
([`Document::symbols`], a JSON value): the labels, citations, sections
and commands the document defined, as the language server reads them.
A failed build has it too, in [`Outcome::outputs`](crate::Outcome::outputs).

# The language server

The crate [`retex-lsp`](https://docs.rs/retex-lsp) is retex's language
server (`retex lsp`): diagnostics with their fixes, hover, definitions,
references, completion of commands, environments, labels and citation
keys, document symbols. It does no I/O: its `Server` takes LSP messages
and the records of builds (those of `--message-format=json`) and
returns LSP messages and requests for builds, so that the same code
runs over standard input and output, in an editor's process and in the
browser (it builds for `wasm32-unknown-unknown`). Typed queries
(`completion`, `hover`, `definition`, `references`, `symbols`,
`diagnostics`, `code_actions`) answer without JSON for a host that
embeds it. The [`Document`](crate::Document) of this crate does not keep
the records of a build; a host that feeds the server runs
`retex worker`, whose protocol carries them (see
[`worker`](super::worker)), or the `retex` program with
`--message-format=json`.

# Quick fixes

Each [`Diagnostic`](crate::Diagnostic) may carry [`Fix`](crate::Fix)es,
edits of its own line with a title for a menu (`Use \textbf`), which an
editor offers as quick fixes (see [`results`](super::results)). The
language server also has fixes of other lines (a `\usepackage` added to
the preamble).

# Previews

* [`Progress::Draft`](crate::Progress::Draft) gives the PDF of each
  pass that is not the last, to show while the next passes run (see
  [`progress`](super::progress)).
* [`Retex::draft_images`] draws images as framed boxes, for a quicker
  preview of a document with many large pictures; the PDF is written.
* [`Retex::passes`] with 1 runs TeX once: references may be undefined,
  the pages appear sooner.
* [`Document::render_with`](crate::Document::render_with) and
  [`render_pdf`](crate::render_pdf) draw pages as images in the
  process, for thumbnails or an editor without a PDF viewer.

# Build files

The `retex` program keeps the build files of a document in
`.retex/<job>-<hash>/` beside it, and a worker in
`.retex/worker-<job>/`; [`clean`](crate::clean) removes the former,
for an editor's "clean" command.

[`Retex::synctex`]: crate::Retex::synctex
[`Retex::symbols`]: crate::Retex::symbols
[`Retex::draft_images`]: crate::Retex::draft_images
[`Retex::passes`]: crate::Retex::passes
[`Document::synctex`]: crate::Document::synctex
[`Document::symbols`]: crate::Document::symbols
