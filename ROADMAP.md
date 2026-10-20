# retex roadmap

retex is a TeX engine written in Rust that aims to be a drop-in replacement for
`lualatex`:

* **Compatible** — documents that compile with LuaLaTeX compile with retex.
* **Faithful** — output PDFs render pixel-identically (300 dpi `pdftoppm`
  rasters). Feature parity is the goal; byte-identical logs are needed
  only in compatibility mode (see *Output modes*).
* **Fast** — at least 10× faster wall-clock than `lualatex` on the same input.

## Litmus test

The project-wide acceptance test is the **pgf/TikZ test suite**
(<https://github.com/pgf-tikz/pgf>), run with `l3build` for the `luatex`
engine, with retex substituted for the `luatex` binary
(`cargo xtask pgf`):

| config | what it compares | tests |
|---|---|---|
| `config-regression` | normalized logs (`.tlg`) | ~20 |
| `config-examples` | `\showbox` dumps of every manual example (`.tlg`) | ~94 |
| `config-examples-pdf` | normalized uncompressed PDF objects (`.tpf`) | ~8 |

Step one is a baseline run with the real `luatex` on the reference machine,
because some references may need a newer TeX Live than the one installed. The
gate is "retex passes every test that real luatex passes"; the long-term goal
is all of them. The pass rate is tracked as a progress metric from M1 on.

## Output modes

* **Default:** retex reports what happened in short, readable messages
  (info, warnings, errors with file and line, the offending input and a
  hint), coloured on a terminal. TeX's classic error texts are hard to
  understand and are not reproduced here.
* **Compatibility (`--compat=lualatex`, implied when retex runs as
  `luatex`/`lualatex`):** terminal output and logs are byte-identical to
  LuaTeX's, for tools that parse them (l3build, latexmk, editors). The pgf
  litmus runs in this mode.

The engine already produces LuaTeX's exact output, so that is what
compatibility mode uses; the default mode is a presentation layer on top of
the same events.

## Real-world samples

Besides the samples in `samples/`, real-world documents that cannot be
published (a private document with biblatex/biber, an ACM paper, a beamer
deck) are kept outside the repository and used as local acceptance tests:
a single `retex` run must produce a PDF raster-identical to the `lualatex`
build of the same sources in the reference environment, at least 10×
faster.

## Reference environment

* LuaHBTeX 1.22.0 (TeX Live 2025/Debian); LaTeX2e 2025-11-01; L3 2026-01-19.
* `lualatex samples/m0.tex` takes ≈ 0.44 s wall time (see `bench/BASELINE.md`).
* Rust 1.93 (rustup). The minimum supported version is 1.88, so the
  `rustc-1.89` and `rustc-1.91` packages of Ubuntu 24.04 build retex.

## Milestones

Each milestone has samples under `samples/mN/`. It is complete when
`cargo xtask ci` is green, `cargo xtask oracle` reports no divergence on its
samples, and `cargo xtask bench` shows a speedup of at least 10×.

### M0 — Hello World *(done, v0.1.0-m0)*
`samples/m0.tex` (article class, one line of text) produces a PDF that is
raster-identical to `samples/m0.pdf`.

1. Workspace scaffold, docs, `xtask` (ci / oracle / bench / pgf).
2. `retex-arith`: TeX-exact scaled arithmetic.
3. `retex-kpath`: file lookup matching `kpsewhich`.
4. `retex-engine`: enough of TeX82 + e-TeX + LuaTeX to run `lualatex.ini`
   (`latex.ltx`) in ini mode; `\directlua` through embedded Lua 5.3 with the
   subset of the LuaTeX Lua API that `ltluatex` needs.
5. `retex-hyph`: hyphenation patterns loaded at format-creation time.
6. Format dump and load (in `retex-engine`).
7. `retex-font`: OpenType/CFF loading and a native replacement for
   luaotfload (font request syntax, scaling, ligatures, kerning).
8. Typesetting: paragraphs, page builder, output routine, `\shipout`.
9. `retex-pdf`: LuaTeX-compatible PDF backend (CID-keyed CFF fonts with
   subsetting, ToUnicode).
10. Acceptance: raster-identical output, at least 10× faster.

### M1 — Text documents
Paragraphs, sectioning, lists, footnotes, `\tableofcontents`, font switching, hyphenation, inserts and marks, text floats, two-column layout,
OpenType text fonts through `fontspec` (Libertine/Biolinum).
Samples (`samples/m1/`, each with its lualatex reference PDF):
`text-features.tex` (two columns, table of contents, lists, footnotes,
floats, cross-references, typography), `report-chapters.tex` (report class:
chapters, running heads, roman/arabic page numbers, verbatim, appendix),
`basic-math.tex` (inline and numbered displays without amsmath) and
`footnotes-math.tex` (`\thanks`, footnotes, `\textsuperscript`, small
formulas in text). Math in M1 means what these need: math mode with scripts,
fractions, radicals and big operators in traditional (TFM) fonts.
**Gate:** every sample in `samples/m1/` is raster-identical to its
reference, and a two-column ACM paper with BibTeX references (a local
real-world sample) built with a single `retex` run is raster-identical to
the `lualatex` + `bibtex` reference build, at least 10× faster.
**Automatic multi-pass compilation:** retex reruns in-process until the
auxiliary files reach a fixed point (see `ARCHITECTURE.md`, *Pass driver*), so
users never rerun by hand to get the table of contents or cross-references
right. `--passes=1` keeps classic single-run behaviour. BibTeX is run from
the pass driver when the `.aux` citations change, and biber when biblatex's
`.bcf` control file changes.
`\showbox`, `\showlists` and error messages byte-identical to LuaTeX. Run
the LaTeX kernel's own l3build `.lvt` tests as an extra log-fidelity suite.
**Readable diagnostics:** the default output mode (see *Output modes*);
a first version is in place (errors with source location, box and LaTeX
warnings, summary line).

### M2 — LuaTeX Lua API
Complete `node`/`node.direct`, `token`, `tex`, `callback`, `font`, `lang`,
`pdf`, `lfs`, `kpse`, `status`, `\latelua`, `lua.bytecode`. Real Lua packages
work: luacode, lua-ul, luacolor, pgf luamath.

### M3 — Math
OpenType MATH tables (Latin Modern Math), `\Umath*` primitives, LuaTeX's
mlist-to-hlist conversion, `amsmath`, `amssymb`, `unicode-math`.
Samples (`samples/m3/`): `amsmath-showcase.tex` (align, gather, multline,
cases, matrices, theorems), `unicode-math.tex` (OpenType math with Unicode
input, stretchy delimiters, accents) and `math-layout.tex` (limits, stacked
scripts, arrays, spacing, operator names).
**Gate:** every sample in `samples/m3/` is raster-identical to its reference.

### M4 — Graphics and PDF backend
`graphicx` (PNG/JPEG/PDF inclusion), `xcolor`, `hyperref` (annotations,
outlines, destinations), `\pdfextension` objects and resources, shadings,
patterns, transparency, `\write18` (gnuplot), `geometry`. Type 1 font
embedding (the newtx and CM math fonts of the complex project).
Images must be fast (a main cause of slow TeX runs): header-only probing,
JPEG data and most PNG data copied without decoding, lazy PDF parsing,
caching of costly conversions.
Samples (`samples/m4/`, with local test images and the `mwe` example
images from TeX Live): `graphics-raster.tex` (PNG/JPEG sizes, scaling,
rotation, transparency, CMYK and palette images), `graphics-pdf.tex` (PDF
pages, page selection, trim/clip/viewport, scaled and rotated boxes) and
`color-links.tex` (xcolor text and boxes, hyperref links, bookmarks,
metadata), and `fonts-times.tex`, `fonts-newtx.tex` and
`fonts-palatino.tex` (mathptmx, newtxtext/newtxmath and mathpazo:
virtual fonts over Type 1 fonts), and `fonts-upem.tex` (OpenType fonts
with 1024, 2000 and 2048 units per em: Inter at several sizes, Crimson,
Merriweather Sans), and `fonts-context.tex` (contextual substitutions that
see across interword spaces: Inter's `calt`), and `fonts-truetype.tex`
(TrueType fonts: DejaVu Sans and Serif in four faces at several sizes with
nested composite accents, Josefin Sans with a `STAT` table).
**Gate:** every sample in `samples/m4/` is raster-identical to its reference.

### M5 — pgf/TikZ litmus
`cargo xtask pgf` is green: first the regression tests, then the box tests of
every manual example (including graph drawing through real Lua), then the
`.tpf` PDF tests. The pgf manual builds at least 10× faster than with lualatex.
Samples (`samples/m5/`): `tikz-basics.tex` (paths, shapes, colours, line
styles, arrows, nodes), `tikz-transforms.tex` (scopes, transformations,
`\foreach`, `calc`, clipping), `tikz-plots.tex` (function plots, shadings,
opacity, transparency groups, fadings, decorations, patterns) and
`tikz-diagram.tex` (`positioning`, `fit`, `matrix`, layers, a bar chart and
a `tikz-cd` diagram) and `tikz-groups.tex` (text inside PDF forms:
transparency groups, shadows, fadings made from text, saved boxes).
**Gate:** every sample in `samples/m5/` is raster-identical to its reference,
and the pgf suite passes every test that real luatex passes.

### M6 — Fonts and languages
`fontspec`, a system font name database, TrueType `glyf` outlines and
subsetting, the full set of OpenType features, `babel`/`polyglossia`,
right-to-left text, complex scripts and `mode=harf` through HarfBuzz
(HarfRust, the HarfBuzz project's Rust port; see DEPENDENCIES.md).
makeindex is called from the pass driver, so its reruns are automatic too
(BibTeX and biber already are, from M1). babel's own regression suite
runs with `cargo xtask babel`.
Samples (`samples/m6/`): `babel-languages.tex` (French, German, Greek,
Russian), `polyglossia.tex`, `bidi.tex` (babel's `bidi=basic`, Arabic and
Hebrew), `complex-scripts.tex` (Devanagari, Bengali, Tamil, Arabic in both
renderers, Hebrew), `fontspec-features.tex` (OpenType features),
`index.tex` (makeidx) and `imakeidx.tex` (two indexes).
**Gate:** every sample in `samples/m6/` is raster-identical to its
reference, the babel suite passes every test that real luatex passes, and
the local real-world samples are accepted as described in *Real-world
samples*.

### M7 — Conformance at scale and performance
Nightly corpus runs (CTAN package documentation, arXiv sources), fuzzing
(tokenizer, font parser, PDF writer), profile-driven optimization, and
parallel font and PDF work. Faster reruns: resume a pass from a snapshot of
the engine state taken just before the first read of an auxiliary file.

## 1.0 gates

1.0 is tagged when (1.0.0 was released on 2026-10-20 with the five
conformance exceptions below accepted):

1. **Conformance**: every test that real luatex passes in the latex2e, l3
   and pgf suites also passes with retex (accepted for 1.0: five tests,
   see *Status*).
2. **Command line**: every `luatex` option is accepted and has its effect
   (done; see CHANGELOG).
3. **SyncTeX**: `-synctex=1` writes a `.synctex.gz` file with which
   forward and inverse search (`synctex view`, `synctex edit`, as editors
   use them) give the same results as lualatex's file on every sample
   in `samples/m1`–`m5` and the local real-world samples, and that is
   byte-identical to lualatex's (paths normalized) on simple documents.
   The format comes from `man 5 synctex` and lualatex's observed output
   (done: no search differs and the files are byte-identical on all of
   them; `tools/synctex-compare.py`).

## 1.1

1.1 has three parts, in this order:

1. **Native macros** (from P3, done): branch `perf-native` is merged.
   It replaces hot LaTeX, expl3, pgfmath, l3fp, xcolor and
   etoolbox macros by engine operations with the same results.
   **Gate:** every suite, sample and ini-log test stays identical. The
   native differential tests pass against TeX Live 2022 to 2026. `bench/`
   and the real-world samples are measurably faster. (Met: one pass of
   the ACM article 4.0 s to 1.8 s, of the ACM test article 6.2 s to 4.2 s,
   of the project proposal 4.8 s to 4.1 s; `bench/` 2–10% faster.)
2. **SVG** (P1, and SVG output):
   - **Import**: `\includegraphics{figure.svg}` and `\includegraphics{figure}`
     (graphicx gets a `.svg` rule and extension, in the default mode only;
     `--compat=lualatex` stays as lualatex). Each SVG file becomes a
     one-page PDF in memory (`retex-image/src/svg.rs`, from `usvg`'s
     tree, written by retex), and from there on it is an included PDF
     page: scaling, boxes, caching and form XObjects are unchanged. Text
     is drawn as outlines, with an invisible text layer (a glyph-less
     Type 3 font with a ToUnicode map) so that it can be searched and
     copied. Filters (blur, shadows) are left out for now: the figure is
     drawn without them, with a warning. `\includesvg` of the `svg`
     package goes through the same path, without Inkscape. (Done:
     `cargo xtask svg` passes 1304 of the 1317 tests of resvg's suite
     outside filters; matplotlib and Inkscape figures match Chrome's
     rendering within anti-aliasing.)
   - **Output**: `--output-format=svg` writes the whole document as one
     SVG file, laid out as Inkscape lays out a multi-page document: the
     pages side by side on one canvas, each declared as an
     `inkscape:page` in `sodipodi:namedview` and drawn in its own layer
     group. Glyphs become shared `<path>` definitions taken from the
     embedded font outlines, with the text kept in an invisible layer
     so it can be searched and copied. Rules, colour, links, images and
     pgf's graphics map to SVG directly. Included PDF pages are
     translated from their content streams. (Done, in `retex-svg`: the
     whole PDF is translated, so included PDF pages come for free; pages
     are stacked vertically. Every sample's pages match their PDF within
     anti-aliasing in rsvg and Chrome. Not translated: mesh shadings,
     JPEG 2000 images.)
   - **Reference**: there is no lualatex reference. For import, Chrome's
     rendering of each SVG, compared at 300 dpi within a small tolerance,
     on resvg's test suite and on real figures (matplotlib, Inkscape,
     draw.io). For output, retex's own PDF: each SVG page rendered by
     Chrome must match the PDF page's raster within the tolerance, on
     every sample.
3. **TeX Live 2026** (P14): the TeX Live 2026 format builds, and documents
   typeset as TeX Live 2026's lualatex (LuaTeX 1.24) typesets them, while
   TeX Live 2025 stays exactly as it is. Starting point:
   `docs/tl2026.md` (ToUnicode CMaps for Type 1 fonts, LuaTeX 1.24's math
   italic corrections). **Gate:** the samples and the four suites with
   TeX Live 2026 trees pass every test that TeX Live 2026's luatex
   passes.

## After 1.0

First three larger features (P1–P3), in this order; then features that go
beyond what lualatex offers (P4–P13), using what only an engine that knows
its own state, can snapshot it and is fast enough to rerun constantly can
do. Suggested order for those: P8 (small, and useful for P3 itself), P4
and P5, P6, then P7, P9 and P10.

### P1 — Native SVG images
`\includegraphics{figure.svg}` works directly: no Inkscape, no
`-shell-escape`, and no `svg` package conversion step. lualatex cannot do
this, so there is no reference to be pixel-identical to; the reference is
the SVG renderer in a web browser (and Inkscape's PDF export).

- **Parsing**: the `usvg` crate (the de facto Rust SVG parser and
  normalizer; MIT/Apache). It resolves CSS, `use`, units, transforms and
  inheritance, and converts text to paths (through `fontdb`, from the
  system fonts and the TeX font directories). This needs a justified
  entry in DEPENDENCIES.md.
- **PDF output**: retex's own writer, not a PDF crate. Each SVG becomes a
  form XObject, like an included PDF page, so the image cache, `\includegraphics`
  options (`width`, `angle`, `trim`, `clip`) and box resources all apply
  unchanged. Paths, fills, strokes, dashes, opacity, clipping
  and nested groups map directly to PDF operators. Linear and radial gradients
  map to shading patterns; masks to soft masks. Embedded raster images go
  through the existing PNG/JPEG paths. Filters (blur, drop shadows) have no
  PDF equivalent: they are rasterized at 300 dpi (`resvg`, the companion
  renderer) and included as an image, with a note in the log.
- **LaTeX side**: `.svg` is added to graphicx's extension list (the
  `\Gin@extensions` of the luatex driver) and gets a graphics rule, so
  `\includegraphics{figure}` also finds `figure.svg`. When the document
  loads the `svg` package, retex handles `\includesvg` natively too.
  The package's Inkscape call is not run, and its `inkscapelatex` text
  mode is approximated by drawing SVG text with the document's fonts.
- **Tests**: a corpus of SVG files (SVG 1.1 test suite subset, real-world
  figures from matplotlib, draw.io, Inkscape and TikZ's own SVG output)
  compared at 300 dpi against Chromium/resvg renderings, within a small
  tolerance. Gate: 98% of the corpus within tolerance, and no crash on the
  fuzzer's SVG target.

### P2 — Missing packages fetched on demand
When the document needs a file that is not installed, retex fetches the TeX
Live package that contains it, caches it, and goes on. A plain
`cargo install retex` is then enough to compile most documents.

- **Source**: TeX Live's per-package archives (`<package>.tar.xz` on a CTAN
  mirror's `systems/texlive/tlnet/archive/`), not CTAN's `.dtx` sources.
  The index `texlive.tlpdb` maps every runtime file to its package and
  gives checksums.
- **Version pinning**: one dated TeX Live snapshot (the yearly frozen
  release, or a dated tlnet archive) per retex release. Mixing kernel and
  package versions breaks LaTeX, and pinning keeps output reproducible,
  which pixel-identity needs anyway.
- **Bootstrap**: on first use, a core set (latex-base, l3kernel,
  l3backend, Latin Modern, hyph-utf8, graphics, tools, about 30–50 MB),
  then the format, built and cached as today.
- **On demand**: a failed lookup in `retex-kpath` asks the package index.
  The archive is downloaded, verified against the index's checksum and
  unpacked into `~/.cache/retex/texlive-<year>/`. Then the lookup is retried in
  the same run, so no rerun is needed. Font requests by family name (fontspec)
  need a family-to-file index, generated from TeX Live and shipped with
  retex.
- **Control**: `--offline` (never fetch), `retex fetch <package>`
  (prefetch), and clear errors without network. A system TeX Live, when
  present, keeps precedence, and the two trees are never mixed within one
  document unless asked.
- **Out of scope**: programs that packages call (Pygments for minted,
  Inkscape, gnuplot); BibTeX and biber are already built in.

### P3 — Faster macro execution
The goal is 10× lualatex on real documents. Today retex is about 2.4×
faster on `bench/docs/report.tex` (2.55 s against 6.25 s for one lualatex
pass) and about 0.7× on an expl3-heavy real-world document. A callgrind
profile of `report.tex` (7.3 G instructions) shows where the time goes:

| inclusive | where |
|---|---|
| 90% | expansion (`expand`): everything below is mostly inside it |
| 32% | `macro_call`: matching parameters, building argument lists, pushing the replacement |
| 30% | `scan_toks`: `\def`, `\edef` and `\xdef` bodies (expl3 `\tl_set:Nx`, `\cs_set:Npx`) |
| 18% | `conv_toks`: `\string`, `\detokenize`, `\meaning` and similar conversions |
| 14% | conditionals |
| 11% | Lua calls; about 8% of the total is in mlua's `scope` and call overhead, not in Lua code |
| 12% | shipout; 6% is deflate compression |
| 6.5% | line breaking |

In self time: `macro_call` and its argument handling take about 15%,
`get_next` about 10%, and allocation plus memcpy/memset about 6%. Most of
that is per-call `Vec` allocation and moving of token lists.

A JIT that compiles macros to machine code is the end of a path, not the
start. TeX's semantics leave little to compile statically:
- the meaning of every control sequence can change at any assignment;
- catcodes change how text becomes tokens;
- a macro can read tokens beyond its own arguments (`\futurelet`, delimited
  parameters, `\afterassignment`);
- `\tracingmacros` and errors must reproduce LuaTeX's log exactly.

So the plan is staged, and each stage is measured before the next one starts:

1. **Precompiled macro bodies (bytecode)**: at `\def` time, a macro is
   stored as a parameter-matching program and a replacement text with
   argument slots.
   - The matching program covers undelimited arguments, delimiters with the
     precomputed backtracking table of TeX §392, and the `\par` checks for
     non-`\long` macros.
   - Arguments become slices of one per-expansion arena instead of separate
     `Vec`s.
   - The replacement is pushed as a reference to the shared body plus the
     argument slices, with no copy.

   This targets the 15% in `macro_call` and most of the allocation, with
   no change in semantics. It is the "bytecode" the rest builds on.
2. **Inline caches and superinstructions**: each call site in a stored
   body caches the meaning it last resolved, guarded by a per-entry version
   number that every `eqtb` assignment to that entry increments.
   - Frequent primitive sequences get one fused operation. Candidates come
     from a profile of expl3 and LaTeX kernel code: `\expandafter` chains,
     `\csname…\endcsname`, `\ifx` and `\if…` tests followed by `\fi`/`\else`
     skipping, and the expl3 conditional and `\exp_args:N…` idioms.
   - A guard failure falls back to the general path.
3. **Expansion traces (tracing JIT)**: for hot macros, record what one
   expansion did, as long as it was *pure*: only expansion, no
   assignments, no input-file reads, no Lua, no tracing or error output.
   - The record is the sequence of primitive steps and the resulting token
     list, keyed by the macro and the shape of its arguments, and guarded
     by the versions of every control sequence it consulted and by the
     catcode regime if it ran `\string`/`\detokenize`.
   - Later calls with matching guards replay the trace, or reuse its result
     when the arguments are identical; any mismatch, active tracing or
     error falls back to the interpreter.
   - This is where most of expl3's cost is: deep chains of expandable
     macros whose definitions never change after the preamble.
4. **Native code**: only if traces still leave a significant share of the time in
   their replay loop. Compile hot traces with Cranelift, keeping the same
   guards and fallback.

**Native libraries come before the stages.** `RETEX_MACRO_PROFILE` shows two
different situations:
- **No dominant library.** In an ordinary LaTeX document (`report.tex`), the
  cost is spread flat over thousands of tiny expl3 and LaTeX kernel macros
  (`\use_none:n`, `\use_i:nn`, `\__prg_TF_true:w`, `\exp_args:N…`). Only
  the generic stages help there.
- **One dominant library.** When a document uses a heavy TeX-coded library,
  that library dominates, and a native implementation of it is the
  largest single win. These libraries are LaTeX package files, readable
  under the clean-room rules, so their algorithms and rounding can be
  reproduced exactly. No relaxation of output is needed.

The mechanism is in `retex-engine/src/native.rs`:
- one specific *definition* is replaced, recognized by a fingerprint of its
  tokens;
- an implementation can decline before changing anything, so the TeX code
  runs;
- assignments only happen where main control would execute the body;
- expandable ones do not run under a single expansion step
  (`\expandafter`), where the body itself would be visible;
- nothing runs while tracing;
- `RETEX_NO_NATIVE=1` gives the reference for differential tests.

Candidates, by measured benefit (share of macro calls, and of input-stack
samples, a lower bound for the inclusive cost):

| library | where it dominates | measured | difficulty |
|---|---|---|---|
| `pgfmath` (`\pgfmathparse`, `\pgfmathsetlength`, functions) | TikZ plots, decorations, any computed coordinate | 45% of calls, ≥40% inclusive (`tikz-plots.tex`) | parser and TeX-dimension arithmetic; exact by construction |
| `l3fp` (`\fp_eval:n`, `\fpeval`, `\fp_set:Nn`) | siunitx rounding, l3draw, documents computing with `\fpeval` | 49% of calls, ≥57% inclusive (fp-heavy test) | 16-digit decimal, specified; transcendental functions follow l3fp's algorithms |
| pgf transformations (`\pgf@process`, `\pgftransformcm`, `\pgfpoint…`) | every TikZ picture | ≥13% inclusive (`tikz-plots.tex`) | small fixed set of dimension operations |
| `pgfkeys` | every TikZ option list | 10% of calls | handlers and search paths; medium |
| `l3keys`, `keyval` | package options, `\includegraphics`, siunitx and tcolorbox options | a few % in ordinary documents | medium to hard (many handlers) |
| siunitx number parsing and formatting | tables with `S` columns | not yet measured | medium |
| expl3 kernel micro-macros (`\use_i:nn`, `\exp_args:N…`, conditional endings) | everywhere | 2–3% of calls each | better served by stage 1 (generic) |

**Priorities from real documents.** One pass of each of four real-world
documents, profiled with natives on (`RETEX_MACRO_PROFILE`, `perf`):
- a 30-page EU project proposal (35 G instructions);
- two ACM articles (acmart, biblatex, fontspec, unicode-math; 38 G and 57 G);
- an 82-slide beamer deck with TikZ (95 G).

Self time (`perf`) of the proposal and the first article: expansion 65% and
77%, memory allocation 12% and 7% (mostly token lists of macro arguments),
typesetting 8% and 5%, Lua 2–3%, fonts 2%, PDF writing 0–1%. So macro
processing is roughly three quarters or more of the time. In order:

| # | macros | measured | where | difficulty |
|---|---|---|---|---|
| 1 | hyperxmp `\hyxmp@add@to@xml`: a `\loop` setting `\lccode` of all 65536 characters on each of ~130 calls | **62%** of the article (38.2 → 14.3 G without the loop), **37%** of the other ACM article | every document loading hyperxmp (acmart and other publisher classes) | simple: the same assignments done in one engine operation, then `\lowercase` and the two `\xdef`s |
| 2 | xcolor colour handling: `\colorlet` (`\XC@col@rlet`), `\XC@splitcolor`, `\XC@edef` with `\in@` and `\@onelevel@sanitize` (over a million helper calls) | **36%** inclusive of the beamer deck; 2–4% of the others | beamer (colour themes re-set colours constantly), TikZ | medium: xcolor's colour models and expressions |
| 3 | pgf lengths and points: `\pgfmathsetlength` (beyond `\pgfmathparse`), `\pgf@process`, `\pgfpoint` | **28%**, 22%, 19% inclusive of the beamer deck; 10% and 10% of the proposal; 4–5% of the article | every TikZ picture, beamer's TikZ themes | medium; builds on the pgfmath native |
| 4 | key-value processing: `\__keys_set:nnn`, `\keyval_parse:NNn` (l3keys), `\XKV@setkeys` (xkeyval), `\setkeys` (keyval) | 21% + 16% inclusive of the article; 8% + 6% of the other ACM article; 4% + 4% of the proposal | package options, fontspec, `\includegraphics`, almost every modern package | medium (the parsing) to hard (l3keys' handlers) |
| 5 | fontspec font family setup (`\__fontspec_set_family:NnnN`, mostly via #4) and unicode-math `\setmathfont` | 32% and 19% of the article, 13% and 8% of the other | documents with `\setmainfont` and the like (preamble: once per build with snapshots) | hard; mostly through #4 and expl3 `prop`/`clist` mapping |
| 6 | pgfmath functions (`sin`, `veclen`, `atan2`, …) and pgf's direct calls into them | 8% of the beamer deck's calls, 3% of the proposal's | TikZ | medium (in progress) |
| 7 | biblatex internals: `\blx@listloop`, etoolbox `\etb@forlistloop`, `\ifblank` (105–124k calls), l3text `\text_titlecase`/sentence case | 15%, 12%, 3%, 9% inclusive (ACM articles, proposal) | documents with biblatex | `\ifblank` simple; the loops medium; l3text case mapping medium |
| 8 | microtype `\MT@setupfont` | 6% of both ACM articles | documents with microtype | medium |
| 9 | expl3 and LaTeX kernel micro-macros (`\use_i:nn`, `\@firstoftwo`, `\@gobble`, `\__prg_TF_true:w`, …) | 1–3% of calls each, everywhere | everywhere | generic: stage 1 (precompiled macro bodies) |

Status of #1 (`native/hyperxmp.rs`): `\hyxmp@add@to@xml` is native. The
loop's 65 536 `\lccode` assignments are one engine operation
(`Engine::define_codes_identity`, one save-stack entry that restores the
changed characters as the individual entries would, global assignments in
the group included); `\lowercase` and the two `\xdef`s still run as TeX.
The ACM article drops from 38.2 to 14.7 G instructions per pass, the other
from 57.4 to 36.6 G; PDFs and logs are identical with and without natives.

Status of #2 (`native/xcolor.rs`): `\colorlet{<name>}{<colour>}` with a
plain colour name (the `\XC@col@rlet` fast path: a `\let` of the two colour
macros, `\xglobal@` reset, `\lastnamedcs`) is native; colour expressions
(`red!50`, `.`), models and types still run as TeX. The beamer deck drops
from 94.4 to 74.2 G instructions per pass, with identical PDF and log. Next
there: `\colorlet{…}{.}` (8 900 calls, through `\extractcolorspec` and
`\XC@definecolor`). The native `\pgfmathparse` now also runs with
ragged2e's code in the `selectfont` hook (beamer): 74.2 to 52.8 G. `\colorlet`
itself (its two `\@testopt`s, with the `\reserved@…` and `\@let@token`
state they leave) is native too: 50.1 G. Colour expressions are native too
(`native/xcolormix.rs`): `\XC@split` mixing (`red!50!blue`, `.`,
`black!25`) in the rgb, gray and cmyk models with xcolor's dimension
arithmetic, `\XC@definecolor`'s normalization and driver text, `\color` of
names and expressions, `\colorlet[named]`, and pgf's colour mixins
(xxcolor's `\XC@mcolor`): 34.9 G (94.3 G without natives). Complements,
functions, model lists and conversions other than from gray still run as
TeX.

Status of #4 (`native/l3keyval.rs`): expl3's `\keyval_parse:nnn` (behind
`\keys_set:nn`, `\SetKeys`, package options) is native: commas and equals
signs of category 12 and 13, trimming and brace stripping as l3keyval does;
errors and blank keys decline. The ACM articles drop from 14.7 to 14.2 G and
from 36.6 to 36.1 G; the proposal is at 35.0 G (38.5 G without natives).
Next: l3keys' `\__keys_set_keyval:nn` and the key handlers, xkeyval.
expl3's `\__tl_trim_spaces:nn` (behind `\tl_trim_spaces:n`, l3clist and
l3keyval; `native/l3tl.rs`) is native too: the ACM articles 14.3 to 14.1 G
and 35.4 to 35.2 G, the proposal 33.1 to 33.0 G; 5 000 random lists
identical (`RETEX_TRIM_CASES=5000`).

Status of #3, first part (`native/pgfsys.rs`): pgf's PDF protocol, the
`\pgf@sys@bp` and `\pgfsysprotocol@literal` behind every path element, is
native: beamer deck 34.9 to 31.8 G, m5 samples 7–21% fewer instructions than
without natives. `\pgfmathsetlength` and `\pgfmathaddtolength` with a parsed
expression (`native/pgflength.rs`: the `\pgfmath@onquick` test, the native
`\pgfmathparse`, the register assignment) are native too: beamer deck 31.9
to 31.5 G; 5 000 random cases identical (`RETEX_PGFLENGTH_CASES=5000`).

Status of #7, first part (`native/etoolbox.rs`): etoolbox's `\ifblank` and
`\notblank` are native (expandable; 5 000 random arguments identical,
`RETEX_IFBLANK_CASES=5000`): the second ACM article 36.0 to 35.4 G, the
proposal 33.9 to 33.1 G.

**Older TeX Live versions.** The natives also know the definitions of TeX
Live 2022, 2023 and 2024 (LaTeX 2022-11 to 2024-11, expl3 2023-02 to
2025-01, pgf 3.1.10, xcolor 2.14 to 3.02): pgf 3.1.10's parser, the older
`\selectfont` and `selectfont` hook, `\__fp_parse:n` without
`\group_align_safe_…`, and the one-argument `\__tl_trim_spaces:nn` (a
different calling convention, handled separately). Everything else binds
unchanged, except xcolor's colour expressions with xcolor before 3.02
(TeX Live 2022 and 2023: `\XC@getmod` leaves other state), which run as
TeX. The differential tests run against another year with
`RETEX_TEST_TL=<dir>` (a tree of that year's runtime archives and a format
retex built from it, see `crates/retex-cli/tests/common`), and
`RETEX_NATIVE_DEBUG=2` prints each dependency's fingerprint to compare
versions. With TeX Live 2026 (LaTeX 2026-06, expl3 2026-09, pgf 3.1.12)
the natives bind too, and their differential tests pass (see P14).

Two costs that look large in the profiles are not native targets: graphicx's
`\Gscale@box@dd` and biblatex's `\blx@cite@footcite` show high inclusive
counts because the content they wrap (a scaled figure, a footnote) is
typeset inside them. Beamer's navigation bar (`\insertnavigation`,
`\slideentry`), quadratic in the number of slides, is 60–70% inclusive in
the deck, but its cost is #2 and #3 inside it.

The first prototypes are the arithmetic core of `\pgfmathparse` and the basic
operations of `\fp_eval:n`. Both fall back to TeX for anything outside
their subset.

Status of pgfmath (`native/pgfmath.rs`, `native/pgffunc.rs`):
`\pgfmathparse` runs natively for numbers, units, registers, all operators
(comparisons, `&&`, `||`, `!`, `?:`, postfix `!` and `r`), lists, scientific
notation and the functions sin, cos, tan, atan, asin, acos, atan2, veclen,
sqrt, abs, min, max, mod, round, floor, ceil, exp, ln, pow, deg, rad,
factorial, pi, e, rnd and rand (pgf's own generator), in degrees and
radians, with exactly the digits of the TeX code: the functions are
transcribed with TeX dimension arithmetic and pgf's tables. The function
macros pgf calls directly (`\pgfmathsin@`, `\pgfmathveclen@`,
`\pgfmathatan2@`, `\pgfmathdivide@`, … 19 of them) are natives too.
Differential tests: 5 428 random expressions and 4 000 direct calls
identical (`RETEX_PGFMATH_CASES=4000`). The m5 samples now take 70–93% of
the instructions they take without natives (`tikz-plots.tex` 0.70). Next:
`\pgfmathsetlength` and `\pgfpoint`, and the preamble, where LaTeX's hook
initialization makes `\pgfmathparse` decline.

`l3fp` status (`native/l3fp.rs`): `\__fp_parse:n` evaluates literals,
`+ - * /`, signs, parentheses, `abs`, `min`, `max`, `round` and `sqrt`
natively (correctly rounded, as l3fp), and `\__fp_to_decimal_dispatch:w`
formats the result: `\fp_eval:n` takes 4 macro calls instead of about 300,
and a document of basic `\fpeval`s runs 7× faster. Variables and constants
(`\l_..._fp`, `\c_pi_fp`), comparisons (`<`, `=`, `>`, `!`, combined and
chained), `&&`, `||`, `?:` and `!` are native too, with l3fp's precedences,
so `\fp_compare:nTF` and `\fp_compare:nNnTF` run natively; differential
test: 5 000 random expressions identical (`RETEX_L3FP_CASES=5000`). Next:
the transcendental functions. On
random arguments `exp` and `ln` (3000 values) agree with correct rounding,
but `sin` differs once in 1500: exact results need l3fp's own fixed-point
algorithms (`l3fp-extended`, `l3fp-expo`, `l3fp-trig`) reproduced step by
step.

Independent of the stages:
- **Lua calls**: register engine access once instead of creating an mlua
  `scope` per call. This is about 8% of `report.tex`.
- **Parallel PDF work**: compress page streams and fonts on worker threads
  (deflate is 6%).
- **Preamble snapshots**: already done (`snapshot.rs`); they remove the
  preamble from every rerun.

**Gate for each stage**:
- every suite, sample and ini-log test stays identical (the CI's tests
  check this);
- `bench/` and the expl3-heavy samples get measurably faster: at least
  10% for stage 1, and progress towards 10× lualatex for the whole
  section.

### P4 — Sub-second rebuilds and live preview
An edit on page 40 of a 200-page document should not retypeset 39 pages.

- **Page checkpoints**: extend the preamble snapshot to a snapshot at every
  page shipped out.
- **Resuming**: after an edit, resume from the last checkpoint before the
  first changed input line, and typeset until the state and output
  converge with the previous build (same page contents, same writes to
  the auxiliary files). Then reuse the remaining pages.
- **Preview**: `--watch` gets a small built-in preview server that pushes
  the new PDF (or just the changed pages) to a browser tab.

The snapshots, the pass driver and `--watch` already exist; the new parts
are cheap per-page checkpoints and a sound convergence test.
**Gate**: output identical to a full build on every sample after random
edits; edits late in `bench/docs/report.tex` rebuild in under 0.3 s.

### P5 — Automatic caching of expensive figures
TikZ "externalization", but automatic, exact and without `-shell-escape`.

- **Fingerprints**: a `tikzpicture`, a pgfplots axis or a scaled box gets a
  fingerprint: its input tokens and the definitions, registers and fonts
  it used, recorded with guards in the same way as native macros.
- **Reuse**: on a rebuild, a matching fingerprint reuses the typeset box
  (nodes, including the PDF resources it needs) instead of recomputing
  it.
- **Invalidation**: any change to something it depended on invalidates it.

**Gate**: identical output with and without the cache on the m5 samples
and pgf suite documents; a text-only edit in a TikZ-heavy document skips
all its pictures.

### P6 — Syntax highlighting without shell escape
minted (and `\inputminted`, `\mint`) highlighted natively, without Python,
Pygments or `-shell-escape`.

- **Implementation**: a Rust highlighter (syntect or tree-sitter grammars)
  producing the token classes and the `.pygtex`-style macros minted
  expects.
- **Compatibility**: output close to Pygments by default; pixel-identical
  to lualatex with Pygments for the languages and styles where the
  lexers agree.
- **Why**: minted is one of the most common reasons for `-shell-escape`,
  and it breaks with Python changes (`latexminted` under Python 3.14).

### P7 — A language server driven by the engine
An LSP server (`retex lsp`) that runs the document in the background and
answers from the engine's own knowledge, not from guesses based on syntax:

- diagnostics with exact positions as one types;
- go to definition for any macro (where it was last defined, file and
  line);
- completion of labels, citations and macros as the engine sees them;
- hover showing a macro's definition and expansion, or a counter's value;
- forward and inverse search, through SyncTeX.

It builds on the friendly diagnostics, P4's checkpoints and SyncTeX's
source positions.

### P8 — Profiling and explaining documents
- `retex profile doc.tex`: which packages and macros take the time, from
  `RETEX_MACRO_PROFILE` (it found hyperxmp's lccode loop at 62% of an ACM
  article).
- `retex explain '\macro' doc.tex`: the definition, where it was made
  (file and line), and a readable expansion trace.
- Later, a step-through macro debugger.

Small for the first two; package authors and power users have no
equivalent.

### P9 — retex as a library and a math renderer
- A stable Rust API (`retex::Session`) to typeset documents and snippets,
  with Python bindings.
- A fast formula-to-SVG/PDF path from a warm format snapshot, at
  millisecond latency, for documentation tools (mdBook, Sphinx, Jupyter,
  static site generators): real TeX output instead of MathJax
  approximations.
- Needs an SVG page output (shared with P1's work).

### P10 — WebAssembly build
retex compiled to WebAssembly, with P2's package fetcher and a browser
storage cache, so LaTeX runs entirely in a browser or an editor extension,
offline once cached.

- Snapshots need an in-memory replacement for `fork`.
- The file system and kpathsea need an abstraction.
- The binary size must be kept down.

### P11 — Reproducible builds
- `retex.lock` pins the TeX Live snapshot (P2), the packages and the fonts
  a document used.
- `retex build --locked` produces the same PDF bytes anywhere: dates from
  the lock or `SOURCE_DATE_EPOCH`, stable document IDs.

For publishers, CI pipelines and archiving. Small once P2 exists.

### P12 — Accessibility checks
With LaTeX's tagging (latex-lab), the engine knows the document's
structure tree. retex checks it against the PDF/UA requirements and
reports the problems as friendly diagnostics:
- missing alternative text;
- skipped heading levels;
- tables without headers;
- untagged content.

These checks are becoming a legal requirement in public-sector and
academic publishing.

### P13 — Colour fonts and emoji
COLR/CPAL (versions 0 and 1) and SVG-in-OpenType glyphs, embedded as PDF
graphics. LuaTeX handles them poorly. Partly shared with P1's SVG
rendering.

### P14 — TeX Live 2026 (and other TeX Live versions)
retex follows LuaTeX 1.22 and TeX Live 2025, the installed reference.
TeX Live 2026 ships LuaTeX 1.24. Observe that luatex (running it, not
reading its source), implement the differences, choosing between the 1.22
and newer behaviour from the format or kernel loaded, and keep TeX Live
2025's exactly as it is. retex builds the TeX Live 2026 format (an
`\alignmark` token is a parameter character in definitions, as in
LuaTeX), and the native macros accept the definitions of TeX Live 2022 to
2026. Open: ToUnicode CMaps for Type 1 fonts, which the 2026 kernel turns
on, and LuaTeX 1.24's math italic corrections. Findings: `docs/tl2026.md`.

## Status

"Done" means the milestone's samples and suites pass; the speed target is
listed separately.

| milestone | status |
|---|---|
| M0 | done (tag `v0.1.0-m0`): raster-identical m0, 0.08 s vs lualatex's 0.45 s |
| M1 | done: the five `samples/m1/` documents are raster-identical (microtype included); automatic passes with BibTeX and biber; readable default output with explained errors and hints. The latex2e suite passes 1104 of the 1108 tests luatex passes: the four left (`tlb-utf8-{dec,undec}-cp1252`, with and without `-2017`) differ in one character of the error context LuaTeX prints after invalid UTF-8, read from stale bytes of its input buffer |
| M2 | done: the Lua API that LaTeX, expl3, pgf, luaotfload's users and the latex-lab tagging code need; the l3 suite passes all 255 tests luatex passes |
| M3 | done: the three `samples/m3/` documents are raster-identical (TFM and OpenType math, amsmath, unicode-math) |
| M4 | done: the nine `samples/m4/` documents are raster-identical (PNG, JPEG and PDF images, colour, hyperref, Type 1, virtual, OpenType and TrueType fonts) |
| M5 | done except one test: the five `samples/m5/` documents are raster-identical; `cargo xtask pgf` passes 110 of the 111 tests luatex passes. Left: `pgfmanual-en-base-images` (config-examples-pdf), whose image objects differ from luatex's; subset tags of embedded fonts differ in six `.tpf` tests, which are counted as passing (`pass-tags`) |
| M6 | done: the seven `samples/m6/` documents are raster-identical (babel, polyglossia, babel's `bidi=basic` with Arabic and Hebrew, complex scripts through HarfBuzz, OpenType features, indexes); `cargo xtask babel` passes all 16 tests luatex passes; the local real-world samples are raster-identical to fresh lualatex builds (see below). Known differences: node-mode Devanagari (luaotfload reorders some vowel signs there; documents use `Renderer=HarfBuzz`), and no ActualText spans for reordered `mode=harf` clusters (text extraction only) |
| M7 | partly done: fuzzing (`crates/retex-fuzz`: TeX, Lua, LaTeX and OpenType inputs), later passes resumed from a snapshot taken at `\begin{document}`. Not yet: nightly CTAN/arXiv corpus runs |
| speed | the milestones' 10× target is not met: 5.6× on m0, 1.8× on one pass of the project proposal, 1.5× on its full build; P3 is the plan |
| 1.0 gates | released as 1.0.0 (2026-10-20): command line and SyncTeX done; conformance done except the five tests above (four latex2e, one pgf), accepted for 1.0 |
| 1.1 | under way: native macros merged; SVG import and output and TeX Live 2026 open |
| P1–P3 | planned after 1.0: native SVG, packages on demand, faster macro execution (native macros merged for 1.1; the generic stages open) |
| P4–P13 | ideas beyond lualatex: incremental rebuilds, figure caching, native highlighting, LSP, profiling tools, library and WebAssembly builds, reproducible builds, accessibility checks, colour fonts |
| P14 | part of 1.1: the TeX Live 2026 format builds; output not yet identical to TeX Live 2026's lualatex |
| real-world samples | raster-identical to fresh lualatex builds (TeX Live 2025, lualatex, biber, lualatex ×2): the ACM article (3 pages), the ACM test article (9 pages; its stored reference predates the current TeX Live packages) and the 30-page project proposal (biblatex, TikZ, many packages: 44 s from a clean directory with retex, 68 s with lualatex, biber and lualatex ×2) |
