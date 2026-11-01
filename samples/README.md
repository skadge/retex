# Samples

Documents that show what retex does, each typeset by one `retex NAME.tex`
(every pass, the bibliography and the code highlighting included). In each
directory, `NAME.pdf` is retex's PDF and `NAME.lualatex.pdf` lualatex's:
the two are identical at 300 dpi, pixel for pixel, and the pixel gate
checks that they stay so.

| Document | What it shows |
|---|---|
| [A research paper](paper/paper.pdf) ([source](paper/paper.tex)) | Two columns; OpenType text and mathematics (Libertinus, unicode-math), microtype; theorems, aligned equations, cleveref; a pgfplots plot and a TikZ diagram; a booktabs and siunitx table; a Python listing highlighted by minted, natively; a bibliography by biblatex and biber, run in process |
| [Slides with code](slides/slides.pdf) ([source](slides/slides.tex)) | A beamer talk (metropolis): overlays, a TikZ picture built step by step, columns, blocks, a chart, and listings in Python, Rust, C++, Bash and YAML, highlighted without Python or `-shell-escape` |
| [A multilingual document](multilingual/multilingual.pdf) ([source](multilingual/multilingual.tex)) | Article 1 of the Universal Declaration of Human Rights in twelve languages and ten scripts: babel's locales, right-to-left text, HarfBuzz for Arabic, Devanagari and Mongolian, Chinese, Japanese and Korean through luatexja, vertical writing, OpenType features |
| [A magazine](magazine/magazine.pdf) ([source](magazine/magazine.tex)) | Five pages of a lifestyle magazine in full bleed, its Barcelona issue: a cover star sitting on a wall in front of the masthead and a photographic opener (WebP pictures, one with an alpha channel); an interview whose lines follow the star's silhouette, read in Lua from its alpha channel; two columns around a round photograph; pictures clipped by TikZ, a map and a barcode by MetaPost; Playfair Display, Source Serif 4 in two optical sizes and Source Sans 3 (in `fonts/`, under the SIL Open Font License); colour emoji |
| [The README's page](hero/hero.pdf) ([source](hero/hero.tex)) | TikZ with transformed images, rotated mathematics, Arabic and Hindi |

The documents of retex's pixel gate, small ones each checking one area of
the engine, are in `tests/gate/`.

The fonts are those of TeX Live (Libertinus, EB Garamond, Inter, Playfair
Display) and system fonts (Noto, DejaVu, FreeSerif), and the magazine's
Source Serif 4 and Source Sans 3, in its `fonts/` directory; minted needs
no Python.
