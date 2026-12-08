# A language server driven by the engine (P7)

Status (2026-10-27): steps 1 to 5 are done: `retex-diag`, `retex-lsp`
(the server, `crates/retex-lsp/src/server.rs` and `features.rs`, the
index, the scanner and the lint), `retex lsp` (`crates/retex-cli/src/lsp.rs`)
with diagnostics and fixes from builds on save, the hints as one types,
and hover, definitions, references, completion, the outline and links
from the `symbols` record (`--symbols`, `crates/retex-cli/src/symbols.rs`).
Tested with unit tests, a scripted client
(`crates/retex-cli/tests/lsp.rs`) and Neovim 0.11 (hover in 0.2 ms,
completion of commands in 1.5 ms). In the browser editor, the server
runs in a worker (`web/lsp-worker.js`, `web/lsp.js`, the module from
`crates/retex-lsp-wasm`: 505 KB, 164 KB compressed) and gives the
editor its problems, hover, completion and definitions; checked in
headless Chrome. Next: step 6.

The goal: diagnostics, quick fixes, hover, go to definition, completion
and an outline for LaTeX documents, from what retex knows after typesetting
them, not from guesses about the source. The same server must run natively
(`retex lsp`, for VS Code, Neovim, Emacs, Helix…) and in the browser editor,
with no server of its own. Every decision below is checked against the
browser.

## What the browser allows

- **A build is a fresh run.** The worker instantiates the WebAssembly
  module for each build and runs `_start` to the end (`web/worker.js`).
  When it returns, the engine's state is gone. There is no `fork`; since
  1.5.0 the preamble snapshot is a copy of the module's memory, from
  which the next build starts a new instance (`docs/design/browser.md`),
  but no instance outlives its build.
- **The build worker is busy while it builds.** WASI calls are
  synchronous. A build holds its worker for 0.5–10 s, and the worker
  answers nothing else in that time.
- **No processes and no threads in the module.** Shared memory exists:
  the service worker makes the page cross-origin isolated, and the fetches
  use it. But the module has no threads.
- **Files are in memory.** The project is in IndexedDB and copied into the
  WASI file system for each build. The TeX tree is fetched on demand.

So the language server cannot keep a live engine to query. It also cannot
live in the build worker: completion must answer within ~50 ms, even in
the middle of a three-second build.

## Design

Three parts.

### 1. The build reports what it knows

Builds already report diagnostics as JSON records
(`--message-format=json`), with retex's help and fixes. A new record,
`symbols`, comes with the end of the last pass when `--symbols` is given.
It holds the document's index:

- **commands**: user-level control sequences (letters only, no `@`, `_`
  or `:`), with their kind and their parameters as `\show` prints them.
  Where a command was defined: a file and line, and the package.
  `retex explain`'s origins give those (`Engine::record_origins`); the
  format already carries its own (`dump_origins`). Also the number of
  arguments and the default of an optional one, for completion snippets.
  The meaning is shortened for hover.
- **environments**: the names with `\begin`-able definitions, and where
  they come from.
- **labels**, **citations**, **sections**, **inputs**: the call sites of
  `\label`, `\ref` and its kin, `\cite` and its kin, the sectioning
  commands, and `\input`/`\include`/`\includegraphics`, with their
  arguments, file, line and column. The engine records them with a small
  table of tracked macros. A call is recorded when one of them is expanded
  while a document file is read: one lookup per expansion from those
  files, nothing for package code.
- **bibliography entries**: key, type, title and authors, with the place
  in the `.bib` file, from retex-bib, which already parses them.

It is data, the same natively and in the browser. A server that reads the
records needs no engine.

As built (step 3), the record comes from three sources:

- **The engine at the end of the last pass** (`Engine::symbols`): the
  commands with names of letters only, their kind, their arguments
  (from the parameter text, LaTeX's optional-argument and robust
  wrappers, a `\NewDocumentCommand` specification, `\@startsection`,
  and a table for the common commands that read their own arguments),
  their shortened meaning and place; the environments (`\X` with
  `\endX`); the labels (`\r@key`: number, page, title) and the
  citations (`\b@key`), which LaTeX read from the `.aux` file. Each
  file of a definition is listed once (`files`), with its package.
- **The document's own `.tex` files the run read**, scanned as text
  (`retex_lsp::scan`): the places of `\label`, references, citations,
  sectioning commands, inputs and bibliographies. Recording call sites
  during expansion was the plan, but arguments are read by different
  macros in different ways (`\cite`'s optional arguments, `\label` in a
  `\caption` spread over lines), and the text gives the exact columns.
  The server scans open documents the same way, live.
- **The `.bib` files** the document names (`retex_bib::entries`).

Measured on an acmart paper (arXiv 2005.14256, 7 pages): the build
takes 1.04–1.08 s with `--symbols` against 1.01 s without (origins
recorded); the record is 775 KB (5725 commands, 73 environments, 33
labels, 41 entries, 103 places).

The records' schema goes to version 2 and is declared stable: the
language server is what it was waiting for (`json.rs`).

### 2. `retex-lsp`: the protocol without I/O

A new crate holds the whole server as a state machine:

```rust
impl Server {
    fn handle(&mut self, input: Input) -> Vec<Output>;
}
enum Input  { Message(lsp::Message), Records(BuildId, Vec<Record>), Finished(BuildId) }
enum Output { Message(lsp::Message), Build(BuildRequest), Cancel(BuildId) }
```

- **No I/O.** It has no threads, no clock (the host passes times in), no
  file system and no processes. The source of open documents comes from
  the protocol (`didOpen`/`didChange`). Builds are requests to the host,
  and their records come back as input.
- **No engine.** It depends on the diagnostic types only. Those
  (`Diagnostic`, `Fix`, `Severity`) move out of retex-engine into a small
  crate, `retex-diag`, which the engine re-exports. The lint
  (`retex-cli/src/lint.rs`) works on source text and moves into
  retex-lsp, so hints update on every keystroke without a build. The CLI
  keeps calling it from there.
- **Last good build.** It keeps the last build's index and diagnostics.
  It moves their positions through later edits (each edit's line delta),
  until the next build replaces them.
- **Positions.** The records count columns in characters. LSP's default
  is UTF-16, and UTF-8 or UTF-32 can be negotiated
  (`positionEncoding`). The conversion is done in one place, on the open
  document's text.
- **URIs.** Clients spell URIs their own way (VS Code writes `c%3A` for
  a drive letter). The server compares them in one canonical form and
  answers in the client's spelling.
- **Fixes.** A fix is offered only while its line is the line the build
  saw: edits move a diagnostic with its line, and a fix of a line since
  changed is dropped.

The crate builds for the host and for `wasm32-unknown-unknown`. It is
plain Rust with no C (no Lua), so the module stays small (target: under
500 KB compressed).

### 3. Two hosts

**Native: `retex lsp`.** It speaks JSON-RPC over stdio (`retex lsp`,
with or without `--stdio`; a document called `lsp.tex` is built with
`retex lsp.tex`), with
`Content-Length` framing written by hand (~50 lines). It runs the server
on the main thread. A build is a child process: the same executable,
with `--message-format=json --symbols`, its records read from the child's
stdout. A child per build is what the browser does too: memory comes back
at the end, and a crash in a build does not take down the editor. A newer
build kills an older one.

- When: on save, as most TeX language servers do, since retex reads
  files from disk. Unsaved buffers through an in-memory overlay is a
  later step.
- Later on Linux: a single long-lived `--watch` child, for the
  checkpointed incremental rebuilds (P4).

**Browser: an LSP worker.** retex-lsp is compiled to a small module and
run in its own worker, alongside the build worker. It exports
`alloc`/`handle` with a C ABI, plus ~30 lines of glue: no wasm-bindgen.
The page and the LSP worker exchange LSP messages. Its `Build` requests
go to the build worker, as the editor's builds do today, and the records
come back.

- Builds cannot be cancelled mid-run. The editor keeps deciding when to
  build (when the typing pauses, never two at once, other output formats
  too), and asks the server for each build's number first
  (`didSave`), so no build is ever cancelled. The server's own requests
  (on `didOpen`) are left to the next `didSave`, which replaces them.
- The build worker runs retex from `/`, where the project's files are,
  so `Started` names the build's directory (`file:///`) beside the main
  file. Edits made while a build runs move the lines of its records,
  as edits after it move those of the last build: the build read the
  files as they were when it started.
- The module's interface (`crates/retex-lsp/src/host.rs`): an input as
  JSON (`message`, `started`, `output`: a build's output, its records
  among its lines, and `finished`) written into a buffer the module
  owns, the outputs as JSON read from another. Rust takes no pointer
  from the page: the only `unsafe` is the exports' `no_mangle`
  (ARCHITECTURE.md).
- The editor is a small LSP client (`web/lsp.js`):
  - publishDiagnostics feeds its existing problem marks, gutter and
    popover. Each diagnostic carries its parts in `data` (kind, message,
    help, notes, fixes as the quick fixes' edits, whether the build gave
    its line and its columns), so the popover and the "Apply hint/fix"
    buttons need no request. A publish for an older text than the
    editor's is skipped: the next one follows.
  - Hover is shown in the popover, after a pause on a word.
  - Completion uses CodeMirror 5's show-hint addon (cdnjs, like the
    rest), snippets with their first placeholder selected.
  - Definitions: F12 or Ctrl-click (Cmd-click); a file of the TeX tree
    opens read only, fetched as the build worker fetches it.

  The editor's parsing of the records moved into the server: one path,
  used by both. It still reads the `finished` record for its status
  line.

Rejected:

- **A live engine to query** (a reactor module kept between builds).
  Instances end with the build, and natively the passes run in forked
  children. Answers would wait behind builds.
- **`retex lsp` inside the retex module, over WASI stdio.** It would block
  the build worker. Answering while a build runs is the point.
- **The server in JavaScript for the browser.** That would mean two
  implementations to keep in step.

## Features, and where their answers come from

| request | answer |
|---|---|
| publishDiagnostics | the build's diagnostics (with retex's help), plus the live lint |
| codeAction | the diagnostics' `fixes` as quick fixes ("Fix all hints" as a source action); a fix of another line or file (below) as a workspace edit of that file |
| hover | a command's parameters, meaning, place and package; a label's section and page; a citation's entry |
| definition | a command's definition (the project's file, or the tree's file: read-only in the browser editor, an absolute path natively); a label's `\label`; a key's `.bib` entry |
| references | the uses of a label or a key |
| completion | after `\`: commands with argument snippets; in `\begin{`: environments; in `\ref{`, `\cite{`: labels, keys; in `\input{`, `\includegraphics{`: the project's files |
| documentSymbol | the sections |
| documentLink | the inputs |
| rename (later) | labels and keys, from the call sites |

All of this is the state at the end of the run. A command defined halfway
through the document is offered everywhere. That is good enough for a
first version, and the place in the index shows where it starts.

### Fixes of another line

Most fixes change the diagnostic's own line. A command or environment of
a package that is not loaded is fixed in the preamble instead: the CLI
(`explain.rs`) computes where `\usepackage{pkg}` goes in the main file
(`retex_lsp::lint::package_insertion`: after the last `\usepackage`
before `\begin{document}`, before hyperref unless the package follows
it, else after `\documentclass`; none when the preamble loads it) and
gives the fix a place (`retex_diag::FixPlace`: file, line, the line's
text). The JSON record of the fix has `file`, `line` and `source`. The
server resolves the file like the diagnostic's, moves the line with the
edits of that file, and offers the fix while the line's text is what the
build saw. A fix of the diagnostic's document is also in `data.fixes`
(the browser editor applies those); a fix of another document is only in
the code action, as a workspace edit of that document. The embedding
API's `Fix` stays a change of the diagnostic's line and leaves these out.

### Fixes of several lines

The quick fixes of the package order hints move packages: hyperref (with
the packages of `AFTER_HYPERREF` loaded before the new place) after the
line of the last package that goes before it, cleveref after hyperref's
line. Each is one edit, from the start of the first moved package's line
to the end of the line it goes after, which rewrites the lines between
(`Hint::fix_end_line`, `DiagFix::end_line`); a removal and an insertion
as two edits would need fixes of several edits. A package alone in its
command moves with the command as written (options, date, and the
line's comment when nothing else is left on the line); a package taken
from a list gets its own `\usepackage` with the list's options. Two
neighbours of one list moved together would overlap: no fix. Such a
fix is left out of "Fix all hints", where it could overlap the other
hints' fixes, and of the terminal's diagnostic (`Hint::diagnostic`),
whose fixes change one line.

### The case of titles in `.bib` files

The hint about capitals in a title (`{DNA}`) depends on whether the
bibliography style changes the case of titles (`bibhints::TitleCase`).
The server decides from the open files (`lint::title_case`): a
`\MakeSentenceCase` in them, a biblatex style of a fixed table of TeX
Live's styles that call it (found by reading their `.bbx` and `.cbx`
files and the files they load), biblatex otherwise (titles as
written), BibTeX (`\bibliography`, `\bibliographystyle`) as sentence
case, and nothing known for a `.bib` file alone, which then has no such
hints. The CLI knows more after a build: the `.bst` file BibTeX ran
(`bibhints::bst_title_case`: `"t" change.case$` applied to `title`) or
the biblatex styles and document files the build read. These hints are
`minor`: listed after the hints about the data, and grouped by their help
in the build's summary.

## Dependencies

`serde_json` only: the server reads and writes the messages as
`serde_json::Value`s, for the few fields it uses. `lsp-types` was
planned, but it brings `serde`'s derive macros and a URI crate for
types the server would mostly not use. Not `lsp-server`: it uses
threads and channels. Not `tower-lsp`: it brings tokio. Neither runs in
the browser. The JSON the CLI writes stays hand-written; the server
and `retex lsp`'s framing parse it.

## Steps

1. `retex-diag`, and the lint moved into a new `retex-lsp` crate. No
   change in behaviour.
2. `retex lsp`: diagnostics and code actions from builds on save. Tested
   with a scripted client (an integration test speaking the protocol),
   then by hand in VS Code and Neovim.
3. The `symbols` record. The cost of origins and the record's size are
   measured on the samples and the real-world documents.
4. Hover, definition, completion, symbols and links.
5. The browser: the LSP worker and the editor as a client. It replaces
   the editor's own handling of records.
6. Natively: unsaved buffers, and incremental builds through `--watch`.

Done when: in VS Code and in the browser editor, an acmart paper shows its
errors with fixes and completes its labels, keys and the class's commands,
and a hover or a jump to a definition answers in under 50 ms during a
build.

## Open questions

- Multi-file projects: which file is the main one. The server takes
  `%!TEX root` magic comments, then a `.tex` file with
  `\documentclass` in the workspace. The browser has its own setting.
- A VS Code extension (a thin client that starts `retex lsp`), or the
  generic LSP clients only at first.
- The state at a point (what is defined at line N) would need a build to
  stop there. That fits with checkpoints (P4) and P8's "explaining a
  command at a line", later.
