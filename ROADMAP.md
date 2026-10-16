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

### M0 — Hello World *(in progress)*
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
**Gate:** `samples/private/article/article.tex` (an ACM `acmart` `sigconf`
paper: two columns, Libertine fonts, floats, BibTeX references) built with a
single `retex article.tex` is raster-identical to the `lualatex` + `bibtex`
reference build, at least 10× faster. (The reference build takes about 24 s:
three lualatex runs and one bibtex run.)
**Automatic multi-pass compilation:** retex reruns in-process until the
auxiliary files reach a fixed point (see `ARCHITECTURE.md`, *Pass driver*), so
users never rerun by hand to get the table of contents or cross-references
right. `--passes=1` keeps classic single-run behaviour. BibTeX is run from
the pass driver when the `.aux` citations change (biber follows in M6).
`\showbox`, `\showlists` and error messages byte-identical to LuaTeX. Run
the LaTeX kernel's own l3build `.lvt` tests as an extra log-fidelity suite.
**Readable diagnostics:** the default output mode (see *Output modes*).

### M2 — LuaTeX Lua API
Complete `node`/`node.direct`, `token`, `tex`, `callback`, `font`, `lang`,
`pdf`, `lfs`, `kpse`, `status`, `\latelua`, `lua.bytecode`. Real Lua packages
work: luacode, lua-ul, luacolor, pgf luamath.

### M3 — Math
OpenType MATH tables (Latin Modern Math), `\Umath*` primitives, LuaTeX's
mlist-to-hlist conversion, `amsmath`, `amssymb`, `unicode-math`.

### M4 — Graphics and PDF backend
`graphicx` (PNG/JPEG/PDF inclusion), `xcolor`, `hyperref` (annotations,
outlines, destinations), `\pdfextension` objects and resources, shadings,
patterns, transparency, `\write18` (gnuplot), `geometry`. Type 1 font
embedding (the newtx and CM math fonts of the complex project).

### M5 — pgf/TikZ litmus
`cargo xtask pgf` is green: first the regression tests, then the box tests of
every manual example (including graph drawing through real Lua), then the
`.tpf` PDF tests. The pgf manual builds at least 10× faster than with lualatex.

### M6 — Fonts and languages
`fontspec`, a system font name database, TrueType `glyf` outlines and
subsetting, the full set of OpenType features, `babel`/`polyglossia`,
`mode=harf` parity through a native shaper.
biber and makeindex are called from the pass driver, so their reruns are
automatic too (BibTeX already is, from M1).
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
| M0 | in progress (see below) |
| M1–M7 | not started (automatic multi-pass from M1 is already in place) |
| complex project | reference build works (lualatex → biber → lualatex ×2, 33.7 s in total, so the target is ≤ 3.4 s); 9 of 30 pages match `output.pdf` (TL2023) at 75 dpi, and the others differ through package updates, mainly footmisc 7.0b `para` footnotes |

M0 progress:

| step | state |
|---|---|
| 1 scaffold, xtask oracle/bench/pgf | done; pgf baseline 111/122 with real luatex |
| 2 retex-arith | done |
| 3 retex-kpath | done (cached ls-R index, ~1.5 ms init) |
| 4 engine macro processor, Lua bridge | done; ini fixtures match luatex byte for byte up to typesetting |
| 5 hyphenation | retex-hyph done (2224 reference cases); engine data commands and `lang` done; line-breaking integration pending |
| 6 format dump/load | done (LaTeX format build blocked on LPeg and typesetting) |
| 7 fonts / native luaotfload | done: metrics and shaping match lualatex on m0 |
| 8 typesetting | in progress |
| 9 PDF backend | done (0 differing pixels from hard-coded m0 positions); shipout wired |
| 10 acceptance | pending |
