# Documents for a pdfTeX mode

Small documents, each covering one area that `--compat=pdflatex` needs
(`docs/design/pdftex-compat.md`, phase 0). Each `NAME.tex` compiles with
pdflatex of TeX Live 2025 (pdfTeX 1.40.28) without errors, and
`NAME.pdf` is pdflatex's output, the reference. lualatex either stops at
an error or typesets different pages, so none of them is in the pixel
gate (`tests/gate/`), whose references come from lualatex.

Two sources are in ISO 8859-1 (`latin1-inputenc`, `eightbit-codes`);
the others are in UTF-8. The documents are retex's own (CC0).

| Document | What it needs from pdfTeX | lualatex |
|---|---|---|
| `ot1-default` | OT1 encoding and Computer Modern Type 1 fonts through `pdftex.map`, with no package | different fonts (TU, Latin Modern OpenType) |
| `latin1-inputenc` | 8-bit input with `\usepackage[latin1]{inputenc}`, T1 and `lmodern` | "inputenc is not designed for xetex or luatex" |
| `eightbit-codes` | bytes as character codes: `\UseRawInputEncoding`, `` `\é ``, `\catcode`, `\lccode` and `\uppercase` above 127, 8-bit printing in the log | "String contains an invalid utf-8 sequence" |
| `utf8-t1` | LaTeX's UTF-8 support on bytes (active characters), T1 and TS1 characters, `\DeclareUnicodeCharacter` | `\DeclareUnicodeCharacter` undefined |
| `pdftex-primitives` | `\pdfstrcmp`, `\pdfmdfivesum`, `\pdfescape...`, `\pdfmatch`, `\pdfuniformdeviate` with a seed, `\pdffilesize`, `\pdfprimitive` | undefined control sequences |
| `pdf-objects` | `\pdfobj`, `\pdfannot`, `\pdfstartlink`, `\pdfdest`, `\pdfoutline`, `\pdfinfo`, `\pdfcatalog`, `\pdfximage`, `\pdfxform`, `\pdfliteral`, `\pdfsavepos` | undefined control sequences |
| `drivers` | graphicx, xcolor and hyperref through `pdftex.def` and `hpdftex.def` | different fonts and driver |
| `microtype` | protrusion and pdfTeX's font expansion (microtype's defaults under pdflatex) | different line breaks and fonts |
| `xy-pdf` | xy-pic's PDF driver (`\xyoption{pdf}`) | "pdfTeX version 1.40.0 or higher is needed for the xypdf package" |
| `hyphenation-8bit` | 8-bit hyphenation patterns of pdflatex's format, German and French in T1 | different fonts |
| `engine-identity` | `\ifpdftex`, `\pdftexversion`, `\pdftexrevision`, `\pdfoutput`, no `\directlua` | typesets "This is LuaTeX" |

Two arXiv documents of the corpus's exclusions also compile with
pdflatex and not with lualatex (xy-pic's PDF driver): 1101.2648v1 and
1205.2811v1. They are candidates for the corpus once it can record a
pdflatex reference.

To check retex against them: `cargo xtask oracle --reference pdflatex
'tests/pdftex/*.tex'` (the candidate runs with `--compat=pdflatex`, which
retex does not have yet: 0 of 11 identical). With `--engine lualatex`
the same command shows how lualatex differs. To rebuild a reference:
`pdflatex NAME` twice (none of the documents needs a tool between
passes).
