# retex compared with lualatex

| | lualatex | retex |
|---|---|---|
| PDF output | the reference | pixel-identical pages; font subsets get other tags |
| `.log` file | LuaTeX's | the same |
| reruns for references, tables of contents, bibliographies, indexes | by hand, or with latexmk | automatic, with BibTeX, biber or makeindex when needed |
| later passes | run the whole document again | resume after the preamble |
| terminal output | TeX's messages | errors and warnings with the source line, the cause and a fix; hints about common mistakes |
| auxiliary files | next to the document | in `.retex/<job>-<hash>/`; only the PDF is written next to the document |
| rebuild on change | external tools | `--watch` |
| SVG images | converted with Inkscape and `-shell-escape` (`svg` package) | `\includegraphics{figure.svg}` directly, text searchable |
| other images | PNG, JPEG, JBIG2, PDF; JPEG 2000 with `\saveimageresource` only | the same, and `\includegraphics` of JPEG 2000, GIF (first frame), WebP and TIFF files |
| SVG output | none (dvisvgm, from DVI) | `--output-format=svg`: one multi-page SVG file |
| Presentations | none | `--output-format=odp` (experimental): a beamer deck as an OpenDocument presentation, with editable text, lists, tables, overlays as animations, notes, links and videos |
| Word processor documents | none | `--output-format=odt` (experimental): a document as OpenDocument text that LibreOffice Writer can edit: flowing text, headings, lists, footnotes, tables, figures with numbered captions, formulas as pictures |
| SyncTeX | `-synctex=1` | the same, with the same records |
| command-line options | luatex's | the same set |

retex can also run under the name `luatex` or `lualatex`, or with
`--compat=lualatex`: it then behaves as LuaTeX for the tools that drive TeX
themselves (latexmk, l3build), with LuaTeX's terminal output and a single
pass.

## Conformance

Conformance with the test suites of the LaTeX kernel, expl3, pgf and
babel, counting the tests that LuaTeX itself passes:

| suite | passes with retex | passes with LuaTeX |
|---|---|---|
| LaTeX kernel (latex2e) | 1105 of 1114 | 1108 |
| expl3 (latex3) | 255 of 257 | 255 |
| pgf/TikZ | 110 of 122 | 111 |
| babel | 16 of 147 | 16 |

The four LaTeX kernel tests left differ in one character of the error
context LuaTeX prints for invalid UTF-8 input. Most babel tests were
written for pdfTeX, so LuaTeX itself passes few of them. The numbers are
for TeX Live 2025 (LuaTeX 1.22). With TeX Live 2026's LaTeX format, retex
typesets as TeX Live 2026's lualatex (LuaTeX 1.24) does, and passes the
same suites at their 2026 releases (`docs/tl2026.md`).

Timings are in [benchmarks.md](benchmarks.md).
