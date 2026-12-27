# retex architecture

## Workspace layout

| crate | role |
|---|---|
| `retex-arith` | `Scaled` fixed-point numbers, glue arithmetic, TeX-exact rounding, badness |
| `retex-kpath` | Native kpathsea: `texmf.cnf`, `ls-R` databases, search paths |
| `retex-texlive` | The TeX Live year of a run (`--tl`, `RETEX_TL`, `release-texlive.txt`), `texlive.tlpdb` read as an index from files to packages, the system's command to install a package, and (feature `download`) TeX Live's repositories, the signature check and retex's tree of downloaded packages (`docs/design/package-download.md`) |
| `retex-font` | OpenType parsing, TFM, Type 1 fonts and the font map, native luaotfload-equivalent font loading and node processing |
| `retex-hyph` | Liang hyphenation patterns and exceptions |
| `retex-engine` | The TeX machine: tokens, eqtb, expansion, main control, nodes, line breaking, the page builder, logging |
| `retex-lpeg` | LPeg 1.0.1 (the `lpeg` library LuaTeX bundles) and an optional `re` module |
| `retex-lua` | Embedded Lua 5.3 (`mlua`), the LuaTeX Lua API, native luaotfload |
| `retex-pdf` | PDF backend |
| `retex-pdf-reader` | Reads PDF files: cross-reference data, objects, stream filters, pages and their boxes |
| `retex-image` | Image inclusion: PNG/JPEG/JPEG 2000/JBIG2 headers and resolutions, the sizes of PDF pages, data for embedding (JPEG, JPEG 2000, JBIG2 and most PNGs are copied, not decoded); SVG images converted into one-page PDF files; GIF, WebP and TIFF decoded |
| `retex-svg` | SVG output (`--output-format=svg`): the pages of the PDF file as one Inkscape-style multi-page SVG document |
| `retex-odf` | Document output: ODP and PPTX presentations, ODT, DOCX, HTML and Markdown text documents, from the pages of the PDF file |
| `retex-flow` | The model of a text document that the ODT, DOCX, HTML and Markdown outputs share (`docs/design/flow.md`) |
| `retex-pdfx` | A finished PDF made into a PDF/X-4 or PDF/X-1a, and the checks of such a file |
| `retex-synctex` | Reads SyncTeX data in both directions, for editors |
| `retex-mp` | MetaPost and its `mplib` library, ported from `mp.w` |
| `retex-bib` | Bibliographies in process: BibTeX and biber; its modules `syntax`, `names`, `latex` and `types` have a stable API |
| `retex-index` | Index processing in process: makeindex |
| `retex-highlight` | Syntax highlighting for minted: what `latexminted` asks of Pygments |
| `retex-data` | The archive of the bundle `core`: TeX Live packages for retex without a TeX Live installation (`docs/design/bundles.md`) |
| `retex-diag` | Diagnostics: errors, warnings, notes and hints with their place, help and fixes (the engine re-exports it as `retex_engine::diag`) |
| `retex-lsp` | The language server, without I/O (`docs/design/lsp.md`), and the hints about the source (the lint) |
| `retex-fragments` | The document of a batch of fragments (formulas, paragraphs) on pages of their own, and their results from the build's log and diagnostics; no dependencies, for the worker and the browser |
| `retex-lsp-wasm` | retex-lsp as a WebAssembly module, for the browser editor's LSP worker (not published) |
| `retex-cli` | The `retex` binary (package `retex`), with a luatex-compatible command line |
| `retex-python` | The Python package's extension module, over the library of `retex-cli` |
| `retex-fuzz` | Fuzz targets for the parsers (not published) |
| `xtask` | Developer automation: ci, oracle, bench, pgf |

Dependency direction: `cli → {lua, pdf, lsp} → engine → {font, hyph, kpath, arith, diag}`;
`cli → {odf, pdfx} → svg → {pdf, font}`;
`odf → flow`, `{pdf, svg, odf, pdfx, image} → pdf-reader` and `{engine, pdf, pdfx} → image`;
`cli → {bib, index, highlight, synctex, fragments}`;
`cli → texlive → kpath`;
`lsp → diag` (the language server does not depend on the engine);
`lua → {mp, lpeg}` (`lpeg` depends only on `mlua`).
The engine does not depend on Lua. It calls Lua through the `LuaHost` trait.
`retex-lua` implements that trait, and the CLI wires the two together.

## Engine data model

* **Tokens** are `u32` values: a character token packs (command code,
  character), and a control-sequence token is an offset plus a cs id.
  Token lists are reference-counted immutable slices (`Rc<[Token]>`), so a
  macro expansion only pushes a cursor.
* **Control sequences** are interned to dense `u32` ids. `eqtb` is a set of
  vectors indexed by these ids and by register numbers. Tables indexed by
  Unicode code point (catcodes, lc/uc/sf/math codes) are sparse maps with
  defaults. Grouping uses TeX's save stack: entries record the old value and
  level and are restored at group end.
* **Nodes** live in an arena with `u32` handles and doubly-linked
  `next`/`prev` fields, mirroring LuaTeX's node memory. The handles are what
  the Lua API exposes as `node.direct` integers.
* **Output** is printed through a single printer that reproduces TeX's
  `print`/`print_ln`/`print_esc` rules, including line breaking at
  `max_print_line` and `^^` notation. Logs are diffed byte for byte.

## Pass driver

retex compiles to a fixed point by itself; users never rerun manually.

1. The driver loads the format and fonts once, then starts pass *n*
   from a fresh engine state built from them.
2. During the pass, the engine's file layer records:
   * every file the pass reads (`\input`, `\openin`, Lua `io` through the
     file hooks) together with a hash of the content as read, absent files
     included;
   * every file the pass writes (`\openout`, `\immediate\openout`), with a
     hash of the final content.
3. After the pass, if some file was both read and written, and its content as
   read differs from its content as written, the driver runs another pass.
   Otherwise the output is final.
4. A pass limit (default 5) and cycle detection (the set of written-content
   hashes already seen) stop documents that oscillate, with a warning naming
   the unstable files.
5. Terminal output of a pass is buffered and shown only for the final pass;
   each rerun is announced on stderr with the files that changed. (Today
   every pass also writes the PDF; skipping PDF generation in passes that
   turn out not to be final is a planned optimization.)
6. **Preamble snapshots.** The preamble is the same in every pass, because
   LaTeX reads the auxiliary files only when the document begins. When the first
   pass expands `\document`, the driver forks. The child finishes the pass
   and sends its result through a pipe, and the parent keeps the snapshot and
   forks again for each further pass, which resumes there. Output files
   open at that point are flushed before the fork and reopened, cut back
   to their snapshot length, by each resumed pass. The snapshot is dropped
   (complete passes follow) if a file read before it changed (except the
   job's own PDF, see `retex-cli/src/snapshot.rs`) or if the part of a file
   being read that was read before it changed. Snapshots are used in the
   default output mode only; `RETEX_NO_SNAPSHOT=1` turns them off.
   **`--watch`** keeps the snapshot after the build, polls the files the
   build read, and rebuilds when they change; an edit that reaches the
   preamble restarts the program. Each pass also forks a **page
   checkpoint** once `\begin{document}` is done and after each page (at
   most one every 150 ms); a rebuild continues from the last one still
   valid, by the same rules (`retex-cli/src/pages.rs`,
   `docs/design/incremental-rebuilds.md`). At the previous build's
   checkpoints after that one, the rebuild compares fingerprints of the
   engine state (`retex-engine/src/fingerprint.rs`); from a match on,
   the previous build's final checkpoint writes the PDF spliced from both,
   and the rebuild, going on under another name, checks it.
7. **Auxiliary directory.** In the default output mode, without
   `--output-directory`, the job runs with output directory
   `.retex/<job>-<hash of the main file's path>`. Every file it writes goes
   there (and is read back from there first), except the PDF, which goes
   to the current directory. BibTeX and biber run there with the
   document's directory on `BIBINPUTS`/`BSTINPUTS`.
8. `--passes=1` gives classic single-run behaviour. It is the default when
   retex is invoked under the name `luatex`/`lualatex`, so tools that drive
   the passes themselves (l3build, latexmk) see standard behaviour.

9. **biber and BibTeX.** If biblatex wrote a control file (`<job>.bcf`),
   the driver runs biber when the control file or a `.bib` data source it
   names changed. Otherwise, if the job's `.aux` files name a database
   (`\bibdata`), the driver runs `bibtex` when its inputs changed since the
   `.bbl` was made: the `\citation`/`\bibdata`/`\bibstyle` lines (following
   `\@input`) and the `.bib`/`.bst` files. A hash of these inputs is kept in
   `<job>.retex-bib`, so unchanged documents never rerun BibTeX. A new `.bbl`
   that differs from what the pass read triggers another pass.

Later: makeindex the same way; and snapshot the engine state just before the first
read of a recorded file, so reruns restart from there instead of from the
beginning (M7).

## SyncTeX

`retex-engine/src/synctex.rs` writes the SyncTeX file. While `\synctex` is
nonzero, the node arena keeps each node's input tag and line in a side
table (`nodes::SyncFields`), filled when nodes are made or copied with the
current tag and line, which the input layer updates as lines are read;
without SyncTeX nothing is kept. The shipout traversal (`hlist_out`,
`vlist_out`, box resources) calls the writer, which formats the records in
memory (gzip-compressed as it goes) and writes `<job>.synctex.gz` next to
the PDF at the end of the run. Which nodes LuaTeX records, where and with
which line, comes from its files; the module documentation lists the
rules.

## Lua bridge

`retex-lua` owns the `mlua::Lua` state. When the engine runs `\directlua`,
it lends itself to the host for the duration of the call. The host exposes it
to Lua as scoped userdata (`Lua::scope`), so Lua library functions can reach
the engine without `unsafe` and without the engine outliving the borrow. A
nested call (Lua → `tex.runtoks` → `\directlua`) reborrows through the same
mechanism.

## Audited `unsafe` sites

* `retex-cli`, module `snapshot`: `fork`, `pipe`, `waitpid` and `fflush`
  through `libc` for preamble snapshots. Only the engine's thread works
  when the process forks (checked: the main thread just waits for it to
  end; a forked process has the engine's thread only), each descriptor is
  owned by exactly one `File` or closed explicitly, and the child
  continues with its own copy of the engine. `mmap` of one anonymous
  shared page (`shared_byte`), made once before the passes fork and
  never unmapped, seen as an `AtomicU8` and only accessed atomically:
  the answer to the download question, shared by the passes.

* `retex-cli`, module `snapshot` in the browser (`snapshot_wasm.rs`):
  the page's `retex.snapshot` import (no arguments), which copies the
  module's memory at the top of the main loop, and in `retex_resume`,
  called instead of `_start` in a new instance with that memory,
  `Box::from_raw` on the pointer to the pass's boxed engine recorded
  when the copy was made: the engine was alive then, and the frame that
  owned it does not exist in the new instance, so the box has one owner.

* `retex-cli`, module `pages`: `fork` and `waitpid` for page checkpoints,
  under the same conditions (the PDF's compression threads are waited
  for first). A checkpoint closes its copy of the pass's result pipe;
  the sockets are `std` types, dropped by the processes that do not use
  them.

* `retex-cli`, module `console`: on Windows, `GetStdHandle`,
  `GetConsoleMode` and `SetConsoleMode` through `windows-sys`, to turn on
  the processing of escape sequences on the process's own console
  handles, and `GetConsoleScreenBufferInfo` for the console's width;
  elsewhere, `ioctl(TIOCGWINSZ)` on stderr through `libc` for the
  terminal's width. Each call fills a structure owned by its frame.
  The Ctrl-C handler (`signal`, and on Windows `SetConsoleCtrlHandler`)
  writes fixed sequences to stderr with `write(2)`, reading only atomic
  flags, then restores the default action and raises the signal again:
  async-signal-safe calls only.

* `retex-cli`, module `serve` (the worker's child process, `--serve`):
  `signal` for `SIGUSR1` (a cancel) and `SIGALRM` (its grace period)
  on Unix. The handlers store to atomics and call `kill`, `alarm` and
  `_exit` only: async-signal-safe. The process that holds the preamble
  snapshot forwards `SIGUSR1` to the pass it forked (whose pid it keeps
  in an atomic while it waits for it) and kills that pass when the grace
  period ends. `kill(SIGUSR1)` from the worker to its own child.

* `retex-cli`, module `sandbox::macos` (the worker's sandbox on
  macOS): `sandbox_init` and `sandbox_free_error` of `libSystem`,
  declared with `extern "C"` and `libc` types. The profile is a
  `CString` that outlives the call; the error string the function may
  allocate is read once up to its NUL and freed with the function its
  header names. The call changes nothing in the process's memory.

* `retex-cli`, module `sandbox::windows` (the worker's sandbox on
  Windows), through `windows-sys`. SIDs from `CreateAppContainerProfile`,
  `DeriveAppContainerSidFromAppContainerName` and
  `ConvertStringSidToSidW` are owned by a `Sid` that frees each with
  the function its documentation names (`FreeSid` or `LocalFree`), and
  the security descriptors and lists of `GetNamedSecurityInfoW` and
  `SetEntriesInAclW` by a guard that calls `LocalFree`. The entries of
  a list are read with `GetAce` below the count `GetAclInformation`
  gives, as their header's type says. To start a child in the
  container, `CreateProcessW` gets a command line, an environment
  block, a directory and an attribute list (`SECURITY_CAPABILITIES`
  and the list of the three handles it inherits) that are all buffers
  of the calling frame, alive until it returns; the attribute list is
  deleted before its buffer is freed. The pipes and the null device
  are `std` types; only they are made inheritable, and only the worker's
  main thread starts processes. The process and thread handles the call
  returns become `OwnedHandle`s; `WaitForSingleObject` and
  `TerminateProcess` act on the process handle while it is owned.

* `retex-cli`, module `watch`: `poll` on stdin without waiting, to see
  whether Enter was pressed in `--watch`, on a structure owned by its
  frame.

* `retex-cli`, the program's `main` (`main.rs`): on Unix, `signal`
  sets `SIGPIPE` back to its default action before the driver starts
  any thread, so that a closed pipe on standard output ends the program
  as it ends other Unix programs. The library does not change it.

* `retex-cli`, module `alloc`: the global allocator, calling mimalloc's
  C functions (`libmimalloc-sys`). On Linux, `getrusage` into a
  structure of the calling frame and `prctl(PR_SET_THP_DISABLE)`, a
  setting of the process without pointers, made by the program only.

* `retex-lsp-wasm`, module `exports`: `no_mangle` on the three functions
  the browser's LSP worker calls. They take and return integers only.
  The input and output buffers are `Vec`s the module owns, whose
  addresses it gives the worker to write into and read from, so Rust
  dereferences no pointer from outside.

All other crates use `#![forbid(unsafe_code)]`.
