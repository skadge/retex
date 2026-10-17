# Benchmark documents

Realistic multi-page documents for timing retex against lualatex. Both are
typesetting-heavy and use many figures; the figures cover each image
embedding path.

| document | pages | contents |
|---|---|---|
| `report.tex` | 127 | report class: 12 chapters, table of contents, lists of figures and tables, `tabular`/booktabs tables, lists, footnotes, cross-references, hyperref, 96 figures |
| `article.tex` | 62 | two-column article: fontspec (TeX Gyre Pagella and Heros), microtype (protrusion and expansion), single- and double-column figures, footnotes, citations, hyperref |

`report.pdf` and `article.pdf` are the lualatex outputs (LuaHBTeX 1.22.0,
TeX Live 2025/Debian), kept for inspection and pixel comparison.

## Figures (`figs/`)

| file | embedding path |
|---|---|
| `photo1.jpg` (2400×1600, baseline), `photo2.jpg` (progressive), `photo3.jpg` (gray) | JPEG, copied as is |
| `photo4.png` (RGB, 150 dpi), `chart.png` (RGB, 300 dpi), `diagram.png` (palette) | PNG, compressed data copied |
| `overlay.png` (RGBA), `gradient16.png` (16-bit gray) | PNG, decoded |
| `plot.pdf` | PDF page (TikZ, from `plot.tex`) |

`make-figs.py` regenerates the raster figures (Pillow); `plot.pdf` comes from
`lualatex plot.tex`.

## Running

```sh
cargo xtask bench bench/docs/report.tex
```

Each document needs three lualatex runs to settle its cross-references;
retex reruns internally.
