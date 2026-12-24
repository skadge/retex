retex in the browser.

The library of this crate is for native targets: its builds run on
threads and the worker is a process. In the browser retex runs as a
WebAssembly module instead, the `retex` program built for
`wasm32-wasip1` (`cargo xtask wasm` in the repository; it needs a
nightly toolchain and wasi-sdk). A host runs the module with a WASI
implementation, gives it a file system with the TeX tree and the
project, and reads the records it writes with `--message-format=json`,
the same records as those of `retex worker`. The environment variable
`PWD` sets the module's current directory, `RETEX_REPOSITORY` names a
directory the host serves from a TeX Live mirror for missing packages,
and the module resumes from a memory image of itself at
`\begin{document}`.

The crates a browser host links beside the module build for
`wasm32-unknown-unknown`, without threads, processes or clocks (the
repository's CI checks it):

* `retex-synctex` (also [`retex::synctex`](crate::synctex)) reads the
  module's SyncTeX data;
* `retex-fragments` (also [`retex::fragments`](crate::fragments))
  writes the document of a batch of fragments and reads its results
  from the module's log and records (see [`fragments`](super::fragments));
* `retex-lsp` is the language server, fed with the module's records;
* `retex-svg`, `retex-image`, `retex-diag`, `retex-highlight`,
  `retex-pdf`, `retex-pdf-reader`, `retex-kpath` and `retex-font` build
  there too; they are internal crates (see [`stability`](super::stability)).

The design notes of the repository describe the module and its hosts:
[`docs/design/browser.md`](https://gitlab.com/severin-lemaignan/retex/-/blob/main/docs/design/browser.md)
(the browser editor and how the module is built and served) and
[`docs/design/embedding.md`](https://gitlab.com/severin-lemaignan/retex/-/blob/main/docs/design/embedding.md)
(the requests of hosts, the current directory, packages served by the
host, fragments in the browser). retex's own browser editor and its
host code are in `web/` of the repository.
