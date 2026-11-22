# The embedding API: target design

Status of this note: the plan agreed with TeXCraft on 2026-11-22, in
answer to `texcraft/docs/retex-changes.md` (R1 to R12). It describes the
API that programs embedding retex will get, so that they can plan
against it while it is built. Each item has a status: **done** (in
`main`, with the version it ships in), **in progress**, or **planned**.
Names and signatures of planned items may still change; done items
follow semver from the release that ships them.

## For hosts: API changes in 2.1.0

This section lists what changes for a program that embeds retex 2.0.0,
as implemented in `main`; it is kept up to date as the phases land, and
can be handed to a host's developers as it is. The phases below give
the reasons and the details.

### New in `retex::Retex` (in process)

```rust
// Options (all default off / Auto).
Retex::synctex(self, on: bool) -> Retex          // SyncTeX data, uncompressed
Retex::symbols(self, on: bool) -> Retex          // the language server's `symbols` record
Retex::identity(self, i: Identity) -> Retex      // Identity::{Auto, LuaLatex, PdfLatex}, #[non_exhaustive]
Retex::halt_on_error(self, on: bool) -> Retex    // -halt-on-error
Retex::draft_images(self, on: bool) -> Retex     // graphicx's `draft`: images as framed boxes; a PDF is written
Retex::on_progress(self, f: impl FnMut(Progress) + Send + 'static) -> Retex

// Builds that also return the outputs of a failed build.
Retex::compile_outcome(&self, source: &str) -> Outcome
Retex::compile_file_outcome(&self, path: impl AsRef<Path>) -> Outcome
pub struct Outcome { pub result: Result<Document, Error>, pub outputs: Arc<Outputs> }

// Outputs (on Document, and on Outcome for failed builds).
Document::outputs(&self) -> &Outputs
Document::synctex(&self) -> Option<&[u8]>                  // = outputs().synctex()
Document::symbols(&self) -> Option<&serde_json::Value>     // = outputs().symbols()
Document::written(&self) -> &[(String, Vec<u8>)]           // = outputs().written()
Outputs::{synctex, symbols, written}

// Free function.
retex::clean(main: impl AsRef<Path>, job: Option<&str>) -> std::io::Result<()>
```

`Progress` (`#[non_exhaustive]`) has `Pass { n, reason }` (a pass
starts; `reason` is why it runs, `None` for the first), `Pages {
shipped, expected }` (at most every 100 ms), `File { name }` (a file
read before the first page of a pass), and `Step { what }` (`running
biber` and the like, between passes). The callback runs on the build's
thread and must not block.

`Outputs::written` holds the files of the build directory that the
build created or changed (`.aux`, `.toc`, `.bbl`, `.ind`, ...), by
name relative to it, without the PDF, the SyncTeX file and the log.

### Changed

* `Diagnostic` has two more public fields: `end_column:
  Option<u32>` (the column after the marked span) and `fixes:
  Vec<Fix>`, where `Fix { column, end_column, replacement }` replaces
  the columns `column..end_column` (from 1) of the diagnostic's line.
  Code that builds a `Diagnostic` with a struct literal must add them.
* `compile` and `compile_file` are unchanged; `Error::Failed` is
  unchanged (its outputs come through `compile_outcome`).

### SyncTeX

A new crate, `retex-synctex` (also `retex::synctex`), pure Rust and for
the browser too:

```rust
Synctex::parse(data: &[u8]) -> Result<Synctex, Error>    // plain or gzip
Synctex::forward(&self, file: &str, line: u32, column: Option<u32>) -> Vec<(u32, Rect)>
Synctex::inverse(&self, page: u32, x: f32, y: f32) -> Option<Place>
Synctex::pages(&self) -> u32
Synctex::files(&self) -> impl Iterator<Item = &str>
Rect { x, y, width, height }          // f32, PDF points, origin top left
Place { file: String, line: u32, column: Option<u32> }   // column: None (no columns in retex's data)
```

Pages are numbered from 0. File names are as the document names them
(`document.tex`, `chapters/ch1.tex`); `forward` also matches by the end
of the name. A library build of a document given as text now names it
`document.tex` (or its job name) in SyncTeX and messages, not with the
temporary directory's path.

### The browser crates

`retex-lsp`, `retex-diag`, `retex-highlight`, `retex-svg`,
`retex-image`, and `retex-pdf`, `retex-kpath` and `retex-font` under
them, work on `wasm32-unknown-unknown`: no threads, process ids or
clock readings in their non-test code. CI checks it.

## Where things stand (2.0.0)

`retex::Retex` (`crates/retex-cli/src/embed.rs`) is a thin layer over
the command-line driver. A build writes the given files to a build
directory, builds a command line, and runs `Driver::run` on a thread of
its own with the 256 MB stack TeX's recursion needs. The JSON records
of `--message-format=json` are captured instead of printed, and the
`Document` is made from them and from the files in the build directory.

Three consequences shape the design:

* Builds run one at a time per process (`static BUILD: Mutex`), and a
  build changes the process's current directory while it runs. TeX
  opens files relative to the current directory in many places, and
  the TeX Live selection, the cache folder and the console settings are
  set once per process.
* The preamble snapshot of the command line forks the process at
  `\begin{document}`. A host application has threads (a GUI, an async
  runtime), and forking such a process is unsafe, so embedded builds
  run every pass from the start.
* Everything a build reports already exists as JSON records. Most of
  what a host needs is a matter of passing these records on.

The plan therefore has two layers:

1. **In process** (`Retex`): the build options and outputs that are
   cheap to add (phase 1). This stays the API for scripts, Python and
   simple hosts.
2. **A worker process** (`Worker`, phase 2): a long-lived `retex worker`
   child that runs builds on request. It keeps the preamble snapshot
   between builds, can be cancelled and, as a last resort, killed,
   runs one project per worker (so several projects build in
   parallel), and can be confined by the operating system. It is the
   API for editors and IDEs.

Both layers return the same `Document`, `Diagnostic` and `Progress`
types, so a host can start with `Retex` and move to `Worker` without
changing how it reads results.

## Phase 1: in-process options and outputs (target 2.1.0)

### Build outputs (R1): done (2.1.0)

```rust
impl Retex {
    /// Writes SyncTeX data (uncompressed, `-synctex=-1`). Default off.
    pub fn synctex(self, on: bool) -> Retex;
    /// Makes the `symbols` record of the language server. Default off.
    pub fn symbols(self, on: bool) -> Retex;
}

impl Document {
    /// The SyncTeX data, when asked for.
    pub fn synctex(&self) -> Option<&[u8]>;
    /// The `symbols` record (labels, citations, sections, commands
    /// defined), as `retex-lsp` reads it, when asked for.
    pub fn symbols(&self) -> Option<&serde_json::Value>;
    /// The files the build wrote or updated in its build directory
    /// (`.aux`, `.toc`, `.bbl`, `.ind`, ...), by name relative to it,
    /// the PDF and the SyncTeX file excepted.
    pub fn written(&self) -> &[(String, Vec<u8>)];
}

pub struct Diagnostic {
    // the fields of 2.0, and:
    /// The column after the marked span, from 1.
    pub end_column: Option<u32>,
    /// Edits that fix it, on the diagnostic's line.
    pub fixes: Vec<Fix>,
}

/// An edit on the line of a diagnostic: the characters from `column`
/// to before `end_column` (from 1) are replaced by `replacement`.
pub struct Fix {
    pub column: u32,
    pub end_column: u32,
    pub replacement: String,
}
```

A failed build still has symbols, partial SyncTeX and written files.
`Error::Failed` cannot get a field without breaking 2.0's API (code that
matches its fields), so they come with two more methods, which return
the result and the outputs together:

```rust
pub struct Outputs { /* synctex(), symbols(), written(), as above */ }
pub struct Outcome {
    pub result: Result<Document, Error>,
    pub outputs: Arc<Outputs>,     // also when the build failed
}
impl Retex {
    pub fn compile_outcome(&self, source: &str) -> Outcome;
    pub fn compile_file_outcome(&self, path: impl AsRef<Path>) -> Outcome;
}
impl Document { pub fn outputs(&self) -> &Outputs; }
```

`Diagnostic` gets two public fields, which breaks code that builds a
`Diagnostic` with a struct literal; hosts read diagnostics, so this is
taken as acceptable in a minor release.

`Fix` uses columns on the diagnostic's line, as the JSON records do,
not the (line, column) pairs R1 proposed: retex's fixes never span
lines, and the records are already in this form.

`Document::written` is the content of the build directory after the
build, limited to the files whose modification time is not older than
the build's start. This includes what BibTeX, biber and makeindex wrote,
which the engine's own record of written files does not see.

### Progress (R3): done (2.1.0)

```rust
#[non_exhaustive]
pub enum Progress {
    /// A pass starts: its number (from 1) and why it runs
    /// (`cross-references`), `None` for the first.
    Pass { n: u32, reason: Option<String> },
    /// Pages shipped so far in this pass, and how many the last pass had.
    Pages { shipped: u32, expected: Option<u32> },
    /// A file is read (before the first page of a pass).
    File { name: String },
    /// A step between passes: "running biber", "running makeindex".
    Step { what: String },
}

impl Retex {
    pub fn on_progress(self, f: impl FnMut(Progress) + Send + 'static) -> Retex;
}
```

The callback runs on the build's thread, at most every 100 ms for
`Pages` and `File` (the rate of the JSON `progress` record), at once for
`Pass` and `Step`. It must not block: a host that updates a GUI sends
the value on a channel. The draft PDF of R3 (`DraftPdf`) is not part of
phase 1; it comes with the worker, where it is a record like the others.

### Build options (R12): done (2.1.0)

```rust
#[non_exhaustive]
pub enum Identity {
    /// retex chooses from the document (2.0's default).
    Auto,
    /// `--compat=lualatex`: LuaTeX's identity, output and log.
    LuaLatex,
    /// `--compat=pdflatex`: pdfTeX's identity, output and log.
    PdfLatex,
}

impl Retex {
    pub fn identity(self, i: Identity) -> Retex;
    /// Stops at the first error (`-halt-on-error`). Default off.
    pub fn halt_on_error(self, on: bool) -> Retex;
    /// Draws images as framed boxes: `draft` for graphicx, given before
    /// the document. Default off. Unlike `-draftmode`, a PDF is written.
    pub fn draft_images(self, on: bool) -> Retex;
}

/// Removes the build files the command line keeps for document `main`
/// (`.retex/<job>-<hash>/` in its directory; the hash is of the main
/// file's path). `job` defaults to the file's name. The cache shared by
/// all documents (fonts, formats, figures) is left alone.
pub fn clean(main: impl AsRef<Path>, job: Option<&str>) -> std::io::Result<()>;
```

The files of a library build are in the directory the host chose
(`Retex::keep_files`) or in a temporary one removed after the build;
`clean` is for the files of command-line builds of the same document.

`Identity::LuaLatex` and `Identity::PdfLatex` also give the engine's own
log and messages (the compatibility modes); `Auto` gives retex's.

### The web build (R9): done (2.1.0)

The pure-Rust crates that TeXCraft links on `wasm32-unknown-unknown`
(`retex-lsp`, `retex-diag`, `retex-highlight`, `retex-svg`,
`retex-image`, and through them `retex-pdf` and `retex-kpath`) get
`cfg(target_family = "wasm")` where they mean "no threads or processes"
(the PDF writer's compression thread, the PDF importer, the process id
of kpathsea, `os.clock`), and kpathsea times its start only when
`RETEX_KPSE_TIMING` asks (`Instant::now` panics in the browser). `cargo
xtask ci` checks these crates and `retex-font` for
`wasm32-unknown-unknown`, and refuses a `target_os = "wasi"` gate in
them. The other clocks of these crates are in their tests. The engine
and `Document::render_all` (threads) are not among the browser crates:
in the browser the engine runs as the WASI module.

### What phase 1 leaves as it is

The current directory, the one-build-at-a-time lock, the TeX Live year
and the cache folder (`RETEX_CACHE`) stay per process. Making the
engine independent of the current directory touches every place it
opens a file. The worker gives the same result with a process per
project, so this is not planned for the in-process API.

## Phase 2: the worker process (target 2.1.0)

### The process and its protocol: planned

`retex worker` reads requests on stdin and writes records on stdout,
one JSON object per line. The records are those of
`--message-format=json` (schema version 2, fields only added), plus a
few for the protocol. Requests:

```json
{"type":"build","id":7,"dir":"/home/u/thesis","main":"thesis.tex",
 "options":{"identity":"auto","synctex":true,"symbols":true,"halt_on_error":false,
            "draft_images":false,"passes":null,"shell_escape":false},
 "files":{"chapter1.tex":"...unsaved text..."}}
{"type":"cancel","id":7}
{"type":"fragments","id":8,"preamble":"...","fragments":[{"id":1,"mode":"display","source":"E=mc^2"}]}
{"type":"shutdown"}
```

* `files` overlays the files on disk for this build: unsaved editor
  buffers. The worker reads them from memory, not from a copy.
* Records of a build carry its `id`. A build ends with `finished` (as
  now), whose `output` is a path in the worker's build directory, plus
  `synctex` and `written` paths, so that large files are not sent
  through the pipe.
* `cancel` stops the build at the next check (see below) and ends it
  with `finished` of status `cancelled`.

The worker is started with the cache folder, the TeX Live year and the
download policy as arguments or environment, so each worker can have
its own (R5). One worker serves one project; its builds run one at a
time, and a build request during a build cancels it (the editor's case:
a new keystroke).

### The Rust API: planned

```rust
pub struct Worker { /* the child process */ }

impl Worker {
    /// Starts `retex worker` (the program at `program`, or this process's
    /// own executable when it is retex).
    pub fn spawn(config: WorkerConfig) -> Result<Worker, Error>;
    /// Starts a build of `main` in `dir` and returns at once.
    pub fn build(&self, request: BuildRequest) -> Result<BuildHandle, Error>;
}

pub struct WorkerConfig {
    pub program: Option<PathBuf>,
    pub cache_dir: Option<PathBuf>,
    pub texlive_year: Option<u16>,
    pub downloads: Downloads,          // Ask, Always, Never (offline)
    pub sandbox: Option<Sandbox>,      // see "Confinement"
}

pub struct BuildRequest {
    pub dir: PathBuf,
    pub main: String,
    pub options: Retex,                // the same options as in process
    pub overlay: Vec<(String, Vec<u8>)>,
}

pub struct BuildHandle { /* id, channel */ }
impl BuildHandle {
    pub fn progress(&self) -> impl Iterator<Item = Progress> + '_;
    pub fn cancel(&self);
    pub fn wait(self) -> Result<Document, Error>;   // Error::Cancelled when cancelled
}
```

### Cancelling (R2): planned

`Engine::check_interrupt` reads a flag and, when it is set, ends the
pass as TeX's interrupt does. It is checked:

* when TeX reads input (where it is called now);
* in Lua, through an instruction-count hook (Lua code runs for long
  stretches without reading TeX input: luaotfload's font cache,
  pgfplots' Lua backend);
* while images are decoded, between rows;
* by the driver between passes and before BibTeX, biber and makeindex.

A cancelled build marks its build directory as stale, and the next
build starts from a clean directory: a half-written `.aux` is never
read as complete. The worker answers within 100 ms in these checked
places; a host may kill the worker after a longer wait and start a new
one, which loses only the preamble snapshot.

### Preamble snapshots (R6): planned

The worker forks at `\begin{document}` as the command line does, which
is safe in the worker because it has no other threads. A build whose
preamble and the files read before `\begin{document}` are unchanged
starts from the snapshot. Target: the second build of an article with
an unchanged preamble costs what one pass of its body costs on the
command line. Not available on Windows (no `fork`), where builds run
from the start; the web build keeps its WASI memory image.

### Confinement (R4): planned

Two layers, for agent sessions that must not read or write outside a
project:

1. **Name checks in retex.** retex implements kpathsea's `openin_any`
   and `openout_any` checks, for TeX's own files and for Lua's
   `io.open`. A third level, `roots`, refuses any name outside a list
   of directories (the project, the build directory, the TeX tree, the
   cache), with a diagnostic that names the file. `\input{/etc/hostname}`
   is then an error in the document, as in any confined TeX.
2. **The operating system.** The worker confines itself before its first
   build: Landlock on Linux (read and write rules per directory, no
   network unless downloads are allowed), the sandbox profile on macOS,
   and on Windows a job object with a restricted token. This covers the
   paths retex does not route through its own checks: the font loader,
   external programs (biber, Ghostscript for EPS figures) and Lua's C
   libraries.

Shell escape stays off in confined workers whatever the request says.

A file-access trait inside the engine (R4's proposal) is not planned:
file access goes through some 40 places in the engine, Lua's C
libraries and external programs, so a trait would be a large change and
still not a security boundary. In-memory projects are served by the
worker's `files` overlay; measured intermediate-file I/O is 0.1 to 0.5 %
of a build (`docs/design/in-memory.md`), so there is no speed reason for
more.

## Phase 3: navigation and fragments (target 2.1.0)

### The SyncTeX reader (R7): done (2.1.0)

A crate `retex-synctex` (pure Rust, no I/O, builds for
`wasm32-unknown-unknown`):

```rust
pub struct Synctex { /* parsed */ }
pub struct Rect { pub x: f32, pub y: f32, pub width: f32, pub height: f32 }  // PDF points, origin top left
pub struct Place { pub file: String, pub line: u32, pub column: Option<u32> }

impl Synctex {
    pub fn parse(data: &[u8]) -> Result<Synctex, Error>;   // gzip or plain
    /// Source to PDF: the boxes of a line, with their pages (from 0).
    pub fn forward(&self, file: &str, line: u32, column: Option<u32>) -> Vec<(u32, Rect)>;
    /// PDF to source: the best place for a point of a page.
    pub fn inverse(&self, page: u32, x: f32, y: f32) -> Option<Place>;
}
```

It has the heuristics of `web/editor.js` (line boxes, the nearest leaf,
a penalty for tall boxes, the ±40-line search, the first stretch of a
line). File names are those of `Diagnostic::file`: SyncTeX writes an
input as `<directory>/./<name>`, and the reader keeps `<name>`; files
named with an absolute path (the TeX tree's) keep it. `forward` matches
a file by its name or by its end (`ch1.tex` finds `chapters/ch1.tex`),
and returns the rectangles of the line boxes of the first stretch, all
on one page. retex's SyncTeX has no columns: `column` is ignored and
`Place::column` is `None`. It is also re-exported as `retex::synctex`.

Tested on hand-written data (the crate's tests) and by a round trip on
a library build (forward, then inverse at the middle of the rectangle,
gives a line of the same paragraph). The web editor keeps its
JavaScript copy for now; it can use the crate once the browser build
links it.

### Fragments (R11): planned

Built on the worker's snapshot, with the `preview` package:

```rust
pub enum FragmentMode { InlineMath, DisplayMath, Text { width_pt: f32 } }
pub struct Fragment { pub id: u64, pub source: String, pub mode: FragmentMode }
pub struct Typeset {
    pub id: u64,
    /// The fragment's page in the returned PDF, from 0; `None` when it failed.
    pub page: Option<u32>,
    pub width_pt: f32, pub height_pt: f32, pub depth_pt: f32,
    pub diagnostics: Vec<Diagnostic>,
}
impl Worker {
    pub fn fragments(&self, preamble: &str, fragments: &[Fragment])
        -> Result<(Document, Vec<Typeset>), Error>;
}
```

The preamble gets `\usepackage[active,tightpage]{preview}`; each
fragment is a `preview` environment in a group of its own, so an error
in one does not change the others; the metrics come from preview's
`Preview: Snippet` log lines (height, depth, width). The worker keeps a
snapshot per preamble (the last few), so a batch after an unchanged
preamble is one short pass. Pages can be drawn with
`Document::render` or converted to SVG (`Document::to_svg`), which
keeps formulas sharp at any zoom. Target: 50 display formulas in under
200 ms with a warm preamble.

## Phase 4: the language server (R8, target 2.2.0): planned

`retex_lsp::Server` keeps `handle` for the document lifecycle
(`didOpen`, `didChange`, `didClose`) and gets typed queries:

```rust
impl Server {
    pub fn completion(&self, uri: &str, pos: Position) -> Vec<CompletionItem>;
    pub fn hover(&self, uri: &str, pos: Position) -> Option<Hover>;
    pub fn definition(&self, uri: &str, pos: Position) -> Vec<Location>;
    pub fn symbols(&self, uri: &str) -> Vec<DocumentSymbol>;
    pub fn diagnostics(&self, uri: &str) -> Vec<retex_diag::Diagnostic>;
}
```

The types are retex-lsp's own small structs, not the `lsp-types`
crate's, to keep that dependency and its version changes out of
retex's public API. `lint::file_hints` is documented as the entry point
for text held in memory.

## R10: done (2.0.0)

All 20 crates are on crates.io since 2.0.0 (2026-11-22), `retex` and
`retex-lsp` included. Hosts depend on `retex = "2"`.

## Summary

| R | What | Phase | Status |
|---|---|---|---|
| R1 | SyncTeX, symbols, fixes, written files | 1 | done (2.1.0) |
| R2 | Cancelling | 2 | planned |
| R3 | Progress callback | 1 (draft PDF: 2) | done (2.1.0) |
| R4 | Confinement, unsaved buffers | 2 | planned (OS sandbox and `roots`, overlay; no file trait) |
| R5 | No process-global state | 2 | planned (a worker per project) |
| R6 | Preamble snapshots | 2 | planned |
| R7 | SyncTeX reader | 3 | done (2.1.0) |
| R8 | Typed language server queries | 4 | planned |
| R9 | wasm32-unknown-unknown | 1 | done (2.1.0) |
| R10 | crates.io | | done (2.0.0) |
| R11 | Fragments | 3 | planned |
| R12 | Identity, halt on error, draft images, clean | 1 | done (2.1.0) |
