# retex

[![crates.io](https://img.shields.io/crates/v/retex)](https://crates.io/crates/retex)
[![docs.rs](https://img.shields.io/docsrs/retex)](https://docs.rs/retex)
[![User manual (HTML)](https://img.shields.io/badge/User_manual-HTML-2E7D32)](https://severin-lemaignan.gitlab.io/retex/retex-manual.html)

retex is a TeX engine written in Rust, a clean-room reimplementation of
`lualatex`. It reads the LaTeX packages and fonts of TeX Live and writes
the same PDF: on the documents of its test suite, the pages are
pixel-identical to lualatex's at 300 dpi. This crate is both the `retex`
program and the library that embeds the engine in a Rust program.

The library is the subject of this page. A program that depends on
`retex` compiles LaTeX documents in its own process and receives the
PDF, the diagnostics and the other output formats as values, without
`lualatex`, `bibtex`, `biber`, `makeindex`, Python or Inkscape on the
machine. The engine and the tools around it are published as separate
crates, listed below. We are not aware of another set of Rust crates
that covers as much of a LaTeX tool chain.

![A page typeset by retex: article layout, TikZ figure, transformed images, rotated mathematics, and Arabic and Hindi text](https://gitlab.com/severin-lemaignan/retex/-/raw/main/samples/hero/hero.png)

## A first build

```toml
[dependencies]
retex = "2"
```

```rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let doc = retex::Retex::new().compile(
        r"\documentclass{article}
\begin{document}
Hello, world! $e^{i\pi} + 1 = 0$
\end{document}",
    )?;
    std::fs::write("hello.pdf", doc.pdf())?;
    for error in doc.errors() {
        eprintln!("{error}"); // document.tex:3: error: ...
    }
    Ok(())
}
```

[`Retex::compile`](https://docs.rs/retex/latest/retex/struct.Retex.html#method.compile)
runs every pass the document needs (up to five), with BibTeX, biber and
makeindex between them. The
[`Document`](https://docs.rs/retex/latest/retex/struct.Document.html) it
returns holds the PDF, the build's diagnostics (each with its file,
line, message and, where retex has one, a fix) and the log.

The packages and fonts come from an installed TeX Live (2025 or 2026).
Without one, retex downloads the TeX Live packages a document needs
into its cache (the default feature `download`). With the feature
`bundled`, the crate [`retex-data`](https://crates.io/crates/retex-data)
carries 82 packages of TeX Live 2026 (the standard classes, the AMS
packages, graphics, hyperref, TikZ, fontspec, unicode-math, biblatex,
Latin Modern's OpenType fonts and common packages of books), which is
enough for many documents without TeX Live and without a network.

## What the library does

The [guide](https://docs.rs/retex/latest/retex/guide/index.html) on
docs.rs describes the library by task, with examples.

* **Compiling.** Sources as text or as files, files held in memory, job
  names, the number of passes, the shell escape restricted to the
  commands retex answers itself
  ([guide: compiling](https://docs.rs/retex/latest/retex/guide/compiling/index.html)).
  Documents written for pdflatex compile with pdflatex's behaviour
  ([`Identity::PdfLatex`](https://docs.rs/retex/latest/retex/enum.Identity.html)).
* **Results.** Errors and warnings as
  [`Diagnostic`](https://docs.rs/retex/latest/retex/struct.Diagnostic.html)
  values with their source range and quick fixes, instead of a log to
  parse ([guide: results](https://docs.rs/retex/latest/retex/guide/results/index.html)).
* **Output formats.** From the same build: SVG, PNG images of the
  pages, HTML with reflowing text, Markdown, ODT, ODP, DOCX and PPTX
  (experimental), PDF/X-4 and PDF/X-1a with checks for print, and tagged
  PDF/UA-2 ([guide: formats](https://docs.rs/retex/latest/retex/guide/formats/index.html)).
* **Fragments.** Formulas, TikZ pictures and short texts typeset as SVG
  or PNG for another program (a note-taking application, a slide
  editor, a chat client), with their width, height and depth for
  placing them on a baseline, in batches
  ([guide: fragments](https://docs.rs/retex/latest/retex/guide/fragments/index.html)).
* **Bibliographies.** BibTeX and biber run in process between the
  passes. Compared with the original programs, BibTeX writes the same
  `.bbl` file and log with each of the 361 `.bst` styles of TeX Live
  that the tests run, and biber the same `.bbl` file in 150 of its 153
  test cases. For programs that edit `.bib` files, the crate `retex-bib`
  reads a file into items that cover its text byte for byte, with the
  byte range of every entry, key, field and value, so that a change to a
  reference can be written as a small edit of the file
  ([`retex_bib::syntax`](https://docs.rs/retex-bib/latest/retex_bib/syntax/index.html)).
  A broken entry keeps its range and the place of its error, and the
  entries after it are still read. The same crate gives biber's name
  parser ([`names`](https://docs.rs/retex-bib/latest/retex_bib/names/index.html)),
  the decoding of LaTeX in values for display and search and a folding
  to ASCII for citation keys
  ([`latex`](https://docs.rs/retex-bib/latest/retex_bib/latex/index.html)),
  and the required and optional fields of each BibTeX and biblatex entry
  type ([`types`](https://docs.rs/retex-bib/latest/retex_bib/types/index.html)).
* **Progress and cancelling.** Progress reports, draft builds,
  cancellation, builds on a thread of their own
  ([guide: progress](https://docs.rs/retex/latest/retex/guide/progress/index.html)).
* **A worker process for editors.**
  [`Worker`](https://docs.rs/retex/latest/retex/struct.Worker.html) runs
  builds in a separate process that keeps a snapshot of the document at
  `\begin{document}` (Linux and macOS), so that a rebuild after a change
  in the body takes tens of milliseconds. It overlays unsaved buffers on
  the project's files, cancels a build that a newer request replaces,
  and can be confined by the operating system to the project's
  directories (Landlock on Linux)
  ([guide: worker](https://docs.rs/retex/latest/retex/guide/worker/index.html)).
* **Editor support.** SyncTeX in both directions, the document's
  symbols (labels, citations, sections), and a language server that
  hosts embed ([guide: editors](https://docs.rs/retex/latest/retex/guide/editors/index.html)).
* **WebAssembly.** retex runs in the browser as a `wasm32-wasip1`
  module, and the crates a browser host links build for
  `wasm32-unknown-unknown`
  ([guide: wasm](https://docs.rs/retex/latest/retex/guide/wasm/index.html)).
  The editor [TeXCraft](https://www.texcraft.online)
  uses retex this way.

## The crates

| crate | what it does |
|---|---|
| [`retex`](https://docs.rs/retex) | The library (`Retex`, `Worker`, `Document`) and the `retex` program |
| [`retex-synctex`](https://docs.rs/retex-synctex) | Reads SyncTeX data: from a source line to its place in the PDF, and back |
| [`retex-fragments`](https://docs.rs/retex-fragments) | Batches of fragments typeset on pages of their own, with each fragment's box and diagnostics |
| [`retex-lsp`](https://docs.rs/retex-lsp) | A language server for LaTeX: diagnostics, fixes, hover, definitions, completion |
| [`retex-engine`](https://docs.rs/retex-engine) | The TeX engine, compatible with LuaTeX (and with pdfTeX in pdflatex mode) |
| [`retex-lua`](https://docs.rs/retex-lua), [`retex-lpeg`](https://docs.rs/retex-lpeg) | LuaTeX's Lua API, and LPeg in Rust |
| [`retex-font`](https://docs.rs/retex-font) | OpenType, TrueType, Type 1, TFM and virtual fonts; shaping, subsetting |
| [`retex-hyph`](https://docs.rs/retex-hyph) | Liang's hyphenation patterns |
| [`retex-pdf`](https://docs.rs/retex-pdf) | The PDF backend |
| [`retex-pdf-reader`](https://docs.rs/retex-pdf-reader) | Reads PDF files: objects, stream filters, pages and their boxes |
| [`retex-image`](https://docs.rs/retex-image) | Images for `\includegraphics`: PNG, JPEG, JPEG 2000, JBIG2, PDF, SVG, GIF, WebP, TIFF, JPEG XL |
| [`retex-mp`](https://docs.rs/retex-mp) | MetaPost and its mplib library, in process |
| [`retex-bib`](https://docs.rs/retex-bib) | BibTeX (`.bst` styles) and biber (biblatex), in process; a lossless `.bib` reader for editors |
| [`retex-index`](https://docs.rs/retex-index) | makeindex, in process |
| [`retex-highlight`](https://docs.rs/retex-highlight) | Syntax highlighting for minted, without Python |
| [`retex-svg`](https://docs.rs/retex-svg), [`retex-odf`](https://docs.rs/retex-odf) | A PDF's pages as SVG; as ODP, ODT, DOCX, PPTX, HTML or Markdown |
| [`retex-flow`](https://docs.rs/retex-flow) | The model of a text document that these conversions share |
| [`retex-pdfx`](https://docs.rs/retex-pdfx) | A finished PDF made into a PDF/X-4 or PDF/X-1a |
| [`retex-diag`](https://docs.rs/retex-diag) | Diagnostics with their place, help and fixes |
| [`retex-kpath`](https://docs.rs/retex-kpath), [`retex-texlive`](https://docs.rs/retex-texlive) | kpathsea's file lookup; TeX Live's years, package database and downloads |
| [`retex-data`](https://docs.rs/retex-data) | A bundle of TeX Live packages (the feature `bundled`) |
| [`retex-arith`](https://docs.rs/retex-arith) | TeX's fixed-point arithmetic, exact to the bit |

All the crates have the same version number. `retex`, `retex-synctex`,
`retex-fragments` and `retex-lsp` follow semantic versioning, as do the
modules `syntax`, `names`, `latex` and `types` of `retex-bib`, which
editors of `.bib` files use
([guide: stability](https://docs.rs/retex/latest/retex/guide/stability/index.html)).
The other crates can be used on their own (BibTeX and makeindex on
files, MetaPost, PDF/X conversion, SVG output of a PDF), but their API
may change in any release; a program that uses one directly should pin
its exact version (`retex-mp = "=2.14.4"`).

The code is Rust, but for two C libraries: the Lua 5.3 interpreter that
LuaTeX documents need (vendored, through `mlua`) and, in the `retex`
crate, the mimalloc allocator. The minimum Rust version is 1.88.

## How it is tested

retex is compared with lualatex, page by page at 300 dpi, on a corpus
of 758 real documents (arXiv papers from 2001 to 2026, CTAN package
manuals, among them the pgf/TikZ manual of 1323 pages), and runs the
l3build test suites of the LaTeX kernel, expl3, pgf and babel. Its
BibTeX, biber and makeindex are compared with the original programs on
their outputs. The manual's chapter "How retex is tested" gives the
numbers.

One pass takes a third to a half of lualatex's time on most documents,
and full builds are two to three times faster, because later passes
resume after the preamble.

## The program

`cargo install retex` installs the `retex` program, which takes
lualatex's options and also runs the passes, BibTeX, biber and
makeindex a document needs. `cargo binstall retex` installs the binary of
the release without compiling it (Linux, macOS and Windows).

```sh
retex paper.tex                        # paper.pdf, references settled
retex --watch paper.tex                # rebuilds on every save
retex --output-format=html paper.tex   # also svg, odt, odp, docx, pptx, markdown, pdf-x4
```

Release binaries for Linux, Windows and macOS, and a Debian package,
are on the [releases page](https://gitlab.com/severin-lemaignan/retex/-/releases).
The program, its options and its compatibility with lualatex are
described in the user manual
([HTML](https://severin-lemaignan.gitlab.io/retex/retex-manual.html),
[PDF](https://severin-lemaignan.gitlab.io/retex/retex-manual.pdf)).
Python bindings are on PyPI (`pip install retex`).

## Provenance and licence

retex was written by a large language model, under a clean-room rule:
no code of another TeX implementation was read, and its behaviour comes
from lualatex's output, LuaTeX's documented Lua API, published
specifications and Knuth's published programs. The credit for TeX,
LaTeX and LuaTeX goes to D. E. Knuth and to their many contributors.
The manual's chapter on provenance gives the details.

Licence: CC0-1.0. Source, issues and the change log:
[gitlab.com/severin-lemaignan/retex](https://gitlab.com/severin-lemaignan/retex).
Contact: Séverin Lemaignan, [retex@texcraft.online](mailto:retex@texcraft.online).
