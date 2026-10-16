# Contributing to retex

## Ground rules

* **Gate.** Every commit passes `cargo xtask ci`, which runs
  `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace`.
* **Tests with every change.** Unit tests live next to the code. Behaviour
  observable from TeX gets a differential test against the system `luatex`
  (see *Oracle* below). Every bug fix adds a regression case.
* **No `unsafe`** outside the audited sites listed in `ARCHITECTURE.md`. Each
  crate starts with `#![forbid(unsafe_code)]` unless it is one of those sites.
* **No panics on user input.** Malformed TeX, fonts, images or format files
  produce diagnostics, never panics. Internal invariant violations may use
  `debug_assert!` or `unreachable!` with a comment.
* **Errors.** Libraries return typed errors (`thiserror`). TeX-level errors
  are printed exactly the way LuaTeX prints them: the log is an API that
  l3build test suites diff byte for byte.
* **Dependencies.** Only well-established, stable crates, each justified in
  `DEPENDENCIES.md`. Adding one requires an entry there.
* **MSRV.** Rust 1.93 (`rust-version` in the workspace manifest).
* **Style.** `rustfmt` defaults; doc comments on every public item; module
  docs explain the TeX concepts involved and cite *TeX: The Program* (§ numbers)
  or the LuaTeX manual where relevant.

## Provenance and licensing: clean-room rule

retex is released under CC0-1.0 and is a **strict clean-room
reimplementation**.

**Never read the source code of any third-party implementation**, whatever
its license (GPL, MIT, Apache, …). That includes LuaTeX, pdfTeX, luaotfload,
ConTeXt's fontloader, HarfBuzz, FreeType, fontTools, l3build's Lua code, PDF
libraries (qpdf, poppler, pdf.js, …) and any Rust, Python or C library
implementing the same things.

Allowed sources:

1. **Output of running lualatex/luatex** on test documents we write: PDFs,
   `.log` files and terminal output.
2. **Values returned by the documented Lua API** of LuaTeX, called from our
   own test documents (e.g. `tex.primitives()`, `token.create(name).cmdname`,
   `token.commands()`). `crates/retex-engine/data/` holds data obtained this
   way; each file documents how it was produced.
3. **Published documentation and specifications:** the LuaTeX reference
   manual, the TeXbook, the e-TeX manual, user documentation of LaTeX
   packages and tools, and the OpenType, CFF, Type 2 charstring and PDF
   specifications.
4. ***TeX: The Program*** (`tex.web`, D. E. Knuth) and the e-TeX change file
   (`etex.ch`). Both are permissively licensed published programs and may be
   used as references for TeX82 and e-TeX semantics.
5. **TeX macro files and data files** (`latex.ltx`, packages, pattern files,
   fonts). These are inputs that retex reads at run time. They are never
   vendored into the repository.

Anything learned from a forbidden source must not be used. If that happens by
accident, report it and rewrite the affected code from allowed sources.

## Oracle

`cargo xtask oracle FILE.tex` runs `lualatex` and `retex` on the same input in
separate temporary directories and compares:

1. the `.log` files (after removing banners, dates and paths),
2. the 300 dpi rasters from `pdftoppm` (pixel by pixel).

It reports the first difference.

## Benchmarks

`cargo xtask bench FILE.tex` reports the median wall time of retex and the
ratio to the lualatex baseline recorded in `bench/BASELINE.md`.
