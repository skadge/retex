# Samples

Documents that show what retex does, each typeset by one `retex NAME.tex`
(every pass, the bibliography and the code highlighting included). In each
directory, `NAME.pdf` is retex's PDF; the cross-platform gate (`cargo
xtask cross`) checks that Windows and macOS give the same pages, pixel for
pixel at 300 dpi.

The magazine is also a PDF/X-4 for the press,
[`magazine.pdf-x4.pdf`](magazine/magazine.pdf-x4.pdf): with 3 mm of bleed
and crop marks, written next to the PDF for the screen by one build,

```
retex -output-format=pdf,pdf-x4 --bleed=3mm --crop-marks magazine.tex
```

Its backgrounds reach 3 mm beyond the page, which the PDF for the screen
cuts at the page's edge and the PDF/X keeps as bleed. retex's print
checks report its photographs, which are 1024 pixels wide, as printing at
120 ppi on the full page, below the 150 ppi printers ask for at the
least. The cross-platform gate builds it the same way and compares both
files.

| Document | What it shows |
|---|---|
| [A research paper](paper/paper.pdf) ([source](paper/paper.tex)) | Two columns; OpenType text and mathematics (Libertinus, unicode-math), microtype; theorems, aligned equations, cleveref; a pgfplots plot and a TikZ diagram; a booktabs and siunitx table; a Python listing highlighted by minted, natively; a bibliography by biblatex and biber, run in process |
| [Slides with code](slides/slides.pdf) ([source](slides/slides.tex)) | A beamer talk (metropolis): overlays, a TikZ picture built step by step, columns, blocks, a chart, and listings in Python, Rust, C++, Bash and YAML, highlighted without Python or `-shell-escape` |
| [A multilingual document](multilingual/multilingual.pdf) ([source](multilingual/multilingual.tex)) | Article 1 of the Universal Declaration of Human Rights in twelve languages and ten scripts: babel's locales, right-to-left text, HarfBuzz for Arabic, Devanagari and Mongolian, Chinese, Japanese and Korean through luatexja, vertical writing, OpenType features |
| [A magazine](magazine/magazine.pdf) ([source](magazine/magazine.tex), [PDF/X-4](magazine/magazine.pdf-x4.pdf)) | Four pages of a lifestyle magazine in full bleed, its Barcelona issue: a cover star, a lion in micrography (an SVG drawing of EB Garamond glyphs), sitting on a wall of a WebP photograph in front of the masthead; an interview whose lines follow the outline of the lion's head, drawn alone and cut by the page's edge, read in Lua from a path of the SVG file; two columns around a round photograph; pictures clipped by TikZ, a map and a barcode by MetaPost; Playfair Display, Source Serif 4 in two optical sizes and Source Sans 3 (in `fonts/`, under the SIL Open Font License); colour emoji |
| [An article for the other output formats](symmetry/symmetry.pdf) ([source](symmetry/symmetry.tex), [ODT](https://gitlab.com/severin-lemaignan/retex/-/raw/main/samples/symmetry/symmetry.odt?inline=false), [HTML](https://gitlab.com/severin-lemaignan/retex/-/raw/main/samples/symmetry/symmetry.html?inline=false), [picture of both](symmetry/odt-html.png)) | Two columns with a picture, a TikZ drawing, a matrix, `cases` and aligned equations, a table, lists, a footnote and a bibliography, for `--output-format=odt`, `html`, `epub` and `docx`. The picture is a part of a plate after Ernst Haeckel (public domain), of `hero/cc0-litho1.jpg` |
| [The README's page](hero/hero.pdf) ([source](hero/hero.tex)) | TikZ with transformed images, rotated mathematics, Arabic and Hindi |

The documents of retex's pixel gate, small ones each checking one area of
the engine, are in `tests/gate/`.

The fonts are those of TeX Live (Libertinus, EB Garamond, Inter, Playfair
Display) and system fonts (Noto, DejaVu, FreeSerif), and the magazine's
Source Serif 4 and Source Sans 3, in its `fonts/` directory; minted needs
no Python.
