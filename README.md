# retex

A TeX engine written in Rust, designed as a drop-in replacement for
`lualatex`: the same output (pixel-identical PDFs), at least 10× faster, and
with automatic multi-pass compilation, so you never rerun by hand to get
cross-references right.

**Status:** early development; Milestone 0 is done, M1 (text documents) is in
progress. See [ROADMAP.md](ROADMAP.md).

## Building

```sh
cargo build --release
```

Requires Rust ≥ 1.93 and an installed TeX Live tree (retex reads the LaTeX
macro files and fonts from it).

## Usage

```sh
retex paper.tex
```

retex runs as many passes as the document needs, and BibTeX or biber when
the bibliography changed, then reports errors and warnings with their source
location:

```text
error: Undefined control sequence \foo
  --> ./paper.tex:3:18
  |
3 | Some text with a \foo command that does not exist.
  |                  ^^^^
  = help: this command is not defined: check its spelling, or load the package that defines it
warning (LaTeX): Reference `sec:missing' on page 1 undefined.
  --> ./paper.tex:5
retex: wrote paper.pdf (1 page, 7 KB) in 0.10 s, 1 pass; 1 error, 1 warning (details in paper.log)
```

The log file is always the one LuaTeX writes. `--compat=lualatex` shows
LuaTeX's exact terminal output instead. Run under the name `luatex` or
`lualatex`, retex behaves like LuaTeX for tools that drive TeX themselves
(latexmk, l3build): LuaTeX's terminal output and a single pass.

`retex --watch paper.tex` stays running and rebuilds whenever a file the
document uses changes. The preamble is processed once: rebuilds after an
edit of the document body start where the document begins.

## Documentation

* [ROADMAP.md](ROADMAP.md): milestones and status
* [ARCHITECTURE.md](ARCHITECTURE.md): crate layout and design
* [CONTRIBUTING.md](CONTRIBUTING.md): engineering rules, provenance, testing
* [DEPENDENCIES.md](DEPENDENCIES.md): why each external crate is used

## License

CC0-1.0. See [LICENSE](LICENSE).
