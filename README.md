# <img src="docs/logo/retex.svg" alt="" width="48" align="center"> retex

[![crates.io](https://img.shields.io/crates/v/retex)](https://crates.io/crates/retex)
[![Linux x86_64](https://img.shields.io/badge/Linux-x86__64-blue?logo=linux&logoColor=white)](https://gitlab.com/severin-lemaignan/retex/-/releases/permalink/latest/downloads/retex-x86_64-linux.tar.gz)
[![Windows x86_64](https://img.shields.io/badge/Windows-x86__64-blue?logo=windows&logoColor=white)](https://gitlab.com/severin-lemaignan/retex/-/releases/permalink/latest/downloads/retex-x86_64-windows.zip)
[![macOS Apple silicon](https://img.shields.io/badge/macOS-Apple_silicon-blue?logo=apple&logoColor=white)](https://gitlab.com/severin-lemaignan/retex/-/releases/permalink/latest/downloads/retex-aarch64-macos.tar.gz)
[![macOS Intel](https://img.shields.io/badge/macOS-Intel-blue?logo=apple&logoColor=white)](https://gitlab.com/severin-lemaignan/retex/-/releases/permalink/latest/downloads/retex-x86_64-macos.tar.gz)
[![Try it in your browser](https://img.shields.io/badge/Try_it-in_your_browser-6A4CE0?logo=webassembly&logoColor=white)](https://retex-ef747d.gitlab.io/)

retex is a TeX engine written in Rust 'from scratch'. It is a clean-room
reimplementation of `lualatex`: it reads the same LaTeX packages and fonts from
an installed TeX Live tree and produces the same PDF. On the documents we test,
the pages are pixel-identical to lualatex's at 300 dpi. It is faster, runs as
many passes as a document needs on its own, and reports errors in a form that
says what is wrong and how to fix it.

**[Try retex in your browser](https://retex-ef747d.gitlab.io/)**: a LaTeX
editor with a live preview, where the engine runs as WebAssembly in the page
and fetches the TeX packages it needs once. Nothing to install, and your files
stay on your computer.

![A page typeset by retex: article layout, TikZ figure, transformed images, rotated mathematics, and Arabic and Hindi text](samples/hero/hero.png)

*Typeset by retex from [samples/hero/hero.tex](samples/hero/hero.tex); the
PDF is pixel-identical to lualatex's.*

## Highlights

* **The same PDF as lualatex.** retex reads the LaTeX packages and fonts
  of your TeX Live installation, and on the documents we test its pages
  are pixel-identical to lualatex's at 300 dpi.
* **Faster.** One pass takes a third to a half of lualatex's time on most
  documents, and full builds are up to six times faster: later passes
  resume after the preamble. A few numbers (more in
  [docs/benchmarks.md](docs/benchmarks.md)):

  | document | lualatex | retex |
  |---|---|---|
  | one-page article, one pass | 0.58 s | 0.077 s |
  | 3-page ACM article with BibTeX, full build | 16.7 s | 2.7 s |
  | the pgf/TikZ manual (1323 pages), one pass | 268 s | 122 s |

* **Errors you can read.** Each error and warning comes with its source
  line, its cause and, where it can, a fix ("did you mean `\textbf`?");
  retex reports them all instead of stopping at the first.
* **Every pass on its own.** References, tables of contents,
  bibliographies (BibTeX, biber) and indexes settle without latexmk.
  `--watch` rebuilds as you save, from the page you edited.
* **SVG in and out.** `\includegraphics{figure.svg}` works without
  Inkscape, and `--output-format=svg` writes the document as one SVG file.
* **OpenDocument out** (experimental). `--output-format=odp` turns a
  beamer deck into a LibreOffice Impress presentation with editable text,
  overlays as animations and embedded videos; `--output-format=odt` an
  article into a Writer document with flowing text, headings, footnotes,
  tables and numbered figures.
* **A drop-in replacement.** The same command-line options and log file
  as LuaTeX, SyncTeX for editors, and LuaTeX's behaviour under the name
  `lualatex` or with `--compat=lualatex` for latexmk and l3build.

The full comparison with lualatex, and the test suites retex passes, are
in [docs/lualatex.md](docs/lualatex.md).

## Getting started

Install retex from a [release](docs/install.md#release-programs) or with
`cargo install retex`, next to an installed TeX Live 2025 or 2026
(details in [docs/install.md](docs/install.md)). Then:

```sh
retex paper.tex
```

retex runs the passes the document needs and reports what went wrong, with
its location in the source:

```text
error: undefined command \textbff
  --> paper.tex:3:6
  |
3 | Some \textbff{bold} text.
  |      ^^^^^^^^
  │ help: did you mean \textbf or \textbar or \textsf?

warning: undefined reference `sec:result`
  --> paper.tex:4:27
  |
4 | See Section~\ref{sec:result}.
  |                           ^
  │ help: did you mean `sec:results`? (\label{sec:results} in paper.tex, line 3)

✗ paper.pdf · 1 page · 7 KB · 0.21 s (2 passes) · 1 error, 1 warning · log .retex/paper-1a2b3c4d/paper.log
```

More in [docs/usage.md](docs/usage.md).

## Status

**Status:** 1.3.0-rc.3. Large documents compile
correctly: articles and reports, Beamer presentations, TikZ and pgfplots,
amsmath and unicode-math, fontspec with OpenType and TrueType fonts,
microtype, hyperref, biblatex and BibTeX, babel and polyglossia,
right-to-left text and complex scripts (through HarfBuzz), indexes.
retex is tested on Linux; **Windows and macOS support is experimental** (see [docs/install.md](docs/install.md#platforms)).

retex has been entirely generated by a Large Language Model (LLM). It is an
automatic machine-translation of the work of D.E. Knuth and hundreds of
volunteers who worked after him to make TeX a fantastic typesetting system. All
credits goes to them.

retex is a clean-room implementation: no code of another TeX
implementation has been read, whatever its license; its behaviour comes
from lualatex's output, LuaTeX's documented Lua API, published
specifications, and Knuth's published programs (`tex.web`), read as
documentation. See [docs/provenance.md](docs/provenance.md).

## Documentation

* [docs/install.md](docs/install.md), [docs/usage.md](docs/usage.md):
  installing and using retex
* [docs/lualatex.md](docs/lualatex.md): retex compared with lualatex,
  conformance; [docs/benchmarks.md](docs/benchmarks.md): timings
* [ROADMAP.md](ROADMAP.md): status and plans; design notes in
  [docs/design/](docs/design/), the milestones in
  [docs/milestones.md](docs/milestones.md), TeX Live 2026 in
  [docs/tl2026.md](docs/tl2026.md)
* [ARCHITECTURE.md](ARCHITECTURE.md): crate layout and design
* [CONTRIBUTING.md](CONTRIBUTING.md): engineering rules, provenance, testing
* [DEPENDENCIES.md](DEPENDENCIES.md): why each external crate is used

## License

CC0-1.0. See [LICENSE](LICENSE).
