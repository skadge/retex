# The embedding API: target design

Status of this note: the plan agreed with TeXCraft on 2026-11-22, in
answer to `texcraft/docs/retex-changes.md` (R1 to R12; R13 to R17 came
later). It describes the API that programs embedding retex will get, so
that they can plan against it while it is built. Each item has a
status: **done** (in `main`, with the version it ships in), **in
progress**, or **planned**. Names and signatures of planned items may
still change; done items follow semver from the release that ships
them.

## For hosts: API changes in 2.1.0

This section lists what changes for a program that embeds retex 2.0.0
when it moves to 2.1.0, and can be handed to a host's developers as it
is. The phases below give
the reasons and the details.

### New in `retex::Retex` (in process)

```rust
// Options (all default off / Auto).
Retex::synctex(self, on: bool) -> Retex          // SyncTeX data, uncompressed
Retex::symbols(self, on: bool) -> Retex          // the language server's `symbols` record
Retex::identity(self, i: Identity) -> Retex      // Identity::{Auto, LuaLatex, PdfLatex}, #[non_exhaustive]
Retex::halt_on_error(self, on: bool) -> Retex    // -halt-on-error
Retex::draft_images(self, on: bool) -> Retex     // graphicx's `draft`: images as framed boxes; a PDF is written
Retex::texinputs(self, path: impl Into<String>) -> Retex  // TEXINPUTS for this build (--texinputs), kpathsea syntax
Retex::on_progress(self, f: impl FnMut(Progress) + Send + 'static) -> Retex

Retex::cancel_token(self, t: CancelToken) -> Retex

// Builds that also return the outputs of a failed build.
Retex::compile_outcome(&self, source: &str) -> Outcome
Retex::compile_file_outcome(&self, path: impl AsRef<Path>) -> Outcome
#[non_exhaustive]
pub struct Outcome { pub result: Result<Document, Error>, pub outputs: Arc<Outputs>, pub cancelled: bool }

// Cancelling, from any thread.
CancelToken::new() -> CancelToken      // Clone, Send, Sync
CancelToken::cancel(&self)
CancelToken::is_cancelled(&self) -> bool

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

A cancelled build stops at the end of the macro TeX expands (or, in
Lua code, within a few million instructions) and runs no further pass
and no BibTeX, biber or makeindex. Its `Outcome` has `cancelled` set
and `result` an `Error::Failed` whose diagnostic says `the build was
cancelled`. Cancelling takes 0.1 to 0.2 s in the tests. With a token,
Lua code runs with a count hook, which slows pure Lua loops by a
quarter to a half; without one, there is no hook.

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

### The worker process

`retex worker` and its Rust client `retex::Worker` build documents of
a project on request, in a separate process. They keep the preamble
snapshot and page checkpoints of `--watch` between builds, overlay
unsaved editor buffers on the project's files, and cancel builds.

```rust
WorkerConfig::new() -> WorkerConfig    // #[non_exhaustive], public fields:
    program: Option<PathBuf>           //   `retex` on the PATH by default
    cache_dir: Option<PathBuf>         //   RETEX_CACHE
    texlive_year: Option<u16>          //   RETEX_TL
    downloads: Downloads               //   Downloads::{Settings, Always, Never}
    sandbox: Option<Sandbox>           //   Landlock, Seatbelt, AppContainer (see below)
Sandbox::new(projects) -> Sandbox      // #[non_exhaustive], public fields:
    projects: Vec<PathBuf>             //   read and written
    read: Vec<PathBuf>                 //   read only, besides the system's and the TeX trees
Worker::confinement(&self) -> Confinement   // Confinement::{None, Full, FilesOnly}, #[non_exhaustive]
Worker::spawn(config: WorkerConfig) -> Result<Worker, Error>
Worker::build(&self, request: BuildRequest) -> Result<BuildHandle, Error>   // returns at once

BuildRequest::new(dir, main) -> BuildRequest    // public fields:
    dir: PathBuf                       //   the project (made absolute)
    main: String                       //   relative to dir
    options: Retex                     //   synctex, symbols, identity, halt_on_error,
                                       //   draft_images, passes, shell_escape, texinputs
                                       //   (after the overlay; the latexmkrc's search
                                       //   paths are part of the session key)
    overlay: Vec<(String, String)>     //   unsaved buffers: name relative to dir, text

BuildHandle::cancel(&self)
BuildHandle::wait(self) -> Outcome
BuildHandle::wait_with_progress(self, f: impl FnMut(Progress)) -> Outcome

retex::worker_entry() -> Option<ExitCode>   // for `program` = the host's own executable
```

* One worker runs one build at a time. A build request while a build
  runs cancels it; its handle's `Outcome` has `cancelled` set. A host
  with several projects open uses a worker per project, each with its
  own cache, TeX Live year and download policy if it wants.
* The worker keeps a child process (`retex --serve`) per project,
  main file and options, for the last three used, each with its
  preamble snapshot. A build whose
  preamble and the files read before `\begin{document}` are unchanged
  starts from it: in the tests, a rebuild of an article after a change
  in an included file takes about 50 ms, against 200 ms for the first
  build. A fourth combination of main file and options ends the child used
  least recently.
* Overlaid files are written to `<dir>/.retex/overlay/<job>/`, which is
  searched before the project (`TEXINPUTS`, `BIBINPUTS`); the project's
  own files are not touched. Files no longer overlaid are removed from
  there. Diagnostics and SyncTeX name an overlaid file as the project's
  file (`body.tex`, not `.retex/overlay/paper/body.tex`).
* Build files go to `<dir>/.retex/worker-<job>/`. The `Document`'s
  PDF, SyncTeX data, log and `written` files are read from there after
  the build; the build directory stays, so the next build reuses the
  `.aux` and the other files.
* A cancel stops the build within about 0.1 s. A pass that does not
  stop within 2 s (Lua code in a long loop) is killed, and the build
  ends cancelled; if the child does not answer within 4 s, the worker
  ends it and the next build starts a new child (without the
  snapshot). A cancelled pass may leave a partial `.aux`; the next
  build then runs one more pass.
* `Downloads::Settings` follows retex's settings; without a terminal, a
  setting of `ask` does not download. `Always` downloads what is
  missing, `Never` is `--offline`.
* A host that embeds retex in its own executable sets
  `program: Some(std::env::current_exe()?)` and calls
  `retex::worker_entry()` first in `main`; it returns `Some(code)` in
  the worker's processes, which then exit with it.
* On Windows, without `fork`, every build runs from the start.
* A worker with a `sandbox` confines its builds and the programs they
  run before it reads its first request. On Linux (Landlock) and macOS
  (Seatbelt) it confines itself, and its children inherit the rules; on
  Windows it starts its children in an AppContainer (see "Confinement
  (R4)" below). Its builds write only in the projects and retex's
  caches, and read there,
  in `read`, in the system's directories (`/usr`, `/etc`, `/opt`,
  `/proc`, ...), in the TeX trees kpathsea finds and the user's
  (`~/texmf`, `~/.texlive*`), and in the user's font directories. It
  connects only to TCP ports 80 and 443, and only when downloads are
  not `Never`. Build requests for a directory outside `projects` fail
  with `Error::InvalidArgument`; the shell escape is off whatever the
  options say; `TMPDIR` is a folder in the cache. A file outside the
  rules is not found: `\input` reports `file ... not found`, Lua's
  `io.open` returns `nil`. `Worker::spawn` fails where the sandbox
  cannot be set up (Linux kernels before 5.13 or without Landlock
  enabled, other systems than Linux, macOS and Windows).
  `confinement()` is `FilesOnly` on Linux kernels before 6.7, which
  cannot restrict the network, and on Windows with downloads allowed,
  where the container may connect to any port. The macOS and Windows
  sandboxes are untested on those systems (see below).

### Fragments

```rust
Worker::fragments(&self, dir: impl AsRef<Path>, preamble: &str, fragments: &[Fragment])
    -> Result<(Document, Vec<Typeset>), Error>
pub struct Fragment { pub id: u64, pub source: String, pub mode: FragmentMode }
FragmentMode::{InlineMath, DisplayMath, Text { width_pt: f32 }}     // #[non_exhaustive]
pub struct Typeset {                                                 // #[non_exhaustive]
    pub id: u64,
    pub page: Option<u32>,        // from 0; None when the fragment has errors or was not typeset
    pub width_pt: f32, pub height_pt: f32, pub depth_pt: f32,
    pub diagnostics: Vec<Diagnostic>,   // lines from the fragment's first line, no file
}
```

Each fragment is typeset on a page of its own, as tight as its box
(`preview` with `tightpage` and no border): the page is `width_pt`
wide and `height_pt + depth_pt` high, with the baseline `depth_pt`
above its bottom edge. `InlineMath` is `$...$`, `DisplayMath` is
`$\displaystyle ...$` (several lines with amsmath's `aligned` or
`gathered`), `Text` a `minipage` of the given width. `preamble` is the
part of a document before `\begin{document}` (`\documentclass{article}`
is added when it has none); `dir` is the build's current directory,
where the preamble's own files are found, and the generated document is
written to `dir/.retex/fragments/`. In a sandbox, `dir` must be one of
the projects.

An error in a fragment is in its `diagnostics` and leaves the others
unchanged. A fragment with unbalanced braces is not typeset, as it
would change the fragments after it; an error that ends the build
(`\end{document}` in a fragment) leaves the fragments after it without
a page. The pages are in `Document`: `render` draws them, `to_svg`
converts them.

The preamble's snapshot is kept, so a later call with the same preamble
runs only the fragments: in the tests, 50 display formulas take 130 ms
after the first call. Fragments are a function of the Rust client.
Hosts in other languages get the same result from a `build` request of
a document they generate (one `preview` environment per fragment, and
the box's dimensions written to the log with `\immediate\write-1`).
After 2.3.0, the generation of that document and the reading of its
results are in the crate `retex-fragments` (also `retex::fragments`),
which builds for `wasm32-unknown-unknown`: see "For hosts: API changes
after 2.3.0".

The protocol on the worker's stdin and stdout is in the section
"Phase 2" below, for hosts in other languages.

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
`retex-image`, and `retex-pdf`, `retex-pdf-reader`, `retex-kpath` and
`retex-font` under them, work on `wasm32-unknown-unknown`: no threads, process ids or
clock readings in their non-test code. CI checks it.

## For hosts: API changes in 2.14.6

```rust
pub struct Diagnostic {
    // ...
    pub category: Option<Category>,   // what it is about, for grouping
}
#[non_exhaustive]
pub enum Category {
    Layout,         // TeX's bad boxes; a hint about the place of a float
    References,     // labels undefined, defined twice, changed
    Citations,      // citations, the bibliography, BibTeX and biber
    Files,          // packages, images, input files not found or not readable
    Fonts,          // fonts and font shapes not found or replaced
    Commands,       // commands and environments undefined or defined wrongly
    Structure,      // braces, formulas, environments, lists, tables
    Packages,       // options, obsolete packages, the order of loading
    Typography,     // quotes, dashes, spaces (hints)
    Accessibility,  // the accessibility checks
    Print,          // the print checks, PDF/X
}
Category::ALL: &[Category]
Category::id(self) -> &'static str    // "layout", ... as in the JSON records
Category::from_id(&str) -> Option<Category>
```

- Errors, warnings and hints have categories; the notes that a document
  writes do not. The category comes from the rule that recognises the
  message, so it does not depend on the wording, which retex changes
  between versions.
- A bad box (an overfull or underfull line or page) has the category
  `Layout` and still the severity `Warning`: a host that counts warnings
  by their severity counts what it did.
- `None` means that retex does not say. More categories may be added.
- `Diagnostic` is not `#[non_exhaustive]`: a host that builds one with a
  struct literal has to add `category: None`.
- Through the worker, and in the JSON records, the field is `category`
  (`"layout"` or `null`). The `finished` record has `bad_boxes`; its
  `warnings` still include them.

## For hosts: API changes in 2.5.0

In `main`, not yet released. From TeXCraft's requests for its browser
build (R14 to R17). They concern the WebAssembly module
(`cargo xtask wasm`) and its command line; `retex::Retex`, the worker
and its protocol are unchanged.

```text
--draft-images                      graphicx's draft option (R15)
PWD=/project/paper                  the module's current directory (R16)
RETEX_REPOSITORY=/tlnet             a directory the host serves: downloads (R14)
seed/version.txt                    retex 2.4.1 / texlive 2025 / tree <hash> (R17)
```

### Missing files from the host (R14): done

The module is built with the cargo feature `download`, and runs native
retex's miss hook: a file that kpathsea does not find is looked up in
TeX Live's package database, the package that holds it is fetched,
checked and unpacked into `$RETEX_CACHE/texlive/<year>/`, and the
lookup returns the file, so the build goes on. The module has no
network, so its repository is a directory, named by `RETEX_REPOSITORY`,
that the host serves:

```text
$RETEX_REPOSITORY/tlpkg/texlive.tlpdb.sha512       the database's checksum
$RETEX_REPOSITORY/tlpkg/texlive.tlpdb.sha512.asc   its signature
$RETEX_REPOSITORY/tlpkg/texlive.tlpdb.xz           the database: once a year, kept in the cache
$RETEX_REPOSITORY/archive/<package>.tar.xz         a package: once
```

These are the paths of a TeX Live repository (tlnet), so the host maps
the directory onto a mirror: when the module opens a file under it
(`path_open`), the host fetches the same path from the mirror and
answers with its bytes, or with `ENOENT` when the mirror has no such
file. For the module the open is synchronous; a host in a Web Worker
blocks in it with a synchronous `XMLHttpRequest`, or with
`Atomics.wait` while another worker fetches. The module only reads
under the directory, each file once (an archive that fails is asked
for a second time, as natively, since a mirror may be in the middle of
an update). The mirror must be of the tree's TeX Live year (the
`texlive` line of `seed/version.txt`, or the module's `--version`):
tlnet for the current year,
`historic/systems/texlive/<year>/tlnet-final` for an earlier one. A
database of another year is refused with a warning.

What the module does with them is what native retex does
(`docs/design/package-download.md`): the database's signature is
checked against TeX Live's key, which the module holds, and the
database against the signed checksum; an archive against the size and
SHA-512 the database gives; only the run-time files the database lists
are unpacked. Only a name that a package of the database holds is
fetched, so the probes of a build for optional files
(`\IfFileExists{foo.cfg}`, font fallbacks) cause no request. A build
fetches at most 200 MB. Each download is reported as a
`package-download` record with `--message-format=json` (`package`,
`year`, `bytes`, `file`, `repository`), or a line on stderr. When the
host keeps `$RETEX_CACHE/texlive/` between builds, a package is fetched
once: later builds find its files there without opening the
repository.

The costs, measured in Node 22 with `web/wasi.js`: the first build with
`RETEX_REPOSITORY` reads and indexes the database (2.7 MB, 20 MB
unpacked) in about 5 s, once per cache. Afterwards a build reads the
index from the cache (9 MB) at its first miss, which every LaTeX
document has (the kernel's probes for optional files): 0.4 s more for a
plain article (0.83 s instead of 0.46 s). A build resumed from a
preamble snapshot does not repeat the preamble's probes. The module
grows from 20.9 to 21.1 MB (the xz and tar readers, SHA-512, the
signature check).

Without `RETEX_REPOSITORY`, or with a URL in it, downloads are off and
a missing file stays missing, as before; the diagnostic says "package
downloads are off (no repository directory in RETEX_REPOSITORY)".
The module imports nothing new, so a host that does nothing runs it
unchanged.

Why a directory and not an import (`retex.missing(name, format,
dist_path)`, as TeXCraft proposed):

* A WebAssembly import cannot be optional: a module that imports
  `retex.missing` does not instantiate on a host that does not provide
  it, so every existing host (retex's site and `web/prebuild.mjs`,
  TeXCraft's current host) would have to add it in the same release,
  as they added `retex.snapshot`. A separate module build with the
  import would avoid that, at the price of two modules to build and
  ship.
* The lookup stays in the module, where native retex has it: the host
  needs no package database, no xz, no tar and no checksums, only a
  mapping from a directory to a URL. The checks make the mirror
  untrusted, as natively. With an import, each host would map names to
  packages itself, and the module would ask it about every probe.
* Any WASI host whose file system can fetch on open can serve it.
  retex's site does since 2026-11-28, from the CORS-enabled mirror
  `texlive.texcraft.online` (`web/worker.js`, `browser.md`).

Tested in Node with a stub host over `web/wasi.js` that serves the
directory from a local copy: with the test repository of
`retex-texlive` (its own key, through `RETEX_TEXLIVE_KEYRING`), and
with TeX Live 2025's signed database and the archives of `epigraph`,
`nextpage` and `kantlipsum`, a document using `epigraph` and
`kantlipsum` is built, its three packages fetched in one build and none
in the next. Without `RETEX_REPOSITORY`, a document using the test
repository's package fails as before, and the host is asked for
nothing. `web/prebuild.mjs` builds the site's examples with the new
module as before.

TeXCraft's side: build its module with `--features download` (as
`cargo xtask wasm` now does), set `RETEX_REPOSITORY` and serve that
directory in `texcraft-wasi`'s `path_open`, keep `RETEX_CACHE` between
builds, and find a mirror that answers with CORS headers.

### Draft images on the command line (R15): done

`--draft-images` draws the images as framed boxes with their names
(graphicx's `draft` option, given before the document), as
`Retex::draft_images(true)` does; the PDF is written. The worker now
passes this option for `draft_images`. LuaTeX's prefixes `-dra` to
`-draft` still mean `-draftmode`. In the module, a page with a 300 by
300 pixel PNG gives a PDF of 4 KB with the option and 273 KB without.

### The current directory (R16): done

The module takes its current directory from `PWD` at its start: a
host that puts the project at `/project` and the main document in
`/project/paper/main.tex` runs it with `PWD=/project/paper` and
`main.tex`. Relative names are then taken from that directory: the main
file, `\input{../shared/macros}` and kpathsea's search of `.`, the
outputs (`main.pdf`, the log, `-output-directory=out`) and the build
directory `.retex/`. Absolute names are unchanged (the tree in
`/texlive`, `RETEX_CACHE`). A `PWD` that is no directory leaves the
build in `/`, with a warning. Without `PWD` nothing changes. The
memory image of a preamble snapshot holds the directory, so a host
that keys its snapshots by main file and arguments adds `PWD` to the
key.

`PWD` and not a `--cwd DIR` option: it is the variable that names the
current directory for POSIX programs, a WASI host already passes an
environment, and an option would have no use natively, where a program
runs in its directory. Natively, `PWD` is not read. The directory is
changed with `chdir`, which wasi-libc emulates (WASI has no current
directory of its own); Rust's standard library and the Lua interpreter
resolve relative names through that same libc, so both see it.

Tested in Node over `web/wasi.js`: `/project/paper/main.tex` with
`\input{../shared/macros}` and `\input{sec}`, built with
`PWD=/project/paper`, writes `main.pdf` and `.retex/` in
`/project/paper` and nothing in `/`; with `-output-directory=out` (a
directory that exists, as with lualatex) the PDF goes to
`/project/paper/out`; `PWD=/nosuch` warns and builds in `/`.

### Which retex made the site's caches (R17): done

Since retex's site has no TeX tree (2026-11-28: its module makes its
own from packages downloaded through `RETEX_REPOSITORY`, see
`browser.md`), it has no seed and no `seed/version.txt`; a host that
builds a seed from a tree of its own (TeXCraft's `cargo xtask
tree-site`) writes the file as described here. Until then,
`cargo xtask wasm --site` (`web/prebuild.mjs`) wrote
`seed/version.txt` beside `seed/index.txt`:

```text
retex 2.4.1
texlive 2025
tree 597fb3467de0a7e0
```

`retex` is the version the module gives (the second word of
`retex --version`): `2.4.1` for a release, `2.4.1+5e06f13` for a build
of another commit. `texlive` is the TeX Live year of the site's tree,
and `tree` the first 16 hexadecimal digits of the SHA-256 of
`tree/index.txt`. A host can use the seed when its module gives the
same version and it serves the site's tree, at the paths and with the
environment of `web/tree.js` (`ENV`: the tree in `/texlive`, the cache
in `/cache`). The format records the version too, and the module makes
it again when it differs, so a mismatch only costs the download and a
format build.

Tested with `cargo xtask wasm --site` at this change: the file says
`retex 2.4.1+5e06f13`, `texlive 2025` and `tree 597fb3467de0a7e0`, and
the version is the one the site's module gives.

## For hosts: API changes after 2.3.0

In `main`, not yet released.

### Typed language server queries (R8)

For hosts that embed `retex_lsp::Server` in process. Documents are
still opened, changed and closed with `Server::handle` (JSON-RPC
`didOpen`, `didChange`, `didClose`), and builds go through it as
before; the queries below answer without JSON.

```rust
impl Server {
    pub fn completion(&self, uri: &str, pos: Position) -> Vec<CompletionItem>;
    pub fn hover(&self, uri: &str, pos: Position) -> Option<Hover>;
    pub fn definition(&self, uri: &str, pos: Position) -> Vec<Location>;
    pub fn references(&self, uri: &str, pos: Position, with_declaration: bool) -> Vec<Location>;
    pub fn symbols(&self, uri: &str) -> Vec<DocumentSymbol>;
    pub fn diagnostics(&self, uri: &str) -> Vec<Diagnostic>;
    pub fn code_actions(&self, uri: &str, range: Range) -> Vec<CodeAction>;
}

// retex_lsp::types. Lines from 0; `character` counts characters (UTF-32),
// whatever position encoding the LSP client negotiated.
pub struct Position { pub line: u32, pub character: u32 }      // Position::new
pub struct Range { pub start: Position, pub end: Position }    // Range::new, end excluded
pub struct TextEdit { pub range: Range, pub new_text: String } // TextEdit::new
pub struct Location { pub uri: String, pub range: Range }      // #[non_exhaustive], Location::new
pub struct CompletionItem {                                    // #[non_exhaustive]
    pub label: String,                 // \textbf, sec:intro
    pub kind: CompletionKind,          // Macro, Command, Environment, Label, Citation
    pub detail: String,
    pub documentation: Option<String>, // Markdown
    pub filter_text: Option<String>,
    pub insert_text: String,           // replaces `range`
    pub snippet: bool,                 // `$1` tab stops; only if the client said it takes snippets
    pub range: Range,
}
pub struct Hover { pub markdown: String, pub range: Option<Range> }   // #[non_exhaustive]
pub struct DocumentSymbol {                                    // #[non_exhaustive]
    pub name: String, pub detail: String,   // the title, the command (\section)
    pub kind: SymbolKind,                   // Section
    pub range: Range, pub selection_range: Range,
    pub children: Vec<DocumentSymbol>,
}
pub struct Diagnostic {                                        // #[non_exhaustive]
    pub range: Range,
    pub severity: Severity,            // Error, Warning, Hint (the lint), Note (\typeout)
    pub origin: Option<String>,
    pub message: String, pub notes: Vec<String>, pub help: Vec<String>,
    pub fixes: Vec<Fix>,
    pub placed: bool,                  // the build gave its line
    pub spanned: bool,                 // `range` is the text it is about, not its line
}
pub struct Fix { pub title: String, pub edit: TextEdit }      // #[non_exhaustive]
pub struct CodeAction {                                        // #[non_exhaustive]
    pub title: String,
    pub kind: CodeActionKind,          // QuickFix, FixAll
    pub edits: Vec<TextEdit>,          // in the document of the request
    pub diagnostic: Option<Diagnostic>,
    pub preferred: bool,
}
// The enums are #[non_exhaustive].
```

The queries answer about open documents (`didOpen`), except
`diagnostics` and `code_actions`, which also cover files a build
reported on. A host whose positions count UTF-16 code units converts
them with `retex_lsp::text::Encoding::Utf16.chars(line, units)` and
`units(line, chars)`. The JSON answers are the same as before, with
three changes: a hover has a `range`, and `definition` and
`references` answer with an array (empty instead of `null`).

### Fragments in the browser

A new crate, `retex-fragments` (also `retex::fragments`), with the
generation of the fragments' document and the reading of its results
that `Worker::fragments` did inside `retex`. It has no dependencies and
no I/O, and builds for `wasm32-unknown-unknown` (CI checks it with the
other browser crates), so a web host links it beside `retex-lsp` and
runs it around a build of the WASI module (TeXCraft's open point 1
after 2.1.0).

```rust
pub struct Fragment { pub id: u64, pub source: String, pub mode: FragmentMode }
FragmentMode::{InlineMath, DisplayMath, Text { width_pt: f32 }}     // #[non_exhaustive]

Batch::new(preamble: &str, fragments: &[Fragment]) -> Batch
Batch::text(&self) -> &str               // the document
Batch::file_name(&self) -> &str          // "<16 hex digits>.tex", a hash of the preamble
Batch::len(&self) -> usize;  Batch::is_empty(&self) -> bool
Batch::lines(&self, i: usize) -> Option<RangeInclusive<u32>>   // fragment i's lines in the document
Batch::locate(&self, file: Option<&str>, line: Option<u32>) -> Option<(usize, u32)>
Batch::results(&self, log: &str, pages: u32, diagnostics: &[DiagnosticRef]) -> Vec<FragmentResult>

DiagnosticRef::new(file: Option<&str>, line: Option<u32>, error: bool)   // #[non_exhaustive]
pub struct FragmentResult {                                              // #[non_exhaustive]
    pub id: u64,
    pub page: Option<u32>,                // from 0; None with errors or not typeset
    pub width_pt: f32, pub height_pt: f32, pub depth_pt: f32,
    pub refused: Option<&'static str>,    // UNBALANCED: braces, not typeset
    pub diagnostics: Vec<FragmentDiagnostic>,
}
pub struct FragmentDiagnostic { pub index: usize, pub line: u32 }        // #[non_exhaustive]
braces_balanced(source: &str) -> bool
```

`DiagnosticRef` is the part of a diagnostic the crate reads: the `file`
and `line` of a `diagnostic` record of `--message-format=json`, and
whether its `severity` is `error`. A `FragmentDiagnostic` is the
`index` of a diagnostic in the slice given to `results` and its `line`
counted from the fragment's first line, so the host keeps its own
records (message, help, fixes) and renumbers only their line. A
fragment refused for its braces has `refused` set; this error is not
among the build's diagnostics. A diagnostic in a file of the preamble
(a package, the class) is in no fragment's list. `locate` maps one
place of the document to a fragment and a line in it, for a host that
reads diagnostics one by one.

A web host, with the module's file system and its run in its own code:

```rust
use retex_fragments::{Batch, DiagnosticRef, Fragment, FragmentMode};

let batch = Batch::new(preamble, &fragments);
// 1. The document, in the WASI file system (the project's directory).
wasi_fs.write(batch.file_name(), batch.text().as_bytes());
// 2. One pass of the module, as for any build: it resumes from the memory
//    image of the same main file and arguments when there is one.
let stdout = run_module(&["--message-format=json", "--passes=1", batch.file_name()]);
// 3. The records, and the log the `finished` record names.
let records: Vec<serde_json::Value> =
    stdout.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
let diagnostics: Vec<&serde_json::Value> =
    records.iter().filter(|r| r["type"] == "diagnostic").collect();
let finished = records.iter().find(|r| r["type"] == "finished").unwrap();
let pages = finished["pages"].as_u64().unwrap_or(0) as u32;
let log = wasi_fs.read_to_string(finished["log"].as_str().unwrap());
// 4. The results.
let places: Vec<DiagnosticRef> = diagnostics
    .iter()
    .map(|d| DiagnosticRef::new(
        d["file"].as_str(),
        d["line"].as_u64().map(|l| l as u32),
        d["severity"] == "error",
    ))
    .collect();
for r in batch.results(&log, pages, &places) {
    // r.page is the page of the PDF to draw (pdf.js, or retex-svg);
    // r.diagnostics[k].index is a record of `diagnostics`, at
    // r.diagnostics[k].line of the fragment.
}
```

The file name depends on the preamble only, so a second batch after the
same preamble has the same main file and arguments, and the module
resumes from its memory image at `\begin{document}`: only the fragments
run, as with the worker's snapshot. The page of a fragment is its index
in the batch. Each fragment has a page in the PDF, a refused one too
(an empty box), unless an error ends the build before it.

`retex::Worker::fragments`, `retex::Fragment`, `retex::FragmentMode`
and `retex::Typeset` are unchanged: `Fragment` and `FragmentMode` are
now the crate's types, re-exported.

## For hosts: API changes in 2.3.0

From TeXCraft's points after integrating 2.2.0:

```rust
BuildHandle::canceller(&self) -> BuildCanceller     // Clone + Send + Sync
BuildCanceller::cancel(&self)

Progress::Draft { pass: u32, pdf: Vec<u8> }        // the PDF of a pass that is not the last

// PDF/X and the print checks (R13), in process and through the worker.
Retex::pdfx(self, PdfX) -> Retex                    // PdfX::{X4, X1a}, #[non_exhaustive]
Retex::bleed_mm(self, f32) -> Retex
Retex::crop_marks(self, bool) -> Retex
Retex::output_intent(self, impl Into<String>) -> Retex   // FOGRA51, GRACoL, or FILE.icc
Document::pdfx(&self) -> Option<&[u8]>             // also on Outputs
Document::print_checks(&self) -> &[PrintCheck]
Document::pdfx_rules(&self) -> &[PdfxRule]
Document::accessibility_checks(&self) -> impl Iterator<Item = &Diagnostic>
pub struct PrintCheck {                             // #[non_exhaustive]
    pub kind: String,          // low-resolution, ink-coverage, hairline, near-trim, no-bleed, ...
    pub title: String,         // the check in words, with its limit
    pub severity: Severity,
    pub page: u32,             // from 0
    pub area: synctex::Rect,   // PDF points from the top left, the page as designed
    pub count: u32,
    pub value: f64,            // ppi, total ink (1.0 = 100 %), points
    pub limit: Option<f64>,
    pub detail: Option<String>,
    pub file: Option<String>, pub line: Option<u32>,   // the source place
    pub image: Option<String>,                         // the image file
}
pub struct PdfxRule { pub rule: String, pub problems: Vec<String> }   // #[non_exhaustive]

// Every check of the list `--verbose` prints, passes included (#72, 2.9.0).
Document::checks(&self) -> &[Check]                // also on Outputs
pub struct Check {                                  // #[non_exhaustive]
    pub section: CheckSection, // Standard, Print, Accessibility
    pub id: String,            // stable: fonts, low-resolution, image-alt-text, ...
    pub title: String,         // as the list prints it
    pub status: CheckStatus,   // Passed, Note, Warning, Error, NotRun
    pub reason: Option<String>,        // why it did not run
    pub findings: Vec<Diagnostic>,     // the build's diagnostics of the check
    pub print_checks: Vec<PrintCheck>, // a print check's findings on the pages
}
```

The records behind them, for programs in other languages: `draft`
(`pass`, `output`, `pages`, after each pass that is not the last), and
with a PDF/X, `pdfx` (`file`, `variant`, `rules`) and one `print_check`
per finding, with the fields of `PrintCheck` (`page` from 1). The
accessibility checks are diagnostics of origin `accessibility`, as
before. Since 2.9.0 a `check` record follows for each check of the
list (`section`, `check`, `title`, `status`, `reason`, `findings`);
the diagnostics carry their check's name as the fact `check`, set where
they are made, so that no finding is matched by its message.

1. **Cancelling a build another thread waits on.** `canceller` gives a
   handle that cancels the build from any thread while
   `wait_with_progress` holds the `BuildHandle`: an interface's Stop.
   For a worker build it sends the worker's `cancel`, so the worker and
   its preamble snapshot stay; for `Retex::spawn`, it sets the build's
   cancel token. Cancelling a build that has ended does nothing.
2. **SyncTeX.**
   * Inverse search takes the file most of a line's glue and kerns come
     from, not the line box's: the last paragraph of a file read with
     `\input`, whose lines TeX ends in the including file, goes to its
     own file (`sections/intro.tex`, not `main.tex`).
   * Forward search from a line before everything its file puts on the
     pages (the preamble, before `\begin{document}`) gives no place; a
     line without output after that still gives the nearest output
     below or above it.

## For hosts: API changes in 2.2.0

From the points TeXCraft raised after integrating 2.1.0 (its
`docs/retex-changes.md`, "From the 2.1.0 integration"):

```rust
// 1. Builds the host starts (retex-lsp).
retex_lsp::server::Server::start_build(&mut self, main: &str, dir: Option<&str>)
    -> (BuildId, Vec<Output>)     // then Input::Records(id, ..) and Input::Finished(id)

// 2. A title for each fix.
retex::Fix { column, end_column, replacement, title: Option<String> }   // `Use \textbf`
retex_diag::Fix { start, end, replacement, title: Option<String> }
retex_diag::Fix::new(start, end, replacement) -> Fix;  Fix::titled(self, title) -> Fix
retex_diag::fix_title(help: &str) -> Option<String>

// 3. Pixels for hosts.
retex_image::decode_rgba8(data: &[u8]) -> Result<retex_image::Rgba8, retex_image::Error>
pub struct Rgba8 { pub width: u32, pub height: u32, pub data: Vec<u8> }   // RGBA, alpha not premultiplied
retex::render_pdf(pdf: &[u8], page: u32, options: &RenderOptions) -> Result<Image, Error>

// 4. Builds in process with a handle.
Retex::spawn(&self, source: &str) -> BuildHandle
Retex::spawn_file(&self, path: impl AsRef<Path>) -> BuildHandle
```

1. `start_build` registers a build the host started on its own schedule:
   the records that follow are taken as those of a build the server
   asked for, and the builds of the same main file it replaces are
   returned as `Output::Cancel`, as when the server asks for a build.
   Nothing changes for builds the server asks for.
2. A fix's `title` says what it does in a few words, for a menu. The
   engine's "did you mean" fixes have `Use \textbf`; the hints' fixes
   have the first clause of their help (`Write ``quoted''`). It is also
   in the `fixes` of the JSON records (`"title"`, omitted when there is
   none), and the language server's code actions use it (before:
   `Change to “...”`, which is still the title of a fix without one).
   `retex::Fix` and `retex_diag::Fix` have one more public field: code
   that builds them with a struct literal adds `title: None`, or uses
   `Fix::new`.
3. `decode_rgba8` decodes PNG, JPEG (with zune-jpeg, which `retex-image`
   now depends on), GIF, WebP, TIFF and JPEG XL to 8-bit RGBA: grey and
   CMYK converted to RGB, 16 bits rounded to 8, alpha straight (not
   premultiplied; a host that draws premultiplied pixels converts). A
   PDF is not a raster in `retex-image`, whose renderer is in `retex`:
   `retex::render_pdf` draws a page of any PDF as `Document::render_with`
   draws a document's.
4. `spawn` and `spawn_file` start a build in process on a thread of its
   own and return the `BuildHandle` of `Worker::build`: `cancel`,
   `wait`, `wait_with_progress` (progress delivered on the waiting
   thread). The handle's progress and cancel replace an `on_progress`
   and a `cancel_token` set on the options.

## TeXCraft's open points after 2.1.0

Answers to the points of TeXCraft's `docs/retex-changes.md` (2026-11-22),
and corrections to what it expects of 2.1.0.

**Already in 2.1.0, contrary to that page.**

* `retex-synctex` is released with 2.1.0, not 2.3; navigation can use it
  now.
* The sandbox has no `roots`: `Sandbox::new(projects)` names the
  directories read and written, and `Sandbox::read` further read-only
  ones. The TeX trees, the system's directories, the user's fonts and
  retex's cache are added by the worker.
* A worker that does not stop a cancelled build within 4 s ends its
  child and reports the build as cancelled; the next build starts a new
  child. A host need not kill the worker for this. A host may still end
  a worker that does not answer at all (dropping `Worker` does it).

**Not in 2.1.0.** The draft PDF of R3 (the PDF of the first pass of a
first build, as a record) was planned with the worker and was not done.
Progress records come as planned; the preview has a PDF only at the end
of the build. Planned for a later release.

**1. Fragments in the browser** (done after 2.3.0: the crate
`retex-fragments`, in "For hosts: API changes after 2.3.0"). The
fragments of 2.1.0 are a document
that the Rust client generates and builds, then the log it reads; the
worker adds only the snapshot. In the browser, the WASI module already
resumes from its memory image at `\begin{document}`, so the same
document built there gets the same reuse. The plan is to move the
generation of that document and the reading of its results out of
`retex::Worker` into a small crate that compiles to
`wasm32-unknown-unknown` (as `retex-synctex` does): it makes the
document from the preamble and the fragments, and turns the build's log
and diagnostics into the `Typeset` results. `Worker::fragments` then
uses it, and TeXCraft's web host uses it around a build of the WASI
module. No new entry point in the module is needed. Planned for a later release.

**2. The worker protocol in the browser.** The records are already the
same: the WASI module writes those of `--message-format=json`, which
`retex worker` passes on with an `id`. The requests are not, and the
difference is in the transports: on the desktop, one process serves many
builds and holds the snapshots; in the browser, the Web Worker holds the
module's memory image and starts a build by instantiating it. A host
library that maps `build` to an instantiation (with the overlaid files
in the WASI file system) and `cancel` to ending the Web Worker gives one
protocol with two transports, on TeXCraft's side. A cancel that keeps
the memory image would need a flag the engine reads from memory shared
with the page; this is not planned yet.

**3. Overlay names.** Confirmed, and tested on `main`
(`crates/retex-cli/tests/worker.rs`, `protocol_overlays_and_end_of_input`):
names may contain subfolders (`chapters/intro.tex`); a file may exist
only in the overlay (a new, unsaved file); the main file may be
overlaid; a `.bib` file in the overlay is the one BibTeX and biber
read. Overlaid files are text; images cannot be overlaid.

**4. PDF/X and preflight in the embedding API (R13).** Accepted, for a
later release. The command line has the data already: each print check finds,
per kind and page, the number of objects, the worst value and the worst
object's area on the page, and for images the image object; the limit
is the check's. The plan:

* `Retex::pdfx(Variant)`, `bleed_mm(f32)`, `crop_marks(bool)`, and the
  output intent; the build writes both PDFs, as the command line does
  (`Document::pdfx() -> Option<&[u8]>`).
* `Document::print_checks() -> &[PrintCheck]`, with the kind, the
  severity, the page (from 0, as SyncTeX's), the area in PDF points, the
  count, the worst value and the limit, and the image's file name (the
  PDF writer knows which file each image object came from), plus the
  results of the PDF/X rules as they are reported now.
* The accessibility checks of `--accessible` in the same shape
  (`Document::accessibility_checks()`).
* The same as records of `--message-format=json`, so the worker and the
  web build report them too.

**5. Windows.** As that page says: worker builds run every pass from the
start there. The sandbox there is an AppContainer, written and
cross-compiled but not yet tried on Windows (see "Confinement (R4)").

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

### The process and its protocol: done (2.1.0)

`retex worker` reads requests on stdin and writes records on stdout,
one JSON object per line (`crates/retex-cli/src/worker.rs`). Requests:

```json
{"type":"build","id":7,"dir":"/home/u/thesis","main":"thesis.tex",
 "options":{"identity":"auto","synctex":true,"symbols":true,"halt_on_error":false,
            "draft_images":false,"passes":null,"shell_escape":false},
 "files":{"chapter1.tex":"...unsaved text..."}}
{"type":"cancel","id":7}
{"type":"shutdown"}
```

The option `checkpoints` (not set by the Rust client) limits the page
checkpoints of the build's process: `false` takes none, a number at
most that many (32 by default, as `RETEX_CHECKPOINTS`). Each is a
process holding some megabytes, so a host may turn them off for a long
document or when memory is short. They are named `retex-checkpt` in
process lists.

`id` is any JSON value, returned as it is. `dir` is an existing
absolute directory; the names in `files` are relative to it, without
`..`. The end of stdin is a `shutdown`.

The records of a build are those of `--message-format=json` (schema
version 2: `progress`, `diagnostic`, `symbols`, `finished`), each with
the build's `id`, then two of the protocol:

```json
{"type":"outputs","id":7,"dir":"/home/u/thesis/.retex/worker-thesis",
 "pdf":"/home/u/thesis/.retex/worker-thesis/thesis.pdf",
 "synctex":"/home/u/thesis/.retex/worker-thesis/thesis.synctex",
 "log":"/home/u/thesis/.retex/worker-thesis/thesis.log",
 "written":["thesis.aux","thesis.toc"]}
{"type":"done","id":7,"status":"ok"}
```

`pdf`, `synctex` and `log` are `null` when the build did not write
them; `written` names the other files the build created or changed,
relative to `dir`. `done` is the last record of a build; its `status`
is that of `finished` (`ok`, `errors`, `failed`, `cancelled`). A build
cancelled before it started (replaced by a newer request while another
ran) has only `done`. A request the worker cannot read gets an `error`
record (`message`, and `id` if it had one).

Diagnostics name files as the engine found them: relative to `dir`
or absolute, and an overlaid file under `.retex/overlay/<job>/`. The
Rust client makes names relative to `dir` and gives an overlaid file
the project's name.

The worker's environment sets the cache folder (`RETEX_CACHE`), the TeX
Live year (`RETEX_TL`), downloads (`RETEX_DOWNLOAD_ANSWER=yes`,
`RETEX_OFFLINE=1`) and the sandbox (`RETEX_SANDBOX`, JSON:
`{"write":[dirs],"read":[dirs],"network":false}`). Its first record is
`{"type":"ready","sandbox":null}` (or `"full"`, `"partial"`), or, when
it cannot confine itself, `{"type":"ready","error":"..."}`, after which
it exits. A refused build request gets an `error` record and `done`
with the status `failed`.

### The Rust API: done (2.1.0)

As in the section "For hosts" (`crates/retex-cli/src/worker_client.rs`).
It differs from the plan in three points. `wait` returns an `Outcome`,
whose `cancelled` field reports a cancel, as `Error` cannot gain a
variant before 3.0; progress comes through `wait_with_progress`; and
overlaid files are text (`String`), since TeX input from an editor is.
`Sandbox` names projects and read-only directories; the plan's
`Sandbox` was not specified further.

### Cancelling (R2): done (2.1.0)

The engine checks a flag where TeX's interrupt is checked (at the end
of each token list, so within one macro expansion), the process's
`INTERRUPT` flag or a build's `CancelToken`, and ends the pass with a
fatal error. The driver runs no further pass and no tool after a
cancelled one; the exit status is 130 and `finished` has the status
`cancelled`. In a library build with a token, Lua code runs with a
count hook (every 2^22 instructions) that raises an error once the
token is set. In the worker, the child receives `SIGUSR1` and forwards
it to the pass it forked; a pass still running 2 s later is killed.

Not done: checks between the rows of an image being decoded. In the
worker, the grace period bounds the wait.

### Preamble snapshots (R6): done (2.1.0)

The worker's child is `retex --serve`, the `--watch` machinery with
requests on stdin instead of file events (`crates/retex-cli/src/
serve.rs`): it forks at `\begin{document}`, keeps that process between
builds, and keeps the page checkpoints. The snapshot is reused when the
preamble and the files read before `\begin{document}` are unchanged.
Not available on Windows (no `fork`), where builds run from the start.

### Confinement (R4): Linux done (2.1.0); macOS and Windows written, untested

The worker confines itself with Landlock (`crates/retex-cli/src/
sandbox.rs`) before any other thread starts; its child processes
inherit the rules. This covers every way a build opens a file: TeX's
own files, Lua's `io` and C libraries, the font loader, and the
external programs (biber, Ghostscript). The rules are those of the
section "For hosts". In the tests, an article with fontspec and a
system font, biblatex with biber and a PNG image builds in a confined
worker as outside it; a file outside the rules is not found.

The engine treats a file that exists but cannot be opened as not found
(kpathsea checks that what it finds is readable), so that TeX reports
it; before, `\input` read such a file as empty.

The rules apply to three sets of directories (`sandbox::Plan`): the
system's (read, and their programs run), those of `read` (read), and
the projects with retex's caches (read and written). The caches are
the versioned cache and the TeX Live packages shared by retex's
versions (`texlive` beside it), where downloads go.

#### macOS: Seatbelt

The worker sets a Seatbelt profile on itself with `sandbox_init(3)`
from `libSystem`, as on Linux before its first build; the processes it
starts afterwards inherit it. The profile, in SBPL, is generated from
the plan (`sandbox::seatbelt_profile`):

* `(deny default)`, then the metadata of any file (Landlock does not
  restrict it either), reading in the system's and the `read`
  directories, reading and writing in the projects and caches, and
  `/dev/null`, `/dev/zero`, `/dev/random`, `/dev/urandom` and
  `/dev/dtracehelper` (which the dynamic loader opens).
* Forking, running programs from the system's directories only (retex
  itself, biber, Ghostscript; not from the projects), and signals
  within the sandbox (a cancel is `SIGUSR1` to the child).
* Reading `sysctl` values, and the Mach services of the C library for
  user names (`com.apple.system.opendirectoryd.libinfo`), its
  notifications and logging.
* With downloads allowed, TCP to ports 80 and 443 and the name
  resolver's socket (`/private/var/run/mDNSResponder`).

The system's directories are `/System` (with the shared cache of the
system's libraries), `/usr` (with MacTeX's `/usr/local/texlive`),
`/bin`, `/sbin`, `/opt` (Homebrew, MacPorts), `/Library/TeX`,
`/Library/Fonts`, `~/Library/Fonts`, `~/Library/texmf`,
`/private/etc` and `/private/var/db/timezone`, besides the common ones
(retex's directory, its settings, `~/texmf`, the TeX trees kpathsea
finds). Seatbelt compares resolved paths, so the directories are
resolved first (`/etc` is `/private/etc`, `/var` is `/private/var`).
The user's temporary directory (`/private/var/folders/...`) is not
granted, since `TMPDIR` points into the cache, as on Linux. A program
that asks the system for that directory (`confstr`) instead of reading
`TMPDIR` cannot write there.

`sandbox_init` with the text of a profile (`flags` 0) is deprecated,
and its profile language is not documented as a stable interface. It
is the only way for a program outside the App Store's sandbox to
confine itself without being started by `sandbox-exec`. If a later
macOS removes it, `Worker::spawn` with a sandbox fails with Seatbelt's
message. `confinement()` is `Full`.

#### Windows: an AppContainer

Microsoft's documentation describes three mechanisms that could serve.

* A job object limits a group of processes (their number, memory,
  time), not their files or network. It does not confine.
* A low-integrity token (`CreateRestrictedToken`,
  `SetTokenInformation(TokenIntegrityLevel)`) keeps a process from
  writing to objects of medium integrity, which all the user's files
  are. The projects and the cache would have to be labelled low
  integrity, after which every low-integrity process on the machine
  (a browser's sandboxed renderer, for one) could write there too. It
  does not restrict reading or the network.
* An AppContainer denies by default. A contained process opens a file
  only if its access list also grants the container's SID,
  `ALL APPLICATION PACKAGES` or one of the container's capabilities,
  and reaches the network only through capabilities (`internetClient`
  for the internet; nothing for the local network or this machine).
  The lists of Windows' directories and of `Program Files` grant
  `ALL APPLICATION PACKAGES` reading already.

retex uses an AppContainer, the only one of the three that restricts
reading and the network. A process cannot enter a container once it
runs, so the worker itself stays outside and starts its children
(`retex --serve`) in it with `CreateProcessW` and
`PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`; the processes they start
(biber, Ghostscript) are in the same container. The worker itself only
writes the overlaid files, in the projects, and starts no other
program.

The container is named after the rules (`retex.worker.` and a hash of
the directories), so that each set of projects has its own SID. When
it starts, the worker adds entries to access lists
(`SetEntriesInAclW`, `SetNamedSecurityInfoW`, inherited below each
directory; `sandbox::grant_plan`):

* for the container's SID, reading and writing (`Modify`) on the
  projects and the caches, and reading on the `read` directories;
* for `ALL APPLICATION PACKAGES`, reading on the TeX trees, the user's
  fonts (`%LOCALAPPDATA%\Microsoft\Windows\Fonts`), retex's settings
  and its program (the file alone, since its directory may be a large
  build directory). These are not private, and get the access that
  `Program Files` has.

A directory below one granted as much, or below Windows' and the
programs' directories, is not granted again, and a grant already in a
list (its own or inherited) is not made again. The grants stay after
the worker ends. A container SID is used only by a worker with the
same directories, which would make the same grants, so a grant left in
place gives no other process access. Each grant made is appended to
`sandbox-grants.txt` in the cache (the SID, `read` or `write`, the
path), and `icacls <path> /remove <SID> /T` removes it. The first grant
on a large TeX tree rewrites the list of every file below it, once.

Users can change the access lists of what they own. A TeX Live
installed for all users by an administrator (`C:\texlive`) belongs to
the administrators, and the grant fails; `Worker::spawn` then fails
with the `icacls` command an administrator runs once.

With downloads allowed, the container has `internetClient`, which
allows any port, and `confinement()` is `FilesOnly`. Without, it has
no capability and no network, and `confinement()` is `Full`. A cancel
on Windows ends the child process (`TerminateProcess`), as without a
sandbox; the programs it started are not ended with it.

#### What was tested

On Linux, unit tests of `sandbox.rs` check the profile generated for a
plan, the grant plan, the container's name and the quoting of the
command line. Both systems' code is cross-compiled and checked with
clippy (`cargo xtask cross`). Under Wine (10.0),
`CreateAppContainerProfile` returns `E_NOTIMPL`, so `Worker::spawn`
with a sandbox fails and `a_confined_worker` is skipped; Wine does not
check access lists either. What Wine does run is the start of a child
without the container attribute (a unit test of `sandbox::windows`):
the command line, the environment block, the directory and the three
inherited handles. Neither sandbox has run on its own system.

To try on a Mac with MacTeX:

* [ ] `RETEX_REQUIRE_SANDBOX=1 cargo test -p retex --test worker
  a_confined_worker` passes (with the variable set, the test fails
  instead of skipping when the sandbox cannot be set up).
* [ ] An article with fontspec and a system font, and one with a font
  in `~/Library/Fonts`, build confined.
* [ ] biblatex with biber, and an EPS image (Ghostscript from
  Homebrew), build confined.
* [ ] With `Downloads::Always`, a missing package is downloaded; with
  `Never`, the download fails.
* [ ] Cancelling a confined build stops it within a second (the signal
  within the sandbox).
* [ ] The system log (`log show --predicate 'sender == "Sandbox"'`)
  shows no denials during these builds, besides the file outside the
  project that the test reads.

To try on Windows, with TeX Live and with MiKTeX, each installed for
one user and for all users:

* [ ] `RETEX_REQUIRE_SANDBOX=1 cargo test -p retex --test worker
  a_confined_worker` passes.
* [ ] The same documents as on the Mac build confined (fonts in
  `C:\Windows\Fonts` and in the user's fonts, biber, Ghostscript).
* [ ] With TeX Live installed for all users, `Worker::spawn` fails
  with the `icacls` command, and works after an administrator runs it.
* [ ] `sandbox-grants.txt` lists the grants, and a second start of the
  worker adds none.
* [ ] With `Downloads::Always`, a missing package is downloaded; with
  `Never`, the download fails.
* [ ] A confined build reads no file in `Documents` outside the
  project, and writes nothing beside the project.

Not done:

* The `roots` level of `openin_any` and `openout_any`. With the OS
  layer, a file outside the rules already gives TeX's `file not
  found`; a check by name would only change the message, for the files
  that go through kpathsea's checks.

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

### Fragments (R11): done (2.1.0)

As in the section "For hosts" (`Worker::fragments`, in
`crates/retex-cli/src/worker_client.rs`). The metrics come from a line
the generated document writes to the log for each fragment, with the
height, depth and width of its box in sp; preview's own `Preview:
Snippet` lines (its `auctex` option) are written as TeX errors, which
would appear among the diagnostics. Each fragment is boxed
(`\setbox0=\hbox{...}`) and then put in a `preview` environment, so a
fragment's group closes before the next one starts. The fragment
request of the protocol in the plan was not added: the Rust client
generates the document and sends an ordinary build.

After 2.3.0 the document and the reading of its results are in
`crates/retex-fragments` (no dependencies, no I/O), which
`Worker::fragments` calls around its build. The crate cannot depend on
`retex`, so it takes of each diagnostic only its file, its line and
whether it is an error (`DiagnosticRef`), and gives back, per
fragment, the index of each of its diagnostics in the list it was
given and its line in the fragment. The worker clones its own
`Diagnostic`s by that index; a web host looks up its JSON records the
same way. The name of the document is a hash of the preamble, so the
job name, and with it the snapshot (the worker's, or the WASI module's
memory image, which is kept per main file and arguments), stays from
one batch to the next.

## Phase 4: the language server (R8): done (after 2.3.0)

`retex_lsp::Server` keeps `handle` for the document lifecycle
(`initialize`, `didOpen`, `didChange`, `didSave`, `didClose`) and the
builds, and has typed queries, listed with their types in "API changes
after 2.3.0". The types are retex-lsp's own small structs in
`retex_lsp::types`, not the `lsp-types` crate's, to keep that
dependency and its version changes out of retex's public API.

The JSON handlers of `textDocument/completion`, `hover`,
`definition`, `references`, `documentSymbol` and `codeAction`, and
`publishDiagnostics`, call the typed queries and serialise their
answers, so the two give the same results. Tests compare them on a
document with characters outside the Basic Multilingual Plane before
the positions asked about.

**Positions count characters.** The typed queries take and return
positions in characters (UTF-32), whatever encoding the LSP client
negotiated. The alternative, positions in the negotiated encoding,
would make a typed answer depend on an earlier `initialize` message and
would give a Rust host UTF-16 units by default, which `str` does not
index by. The server works in characters internally (the records'
columns, the scanner's places, the lint's spans), so the typed queries
skip a conversion that the JSON handlers make at their edge with
`text::Encoding`, which is public: `Encoding::Utf16.chars(line, units)`
gives the character offset of a UTF-16 position in a line, and `units`
the reverse. TeXCraft counts columns in characters and needs no
conversion. In a file that is not open, positions are in characters of
the text the build read.

**Diagnostics are the server's own type.** The plan returned
`retex_diag::Diagnostic`. That type describes what the engine reported:
a file name as TeX opened it, a 1-based line, one column where reading
stopped, fixes as character offsets in the source line, and no hint
severity. What a host shows in an editor is the server's view of it,
which differs in three ways. The lines have moved with the edits since
the build, the hints of the lint replace the build's for an open
document, and a fix is dropped once its line has been edited. So
`diagnostics` returns `retex_lsp::types::Diagnostic`, with a `Range` in
the document as it is now, a severity that includes `Hint`, the
message, notes and help apart, and fixes with their titles as
`TextEdit`s, the same types as those of the other queries.
`code_actions` gives the fixes as actions (one per fix, and one that
applies the first fix of every hint), for a host that applies them
itself.

Changes to the JSON answers that came with this: a hover has the range
of what it describes, and `definition` and `references` answer with an
array of locations in an open document, empty where they answered
`null` (`definition` gave a single location for a citation, a file or
a command).
`lint::file_hints` remains the entry point for text held in memory
without a server.

## R10: done (2.0.0)

All 20 crates are on crates.io since 2.0.0 (2026-11-22), `retex` and
`retex-lsp` included. Hosts depend on `retex = "2"`.

## Summary

| R | What | Phase | Status |
|---|---|---|---|
| R1 | SyncTeX, symbols, fixes, written files | 1 | done (2.1.0) |
| R2 | Cancelling | 2 | done (2.1.0) |
| R3 | Progress callback | 1 (draft PDF: 2) | done (2.1.0) |
| R4 | Confinement, unsaved buffers | 2 | overlay and Linux sandbox done (2.1.0); macOS and Windows sandboxes written, untested there; `roots` not done; no file trait |
| R5 | No process-global state | 2 | done (2.1.0, a worker per project) |
| R6 | Preamble snapshots | 2 | done (2.1.0) |
| R7 | SyncTeX reader | 3 | done (2.1.0) |
| R8 | Typed language server queries | 4 | done (after 2.3.0) |
| R9 | wasm32-unknown-unknown | 1 | done (2.1.0) |
| R10 | crates.io | | done (2.0.0) |
| R11 | Fragments | 3 | done (2.1.0) |
| R12 | Identity, halt on error, draft images, clean | 1 | done (2.1.0) |
| R14 | Missing files from the browser host | | done (2.5.0) |
| R15 | `--draft-images` | | done (2.5.0) |
| R16 | The current directory in the module | | done (2.5.0) |
| R17 | `seed/version.txt` | | done (2.5.0) |
