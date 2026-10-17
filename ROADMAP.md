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

## Real-world sample

`samples/private/project/` is a second project-wide acceptance test: a
30-page private document (`source/project.tex` with the custom class
`its own class file`). It exercises what the pgf suite does not:

* fonts: `fontspec` with OpenType text faces (newtx `ztm-*.otf`, Inter,
  FiraMono) next to Type 1 math fonts (NewTXMI, txsys, CMR);
* bibliography: `biblatex` with `biber`, about 1,100 entries in two `.bib`
  files;
* tables: `longtable`, `ltablex`, `siunitx`;
* boxes and layout: `mdframed`, `caption`, `footmisc`, `enumitem`,
  non-trivial macros in the class;
* graphics: TikZ figures, `pgfgantt` Gantt charts, JPEG images;
* PDF features: `hyperref` links, bookmarks and metadata.

`output.pdf` was produced by LuaTeX 1.16.0 (TeX Live 2023). It is kept as a
visual reference only, because package and font versions differ from the
reference environment. The raster gate compares retex against `lualatex` +
`biber` run in the reference environment, which needs the Debian packages
`texlive-fonts-extra` (newtx, inter, firamono) and `biber`.

The acceptance criterion: a single `retex project.tex`, started from a clean
directory, produces the final PDF, with the pass driver running biber and
rerunning on its own. The PDF must be raster-identical to the
reference-environment build and generated at least 10× faster. From M1 on, the
number of raster-identical pages is tracked as a progress metric
(`cargo xtask oracle samples/private/project/source/project.tex`).

## Reference environment

* LuaHBTeX 1.22.0 (TeX Live 2025/Debian); LaTeX2e 2025-11-01; L3 2026-01-19.
* `lualatex samples/m0.tex` takes ≈ 0.44 s wall time (see `bench/BASELINE.md`).
* Rust 1.93 (system toolchain).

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
6. `retex-format`: dump the format and load it with mmap.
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
**Gate:** every sample in `samples/m1/`, and `samples/private/article/article.tex` (an ACM `acmart` `sigconf`
paper: two columns, Libertine fonts, floats, BibTeX references) built with a
single `retex article.tex` is raster-identical to the `lualatex` + `bibtex`
reference build, at least 10× faster. (The reference build takes about 24 s:
three lualatex runs and one bibtex run.)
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
see across interword spaces: Inter's `calt`).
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
`mode=harf` parity through a native shaper.
makeindex is called from the pass driver, so its reruns are automatic too
(BibTeX and biber already are, from M1).
**Gate:** `samples/private/project` is accepted as described in
*Real-world sample*.

### M7 — Conformance at scale and performance
Nightly corpus runs (CTAN package documentation, arXiv sources), fuzzing
(tokenizer, font parser, PDF writer), profile-driven optimization, and
parallel font and PDF work. Faster reruns: resume a pass from a snapshot of
the engine state taken just before the first read of an auxiliary file.

## Status

| milestone | status |
|---|---|
| M0 | done (tag `v0.1.0-m0`): raster-identical m0; ~80 ms vs lualatex's ~0.45 s (5–6×), the 10× target is revisited with M1's larger documents |
| M1 | in progress: BibTeX/biber in the pass driver, readable default output; microtype (character protrusion and font expansion) done, raster-identical on text; fonts (fontspec) and math under way |
| M2, M3 | not started (math core under way for M1) |
| M4 | in progress: image inclusion done (PNG, JPEG, PDF pages, box resources): `graphics-raster.tex` and `graphics-pdf.tex` pixel-identical, about 5× faster than lualatex; PDF interactive features done (annotations, links, destinations, outlines, `\pdfextension` objects and dictionaries, page colour stacks), byte-identical to luatex on uncompressed test documents; `color-links.tex` waits for math (footnote, `\url`); Type 1 and virtual fonts done: the three `fonts-*.tex` samples are pixel-identical |
| M5 | in progress: the five `samples/m5/` TikZ documents are raster-identical (about 1.4× faster than lualatex: loading TikZ is 3× faster, drawing about as fast); `cargo xtask pgf` passes 100 of the 111 tests luatex passes. Left: graph drawing needs LuaTeX's random generator (3 tests), Type 1/virtual fonts (1), the `.tpf` PDF tests differ only in font subset tags (6, plus image objects in one) |
| M6, M7 | not started |
| complex project | reference build works (lualatex → biber → lualatex ×2, 33.7 s in total, so the target is ≤ 3.4 s); 9 of 30 pages match `output.pdf` (TL2023) at 75 dpi, and the others differ through package updates, mainly footmisc 7.0b `para` footnotes |
