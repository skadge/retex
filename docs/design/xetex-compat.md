# XeTeX compatibility (to be decided)

retex reproduces LuaTeX and lualatex, and is gaining a pdfTeX mode
(`docs/design/pdftex-compat.md`). This note asks what a XeTeX identity,
`--compat=xelatex`, would take. Nothing is decided. The measurements below
come from XeTeX 0.999997 (TeX Live 2025) observed on test files; no XeTeX
source was read (CONTRIBUTING.md).

## Which documents need XeTeX

Most documents written for xelatex also compile with lualatex: fontspec,
unicode-math and polyglossia have code for both engines, and retex runs
their LuaTeX code. A XeTeX identity matters for:

- packages that work only with XeTeX: xeCJK (Chinese, Japanese and Korean
  typesetting through XeTeX's character classes), bidi (right-to-left
  text; not installed on this machine), mathspec, and the older xltxtra
  and xunicode;
- documents that use XeTeX's primitives themselves (`\XeTeXinterchartoks`,
  `\XeTeXglyph`, `\XeTeXlinebreaklocale`);
- fonts that only XeTeX reads: AAT fonts on macOS and Graphite fonts;
- output identical to xelatex's: where both engines compile a document,
  their line breaks, hyphenation and spacing differ in details (XeTeX
  shapes and hyphenates whole words of a font as one node; its
  `Mapping=tex-text` and its handling of interword spaces).

The corpus says little: its excluded documents that mention XeTeX are the
53 that use an 8-bit `inputenc` (whose error names "xetex or luatex"), and
8 whose fontspec fonts are not installed. A corpus of xelatex documents
would be built as for pdflatex (phase 0 of the pdfTeX note), with
`cargo xtask oracle --reference xelatex`.

## Primitives, measured

Listed as for pdfTeX (`tools/dump-pdftex-primitives.py`): candidate names
from TeX Live's macro files, kept when `\meaning` under `xetex -ini -etex`
is the name itself. XeTeX has 482 primitives; retex has 407 of them under
the same name. Of the 75 others:

- 54 are XeTeX's own:
  - fonts and their OpenType and AAT features, scripts, languages and
    variations (`\XeTeXOTcountfeatures`, `\XeTeXfeaturename`,
    `\XeTeXvariation`...);
  - glyphs (`\XeTeXglyph`, `\XeTeXglyphindex`, `\XeTeXglyphbounds`,
    `\XeTeXcharglyph`);
  - character classes and the tokens inserted between them
    (`\XeTeXcharclass`, `\XeTeXinterchartoks`,
    `\XeTeXinterchartokenstate`);
  - input (`\XeTeXinputencoding`, `\XeTeXdefaultencoding`,
    `\XeTeXinputnormalization`);
  - line breaking (`\XeTeXlinebreaklocale`, `\XeTeXlinebreakskip`,
    `\XeTeXlinebreakpenalty`, `\XeTeXdashbreakstate`);
  - pictures (`\XeTeXpicfile`, `\XeTeXpdffile`, `\XeTeXpdfpagecount`);
  - identity (`\XeTeXversion`, `\XeTeXrevision`) and others
    (`\XeTeXuseglyphmetrics`, `\XeTeXupwardsmode`, `\XeTeXtracingfonts`).
- 21 are not XeTeX's own:
  - pdfTeX's utilities without their `pdf` prefix (`\strcmp`,
    `\mdfivesum`, `\filesize`, `\filemoddate`, `\filedump`,
    `\creationdate`, `\elapsedtime`, `\resettimer`, `\shellescape`),
    which the pdfTeX identity implements under their `\pdf` names;
  - `\pdfsavepos`, `\pdflastxpos`, `\pdflastypos`, `\pdfpagewidth`,
    `\pdfpageheight`;
  - e-TeX's TeX--XeT (`\TeXXeTstate`, `\beginL`...), `\Ucharcat` and
    `\tracingstacklevels`.

## What retex has for it

Unicode input, OpenType loading and shaping (retex's HarfBuzz-compatible
shaper, colour fonts), OpenType mathematics (the `\U...` primitives,
which XeTeX names as LuaTeX does), the DVI and PDF writers, the colour
stack, image inclusion, and the identity mechanism of the pdfTeX mode
(a primitive set per identity, names for `\meaning`, IniTeX values, and
detection from the sources, phase 8 of the pdfTeX note).

## What is missing

1. **XeTeX's font model.** `\font\x="Name:+liga;-kern;script=arab" at
   10pt` and `"[file.otf]"`, with XeTeX's options (`mapping=`, `color=`,
   `embolden=`, `slant=`, `letterspacing=`, `vertical`), resolved by name
   through the system's fonts as XeTeX resolves them. Text in such a font
   becomes a *native word*: a run shaped as a whole, which hyphenation,
   kerning and `\showbox` treat as one node. retex's node model has
   characters and glyphs; native words are a new node kind, or glyph runs
   marked as one.
2. **Character classes and inter-character tokens**, which xeCJK is built
   on: tokens inserted by the input processor between characters of given
   classes, in an order to observe.
3. **The 54 primitives**, most of them queries over font data retex
   already reads.
4. **Output through xdvipdfmx's specials.** XeTeX writes XDV and leaves
   the PDF to xdvipdfmx; its drivers speak to it in `\special`s:
   `xetex.def` uses `pdf:image`, `pdf:btrans`/`pdf:etrans`, `x:gsave`,
   `x:grestore`, `x:scale`, `pdfcolorstack`; `hxetex.def` uses `pdf:put`,
   `dvipdfmx:config`, `pdf:majorversion`. retex would keep writing the
   PDF itself, interpreting these specials; today its PDF writer takes
   `pdf:` literals and drops the others. This dialect is also dvipdfmx's
   for `latex` documents, so the same work would serve a DVI route.
5. **The format**, `xelatex.ini` (`xetex.ini` for plain), its identity
   (`\XeTeXversion`, the banner, no Lua) and IniTeX values, and its log.

## Feasibility

Easier than pdfTeX where pdfTeX was hard (input is Unicode, as in
LuaTeX; mathematics uses the same primitives), harder where XeTeX
differs most (native words, inter-character tokens, xdvipdfmx's
specials). An order of work:

1. A corpus of xelatex documents, with xelatex's PDFs as references.
2. The identity and its primitive set for IniTeX, as phase 1 of pdfTeX.
3. xdvipdfmx's specials in the PDF writer (useful on their own).
4. `\font` with XeTeX's syntax, and native words.
5. Character classes and inter-character tokens; xeCJK.
6. The xelatex format; then the remaining primitives and the log.

Steps 2 and 3 are weeks of work; steps 4 and 5 are the bulk and the risk.
The pdfTeX mode comes first: it reaches more documents (arXiv's default
engine is pdflatex), and its identity mechanism is what a XeTeX identity
reuses.
