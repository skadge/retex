# pdfTeX compatibility (`--compat=pdflatex`)

retex reproduces LuaTeX and lualatex. Most LaTeX documents in circulation,
and most arXiv submissions, are written for pdflatex, which is also
arXiv's default engine. A part of them cannot be compiled by lualatex at
all, and those are what this note is about: what a pdfTeX mode would take,
which documents it would bring in, and in what order to build it.

## Why lualatex fails on pdflatex documents

The corpus (`cargo xtask corpus`, `corpus/manifest.toml`) records, for
each document lualatex could not compile, the first error. In November
2026, 362 of its 996 entries were excluded this way. Grouped by the
recorded error:

| Cause | Entries | Engine-related |
|---|---|---|
| `inputenc` with an 8-bit encoding (`latin1`, `applemac`): "inputenc is not designed for xetex or luatex" | 53 | yes |
| xy-pic's PDF driver: "pdfTeX version 1.40.0 or higher is needed for the xypdf package" | 40 | yes |
| "String contains an invalid utf-8 sequence": 8-bit bytes without `inputenc` | about 35 | partly (see below) |
| "Improper alphabetic constant", stray "Missing $": 8-bit characters in `` `\x ``-constants or mathematics | about 10 | yes |
| Classes and packages missing from the TeX Live installation (`aastex.cls`, `mn2e.cls`, `CJK.sty`, `kotex.sty`, `tcilatex.tex`) | about 60 | no |
| Babel languages and fonts not installed (`spanish`, `T2A` fonts) | about 20 | no |
| `minted` and `piton` without shell escape | 6 | no (retex runs minted itself) |
| `hyperxmp` loaded before `hyperref` | 10 | no |
| Errors in the source, or with current LaTeX (hooks, redefinitions, `\verb`) | the rest | no |

About 130 of the 362 exclusions name a pdfTeX feature in their first
error. That does not mean pdflatex compiles them. A probe compiled 26 of
the excluded entries (in manifest order) with both pdflatex and lualatex
of TeX Live 2025:

- 2 compiled with pdflatex and not with lualatex (both xy-pic with
  `\xyoption{pdf}`).
- 15 failed with the same error in both engines.
- 9 failed in pdflatex too, at a later error. LaTeX reads input as UTF-8
  with every engine since 2018, so a Latin-1 source without
  `\usepackage[latin1]{inputenc}` stops at "Invalid UTF-8 byte" in
  pdflatex as well. Sources that declare their encoding pass that point
  and then stop at errors of their age: redefinitions that current
  packages refuse, nameref's changed internals, `.ps` figures.

For the existing corpus, then, pdfTeX would recover few documents (the
sample suggests 5 to 10 % of the exclusions). The documents that need it
are better found directly: recent ones that compile with pdflatex of a
current TeX Live and fail with lualatex. Phase 0 below builds that
corpus.

## What retex already has

From retex's own code (no pdfTeX source was read):

- **Fonts.** TFM loading (`crates/retex-font/src/tfm.rs`), virtual fonts
  (`vf.rs`, packets run at shipout), `pdftex.map` and `.enc` files,
  Type 1 embedding and subsetting with SlantFont and ExtendFont
  (`crates/retex-pdf/src/type1.rs`), PK fonts as Type 3 (`pk.rs`). These
  serve the 8-bit fonts LaTeX's `fontenc` selects (T1, OT1, TS1), which
  pdflatex documents use throughout.
- **Output.** A DVI writer (`dvi.rs`), `\special`, and PDF whatsits for
  literals, annotations, destinations, links, colour stacks, matrices
  and saved positions. pdfTeX's `\pdfliteral`, `\pdfannot`, `\pdfdest`,
  `\pdfcatalog` and `\pdfxform` are the same operations under other
  names, and `\pdfextension` already parses pdfTeX's keyword syntax
  (`pdfext.rs`).
- **Primitives as data.** The primitive table
  (`crates/retex-engine/src/primitives_gen.rs`, 729 entries, generated
  by `tools/gen_primitives.py`) has groups (TeX, e-TeX, LuaTeX); `-ini`
  installs some of them, and LuaTeX's are added through
  `tex.enableprimitives`. Another set of names is a matter of data and of
  the commands behind them.
- **Formats.** retex makes and caches its own formats from a `.ini` file
  (`build_format` in `crates/retex-cli/src/lib.rs`); the format name is a
  parameter.
- **Margin kerning** (`\protrudechars`, `\lpcode`, `\rpcode`) and the
  tools between passes (BibTeX, biber, makeindex, makeglossaries), which
  do not depend on the engine.

## What is missing

In the order of the work they need:

1. **8-bit input and printing.** Every input line is decoded as UTF-8
   (`decode_line`, `crates/retex-engine/src/input.rs`); `-8bit` and
   `-translate-file` are accepted and ignored. pdfTeX reads bytes: a
   character code is a byte, catcodes and the other codes cover 0 to 255,
   and which codes print as themselves or as `^^` notation is set by a
   TCX file (TeX Live's default for pdflatex makes 128 to 255
   printable). LaTeX's UTF-8 support under pdfTeX (`utf8.def`) works on
   these bytes with active characters, so it needs byte input to work at
   all. Characters, `\catcode`, `\uccode`, `\lccode`, `\char` and `\chardef`
   accept codes up to 255 only.
2. **pdfTeX's primitives.** None of the `\pdf...` names exist: `\pdfstrcmp`,
   `\pdfliteral`, `\pdfximage` and `\pdfrefximage`, `\pdfxform`,
   `\pdfannot`, `\pdfdest`, `\pdfcatalog`, `\pdfpagewidth`,
   `\pdfsavepos` and `\pdflastxpos`, `\pdfmdfivesum`,
   `\pdffilemoddate`, `\pdfcreationdate`, `\pdfelapsedtime`,
   `\pdfuniformdeviate`, `\pdfshellescape`, `\pdfmatch`, `\pdfprimitive`,
   `\pdfmapfile` and `\pdfmapline`, the font expansion parameters, and
   `\pdfoutput`. Most have a LuaTeX counterpart retex implements; a few
   (`\pdfstrcmp`, `\pdfmatch`, `\pdfprimitive` as pdfTeX defines them) are
   new. `\meaning` must print pdfTeX's names, and the table assumes one
   name per command code.
3. **pdfTeX's font expansion.** pdfTeX expands a font by making stretched
   and shrunk copies (`\pdffontexpand`, `\efcode`); LuaTeX scales glyphs.
   microtype uses expansion by default with pdflatex, so most microtype
   documents depend on it; the results differ from LuaTeX's in line
   breaks.
4. **A `pdflatex` format.** `pdflatex.ini` loads `pdftexconfig.tex` and the
   hyphenation patterns of every language through `hyphen.cfg`, as 8-bit
   patterns read with the `\lccode`s in force (the `loadhyph-*.tex` files
   choose their branch by engine). retex's hyphenation reads LuaTeX's
   UTF-8 pattern files at run time (`crates/retex-hyph`); the `loader`
   field of `language.dat` is parsed and not used.
5. **pdfTeX's identity.** `iftex`, LaTeX's kernel and its drivers choose
   `pdftex.def` and the `pdftex` backend from `\pdftexversion`,
   `\pdfoutput` and the absence of `\directlua`; one document of the probe
   already stopped at "Backend request inconsistent with engine".
   Without Lua: no `\directlua`, `\luatexversion`, `\latelua`, Lua
   callbacks, or `luaotfload`.
6. **Log and terminal output** in `--compat`: pdfTeX's banner and format
   line, 8-bit characters printed as bytes or `^^` notation, and its
   messages (the `{pdftex.map}` note, font names in box warnings).
7. **Map lines reach the PDF writer.** `\pdfextension mapline` and
   `mapfile` are parsed and stored but `pdfout.rs` reads only
   `pdftex.map`. This is also a gap of the LuaTeX mode.

`--compat` itself is a boolean today (`crates/retex-cli/src/cmdline.rs`)
that turns off retex's friendly output; it does not change the engine.
A pdfTeX mode makes it a choice between two engines, which the format,
the primitive set, the input path and the identity depend on.

## Provenance

The clean-room rule applies: pdfTeX's sources (`pdftex.web` and its C
files) are not read. The behaviour comes from the pdfTeX user manual,
from `tex.web` and `etex.ch` (pdfTeX extends e-TeX, as LuaTeX does), and
from observing `pdftex` and `pdflatex` on test documents: their logs,
`\show` and `\meaning` output, and their PDFs. The primitive list is
obtained as for LuaTeX (`tools/dump-primitives.tex`), by running a dump
under `pdftex -ini`.

## Roadmap

Each phase ends with something testable against pdflatex, and the pixel
gate and the corpus measure progress as they do for LuaTeX.

### 0. A corpus of pdflatex documents that lualatex cannot compile

The target set decides what the mode must cover first, and it is also the
test set. Selection:

- **Sources.**
  - arXiv submissions of 2024 to 2026, whose authors used a recent TeX
    Live, through the existing `corpus search` and `corpus add`. Recent
    sources avoid the age failures seen in the probe.
  - The documentation of TeX Live packages that is built with pdflatex
    (`texlive:*.doc` and `*.source`).
  - TeX Live's own test files for 8-bit input and fonts.
- **Criteria.**
  - pdflatex of TeX Live 2025 (and of 2026, for `--tl 2026`) exits 0
    with a PDF, with the tools between passes (the corpus's
    `drive_tools`, which does not depend on the engine).
  - lualatex fails, or its PDF differs from pdflatex's beyond fonts. A
    first count of both cases sets the size of the problem.
  - Each entry is tagged with the cause of lualatex's failure (`inputenc`,
    `xypdf`, `8bit`, `pdftex-primitives`, `microtype-expansion`), so the
    phases below can be measured one cause at a time.
- **Tooling.**
  - `corpus add --reference-engine pdflatex`: the reference is compiled
    with pdflatex, and the entry records its engine.
  - `corpus run` compares a pdflatex entry's candidate built with
    `--compat=pdflatex`, against pdflatex's PDF and log.
  - `cargo xtask oracle --reference-engine pdflatex` does the same for gate
    documents.
- **Size.** About 150 documents is enough to see which causes matter. The
  existing corpus's arXiv entries are mostly pdflatex documents too; they
  get a second reference with pdflatex, so the mode is also measured on
  documents both engines compile.

The probe of November 2026 is a starting point for the tooling (a script
that compiles a list of entries with both engines and records the first
error of each).

### 1. The mode and its identity

- `--compat=pdflatex` (and the program name `pdflatex`, as `lualatex` is
  recognized today) selects a pdfTeX personality in the engine. The
  default mode, retex's own output, stays on LuaTeX; a document asks for
  pdfTeX through the option, through a `% !TEX program = pdflatex` line,
  or through arXiv's `00README` (a later decision).
- The personality fixes the primitive groups installed at ini time, the
  format name (`pdflatex`), the banner and `\pdftexversion`, and leaves
  out Lua.
- Test: plain TeX documents under `pdftex -ini` give the same log and
  PDF.

### 2. 8-bit input and printing

- A byte input path: no UTF-8 decoding, catcodes and codes 0 to 255, TCX
  printability with TeX Live's default `cp227.tcx`, `^^` notation as
  `tex.web` prints it.
- Test: `\showlists` and the log of documents with 8-bit text, LaTeX's
  `utf8.def` and `inputenc` with `latin1`.

### 3. pdfTeX's primitives

- Dump pdfTeX's primitive list from `pdftex -ini` into the table as a
  group of its own, with the names pdfTeX prints.
- Map each onto the existing LuaTeX implementation, and add the new ones
  (`\pdfstrcmp`, `\pdfmatch`, `\pdfprimitive`, `\pdfmapline` that reaches
  the PDF writer).
- Test: `pdftex.def`, `hyperref`, `graphicx` and `xcolor` documents;
  `\meaning` of each primitive.

### 4. The pdflatex format and hyphenation

- `pdflatex.ini` with `pdftexconfig.tex`, and 8-bit patterns through
  `\lccode`, for the languages `hyphen.cfg` loads.
- Test: hyphenation of the babel languages in the gate, against
  pdflatex's line breaks.

### 5. Fonts and output for pdflatex documents

- `fontenc` T1 with cm-super and Latin Modern Type 1 fonts, TS1 symbols,
  and virtual fonts as pdflatex resolves them.
- PDF objects as pdfTeX writes them: the `/PTEX.*` keys, the info
  dictionary, `\pdfobjcompresslevel`.
- Test: the gate's text and mathematics documents compiled as pdflatex
  documents.

### 6. Font expansion

- pdfTeX's model: expanded font copies, `\efcode`, and its interaction
  with line breaking.
- Test: microtype documents with expansion, against pdflatex's line
  breaks.

### 7. Log compatibility and the default mode

- The `--compat=pdflatex` log as pdflatex writes it, for tools that read
  it.
- In the default mode, a document that fails in LuaTeX mode with a
  pdfTeX cause (`inputenc` with an 8-bit encoding, `xypdf`, an undefined
  `\pdf...` primitive) gets a diagnostic that names `--compat=pdflatex`.

### 8. Release

- The mode ships as experimental once the phase 0 corpus compiles with
  the same pixels as pdflatex for most of its entries, and the gate has
  pdflatex documents.
- Each later release reports the corpus's pdflatex numbers next to the
  lualatex ones.

## Open questions

- **Separate engine or personality?** A single engine with a pdfTeX
  personality shares the typesetting core (`tex.web` is common to both),
  but every place that assumes Unicode or Lua needs a branch. A separate
  input and primitive layer over the same core keeps those branches in
  one place.
- **DVI.** pdflatex documents occasionally need `latex` and `dvips`
  (PSTricks); retex already writes DVI. Supporting `--compat=latex` (DVI
  output with pdfTeX's identity) may be a small step after phase 5.
- **XeLaTeX.** Some excluded documents need XeLaTeX (fontspec with system
  fonts and `xeCJK`); they are outside this note.
