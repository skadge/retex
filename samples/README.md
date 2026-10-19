# Samples

Small documents used as regression tests. Each `NAME.tex` comes with two
PDFs:

- `NAME.pdf`: the reference, typeset by stock `lualatex` (TeX Live 2025);
- `NAME.retex.pdf`: the same document typeset by retex.

The two render identically: retex's test gate rasterizes both at 300 dpi
and requires every pixel to match.

| Directory | Contents |
|---|---|
| `m1/` | text: an article, a report with chapters, footnotes, microtype |
| `m3/` | mathematics: amsmath, unicode-math, display layout |
| `m4/` | fonts (OpenType, TrueType, Type 1), colour, links, PDF and raster graphics |
| `m5/` | TikZ: basics, diagrams, plots, transparency groups, transformations |
| `m6/` | languages and scripts: babel, polyglossia, right-to-left text, complex scripts with HarfBuzz, OpenType features, indexes |
