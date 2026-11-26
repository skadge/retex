The guide to the library, chapter by chapter. The modules below hold
documentation only; the types they describe are at the crate's root.

1. [`compiling`]: sources as text or files, files in memory, the
   working directory, job names, passes, shell escape, build files.
2. [`results`]: the document, the outcome of a failed build, errors,
   diagnostics and their fixes, the log.
3. [`formats`]: SVG, images of pages and PNG files, ODT, DOCX, ODP,
   PPTX, HTML and Markdown, PDF/X and print checks, accessible PDF.
4. [`fragments`]: formulas, TikZ pictures and short texts as SVG or
   PNG for other programs, with their metrics; batches of fragments.
5. [`progress`]: progress reports, drafts, cancelling, builds on a
   thread of their own.
6. [`worker`]: the worker process, unsaved buffers, confinement.
7. [`texlive`]: the TeX Live of a build, bundles of TeX Live packages,
   downloads, the year.
8. [`editors`]: SyncTeX, the symbols record, the language server,
   quick fixes, previews.
9. [`threads`]: which types are `Send` and `Sync`, builds from
   several threads, the state a process shares between builds.
10. [`wasm`]: retex in the browser.
11. [`stability`]: which crates and types follow semantic versioning.

Code examples that need TeX Live are marked `no_run` when they write
files or take long; they are compiled by `cargo test`, and the others
run there.
