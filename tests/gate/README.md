# The pixel gate's documents

Small documents, each checking one area of the engine, used as regression
tests. Each `NAME.tex` comes with two PDFs:

- `NAME.pdf`: the reference, typeset by stock `lualatex` (TeX Live 2025);
- `NAME.retex.pdf`: the same document typeset by retex.

The two render identically: the gate rasterizes both at 300 dpi and
requires every pixel to match (`cargo xtask oracle 'tests/gate/**/*.tex'`).
Between lualatex's passes, the oracle runs the programs a build driver
runs (BibTeX, biber, makeindex, makeglossaries), as retex runs them
itself.
The showcase documents of `samples/` are in the gate too.

| Directory | Contents |
|---|---|
| `m0.tex` | "Hello World" in the article class; the PDF and font tests compare their output with `m0.pdf` byte for byte |
| `text/` | text: an article, a report with chapters, footnotes, microtype; back matter made between passes (contents and lists, BibTeX with multibib and chapterbib, glossaries, nomencl, the index package's indexes) |
| `math/` | mathematics: amsmath, unicode-math, display layout |
| `fonts-graphics/` | fonts (OpenType, TrueType, Type 1), colour, links, PDF and raster graphics |
| `tikz/` | TikZ: basics, diagrams, plots, transparency groups, transformations |
| `languages/` | languages and scripts: babel, polyglossia, right-to-left text, complex scripts with HarfBuzz, OpenType features, indexes |

These were the samples of retex's first milestones (`samples/m0` to
`samples/m6` until November 2026).
