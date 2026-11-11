# Typst documents in retex (to be decided)

Typst is a typesetting system with its own markup and scripting
language, implemented in Rust and published as library crates under the
Apache-2.0 licence. This note records how Typst documents could be
compiled by retex, and what the work would take. Nothing is decided; the
roadmap lists it as a possible feature (P18).

The findings come from Typst 0.15.1's published API documentation on
docs.rs (November 2026). No Typst source code was read, as the
clean-room rule requires (CONTRIBUTING.md).

## Two routes

A clean-room reimplementation of Typst, built from its documentation and
the observed output of the `typst` program as retex was built against
lualatex, would reuse retex's fonts, PDF, images, outputs and tooling but
not its engine: TeX's tokens, category codes, macro expansion and
equivalents table have no counterpart in Typst, whose language has a
parser, closures, `set` and `show` rules, a content tree, and
introspection resolved by laying out the document until it settles. Its
layout model (regions, flows, grids, floats) also differs from TeX's
boxes, glue and page builder. An estimate from the architecture: of
retex's roughly 240,000 lines, 90,000 to 110,000 would serve, and a Typst
front end would take 40,000 to 70,000 new lines.

The other route is to depend on Typst's crates: Typst compiles and lays
out the document, and retex hosts it and writes its output. The rest of
this note is about that route.

## What Typst gives a host

- `typst::compile::<PagedDocument>(&world)` compiles a document and
  returns its pages, or the errors, with warnings beside them. A
  diagnostic (`SourceDiagnostic`) has a severity, a span, a message,
  hints (some with spans of their own) and a trace.
- The host implements `World`: the standard library, the font book and
  the fonts, the main file, the sources and other files by `FileId`, and
  the date. `typst-kit` has the pieces the `typst` program uses: font
  search, file access, and packages from Typst Universe.
- A page is a `Frame`, items at fixed positions:
  - `Text`: a font instance, size, fill, optional stroke, language,
    region, the text, and shaped glyphs (glyph id, advances and offsets
    in ems, the range of the text and the source span of each glyph);
  - `Shape`: geometry with fill and stroke;
  - `Image`: a raster or SVG image and its size;
  - `Link`: an internal or external destination and its box;
  - `Group`: a nested frame with a transform and an optional clip path;
  - `Tag`: an element that produced something in the frame
    (introspection, accessibility).
- Typst shapes text itself (its layout depends on rustybuzz): a backend
  places glyphs. `Font::data()` and `Font::index()` give the font file
  and the face to embed.
- Paints are solid colours, gradients and tilings.
- Typst's own exports: `typst-pdf` (PDF 1.4 to 2.0, PDF/A, PDF/UA,
  tagged PDF; it depends on the krilla library), `typst-svg`,
  `typst-render` (raster) and `typst-html`.
- Typst caches its work across compilations with comemo, tracking what
  it reads from the `World`: a host keeps fonts loaded, clears or edits
  sources between compilations, and may bound the cache with
  `comemo::evict`.

## Two levels of integration

### 1. Typst's PDF, retex's tools

retex calls `typst-pdf` and gives the PDF to its converters (SVG, ODP,
ODT, HTML, Markdown) and to its PDF/X print checks (`retex check
--pdfx`). This takes a few hundred lines: a `World` built on `typst-kit`,
the command line for `.typ` files, Typst's diagnostics in retex's
message style, `--watch`, the summary line.

The converters work best on retex's own PDFs, whose marked content
gives paragraphs, lists and beamer's overlays; on a PDF of another
writer, ODP and ODT output would be closer to pictures of the pages.

### 2. Typst's frames, retex's PDF writer

A backend walks Typst's frames and writes them with retex-pdf's
`Document`:

| Typst | retex-pdf | Effort |
|---|---|---|
| Text | `add_font`/`define_font` (a font at a size), `glyph(font, gid, x, y)`; fill and stroke with colour operators and `set_font_stroke` | small, once retex-font reads a font from bytes; positions go from points (floats) to scaled points |
| Groups (transform, clip) | `save`, `set_matrix`, a clipping path as a literal, `restore` | small |
| Shapes, solid paints | path operators as literals | small |
| Gradients, tilings | shading and pattern objects with `write_raw` | moderate: retex writes these as raw PDF, without an API of their own |
| Raster images | retex-image, `write_image`, `image` | small |
| SVG images | retex-svg | moderate |
| Links | `add_link`, `add_dest` | small |
| Tags | retex's structure tree (`--accessible`) | large: Typst's tagging model differs from LaTeX's; left for later |

Without tags, the backend would take 1,500 to 2,500 lines, and the host
500 to 1,000 more (the same as in level 1, and tests). With it, Typst
documents get what retex's PDF writer gives: PDF/X-4 and PDF/X-1a with
the print checks traced to the source, the marked content that the
OpenDocument and HTML converters read, and source positions for SyncTeX.
It duplicates what `typst-pdf` already does (PDF/A, PDF/UA, tagging), and
follows Typst's frame API, which changes between Typst's versions.

## Costs and open questions

- **Dependencies.** `typst` brings a large tree: rustybuzz, ttf-parser,
  krilla and krilla-svg, comemo, ecow, Hayagriva for bibliographies, image
  and SVG libraries, and a WebAssembly runtime for Typst's plugins. Their
  licences (Apache-2.0, MIT) fit the dependency policy
  (`DEPENDENCIES.md`: well-established, stable crates), but build time
  and binary size grow, and the binary would carry two shapers and two
  font parsers. A Cargo feature could keep Typst out of default builds.
- **Minimum Rust version.** The documentation read does not state
  Typst's; retex's is 1.88.
- **Provenance.** Depending on Typst's crates involves no reading of
  their source, but the Typst support would be Typst's implementation,
  with retex as host and backend, unlike the rest of retex.
- **Browser.** Typst compiles to WebAssembly; whether its dependency tree
  builds for retex's WASI target is to be checked.
- **Identity detection.** A `.typ` main file would choose the Typst
  route, as phase 8 of `docs/design/pdftex-compat.md` chooses pdfTeX for
  pdflatex documents.

## A first experiment

Level 1, behind a Cargo feature: `retex paper.typ` compiles with Typst,
writes the PDF with `typst-pdf`, and shows Typst's diagnostics in retex's
style; `--output-format=odp` and `svg` go through retex's converters. It
shows quickly whether Typst documents gain from retex, and costs little
to remove. Level 2 follows if PDF/X and the converters' quality on Typst
documents are wanted.
