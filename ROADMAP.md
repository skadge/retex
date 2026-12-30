# retex roadmap

retex is a TeX engine written in Rust that aims to be a drop-in replacement for
`lualatex`:

* Documents that compile with LuaLaTeX compile with retex.
* Output PDFs render pixel-identically (300 dpi `pdftoppm`
  rasters). Feature parity is the goal; byte-identical logs are needed
  only in compatibility mode.
* Wall-clock time at least 10× shorter than `lualatex`'s on the same input.

Details live in the manual (`docs/manual`: its history of M0–M7 and the
1.0 gates, `chapters/history.tex`) and in design notes: `docs/design/performance.md` (P3),
`docs/design/svg.md` (P1 and SVG output),
`docs/design/profiling.md` (P8),
`docs/design/packages-on-demand.md` (P2),
`docs/design/incremental-rebuilds.md` (P4), `docs/design/figure-cache.md`
(P5), `docs/design/lsp.md` (P7),
`docs/design/collaboration.md`
(editing together in the browser), `docs/design/gitlab.md` (GitLab
projects in the browser editor); TeX Live 2026 (P14) is in the manual's
`chapters/testing.tex`.

## Principles

- **Litmus test**: the pgf/TikZ suite (`cargo xtask pgf`). With the
  latex2e, expl3 and babel suites, the gate is "retex passes every test
  that real luatex passes".
- **Output modes**: by default, short readable messages; with
  `--compat=lualatex` (or as `luatex`/`lualatex`), LuaTeX's exact terminal
  output and logs, for tools that parse them.
- **Samples**: the gate's documents (`tests/gate/`) and the showcase
  documents (`samples/`) must stay raster-identical to lualatex's, and so must three local real-world
  documents that cannot be published (two ACM articles, a 30-page
  proposal), each built with a single `retex` run.
- **Reference environment**: LuaHBTeX 1.22.0 (TeX Live 2025/Debian), LaTeX
  2025-11-01, expl3 2026-01-19; TeX Live 2026 (LuaHBTeX 1.24) through
  `--tl 2026`. Rust 1.93; minimum 1.88 (Ubuntu 24.04's `rustc-1.89`).

## Status

| item | status |
|---|---|
| M0–M6 | done: text, Lua API, math, graphics and PDF, pgf/TikZ, fonts and languages; every sample raster-identical (`docs/manual/chapters/history.tex`) |
| M7 | partly done: preamble snapshots, CTAN/arXiv corpus runner (`cargo xtask corpus`, `docs/manual/chapters/testing.tex`), fuzzing (`crates/retex-fuzz`: generated and mutated TeX, LaTeX, Lua, LPeg, MetaPost, BibTeX, fonts, images, SVG and PDF, compared with lualatex, texlua and mpost where they apply; the panics, hangs and crashes of the campaigns of 2026-11-05 and 2026-11-06 fixed in 1.8.0). Open: running the corpus and the fuzzers nightly, the ini log fixtures that fail when another fixture is added |
| 1.0 | released 2026-10-20: conformance, command line and SyncTeX gates met, five suite tests accepted as exceptions (four latex2e `tlb-utf8-*-cp1252`, pgf `pgfmanual-en-base-images`) |
| 1.1 | done: native macros, SVG import and output, TeX Live 2026 (see below) |
| 1.2 | done: incremental `--watch` rebuilds (P4), experimental Windows and macOS support, release programs (see below) |
| 1.3 | 1.3.0-alpha.1, alpha.2 and rc.1 on 2026-10-23, rc.2, rc.3 and 1.3.0 on 2026-10-24: the reworked command line, native l3regex, intarrays and pgfkeys, `retex profile` and `retex explain` (P8), experimental ODP and ODT output |
| 1.4 | released 2026-10-26 (beta.1 and beta.2 on 2026-10-25, beta.3 to beta.6 on 2026-10-26): BibTeX, biber and makeindex in process (no external programs, bibliographies and indexes in the browser), HTML and Markdown output, a corpus of 614 documents (the beamer user guide included), `progress` records in the JSON output |
| 1.5 | released 2026-10-27: `--accessible` (tagged PDF/UA-2 output and accessibility checks, in the browser too), the figure cache (P5), rebuilds in the browser resume from `\begin{document}` (memory snapshots) |
| 1.6 | 1.6.0-beta.6 on 2026-10-29, beta.7 and beta.8 on 2026-10-30: `retex lsp`, a language server (P7), also in the browser editor; the retex manual (`docs/manual`), which the browser editor opens on a first visit; MetaPost in process (`retex-mp`, ported from MetaPost 2.11) for luamplib (released from the `1.6` branch) |
| 1.7 | released 2026-11-03 (alpha.1 on 2026-10-30, alpha.2, alpha.3, beta.1 and beta.2 on 2026-10-31, beta.3 on 2026-11-02), from `main`: retex as a library (`retex::Retex`) and a Python package (`crates/retex-python`), pages as images (numpy); luatexja; minted without Python; TeX Live 2026's packages' documentation checked; lualibs' functions |
| 1.8 | released 2026-11-06 (alpha.2, alpha.3, beta.1 and beta.2 on 2026-11-03, beta.3 on 2026-11-04; alpha.1 withdrawn), from `main`: PDF/X-4 and PDF/X-1a output (`-output-format=pdf-x4`, `pdf-x1a`), with bleed and crop marks, black overprint and print checks after GWG 2022 (P16); missing TeX Live packages downloaded (`retex packages`, `retex config`); the TeX Live year (`--tl`); without TeX Live, a TeX Live tree of retex's own; smaller PDFs (lossy WebP as JPEG, an SVG's repeated shapes written once) |
| 1.9 | released 2026-11-09, from `main`: glossaries (makeglossaries), BibTeX for each bibliography of multibib, bibunits, bibtopic and chapterbib, nomencl and the index package's indexes, all in process; `sbix` images, `COLR` version 1 and SVG glyphs in colour; the corpus and gate oracles run these programs for lualatex |
| 2.0 | 2.0.0 on 2026-11-22 (beta.1 on 2026-11-15, beta.2 on 2026-11-16, beta.3 on 2026-11-18, beta.4 on 2026-11-19), from `main`: `--compat=pdflatex` (pdfTeX's identity and primitives, 8-bit input, pdflatex's format, TeX82's hyphenation, ligatures and kerns, the PDF as pdfTeX writes it); JPEG XL images; in beta.2, the identity chosen from the document; in beta.3, variable fonts (TrueType and CFF2); in beta.4, fixes from a survey of TeX Live 2026's documentation |
| 2.1 | 2.1.0 on 2026-11-22, from `main`: the embedding API for editors (`docs/design/embedding.md`, phases 1 to 3): a worker process (`retex worker`, `retex::Worker`) with preamble snapshots, unsaved buffers, cancelling and a Landlock sandbox; fragments; SyncTeX, symbols, progress and further outputs in the library; `retex-synctex`; next, phase 4 (typed language-server queries) in 2.2 |
| 2.2 | 2.2.0 on 2026-11-22, from `main`: hints for `.bib` files; ODT running heads and feet, small capitals and fixes (#37 to #40); for hosts, `Retex::spawn`, titles of fixes, `render_pdf` and `decode_rgba8`, `Server::start_build`; groundwork for DOCX and PPTX (`docs/design/ooxml.md`) |
| 2.3 | 2.3.0 on 2026-11-23, from `main`: for hosts, draft PDFs while the passes run, PDF/X and its print checks as data (R13), `BuildHandle::canceller`, SyncTeX fixes; next, fragments in the browser and typed language-server queries (R8) |
| 2.4 | 2.4.0 on 2026-11-24, 2.4.1 the same day (ligatures and substitutions defined with `addfeature`), from `main`: DOCX and PPTX output (experimental, `docs/design/ooxml.md`); ODT running heads, chapter and front-matter page styles (#42 to #44); typed language-server queries (R8); `retex-fragments`; the worker's confinement on macOS and Windows |
| 2.5 | 2.5.0 on 2026-11-24, 2.5.1 on 2026-11-25 (office and HTML output fixes, #51 to #54, #56, #57, and TeX rules; SVG visibility warning and font fallback, #55, #58), 2.5.2 on 2026-11-26 (the library's documentation on docs.rs, a guide with a chapter on fragments; SVG pages for other programs), from `main`: HTML for websites (a page per chapter, files beside the page) and the manual in HTML on the website; PPTX slide master, embedded fonts and media extension; `--overlays=slides`; ODT fixes from the `odt-check` suite (#45 to #48 and more); `.bib` hints for ISBNs and title case (#49, #50); a language-server quick fix adding a missing package; package downloads and `PWD` in the WebAssembly module (TeXCraft R14 to R17) |
| 2.6 | 2.6.0 on 2026-11-27, 2.6.1 on 2026-11-28 (pdflatex's hyphenation patterns in a bundle or an own tree, downloaded per language), 2.6.2 on 2026-11-28 (print PDFs in the browser, #56; `Retex::prepare`), 2.6.3 on 2026-11-28 (`retex prepare`), from `main`: bundles of TeX Live packages (`retex bundle`, the crate retex-data 2026.0.0, the feature `bundled`; `docs/design/bundles.md`); named styles in ODT, DOCX, ODP and PPTX; safeguards against expansion loops (`--max-expansions`, `Retex::timeout`); variable fonts' metrics; citations linked in HTML and office output; hints about obsolete packages; fncychap chapter heads in ODT (#59) |
| 2.7 | 2.7.0 on 2026-11-29, 2.7.1 the same day (the French manual's appendices in its contents with TeX Live 2026), 2.7.2 the same day (the bundle `core` with common packages of books, retex-data 2026.1.0), 2.7.3 the same day (T1 text in pdfLaTeX mode without cm-super, #70), from `main`: the manual in French, German, Italian and Spanish (#66); fonts asked for by family name downloaded with their package; lualatex's outlines for variable fonts in the default mode (#60, #62); PDF/X colour profiles downloaded (#67); `retex prepare` in the WebAssembly module (#69); the browser demo without a TeX tree, its packages from texlive.skadge.org |
| 2.8 | 2.8.0 on 2026-11-29, from `main`: the shell escape of retex in programs in four modes (`ShellEscape`), by default only the commands retex answers itself, so that minted works through `Retex`, the `Worker` and Python (#71) |
| 2.9 | 2.9.0 on 2026-11-30, 2.9.1 on 2026-12-02 (a main file with spaces in its name), 2.9.2 on 2026-12-05 (BibTeX styles downloaded, #73), 2.9.3 on 2026-12-06 (`\include` from a subfolder through the worker, #74), from `main`: every check of a PDF/X and of a tagged PDF with its result, passes and checks that could not run included, in the library (`Outputs::checks`), the JSON records and the list `--verbose` prints, which gains the accessibility checks (#72) |
| 2.10 | 2.10.0 on 2026-12-07, 2.10.1 the same day (BibTeX or biber before the first pass after a `.bib` edit, #76; `latex::plain` spells logos and ellipses, #78; the text of CJK documents extracted as with lualatex, #77); 2.10.2 on 2026-12-08 (the LSP's package order hints mark the name, #79, and move hyperref or cleveref as a quick fix, #80); 2.10.3 on 2026-12-09 (`\left(` grows in math fonts loaded with `+ssty=0`, #81); 2.10.4 on 2026-12-09 (a search path per build, also from `latexmkrc`, #84; worker builds with an engine named, #85, which is kept, #86; `fonts.definers.read` gives a font table, #82; the options of LuaTeX's math primitives, #83; font maps of downloaded packages); 2.10.5 on 2026-12-10 (ligatures of text fonts in math, #89; kerns of math fonts and of scripts, #90, #91; `node.rangedimensions`, #92; fonts by name and on Windows, #87, #88; Windows paths, #94; `--no-aux-dir`, #95); 2.10.6 on 2026-12-11 (tcolorbox listings with minted keep their own code, #96; the browser demo's packages from texlive.texcraft.online); 2.10.7 on 2026-12-13 (SyncTeX forward search for a `\chapter` line finds the chapter's heading, #97); 2.10.8 on 2026-12-15 (Arabic lines justified by Babel with kashidas keep their right-to-left order, #98); 2.10.9 on 2026-12-16 (luatexja in the browser editor, #99); 2.10.10 on 2026-12-16 (the PostScript base fonts in retex's own tree, #101; `--shell-in-process`, #102; ligatures in the notes of box warnings, #100); 2.10.11 on 2026-12-18 (right-to-left boxes, vboxes and pages placed as in LuaTeX, #105; at most 32 page checkpoints per build, #106), from `main`: a lossless reader of `.bib` files with byte ranges, the name parser, LaTeX decoding and the fields of each entry type, public in `retex-bib` for editors (#75) |
| 2.11 | 2.11.0 on 2026-12-18, from `main`: an archive of the browser module for embedders with its host ABI (version 1) and a conformance test (#104); vertical writing with LuaTeX-ja (#108); the PDF's producer names retex in the default mode, and LuaTeX 1.24 is reported with TeX Live 2026 (#109); a worker build whose format cannot be built ends as failed (#107); 2.11.1 on 2026-12-23 (Lua callbacks, #114; the `tex` library, #111, #113; kerns, ligatures and math data in Lua font tables, #111, #115) |
| 2.12 | 2.12.1 on 2026-12-25, from `main`: EPUB output; formulas as MathML in HTML; one model of the document (`retex-flow`, `docs/design/flow.md`) behind the ODT, DOCX, HTML, EPUB and Markdown outputs; `hyperref`'s internal links in them |
| 2.13 | 2.13.0 on 2026-12-26, from `main`: simple and accurate layouts of the HTML and EPUB outputs, and lighter pages (`docs/design/odf.md`); spaces, headings and small capitals of the text formats from TeX; right-to-left text and Indic scripts in them; faster builds; exports in the WebAssembly module (#117) |
| 2.14 | 2.14.0 on 2026-12-26, from `main`: the differences with lualatex left in the corpus traced and fixed; the Lua libraries `pdfe`, `img`, `pdfscanner` and `zip`, lualibs, font features defined in Lua (luatexko); Arabic in `mode=node`; math accents and braces (#118); the package manuals of the TeX Live 2026 sweep (`docs/design/tl2026-sweep.md`); 2.14.1 on 2026-12-27 (name hashes with biblatex 3.19; the text of old-style digits, #119); 2.14.2 the same day (JSON records with an engine named, #120); 2.14.3 the same day (faster Japanese documents; malformed input of the Lua libraries, #116); 2.14.4 on 2026-12-28 (documents that are up to date are not built again; exports); 2.14.5 on 2026-12-29 (notes and cross-references of the exports; ligatures between hyphenation points, #121); 2.14.6 the same day (editable formulas in ODT and DOCX; bad boxes apart from the warnings, #124; opacity of fonts and `luaotfload.patch_font`, #125) |
| 2.15 | 2.15.0 on 2026-12-29, from `main`: tables in right-to-left documents (#127); lines, formulas, listings and tables of the ODP and PPTX exports (#126); `TEXFONTS` from a `latexmkrc`; 2.15.1 on 2026-12-30 (`--log-file`, #129; lists, tables and accents of the slide exports, #128; kerns changed by `patch_font`, and the callbacks `new_graf` and `wrapup_run`, #125) |
| browser | a demo since 1.4.0, published on GitLab Pages by CI (`cargo xtask wasm --site`), kept so that the WebAssembly build does not rot; no new features are planned for it. Editors, on the desktop and in the browser, are [TeXCraft](https://www.texcraft.online)'s, which uses retex as its LaTeX engine; retex provides the engine, the WebAssembly module, the language server and the APIs they use (`docs/design/embedding.md`) |
| speed | the 10× target is not met: 7.5× on m0; one pass of the real-world documents 1.8–3.1×, their full builds 1.8–6.2× (docs/manual/chapters/performance.tex); the corpus (647 documents) a median 2.7×, 2.0× in total; ProfCollege, the slowest, 1.7× (`docs/design/performance.md`); P3 is the plan |
| real-world samples | raster-identical to fresh lualatex builds with TeX Live 2025 and 2026 (lualatex, BibTeX or biber, lualatex ×2) |

## 1.1

1. **Native macros** (from P3): hot LaTeX, expl3, pgfmath, l3fp, xcolor,
   etoolbox and hyperxmp macros run as engine operations with the same
   results; differential tests against TeX Live 2022 to 2026.
2. **SVG** (P1): `\includegraphics{figure.svg}` and `\includesvg` without
   Inkscape (1304 of 1317 tests of resvg's suite outside filters);
   `--output-format=svg` writes one Inkscape-style multi-page SVG file.
   Open: filters, mesh shadings. See `docs/design/svg.md`.
3. **TeX Live 2026** (P14): with a 2026 format, output as TeX Live 2026's
   lualatex (LuaTeX 1.24's math italic corrections); TeX Live 2025
   unchanged. The samples, the real-world documents and the four suites
   (`--tl 2026`) pass as with TeX Live 2025. See `docs/manual/chapters/testing.tex`.

## 1.2

1. **Incremental rebuilds** (P4): `--watch` resumes from the last page
   checkpoint before an edit, and writes the PDF from both builds once the
   state is the previous build's again (Linux). See
   `docs/design/incremental-rebuilds.md`.
2. **Windows and macOS**, experimental: checked from Linux only
   (`cargo xtask cross [--wine]`). Open: runs on the real systems,
   MiKTeX, hosted CI runners.
3. **Release programs**: a tag's GitLab pipeline builds retex for Linux,
   Windows and macOS. A manual page, `retex.1`.

## Integration target: retex in the browser

No longer a target: the editor work, on the desktop and in
the browser, is now TeXCraft's (https://www.texcraft.online),
which embeds retex. retex's own page stays as a demo and as a test of the
WebAssembly build. The plan below is kept as a record.

The next milestone brings several items together (P2, P4, P10, the SVG
output, the JSON messages, SyncTeX): a lightweight editor in a web
page, the source on the left and the typeset pages on the right,
rebuilt as one types, with everything running in the browser. It is
deployed on GitLab Pages, a static site with no server of its own.

1. **retex in WebAssembly** (P10). The engine and its Lua, built for
   `wasm32` (the vendored Lua is C, so it needs a WebAssembly C toolchain such as
   wasi-sdk or Emscripten). Missing there: `fork` (preamble snapshots
   and page checkpoints kept in memory instead), the file system
   (kpathsea and the output files over a virtual file system), threads
   (GitLab Pages cannot send the cross-origin isolation headers that
   shared memory needs), external programs (no shell escape; BibTeX
   natively or prebuilt `.bbl` files first, biber later or not at all).
2. **Packages from CTAN, cached in the browser** (P2). An index of TeX
   Live's files (which package holds `tikz.sty`, which archive), built
   from the TeX Live database and published with the site; the archives
   fetched from a CTAN mirror on first use (or from a copy published
   with the site where mirrors do not allow cross-origin requests),
   unpacked and kept in the browser's storage (IndexedDB or the origin
   private file system), per TeX Live version. The format and the fonts
   the same way: the first build downloads the base, later ones nothing.
3. **Pages without a PDF viewer**: each page as SVG (retex-svg), shown as
   it is shipped out, the build running in a Web Worker so that typing
   never waits.
4. **Rebuilds as one types** (P4): resuming from the last page checkpoint
   before the edit; a typical edit visible in well under a second once
   the packages are cached.
5. **The editor**: a small code editor (CodeMirror, say), retex's
   diagnostics (`--message-format=json`) shown at their lines, clicks
   from the source to the page and back (SyncTeX), the PDF to download,
   the project's files (several `.tex` files, images, `.bib`) kept in the
   browser.
6. **Deployment**: a GitLab Pages job in `.gitlab-ci.yml` that builds the
   WebAssembly module, the package index and the page, on each release.

A first size budget, measured on 2026-10-23 with 1.3.0-alpha.2 on the
hello-world sample m0 (an `article` with one line), compressed with gzip
(GitLab Pages serves precompressed `.gz` files) / xz (close to brotli):

| part | size | compressed |
|---|---|---|
| the engine (the Linux x86-64 program, stripped, as a stand-in for WebAssembly) | 13.6 MB | 5.5 / 4.0 MB |
| retex's `lualatex.fmt`, built once from `latex.ltx` (or built in the browser from its sources: 86 files, 5.2 MB, 0.63 MB with xz) | 10.3 MB | 1.1 / 0.6 MB |
| the files m0 reads with the format (11: `article.cls`, `size10.clo`, `lmroman10-regular.otf`, the kernel's Lua, l3backend) | 240 KB | 84 / 73 KB |
| the index of TeX Live's files (from `ls-R`, 161 000 entries) | 4 MB | 0.6 / 0.4 MB |
| total for a first visit | | about 7 / 5 MB |

The engine dominates. It is not built for size yet (`opt-level = "z"`,
LTO, `panic = "abort"` and `wasm-opt -Oz` usually save 20–40%, and the
browser does not need the command line or the ODP support), so 3–6 MB
compressed is the expectation, to measure first. Later documents fetch
only their own packages and fonts (pgf is 1–2 MB uncompressed, an
OpenType font 0.1–1 MB).

Status (2026-10-27): items 1, 3, 5 and 6 are in place. Item 2 serves
the packages from the site itself (CTAN mirrors send no CORS headers),
the format and the files the examples read made with it. Item 4 is
half done: rebuilds resume from `\begin{document}` (the preamble
snapshot as a memory image, 1.5.0), page checkpoints not yet. Beyond item 5,
projects come from GitLab and go back to it as commits
(`docs/design/gitlab.md`; GitHub later). Open against the
goal below: Safari, the cold-cache time (18 s for the article on the live
site), the samples checked in the page, edits under a second in large
documents.

Done when: the samples and a beamer deck build in the published page with
the same pages as the native retex (raster-identical), from a cold cache
in a reasonable time on an ordinary connection, and an edit in a
cached document shows in under a second; the page works in current
Firefox, Chrome and Safari.

## Next

Larger features first (P2, P3), then features beyond what lualatex offers
(P4–P13), using what only an engine that knows its own state, can snapshot
it and is fast enough to rerun constantly can do. The browser target
above is in place (P10, P2's half for the browser) and handed over to
TeXCraft; P2, P5, P6, P7, P9
and P16 are done in a first form, with the open items listed under each.

- **P2, packages on demand**: fetch a missing TeX Live package, cache it
  and go on, so `cargo install retex` is enough for most documents
  (`docs/design/packages-on-demand.md`). Done in 1.8 natively (`retex
  packages`, `retex config`, a TeX Live tree of retex's own without an
  installed TeX Live; `docs/design/package-download.md`); the browser
  version fetches its packages from the site.
- **P3, faster macro execution**: more native libraries (l3keys,
  transcendental l3fp functions, pgf points), then precompiled macro
  bodies, inline caches, expansion traces, and only then native code
  (`docs/design/performance.md`).
- **P4, sub-second rebuilds and live preview**: `--watch` resumes from
  the last page checkpoint before an edit and, once the state is the
  previous build's again, writes the PDF from both builds at once, then
  checks it (done). Next: a preview server, and page checkpoints in
  the browser (its preamble snapshot is done) (`docs/design/incremental-rebuilds.md`).
- **P5, automatic caching of expensive figures**: TikZ pictures reused
  across builds by fingerprint, exactly and without `-shell-escape`.
  Done: on by default, `tikzpicture` environments read from files, in a
  paragraph or a formula (`docs/design/figure-cache.md`); the corpus's
  134 documents with TikZ give the same PDFs with it. Next: pictures
  that start their paragraph (alone in a figure: LaTeX's paragraph hooks
  restart it), pictures in macros and `\tikz` commands, other
  environments (`tikzcd`, `forest`), pictures with PDF objects.
- **P6, syntax highlighting without shell escape**: minted highlighted
  natively, without Python or Pygments. Done: minted 3's latexminted in
  process (`retex-highlight`), byte for byte as TeX Live's for Python,
  C, C++, CUDA, Rust, Java, Go, JavaScript, TypeScript, JSON, Bash, TeX, XML,
  YAML, Markdown, R, Julia and MATLAB, all options but `rangeregex`, all
  Pygments styles; minted 2 (TeX Live 2024 and earlier, `minted2.sty`
  later) with its `pygmentize` calls answered in process (1.8). Next:
  more lexers (by what the corpus uses), `pycon`, `rangeregex`.
- **P7, a language server driven by the engine**: diagnostics, go to
  definition, completion and hover from the engine's own state, natively
  (`retex lsp`) and in the browser editor (`docs/design/lsp.md`).
  `retex lsp` gives diagnostics and fixes from builds on save, the hints
  as one types, hover, definitions, references, completion and the
  outline, from the `--symbols` index; so does the browser editor, with
  the server in a worker. Next: unsaved buffers and incremental builds
  natively, for the editors that use it (TeXCraft's first).
- **P8, profiling and explaining documents**: `retex profile` (which
  packages and macros take the time) and `retex explain '\macro'` (what
  a command is and where it was defined, down to `latex.ltx` lines) are
  done. Next: explaining a command at a line of the document
  (`docs/design/profiling.md`).
- **P9, retex as a library and a math renderer**: a Rust API with Python
  bindings, done in 1.7 (`retex::Retex`, `crates/retex-python`).
  Open: preamble snapshots in embedded builds, which run on a thread of
  the host program (Python, …) and so cannot fork. Each build would run
  in a child `retex` process instead, which can snapshot as the program does
  and keeps a crash out of the host; formulas to SVG at millisecond
  latency.
- **P10, WebAssembly build**: done, the browser target above (WASI,
  an in-memory file system, files fetched from the site). Done too:
  preamble snapshots as memory images, in place of `fork`. Open: page
  checkpoints the same way, the module's size, and what TeXCraft asks
  for (`docs/design/embedding.md`).
- **P11, reproducible builds**: `retex.lock` and byte-identical PDFs
  anywhere.
- **P12, accessibility checks**: `--accessible` (done): LaTeX's tagging
  for any document, PDF/UA-2 as veraPDF checks it, and checks of what
  screen readers need (title, language, alternative text of images and
  TikZ pictures). Tagged builds of 41 arXiv papers from 2024
  (`corpus run --prelude '\DocumentMetadata{tagging=on}'`): of the 31
  that both engines finish, 21 are identical to tagged lualatex's; in
  some of the others lualatex leaves the first page without marked
  content and retex does not. Next: those differences, tagging's speed
  (retex is only as fast as lualatex there, because tagging runs in Lua
  callbacks), more of the structure checked natively (tables' headers,
  reading order), and an accessible preview in the browser editor.
- **P13, colour fonts and emoji**: done. With `Renderer=HarfBuzz`,
  colour bitmap glyphs (`CBDT`/`CBLC`, Noto Color Emoji; 1.7) and
  `sbix` images (1.9) are drawn as images, and colour layers
  (`COLR` version 0 with `CPAL`, Twemoji Mozilla; 1.8) as their layers,
  as LuaTeX draws them. `COLR` version 1 glyphs and SVG glyphs, which
  LuaTeX draws as their base glyphs, are drawn in colour (1.9,
  LuaTeX's drawing with `--compat=lualatex`), with LuaTeX's boxes.
  Open: the text colour in paint graphs (black for now), variations of
  variable colour fonts.
- **P14, other TeX Live versions**: TeX Live 2026 is done; later years
  the same way (observe the new luatex, choose its behaviour from the
  format, keep older years unchanged).
- **P15, more image formats**: done for JPEG 2000 and JBIG2 (embedded
  as LuaTeX embeds them, `.jp2` and `.jpx` declared to graphicx) and
  for GIF (first frame), WebP, TIFF and JPEG XL, which lualatex refuses
  (a JPEG XL transcoded from a JPEG is embedded as that JPEG). They are decoded
  once and kept in the image cache, alpha as a soft mask, the extensions
  declared to graphicx; a lossy WebP is written as a JPEG (1.8). Open:
  AVIF (no established pure-Rust decoder of AV1 yet). Decided: EPS
  figures are converted by Ghostscript (epstopdf's `repstopdf`), as
  with pdflatex and lualatex; no built-in PostScript interpreter. EPS is
  a legacy format, mostly found in documents that already need
  Ghostscript, and a converter of retex's own would draw figures
  differently from the references (Ghostscript's). The browser version
  cannot convert EPS figures.
- **P16, PDF for the press**: PDF/X-4 and PDF/X-1a from any document
  (1.8): output intents by name, `--bleed` and `--crop-marks`, black
  overprint, fonts set at their true size, and print checks after GWG
  2022 traced to the source line (the bleed on the rendered page), listed
  at the end of the build (`docs/design/pdfx.md`,
  `docs/design/pdfx-preflight.md`). Open: PDF/X-1a files are large where
  transparency is flattened into images (24 MB for the magazine), and
  the bleed check is only as faithful as retex's own renderer.
- **P17, pdfTeX compatibility**: `--compat=pdflatex`, for documents
  written for pdflatex, and the choice of identity from the document
  (`docs/design/pdftex-compat.md`, phases 0 to 9). Done: a curated set
  of pdflatex documents (`tests/pdftex/`, `cargo xtask oracle --reference
  pdflatex`); for IniTeX, pdfTeX's identity, most of its primitives and
  its IniTeX values; identity detection from the sources (`--verbose`);
  8-bit input, pdflatex's format, TeX82's hyphenation, ligatures and
  kerns, and pdfTeX's PDF (text positioning, widths, font expansion),
  in 2.0.0-beta.1; the identity chosen from the document, and pdfTeX's
  line breaking with font expansion and TeX82's kerns around braces and
  ligatures, in 2.0.0-beta.2. Next: the open items of the note's
  phase 6 (pdfTeX's text positions in expanded lines), pdfTeX's PDF
  byte layout.
- **P18, Typst documents (to be decided)**: compile `.typ` documents
  with Typst's crates, and write them with Typst's PDF export or with
  retex's PDF writer (PDF/X, the OpenDocument and HTML converters).
  Undecided: the dependency on Typst's crates and its size, and the
  departure from reimplementation (`docs/design/typst.md`).

Smaller items, low priority:

- **TrueType outlines in `loadshapes`**: `fonts.handlers.otf.readers.loadshapes`
  gives CFF fonts' outlines, as luaotfload does; TrueType glyphs have
  no `segments` yet. luaotfload converts their quadratic curves to
  cubic segments (fractional control points), each contour starting
  with a move and a line to the same point (observed).
