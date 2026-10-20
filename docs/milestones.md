# Milestones M0–M7 and the 1.0 gates

The milestones that led to 1.0, as they were defined (the ROADMAP keeps
their status). Each milestone has samples under `samples/mN/`. It is
complete when `cargo xtask ci` is green, `cargo xtask oracle` reports no
divergence on its samples, and `cargo xtask bench` shows a speedup of at
least 10× (the speed target is tracked separately and not met yet).

## M0 — Hello World *(done, v0.1.0-m0)*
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

## M1 — Text documents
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

## M2 — LuaTeX Lua API
Complete `node`/`node.direct`, `token`, `tex`, `callback`, `font`, `lang`,
`pdf`, `lfs`, `kpse`, `status`, `\latelua`, `lua.bytecode`. Real Lua packages
work: luacode, lua-ul, luacolor, pgf luamath.

## M3 — Math
OpenType MATH tables (Latin Modern Math), `\Umath*` primitives, LuaTeX's
mlist-to-hlist conversion, `amsmath`, `amssymb`, `unicode-math`.
Samples (`samples/m3/`): `amsmath-showcase.tex` (align, gather, multline,
cases, matrices, theorems), `unicode-math.tex` (OpenType math with Unicode
input, stretchy delimiters, accents) and `math-layout.tex` (limits, stacked
scripts, arrays, spacing, operator names).
**Gate:** every sample in `samples/m3/` is raster-identical to its reference.

## M4 — Graphics and PDF backend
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

## M5 — pgf/TikZ litmus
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

## M6 — Fonts and languages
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

## M7 — Conformance at scale and performance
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
