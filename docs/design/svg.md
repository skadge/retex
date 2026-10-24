# Design: SVG import and output (P1, 1.1)

lualatex cannot read SVG images: the `svg` package converts them with
Inkscape and `-shell-escape`. retex reads them itself, and can also write
a whole document as one SVG file. There is no lualatex reference for
either; the references are given at the end.

## Import

- **LaTeX side**: in the default mode, graphicx's luatex driver gets a
  `.svg` rule and `.svg` in `\Gin@extensions` (added to `luatex.def` when
  it is read), so `\includegraphics{figure.svg}` and
  `\includegraphics{figure}` work; `--compat=lualatex` reads the driver
  unchanged. The `svg` package's `\includesvg` goes through the same path
  (its `width`, `height`, `scale` and `angle` options; no Inkscape run,
  `inkscapelatex` ignored).
- **Parsing**: the `usvg` crate (the de facto Rust SVG parser and
  normalizer, see DEPENDENCIES.md). It resolves CSS, `use`, units,
  transforms and inheritance, and lays out text. Fonts are found by family
  name as fontspec finds them (the font name database of `retex-font`,
  cached on disk); generic families map to DejaVu, Liberation, Noto and
  TeX Gyre.
- **Conversion**: each SVG file becomes a one-page PDF in memory
  (`retex-image/src/svg.rs`, written by retex, not a PDF crate), and from
  there on it is an included PDF page: scaling, boxes, caching and form
  XObjects are unchanged. Paths, strokes, dashes, opacity, blend modes,
  nested groups, clipping (simple clips as `W n`, others as soft masks),
  masks, linear and radial gradients (shadings) and patterns map to PDF;
  embedded PNG and JPEG images go through the existing image paths.
  1 CSS px is 0.75 bp.
- **Text**: drawn as glyph outlines, with an invisible copy on top (a
  glyph-less Type 3 font in rendering mode 3 with a ToUnicode map), so it
  can be searched and copied.
- **Not done**: filters (blur, shadows: the figure is drawn without them,
  with a warning) and GIF/WebP images inside SVG files.

## Output

`--output-format=svg` writes the whole document as one SVG file instead of
the PDF (`retex-svg`). It translates retex's finished PDF, so everything
the PDF can show is covered, included PDF pages and TikZ graphics too:

- **Layout**: as Inkscape lays out a multi-page document. Pages are side
  by side, 20pt apart; each is declared as an `inkscape:page` in
  `sodipodi:namedview` and drawn in its own layer group `pageN`. The
  document's size and `viewBox` are the first page's, as Inkscape takes
  them for its first page (a browser shows the first page only).
- **Graphics**: a PDF content-stream interpreter: paths with the absolute
  transformation, clipping as `<clipPath>`, soft masks as `<mask>`, axial
  and radial shadings as gradients, tiling patterns as `<pattern>`, form
  XObjects, transparency groups and blend modes.
- **Images**: JPEG data passed through (CMYK and masked JPEGs too); other
  images re-encoded as PNG.
- **Text**: glyphs become shared `<path>` definitions from the embedded
  Type 1, CFF and TrueType outlines, placed with `<use>`; the text is kept
  in an invisible `<text>` layer for searching and copying.
- **Editable text** (`--output-format=svg-editable`): the text is
  visible `<text>` instead, one element per text-showing operator, each
  character at its position, in the font's family, weight and style
  (TeX's fonts by the families they are installed as, Computer Modern as
  Latin Modern), at its size (CFF fonts with units per em other than
  1000: the ratio of the program's `FontBBox` to the descriptor's). It is
  drawn with the fonts the viewer has: with them, the pages differ from
  the outlines by anti-aliasing only (0.25% of pixels for the math
  sample, rendered by Inkscape); without them, the positions hold and
  the shapes are the fallback font's. Math fonts (variants and pieces
  of delimiters), glyphs without Unicode, and scripts that a viewer
  would shape again (right-to-left, Indic, South-East Asian, combining
  marks) stay outlines.
- **Links**: URI links and internal links to `#pageN`.
- **Not done**: mesh shadings, JPEG 2000 images. Files are large (about
  18× the PDF for the 30-page proposal), mostly embedded images and glyph
  references.

## References

- **Import**: resvg's own test suite (`cargo xtask svg`, pinned in
  `xtask/svg.lock`): each converted file rendered by poppler (Ghostscript
  where poppler leaves seams) and compared with resvg's reference image,
  each pixel within a small tolerance of its neighbourhood. 1304 of the
  1317 tests outside filters pass; the gate is that none regresses from
  `bench/svg-baseline.json`. Real figures (matplotlib, Inkscape) match
  Chrome's rendering within anti-aliasing.
- **Output**: retex's own PDF. Every page of every sample, rendered by
  rsvg and by Chrome, matches the PDF page within anti-aliasing (poppler
  snaps thin lines to pixels).
