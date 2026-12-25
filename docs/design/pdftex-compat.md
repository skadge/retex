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
  (`vf.rs`, packets run at shipout), `pdftex.map` and `.enc` files
  (`fontmap.rs`), Type 1 subsetting (`type1.rs`) and embedding with
  SlantFont and ExtendFont (`crates/retex-pdf/src/type1.rs`), PK fonts as Type 3 (`pk.rs`). These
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
  (`build_format` in `crates/retex-cli/src/formats.rs`); the format name is a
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
   `mapfile` were parsed and stored but `pdfout.rs` read only
   `pdftex.map`. This was also a gap of the LuaTeX mode; done in
   November 2026 (phase 5).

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
  - `cargo xtask oracle --reference pdflatex` does the same for single
    documents (done).
- **Size.** A small curated set comes first; the corpus follows once the
  mode compiles it. The existing corpus's arXiv entries are mostly
  pdflatex documents too; they get a second reference with pdflatex, so
  the mode is also measured on documents both engines compile.

Done in November 2026: `tests/pdftex/` holds eleven documents written for
retex, one per area (8-bit input, pdfTeX's primitives and PDF commands,
the drivers, OT1 and T1 fonts, microtype, xy-pic's PDF driver, 8-bit
hyphenation, the engine's identity), with pdflatex's PDFs as references.
pdflatex compiles each without errors; lualatex stops at an error on six
and typesets different pages on five. Two arXiv documents of the
corpus's exclusions (1101.2648v1, 1205.2811v1, xy-pic's PDF driver) are
the first real-world candidates.

### 1. The mode and its identity

- `--compat=pdflatex` (and the program name `pdflatex`, as `lualatex` is
  recognized today) selects a pdfTeX personality in the engine. The
  default mode, retex's own output, stays on LuaTeX until phase 8, which
  chooses the identity from the document.
- The personality fixes the primitive groups installed at ini time, the
  format name (`pdflatex`), the banner and `\pdftexversion`, and leaves
  out Lua.
- Test: plain TeX documents under `pdftex -ini` give the same log and
  PDF; `tests/pdftex/engine-identity`.
- Done in November 2026, for IniTeX: `--compat=pdftex` (or `pdflatex`)
  with `-ini` defines pdfTeX's primitives instead of LuaTeX's, under
  pdfTeX's names (`\meaning\pdfpagewidth` is `\pdfpagewidth`), with
  `\pdftexversion` (140), `\pdftexrevision` and `\pdftexbanner`, without
  Lua, and the banner says "pdfTeX 1.40.28 compatible": 421 of pdfTeX's
  535 primitives (392 retex has under the same name, 26 whose LuaTeX
  counterpart is one primitive, the 3 of the identity). A probe of the
  identity prints what `pdftex -ini -etex` prints
  (`crates/retex-cli/tests/pdftex_identity.rs`). The other primitives followed in phase 3. Open: the identity in a
  dumped format, and runs without `-ini` (phase 4); e-TeX's `*` prefix
  (e-TeX's extensions are always on).

### 2. 8-bit input and printing

- A byte input path: no UTF-8 decoding, catcodes and codes 0 to 255, TCX
  printability with TeX Live's default `cp227.tcx`, `^^` notation as
  `tex.web` prints it.
- Test: `\showlists` and the log of documents with 8-bit text, LaTeX's
  `utf8.def` and `inputenc` with `latin1`.
- Done in November 2026, for IniTeX: in the pdfTeX identity a line is
  read as bytes, one character per byte (a UTF-8 `é` is the two
  characters `^^c3^^a9`), without UTF-8 errors and without LuaTeX's
  `^^^^` notation; strings hold one byte per character
  (`utf8x::set_bytes`), so `\pdfliteral`, `\pdfescapehex` and
  `\pdfmdfivesum` see the bytes. `\char`, `\chardef`, the arguments of
  `\catcode` and the other code tables, and the values of `\lccode` and
  `\uccode` are 0 to 255, `\mathcode` 0 to `"8000`, `\mathchar` and
  `\mathchardef` 0 to `"7FFF`, with pdfTeX's messages ("Bad character
  code (300)", "A character number must be between 0 and 255");
  `\endlinechar` and `\escapechar` outside 0 to 255 are inactive.
  Printing follows `tex.web`: observed with `pdftex -ini -etex`, which
  reads no TCX file in IniTeX, bytes 32 to 126 print as themselves and
  the others in `^^` notation (`^^I`, `^^?`, `^^e9`), on the terminal,
  in the log, in `\write` files and in error contexts, where each
  character of `^^e9` takes a column, and `\message` measures its text
  as printed (twenty `^^e9` at the start of a line begin a new line,
  nineteen do not). `cp227.tcx` (`-translate-file=cp227.tcx`) makes 128
  to 255 printable, and `-8bit` every byte; retex has `-8bit`. Lines
  end at LF, CR or CR LF, as in pdfTeX. Some lines of the log are
  pdfTeX's too: ``\openout1 = `name'.``, the " )" that `\end` prints for
  files still open, the PDF statistics, the special that "Non-PDF special
  ignored!" shows, and "Missing $ inserted" for `\mathchar` outside math.
  Probes of every byte, as ISO-8859-1 and UTF-8 files, give the log
  `pdftex -ini -etex` writes (`crates/retex-cli/tests/pdftex_identity.rs`).
  Open: `-translate-file` (TCX files and their remapping of codes);
  `\showlists` and math in IniTeX, where retex keeps LuaTeX's nodes and
  math errors; `inputenc` and `utf8.def`, which need the format of
  phase 4.

### 3. pdfTeX's primitives

- Dump pdfTeX's primitive list from `pdftex -ini` into the table as a
  group of its own, with the names pdfTeX prints. The list is done
  (`tools/dump-pdftex-primitives.py`, `crates/retex-engine/data/pdftex-primitives.txt`):
  535 primitives in pdfTeX 1.40.28, of which 392 exist in retex under the
  same name, 86 have a LuaTeX counterpart under another name (as
  `luatex85.sty` defines them, `\pdfannot` as `\pdfextension annot`), and
  57 are new (`pdftex-primitives-retex.txt`).
- Map each onto the existing LuaTeX implementation, and add the new ones
  (`\pdfstrcmp`, `\pdfmatch`, `\pdfprimitive`, `\pdfmapline` that reaches
  the PDF writer).
- Test: `pdftex.def`, `hyperref`, `graphicx` and `xcolor` documents;
  `\meaning` of each primitive.
- Done in November 2026: `\pdfstrcmp`, `\pdfescapestring`,
  `\pdfescapename`, `\pdfescapehex`, `\pdfunescapehex`, `\pdfmdfivesum`
  (of a string or a `file`), `\pdffilesize`, `\pdffilemoddate`,
  `\pdfcreationdate` and `\pdfshellescape`, with what `pdftex -ini`
  prints for a probe of each. The primitives LuaTeX writes as
  `\pdfextension`, `\pdfvariable` or `\pdffeedback` with a keyword (54,
  `\pdfannot`, `\pdfcompresslevel`) have the command of LuaTeX's primitive
  and a modifier above `ALIAS_BASE` that names the keyword: where LuaTeX's
  primitive is handled, the keyword goes back to be read, and `\meaning`
  prints pdfTeX's name. `\pdflastobj`, `\pdflastannot`, `\pdflastlink`
  and `\pdfretval` are integers, as in pdfTeX.
- Done in November 2026, second part: 530 of the 535 primitives are
  defined, with what `pdftex -ini -etex` prints for a probe of each.
  - `\pdfmatch` and `\pdflastmatch`, with a matcher of POSIX extended
    regular expressions over bytes (`crates/retex-engine/src/ere.rs`):
    the leftmost-longest match, the subexpressions of its first path by
    priority (as `pdftex` reports them, which is not POSIX's rule of the
    longest subexpressions), GNU's escapes and back references, and
    pdfTeX's warning for an invalid pattern.
  - `\ifpdfabsnum`, `\ifpdfabsdim` and `\ifpdfprimitive` (LuaTeX's
    conditionals under pdfTeX's names); `\pdfprimitive` and
    `\ifpdfprimitive` look names up among pdfTeX's primitives.
    `\pdfelapsedtime`, `\pdfresettimer`, `\pdffiledump`,
    `\pdfximagebbox` and `\pdflastximagecolordepth`.
  - The PDF output switches as parameters, with pdfTeX's IniTeX values
    for them and for the other PDF parameters (`\pdfdecimaldigits` 3,
    `\pdfminorversion` 4, `\pdfhorigin` 1in, `\pdfpxdimen` 1bp).
    `\pdfomitinfodict`, `\pdfinfoomitdate`, `\pdfsuppressptexinfo` and
    `\pdftrailerid` (the MD5 of its texts, as pdfTeX writes the `/ID`)
    reach the PDF writer, `\pdfrunninglinkon` and `\pdfrunninglinkoff`
    are LuaTeX's link state.
  - The spacing codes (`\knbscode` ...) with `\pdfadjustinterwordglue`,
    `\pdfprependkern` and `\pdfappendkern`; the line metrics with
    `\pdfignoreddimen`, which is also the `\prevdepth` that suppresses
    interline glue; `\tracingstacklevels`.
  - Stored without effect: `\pdfsuppresswarningdupdest`,
    `\pdfsuppresswarningdupmap`, `\pdfsuppresswarningpagegroup`,
    `\pdfptexuseunderscore`, `\pdftracingfonts`, `\pdfomitcharset`
    (the writer writes no `/CharSet`), `\pdfnobuiltintounicode`.
    `\pdffakespace`, `\pdfinterwordspaceon` and `\pdfinterwordspaceoff`
    are whatsits without fake spaces in the PDF, and without pdfTeX's
    error in DVI mode.
  - The codes of a space after a ligature are those of its last
    character, since ligatures are made after the list is built.
  - Open: e-TeX's TeX--XeT (`\TeXXeTstate`, `\beginL`, `\endL`,
    `\beginR`, `\endR`), which needs the reversal of right-to-left
    segments in packing, line breaking and shipping out, as `etex.ch`
    describes it; LuaTeX's direction nodes are a different model.

### 4. The pdflatex format and hyphenation

Status (November 2026): `retex --compat=pdflatex -ini -etex
pdflatex.ini` dumps the format without errors, and `--compat=pdflatex`
without `-ini` builds it in the cache and typesets with it. Measured
against `pdftex -ini -etex pdflatex.ini`: an empty format has the same
number of multiletter control sequences (550 and 551), but pdflatex's
has 507 more in retex (29495 against 28988), names that enter the hash
while `latex.ltx` loads (*to find*). On `tests/pdftex/`
(`cargo xtask oracle --reference pdflatex`): 11 of 11 with pdflatex's
exit status and fonts; rasters differ by 19 to 48463 pixels, the most
in `hyphenation-8bit` and `microtype` (font expansion, phase 6). Next:
the hash difference, then the line breaks of the 8-bit hyphenation
document.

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
- Done in November 2026: map lines and map files given by the document
  change the font map the PDF writer reads (`FontMap` in
  `crates/retex-font/src/fontmap.rs`, kept by the engine in `PdfState`),
  with the `+`, `=` and `-` prefixes, the rule that a font's entry is
  fixed once the font is first shipped out, and a map file without
  prefix before the first font replacing `pdftex.map`. The warnings
  (duplicates, refused replacements, invalid lines, fonts that are not
  embedded) are worded as lualatex's, which is observed; the descriptor
  of a font that is not embedded comes from its TFM metrics. Test:
  `tests/gate/fonts-graphics/fonts-maplines.tex`. Open: a missing font
  file falls back to the font's PK bitmaps where lualatex stops with a
  fatal error.

- Done in November 2026: pdfTeX's text positioning, from probes of
  plain pdftex (a glyph, a kern of every size, a glyph; at many font
  sizes and line offsets). pdfTeX keeps the text cursor in whole sp. A
  font's size is taken as `N` sp, the TeX size plus the difference to
  the 4-decimal `Tf` size truncated towards zero, and a `TJ` unit is
  `N/1000` sp. A glyph moves the cursor by its TeX width plus the
  difference to its `/Widths` width truncated towards zero. Before a
  glyph, the adjustment is the distance to it in units, rounded, and
  what is left is truncated towards zero. Lines start with a `Td` by the
  move from the cursor at the previous line's start, rounded
  (`PdftexPen` in `crates/retex-pdf/src/content.rs`). With TeX82's
  character runs (a brace or any non-character command ends a run of
  ligatures and kerns: `{F}ormation`), an arXiv paper in Times
  (0807.4825v1) goes from 12 differing pages to none, and 5 of a sample
  of 17 corpus documents are identical to pdflatex's. Expanded lines
  (a `Tm` with the scale) use the same cursor with a unit of `N` times
  the scale; an expanded glyph moves it by its expanded TeX width plus
  the difference of its unexpanded widths rounded (70 of 74 probed
  letters, Times and Latin Modern at 0.98 and 1.02). pdfTeX does not
  expand font kerns. Open: the operators are
  written on separate lines where pdfTeX writes them on one; the
  `/Widths` of unused codes are 0 where pdfTeX writes them; the font
  descriptors of fonts copied from included PDFs.

### 6. Font expansion

- pdfTeX's model: expanded font copies, `\efcode`, and its interaction
  with line breaking.
- Test: microtype documents with expansion, against pdflatex's line
  breaks.
- Done in November 2026 (observed with sweeps of line widths and
  paragraph traces against plain pdftex): glue set ratios in double
  precision (LuaTeX keeps a float); font kerns count in a line's font
  stretch, also those in the text of an unbroken discretionary, but only
  between two characters of TeX82's list, where hyphenation puts the
  character before a kern into the discretionary; when expansion can
  take up a whole shortfall, the line breaker leaves half a step of the
  font stretch to the glue. Test: `crates/retex-cli/tests/pdftex/`.
  With these, random paragraphs in Latin Modern and Times break and
  expand as pdftex's.
- Open, in order of their effect on the corpus (a triage of the 154
  documents of the November sweep that differ from pdflatex):
  - TeX82 rebuilds a word it hyphenates in its second pass with the
    character after it (`hyf_bchar`, §903) and a punctuation character
    before it (`hu[0]`) as neighbours, so a brace no longer separates
    them: `{Snyder},` gets the `r`-`,` kern. Done for kerns, within the word
    and at both ends (`pdftex_rekern_hyphenated` in `linebreak.rs`; 2 of
    8 corpus documents with such differences became identical); open for
    ligatures across a brace and for kerns at hyphenation points.
  - Which words TeX82 hyphenates at all: only after glue, and not a word
    followed by a box, a rule, math or a discretionary (§896–§899:
    `word\footnote`, compound words with a hyphen), where LuaTeX
    hyphenates them.
  - `TJ` adjustments 1 unit off in unexpanded text (about 8 documents),
    and pdfTeX's pen in expanded lines: per glyph it gains fractions of
    a sp on TeX's positions (`e` at 0.98: 34.97sp, `i`: 17.97sp, `b`:
    -10.7sp, against 36, 18 and -35 in our model), so it is not kept in
    whole sp there.
  - TeX82 applies kerns and ligatures in one pass: in Times, `f`-`f`
    gets its kern before `fi` forms (`Shef 25 (fi)elds`). Done: in pdfTeX
    mode the kern before a ligature is looked up with its first character
    (`tex82_right_char` in `nodeproc.rs`).
  - With step 2 and an `\efcode`, one factor rounds differently (1.008
    against 1.01).
  - Log: no `autoexpand not supported` warning in pdfTeX; box displays
    show the expansion (`\f (-20)`); characters in `\nullfont` are not
    in the list; the first pass's display shows no hyphenation points.

### 7. Log compatibility and the default mode

- The `--compat=pdflatex` log as pdflatex writes it, for tools that read
  it.
- In the default mode, a document that fails in LuaTeX mode with a
  pdfTeX cause (`inputenc` with an 8-bit encoding, `xypdf`, an undefined
  `\pdf...` primitive) gets a diagnostic that names `--compat=pdflatex`.
  For undefined primitives this is done: the diagnostic says the command
  is a pdfTeX primitive and names its LuaTeX counterpart when there is
  one. Phase 8 replaces the advice with a choice retex makes itself.

### 8. Choosing the identity automatically

In the default mode (no `--compat`), retex chooses the identity a
document is written for, and runs it in that mode, or runs it again in
that mode after a failure. An identity is an engine and a format
(LuaTeX with LaTeX today, pdfTeX with LaTeX after this note), so the
same mechanism later covers XeTeX, other formats (plain TeX, ConTeXt,
Texinfo) and a distribution's conventions (MiKTeX's file names and
shell escape options). With `--compat`, the identity is the one given,
and nothing is detected.

- **Static signals**, read before the first pass from the main file and
  the files it inputs (a scan of the sources, without typesetting):
  - Explicit requests: a `% !TEX program = pdflatex` line (the editors'
    convention, also `% !TEX TS-program`), arXiv's `00README.json`
    (`"compiler"`), a `latexmkrc` with `$pdf_mode = 1`.
  - pdfTeX: `\usepackage[latin1]{inputenc}` and the other 8-bit
    encodings, `\UseRawInputEncoding`, bytes that are not UTF-8,
    `\xyoption{pdf}`, the document's own use of a pdfTeX primitive that
    LuaTeX lacks (from `pdftex-primitives-retex.txt`), `\pdfoutput=1` in
    the first lines (arXiv's convention for pdflatex).
  - LuaTeX: `\directlua`, `luacode`, `luatexja`; `fontspec` and
    `unicode-math` (LuaTeX or XeTeX).
  - Later: XeTeX (`xeCJK`, `\XeTeX...` primitives), ConTeXt (`\starttext`,
    `\setupbodyfont`), plain TeX (no `\documentclass`, `\bye`).

  An explicit request decides; otherwise the implicit signals are
  weighed, and a document with signals for two identities (`fontspec`
  and `latin1`) stays in LuaTeX mode with a note naming both.
- **Dynamic choice.** A pass in LuaTeX mode that stops at an error
  characteristic of another identity (inputenc's "not designed for xetex
  or luatex", xypdf's "pdfTeX version 1.40.0 or higher is needed",
  invalid UTF-8 in the document, an undefined pdfTeX primitive) makes
  retex run the build again once in pdfTeX mode. When both fail, retex
  reports the run that went further and names the other.
- **Remembered.** The choice is kept with the document's auxiliary files
  (`.retex/`), so later builds start in that identity, and the scan runs
  again when the signals' files change.
- **Visible.** The summary line names the identity when it is not
  LuaTeX's, with its reason (`as pdflatex: \usepackage[latin1]{inputenc},
  main.tex:3`); `--verbose` lists the signals, and the JSON output has the
  identity and the signals. The language server and the browser editor
  use the same detection.
- **Test.** Each signal has a unit test; the documents of `tests/pdftex/`
  that carry a signal are detected as pdflatex documents, and the gate's
  documents as lualatex ones. On the corpus, the share of entries for
  which the chosen identity is one that compiles the document measures
  the detection.

The detection is a pure function of the sources (identity, confidence,
reasons) so that a new identity adds its signals and its mode without
changing the driver.

Status (November 2026, after 2.0.0-beta.1): the static signals choose
the pdfTeX identity in the default mode (`identity::choose`), shown in
the summary line and the JSON `finished` record (`engine`,
`engine_reason`). The pdfTeX primitives that LuaTeX has under another
name count as well, since lualatex's format defines none of them, and a
line that tests for the engine or a command (`\ifx`, `\ifdefined`,
`\ifpdf`) is no signal. On the 749 unpacked corpus entries, the gate's
documents and every entry lualatex cannot compile because of an 8-bit
`inputenc` are detected as expected; 116 entries that lualatex compiles
are chosen as pdflatex documents, 45 of them from arXiv's
`00README.json`. The dynamic rerun covers an undefined pdfTeX primitive
and xypdf's error, for documents without LuaTeX or XeTeX signals and
without an explicit request; the choice is kept in `.retex/<job>/identity`
and used while the sources have no such signal. Invalid UTF-8 is not a
reason for it: LaTeX reads UTF-8 by default under pdfTeX too. Still to
do: reporting the run that went further when both fail, a note for
documents with signals of two engines, and the language server and
browser editor.

### 9. Release

- The mode ships as experimental once the phase 0 corpus compiles with
  the same pixels as pdflatex for most of its entries, and the gate has
  pdflatex documents. Automatic choice (phase 8) follows the mode by one
  release, so that the mode is tested on its own first.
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
  fonts and `xeCJK`). A XeTeX identity is outside this note, but phase 8
  is meant to take it as another identity.
