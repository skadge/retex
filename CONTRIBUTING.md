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

## Provenance and licensing

retex is released under CC0-1.0. To keep that possible:

* TeX82 behaviour is implemented with *TeX: The Program* (`tex.web`, D. E.
  Knuth) and the e-TeX documentation as the specification. retex is an
  independent implementation in Rust, not a mechanical translation.
* **Do not copy code from GPL-licensed sources** (LuaTeX, pdfTeX, luaotfload,
  ConTeXt's fontloader, HarfBuzz is MIT but prefer clean implementations).
  Their *behaviour* is specified by their documentation and by black-box
  differential testing against the installed binaries.
* TeX macro files (`latex.ltx`, packages) are inputs at run time and are never
  vendored into the repository.

## Oracle

`cargo xtask oracle FILE.tex` runs `lualatex` and `retex` on the same input in
separate temporary directories and compares:

1. the `.log` files (after removing banners, dates and paths),
2. the 300 dpi rasters from `pdftoppm` (pixel by pixel).

It reports the first difference.

## Benchmarks

`cargo xtask bench FILE.tex` reports the median wall time of retex and the
ratio to the lualatex baseline recorded in `bench/BASELINE.md`.
