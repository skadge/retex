# retex in the browser

Status: in progress (branch `browser`). The roadmap's integration target:
a client-side editor with live preview, deployed on GitLab Pages.

## What works (2026-10-23)

`cargo xtask wasm` builds retex as a WebAssembly module
(`wasm32-wasip1`, 12 MB stripped, 3.5 MB with gzip). In a Web Worker
(`web/worker.js`) over an in-memory file system (`web/wasi.js`), Firefox
153 builds the LaTeX format and typesets the hello-world sample m0 in
3.5 s, a rebuild in 0.10 s (native: 2.3 s and 0.14 s), pixel-identical
to the native build. `web/test.html` and `web/serve.mjs` drive it from a
headless browser.

## The module

- **Toolchain.** The bundled Lua is C, compiled with wasi-sdk's clang and
  sysroot. Lua's errors are `setjmp`/`longjmp`, which become WebAssembly
  exceptions (`-mllvm -wasm-enable-sjlj`, wasi-sdk's `libsetjmp`).
- **Unwinding.** TeX's `jump_out` (the end of every job, `\dump`
  included) unwinds to the top of the engine (`catch_unwind`). Rust's
  WebAssembly targets abort on panics unless the standard library is
  rebuilt with `panic=unwind` on WebAssembly exceptions, which needs a
  nightly toolchain with `rust-src` (`-Zbuild-std`). Native builds stay
  on stable.
- **Exception encoding.** The first ("legacy") encoding, which Chrome 95,
  Firefox 100 and Safari 15.2 and later run, as does Node 22; the newer
  `exnref` needs Chrome 137 or Safari 18.4. (wasmtime runs only
  `exnref`: `cargo xtask wasm` could build both.)
- **Stack.** Natively the engine runs on a 256 MB thread; WASI has no
  threads, so the module's own stack is 128 MB (`-zstack-size`).
- **What WASI lacks**, handled in the code: process ids
  (`retex_kpath::process_id`, 0), threads (PDF streams compressed in
  place; the progress line and `--watch` do not apply), processor time
  (`os.clock` from the time since the start), `fork` (no preamble
  snapshots or page checkpoints yet: every pass runs from the start, as
  on Windows), external programs (no shell escape, BibTeX, biber or
  makeindex).
- Node 22 crashes now and then running the module (a segmentation fault
  in V8, about one run in six, also for `--version`): not seen in
  Firefox; to watch in Chrome once it runs a recent enough version.

## The file system

`web/wasi.js` implements the 29 WASI functions the module imports over an
in-memory tree, with `/` preopened (wasi-libc resolves relative paths
from its current directory, `/` at the start, so the project is at the
root). The TeX tree is listed by `tree/index.txt` (absolute paths, as in
the TeX installation retex expects: `/usr/share/texlive/texmf-dist/...`,
with `texmf.cnf` and `ls-R` files) and each file is fetched from
`tree/<path>` the first time it is opened, with a synchronous
`XMLHttpRequest`: WASI calls cannot wait for a promise, synchronous
requests are allowed in workers, and the alternative (shared memory and
`Atomics.wait`) needs cross-origin isolation headers that GitLab Pages
cannot send. The environment sets kpathsea's `SELFAUTO…` variables, as
the module has no path of its own.

## Packages

CTAN's mirrors send no CORS headers (checked on `mirrors.ctan.org`'s
redirect targets and `ctan.math.illinois.edu`): a page cannot fetch from
them. So the TeX files come from the site itself:

- **A curated tree on GitLab Pages**: the TeX Live packages that most
  documents need (the LaTeX kernel, expl3, amsmath, graphics, tools,
  hyperref, xcolor, geometry, babel's English, Latin Modern and the
  other common fonts, pgf/TikZ, beamer, …), selected by TeX Live
  package from `texlive.tlpdb` and copied from a TeX Live installation,
  served file by file (precompressed `.gz`, which GitLab Pages serves).
  GitLab.com limits a Pages site to 1 GB.
- **An index of all of TeX Live** (file → package), so that a document
  that needs a package outside the tree gets a clear message ("the
  browser version has no `mhchem`") rather than "file not found".
- Later, optionally: a CORS proxy for CTAN (outside GitLab Pages), to
  fetch the other packages' archives on demand.

Files fetched once are kept in the browser (IndexedDB), as is the
format, keyed by the version of retex and of the tree.

## Next steps

1. The site: `cargo xtask wasm --site DIR` assembling the module, the
   web page and the curated tree with its index and `ls-R`.
2. The editor page: the source on the left, the PDF on the right (the
   browser's viewer first, retex's SVG pages later), diagnostics from
   `--message-format=json` at their lines, rebuild on typing (debounced),
   the PDF to download, several files per project.
3. Caching in IndexedDB.
4. The GitLab Pages job.
5. Then the performance work: snapshots without `fork` (the preamble
   snapshot and page checkpoints as memory images), size (`opt-level =
   "z"`, `wasm-opt`).
