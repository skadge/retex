# Changelog

## Unreleased

* ODP: in LibreOffice 26.8, the text after a formula, an arrow or a tab in a
  list item is at TeX's place. The tab stops were measured from another
  position than in LibreOffice 24.2 (#128).
* Features added with luaotfload's `fonts.handlers.otf.addfeature` (#131):
  * `prepend` and `position` put them among the font's own substitutions,
    for example before its ligatures.
  * A `dataset` gives a feature several steps, and `data` can be a function
    of the font's data. The functions `valid` and `initialize` are called.
    A feature whose `valid` returned false was applied.
  * `features` limits them to scripts and languages, and `nocheck` applies
    them to characters that the font lacks.
  * In the rules of a `chainsubstitution`, `0` deletes a glyph and `false`
    keeps it. `0` did nothing, and `false` deleted the glyph when the rule had
    a single lookup.
  * The functions of a feature see luaotfload's own lookups and the steps
    added before in `resources.sequences`, so that a `position` computed from
    that list is right.
* `\index{entry|word}` for `\index{entry!word}`: the error is at the `\index`
  in the document, and says what to write. It was at the generated index and
  advised to change the order of the packages (#132).
* `LUAINPUTS` is read from the project's `latexmkrc`, as `TEXINPUTS` is: Lua
  files in a folder of the project are found.
* A glyph that a substitution deletes before a possible hyphenation does not
  come back when the line is broken there.
* The glyph `descriptions` of a font's data in Lua have the glyphs' names.
* The bundle `core` (retex-data 2026.4.0) leaves out the two fonts of
  `pdftex` for its fake spaces, which retex does not read; one of them has no
  published source. Its manifest records the six files of `hyphen-base` that
  state no terms as public domain, on the answer of TeX Live's maintainer.
  The packages and their revisions are those of 2026.3.0.
* `retex bundle --locked` and `--relock` keep the licence files and the sources
  of a package whose locked revision TeX Live no longer has. They were left out
  without a warning.

## 2.15.1 (2026-12-30)

This release adds an option that writes the messages of a build to a file, and
corrects the export of slides and the callbacks of fonts and paragraphs.

Highlights since 2.15.0:

* `--log-file=FILE` writes every message of a build in full to a file (#129).
* Slides exported to ODP and PPTX have the right labels in their lists, the
  colours of their tables, and the accented letters of their figures (#128).
* A kern that `luaotfload.patch_font` changes has the new value, and the
  callbacks `new_graf` and `wrapup_run` are called (#125).
* The notes of an EPUB are numbered from 1 in each chapter (TeXCraft #274).

Changes in detail:

* `--log-file=FILE` also writes every message of a build in full to a file,
  while the terminal keeps its short list (#129).
* ODP and PPTX (#128):
  * Lists of the same depth in one text box keep their own labels. The items of
    an enumeration after an itemization were bulleted, and the other way round.
  * Tables have the row and cell colours of colortbl, and rows as high as
    TeX's, also those with empty cells.
  * A `quote` no longer starts with a dot.
  * In ODP, text after a tab in an indented paragraph, such as the code of a
    listing with line numbers, is at TeX's place, and a line that is a paragraph
    of its own is neither justified nor broken.
* SVG, ODP, PPTX and the other formats that convert pages: accented letters of
  included PDF figures are no longer missing or replaced by others (fonts with
  the encodings `WinAnsiEncoding` and `MacRomanEncoding`, or with an encoding
  of their own in CFF format, and accented characters composed of two glyphs)
  (#128).
* EPUB, and HTML split into pages: in a document with end notes, the numbers
  of the notes start again at 1 in each chapter (on each page), where the
  notes are. They ran through the whole document (TeXCraft #274).
* `luaotfload.patch_font`: a kern of the font that a callback changes or
  removes has the new value, in text with `mode=base` and in formulas. The
  font's own kern was subtracted from it (#125).
* The callbacks `wrapup_run` (at the end of the run, after the output and the
  log are closed) and `new_graf` (at the start of a paragraph, which it can
  indent or not) are called. Registering `glyph_stream_provider`, which retex
  never calls, gives a warning in the log (#125).
* The manual says where the files that a document opens with `\openout` are
  written (#130).

## 2.15.0 (2026-12-29)

This release corrects tables in right-to-left documents and the layout of
presentations exported to ODP and PPTX.

Highlights since 2.14.6:

* Tables in Arabic, Hebrew and Persian documents have their columns and the
  text of their cells in the right order (#127).
* Slides exported to ODP and PPTX keep TeX's lines, and formulas, code
  listings and tables are at their places (#126).
* `TEXFONTS` is read from a project's `latexmkrc`.

Changes in detail:

* Tables in right-to-left documents (Arabic, Hebrew, Persian): with babel's
  `layout=tabular` the first column is on the right, and the text of cells is
  no longer mirrored. The rows and cells of `\halign` and `\valign` have the
  direction LuaTeX gives them, and so has `\vcenter` (#127).
* ODP and PPTX (#126):
  * Frames that a package typesets in `\AtBeginDocument` (a title page, an
    outline) are slides of their own. They were merged into one.
  * Text after a formula that is a picture, such as `$\Rightarrow$`, is at
    TeX's place, also where the formula starts the line, and its line is no
    longer moved up.
  * Lines that are slightly wider in LibreOffice than in TeX are not broken
    again.
  * The lines of listings with a comment far to the right are no longer lost,
    and listings have the column width that TeX gives them.
  * The cells of tables with `p`, `m` or `b` columns are at their places.
* A project's `latexmkrc` also sets `TEXFONTS`, the search path of the font
  files, with `ensure_path('TEXFONTS', './fonts//');` or an assignment to
  `$ENV{'TEXFONTS'}`.
* The crates retex depends on are updated. An SVG image with the blend mode
  `plus-lighter`, which PDF does not have, gets a warning.

## 2.14.6 (2026-12-29)

This release makes the formulas of the word processor exports editable,
counts bad boxes apart from the warnings, and corrects font features that
retex ignored.

Highlights since 2.14.5:

* ODT and DOCX: formulas can be edited in the word processor.
* Overfull and underfull boxes are reported as bad boxes, apart from the
  warnings (#124).
* Errors, warnings and hints have a category in the JSON records and in the
  Rust and Python libraries.
* fontspec's `Opacity` and the callback `luaotfload.patch_font` have an
  effect (#125).
* Vertical Japanese punctuation can be searched and copied from the PDF.

Changes in detail:

* ODT and DOCX: formulas can be edited, as objects of LibreOffice's formula
  editor and as Word's equations. In LibreOffice they look as TeX set them
  until they are edited. A formula with a part that retex does not convert
  (`\underbrace`, `\boxed`) stays a picture, and retex reports how many there
  are and on which pages. `--formulas=pictures` makes all formulas pictures
  as before (skadge/texcraft#265).
* Overfull and underfull lines and pages are reported as `bad box`, and
  counted apart from the warnings in the last line ("with 1 warning and 5 bad
  boxes"). The `finished` record of `--message-format=json` has their number
  as `bad_boxes`; its `warnings` include them as before (#124).
* Errors, warnings and hints have a category, for programs that group them:
  `layout` (bad boxes), `references`, `citations`, `files`, `fonts`,
  `commands`, `structure`, `packages`, `typography`, `accessibility` or
  `print`. It is `retex::Diagnostic::category` in Rust, `category` in Python
  and in the records of `--message-format=json`, and is empty when retex does
  not know. A Rust program that builds a `Diagnostic` with a struct literal
  has to add the field.
* The opacity of a font, fontspec's `Opacity=0.5` and `Color=FF000080`, is
  written to the PDF. It was ignored (#125).
* Lua: the callbacks `luaotfload.patch_font` and `patch_font_unsafe` are
  called, and what they change in the font's table is used: widths, kerns,
  ligatures, italic corrections, `tounicode` and the MATH constants (#125).
* Glyphs without a name that tells their character are extracted as the
  characters they replace or are replaced by, such as the punctuation of
  Harano Aji in vertical text with luatexja, or IPAex's vertical forms.
* Hints: `inputenc` and `fontenc` in a test for the engine (`\ifluatex`,
  `\ifPDFTeX`, `\ifdefined\directlua`...) are no longer reported as not
  needed. The document may load them for pdflatex only (#122).
* Hints: the content of a verbatim environment is skipped when a space comes
  before the environment's name (`\begin {lstlisting}`), as in the language
  server's list of labels and references (#123).
* Engine detection: a pdfTeX command shown in such an environment
  (`\begin {verbatim}`), or in one that starts after another environment on
  the same line, no longer makes retex typeset the document as pdflatex.
* Search paths: an element that starts with `//` is read as one that starts
  with `/`, as kpathsea does. retex searched the whole disk before
  typesetting when `TEXMFCNF` named a TeX Live whose `kpsewhich` was not the
  one on `PATH`, or when there was none.
* A long list of errors or warnings ends with "--verbose shows them all"
  instead of "all in main.log": the log has TeX's messages for them
  (`Underfull \vbox`), and those of BibTeX are in the `.blg` file (#124).

## 2.14.5 (2026-12-29)

This release corrects the notes and the references of the exports, and the
positions of words with some OpenType ligatures.

Highlights since 2.14.4:

* ODT, DOCX, EPUB, HTML and Markdown: end notes, margin notes and
  memoir's footnotes are notes; in ODT and DOCX, cross-references are fields.
* A project's `latexmkrc` also sets the search paths of the bibliography.
* OpenType ligatures between two hyphenation points are kept (#121).
* `--quiet` shows only errors.

Changes in detail:

* ODT and DOCX: cross-references are fields, which the word processor
  computes again when the document changes: `\pageref`, and `\ref` to a
  footnote, to an item of a list that is in no other, and to the number of
  a heading, a caption, an equation or a theorem. The commands of hyperref
  and cleveref that print these numbers have the same fields. References to
  numbers that the text does not show in this form (a chapter's `1` under
  the heading "Chapter 1", a subfigure's `1a`) are links as before.
* EPUB, Markdown and the simple layout of HTML: references to pages are links
  without the page's number, which has no meaning in a text without pages.
  "See p. 12 et seq." is "See here", and "note 3, p. 12" is "note 3". The
  words are known in English, French, German, Spanish and Italian; in other
  languages and sentences the number stays. `--page-references=keep` keeps
  all of them, `replace` also replaces them in the accurate layout of HTML
  (in the library `WebOptions::page_references`, in Python
  `page_references=`).
* `\retexoutput` is the extension of the output file (`epub`, `odt`, ...)
  in the formats converted from the PDF, for documents with a wording of
  their own for one of them (command line only).
* ODT, DOCX, EPUB, HTML and Markdown: the label of a display of LaTeX's own
  (`equation` without amsmath) is kept, so that references to it are links
  or fields. A label before the text of a caption
  (`\caption{\label{...}...}`) no longer ends its paragraph, and one
  before the text of an item or a theorem is in this text and not at the
  end of the previous paragraph.
* ODT and DOCX: the notes of endnotes (`\endnote`), memoir and pagenote
  (`\pagenote`) are end notes; they were raised numbers, and their texts
  paragraphs under a heading. The printed list is left out.
* ODT, DOCX, EPUB, HTML and Markdown: the notes of `\marginpar`, marginnote,
  sidenotes, marginalia and parnotes are footnotes, numbered in one series
  with the others; they were paragraphs after the one they are in. In EPUB,
  HTML and Markdown end notes are in this series too.
* The same formats: memoir's footnotes are notes; they were raised numbers
  and paragraphs, as were those of other classes that set a raised number
  of their own in the note.
* A project's `latexmkrc` also sets the search paths of the bibliography:
  `ensure_path('BIBINPUTS', './bib//');` finds databases, and `BSTINPUTS`
  styles, with BibTeX and biber. For these two and `TEXINPUTS`, assignments
  such as `$ENV{'TEXINPUTS'} = './style//:' . $ENV{'TEXINPUTS'};` are read
  too. A line that sets one of them in another way gets a warning; it was
  left out without a message.
* `--quiet` shows only errors, as documented. The warnings about the TeX
  Live used, the notes of a build (the commands of a `latexmkrc`, auxiliary
  files that do not converge) and the messages about formats, downloads and
  fonts were still shown. Packages that are missing are listed only when the
  build fails.
* OpenType fonts: a ligature between two hyphenation points is kept when the
  font has a kern after it. EB Garamond Italic's `ffi` in "efficient" was
  set as `f` and `fi`, and the other words of the line were moved. The
  break before or after such a ligature no longer adds a kern that LuaTeX
  does not have (#121).

## 2.14.4 (2026-12-28)

* A document whose last build ended without errors is not built again
  while the files it read, the options and the versions of retex and TeX
  Live are unchanged: retex shows the messages of that build and says that
  the PDF is up to date. `--force` builds in any case, for a document that
  depends on the date or on files that other programs read. The `finished`
  record of `--message-format=json` then has `"up_to_date":true`.
  `--compat`, `--watch`, `--no-aux-dir`, the PDF/X formats, the library and
  the workers build as before.
* `cargo binstall retex` installs the binary of the release without
  compiling (!2, contributed by 777shuang).
* The bundle `core` (retex-data 2026.3.0, with `--features bundled`) has
  129 packages, 47 more: KOMA-Script, beamer and those that documents ask
  for most often, such as caption, natbib, mathtools, float, setspace,
  multirow, colortbl, algorithms and todonotes. The archive has 10.27 MB.
* Library and workers: the PDF of a pass that is not the last
  (`Progress::Draft`) is left out if the next pass has begun to replace it.
  On a busy machine it could be incomplete.
* Exports (ODT, DOCX, EPUB, HTML, Markdown):
  - a footnote split between pages or columns is one note; its rest was in
    the middle of the text;
  - a compound word whose line ends after its hyphen (`Royaume-Uni`) no
    longer has a space in it, nor has a word at a `\slash` or an
    `\allowbreak`;
  - ODT and DOCX: the spaces around words in italics, bold, small capitals
    or typewriter text are outside their style;
  - small capitals of variable fonts, and of fonts that are not installed
    (fontspec's `Path=`), are kept, and these fonts are embedded as the
    installed ones are; the bold of a variable font is bold.

## 2.14.3 (2026-12-27)

* Documents in Japanese (luatexja) and others that read luaotfload's font
  tables from Lua build faster: 12 s against 17 s for the manual of
  luatexja-ruby, 13 s against 15 s for the documented source of ltjsclasses.
  The tables that luaotfload shares between the sizes of a font file are
  built once, and the font file is no longer read for each of them.
* Linux: a build that needs much memory no longer loses time when the
  machine's free memory is fragmented (up to a third of the time of a large
  document).
* Font tables with malformed values are read as in LuaTeX instead of
  raising an error (#116): in most fields a value that is no number, a
  numeric string included, counts as absent; kerns are converted as Lua
  does; invalid entries of `ligatures`, `mathkern` and the variants are
  skipped or end the list. LuaTeX's warnings about them are written.
* `tex.getmath` gives a `glue_spec` node for a spacing parameter, where it
  gave five numbers, and `tex.setmath` takes the first of four arguments as
  the prefix, whatever it is. These functions and `tex.isattribute`,
  `tex.iscount`, ... check their arguments and report errors as LuaTeX
  does (#116).

## 2.14.2 (2026-12-27)

* `--message-format=json` writes its records with `--compat=lualatex` and
  `--compat=pdflatex` too (#120). The build is then that of the default
  mode under the engine named, so an image that cannot be read is reported
  and the PDF is written; without records, `--compat=lualatex` stops there,
  as lualatex does.

## 2.14.1 (2026-12-27)

* Bibliographies with biblatex 3.19 (biber): different authors have
  different name hashes. They all had the same one, so `authoryear-comp`
  printed `\parencite{knuth,lamport}` as "(Knuth 1997, 1994)". The `.bbl`
  file is also in the format this biblatex reads, where the entries were
  written twice.
* Text in the PDF: old-style digits and small capitals that a font names
  as Adobe's expert fonts do (`zerooldstyle`, `Asmall`; the Computer Modern
  Unicode fonts) are copied and searched as digits and letters, as with
  lualatex (#119).
* Manual: the timings were measured again, with retex 2.14.0 on a machine
  with 24 cores and with papers from arXiv.

## 2.14.0 (2026-12-26)

Pages closer to lualatex's, and the Lua libraries and font features that
LuaLaTeX packages use.

Highlights since 2.13.0:

* 646 of the 647 documents of the test corpus written for lualatex are
  identical to lualatex's on every page (640 before). The other one differs
  on one page of 619, in a figure whose colour is not defined.
* The Lua libraries `pdfe`, `img`, `pdfscanner` and `zip`, and the functions
  of lualibs: newpax, rpgicons, show-pdf-tags and odsfile work.
* Font features defined in Lua, with which luatexko works, vertical writing
  included.
* Arabic text in `mode=node` is joined and its marks placed as in lualatex.
* The brace of `\underbrace` below a narrow formula is centred with
  Concrete Math (#118).
* Fonts requested by family name are more often those of luaotfload.

The changes in detail:

* PDF: a cropped page of a PDF file included with a scale is placed where
  LuaTeX places it; its translation could be 0.001 bp off, its scale one
  millionth.
* `\letterspacefont` (microtype's letterspacing of TFM fonts): characters
  have LuaTeX's widths and positions, which could be one scaled point off.
* Font expansion (microtype): the kerns of an expanded line count without
  their expansion in the natural width of a new box around the line
  (`\hbox{\unhbox...}`, as algpseudocodex does), and the kerns inside
  discretionaries expand too, as in LuaTeX.
* `\tagcode` takes away a character's ligatures and kerns (-1), its larger
  characters (-2) or its extensible recipe (-4), as in LuaTeX and pdfTeX.
  microtype uses it for `\DisableLigatures[...]` and `no ligatures={...}`
  with Type 1 fonts, which had no effect.
* Boxes show a font made with `\copyfont` by its own name.
* Lua: the functions of lualibs that retex does not have itself (`dir`,
  `gzip`, `inspect`, `utilities.templates`, ...) come from the installed
  lualibs, which is loaded when one of them is first used.
* Lua: the `pdfe` library, which reads PDF files (newpax, rpgicons), and the
  `img` library, which includes images (luapstricks, luahttp, rpgicons).
  Images with a `transform` are not supported.
* Lua: `pdfscanner.scan` (show-pdf-tags), `kpse.lookup` (markdown, l3build),
  the `zip` library (odsfile) and `fontloader.open` for OpenType fonts
  (texnegar), whose table has the glyphs and dimensions of the font, without
  its features and kerns.
* `\directlua name {...}` and `\latelua name {...}` give the chunk its name in
  Lua's messages (spelling), and errors in `\latelua` name it.
* Lua: setting a field that a node does not have is an error, as in LuaTeX;
  `node.dimensions` with a glue set works in single precision; the node after
  an insert or a mark that left its line keeps its `prev`; shaped glyphs lose
  the character bit of their subtype.
* luaotfload: monospaced fonts have an extra space in `mode=harf`, and `kpse:`
  requests find a font whose name differs in case.
* luaotfload: a font asked for by its full name with a style
  (`EB Garamond 12 Italic/I`) is the font of that name; text in the joining
  scripts gets the `tlig` replacements, and keeps the characters missing from
  the font before `.notdef`; in `mode=harf`, `script=arab` applies to the Latin
  letters too.
* luaotfload: Arabic text in `mode=node` is joined and its marks placed as in
  lualatex in left-to-right text and in `\hbox dir TRT`; the shadda comes
  before the vowels; in `mode=harf` a character missing from the font stands
  before `.notdef`, so that TeX reports it.
* The stretched glue of a `\valign`'s entries has a whole ratio, as in LuaTeX
  (fancyvrb's visible tab).
* Files are written in blocks of 4096 bytes, as LuaTeX writes them, which a
  program run while a file is still open can notice (an index made from
  `\write18` before the end of the document).
* luaotfload: font features defined in Lua
  (`fonts.constructors.features.otf.register`), `protrusion=default` and
  `expansion=default`, and `nodes.simple_font_handler`. luatexko works with
  them, vertical writing included.
* luaotfload: a `mode=harf` font asked for without a script is shaped by
  HarfBuzz's default rules, and a space takes the width of the glyph that a
  feature puts there (Noto Serif CJK next to old Hangul).
* Lua: `font.define` reads `left_protruding`, `right_protruding` and
  `expansion_factor`, which `font.getcopy` gives; a virtual character whose
  packet names the character itself has its glyph; the lengths of packets are
  rounded as in LuaTeX.
* A run of several hyphens after a glyph of another language (`\verb|a|---b`)
  gives no break.
* With `--compat`, an image file that is missing or that cannot be read stops
  the run, as in lualatex (pdfpages looped on a file of unknown length).
* The `mode` of a macro's token identifies the definition, and `token.new`
  makes a token of the macro from it.
* The brace of `\underbrace` below a narrow formula is centred with
  Concrete Math (#118). A glyph of a CFF font whose advance is 0 in the
  `hmtx` table now has the width of its outline's description, which can be
  negative, as in LuaTeX.
* An accent of an OpenType math font on a character of a text font
  (`\tilde{\mathbf{x}}` with unicode-math) is placed as LuaTeX places it. It
  was up to 0.16 em too far to the left with Libertinus Math.
* Lua: names may have bytes from 0x80 on, as in LuaTeX (luaquotes writes
  `{ “ = 0x22 }`).
* Fonts requested by family name: the slanted font of a family is its italic
  if it has no other (AlgolRevived, Punk Nova), and a bold italic that the
  family lacks is its regular font, as in luaotfload, where retex took the
  oblique (Latin Modern Roman Caps). A family of italics alone is found in every style (CMU Classical Serif),
  and `Theano Didot` is no longer the bold font.

## 2.13.0 (2026-12-26)

Two layouts for HTML and EPUB, with lighter pages, text formats closer to
the source, and faster builds.

Highlights since 2.12.1:

* `--layout=simple` or `accurate` for HTML and EPUB, and `--css` for a
  style sheet of one's own, also in the Rust and Python libraries. EPUB
  files now have the simple layout by default; `--layout=accurate` gives
  that of 2.12.1.
* HTML and EPUB pages with few classes, `em` and `strong`, and a style
  sheet without unused rules.
* Spaces, no-break spaces, headings and small capitals in the text formats
  (ODT, DOCX, HTML, EPUB, Markdown) come from TeX.
* Right-to-left text, Indic scripts, listings and coloured boxes are kept in
  the text formats.
* Builds take 8 to 12% less time on most of the sample documents.
* The WebAssembly module exports to HTML, EPUB, ODT and Markdown again
  (#117).

The changes in detail:

* HTML, EPUB: `--layout=simple` writes the structure of the document with a
  short style sheet, in the reader's fonts and sizes and without drop
  capitals; `--layout=accurate` keeps the document's fonts, sizes, spaces and
  colours. EPUB files now have the simple layout by default, HTML files the
  accurate one, as before. `--css=FILE` adds a style sheet. In the library,
  `to_html_with` and `to_epub_with` take these options; in Python,
  `to_html` and `to_epub` have the arguments `layout` and `css`.
* HTML, EPUB, ODT, DOCX: the rule above a framed listing in a float
  (minted's `frame=lines`) has its own height; it had the height of the
  listing, which left a gap above the code.
* HTML, EPUB, ODT, DOCX: a paragraph with a drop capital (lettrine) is as
  wide as the others. It had a margin on the right as wide as the letter.
* HTML, EPUB: lighter pages. The main text has no element of its own,
  emphasis is `em` and `strong`, classes have names (`heading-1`,
  `small-caps`) in place of numbers, and the style sheet has only the rules
  that the pages use. The chapters of an EPUB file start at `h1`.
* Builds take less time, with the same PDF files as before: 8 to 12% on
  most of the sample documents, and 44% on one with a large SVG drawing.
  * The conversion of an SVG file to PDF is kept in the cache, as decoded
    PNG files are, when it depends on the file alone (no text, no linked
    images). It was repeated in each pass.
  * The index of the installed fonts is read in a second thread while the
    format loads, with a fifth of the file system calls. This takes 60 ms
    off every run: "Hello World" builds in 0.12 s, from 0.18 s.
  * The input stack, macro arguments and definitions copy fewer tokens one
    by one (about 12% less time in the macro interpreter).
  * Variable fonts are instanced, and embedded fonts compressed, in
    several threads.
  * Shaping no longer searches coverage tables twice for glyphs that they
    lack.
* WebAssembly: the exports to HTML, EPUB, ODT, Markdown and the other
  formats that use retex's Lua support code no longer end with an internal
  error ("no pids on this platform") when the cache is empty (#117). The
  module's conformance test now makes such exports.
* EPUB: the paragraphs without an indent have none in reading systems
  whose own style sheet indents paragraphs (list items, table cells and
  centred lines were shifted).
* EPUB: the numbers of equations, also those of `align`, are at the right
  edge in reading systems without flexible boxes. They were on the line
  below, or followed the formula without a space.
* HTML, EPUB: the labels of lists other than `1.` and a disc (`(a)`, `[1]`,
  a dash, a picture) are text, or a picture, in the page. Several reading
  systems and browsers showed `1.` or a disc for them.
* Labels of several words that start with a number or a single letter
  (`\item[A longer term]`, `\item[2.12.1 (2026)]`, `1.1`) keep their text in
  every format. They became a number (`A.`, `2.`).
* A list in an item has its own kind of label where the item before has a
  list of another kind (a dash after `2.`), in every format.
* Text from right to left (Arabic, Hebrew) is converted to ODT, DOCX, HTML,
  EPUB and Markdown, in the order in which it is read, its paragraphs and
  words marked with their direction. It was left out without a message, and
  the words around it were joined.
* The text of Indic scripts (Devanagari, Bengali, Tamil) is that of the
  source in every format. Vowel signs were in the order of the glyphs, and
  some syllables were replaced with U+FFFD.
* Turned, mirrored and transparent text outside pictures (`\rotatebox`,
  `\reflectbox`, a `sidewaystable`) is kept as upright text in the text
  formats, with a message for what was turned. It was left out.
* The grounds of `\colorbox` and `\fcolorbox` and the colour of the latter's
  frame are kept in ODT, DOCX, HTML and EPUB. White text on a dark ground
  could not be read. A `\parbox` or a `minipage` in `\fbox` or `\colorbox` is
  a box of text.
* The titles of beamer's frames and its blocks have their background in the
  text formats, and a light title on a shaded bar is dark.
* The drawings in HTML and EPUB pages have their size as attributes: a
  reader that ignores the style sheet showed each rule as large as a page.
* A drawing of lines only before another drawing is no longer replaced with
  a frame around the latter in HTML and EPUB.
* `\part` is a heading in the text formats, in the outline and in the
  navigation of an EPUB, and it starts a file of the EPUB. Its title page
  was at the end of the chapter before.
* The table of contents typeset by TeX is left out of an EPUB also with
  microtype. Only its title and its first entry were.
* Listings of the listings package are blocks of code in the text formats:
  their lines have the indent and the number of the source, and their frame
  and background are those of a box of text. Each rule was a picture, and
  numbered lines were at the right edge.
* Blank lines and wide spaces in verbatim text are kept, and two
  listings after each other are two blocks.
* A picture environment, a `\frame` and the square at the end of a proof are
  one picture each in the text formats (their lines were a picture each, on
  lines of their own).
* The symbols of TeX's fonts of mathematics and of pifont are the right
  characters in the text formats and in the texts of the pictures of
  formulas ("f : ℝ → ℝ", which was "f : R ! R"). A formula of one symbol
  (`$\Box$`) was lost, and `\ding{51}` was a 3. A warning names the fonts with
  symbols that cannot be converted.
* A link broken over lines of the page is one link in the text formats, and
  an address (`\url`) has no spaces where TeX stretched or broke it.
* The authors of a title are all text of the title in the text formats, each
  from a line of its own. Those after the first `\and` were tables.
* Wide left margins in HTML and EPUB are a part of the width of the page,
  and a table at the right edge stays there: on a narrow page the text ran
  over the edge. The cells of a column start at the same place.
* Lengths in the style sheet of an EPUB are relative to the text around
  them, not to the document. In reading systems that set the size of the
  text on `body`, headings stayed as they were.
* Words that TeX set close together in a tight line are no longer joined in
  the text formats.
* The spaces of the text formats are TeX's. They were found by their width
  on the page, and words were joined in fonts with narrow spaces such as EB
  Garamond (every space of a line could be lost). Spaces where no line may
  break (`~`, `\,`, French punctuation) are no-break spaces.
* The headings of memoir and of the KOMA-Script classes are headings in the
  text formats at every level. Only the chapters were.
* Small capitals are marked as such in the text formats also with Latin
  Modern, whose small capitals are a font of their own, and with Libertinus.
* Pieces of text of one style that follow each other are one piece in the
  text formats, which makes the files smaller.

## 2.12.1 (2026-12-25)

EPUB output, formulas as MathML in HTML, and one model of the document
behind the ODT, DOCX, HTML, EPUB and Markdown outputs. Version 2.12.0
was tagged but not released: its Ubuntu package was not built.

Highlights since 2.11.1:

* `--output-format=epub` writes an EPUB 3 publication (experimental).
* HTML pages have their formulas as MathML, matrices and aligned
  equations included, which can be searched, copied and read by screen
  readers.
* Links in the ODT, DOCX, HTML and Markdown outputs: `\autoref`, `\cref`,
  `\nameref`, LaTeX's own `\cite` and the numbered equations of `amsmath`.
* Two-column articles, tables of contents, `titlesec`'s headings, the
  alternative texts of images and the metadata of the PDF are kept in
  these outputs.
* PDF/X: transparent text and rectangles, and included PDF files, are
  converted in more cases.
* The figure cache no longer replays a picture whose fonts have changed.

The changes in detail:


* `--output-format=epub` (experimental) writes an EPUB 3.3 publication:
  a file per chapter, or per section in a document without chapters, the
  contents from the headings, the list of the pages of the PDF, footnotes
  that reading systems can show in place, and formulas as MathML. The
  text flows in one column in the document's fonts. In Rust and Python it
  is `Document::to_epub`, and `save` in Python takes the extension
  `.epub`.
* `--output-format=html` writes formulas as MathML, from the structure
  TeX gives them after the expansion of macros. They can be searched,
  copied and read by screen readers, and browsers set them with a
  mathematical font of their own. The formulas can be in the fonts of
  Computer Modern, Latin Modern, the AMS, `newtxmath`, `newpxmath`,
  `mathptmx`, `mathpazo`, `txfonts`, `pxfonts`, `fourier`, `eulervm`,
  `mathdesign`, `cmbright` or in an OpenType font. Those in other fonts,
  arrays with rules or with cells that span columns, horizontal braces and
  boxed formulas are SVG pictures as before.
* ODT, DOCX, HTML and Markdown: all of `hyperref`'s internal links are
  links. Those of `\autoref`, `\nameref`, `\cref`, the glossaries and
  LaTeX's own `\cite` were plain text. The text of `\url` is a link again
  in HTML, where it was a formula, and an address broken over two lines
  no longer gets a space there.
* ODT: the fonts that only formulas use, which are pictures, are no
  longer embedded.
* ODT: a table of contents or a list of figures where the number of
  columns changes, as after the title of a two-column article, no longer
  gives a file that cannot be opened.
* HTML and DOCX: the bold and italic fonts of a family are declared as
  such whatever the names of their files. With `mathptmx`, for example,
  they were all declared as the regular font, and the DOCX file had only
  that one.
* Markdown: verbatim lines are one fenced block of code with their
  indentation, and quotations are block quotes. Each line was a paragraph
  before, without its indentation.
* ODT, DOCX and Markdown: the headings that a package such as `titlesec`
  sets itself are headings, found by the table of contents. Only HTML had
  them.
* ODT: the lines of a title that TeX sets apart are one title, and the
  heading of the abstract has a style of its own. HTML: boxes in a box
  are in it, and the heading of the abstract is in its section.
* ODT, DOCX, HTML and Markdown: links to the numbered equations of
  `amsmath`, and to a label alone in its paragraph, lead to them. The
  reference was a link to a place that the file did not have. A reference
  to an undefined label is text, not a link.
* ODT, DOCX and Markdown: text in a font such as Junicode is not taken
  for typewriter text because of the `code` in its name.
* HTML: `\mathbf` keeps its bold in MathML when it uses an OpenType text
  font.
* ODT, DOCX, HTML and Markdown: list items keep the numbers of TeX after
  `\setcounter`. An item numbered 7 in the PDF was numbered 3 when it was
  the third.
* ODT, DOCX, HTML and Markdown: images have the alternative text given by
  `alt=` of `\includegraphics`.
* ODT, DOCX and HTML: the authors, the subject and the keywords of the
  PDF (hyperref's `pdfauthor`, for example) are in the metadata of the
  document. A document without `\maketitle` has the title of the PDF, as
  in HTML before.
* ODT: the second column of a `twocolumn` document no longer hides
  lines in LibreOffice. The columns are filled one after the other, as in
  the PDF; those of `multicols` are of equal height as before.
* ODT, DOCX, HTML and Markdown: the space before a formula in a tightly
  set line is kept.
* ODT, DOCX, HTML and Markdown: the rows of `align` whose equations have
  anchors (with `hyperref`) keep their parts and their number on one line.
* ODT, DOCX and HTML: the space between a float and the text around it is
  measured from the float. It was missing, or up to four lines high.
* Two runs of retex at the same time that write ODT, DOCX, HTML or
  another of these formats no longer lose the tables and other structure
  of a document: one could read the support code in the cache while the
  other was writing it.
* The manifest of the bundle `core` (retex-data 2026.2.0) gives the
  licence of every file. Three packages for which TeX Live gives none,
  `hyphen-base`, `hyphen-english` and `latexconfig`, are recorded file
  by file, from the file headers; six files of `hyphen-base` that state
  no terms are recorded under TeX Live's general statement
  (`LICENSE.TL`). The packages and their revisions are those of 2026.1.0
  (#110).
* `retex bundle` reads the licences of such files from `files.toml`
  beside the licence texts, and warns about files without one. It takes
  a package's licence from its container: TeX Live's current package
  database no longer gives licences. With `--locked`, the archive is
  also the lock's when TeX Live's repository has newer revisions of some
  packages and `--containers` has the locked ones.
  `retex bundle --relock` makes a bundle again with the lock's packages
  and revisions and writes the lock.
* The figure cache takes the parameters of fonts into account
  (`\fontdimen`, `\hyphenchar`, `\lpcode` and others). A TikZ picture
  whose source had not changed was replayed with its old dimensions when
  one of them had, and the PDF was wrong.
* The native implementation of l3regex looks its control sequences up
  again in each pass, as the other native implementations do.
* PDF/X-1a: a transparent rectangle drawn under a rotation is flattened
  whole. Most of it was missing from the page.
* PDF/X-1a: transparent text that the operators `'` and `"` show on the
  next line, or whose font size is restored by `Q`, is flattened where it
  is. It was missing or cut off.
* PDF/X-1a: transparent text is flattened over its whole width. Wide
  text was cut off, and text after a large space on the same line was
  missing.
* PDF/X: the black overprint takes the right text size when a text object
  of an included PDF goes over two content streams.
* The print checks find hairlines drawn as rectangles under a rotation.
* PDF/X: a font set by a graphics state (`/Font` in an `ExtGState`) is
  taken into account by the checks, the black overprint and the
  flattening.
* PDF/X: the word and character spacing given with the operator `"` is
  taken into account where the text ends.
* Included PDF files with damaged images: a soft mask that declares a very
  large size no longer stops retex for lack of memory, in SVG, HTML and
  PDF/X-1a output among others. An image whose number of pixels
  overflows is refused as too large, and samples of a size that PDF does
  not have (3 bits, for example) are read as they are stored.
* PDF/X: the palette of an indexed image that starts with the bytes
  `FE FF` is converted; it was read as UTF-16 text.
* Error messages and hints read the rest of a line after `\%`, which was
  taken for a comment: a label after `50\%` in a caption is suggested for
  an undefined reference again.
* The boxes stored in a format keep all their nodes. Leaders,
  discretionaries, whatsits and attributes were lost when the format was
  loaded.
* PDF/X: an included PDF whose streams give their `/Filter` as a
  reference is converted; it was an error.
* Hints about `.bib` files: a backslash before a brace or a quote does
  not escape it, as in BibTeX and biber.
* The library: the diagnostics of a build include the hints about the
  source, as documented, and messages take the main document and the
  output directory into account as the command does.
* The fonts of a format keep what is set for them: `\lpcode`, `\rpcode`,
  `\efcode` and the like, `\ignoreligaturesinfont` and
  `\expandglyphsinfont`. Text in a virtual font (`ptmr7t` for example)
  that a format had loaded was missing from the PDF. `\localleftbox` and
  `\localrightbox` are kept too.
* An attribute register set in a format has no effect on nodes until the
  run sets that register or one with a higher number, as in LuaTeX. Boxes
  had the attribute, but not the nodes in them.
* The figure cache takes characters changed by `font.addcharacters` into
  account.
* HTML output: the title of a document without `\maketitle` is read from
  the PDF file also when it is written there as a hexadecimal string. It
  was shown as `<FEFF...>`.
* SVG and HTML output: a damaged TrueType font whose contour ends
  decrease no longer stops the program.
* Variable fonts with `CFF2` outlines keep their font matrix. A matrix
  written with real numbers was read as zeros.
* SVG and HTML output: a damaged Type 1 font with a subroutine number out
  of range no longer stops the program. In PDF output, such a font whose
  `/lenIV` is out of range is embedded whole; making its subset could take
  gigabytes of memory.
* The work done for a glyph, and for the glyphs of a font, is limited. A
  font made with deeply nested subroutines (Type 1, CFF and CFF2) or
  composite glyphs (TrueType) could keep retex busy for years. The limits
  are ten times or more what the most complex fonts of TeX Live need.

## 2.11.1 (2026-12-23)

The Lua side of LuaTeX compared with LuaHBTeX 1.24: font tables, the
`tex` and `font` libraries, and the callbacks.

Highlights since 2.11.0:

* Lua callbacks that retex accepted but never called are called. They
  include `find_read_file`, `find_write_file`, `find_output_file`,
  `find_image_file`, `start_file`, `stop_file`, `stop_run`,
  `process_jobname`, `insert_local_par`, `page_order_index`,
  `process_rule`, `make_extensible`, `finish_pdfpage` and those for
  errors and warnings. The manual lists the ones that concern steps
  retex does not have; registering one of these prints a warning
  (#111, #114).
* `font.getfont` and `font.getcopy` give the math data of a font
  (`next`, `vert_variants`, `mathkern`, ...), and the `kerns` and
  `ligatures` of a font in base mode (#111, #115).
* The PDF of a document with `\DocumentMetadata` names retex as its
  producer in the default mode, as other documents do (#109).
* `--watch`: the PDF written while a rebuild goes on could lack the
  last pages of the previous build. The final PDF was correct.

### Lua libraries

* New: `font.read_tfm`, `font.addcharacters`, `tex.setmath`,
  `tex.triggerbuildpage`, `tex.saveboxresource`, `tex.useboxresource`,
  `tex.getboxresourcedimensions`, `tex.getboxresourcebox` and
  `status.resetmessages` (#111, #113).
* `tex.<parameter>` gives a glue parameter as a glue node; it was a
  table. `tex.lastpenalty`, `tex.lastskip`, `tex.currentiflevel`,
  `tex.prevdepth`, `tex.spacefactor`, `tex.eTeXVersion` and others,
  which were nil, have their values (#113).
* `tex.<name>` is nil for an unknown name, and `tex.isattribute` looks
  the name up (#111).
* `status.lasterrorstring`, `lastluaerrorstring`, `lasterrorcontext`,
  `lastwarningtag` and `lastwarningstring` (#114).
* `unicode` and `tounicode` of characters without a code of their own
  follow the glyph's name (`uni219F_slash`, `f_f_i`). The text
  extracted from the PDF does too: the negated relations of New
  Computer Modern Math had none (#115).

### Other fixes

* `\localleftbox`, `\localrightbox` and the local penalties add a local
  paragraph node in restricted horizontal mode too, as in LuaTeX.
* `\lastnodetype` after a penalty on the page is 15, as in LuaTeX.
* The manual's bookmarks of sections 15 and 16 lead to their pages
  (#112).

## 2.11.0 (2026-12-18)

An archive of the browser module for embedders, vertical Japanese
documents, and the reported LuaTeX version following the TeX Live.

Highlights since 2.10.11:

* Vertical writing with LuaTeX-ja works: `\documentclass[tate]{jlreq}`
  and `ltjtbook` stopped with "Incompatible direction list can't be
  unboxed". luatexja marks the direction of a list with a node it adds
  in the callbacks `pre_output_filter` and `vpack_filter`; retex called
  the first never, and the second not for the two parts of a `\vsplit`
  (which `\clearpage` does). `\box255` takes `\bodydir` as its
  direction, the parts of a split keep the box's, and the rest of a
  split is packed to `\maxdepth`, as in LuaTeX. The documents of the
  report are pixel-identical to lualatex's (#108).
* The PDF's producer names retex in the default mode:
  `/Producer (retex-2.11.0)`, and the log's first line in
  `/PTEX.FullBanner`. The compatibility mode (`--compat`, or run as
  lualatex, luatex, or with `-ini`) keeps those of LuaTeX or pdfTeX
  (#109).
* retex reports LuaTeX 1.24 with TeX Live 2026 (or a format of LaTeX
  2026-06-01 and later) and 1.22 with TeX Live 2025, everywhere:
  `\luatexversion` (124), `status.luatex_version`, `development_id`,
  `\luatexbanner`, `status.banner`, `kpse.version()`, the banners, the
  version line, and the PDF's producer in the compatibility mode; in
  the pdfTeX identity, pdfTeX 1.40.29 and 1.40.28. It reported 1.22 in
  every case, while its math was already 1.24's with TeX Live 2026
  (#109).
* An archive of the browser module for programs that embed it,
  `retex-wasm-2.11.0.tar.gz`, is attached to the release: the module,
  the description of what it expects of its host (`ABI.md`), a WASI
  layer for browsers and Node (`wasi.js`), and a conformance test a
  host can run (#104).
* A worker build whose format cannot be built ends as failed, with the
  format build's diagnostic; the host, the worker and its child waited
  on each other forever (#107).

### Browser host

The module's host ABI is described for the first time, as version 1
(`web/package/ABI.md`): its imports and exports, the arguments and
environment variables it accepts, the file system, the snapshot
protocol (exit statuses 75 and 76) and the JSON records. The archive's
`retex-wasm.json` names the version (`abi`), with the module's size,
SHA-256 and the toolchain. `RETEX_DEBUG_PASSES` prints why a snapshot
is not usable.

### Other fixes

* The log of a run named with `-jobname` is written when a fatal error
  comes before its first file is read; the message of a failed format
  build named a log that did not exist (#107).
* The kpathsea that builds the formats takes the variables an embedder
  sets for the job (`retex_kpath::set_job_var`), `TEXMFCNF` among them;
  the format build reported that no texmf.cnf was found (#107).
* In batch mode, the log indents the second line of an error's context
  as LuaTeX's does (it was two or three columns wider), and the
  terminal has no "Transcript written on" line (#107).
* `\luatexbanner`, `status.banner` and `\pdftexbanner` give the TeX Live
  in parentheses, and pdfTeX's kpathsea version, as LuaTeX and pdfTeX
  do.

## 2.10.11 (2026-12-18)

Fixes to right-to-left output and a limit on the memory of `--watch`.

Highlights since 2.10.10:

* Right-to-left boxes, vertical boxes and pages are placed as LuaTeX
  places them. An `\hbox dir TRT` wider than its content has the
  content at its right edge (it was at the left edge, which moved a
  rule set with `bidi=basic`, or a wrapstuff figure, to the left of
  the line). A `TRT` vbox puts its narrower boxes, rules and leaders
  at its right edge, and a shift moves them left. On a `\pagedir TRT`
  page, the page box is placed from a point 2in left of the page's
  right edge, moved by the PDF origin but not by `\hoffset`; in a
  LaTeX document with Babel's `bidi=basic` the text block was about
  15pt off lualatex's on A4. Arabic documents are pixel-identical to
  lualatex's in the cases measured (#105).
* `--watch` and the worker keep at most 32 page checkpoints per build.
  Each is a process holding some megabytes; their number grew with the
  document's length (146 processes and 631 MB on a 367-page book with
  dense checkpoints, now 33 and 296 MB). Past the limit a build drops
  every other one and takes them twice as far apart, and a rebuild
  lets the previous build's go once it is past their pages.
  `RETEX_CHECKPOINTS` sets the limit (0 turns them off), as does the
  worker's build option `checkpoints` (`false`, or a number). The
  processes are named `retex-checkpt` in process lists (#106).

## 2.10.10 (2026-12-16)

Fixes to the PostScript base fonts in retex's own tree, to the
`--shell-in-process` option and to the notes of box warnings.

Highlights since 2.10.9:

* The PostScript base fonts (Helvetica, Times, Courier and the others
  of the 35, through helvet, times, courier or mathptmx) are drawn
  with retex's own tree. Their map lines under TeX's names (`phvr8r`)
  come from `ps2pk35.map` of the TeX Live package texlive-scripts,
  which updmap puts first in TeX Live's `pdftex.map`; retex's tree had
  none, and where no bitmap font could be made (in the browser, on a
  computer without TeX Live) their text was left out of the PDF. The
  PDF backend now looks the file up for such a font, which downloads
  texlive-scripts, also in a tree installed before; the tree's
  `pdftex.map` then has it first (#101).
* `--shell-in-process` is accepted. It was missing from the table of
  options, so retex said "unrecognized option" and used the default
  restricted shell escape; the browser editor and the library's
  `ShellEscape::InProcess` pass it (#102).
* The text of a line in the note of an overfull or underfull box keeps
  the ligatures a font has only at private codes, such as EB
  Garamond's `fi` ("et enfin", not "et enn"), as the PDF's text does
  (#100).

## 2.10.9 (2026-12-16)

A fix to Japanese documents in the browser editor.

Highlights since 2.10.8:

* Documents that load luatexja (the `jlreq` class, for instance)
  build in the browser editor. The browser starts retex without
  `PATH`; lualibs, which luatexja loads, splits `os.getenv('PATH')`
  and failed on `nil`, and every luatexja command after it failed.
  In the WebAssembly build, `os.getenv('PATH')` now gives
  `/usr/bin:/bin` when the host sets none. The native build is
  unchanged (#99).
* The WebAssembly build no longer stops with an internal error when
  its host sets `PATH`: Rust's standard library cannot split a search
  path there, and retex splits it at `:` itself.

## 2.10.8 (2026-12-15)

A fix to right-to-left lines repacked from Lua.

Highlights since 2.10.7:

* Arabic lines justified by Babel with kashidas
  (`justification=kashida`) keep their right-to-left order and the
  joining of their letters. Babel repacks each line with `node.hpack`
  after inserting tatweels; without a direction argument, retex gave
  the box the direction TLT. As in LuaTeX, `node.hpack` now gives the
  box the current `\textdir` and `node.vpack` the current `\bodydir`
  (#98).

## 2.10.7 (2026-12-13)

A fix to SyncTeX forward search.

Highlights since 2.10.6:

* Forward search from a `\chapter` line (in an editor, or from an
  outline entry) shows the chapter's heading. It showed the previous
  chapter's last page, whose page box, header and footer carry the
  line of the `\chapter` that ships it out with `\clearpage`. A page
  shipped out while the line was read now counts only when no other
  page has records of that line (#97).

## 2.10.6 (2026-12-11)

A fix to minted's listings in tcolorbox, and the new address of the
TeX Live mirror of the browser demo.

Highlights since 2.10.5:

* The listings of tcolorbox highlighted by minted each show their own
  code. In batch mode (minted's default `highlightmode=fastfirst`) all
  showed the code of the last one, because tcolorbox writes every
  listing to the same file. A highlight request's `code` now comes
  before its `inputfilepath`. A cache written by an earlier version
  keeps the wrong listings; removing the document's `_minted` directory
  under `.retex/` rebuilds it (#96).

Changes in detail:

* The browser demo downloads TeX Live packages from
  texlive.texcraft.online, the new address of the mirror that was at
  texlive.skadge.org.
* The README, the manual and the ROADMAP link to TeXCraft at
  www.texcraft.online, and to its editor at app.texcraft.online.

## 2.10.5 (2026-12-10)

Fixes to math kerns and ligatures, to `node.rangedimensions`, to the
choice of fonts by name, and to the command line on Windows.

Highlights since 2.10.4:

* `\mathrm` and `\DeclareMathOperator` form the ligatures of the text
  font (ff, fi, fl, ffi, ffl), as in lualatex (#89).
* The kerns of an OpenType math font apply between its characters
  (`G,` in New Computer Modern Math), after a character without italic
  correction in LuaTeX 1.22 and in all cases in 1.24 (#90).
* A base character's OpenType math kern applies only to a script that
  starts with a character, not to an accent, a box, a fraction or a
  radical (#91).
* `node.rangedimensions` sets the glue as in its parent box, so that
  the links that `\DocumentMetadata` and hyperref split across lines
  have the right width (#92).
* A family asked for by name gives its member of weight nearest to 400
  (New Computer Modern's Book, as luaotfload), and on Windows the
  system's fonts come before the user's (#88, #87).
* On Windows, `retex C:\docs\paper.tex` works: a path with backslashes
  is given to TeX with slashes (#94).
* `--no-aux-dir` and `-output-directory` no longer create `.retex/`
  (#95).

Changes in detail:

* The manual describes the locales retex's biber sorts with the root
  collation (Japanese, Chinese) and its `.blg` file, which holds only
  warnings and errors; `RETEX_BIB=external` runs the installed biber
  (#93).

## 2.10.4 (2026-12-09)

A search path per build, builds with an engine named through the
worker, and fixes to LuaTeX's math primitives, to the fontloader's
definer and to the font maps of downloaded packages.

Highlights since 2.10.3:

* TeX's search path for one build: `--texinputs=PATH`,
  `Retex::texinputs` (also through the worker and in Python), and the
  project's `latexmkrc`, whose `ensure_path('TEXINPUTS', './style//');`
  retex now reads as latexmk and Overleaf do (#84).
* A worker build with an engine named (`Identity::PdfLatex` or
  `LuaLatex`) gives its result, and an error no longer stops it at
  TeX's prompt (#85).
* A build with an engine named is no longer re-run as pdfTeX: the
  errors under that engine are reported (#86).
* The options of LuaTeX's math primitives are laid out as in lualatex
  (#83): skewed fractions (`\Uskewed`, `\Uskewedwithdelims`), the
  `width` of `\Uoverdelimiter` and its relatives, the `class`, `height`
  and `depth` of `\Uleft`, `\Umiddle` and `\Uright`, and the `overlay`
  and `fraction` options of `\Umathaccent`.
* `fonts.definers.read` returns a font table that `font.define` takes,
  so that packages can load a font at another size (#82).
* With an installed TeX Live, the Type 1 fonts of packages that retex
  downloads are embedded: their map files were not read.

Changes in detail:

* The search path of a build takes the place of the environment's
  `TEXINPUTS` for that build only (the formats in retex's cache are
  built without it); `ensure_path` puts its folders before it, and a
  worker's overlaid files come first. A change of the `latexmkrc`'s
  search path starts a new worker child. The hint for a file found in a
  subfolder of the project names the `latexmkrc` line.
* The worker's child runs in the default mode whatever the engine, and
  never waits on its standard input, which carries the worker's
  requests.
* `\Uskewed`: the numerator and the denominator stand side by side
  around the middle delimiter, shifted by `\Umathskewedfractionvgap`
  (plus half the axis height without `noaxis`), with
  `\Umathskewedfractionhgap` around the delimiter (with `exact`, minus
  half the gap on each side). `\Uskewedwithdelims` reads its middle
  delimiter before the left and right ones.
* `\Uoverdelimiter`, `\Uunderdelimiter`, `\Udelimiterover` and
  `\Udelimiterunder` with a `width` make the delimiter that wide and
  center the narrower box.
* A fence with a `class` is spaced as an atom of that class; a fence
  with a `height` or `depth` is made as `\Uvextensible` makes its
  delimiter (with `axis`, `noaxis` and `exact`).
* `\Umathaccent overlay` centers the accent vertically on the nucleus;
  `fraction N` scales the width the accent's variant is chosen for by
  N/1000.
* `\mathstyle` in the argument of `\Unosuperscript` and `\Unosubscript`
  is the script style; the script is still typeset in the current one.
* Font tables of OpenType fonts have the fontloader's `specification`
  (the request analysed and resolved to its file), and
  `fonts.definers.register` returns nothing, as in lualatex.
* The download tree of TeX Live packages gets its own `pdftex.map`
  from the map lines of the packages downloaded into it, written again
  when packages are added; it is read for fonts the system's map does
  not list.

## 2.10.3 (2026-12-09)

A fix to the size of delimiters with some OpenType math fonts.

Highlights since 2.10.2:

* `\left(` and `\right)` grow with their content at text sizes whose
  math font is also the script font of another size (`\footnotesize`
  in an 11pt document, and 6 to 8 pt in general) with LeteSansMath,
  STIX Two Math, New Computer Modern Math, Euler Math and other fonts
  whose script alternates have no size variants of their own (#81).

Changes in detail:

* NFSS loads the font of such a size with `+ssty=0`, which replaces the
  glyph of `(` by its script alternate. A character so replaced keeps
  the size variants and the extensible assembly of its original glyph
  when the alternate has none, as in luaotfload's font tables; its top
  accent and math kerns are still those of the alternate.

## 2.10.2 (2026-12-08)

Two changes to the language server's hints about the order of
hyperref and cleveref.

Highlights since 2.10.1:

* In editors, the hints "hyperref is loaded before N other packages"
  and "cleveref is loaded before hyperref" mark the package's name;
  they marked its last character (#79).
* These hints have quick fixes: one loads hyperref after the packages
  that go before it, with cleveref and the other packages that follow
  hyperref; the other loads cleveref after hyperref. Each package keeps
  its options (#80).

Changes in detail:

* A package alone in its `\usepackage` moves with the command as
  written, with its options, its date and the line's comment when
  nothing else is left on the line; a package taken from a list
  (`\usepackage{amsmath,hyperref,graphicx}`) gets its own `\usepackage`
  with the list's options. Two packages next to each other in one list
  that both move get no fix.
* The fix is one edit of the lines from the first moved package to the
  line it goes after. "Fix all hints" leaves it out, and so does the
  terminal's report of the hint.
* The hint "\label before \caption" marks the whole `\label{…}`; it
  marked one character.
* The column of the hyperref hint no longer comes from the first
  "hyperref" of its line, which could be another command's argument
  (`\PassOptionsToPackage{…}{hyperref}`).

## 2.10.1 (2026-12-07)

A pass less after an edit of a `.bib` file alone, and the text of CJK
documents extracted from the PDF as lualatex's.

Highlights since 2.10.0:

* After an edit of a `.bib` file alone, BibTeX or biber runs before the
  first pass, from the files the last build kept, and the first pass
  reads the new bibliography: one pass less than before (#76).
* Text copied or extracted from a PDF typeset with luatexja and its
  default Harano Aji fonts has the characters of the source: some
  ideographs came out as CJK Compatibility Ideographs (度 as U+FA01) and
  WAVE DASH (U+301C) as FULLWIDTH TILDE (U+FF5E) (#77).

Changes in detail:

* The early run of BibTeX or biber happens in builds of the program,
  of the library and of the worker, also when the pass resumes from the
  preamble's snapshot; not in a first build, without the files of a
  last build, nor with `--passes=1`. When the pass changes the tool's
  inputs too (a new citation), the tool runs again after it, as before.
* `retex_bib::latex::plain` spells `\TeX`, `\LaTeX`, `\LaTeXe`,
  `\BibTeX`, `\ldots`, `\dots` and `\textellipsis` instead of removing
  them ("The {\TeX}book" was "The book"), and `fold_key` with it (#78).
* A glyph that several characters of a font share gets, in the PDF's
  `ToUnicode` CMap, the text of the lowest of those characters that the
  document shows with it, as with lualatex; it had the text of the
  highest character the font maps to it.
* crates.io shows a page of its own for the `retex` crate, about the
  library and its crates; the repository's README is unchanged.
* `retex-bib`: an example of editing a field through `syntax` in its
  documentation, and no links to private modules in the documentation
  of `biber`, `bibtex` and `collate`.

## 2.10.0 (2026-12-07)

A reader of `.bib` files for editors in the `retex-bib` crate.

Highlights since 2.9.3:

* For editors of `.bib` files (TeXCraft's table of references), the
  `retex-bib` crate reads a file into items that cover its text byte for
  byte, with the byte range of every entry, key, field and value, so that
  a change to a reference can be made as a small edit of the text
  (`syntax`). It also gives biber's name parser (`names`), the decoding
  of LaTeX in values for display and search and a folding to ASCII for
  citation keys (`latex`), and the required and optional fields of each
  BibTeX and biblatex entry type (`types`) (#75).

Changes in detail:

* `retex_bib::syntax::parse` gives each value as written (its pieces
  joined by `#`, each with its range) and as read (macros expanded,
  white space collapsed). An entry that cannot be read keeps its range,
  up to the next `@`, and the place of the error; the entries after it
  are read, where biber stops.
* biber's reader of `.bib` files reads through the same parser. Its
  entries, messages and macros are unchanged on the `.bib` files of the
  repository and of TeX Live.
* The modules `syntax`, `names`, `latex` and `types` of `retex-bib`
  change only in a minor release.
* retex-fuzz has a target `bibsyntax` for the reader.

## 2.9.3 (2026-12-06)

`\include` of a file in a subfolder in builds through the worker.

Highlights since 2.9.2:

* A document that `\include`s a file from a subfolder
  (`\include{chapters/one}`) builds through the worker (`retex worker`,
  `Worker`, editors such as TeXCraft); the build stopped with
  "I can't write on file `chapters/one.aux'" (#74).

Changes in detail:

* The worker's folder for a job's files (`.retex/worker-<job>`) is
  retex's own, as `.retex/` is in a plain build: the subfolders of the
  files the job writes are made in it, and BibTeX and makeindex run in
  it, where the job's `.aux` and `.idx` files are.

## 2.9.2 (2026-12-05)

BibTeX styles of TeX Live that are not installed are downloaded.

Highlights since 2.9.1:

* A BibTeX style of a TeX Live package that is not installed
  (`plain.bst` in the browser build, or with retex's own tree) is
  downloaded with its package, as the files TeX opens are; the build
  stopped with "bibliography style `plain.bst` not found" (#73).

Changes in detail:

* BibTeX's lookups of styles and databases, makeindex's of styles
  (`.ist`), the lookup of `xindex.lua` and minted's of the files a
  document names in the TeX tree install missing packages in the same
  way as TeX's own lookups.

## 2.9.1 (2026-12-02)

A main file with spaces in its name.

Highlights since 2.9.0:

* A main file with spaces in its name (`Robots with personality.tex`)
  builds: retex passed it to TeX as `Robots` followed by text, which
  failed with "file `Robots' not found" (found by TeXCraft).

Changes in detail:

* TeX's first line quotes a command-line word that contains a space,
  as TeX Live's engines do, on the command line, with a prelude
  (`--accessible`, office output), in `retex explain` and through the
  library and the worker.
* `\jobname` of a job whose name has a space expands in double quotes,
  as in TeX Live's engines since 2018, so that LaTeX reads
  `\jobname.aux` back as one file name; it typeset
  "with personality.aux" in the text.

## 2.9.0 (2026-11-30)

Every pre-flight check with its result, for programs as for the
terminal.

Highlights since 2.8.0:

* `Outputs::checks()` (also on `Document`): every check of a PDF/X and
  of a tagged PDF, passed ones included, each with its section
  (`Standard`, `Print`, `Accessibility`), a stable name (`fonts`,
  `low-resolution`, `image-alt-text`), its title, its status
  (`Passed`, `Note`, `Warning`, `Error`, `NotRun` with the reason) and
  its findings; the same as `check` records in `--message-format=json`
  (#72).
* A tagged PDF (`--accessible`, or a document that turns tagging on)
  ends its build with the list of its seven accessibility checks, as a
  PDF/X does.

Changes in detail:

* The accessibility checks: `tagged`, `language`, `title`,
  `image-alt-text`, `tikz-alt-text`, `mathml`, and `tagging` (the other
  messages of tagpdf). For an untagged PDF the six checks of its
  structure are not run, and say so; before, a host could not tell them
  from passed ones.
* A PDF/X whose print checks could not read the file lists them as not
  run (`NotRun`), and the list is shown even without `--verbose`;
  before, the library had no trace of it and a host showed them as
  passed.
* The rules of the PDF/X standard have stable names (`file`,
  `identification`, `output-intent`, `page-boxes`, `fonts`, `colour`,
  `transparency`, `images`, `layers`, `interactive`,
  `device-dependent`).
* A finding belongs to its check by name, set where it is made: hosts
  no longer need to sort findings by their message text. The tagging
  messages retex rewrites (images without alternative text, formulas
  without MathML, the language taken by default) now have the origin
  `accessibility`, so `Document::accessibility_checks()` includes them.
* `PrintCheck`s of a print check are also on its `Check`
  (`Check::print_checks`), with their pages and areas.

## 2.8.0 (2026-11-29)

minted in retex in programs: the shell escape of the library, the
worker and Python runs, by default, the commands retex answers itself.

Highlights since 2.7.3:

* `Retex::shell(ShellEscape)` (`shell=` in Python): `InProcess`, the
  default, runs only the commands retex answers itself (minted's
  `latexminted`, `makeindex`) and starts no program, so minted works
  through `Retex` and the `Worker`; `Restricted` is TeX Live's list, as
  on the command line (#71).

Changes in detail:

* The shell escape of retex in programs (`Retex`, the `Worker`, Python):
  `Retex::shell(ShellEscape)` with `Off`, `InProcess`, `Restricted`
  (TeX Live's list, as `retex doc.tex`) and `On`, and `shell=` in
  Python. The default is `InProcess` (`--shell-in-process` on the
  command line): only the commands retex answers itself run (minted's
  `latexminted`, `makeindex`, minted 2's `pygmentize`), and no program
  is started; documents see the restricted mode. minted worked only on
  the command line: the library's default turned the shell escape off
  entirely (#71). `Retex::shell_escape(bool)` keeps its meaning (`On`
  or `Off`); a confined worker allows at most `InProcess`.

## 2.7.3 (2026-11-29)

T1 text in pdfLaTeX mode without cm-super (#70).

Highlights since 2.7.2:

* In pdfLaTeX mode, a document in the T1 encoding without `lmodern`
  had its text left out of the PDF, without a message, when cm-super
  was not installed (retex's own tree, a bundle, the browser): it is
  drawn with Latin Modern, with a warning.

Changes in detail:

* A TFM font without a Type 1 font in the font map and without a bitmap
  font: an EC or TC font (Computer Modern in T1 or TS1, whose outlines
  are in cm-super) is drawn with Latin Modern's Type 1 font of its
  family and nearest design size (`ecrm1000` with `ec-lmr10`), keeping
  its metrics, with a warning that names `\usepackage{lmodern}` and
  cm-super; any other font that cannot be drawn is an error that fails
  the build. Its glyphs were left out of the PDF, with exit status 0
  (#70).

## 2.7.2 (2026-11-29)

The bundle `core` with common packages of books (retex-data 2026.1.0).

Highlights since 2.7.1:

* With the feature `bundled` (retex-data 2026.1.0), microtype,
  titlesec, fancyhdr, enumitem, booktabs, fancyvrb, listings,
  tcolorbox, cleveref, csquotes and biblatex typeset without TeX Live
  and without a network.

Changes in detail:

* The bundle `core` (crate `retex-data`) has 82 packages: microtype,
  titlesec, fancyhdr, enumitem, booktabs, fancyvrb, listings, tcolorbox,
  cleveref, csquotes and biblatex (with the packages they load) join
  it. Files retex never reads are left out (METAFONT sources, ConTeXt
  modules, luaotfload's generic font loader, bitmap fonts,
  latexrelease.sty, amsfonts' Cyrillic Type 1 fonts), so the archive
  stays at 9.75 MB, under crates.io's 10 MB. Not pgfplots, whose GPL
  source archive adds 0.5 MB: it is downloaded.
* `retex bundle` removes the formats in retex's cache at any depth
  before typesetting the list's documents: a format left in the cache's
  subdirectories spared the format's build, whose files were then not
  recorded, and the bundle lacked `unicode-data` (its format failed to
  build).
* Bundles: packages under the MIT licence get its text
  (`licenses/MIT.txt`).

## 2.7.1 (2026-11-29)

The French manual's appendices in its contents.

Highlights since 2.7.0:

* The French manual's contents number the appendices A and B again
  with TeX Live 2026.

Changes in detail:

* Manual in French: babel-french of TeX Live 2026 (its option
  `TocPartNameFull`) writes out every contents number that is not in
  lower case as a part's, so the appendices A, A.1, B read "partie";
  the option is off.

## 2.7.0 (2026-11-29)

The manual in four more languages, fonts by family name downloaded,
and lualatex's outlines for variable fonts.

Highlights since 2.6.3:

* The manual in French, German, Italian and Spanish
  (`docs/manual/retex-manual-{fr,de,it,es}.tex`); the style file takes
  the language as an option (#66).
* A font asked for by its family name (`\setmainfont{TeX Gyre
  Pagella}`) is downloaded with its TeX Live package when downloads are
  on, as files are.
* Variable fonts look as in lualatex in the default mode too (#60,
  #62).
* The browser demo has no TeX tree of its own: its packages are
  downloaded from texlive.skadge.org as documents need them.

Changes in detail:

* The manual in French, German, Italian and Spanish, each a main file
  beside the English one with its chapters in `docs/manual/<lang>/`,
  sharing the style file, the images and the bibliography;
  `retex-manual.sty` takes `french`, `german`, `italian` or `spanish`
  (babel's main language and cleveref's names), and
  `\retexmanualheader` and `\retexmanualtryit` hold the layout's
  strings (#66).
* PDF/X: the colour profiles (TeX Live's package `colorprofiles`) are
  downloaded when the tree lacks them, as TeX files are: a PDF/X build
  from the bundle `core` or from retex's own tree failed with
  "FOGRA39L_coated.icc (package colorprofiles) not found" (#67).
* `retex prepare` and `Retex::prepare` work in the WebAssembly module
  (`wasm32-wasip1`): the embedding interface's builds take their
  temporary directory from `TMPDIR`, else from retex's cache (WASI has
  no system one), and run on the calling thread (WASI has no threads);
  `retex prepare` stopped with "not supported by WASI yet" (#69).
* Variable TrueType fonts: retex's default mode embeds the instances'
  outlines as lualatex rounds them (each point from the one before),
  as `--compat=lualatex` did. Rounded each on its own, the strokes and
  accents moved by a unit here and there, and text came out slightly
  lighter or heavier than lualatex's (EB Garamond VF from 5 to 50 pt:
  up to 9353 pixels per page at 300 dpi, now none) (#60, #62).
* The browser demo has no TeX tree of its own any more: its retex
  makes a tree from the TeX Live packages a document needs, downloaded
  from texlive.skadge.org, a mirror of TeX Live that allows web pages
  to read it, and keeps it in the browser from visit to visit. The
  site went from a 185 MB tree to none (35 MB in all); a first visit's
  build of the manual takes about a minute more (Chrome: 197 s, then
  135 s).
* A font asked for by its family name (`\setmainfont{TeX Gyre
  Pagella}`) that no installed font has is matched against the font
  files of TeX Live's package database (`texgyrepagella-regular.otf`,
  in `tex-gyre`): with downloads on, retex downloads the package and
  starts the build again; offline, the error names the package. The
  package database has no font names, so a family was found only once
  its package was installed.

## 2.6.3 (2026-11-28)

The formats built before the first document, from the command line.

Highlights since 2.6.2:

* `retex prepare` builds lualatex's and pdflatex's formats without a
  document, for a container image or after an update.

Changes in detail:

* `retex prepare` builds lualatex's and pdflatex's formats, and retex's
  own tree of TeX Live packages when it is used, without a document
  (`--lualatex` or `--pdflatex` for one of them, `--tl`, `--offline`):
  for a container image, or after an update.
* `Retex::prepare` (and `prepare()` in Python) with the default
  identity builds pdflatex's format after lualatex's, since such a
  build runs a document written for pdflatex as pdflatex; in 2.6.2 it
  built lualatex's only.

## 2.6.2 (2026-11-28)

PDF/X output in the browser, and the format built ahead of the first
build.

Highlights since 2.6.1:

* `Retex::prepare` (`prepare()` in Python) builds the LaTeX format and
  the TeX tree before the first build, so that a program can do it in
  the background when it starts.
* A build with `-output-format=pdf,pdf-x4` (or `pdf-x1a`) in the
  browser writes its PDF/X (#56).

Changes in detail:

* `Retex::prepare` makes what the first build of a process makes
  before it typesets (a bundle's extracted tree or retex's own tree,
  the format of the configuration's identity, the data of LaTeX's
  default fonts), with the configuration's TeX Live year, bundle and
  downloads; the next build in this process or a worker then takes the
  time of a later build (0.3 s for a short article, against 4.5 s
  with the lualatex format to build).
* The PDF/X checks render the pages on the calling thread where no
  thread can be started, as in WebAssembly: a print build in the
  browser stopped with an internal error after writing the PDF for the
  screen, and every later build of the page ended with an uncaught
  exception (#56).
* In the browser, a panic in a pass resumed from a snapshot ends the
  module with status 101, as in a pass from the start.
* In the browser, a resumed pdflatex pass that downloads hyphenation
  patterns runs the build again from the start; it ended as a failed
  build.

## 2.6.1 (2026-11-28)

pdflatex from a bundle or from retex's own tree of TeX Live.

Highlights since 2.6.0:

* pdflatex's format in a bundle or in retex's own tree has the
  hyphenation patterns of the installed packages, and builds offline;
  a document in another language has its patterns downloaded and the
  format built again.

Changes in detail:

* pdflatex in a bundle or in retex's own tree: the format is built with
  the hyphenation patterns of the installed packages (English, with the
  bundle `core`), so that it builds offline; it stopped at the first
  missing pattern file, and with downloads it fetched all 68 pattern
  packages on the first run. A document that asks for another language
  has its patterns downloaded, the format built again and the build
  started over; offline, a warning names the package. The library and
  the Python module do the same (`Downloads::Never` gives the warning).

## 2.6.0 (2026-11-27)

Bundles of TeX Live packages: with the cargo feature `bundled` (the
crate `retex-data`, or `pip install retex[bundled]`), retex carries 64
packages of TeX Live 2026 and typesets articles, formulas and TikZ
pictures on a machine without TeX Live and without a network. Named
styles for the roles of paragraphs in the office outputs, safeguards
against runs that do not end, and lualatex's metrics for variable fonts.

Highlights since 2.5.2:

* `retex bundle` makes an archive of TeX Live packages from a list of
  documents, with the licences and a lock of the packages' revisions;
  the bundle `core` is compiled in with the feature `bundled`, or found
  next to the executable or in `/usr/share/retex/`.
* ODT and DOCX documents use named styles (headings, captions, lists,
  quotations, the table of contents as an index), so that they can be
  restyled in LibreOffice and Word; ODP and PPTX put a slide's body in
  the body placeholder.
* A macro that expands to itself is an error, and a pass that expands
  macros without progress stops with an "Expansion loop" error
  (`--max-expansions`); the log is written as the run goes and on
  Ctrl-C; `Retex::timeout` limits a build of the library, and fragment
  batches have a limit of 60 seconds.
* Variable fonts: heights, depths and the widths of composite glyphs
  are lualatex's, and the embedded outlines are drawn at the weight of
  the widths.
* HTML, ODT and DOCX: citations link to their bibliography entry.
* Hints about obsolete packages (with their replacement) and plain TeX
  commands in LaTeX documents; a missing image of the document's own is
  no longer looked up in TeX Live.
* TeX Live downloads use one mirror per run and retry on another mirror.

* ODT and DOCX output: the chapter heads of fncychap's styles
  (`PetersLenny`, `Sonny`, `Rejne`, ...) are one heading on the
  chapter's page (#59). A rule between the label ("Chapter 1") and the
  title made the title a heading of its own, which started a new page;
  every heading of a chapter's level started one, also after a rule
  above the head on the same page. The rules of `PetersLenny`'s frame
  around the number are still placed one after the other, in the text,
  instead of around it.
* A build cancelled, interrupted or over its time limit while it builds
  the format (its first run after an update) is a cancelled build:
  `Outcome::cancelled` is set and its error says so, and the program
  ends with the status of a cancelled build. It was reported as a
  failed format build, with no diagnostics.
* A closed pipe on standard output (`retex --version | head -1`) ends
  retex quietly on Unix, as it ends other programs, instead of an
  "internal error: failed printing to stdout".
* TeX Live downloads (`retex bundle`, `retex packages`, the packages
  downloaded during a run) resolve CTAN's redirector `mirrors.ctan.org`
  once and take every later file from the mirror it named: the tlpdb's
  `.sha512`, its signature, the tlpdb and the packages' archives. Each
  request through the redirector could reach another mirror, at another
  state of its synchronisation, so that `retex bundle` failed with
  "the signature does not match the data and the TeX Live key". A
  timeout, a failed connection to a mirror, a server error (5xx), a
  signature that does not match and an archive whose checksum is not
  the tlpdb's are retried up to 3 times, after 0.5, 1 and 2 s, each time
  from another mirror; when all attempts fail, the message names the
  mirror of the last one. A missing file (404) and a repository that
  cannot be reached at all are not retried.
* `retex bundle --locked` compares the revisions and container
  checksums of the lock with the repository's package database before
  it fetches any container, and stops at once naming the packages that
  differ (`lock r73984, repository r74120`), unless `--containers` has
  the locked containers. It used to fetch and build the whole archive
  and only then report that the archive's contents differ from the
  lock's.
* `retex bundle --locked --from URL` with another mirror than the
  lock's (`--from https://ftp.fau.de/ctan/systems/texlive/tlnet`) makes
  the lock's archive. The bundle's `MANIFEST.toml` recorded the address
  the package database was fetched from, so that the tar differed from
  the lock's in that line alone; a locked build now records the lock's
  address there.

* Variable fonts (TrueType outlines): the heights and depths of an
  instance's glyphs are lualatex's. luaotfload takes them from the
  unrounded outline of the instance, written with cubic curves, rather
  than from the rounded points: the box of the control points, each side
  rounded, with the off-curve points that close a contour counted as
  they are. retex took the box of the rounded points, which differed by
  a unit for a third of the glyphs of EB Garamond VF and up to 5 units in
  Junicode VF, enough to move a TikZ node anchored at a label of
  oldstyle figures. In fonts without `HVAR` (Pennstander VF), a composite
  glyph keeps the width of the default design, as in lualatex (an accented
  letter at weight 900 was 31 units too wide). In retex's default mode,
  the embedded outlines are now luaotfload's with every point rounded
  on its own: they were the specification's, at the location mapped by
  `avar` and with the offsets of composite glyphs varied, so that in EB
  Garamond VF the strokes were drawn at another weight than the widths
  were taken (wght 485 drawn as 499) and accents sat up to 7 units from
  lualatex's.
* A macro whose replacement text is the macro itself (`\def\a{\a}`, an
  expl3 quark such as `\q_no_value`, or a short cycle of such macros) is
  an error where its expansion would be expanded again, instead of a run
  that loops forever without a message, as TeX's and LuaTeX's do. The
  error names the macro, the variable that holds a quark, and the token
  list it was read from (`\everyjob`); the macro is then ignored.
  Comparisons (`\ifx`, `\quark_if_no_value:NTF`) and single expansions
  (`\expandafter`) are not affected.
* A pass that expands 100 million macros without executing a command or
  reading a line of input stops with a fatal error, "Expansion loop",
  that names the macros expanded most often. `--max-expansions=N` and
  `RETEX_MAX_EXPANSIONS` set the limit (0: none); the longest such
  stretch in 640 corpus documents (the TikZ manual among them) is
  under 1.2 million. `RETEX_DEBUG_EXPANSIONS=1` reports a run's figures.
* A format whose `\everyjob` (or `\everypar`, `\output`, ...) holds a
  macro that expands to itself is reported when it is built, with the
  files the build looked for and did not find: LaTeX 2026 reads
  `glyphtounicode.tex` with `\file_get:nnN` into `\everyjob`, and a tree
  without it (a bundle without the package `pdftex`) made a format whose
  every job hung at its start.
* The log is written to its file as the run goes (every 32 lines, at
  each error, and every million macro expansions), so a run that hangs
  or is killed leaves its log up to that point. Ctrl-C and `SIGTERM`
  stop the pass at its next check with a fatal error and the log
  written, then end retex with the signal; a second signal, or 3
  seconds without the pass stopping, ends it at once. Before, the
  process ended at once and the buffered part of the log was lost.
* The library: `Retex::timeout` cancels a build that runs longer than a
  wall-clock limit (also a worker build, through its request's
  options); its `Outcome` has `timed_out` set, and its diagnostics end
  with an error naming the limit. `Worker::fragments` has a limit by
  default, 60 seconds (`WorkerConfig::fragments_timeout`). A format
  built by a cancelled build stops too.
* `retex bundle` records the files its documents read in retex's own
  tree of the bundle's year, with packages downloaded from the bundle's
  repository and the installed TeX Live hidden, so that what the
  format's build reads in that year's kernel is in the bundle; it
  recorded them in the installed TeX Live (2025 on a machine with no
  2026), whose kernel does not read `glyphtounicode.tex`, and dropped
  the package `pdftex`. The archive is then checked: the list's
  documents are typeset with it alone (no other tree, no downloads, a
  new cache), each within `--timeout` seconds (600), and the lock is
  written only when all of them typeset without errors.
* `cargo xtask bundle-check` checks the archive of `core.lock`: without
  an argument it makes it with `retex bundle --locked`, and an archive
  given must have the lock's SHA-256 (`--any-archive` for another).
  Each run has a time limit (`--timeout`, 300 seconds).

* HTML, ODT and DOCX output: citations link to their entry in the
  bibliography (natbib's and biblatex's, which link with hyperref's
  `\hyper@natlinkstart`); the HTML manual's references are links.
* The office outputs use named styles for the roles of paragraphs and
  runs. In ODT, each paragraph has the style of its role (`Text body`,
  `First line indent`, `Heading 1`, `List 1`, `Numbering 1`,
  `Quotations`, `Figure`, `Table Contents`, `Footnote`, `Contents 1`,
  ...), and the formatting most paragraphs of the role have (font, size,
  weight, alignment, indent, space above, line height, tab stops) is in
  that style, the body text's font in `Standard`; italic, bold and
  typewriter runs have `Emphasis`, `Strong Emphasis` and `Source Text`,
  lists the list styles `List Bullet` and `Numbering 123`. Paragraphs
  and runs keep automatic styles only for what differs from their
  style. Before, every paragraph and run had an automatic style with all
  of its formatting, so that editing `Heading 1` changed nothing. On the
  ODT torture suite, the paragraphs without formatting of their own went
  from 2% to 71%, the characters from 0% to 99.7%. DOCX does the same
  with Word's built-in styles (`Body Text`, `Body Text First Indent`,
  `List Bullet`, `List Number`, `Quote`, `caption`, `toc 1`, `Emphasis`,
  `Strong`, `HTML Code`).
* The table of contents of an ODT is an index (`text:table-of-content`,
  with the lists of figures and tables as illustration and table
  indexes) that the word processor can update, its heading the index's
  title; in DOCX it is a `TOC` field around the entries, after a `TOC
  Heading` paragraph. The support code marks the entries
  (`\contentsline`).
* A quotation after a list item is no longer a paragraph of the item.
* A paragraph that TeX broke around a float no longer takes the style
  of the float's caption.
* HTML: the lines of a table of contents are in a `nav`, a quotation's
  paragraphs in a `blockquote`.
* PPTX and ODP: on a slide with a title, the text box with the most text
  is the body placeholder (`outline` in ODP, `body` of the new layout
  `Title and Content` in PPTX). The PPTX master's title and body text
  styles have the font, size and colour of most of the titles' and
  bodies' text.
* `cargo xtask odt-check` reports the style coverage of each document
  (paragraphs and characters without formatting of their own, by role
  and in total), checks the least coverage that
  `tests/odt/style-coverage.txt` sets for some documents, and with
  `--styles FILE...` reports it for ODT and DOCX files without
  LibreOffice.

* A document that runs again as pdflatex after an error of its first
  pass in LuaTeX's mode (a pdfTeX primitive such as `\pdfmapfile` in the
  preamble): the pass in LuaTeX's mode stops at that error, and the
  terminal, the error count and the list of missing files are those of
  the build as pdflatex. The errors of the abandoned pass were shown and
  some of them hid the same errors of the build as pdflatex; the primitive
  that caused the switch was reported as an error. Errors shown before
  the switch are followed by a line saying that they come from LuaTeX's
  mode and are not counted. Stopping the first pass early also saves
  most of its time.
* A missing file of the document's own (an image, or a name with a
  directory such as `\includegraphics{intro/robots.pdf}` or
  `\input{chapters/intro}`) is not looked up in TeX Live's package
  database, and the closing summary no longer lists it as being in no
  package of TeX Live. The error names where retex looked: the
  document's directory, the output directory given by
  `-output-directory`, and the `\graphicspath` directories. An image
  named with its extension is reported as an image, and a file of the
  same name with another extension (the SVG drawing a PDF is made from)
  is named.
* Hints about obsolete packages, at the end of a build and in editors:
  `subfigure` and `subfig` (subcaption), `epsfig` and `psfig`
  (graphicx), `a4` and `a4wide` (the class option a4paper),
  `fullpage` (geometry with `margin=1in`), `times`, `palatino`,
  `pslatex` and `utopia` (newtx, newpx, fourier, or TeX Gyre fonts with
  fontspec, the latter alone in a document that loads fontspec),
  `mathptm`, `mathpple`, `ae` and `aecompl`, `doublespace`,
  `fancyheadings`, `scrpage2`, `caption2`, `glossary`, `t1enc`,
  `isolatin1`, `umlaut` and `floatfig`. Each names its replacement and
  says what to change; `fancyheadings` (to fancyhdr) and `t1enc` (to
  `\usepackage[T1]{fontenc}`) have a fix, as their replacements take
  the same commands. Minor hints, listed last, for
  `\usepackage[utf8]{inputenc}` (UTF-8 is LaTeX's default input
  encoding since 2018) and for `\usepackage[T1]{fontenc}` in a document
  that loads fontspec.
* Hints about plain TeX commands in a LaTeX document: `\over`,
  `\choose` and `\atop` in math (`\frac`, `\binom`, `\genfrac`), and
  `\centerline` (`\centering` or the center environment). Definitions
  and plain TeX files (with `\bye`) are left alone.
Bundles of TeX Live packages: an archive of chosen packages of one TeX
Live year, with their licences, which retex reads as a TeX Live tree,
so that common documents typeset without a TeX Live installation and
without network.

* `retex bundle LIST` makes `retex-NAME-YEAR.tar.xz` from a list of
  documents, TeX Live packages and exclusions (the directives of the
  browser's `web/tree.txt`, with `tlpkg`, `exclude` and `include`): it
  typesets the documents with `-recorder`, takes the packages of the
  files they read, and writes the run-time files, the generated
  language files and font map, `ls-R`, the licences, the sources of the
  GPL packages and `MANIFEST.toml` as a deterministic tar compressed
  with xz. `LIST.lock` records the packages' revisions and the
  archive's checksums; `--locked` makes the archive of the lock again
  and checks it.
* The bundle `core` (`crates/retex-data/core.txt` and `core.lock`): 64
  packages of TeX Live 2026 (an archive of 9.7 MB) for the article class with the AMS
  packages, graphics, hyperref, babel's English, TikZ, standalone,
  preview, fontspec and unicode-math with Latin Modern's OpenType
  fonts. Latin Modern's Type 1 fonts are left out: documents with
  `\usepackage[T1]{fontenc}` get them by download.
* retex finds a bundle in `RETEX_BUNDLE`, compiled in (the new cargo
  feature `bundled` and the crate `retex-data`), next to the
  executable, or in `/usr/share/retex/texlive-YEAR/`; extracts an
  archive once into the cache, keyed by its checksum; and uses it as
  the tree of the run when no TeX Live of its year is installed, or
  after the installed TeX Live of its year. `--version` names the
  bundles found and the one used. A file the bundle lacks is downloaded
  as before; offline, its error names the package.
* Library: builds in the calling process (`Retex`) now choose their TeX
  Live as the program does, with downloads, retex's own tree and
  bundles: `Retex::texlive`, `Retex::downloads` and `Retex::bundle`, and
  the guide's chapter `texlive`.

## 2.5.2 (2026-11-26)

The library's documentation on docs.rs: a front page and a guide in ten
chapters with tested examples, among them one on rendering fragments
(formulas, TikZ pictures) for other programs. Pages as SVG documents of
their own, with ids that do not clash when several are placed in one
HTML page.

* Library: the ids that `Document::page_to_svg` and `pages_to_svg`
  define start with the page's number (`p1-c1`), so the pages of one
  document can be written inline into one HTML page, and
  `page_to_svg_with` and `pages_to_svg_with` take an `SvgOptions` whose
  `id_prefix` keeps apart the SVGs of different builds (a formula per
  build).
* The library's documentation on docs.rs: a front page (requirements,
  a first build, `Retex` or `Worker`, the cargo features, platforms)
  and a guide in ten chapters (`retex::guide`) on compiling, results,
  output formats, fragments for other programs (formulas as SVG and
  PNG with their baseline), progress and cancelling, the worker,
  editors, threads, WebAssembly and API stability. Its examples are
  doctests, compiled by `cargo test` and run where they are quick;
  `cargo xtask ci` also checks the documentation with
  `rustdoc -D warnings`. The crate has three example programs
  (`compile`, `fragment_svg`, `worker_progress`). The other crates'
  front pages say that they have no stable API.
* `Document::page_to_svg(page)` and `Document::pages_to_svg()`: one page,
  or every page, as an SVG document of its own (glyphs as outlines, no
  background), for formulas and fragments placed in other programs.
  `Document::to_svg` gives all pages on one canvas, as before.
* Documentation fixes: `render_pdf` and `clean` had each other's
  descriptions; `Document::render_with` said that JPEG images are not
  drawn (they are); `Document::to_svg` said that its pages are
  stacked (they are side by side); `Downloads::Settings` said that a worker does not
  download with the setting `ask` (it does, as the program does without
  a terminal); `BuildRequest::options` now lists the PDF/X options that
  a worker passes on.

## 2.5.1 (2026-11-25)

Fixes of the office and HTML output reported on the issue tracker
(#51 to #54, #56, #57): lists in centred text, the frames of `\fbox`,
superscripts with kpfonts, epigraphs on a chapter's page, `\newpage`
after stretched space, the table of contents' page numbers, and TeX's
rules, which were dropped. HTML pages have subset WOFF fonts, and
tcolorbox's boxes and verbatim lines are text. SVG images warn when
all their content is hidden (#55), and text in a font family that
cannot be found takes the generic family its name suggests (#58).

* SVG images: text in a font family that cannot be found is set in the
  generic family its name suggests (monospace for names such as Courier
  or Code, serif for names such as Times or Georgia, sans-serif
  otherwise), where it was always serif. The generic families also fall
  back to Latin Modern Roman, Sans and Mono, so a TeX tree without the
  desktop's fonts has all three (#58).
* ODT, DOCX, ODP and PPTX output no longer remove `<job>_files/`: only
  HTML with its files beside the page, and Markdown, empty it before
  writing theirs, so an ODT built beside a split HTML leaves the HTML's
  fonts and pictures in place.
* HTML, ODT and DOCX output: tcolorbox's boxes of text (those between
  paragraphs, of their natural height) are text in a frame, no longer
  pictures: paragraphs with the box's rules, padding and background
  (HTML: a `div` with CSS borders, the title on its own background;
  ODT and DOCX: paragraph borders and shading). Verbatim lines
  (`verbatim`, fancyvrb's `Verbatim` and the environments built on it)
  are preformatted text, their indents spaces (HTML: `pre`; ODT: the
  style Preformatted Text).
* ODT, DOCX and HTML output: headings set by titlesec are headings
  (outline levels, Word's heading styles), marked where titlesec
  typesets them; a part's number and title are one heading, and an
  article's parts and sections have consecutive outline levels. In
  split HTML, the table of contents' heading stays on the first page.
* HTML output: the fonts are WOFF files with the outlines of the glyphs
  the text needs only (their substitutions and positioning kept for the
  browser's shaping); the manual's fonts take 0.7 MB in place of
  2.9 MB. Links to a PDF page's anchor that no paragraph holds go to
  the closest page before it.
* ODT, DOCX and HTML output: the first item of a list inside `center`,
  `flushleft` or `flushright` is an item of the list (it was a
  paragraph with its label as text, and the list numbered from 2). The
  empty label of the environment's own `\item` is no longer taken for
  the item's (#51).
* ODT, DOCX and HTML output: the frames of `\fbox` and `\framebox` are
  shown (#52). Framed text has a character border of TeX's rule and
  space (ODT: LibreOffice's `loext:border`; DOCX: `w:bdr`; HTML: a CSS
  border); a frame around a picture is part of the picture.
* ODT, DOCX and HTML output: `\textsuperscript` with kpfonts is raised
  (#53). kpfonts sets it with the font's superior glyphs (OpenType
  `sups`) on the baseline; those runs, and the inferior glyphs of
  `\textsubscript`, are now text of 70% of the size, raised (lowered)
  as LaTeX raises its superscripts. A line's baseline is no longer
  taken from a superscript that has more characters than the text
  before it (`1\textsuperscript{st}` with Latin Modern lowered the `1`).
* ODT, DOCX and HTML output: epigraph's `\epigraphhead` is on its
  chapter's first page, after the chapter head and at TeX's place across
  the page (#54). The page's head draws it before the chapter head, so
  it came first and the chapter head's page break left it on a page of
  its own. Paragraphs that come before a chapter head on its page but lie
  below the head's top now follow the head.
* SVG images: an SVG file whose elements all have `visibility="hidden"`
  (as in the slides of a LibreOffice Impress SVG export) draws nothing,
  as the SVG specification and browsers have it, and now gets a warning
  that says so (#55). The SVG converter's warnings (this one and those
  about unsupported features such as filters) are also shown in the
  default output mode, where they were in the log only. Text hidden
  this way is no longer in the image's invisible, searchable text
  layer.
* ODT and DOCX output: `\newpage` after lines that stretched spaces
  (`\vspace*{\stretch{1}}`) spread over the page starts a page (#56).
  Whether TeX ended a page early was judged from where its last line
  is, which stretched glue can put at the bottom; a page that a forced
  break ends now ends early when its material's natural height is less
  than two thirds of the text block's.
* ODT, DOCX and HTML output: in a table of contents, the page numbers of
  subsections (and of other lines with leaders of dots) are at the right
  margin, after a dotted tab leader (#57). LaTeX sets each dot of the
  leaders in a formula of its own; those dots were text, followed by a
  space, and the page number came where Writer's line ended.
* ODT, DOCX and HTML output: TeX's rules are shown (#52). `\rule`,
  `\vrule` and `\hrule` outside tables, frames, formulas and pictures
  are pictures of their size, in their line (raised or lowered as TeX
  put them) or between paragraphs; `\hrulefill` before text on its line
  is a tab whose leader is a rule (DOCX: `w:leader="underscore"`), so
  that the text after it stays on the line. Struts, the rules that the
  output routine makes (running heads and feet, the footnotes' rule,
  geometry's `showframe`) and rules drawn across text (ulem's `\uline`
  and `\sout`, the ground of `\colorbox`) are not pictures; the frame of
  xcolor's `\fcolorbox` is a border, as that of `\fbox`.

## 2.5.0 (2026-11-24)

HTML output for websites, with the manual in HTML on the website, a
fuller PowerPoint output, and fixes of the OpenDocument text output
found by a new suite of test documents. Hints for `.bib` files are more
precise, and the language server can add a missing package.

Highlights since 2.4.1:

* HTML output for websites: a page per chapter or section
  (`--html-split`), fonts and pictures as files beside the page
  (`--html-assets=files`), large vector pictures as images. The manual
  is published in HTML next to its PDF.
* PPTX output: what the beamer theme draws on most slides is in the
  slide master, the text's fonts are embedded, and videos have
  PowerPoint's media extension (trimming, autostart). ODP and PPTX:
  `--overlays=slides` writes a slide per page of a frame.
* ODT and DOCX output: fixes for #45 to #48, mirrored margins in
  two-sided documents, boxes side by side as a table, `\underline`,
  footnote numbers, list indents; `cargo xtask odt-check` compares
  LibreOffice's layout with the PDF. The manual has an appendix on the
  limits of the office formats.
* `.bib` hints: capitals in titles only for styles that lowercase them
  (#49); malformed `isbn` fields (#50); biber's warnings placed at their
  entry and shown once.
* Language server: a quick fix adds `\usepackage{…}` for a command of a
  package that is not loaded.
* WebAssembly module: package downloads from a directory the host
  serves, and `PWD` as the current directory; `--draft-images` on the
  command line.
* Variable fonts: kerns vary with the axes in node and base modes, as
  with lualatex.

* Hints about `.bib` files: the hint about capitals in a title (`DNA`
  that a style may lowercase) is given only when the bibliography style
  changes the case of titles (#49). After a build, retex knows from the
  files it read: the `.bst` style that BibTeX ran (whether it applies
  `"t" change.case$` to titles), or, with biblatex, whether a style's
  `.bbx` or `.cbx` file or the document calls `\MakeSentenceCase`.
  biblatex's standard styles print titles as written, so a document
  with `style=numeric` no longer gets a hint for each capitalised word.
  The editor decides from the open files (a table of the biblatex styles
  of TeX Live that call `\MakeSentenceCase`), and gives no such hint
  for a `.bib` file alone. A `\usepackage` whose options span several
  lines is now read (it hid biblatex). The hints about capitals come
  after those about the data (month, year, DOI, names, ISBN) and are one
  group in the build's summary, which shows five kinds.
* Hints about `.bib` files: an `isbn` field with more than one ISBN, the
  ISBN-10 and ISBN-13 of one book, a label after the number
  (`(Hardcover)`, `(pbk.)`), or a check digit that does not match, at the
  field, with the ISBN to keep (the ISBN-13 for a pair of one book) as
  its fix (#50). biber's warning about the same ISBN is left out, and its
  other warnings are shown once (it writes some twice); those that name
  an entry are placed at the entry in the `.bib` file.
* Language server: quick fixes for a command or environment of a package
  that is not loaded add `\usepackage{…}` to the preamble of the main
  file (after the last `\usepackage`, before hyperref, or after
  `\documentclass`), also for an error in another file of the document;
  the edit is then in the main file. In JSON records, a fix of another
  line than the diagnostic's has `file`, `line` and `source`;
  `retex_diag::Fix` has a `place`, `retex_lsp::Fix` a `uri` and
  `CodeAction` the edits of other documents (`elsewhere`). The embedding
  API's fixes stay on the diagnostic's line.
* `--draft-images` draws the images as framed boxes with their names
  (graphicx's `draft` option), as `Retex::draft_images` does for the
  library; the worker passes it. `-dra` to `-draft` still stand for
  `-draftmode`.
* WebAssembly module: a missing TeX Live file is downloaded as natively
  when the host serves a repository directory, named by
  `RETEX_REPOSITORY` (`/tlnet`, with the layout of a TeX Live
  repository). The module reads the package database and the package's
  archive from it, checks the signature and checksums, and installs the
  package's files in `$RETEX_CACHE/texlive/<year>/`; the host only
  fetches each file it is asked for from a mirror. Without
  `RETEX_REPOSITORY` a missing file stays missing, as before. The
  module is built with the cargo feature `download`.
* WebAssembly module: `PWD` sets the current directory at the start, so
  that a main document in a subfolder finds `../shared/macros.tex` and
  its outputs and `.retex/` land beside it. A WASI host cannot change
  the directory a module starts in (`/`).
* The browser site's caches (`seed/`) name the module and the tree that
  made them in `seed/version.txt` (`retex 2.4.1`, `texlive 2025`,
  `tree <hash>`), so that a host running a module of the same version
  over the same tree can use them.
* HTML output for websites. `--html-assets=files` writes the fonts,
  images, larger pictures and the style sheet as files in
  `<job>_files/` instead of in the page; `--html-split=chapter` (or
  `section`) writes a page per chapter (per section in a class without
  chapters, and per part), `<job>.html` holding the title page and the
  contents, with links to the previous, next and contents pages, the
  list of the pages beside the text on wide screens, and references and
  footnotes linked across the pages. SVG pictures larger than
  `--html-raster-above` (default 500 kB) are written as PNG or JPEG
  images at twice their size on screen: the manual's magazine figure,
  25 MB of SVG, is a 400 kB image. The manual is published in HTML
  next to its PDF (`retex-manual.html` on the website, linked from the
  editor's header), split into chapters: 10 MB in all instead of one
  file of 41 MB.
* HTML output: the lines of a table of contents have no page numbers;
  headings set with titlesec (which the conversion did not see as
  headings) are found from the table of contents' links, so that they
  are headings in the HTML; a document without `\maketitle` takes its
  title from the PDF's (hyperref's `pdftitle`). A table of contents'
  line at the top of a PDF page has the space above it of the other
  lines. A word of typewriter text broken at its hyphen at the end of a
  line is one word again (`hyphen-base`, was `hyphen- base`). After a
  box drawn as a picture (a tcolorbox), the space below it is no longer
  counted twice. On a phone, text is aligned left, numbers that hang in
  the margin are in the text column, tables scroll, and wide boxes of
  code keep their size and scroll instead of shrinking. Fonts that no
  text uses are not embedded.

* Manual: an appendix on the limits of the office formats (ODT, ODP,
  DOCX, PPTX), with a page and a slide next to LibreOffice's rendering
  of the office file; the chapter on outputs refers to it.
* Office and HTML outputs (ODT, ODP, DOCX, PPTX, HTML, Markdown): text
  in CFF fonts whose units per em are not 1000 (Inter, Crimson) has its
  size; it was smaller by the ratio of 1000 to the units per em (half
  size with Inter), since LuaTeX scales the PDF's `Tf` size for these
  fonts and the font's matrix makes up the rest.
* PPTX output: what most slides draw alike (a theme's head and foot
  lines, its frame title bar, the page's colour) is a picture of the
  slide master, drawn once; each slide's picture keeps only what is its
  own (a page number, the current section in the head line). Elements
  move to the master only where nothing the slide keeps is drawn under
  them, so that the slides look as before; slides drawn otherwise (a
  title page without the title bar) hide the master's shapes
  (`showMasterSp`). A slide whose overlays have pictures of their own
  keeps them whole. Changing the master's picture changes the slides
  that show it, and decks with a theme are smaller (a 22-slide talk,
  from 762 kB to 638 kB).
* ODP and PPTX output: `--overlays=slides` makes each page of a beamer
  frame a slide of its own, as in the PDF, instead of one slide whose
  overlays appear and disappear on clicks. Programs that draw every
  state of a slide at once (exporting to PDF, printing handouts, the
  editor's view) then no longer draw the alternatives of an overlay
  (`\only<1>{A}\only<2>{B}`, `\alert<2>`) over each other.
* PPTX output: embedded videos and sounds have Office 2010's media
  extension (`p14:media`, [MS-PPTX]), which PowerPoint writes beside
  the base standard's element, with the time trimmed off their start
  and end (`p14:trim`) from a `run:` link's `start=` and `stop=` or
  `\movie`'s `start` and `duration` (the end for MP4, QuickTime and
  WAV files). With `autostart` in a `run:` link, or `autoPlay=true` in
  media9's `flashvars`, the file plays when the slide is shown. The
  ODP output is unchanged.
* PPTX output: the fonts of the text are embedded (`p:embeddedFontLst`),
  each face as an Embedded OpenType font part (`.fntdata`, the format
  of the W3C's member submission, neither compressed nor XORed), the
  regular, bold, italic and bold italic faces of each family. A deck
  opened where its fonts are not installed (LibreOffice, and another
  reader) shows the text in them.
* ODP and PPTX output: the lines of `align` (and of other displays
  whose cells are formulas of their own, set as text) were missing,
  only their numbers shown; they are text, each line beside its number.
* Variable fonts: in node and base modes, the kerns and accent
  positions of an instance (`axis=` or `instance=`) now vary with the
  location as in lualatex; they were the default design's. The
  variations come from the device tables of `GPOS`, at the location
  taken without `avar`, each rounded halves away from zero. As in
  lualatex, a device table at an offset of 0x8000 or more is not read,
  so its kern keeps the default value (many class kerns of Junicode).
  The gate document on variable fonts now has kerning on in node mode
  (manual, "Variable fonts").
* With HarfBuzz, a kern in a pair set that several glyphs share was
  varied once for each of them; it is varied once.
* The Neovim plugin starts the language server for `.bib` files too, so
  their hints and fixes appear in Neovim; the completion as one types
  stays in TeX files.
  The manual's settings for Helix and Emacs also start it for `.bib`
  files.
* ODT output: babel-french's footnotes show their number in the note as
  the PDF does, full size and followed by a full stop, at the indent of
  the note's text (the notes' configuration, `style:num-suffix`, and
  its citation style); it was raised and small. With kpfonts, whose
  marks are superior figures (`¹`), the footnote was body text after
  the paragraph of its mark; it is a note (#48). The DOCX output sets
  the number in the note the same way (Word shows it; LibreOffice
  raises a DOCX note's number whatever its formatting).
* ODT output: stretched skips between pictures in a line
  (`\hspace*{\stretch{1}}` between `\includegraphics`) are tabs to
  where TeX put the pictures, and the first picture keeps its distance
  from the margin; the pictures were side by side at the margin (#46).
  With geometry's `showframe`, which widens the box of the page, the
  page's left margin was too wide by the frame's extra width; it is
  LaTeX's.
* ODT output: on the pages that start where Writer's do (the first, or
  after a page TeX ended early) and that end early themselves
  (`\newpage`, the last page), the vertical spaces are TeX's in full,
  the space at the top of the page included: text between two
  `\vspace*{\stretch{1}}` is centred on its page, and a title page's
  parts (`\vspace*{\fill}`, `\vfill`) are where TeX put them; the
  spaces were at most four lines, and none at the top (#47). Where the
  spaces bring the page's last line within 4% of the text block's
  height of its bottom, they are shortened in proportion to keep that
  room, as Writer's lines can be taller than TeX's. A `\thanks` in the
  title is a note of the author's mark; it was a paragraph after the
  first paragraph of the text.
  On pages that flow, a `\vfill` stays at most four lines.
* ODT output: minipages and subfigures side by side are the cells of a
  table without borders, where they were one after the other; a
  `\bigskip` between lines of pictures is kept. The DOCX output has the
  same table.
* ODT output: `\underline{...}` is underlined text
  (`style:text-underline-style`); it was a picture of the formula that
  LaTeX sets it in. The DOCX output underlines it (`w:u`), and the HTML
  output too.
* ODT output: a description's items, and enumitem's items whose labels
  are words (`leftmargin=*`), after a list were paragraphs of the list's
  last item, 25pt too far right; they are paragraphs at the margin with
  their lines after the first indented, as in the PDF.
* ODT output: the numbers of footnotes in the notes have the font, size
  and raise of TeX's marks (the citation style's text properties), and
  a note's first line keeps the indent of TeX's; they were Writer's
  default font, raised and scaled to 58% of a size that varied with the
  note's lines, at the margin.
* ODT output: in two-sided documents, the page layout's margins are
  mirrored (`style:page-usage="mirrored"`), so that the even pages have
  LaTeX's even margins; every page had the odd pages' (54pt off with
  the standard classes). Where LaTeX's even margins are not exactly the
  odd ones mirrored (the standard classes on A4 paper), they are the
  nearest mirrored ones (16pt off). The text block of the even pages
  was also read wrongly since the fix of geometry's `showframe` (#46).
  The DOCX output sets `w:mirrorMargins`.
* ODT output: pictures in running heads and feet (fancyhdr's
  `\fancyhead{\includegraphics{...}}`) are pictures of the header or
  footer, which is as high as they are; they were paragraphs of the
  text, one per page (#45). The parts of fancyhdr's head at the top of
  a page no longer end the paragraph that the page break interrupted,
  whose lines on the next page were each a paragraph. The DOCX output
  has the pictures in its headers too.
* Development: `cargo xtask odt-check` compares the ODT (or DOCX) output,
  as LibreOffice lays it out, with the PDF of the same document: text,
  running heads and footnotes in their zones, placement of short lines
  and pictures, page count. Its torture suite `tests/odt/` holds one
  document for each reported ODT issue (#37 to #48) and for each topic
  (running heads, spacing, footnotes, lists, tables, floats, pictures,
  columns, boxes); `cargo xtask ci --full` runs it against the expected
  failures listed in `tests/odt/expected-failures.txt`.

## 2.4.1 (2026-11-24)

OpenType features defined from Lua: ligatures and substitutions now
apply, as with lualatex.

* Features defined with luaotfload's `fonts.handlers.otf.addfeature`
  of the types `substitution`, `alternate`, `multiple`, `ligature` and
  `chainsubstitution` apply in node mode, as lualatex applies them;
  only `kern` did, and the other types were ignored. The substitutions
  run after the font's own features, in the order of definition; glyph
  names, characters and code points name the glyphs, each font
  resolving them against its own glyphs. Chained rules see interword
  spaces as the glyph `space`, and a rule with several `current` glyphs
  but one lookup replaces them all, as luaotfload does. In node mode,
  glyphs before a discretionary that form a ligature with its pre-break
  text now go into the discretionary, and the pre-break and post-break
  texts see the text around them as context. Base mode still applies
  only the added kerns (manual, "Features added from Lua").
* The magazine sample has a fifth page, a type specimen: Junicode's
  variable font along its axes, and EB Garamond with a long s and
  historical ligatures defined in Lua.

## 2.4.0 (2026-11-24)

Word and PowerPoint documents, better OpenDocument output, and more for
programs that embed retex.

Highlights since 2.3.0:

* DOCX output (`-output-format=docx`, `Document::to_docx`, Python's
  `to_docx`; experimental): styles from the document's roles, lists,
  footnotes, tables, pictures, links, sections and columns, caption
  numbers, running heads and feet with their fields, embedded fonts.
  The files validate against ECMA-376's schemas, and LibreOffice and
  WordCraft read them; Word itself has not been tried.
* PPTX output (`-output-format=pptx`, `Document::to_pptx`, Python's
  `to_pptx`; experimental): beamer's slides with their text, bullets,
  pictures, tables, links, notes, transitions and media, and overlays
  as appear and disappear effects on click.
* ODT output: running heads that change from page to page as chapter
  fields, chapter opening pages and roman front matter with their own
  page styles (#42, #43, #44); two `enumerate`s in a row are two
  lists, a nested tabular's rows stay in their cell, and heading
  anchors are in the headings (also in HTML and Markdown).
* For programs: typed queries on the language server
  (`Server::completion`, `hover`, `definition`, `references`,
  `symbols`, `diagnostics`, `code_actions`); `retex-fragments`, the
  fragments' document and results for the browser too; the worker's
  confinement on macOS (Seatbelt) and Windows (AppContainer), not yet
  run on those systems.
* `retex --version` of a development build names its commit.

The changes in detail:

* Manual: a section on the worker's confinement ("retex in programs",
  "Confinement") for Linux, macOS and Windows: what a confined build
  can read, write and reach, what a refused file looks like, and how to
  allow a directory; on Windows, the AppContainer's grants, where they
  are listed and how to remove them.
* `retex --version` of a development build (from a Git checkout that is
  not at the version's release tag) names its commit: `retex
  2.3.0+154be04`. Releases, and crates from crates.io, show the version
  alone.
* `retex-lsp`: typed queries for hosts that embed the language server
  in process, without JSON: `Server::completion`, `hover`,
  `definition`, `references`, `symbols`, `diagnostics` and
  `code_actions`, with their own types in `retex_lsp::types`
  (`docs/design/embedding.md`, "API changes after 2.3.0"). Positions
  count characters, whatever encoding the client negotiated. The JSON
  handlers call them, so both answer alike; a hover now has the range
  of what it describes, and `definition` and `references` answer with
  an array of locations.
* `retex-fragments`, a new crate (also `retex::fragments`): the
  document of a batch of fragments (formulas, paragraphs of a given
  width) and the reading of each fragment's page, box and diagnostics
  from the build's log and its `--message-format=json` records. It has
  no dependencies and builds for `wasm32-unknown-unknown`, so a web
  host can typeset fragments with the WebAssembly module
  (`docs/design/embedding.md`, "API changes after 2.3.0").
  `Worker::fragments` uses it and is unchanged.
* Text documents (ODT, DOCX, HTML, Markdown): two numbered lists in a
  row (two `enumerate`s) are two lists, the second counting from its
  own start; it continued the first one's numbers. hyperref's anchor
  of a heading is a bookmark in the heading, where it was at the end
  of the paragraph before it (a line of the table of contents, whose
  link then led there). In the HTML, Markdown and DOCX output, a
  tabular in a cell of a table has its rows in its own table only;
  they were also rows of the outer table. In Markdown, two lists in a
  row are kept apart by an HTML comment, which CommonMark needs.
* DOCX output: the numbers of figures' and tables' captions are
  sequence fields (`SEQ Figure`, `SEQ Table`) with LaTeX's numbers as
  their values, which a reader numbers again when it updates the
  fields.
* DOCX output: running heads and feet, from the ODT's master pages:
  headers and footers of each section (`default`, `even` for the
  left-hand pages, `first` with `w:titlePg` for a chapter's first page
  and the first page), the page number a `PAGE` field, a chapter's or
  section's title that changes from page to page a `STYLEREF` field of
  its heading style, in capitals where TeX's head is; `\frontmatter`'s
  pages numbered in roman numerals and `\mainmatter`'s from 1
  (`w:pgNumType`). The HTML and Markdown output is unchanged.
* DOCX output: the font files that the ODT embeds are embedded,
  obfuscated (ECMA-376 Part 1, 17.8.1) and named in `fontTable.xml`,
  so the text shows in the document's fonts where they are not
  installed (LibreOffice uses the embedded CFF-based OpenType fonts of
  TeX distributions). A chapter that LaTeX starts on
  a right-hand page starts a section on the next odd page
  (`w:type="oddPage"`). lettrine's initials are drop caps
  (`w:framePr w:dropCap`), list labels that are pictures picture
  bullets (`w:numPicBullet`). `cargo xtask ooxml` validates
  `fontTable.xml` too.
* PPTX output (experimental): `-output-format=pptx`, `Document::to_pptx`
  in the library and `to_pptx()` and `.pptx` in `save()` in Python write
  a beamer deck as an Office Open XML presentation, as PowerPoint reads
  it, from the slide model the ODP output is written from (whose output
  is unchanged). A slide master with three layouts and a theme; text
  boxes with TeX's line breaks, baselines, margins and fonts (named, not
  embedded); frame titles as title placeholders; bullets, numbers and
  picture bullets; overlays as appear and disappear effects of the main
  sequence, by shape or by paragraph; tables with their spans and rules;
  PNG and JPEG images as they are, SVG pictures with a PNG image beside
  them; links to URLs and slides; notes pages; transitions and timings;
  movies and sounds embedded, with their loop and mute. `cargo xtask
  ooxml` validates PPTX files' parts too.
* The worker's sandbox (`WorkerConfig::sandbox`) on macOS and Windows,
  not yet tried on those systems (`docs/design/embedding.md`,
  "Confinement (R4)", has the checklist). On macOS the worker sets a
  Seatbelt profile on itself, generated from its rules; on Windows it
  starts its builds in an AppContainer and grants the projects, the
  caches and the TeX trees to it in their access lists. With downloads
  allowed, the Windows container may connect to any port, and
  `Worker::confinement()` is then `FilesOnly`.
* A confined worker may write in the TeX Live packages retex keeps
  beside its cache, so that downloads work in the sandbox.
* ODT output: running heads that show a heading's text (book's
  `CHAPTER 1. A CHAPTER` and `1.1. A SECTION`, `headings` in the other
  classes) are chapter fields, in capitals where TeX's are, and no
  longer only their page numbers (#43). The label of a chapter head
  (`Chapter 1`) is Writer's outline numbering, so that the fields show
  the chapter's number and title; the number in a section's head is
  the heading's (`1.1`, without book's period). The pages that start a
  chapter have a page style of their own when their head and foot
  differ (`plain`'s page number, without titleps's or the class's head,
  #42), as has the first page (in place of the first-page header, which
  Writer repeats after each change of page style). `\frontmatter`'s
  pages are a page style numbered in roman numerals, and the numbers
  restart where `\mainmatter` restarts them (#44).

## 2.3.0 (2026-11-23)

For editors that embed retex: a draft PDF while the passes run, PDF/X
and its print checks as data, and cancelling from another thread.

Highlights since 2.2.0:

* A draft: the PDF of a pass that is not the last, while the next
  passes run (`Progress::Draft`; the `draft` record of
  `--message-format=json`).
* PDF/X in the library (`Retex::pdfx`, `bleed_mm`, `crop_marks`,
  `output_intent`): the PDF/X beside the PDF, its print checks as data
  with their place on the page and in the source and the image file
  (`Document::print_checks`), and the standard's rules
  (`Document::pdfx_rules`); in process and through the worker. The
  `pdfx` and `print_check` records of `--message-format=json`.
* `BuildHandle::canceller`, for an interface's Stop while another
  thread waits for the build.
* SyncTeX: the last paragraph of an included file, and preamble lines.

The changes in detail:

* Draft PDFs, PDF/X and print checks for hosts, as above
  (`docs/design/embedding.md`, "API changes in 2.3.0").
* `BuildHandle::canceller`: a handle that cancels a build from another
  thread while one waits for it (an editor's Stop), for worker builds
  (the worker and its preamble snapshot stay) and `Retex::spawn`.
* `retex-synctex`: a click in the last paragraph of an included file
  (whose lines end in the including file) goes to the included file;
  a preamble line has no place in the PDF (it found the first output
  below it).
* DOCX output (experimental): `-output-format=docx`, `Document::to_docx`
  in the library and `to_docx()` and `.docx` in `save()` in Python write
  the text document as an Office Open XML document, as Word reads it.
  Headings have Word's built-in heading styles (`heading 1` to
  `heading 9`), the title, subtitle, captions and footnotes theirs; lists
  are numbered paragraphs (`numbering.xml`), each list counting from its
  own start; footnotes are notes with LaTeX's symbols as their marks;
  tables have their spans across columns and rows, TeX's rules (their
  thickness, double rules), colortbl's colours, row heights and
  longtable's head as header rows; PNG and JPEG images keep their files,
  formulas and TikZ pictures are SVG pictures with a PNG image beside
  them, lowered by their depth; links, bookmarks, the page and its
  margins, two-column sections, page breaks, tab stops with dotted
  leaders and the language are kept. Fonts are named, not embedded;
  unicode-math's mathematical italic and bold letters are plain letters
  in italic or bold. The parts follow the element order of the ECMA-376
  schemas, which Word requires (`docs/design/ooxml.md`).

## 2.2.0 (2026-11-22)

Hints for bibliographies, better ODT documents (running heads and feet,
small capitals, footnotes), and more of what editors that embed retex
asked for.

Highlights since 2.1.0:

* Hints for `.bib` files in editors and after a build: months, years and
  dates that styles cannot read, DOIs given as links, names separated by
  commas, capitals in titles that sentence-case styles lowercase,
  duplicate keys and missing fields. The hints about a document's text
  are no longer given for `.bib` files.
* ODT output: running heads and feet (the standard page styles,
  fancyhdr, titleps) are the document's header and footer; OpenType
  small capitals are small capitals; babel-french's footnotes are notes;
  `\hyperref[label]{...}` is a link; verbatim text keeps its spaces
  (issues #37 to #40).
* For programs that embed retex: `Retex::spawn` (a build in process with
  a handle), titles of fixes, `retex::render_pdf` and
  `retex_image::decode_rgba8` for previews, and builds the language
  server did not ask for (`Server::start_build`).
* `retex worker`: a newly overlaid editor buffer is always the file that
  is typeset (it was not always, depending on timing).
* The manual's Emacs set-up works (issue #41).

The changes in detail:

* For hosts (`docs/design/embedding.md`, "API changes in 2.2.0"):
  `retex_lsp::server::Server::start_build` for builds the host starts
  itself; a `title` for each fix (`Use \\textbf`), in the library, the
  JSON records and the language server's code actions;
  `retex_image::decode_rgba8` (JPEG included) and `retex::render_pdf`
  for previews of a project's pictures; `Retex::spawn` and `spawn_file`,
  builds in process with the worker's `BuildHandle`. `retex::Fix` and
  `retex_diag::Fix` have one more public field.
* HTML output: tables have colortbl's cell colours, the cells' padding,
  the rows' least heights (as `\\[6pt]` gives them) and a longtable's
  head as `<thead>`. Groundwork for DOCX and PPTX output
  (`docs/design/ooxml.md`): the packages of Office Open XML, and the
  page and table data the writers need.
* Hints for `.bib` files, in the language server, the browser editor
  and at the end of a build (for the project's `.bib` files): duplicate
  keys and fields, entries not closed, unknown entry types, required
  fields missing, a month in words (with a fix to `jan` ... `dec`) or
  not a month, years and dates that styles cannot read, a DOI given as a
  URL, `pp.` in `pages`, `et al.` and commas between names, undefined
  macros, and capitals in titles that sentence-case styles lowercase
  (not with biblatex). The hints about the text of a document
  (straight quotes, `...`, spacing) are given for document sources only
  (`.tex`, `.ltx`, `.latex`, names without an extension); they were
  given for any open file, `.bib` files included.
* `retex worker`: a file overlaid for the first time (an editor's buffer
  of a file just changed) was not always typeset. When the preamble
  snapshot or a page checkpoint had read the project's file of that
  name, the build could reuse it, depending on timing; it now counts as
  changed. A change of whether the main file is overlaid starts a new
  build process.
* `retex worker` finishes the build that runs and the one waiting at
  the end of its standard input, and exits after them; it stopped at
  once, so that a script that sent one request and closed the pipe got
  no result. `shutdown` still ends it at once.
* Manual, Emacs set-up (issue 41): the eglot entry is added in
  `with-eval-after-load 'eglot`, since `eglot-server-programs` is not
  defined before eglot is loaded (the snippet stopped the init file with
  `void-variable`), and `eglot-ensure` on `latex-mode-hook` and
  `LaTeX-mode-hook` starts the server for `.tex` files. The manual
  also says what eglot then shows and when (hints as one types, the
  build's errors after saving), the keys of fixes, definitions,
  references and completion, and how to check that the server runs.
* ODT and HTML output: small capitals of OpenType fonts
  (`\textsc` with kpfonts, fontspec's `Letters=SmallCaps`) are the
  lowercase letters in a style with small capitals
  (`fo:font-variant="small-caps"`); they were lowercase letters (#37).
  The glyphs that the fonts' `smcp` and `pcap` features put for the
  letters are told from the letters' own glyphs.
* ODT output: footnotes whose text sets its own number (babel-french's
  `1. Text`) are notes at their marks, without the number; they were
  paragraphs where TeX put them, and the paragraph a page break
  interrupted was then cut into a paragraph per line (#38). The page
  number in the foot of a page that interrupts a paragraph is no longer
  text of that paragraph.
* ODT output: running heads and feet are the header and footer of the
  page (#39, #40). They were left out but for page numbers, and the
  parts of fancyhdr's head and foot, set as paragraphs, were text of the
  body. Each page's head and foot line is cut into parts at the left,
  centre and right of the text block (tab stops), page numbers as
  fields; the parts that most pages have are the header's or footer's,
  or their page numbers only where the text changes from page to page
  (the standard classes' `headings`). Odd and even pages that differ
  (fancyhdr's `LE`, `RO`) give a header or footer for left pages, a
  first page that differs (`\thispagestyle{plain}`) one for the first
  page. This covers fancyhdr, titleps and titlesec's page styles,
  scrlayer-scrpage, `myheadings` and `plain`. The rules under a head
  and over a foot are not converted.
* ODT, HTML and Markdown output: hyperref's `\hyperref[label]{text}`
  is a link to the label; its text was plain text.
* ODT, HTML and Markdown output: verbatim text keeps its runs of spaces
  (a space per character width of the monospaced font); they were one
  space, or a tab where they were wide.

## 2.1.0 (2026-11-22)

retex 2.1 is a release for programs that embed retex, editors first,
after the requests of an editor that integrates it
(`docs/design/embedding.md`). Documents typeset as with 2.0.0.

Highlights since 2.0.0:

* A worker process for editors (`retex worker`, `retex::Worker`):
  rebuilds from the snapshot of the preamble (tens of milliseconds
  after a change in the body), unsaved buffers typeset without being
  written to the project, builds cancelled on request or by a newer
  one, and, on Linux, an optional Landlock sandbox.
* Fragments: formulas and short texts on tight pages, with their
  metrics and diagnostics.
* The library returns SyncTeX data, the symbols of the language server,
  the files a build wrote and progress, also for failed builds, and
  builds can be cancelled. `retex-synctex` reads SyncTeX data.

The changes in detail:

* Library (`retex::Retex`, `docs/design/embedding.md`): SyncTeX data
  (`synctex`), the language server's `symbols` record (`symbols`) and
  the other files a build wrote (`Document::written`), also for a
  failed build (`compile_outcome`, `compile_file_outcome`); the fixes
  and end column of diagnostics (`Diagnostic::fixes`, `end_column`);
  progress as a callback (`on_progress`: passes, pages, files, steps
  between passes); the engine's identity (`identity`), `halt_on_error`,
  images drawn as boxes (`draft_images`), and `retex::clean` for the
  build files of a document. `Diagnostic` has two more public fields.
  Library builds no longer start their progress records with the last
  build's pass.
* A worker process for editors (`retex worker`, and `retex::Worker` in
  Rust; `docs/design/embedding.md`): builds of a project on request,
  JSON lines in and out. It keeps the preamble snapshot and page
  checkpoints of `--watch` between builds (a change in the body
  rebuilds in tens of milliseconds), overlays unsaved buffers on the
  project's files without writing them (`.retex/overlay/`), and cancels
  a build at once (a new build cancels the running one). Errors and
  SyncTeX name overlaid files as the project's. A program that embeds
  retex can run the worker from its own executable
  (`retex::worker_entry`).
* Fragments (`Worker::fragments`): formulas and short texts after a
  preamble, each on a tight page of its own with its width, height and
  depth and its own diagnostics. After the first call, 50 display
  formulas take about 130 ms.
* A worker can be confined (`WorkerConfig::sandbox`, Linux only):
  Landlock rules let its builds and the programs they run write only in
  the projects and retex's cache, read only there, in the system's
  directories and the TeX trees, and connect only for package
  downloads. The shell escape is off in a confined worker.
* A file that exists but cannot be read is not found, as with
  kpathsea; `\input` read it as empty.
* Library builds can be cancelled from another thread
  (`Retex::cancel_token`, `Outcome::cancelled`): TeX stops at the end of
  the macro it expands, and no further pass or tool runs.
* `retex-synctex`, a new crate (also `retex::synctex`): reads SyncTeX
  data, plain or compressed, from a source line to the rectangles of its
  text in the PDF (`forward`) and from a point of a page to its source
  line (`inverse`), with the browser editor's heuristics; file names as
  the document gives them. Pure Rust, for the browser too. A library
  build of a document given as text names it relatively
  (`document.tex`), in SyncTeX as in its messages.
* The crates hosts link into the browser's WebAssembly
  (`wasm32-unknown-unknown`: retex-lsp, retex-diag, retex-highlight,
  retex-svg, retex-image, and retex-pdf, retex-kpath and retex-font
  under them) no longer start threads or read the clock there; they
  did on paths written for WASI only. `cargo xtask ci` checks them for
  that target.

## 2.0.0 (2026-11-22)

retex 2.0 typesets documents written for pdflatex as well as those
written for lualatex. Since 2.0.0-beta.4: fixes from a triage of the
test corpus, which now has 640 of its 647 documents for lualatex
identical to lualatex's on every page, and 52 of its 111 documents for
pdflatex identical to pdflatex's (602 and 44 before the triage). The details of
the pre-releases are in their sections below.

Highlights since 1.9.2:

* `--compat=pdflatex`: documents written for pdflatex (most arXiv
  papers, 8-bit `inputenc`, pdfTeX's primitives) typeset as pdflatex
  typesets them: pdfTeX's primitives and no Lua, the input read as
  bytes, pdflatex's format with every language of TeX Live, TeX82's
  hyphenation, ligatures and kerns, font expansion, and the PDF and the
  log as pdfTeX writes them. Without `--compat`, a document written for
  pdflatex (an editor's `% !TEX program` line, latexmk's `$pdf_mode`,
  arXiv's `00README.json`, or traces of pdfTeX only) runs in this mode,
  and retex run as `pdflatex` or `pdftex` is in it too.
* Variable fonts (luaotfload's `axis=` and `instance=`), with
  lualatex's widths and metrics, and lua-typo.
* JPEG XL images (`.jxl`), CMYK ones included.
* Closer to lualatex: ligatures across hyphenation points, the placement
  of included PDF pages, local boxes (gregoriotex's scores), font
  expansion in line breaking, extensible delimiters and bitmap fonts.
* TeX Live 2026: its ACM templates with tagging, biblatex styles and
  fonts, as a survey of its documentation found them; a Neovim plugin.
* ODT output: tables (longtable, tabularray), the table of contents with
  hyperref, and paragraphs across page breaks.

Since 2.0.0-beta.4:

* `--compat=pdflatex` logs closer to pdflatex's: the codes 128 to 255
  print as they are (TeX Live makes the pdfTeX formats with
  `cp227.tcx`); an encoding file is noted when it is read, at its font's
  first use (`[1{…/pdftex.map}{…/lm-ec.enc}]`); an included image's
  note has a space before it; the list of embedded fonts wraps as
  pdfTeX wraps it; missing characters are reported without their
  Unicode value; `\showbox` shows no directions, local paragraph nodes
  or discretionary penalties, kerns and discretionaries as TeX82 shows
  them (`\kern 0.3`, `\discretionary replacing 2`), and interword
  glue as `\glue` unless `\spaceskip` is set; `autoexpand` gives no
  warning. Six of the nine pdfTeX-mode tests now have identical logs.

* `--compat=pdflatex`: `\/` right after an explicit hyphen or dash in a
  paragraph adds no italic correction, as in pdfTeX, where the empty discretionary that
  follows the hyphen is already there. amsmath's `\eqref` after `--`
  (`(1)--(2)`) added a kern of 0.33pt, which changed line breaks
  (arXiv 1710.08697v1).

* `--compat=pdflatex`: the letters of `\patterns` are stored by their
  `\lccode`, as TeX stores them. ruhyphen writes the Russian patterns
  in KOI8-R and maps them to T2A through the `\lccode`s of the KOI8
  bytes, so retex's pdflatex format had no usable Russian patterns (and
  only part of the Ukrainian and Bulgarian ones), and Russian text was
  not hyphenated (arXiv 1911.08425v14: 24 of 25 pages differed). The
  formats in retex's cache are made again.

* TFM fonts in compatibility mode: a ligature spanning two hyphenation
  points (`suf-f-i-cient` in British English, misspelled `coefficent`)
  is formed, as LuaTeX forms it: the first discretionary gets the whole
  ligature (`{f-|ﬁ|ﬃ}`). LuaTeX adds a second, linked discretionary
  for a break after `ff`; retex drops that break point. retex formed no
  ligature, and such lines were 0.3pt wider (arXiv 2112.02903v2,
  2201.02545v4).

* Local boxes (`\localleftbox`, `\localrightbox`) as in LuaTeX: a line
  gets the left box in force where it starts and the right box in force
  where it ends, and the line breaker counts their widths. retex put the
  boxes of the last change within a line into that line and did not
  count them, so gregoriotex scores (whose clef and custos are local
  boxes) broke differently and had overfull lines. The `local_par`
  node fields (`box_left`, `box_left_width`, `pen_inter`, …) are
  readable from Lua.
* The `finish_pdffile` callback is called, after the last page and
  before the PDF is finished. gregoriotex writes its `.gaux` file there,
  so its second pass never ran.

* Included PDF pages are placed as LuaTeX and pdfTeX place them: the
  position plus the page's box offset is rounded once, so the remainder
  of the position's rounding goes into the offset (a `/CropBox` at
  51.0228 gives −51.022 or −51.023 depending on where the figure is),
  with the offset in scaled points first (81.5885 gives −81.588).
  retex rounded the two separately, and figures with fractional boxes
  were often 0.001 bp off, which changed antialiased pixels
  (arXiv 1902.06211v1, 2006.00170v2, 2008.01690v1 and others).
* OpenType ligatures across two hyphenation points, as in misspelled
  words that hyphenate `suf-f-i-cently` (luaotfload's node mode,
  observed): a ligature made by one substitution (Latin Modern's `ﬄ`)
  drops the second discretionary; one made from another ligature
  (`ﬀ` and `i` giving `ﬃ`) is not formed, the `ﬀ` ends the first
  discretionary and the second one moves into its post-break and
  replacement lists. retex shaped the letters without ligatures, so
  such lines were a few tenths of a point wider (arXiv 1606.05473v1,
  2112.02903v2, 2201.02545v4, 2401.05794v2, 2501.18277v1).
* An explicit hyphen right after a formula or a kern is kerned with
  the letter after it in node mode (`$\varepsilon$-\TeX` in Linux
  Libertine), as by luaotfload; retex shaped the hyphen on its own
  (xstring manual).
* Bitmap fonts: the widths of their Type 3 fonts are the TeX widths
  divided by the font matrix as written, as in LuaTeX and pdfTeX
  (bbm10's `2` is 50.06 pixels, where 600 dpi gives 50.04), and with
  `--compat=pdflatex` the text after a bitmap glyph is placed from that
  width, as pdfTeX places it. A `]` after `\mathbbm 2` was a fraction
  of a point off (arXiv 2112.13290v1).
* Font expansion in compatibility mode (`--compat=lualatex`): when the
  fonts can stretch or shrink a line to its width, LuaTeX's line breaker
  still leaves half a step of the fonts to the glue, as pdfTeX's does.
  A line without stretchable glue (a URL broken across lines) is then
  infeasible, and LuaTeX breaks the paragraph elsewhere. retex accepted
  such lines with badness 0, so URLs in acmart's references broke after
  `[https:` where lualatex's did not (arXiv 2007.09884v1, 2206.05922v2,
  2404.01865v2, 2503.15100v1).
* Font expansion of lines whose infinitely stretchable glue adds up to
  nothing, as in the centred colophon of yathesis (`\leftskip` plus
  .5fil, `\rightskip` plus −.5fil): their fonts are expanded, as in
  LuaTeX. retex left them unexpanded, because the line had some glue
  of order fil.
* Extensible delimiters of TFM fonts have LuaTeX's width, that of their
  widest piece, and with `--compat=pdflatex` TeX82's dimensions (the
  width of the repeated piece, the height of the topmost piece and the
  rest in the depth). mathabx's large right parenthesis was 2pt
  narrower than lualatex's, so whatever followed a `\right)` shifted
  (arXiv 2006.01070v1, 2504.15177v1).
* Bitmap fonts (Metafont fonts through PK files, as ifsym's) at a size
  other than their design size are drawn as LuaTeX and pdfTeX draw
  them: the rasters of the PK file at the scaled resolution, with the
  font matrix and widths of `pkresolution`. The corresponding author's
  envelope of llncs papers (`\textsuperscript{(\Letter)}`) was drawn
  at 10pt instead of lualatex's smaller symbol (arXiv 2501.02227v3,
  2605.15294v1).
* PNG images with transparency larger than 134 million pixels are
  embedded again: they are decoded and compressed row by row, so the
  decoded image is never in memory (a 21192 × 13104 plot with alpha in
  an arXiv paper, 1.1 GB decoded, takes 145 MB). retex skipped them
  with "image too large" since the size check of 1.8.0.
* Variable TrueType fonts in compatibility mode (`--compat=lualatex`):
  the outlines are luaotfload's for fonts with an `avar` table and for
  composite glyphs too. luaotfload ignores `avar` for outlines as for
  widths, and makes a composite one outline, its components varied at
  the font's offsets, rounded across the components. EB Garamond VF at
  weight 450 is now identical to lualatex's (its `i` and accented
  letters, and every glyph, were 1 or 2 units off).
* With a distribution's TeX Live (Debian, Ubuntu, Fedora, Arch), the
  question about a missing TeX Live package names the system's package
  manager command first (`sudo apt install texlive-science`), and Enter
  declines retex's own download. This suits the older TeX Live years
  that distributions package (TeX Live 2023 in Ubuntu 24.04).
* Box specifications skip spaces and `\relax` before their keywords
  (`attr`, `to`, `spread`, `dir`), as LuaTeX does: gregoriotex writes
  `\hbox attr N=V\relax attr N=V\relax {}` for an alteration, and its
  scores stopped with "Missing { inserted". (The score of GregorioRef
  now compiles; its line breaks still differ from lualatex's.)
* `\directlua` keeps small chunks compiled: LaTeX's tagging code runs
  the same ones many times (179,000 calls in a pass of tocloft's
  documentation, 2% faster).
* A list callback (`hpack_filter`, `pre_linebreak_filter`, ...) that
  returns nil leaves an empty list without freeing the nodes it got: it
  may have freed them itself, and nil is the head of the empty list it
  made. retex freed them again and stopped with "attempt to double-free
  whatsit node" (luatexja with l3doc's `syntax` environment: the
  documentation of circledtext, chinesechess, joinbox, pascaltriangle).
* `tex.parshape` gives the lines of `\parshape` as `{indent, length}`
  pairs, as in LuaTeX; it was always nil.
* A Neovim plugin (Neovim 0.11 and later), in `lua/retex/`: the
  repository installs with vim.pack or lazy.nvim, and
  `require('retex').setup()` starts `retex lsp` for TeX files with a
  completion as one types. The list follows typing and deleting, keys
  in an argument are matched fuzzily, and citations show their first
  author, title and year, with the full reference, in colour, under the
  list. The manual's "The Neovim plugin" describes its options.
* `font.setfont`: a font defined from a Lua table at the identifier
  that `font.nextid` gave, or replacing a font, as in LuaTeX. The
  typewriter package's virtual fonts stopped the document.
* `\pdfmapfile` and `\pdfmapline` no longer make a document run as
  pdfTeX's: font maps serve both engines (luatex85 defines them for
  LuaTeX). countriesofeurope's documentation took pdfTeX's branch.
* ODT output with hyperref: the entries of the table of contents and of
  the lists of figures and tables, the pages of an index, `\pageref` and
  `\hyperlink` are links (#35). Their targets are bookmarks at
  hyperref's anchors (headings, numbered or not, floats, `\hypertarget`,
  the top of each page), kept where a link goes to them. The HTML and
  Markdown outputs get the same links. A bookmark before the first
  paragraph was lost, and a bookmark name is now used once.
* ODT, HTML and Markdown output: tabulars of LaTeX 2026-06-01 and later
  are tables again (#34). That release sets tabulars in text instead of
  in mathematics, where the support code found them, so that their rows
  became lines of a paragraph and their rules a picture. A tabular is
  now marked once its box is built, with either LaTeX.
* ODT output, tables: a longtable (and xltabular) is one table, its
  head Writer's repeated header rows, its caption a paragraph before it;
  tabularray's spans (`\SetCell[c=2]`) and `hlines`/`vlines` are spans
  and borders; colortbl's `\rowcolor` and `\cellcolor` are cell
  backgrounds; booktabs' rules keep their thickness; rows are at least
  as tall as TeX's (`\\[12pt]` included); paragraph columns (`p`, `m`,
  `X`) and tabularray's cells keep their space between text and
  borders (`\tabcolsep`, `leftsep`, `rightsep`, less 1pt for Writer's
  slightly wider words). An empty
  cell no longer gets double vertical borders, a table in a minipage is
  no longer converted twice, and makecell's lines are lines of the cell
  instead of a table in it.
* `tests/odt/tables.tex`: a document of tables (tabular and its
  packages) for the ODT output, compared case by case with the PDF.

## 2.0.0-beta.4 (2026-11-19)

The fourth pre-release of retex 2.0: fixes for issues reported on
beta.3, and for packages of TeX Live 2026 that a survey of its
documentation found failing with retex.

Highlights since 2.0.0-beta.3:

* The ACM templates of TeX Live 2026 with tagging (luamml) compile:
  display math stayed inline after a Lua call, and `\end{equation}`
  stopped.
* biber: the `.bbl` format follows the installed biblatex; the name
  parts that styles declare (biblatex-fiwi, biblatex-oxref), regex
  groups in source maps (biblatex-chicago) and `@preamble` (biblatex-dw).
* Fonts are found as luaotfload finds them (file names in any case,
  families without a regular face), and documents are no longer run in
  pdfTeX mode for text in verbatim environments or comments.
* pyluatex works with `--shell-escape`, on Windows too, where retex ran
  no shell-escape command at all; `--watch` follows `.bib` files.
* ODT output: `\cleardoublepage` and tabularray's tables.

* biber: the `.bbl` file has the format version of the installed
  biblatex (`\blx@bblversion` of `biblatex.sty`), so that an older
  biblatex no longer reports "wrong format version" (#30); a change of
  biblatex makes biber run again.
* biber: an error in an entry is reported once per refsection that
  cites it, as biber reports it, followed by biber's warning that the
  cited entry was not created (#28). It was reported in every
  refsection.
* `--watch` also rebuilds when a `.bib` file or BibTeX style changes
  (#29).
* biber's "characters of junk seen at toplevel" is reported as text
  outside the entries, at the line where the text starts (biber names
  the line of the next entry), with a remedy; an invisible character
  there (a zero-width joiner) is named by its code point (#33).
* Messages of classes and packages that write their markup out
  (`\texttt {\textbackslash milestone}`) show the text (`\milestone`),
  without the doubled final period (#31).
* A page too tall because of a table gets advice for tables (longtable,
  xltabular or longtblr, or two tables) instead of scaling an image
  (#32).
* Shell escape on Windows: the commands that `os.execute`, `io.popen`
  and `os.spawn` run get their environment (`os.setenv`,
  `TEXMF_OUTPUT_DIRECTORY`) and their directory in the syntax of
  cmd.exe, which runs them there. retex put POSIX shell commands
  (`export`, `unset`, `cd '…'`) before every command line, which cmd.exe
  rejects, so no command could run. In restricted mode the arguments are
  quoted with double quotes, as TeX Live documents for Windows. `os.type`
  and `os.name` are `windows` there, as in LuaTeX; pyluatex depends on
  it to start Python with `start /B` (#27).
* `tex.nest[i].mode` can be set, as in LuaTeX. luamml (the MathML of
  tagged PDF, `\DocumentMetadata{testphase=latest}` with unicode-math)
  sets the mode of a display back after `tex.runtoks` closes a math
  group in it; retex ignored the assignment, the display became inline
  math, and `\end{equation}` stopped with "You can't use `\eqno' in math
  mode". This affected the ACM templates of TeX Live 2026.
* `tex.forcehmode` starts a paragraph in vertical mode, as in LuaTeX.
  The LaTeX kernel calls it for `\textquotesingle`, `\textasciigrave`
  and `\textquotedbl` in the TU encoding; at the start of a paragraph
  these commands stopped the document.
* Font lookup as luaotfload's: a font file is found whatever the case
  of its name (`TexGyreTermesX-regular.otf`, as asmejour and asmeconf
  ask), a `name:` request that names a file finds the file
  (unicodefonttable), and a family without a regular member takes the
  member nearest in weight, of the requested slant (culmus's Frank Ruehl
  CLM: Medium and MediumOblique). The font name index is rebuilt once,
  in a new format.
* The choice between LuaTeX and pdfTeX no longer counts the text of
  verbatim environments (`verbatim`, `lstlisting`, `minted`,
  `filecontents` and others), the macro code of a `.dtx` file, or bytes
  that are not UTF-8 in comments; lua-unicode-math, luamplib, lua-ul and
  other LuaTeX-only packages count for LuaTeX. Documents such as the
  LaTeX news (`ltnews03.tex`) and booklet's `.dtx` ran in pdfTeX mode
  and failed there.
* biber: the name parts of the data model (`truefamily` and `truegiven`
  of biblatex-fiwi, biblatex-oxref's) are name parts, written and hashed
  in the data model's order, with `fullhashraw` over all of them;
  `$1` in a source map's field value is the group of the map's last
  match (biblatex-chicago); `@preamble` is written as `\preamble`
  (biblatex-dw's `\BibTeX`); entry options are written in alphabetical
  order; and a short name made by a source map has no full hashes. These
  documents stopped with errors from keyval or xkeyval, "formula not
  closed" or an undefined `\BibTeX`.
* An EPS figure that the document writes itself (with `filecontents`)
  into retex's directory for auxiliary files is converted there by
  epstopdf's `repstopdf`, where the figure is (the graphics bundle's
  `grfguide.tex`: "file `a-eps-converted-to.pdf` not found").
* makeindex: nomentbl's list of symbols is made with `nomentbl.ist`, and
  doc's style `gind.ist` is used only for entries in doc's format
  (keytheorems' manual indexes with tcolorbox in makeindex's own
  format, and stopped on a `_` outside a formula).
* The hints about the source no longer read the lines after
  `\end{document}`, which TeX ignores. Packages named there were counted
  as loaded after hyperref (#24).
* pyluatex works with `--shell-escape` (#27). The second pass
  resumed from the preamble snapshot with the connection to pyluatex's
  Python process, which the first pass had already closed, and every
  `\py` failed. A preamble that leaves a luasocket connection open now
  takes no snapshot: each pass runs in full, starts its own Python
  process and connects to it, as lualatex does when run several times.
* ODT output: tabularray's tables (`tblr`, `longtblr`) are tables, their
  cells side by side in rows (#25). They were paragraphs, one per cell.
  Their rules and cells spanning columns are not converted yet.
* A table or box as wide as the line that the paragraph's indent pushes
  into the margin (a `tabularx` of `\textwidth` at the start of a
  paragraph) is reported as such, with `\noindent` as the remedy (#25).
  The message named an image or box and suggested `\includegraphics`.
* ODT output: the text after `\cleardoublepage` in a two-sided document
  starts a page, a right-hand one (#26). The empty page before it made
  the conversion forget the page break, and the text ran on in the same
  page.

## 2.0.0-beta.3 (2026-11-18)

The third pre-release of retex 2.0, for two requests from users:
variable fonts and the lua-typo package, both with lualatex.

Highlights since 2.0.0-beta.2:

* Variable fonts: luaotfload's `axis={wght=700}` and `instance=Bold`
  (through fontspec's `RawFeature`) select an instance of a font with
  TrueType or CFF2 outlines, with lualatex's widths and metrics, in node
  mode and with `Renderer=HarfBuzz`. With `--compat=lualatex` the
  embedded outlines are lualatex's too (the gate's
  `fonts-graphics/variable-fonts.tex` is identical); the default mode
  embeds the OpenType specification's outlines, at the same positions.
* lua-typo runs and marks what lualatex marks: slnunicode's
  `unicode.utf8` pattern functions, and luaotfload's
  `set_colorhandler` for luacolor.
* A PDF that cannot be finished is an error with exit status 1, and no
  truncated file is left behind.


* `unicode.utf8` has the pattern functions of LuaTeX's slnunicode
  (`find`, `match`, `gmatch`, `gfind`, `gsub`, and `reverse`, `rep`,
  `format`, `dump`): Lua's patterns over UTF-8 characters, with byte
  positions and Unicode's character classes. lua-typo stopped at its
  first check without them; babel's transforms, selnolig, luavlna and
  gregoriotex use them too.
* A PDF that cannot be finished (a font that cannot be embedded) is an
  error: no PDF is left behind and the exit status is 1, in compatibility
  mode as well (it was a warning, a truncated file and status 0).
* Variable fonts with TrueType or CFF2 outlines: luaotfload's `axis={wght=700}`
  and `instance=Bold` (fontspec's `RawFeature`) select an instance, whose
  outlines (`gvar`), widths (`HVAR` or the phantom points) and metrics
  (`MVAR`) are computed and embedded as a font of its own, named as
  LuaTeX names it (`JunicodeVF-Regular:3`). They are luaotfload's in node
  mode and HarfBuzz's with `Renderer=HarfBuzz`, which also varies the
  kerns. File names with brackets (`Ubuntu[wdth,wght].ttf`) and axis
  lists with commas are read. The gate's
  `fonts-graphics/variable-fonts.tex` (Junicode VF and Pennstander VF,
  from TeX Live) is identical to lualatex's. A font with CFF2 outlines
  is embedded as LuaTeX embeds it, as a CID-keyed CFF font at its
  location (or the default one), with the blends evaluated and every
  operand rounded (identical to lualatex's for Cantarell VF, with or
  without a request, in node mode and with HarfBuzz). In retex's default
  mode, an instance's TrueType outlines are embedded as the OpenType
  specification computes them (each point rounded on its own, where
  luaotfload's rounding lets errors of up to about 10 units add up along
  a contour); `--compat=lualatex` embeds luaotfload's. The metrics are
  luaotfload's in both modes. A request naming an axis luaotfload
  ignores (a tag in capitals) gives a warning in the default mode.
  Open: the kerns luaotfload varies in node mode (retex keeps the
  default instance's); with HarfBuzz and two axes at work, a point of
  some glyphs may be a unit off.
* luaotfload's `set_colorhandler`: with luacolor (which lua-typo loads),
  a font's `Color` is luacolor's attribute on its glyphs, as with
  lualatex; such text was black.

## 2.0.0-beta.2 (2026-11-16)

The second pre-release of retex 2.0. retex now runs a document written
for pdflatex as pdflatex without being asked, and the pdfTeX mode comes
closer to pdflatex's output: of 227 corpus documents compiled with
pdflatex, 86 are identical on every page (73 in beta.1), and 79% of all
pages (77%).

Highlights since 2.0.0-beta.1:

* Without `--compat`, a document written for pdflatex runs in the pdfTeX
  mode: an editor's `% !TEX program` line, `$pdf_mode` in `latexmkrc` or
  arXiv's `00README.json` say so, or traces of pdfTeX only (an 8-bit
  `inputenc`, `\DeclareUnicodeCharacter`, a pdfTeX primitive lualatex
  lacks). The summary line and the JSON output give the reason. A
  document whose first pass stops at such a primitive runs again as
  pdflatex, and later builds start so.
* Run as `pdflatex` or `pdftex` (a link), retex is in the pdfTeX mode,
  with pdflatex's search paths and log.
* pdfTeX mode: lines break and justify as pdflatex's (glue set ratios in
  double precision, pdfTeX's rules for font expansion), and kerns are
  those TeX82 makes (around braces in hyphenated words, before Times'
  `fi` ligature).
* The Debian package of a pre-release has a version that sorts before
  the release (`2.0.0~beta.2`).


* Run under the name `pdflatex` or `pdftex` (a link), retex is in the
  pdfTeX mode with one pass, and loads the format of that name (`pdftex`
  is made from TeX Live's `pdfetex.ini`). kpathsea's program is then
  `pdflatex`, for the search paths texmf.cnf sets for it.
* The default mode runs a document written for pdflatex in the pdfTeX
  mode: one with an editor's `% !TEX program = pdflatex` line, `$pdf_mode
  = 1` in its `latexmkrc`, arXiv's `00README.json` naming pdflatex, or,
  without such a request, traces of pdfTeX only (an 8-bit `inputenc`,
  bytes that are not UTF-8, `\DeclareUnicodeCharacter`, xy-pic's PDF
  driver, `\pdfoutput=1` before the class, a pdfTeX primitive that
  lualatex lacks). The summary line and the JSON `finished` record name
  the reason (`as pdflatex (\usepackage[latin1]{inputenc}, paper.tex:3)`).
  A document without such signals whose first pass stops at a pdfTeX
  primitive lualatex lacks (in a style file of its own, say) runs again
  as pdflatex, and later builds start so (the choice is kept in
  `.retex/`).
* pdfTeX mode: the log has pdflatex's lines after the banner (`entering
  extended mode`, `\write18`, `%&-line parsing`), its statistics heading,
  and the list of embedded fonts cut at 79 characters.
* pdfTeX mode: justification as pdfTeX's. Glue set ratios are kept in
  double precision (some words were 1sp off). With font expansion, font
  kerns count in a line's stretch and shrink, also those in the text of
  an unbroken discretionary, but only between two characters of TeX82's
  list (where hyphenation puts the character before a kern into the
  discretionary); when expansion can take up a whole shortfall, the line
  breaker leaves half a step of the font stretch to the glue. Lines then
  break and expand as pdflatex's. `\tracingparagraphs` prints `via @@n`
  as TeX82.
* pdfTeX mode: a word hyphenated in the second pass of line breaking
  gets the font kerns a brace had kept out, within it and with the
  characters next to it (`{Snyder},`, common in bibliographies, or
  `{`}{Y}esterday`), as TeX82 rebuilds such a word.
* pdfTeX mode: the kern before a ligature is the one before its first
  character, as TeX82 chooses it before the ligature forms: Times' `office`
  and `Sheffield` get their `f`-`f` kern.

## 2.0.0-beta.1 (2026-11-15)

The first pre-release of retex 2.0, the version that typesets documents
written for pdflatex. `--compat=pdflatex` gives pdfTeX's identity,
8-bit input, pdflatex's format and the PDF pdflatex writes; the manual's
section *retex and pdflatex* describes it.

Highlights since 1.9.2:

* `--compat=pdflatex`: documents written for pdflatex (most arXiv
  papers, 8-bit `inputenc`, pdfTeX's primitives) typeset as pdflatex
  typesets them: pdfTeX's primitives and no Lua, the input read as
  bytes, pdflatex's format with every language of TeX Live, TeX82's
  hyphenation, ligatures and kerns, and text, fonts, font expansion and
  dates written to the PDF as pdfTeX writes them. Of 227 corpus
  documents compiled with pdflatex, 73 are identical on every page, and
  77% of all pages.
* JPEG XL images (`.jxl`), CMYK ones included.
* ODT: `quote` paragraphs across page breaks keep their margins, and
  tabulars their width (#20, #21).
* `\IfFileExists{/dev/null}` is true, so ifplatform and minted v2 see a
  Unix system (tcolorbox's poster example stopped).
* An EPS figure that was not converted says so, and why.

* ODT: a paragraph that a page break interrupts keeps the right margin of
  its environment (`quote`, `quotation`); it was set to the full text
  width (#20). A tabular that is not centred keeps its width at its
  indent; it was stretched to the text width (#21).

* JPEG XL images (`.jxl`), which lualatex refuses and PDF cannot embed
  yet: a file transcoded losslessly from a JPEG is embedded as that
  JPEG, byte for byte; the others are decoded (first frame, orientation
  applied, sRGB, or DeviceCMYK for CMYK images), lossy ones written as
  JPEG and lossless ones as Flate data (16 bits when deeper than 8), with transparency as a soft
  mask. graphicx finds `.jxl` files without their extension. The decoder
  (about 1.8 MB) is the cargo feature `jxl`, on by default; the browser
  version is built without it.
* An EPS figure that was not converted says so ("the figure fig.eps was
  not converted to PDF"), with the cause: epstopdf converts EPS figures
  with Ghostscript, and the build says when Ghostscript is not
  installed. It said that `fig-eps-converted-to.pdf` was in no package
  of TeX Live.
* The hint about straight double quotes, and the other text hints, no
  longer look into typewriter text: `\texttt{key = "value"}`,
  `{\ttfamily …}`, `{\tt …}` and `\lstinline|…|` mean their quotes.
* `--compat=pdflatex`: the mark primitives (`\topmark`, `\firstmark`,
  `\botmark`, `\splitfirstmark`, `\splitbotmark`) and
  `\pdfoptionpdfminorversion` exist, as in pdfTeX (542 primitives, all
  but e-TeX's TeX--XeT); REVTeX copies the marks, and documents lost most
  of their pages without them. `\write18` runs its command line as
  pdfTeX does (restricted mode: the allowed programs only), with
  pdfTeX's `runsystem(…)` log line, so that EPS figures are converted
  with `repstopdf`.
* `--compat=pdflatex`: text is positioned in the PDF as pdfTeX positions
  it (adjustments within a line rounded to the nearest thousandth of the
  font size, font sizes with four decimals, a line going on after a
  change of font or of colour, Type 1 widths in thousandths of the size
  as written, a move of more than 32767 units starting the line again),
  so that more pages match pdflatex's: 10 of the 11 documents of
  `tests/pdftex/` have pdflatex's pages (microtype's font expansion is
  left).
* `--compat=pdflatex`: character protrusion stops at glue, as pdfTeX's
  does (LuaTeX passes over an empty `\hskip0pt`): a section number,
  which LaTeX sets after such a skip, no longer protrudes into the
  margin. microtype's document of `tests/pdftex/` goes from 14781
  differing pixels to 3090; the rest comes from font expansion, whose
  glyph positions differ from pdfTeX's by a few sp.
* `--compat=pdflatex`: text placed as pdfTeX places it. Its `TJ`
  adjustments come from a cursor it keeps in whole scaled points, with
  each glyph's width and each adjustment rounded its own way (observed
  with plain pdftex); lines start with `Td` from the previous line. An
  arXiv paper in Times goes from 12 differing pages to none, and 5 of a
  sample of 17 corpus documents are now identical to pdflatex's.
* Faster: the hyphenation languages of a format are read when first
  used. pdflatex's format holds every language of TeX Live, and building
  them took 270 ms of each pass (a 37-page paper: 2.9 s to 1.8 s).
* `--compat=pdflatex`: dates and the Info dictionary as pdflatex's.
  `SOURCE_DATE_EPOCH` gives the PDF dates, in UTC; `\time`, `\day`, ...
  take it (in UTC) only with `FORCE_SOURCE_DATE=1`, the clock otherwise
  (retex took it in local time, as LuaTeX: a running head showed 23:13
  for 22:13). The Info dictionary has pdfTeX's producer and banner, one
  entry a line.
* `\IfFileExists{/dev/null}` is true, as with kpathsea (any readable file
  that is not a directory): ifplatform took Unix for Windows, and
  minted v2 ran Windows commands (tcolorbox's poster example stopped).
* `--compat=pdflatex`: delimiters are looked for in the fonts of the
  current size and then of the larger ones, as in TeX82: a `\left(` in a
  script-style numerator is cmr10's `(`, where LuaTeX's rule took a
  taller cmex variant (arXiv 2410.02796v1 got a sixth page).
* `--compat=pdflatex`: a font is loaded once per name and size, as in
  TeX82, so a `\hyphenchar` set through one `\font` holds for the others
  (LaTeX's `-1` for typewriter fonts: forest's documentation hyphenated
  its code listings and had a page more).
* `--compat=pdflatex`: a JPEG's JFIF resolution comes before its Exif
  one (units 0 meaning 72 dpi), as in pdflatex; arXiv 1705.05055v3's
  figures were smaller and the paper a page shorter.
* `--compat=pdflatex`: no hyphenation in boxes, unbroken hyphenation
  points leave their replacement text in the line, `\/` after a
  ligature is the ligature's italic correction (`''` in italics), and a
  link broken across lines gets `\pdflinkmargin` on every part, as in
  pdflatex.
* `--compat=pdflatex`: `/Widths` as pdfTeX writes them: thousandths of
  the size pdfTeX takes (cmbxti10's "A" is 865.5), the widths of unused
  codes in the range, no space before the bracket; byte 127 is written as
  it is.
* `--compat=pdflatex`: words hyphenated as TeX82 chooses them: at most
  the first word after each glue, and only when a glue, a penalty or the
  like follows it (LuaTeX also hyphenates words after a formula, as in
  `KLS$_{-}$Pythagorean$_{-}$Theorem`). Two corpus documents got an
  extra page from it.
* `--compat=pdflatex`: font expansion (microtype) as pdfTeX's: font kerns
  are not expanded (LuaTeX expands them), so expanded lines set their
  glue as pdflatex does, and the text of expanded lines is placed with
  pdfTeX's cursor. microtype's document of `tests/pdftex/` goes from 1965
  differing pixels to 53.
* `--compat=pdflatex`: ligatures and kerns form within a run of
  characters only, as in TeX82: `{F}ormation` is not kerned between `F`
  and `o`.
* `--compat=pdflatex`: the fonts' `ToUnicode` maps as pdflatex's. The
  glyph-to-Unicode table that the LaTeX format loads (`glyphtounicode.tex`)
  is kept in retex's format, where it was lost, leaving the maps empty
  (copied text came out as `hN i` for `⟨N⟩`); `tfm:<font>/<glyph>`
  entries apply to their font. The `Ascent`, `CapHeight` and `Descent`
  of the font descriptors are rounded as pdfTeX's (Times Italic: 669).
* `--compat=pdflatex`: a hyphen that ends a line is kerned with the
  letter before it, as pdfTeX does (Times' `inter-`); the line's spacing
  follows.
* `--compat=pdflatex`: an explicit hyphen stays a character, kerned with
  the letter before it, with a break after it, as in TeX82 (LuaTeX makes
  it a discretionary): Times' `user-centric` gets its `r-` kern, and the
  line its spacing.
* `--compat=pdflatex`: hyphenation as pdflatex's. The 8-bit patterns of
  the format (French and German in T1) are read as character codes; they
  were read as their `^^e9` printed form, so no word broke next to an
  accented letter. As in TeX82, the first word of a paragraph is not
  hyphenated (only words after glue are), where LuaTeX hyphenates it.

## 1.9.2 (2026-11-13)

1.9.1 was tagged but not released: its Debian package failed the
pipeline's lint check. 1.9.2 is that release with the package fixed,
and with pdflatex's format in the pdfTeX mode.

Highlights since 1.9.0:

* Tables in ODP, ODT and HTML: vertical rules on both sides of a cell,
  double rules, `\cline` and `\multirow` as in the PDF (issue #18).
* A `latexmkrc` next to the document sets the index, BibTeX and biber
  commands, such as `$makeindex = 'texindy -L french'` (issue #16).
* Indexes of xindex, and of imakeidx with xindy (`texindy`), are made
  between passes.
* Videos in ODP presentations: media9's `\includemedia` plays in place
  (issue #17), and converted outputs no longer remove an earlier PDF.
* A Debian package for Ubuntu 26.04 (amd64) with each release.
* `--compat=pdflatex` typesets LaTeX documents with pdflatex's format, a
  first step of a pdflatex mode.
* Lua: luasocket's `socket`, `mime` and `ltn12`, and `texconfig`.

* The Debian package's first changelog entry closes no Debian bug, as
  the package is not uploaded to Debian; lintian's warning about it is
  overridden (it failed 1.9.1's pipeline).
* `--compat=pdflatex` without `-ini`: retex builds pdflatex's format
  (`pdflatex.ini`, with pdfTeX's identity) into its cache as it does
  lualatex's, and typesets LaTeX documents with it, with pdfTeX's driver
  files (`l3backend-pdftex.def`, `pdftex.map`) and the passes a document
  needs. On the eleven documents of `tests/pdftex/`, the exit status and
  the PDF's fonts are pdflatex's; the pages still differ in places.
  The identity also has `\nullfont`, which the format needs.

## 1.9.1 (2026-11-12)

Tables in OpenDocument and HTML output keep their tabular's rules and
spans (issue #18), a project's `latexmkrc` chooses the programs retex
runs, and xindex and xindy indexes are made (issue #16). Releases now
include a Debian package for Ubuntu 26.04. pdfTeX's identity under
`-ini` is the first step of a pdflatex mode; LuaTeX's luasocket modules
are available to Lua code.

Highlights since 1.9.0:

* Tables in ODP, ODT and HTML: vertical rules on both sides of a cell,
  double rules, `\cline` and `\multirow` as in the PDF (issue #18).
* A `latexmkrc` next to the document sets the index, BibTeX and biber
  commands, such as `$makeindex = 'texindy -L french'` (issue #16).
* Indexes of xindex, and of imakeidx with xindy (`texindy`), are made
  between passes.
* Videos in ODP presentations: media9's `\includemedia` plays in place
  (issue #17), and converted outputs no longer remove an earlier PDF.
* A Debian package for Ubuntu 26.04 (amd64) with each release.
* Lua: luasocket's `socket`, `mime` and `ltn12`, and `texconfig`.

* Lua: `texconfig` exists (an empty table, as in LuaTeX), and `require`
  finds luasocket's `ltn12`, `mime` and `mime.core`, which LuaTeX
  carries: base64, quoted-printable, line wrapping and normalisation,
  sources, sinks, filters and pumps, as texlua gives them.
  luaimageembed (base64 images) and minim-mp (`texconfig.error_line`)
  failed without them; ConTeXt's runner needs them too.
  `mime` and `ltn12` are also globals, as in LuaTeX.
* Lua: luasocket's `socket` (with `socket.core`, `socket.url`,
  `socket.headers` and `socket.http`): TCP and UDP clients and servers,
  `select`, `try` and `protect`, DNS lookups, URL parsing and building,
  and plain HTTP requests, with the return values texlua gives. As in
  LuaTeX, `--luaonly` scripts always have it; when typesetting it needs
  `--socket` or `--shell-escape`, and `--nosocket` turns it off. Not
  provided: `socket.ftp`, `socket.smtp`, HTTPS, and reverse DNS lookups
  other than for local addresses.
* Map lines and map files given by the document (`\pdfextension mapline`
  and `mapfile`, `pdf.mapline` and `pdf.mapfile`, and pdfTeX's
  `\pdfmapline` and `\pdfmapfile`) reach the PDF: they choose the Type 1
  font file, its encoding, `SlantFont` and `ExtendFont`, or leave the
  font out of the PDF (a line without font file), as in lualatex. The
  prefixes `+`, `=` and `-` add, replace and remove entries; a font's
  entry no longer changes once the font is on a shipped page, and a map
  file without prefix given before the first page replaces
  `pdftex.map`. The log has lualatex's warnings about duplicate, refused
  and invalid entries and about fonts that are not embedded, which now
  get a font descriptor. An embedded Type 1 font is named by its
  file's `/FontName`, and PK fonts are listed as `<<file.pk>>` at the
  end of the log, the last one used first. They were only read from
  `pdftex.map`.
* A `latexmkrc` (or `.latexmkrc`) next to the document gives the
  commands that make the index and the bibliography, as for latexmk:
  `$makeindex = 'texindy -L french -C utf8 %O -o %D %S';`,
  `$bibtex = 'bibtex8 -W %O %S';` or `$biber = 'biber
  --validate-datamodel %O %S';` run those commands, with latexmk's `%S`,
  `%D`, `%B` and `%O`. A plain `bibtex` or `biber`, or `makeindex` with
  options, runs retex's own; a program that is not installed leaves the
  work to retex's own, with a warning.
  The build says so with its summary and in the log. `--no-latexmkrc`,
  or the setting `latexmkrc.read = "no"`, leaves the file out. Options
  of imakeidx's `\makeindex[options=...]` already reached `texindy`.
* `--compat=pdftex` (or `pdflatex`) with `-ini`: pdfTeX's identity, a
  first step of a pdfTeX mode. IniTeX defines pdfTeX's primitives under
  pdfTeX's names (530 of its 535: all but e-TeX's TeX--XeT; those LuaTeX
  writes as `\pdfextension`, `\pdfvariable` or `\pdffeedback` with a
  keyword, such as `\pdfannot` and `\pdfcompresslevel`, included), with
  `\pdftexversion`, `\pdftexrevision` and `\pdftexbanner`, pdfTeX's
  expandable utilities (`\pdfstrcmp`, `\pdfescapestring`, `\pdfescapename`,
  `\pdfescapehex`, `\pdfunescapehex`, `\pdfmdfivesum`, `\pdffilesize`,
  `\pdffilemoddate`, `\pdfcreationdate`, `\pdffiledump`), `\pdfmatch` and
  `\pdflastmatch` with POSIX extended regular expressions,
  `\ifpdfabsnum`, `\ifpdfabsdim`, `\ifpdfprimitive`, `\pdfelapsedtime`,
  `\pdfshellescape`, the PDF output switches (`\pdfomitinfodict`,
  `\pdfinfoomitdate`, `\pdfsuppressptexinfo`, `\pdftrailerid`), the
  spacing codes (`\knbscode` ...), the line metrics
  (`\pdffirstlineheight` ...) and `\tracingstacklevels`, pdfTeX's IniTeX
  values of the PDF parameters, and without Lua. Without `-ini` it stops
  with a message: there is no pdflatex format yet.
  The identity reads its input as bytes, as pdfTeX does: character codes
  are 0 to 255 (`\char300` is a "Bad character code"), and characters
  outside 32 to 126 print in `^^` notation (`^^e9`, `^^M`) on the
  terminal, in the log and in `\write` files, as `pdftex -ini` prints
  them; `-8bit` prints every byte as it is.
* Indexes of xindex (`\usepackage{xindex}`) are made by xindex, as
  `xindex job` makes them: its own Lua script from TeX Live, run by
  retex's Lua (the installed program with `RETEX_MAKEINDEX=external`).
  imakeidx with the option `xindy` or `texindy`, whose command the
  restricted shell escape does not run, gets the installed `texindy`
  with the document's options, and its reminder to run it by hand is
  left out; without `texindy`, makeindex makes the index, with a
  warning. Both were made by makeindex, without their letter groups
  (#16).
* `--output-format=odp`: videos placed with media9's `\includemedia` play
  in the presentation, as those of multimedia's `\movie` and of `run:`
  links did. The video is taken from the PDF (`addresource`) or from the
  file the Flash player's `source=` names; `loop=true` makes the player
  loop. The manual has an example of each of the three ways (#17).
* `--output-format=odp`, `odt`, `html`, `md` and `svg` write the PDF they
  convert to a scratch file (`job.pdf.convert`), removed after the
  conversion. They wrote it as `job.pdf` and removed it, which also
  removed the PDF of an earlier build.
* In an ODP presentation, each `xml:id` is unique in the document; the
  shapes and paragraphs of each slide were numbered from 1, so slides
  repeated each other's ids.
* A Debian package: `debian/` builds retex with the distribution's Rust
  (1.88 or later; Ubuntu 26.04 has 1.93) and tests it on a document with
  the installed TeX Live; the release pipeline builds it on Ubuntu 26.04
  and attaches `retex_X.Y.Z-1_amd64.deb` to the release
  (`debian/README.source` for other distributions).
* Tables in ODP, ODT and HTML output follow the tabular's rules more
  closely (issue #18). Vertical rules on the right of a cell are drawn
  (before, only rules on a cell's left were, so `{|l|l|}` lost all but
  the first), with those of a `\multicolumn`'s own preamble; `||` and
  `\hline\hline` are double borders in ODP and ODT; `\cline` rules its
  columns only, where it made an empty row; and a `\multirow` cell spans
  its rows, centred.

## 1.9.0 (2026-11-09)

The programs lualatex needs between its passes, beyond BibTeX, biber and
makeindex for a single index: glossaries as `makeglossaries` makes them,
a BibTeX run for each bibliography of multibib, bibunits, bibtopic and
chapterbib, nomencl's list of symbols and the index package's further
indexes. Colour fonts: `sbix` images, and `COLR` version 1 and SVG
glyphs drawn in colour. The test oracles now run the same programs for
their lualatex references, which had hidden these gaps.

* Glossaries of the glossaries and glossaries-extra packages are made
  between passes, as `makeglossaries` makes them: retex's makeindex runs
  on each glossary listed in the `.aux` file, with the package's style
  file and order, and the glossary files are those of `makeglossaries`
  with makeindex 2.17. Glossaries were missing ("Glossary `main' is
  missing"). With the package option `xindy`, the installed `xindy`
  runs; glossaries-extra's option `record` (bib2gls) gets a warning.
  The makeindex command of the option `automake` finds its files in the
  output directory. A page where an entry has an explicit format and the
  default one is listed once, with the explicit format, as
  `makeglossaries` lists it (#15).
* BibTeX runs on each bibliography of its own: the `.aux` files of
  multibib (`\newcites`), bibunits, bibtopic, and with chapterbib those
  of the included files. Their citations stayed undefined.
* makeindex makes nomencl's list of symbols (`.nlo` into `.nls` with
  `nomencl.ist`) and the further indexes of the index package
  (`\newindex`), with the extensions the document gave them. They were
  missing.
* Colour fonts with `sbix` images (as Apple's emoji fonts have them)
  are drawn as lualatex draws them with `Renderer=HarfBuzz`: each glyph
  as its PNG image from the largest strike, over the glyph's outline if
  the font has outlines, with the image's height and depth. Glyphs
  without an image are ordinary glyphs in a font with outlines, and go
  to the null font in a font without (as in a `CBDT` font).
* With `Renderer=HarfBuzz`, `COLR` version 1 glyphs (gradients,
  transforms, compositions) and SVG glyphs (the `SVG ` table) are drawn
  in colour. lualatex draws their base glyphs, and so does
  `--compat=lualatex`; this is a deviation from lualatex, listed in the
  manual's comparison. A glyph with both an SVG document and `COLR`
  version 0 layers is drawn with its layers, as by lualatex. The glyphs' widths, heights and depths are
  lualatex's in both modes, so the layout is the same: for version 1,
  the glyph's clip box or the box of the outlines its paint graph draws
  (they had the base glyph's). Sweep gradients are drawn as wedges of
  1°, the text colour of a paint graph is black, and variable fonts are
  drawn in their default instance.
* With `Renderer=HarfBuzz`, heights and depths of glyphs keep their
  sign, as in lualatex: a glyph above the baseline (the degree sign) has
  a negative depth in `\fontchardp` and in its glyph node, one below it
  (the underscore) a negative height. They were at least 0.
* Identical glyph images of colour bitmap fonts are written once in the
  PDF, as lualatex writes them.
* `cargo xtask corpus`: the lualatex reference runs `makeglossaries`,
  BibTeX on each bibliography of its own, and makeindex for nomencl and
  the index package between passes. Two samples of the glossaries
  package and bibtopic's sample join the corpus. The references of
  `nomencl` and `biblatex-21-indexing` lacked their lists, as retex did.
* `cargo xtask oracle` runs the same programs between lualatex's passes,
  so the references of the pixel gate have their indexes and
  bibliographies (`tests/gate/languages/index.tex` failed without them).
  Two gate documents, `back-matter` and `chapterbib`, cover the back
  matter these programs make.

## 1.8.0 (2026-11-06)

PDF/X for the press, missing TeX Live packages downloaded when a
document needs them, and retex on a system without TeX Live. Since
1.8.0-beta.3: a question before the first download, and fixes from two
days of fuzzing. The details of the pre-releases are in their sections
below.

Highlights since 1.7.0:

* PDF/X-4 and PDF/X-1a (`-output-format=pdf-x4`, `pdf-x1a`) as GWG 2022
  asks: an output intent (FOGRA39 by default, `--output-intent`),
  colour converted to CMYK, transparency flattened for X-1a, and
  interactive content taken out. `--bleed` and `--crop-marks` prepare a
  page for trimming; small black text and thin black lines overprint.
  Print checks (the bleed, the safety margin, image resolution, ink
  coverage) are listed at the end of the build, and `retex check
  --pdfx` runs them on any PDF. The manual's section "PDF for the
  press" says what retex does and what is left to the author.
* Missing TeX Live packages are downloaded from TeX Live's repository
  for the year, checked against its OpenPGP signature and the
  packages' checksums. A build on a terminal asks once before its first
  download; `packages.download` (`ask`, `always`, `never`) and
  `--offline` set this. `retex packages` lists, installs, updates and
  prunes the downloaded packages, `retex config` changes the settings
  file. At the end of a build that lacked packages, a summary names
  them and the commands that install them.
* Without TeX Live, retex makes a TeX Live tree of its own in the cache
  and downloads into it what documents need, the LaTeX kernel and the
  fonts included: on a fresh Ubuntu system, an article with amsmath,
  graphicx and hyperref takes about 30 s and 18 MB of downloads the
  first time. `--tl=YEAR` chooses the TeX Live year.
* Fonts: colour fonts with layers (`COLR`, Twemoji Mozilla) drawn in
  colour with HarfBuzz; fontspec's `FakeBold`; the x-height of symbol
  fonts as LuaTeX takes it (`Scale=MatchLowercase`). minted 2 works
  without `-shell-escape`.
* Smaller PDFs: a lossy WebP image is written as a JPEG (the magazine
  sample's photographs take 0.6 MB each instead of about 4 MB), and an
  SVG's repeated shapes are written once (its two lions take 0.5 MB
  instead of 2.7 MB).
* Robustness. Fuzzing the engine, the Lua libraries, LPeg, MetaPost,
  BibTeX, the image readers, SVG input and the PDF to SVG conversion
  found inputs that made retex panic, overflow its stack, loop or run
  out of memory; each now gives an error, or the result lualatex gives.

Since 1.8.0-beta.3:

* `--list-formats` prints the values of `-output-format`, one a line
  with what each writes.
* Missing TeX Live packages: the setting `packages.download` takes
  `ask`, `always` and `never`, and `ask` is the default. A build whose
  stdin and stderr are terminals asks once, before its first download,
  `download missing TeX Live packages? [yes/no/always/never]`. `yes`
  and `no` hold for the rest of the run (its later passes and the
  rebuilds of `--watch` included); `always` and `never` also write the
  setting to the configuration file. A build that cannot ask (no
  terminal, `--message-format=json`, `-interaction=batchmode`,
  `nonstopmode` or `scrollmode`, the compatibility mode) downloads as
  before, and so does `retex packages install`. `auto`, the earlier
  value, counts as `always`; `--version` says `package downloads: ask
  (default)`.
* The hints of lines that stick into the margin, or whose spaces are
  stretched, suggest `\usepackage{microtype}` only when the document
  does not load it; with microtype loaded, they suggest rephrasing or
  `\emergencystretch` (#14). A line that ends with the hyphen of a word
  TeX hyphenated no longer gets the hint about explicit hyphens.
* Fuzzing: inputs where retex looped or filled its memory while LuaTeX
  stops now stop too: a `hyphenate` callback that frees its list ends
  the run, a `pre_linebreak_filter` that drops the paragraph's
  `local_par` node is a confusion ("weird par dir"), and `font.define`
  with a table without a name is a fatal error, as in LuaTeX.
  `\font\x={\input f}` runs the `\input`, and `\relax` before a file
  name is skipped, as in TeX.
* LPeg: a right-recursive rule (`a = 1 * V"a" + ""`) runs in constant
  stack, as in LPeg; it failed after some 400 levels with a backtrack
  stack overflow. First sets follow LPeg's (predicates, match-time
  captures, repetitions), and a left-recursive cycle names the rule
  LPeg names. A match with a million results is Lua's "stack overflow"
  error instead of a crash. `lpeg.B` counts the captures of the rules
  the grammar reaches.
* MetaPost: a subscript equal to or beyond the largest number
  (`x32767.99998`, an infinity in the double system) is a subscript
  like any other (mpost crashes on both); paths of more than 2^20 knots,
  deep `arc_test` recursion and damaged structures after errors stop
  with MetaPost's own fatal errors instead of a panic.
* BibTeX: `write$` breaks lines in linear time (a style that wrote a
  long line took over 2 minutes); styles that run away stop with a
  fatal error after 2^28 calls or strings of 1 MB.
* SVG input: files that made usvg or tiny-skia panic, overflow the
  stack (patterns painted with themselves, `feImage` cycles) or not end
  (huge arcs, wide strokes) are errors in the file. PNG, WebP, TIFF and
  GIF headers that claim huge images are refused before decoding.
* PDF to SVG: pages with too much content, forms that draw themselves
  and huge numbers are bounded, and numbers are written faster.
* Lua: `tex.runtoks` runs its tokens in restricted horizontal mode, as
  in LuaTeX; `node.getbox` and `node.setbox` with indexes out of range,
  and language ids beyond 16382, are errors.

## 1.8.0-beta.3 (2026-11-04)

Since 1.8.0-beta.2: a PDF/X for the press with bleed and crop marks
(`--bleed`, `--crop-marks`), black overprint and print checks after
GWG 2022, listed at the end of the build; smaller PDFs for lossy WebP
images and SVG drawings that repeat a shape; fontspec's `FakeBold`; and
directories reached through symbolic links searched without the
slowdown of 1.8.0-beta.2's fix.

* luaotfload's `embolden=` (fontspec's `FakeBold`) draws the glyphs
  filled and stroked, as lualatex does. Setting the font writes
  `<width> w` and `2 Tr`, with a stroke width of the value times the
  font size in points divided by 100 (`FakeBold=1` at 10 pt gives
  `0.100 w`), and the font table has `mode` 2 and `width`. The option
  was ignored before, and the text came out in the regular weight
  (issue #13).
* PDF/X: a build that writes a PDF/X, and `retex check --pdfx`, end with
  a list of the checks (the rules of the standard, then the print
  checks) that warn or fail, with their pages; with `--verbose`, every
  check, those passed and the notes included, marked with `✓`, `ℹ`, `⚠`
  and `✗` in colour.
* Kpath: a path element with `//` now remembers the file names it walked,
  so a lookup for a plain name that is nowhere in the tree returns without
  a `stat` per directory. Following a tree linked into TEXMFHOME (1538
  directories here) no longer makes a document 1.8x slower.
* Kpath: the file names of a `//` element take the files written during
  the run (`\openout`, Lua's `io.open`), and are read again at each pass
  and each rebuild of `--watch`, so that a file written into a
  subdirectory of a search path, or added while `--watch` runs, is found
  as before.
* A lossy WebP image is written in the PDF as a JPEG at quality 90, with
  its transparency as a Flate soft mask, instead of its decoded pixels
  compressed with Flate. The magazine sample's two photographs (1024 by
  1536 pixels) take 0.6 MB each instead of 3.6 and 4.0 MB. Lossless WebP
  images stay lossless; with `\pdfvariable compresslevel=0`, WebP images
  are written as before.
* SVG: a path in plain colours that occurs several times in a drawing
  (a `<use>` of the same shape) is written once as a form XObject and
  drawn from there in each place. The two micrography lions of the
  magazine sample, about 12,000 and 7,600 glyphs drawn from some 300
  outlines, take 0.5 MB in its PDF instead of 2.7 MB, and render as
  before.
* PDF/X: `--bleed=3mm` makes the page as designed the TrimBox and the
  BleedBox 3 mm larger on every side; the page grows to it and the
  content moves with it, so that what the document draws beyond the edge
  of its page (backgrounds placed with eso-pic or TikZ) prints in the
  bleed. `--crop-marks` adds crop marks in registration colour outside
  the BleedBox. A page with its own TrimBox keeps it.
* PDF/X: black text under 12 pt and black lines under 2 pt (any tint of
  the black ink alone, as gray is converted) are set to overprint, in
  overprint mode 1, as GWG 2022 asks, so that misregistration leaves no
  white edge around them. `--no-black-overprint` turns this off.
* PDF/X: a CFF font of other than 1000 units per em (Playfair Display,
  Inter: 2048) is written with the FontMatrix of its units per em, its
  widths in thousandths of an em, and its text with `Tf` at the size the
  glyphs are drawn at; the PDF retex writes for the screen keeps the
  FontMatrix of 1/1000 and the `Tf` sizes divided by 2.048, as LuaTeX
  writes them. Printers' preflight, which reads the size from `Tf`,
  reported 16 pt Playfair Display as 7.8 pt text; the magazine sample's
  white cover lines no longer count as small white text. The pages
  render as before.
* `-output-format=pdf,pdf-x4` (or `pdf,pdf-x1a`) writes the PDF for the
  screen, with its links, and `NAME.pdf-x4.pdf` from one build.
* `--output-intent` takes a registered printing condition by name
  (`FOGRA39`, `FOGRA51`, `GRACoL`, `SWOP`, ...), whose ICC profile is
  looked for in TeX Live and the system's ICC directories, as well as a
  profile file.
* Print checks of a PDF/X, after the Ghent Workgroup's GWG 2022
  specification: images below 150 ppi at their printed size (a note
  below 225 ppi; one-bit images below 550 ppi), total ink above 320%, text under 12 pt in rich
  black, text under 8 pt in more than one ink, white text under 8 pt
  (sizes in PostScript points: TeX's 8 pt is 7.97 bp, below the limit),
  white set to overprint, black text under 12 pt and black lines under
  2 pt over other inks that do not overprint, lines thinner
  than 0.25 pt, registration colour, content within 3 mm of the trim,
  art that stops at the trim without bleed, and bitmap fonts. Each is a
  warning with its page and source line (through SyncTeX records kept
  in memory, and the line of the `\includegraphics` for images), one per
  kind and line.
* Print checks: the bleed is checked on the rendered page, in strips
  along the edges of the TrimBox at 100 ppi, where ink just inside the
  trim with paper near the end of the bleed is art that stops short; the
  warning gives the length and the places along each edge ("40 mm of
  the right edge (120 to 160 mm from the top)"). An included graphic (a
  form XObject) is one object for the safety margin. A drawing of many
  small pieces that runs off the page (the magazine's lion, some 12,000
  glyph outlines) gave hundreds of findings of both kinds and now gives
  none.
* `retex check --pdfx=x-4 FILE.pdf` (or `x-1a`) runs the PDF/X
  conformance checks and the print checks on any PDF; a file that is
  not a PDF/X of the variant gives exit status 1.
* The magazine sample is also a PDF/X-4, `magazine.pdf-x4.pdf`, with
  3 mm of bleed and crop marks.
* `-output-format=pdf-x1a` with a JPEG 2000 image: the build fails with
  "a JPEG 2000 image is not allowed in a PDF/X-1a". The image was left in
  the file, which was then not a PDF/X-1a. An error of the PDF/X
  conversion now gives the build exit status 1, as those of
  `--accessible` do.
* A directory reached through a symbolic link in a tree without an
  `ls-R` database (TEXMFHOME, or a `//` element of TEXINPUTS) is
  searched, as kpsewhich does. A class kept elsewhere and linked into
  TEXMFHOME was reported as not found (issue 12). A link back to a
  directory above it is skipped.

## 1.8.0-beta.2 (2026-11-03)

Since 1.8.0-beta.1:

* Colour fonts with layers (`COLR` and `CPAL`, such as Twemoji Mozilla,
  which emojinames and the emoji package can use) are drawn in colour
  with `Renderer=HarfBuzz`, as by LuaTeX: each colour glyph is its layers,
  each in its palette colour, with the box of the layers together. They
  were drawn blank, with no height (issue #11).
* minted 2 (`minted.sty` up to TeX Live 2024, `\usepackage{minted2}`
  from TeX Live 2025) works without `-shell-escape`. retex answers its
  `pygmentize` command lines in process, as it does latexminted's for
  minted 3, and the commands that manage its cache (`mkdir`, `rm`,
  `mv`, the `autogobble` one-liner); the listings are those of
  pygmentize, file for file. On TeX Live 2023, a document with minted
  failed with "minted needs to run external programs". Other commands
  keep the rules of the shell escape. retex's own `minted2.sty`, which
  loaded minted 3, is gone: `\usepackage{minted2}` reads TeX Live's.

## 1.8.0-beta.1 (2026-11-03)

The first beta of 1.8. Since 1.8.0-alpha.3:

* Package downloads on a terminal: the progress line counts the
  packages, and a line under it names the one being downloaded; at the
  end of the build one line sums them up, instead of a line per
  package (a first run without TeX Live downloads about 45). Output
  that is not a terminal keeps a line per package.
* `--compat=lualatex`: each pass prints its output as it runs (it was
  held until the last pass ended), and the output is LuaTeX's alone:
  "running biber" and "rerunning (pass 2)" are printed only with
  `--verbose`. Lines are cut after 79 characters, as by LuaTeX;
  `max_print_line=1000` in the environment makes them longer.
* Fonts of symbols without an `x` and without an OS/2 x-height (the
  font of mystyletau) get half their ascender as `\fontdimen5`, as in
  LuaTeX. fontspec's `Scale=MatchLowercase` divides by it and failed
  with "Use of \??? doesn't match its definition" (issue #10).

## 1.8.0-alpha.3 (2026-11-03)

retex now works on a system without TeX Live.

* Without TeX Live, retex makes a TeX Live tree of its own in the cache
  (`texlive/<year>/`, TeX Live 2026 by default) and downloads the
  packages documents need into it, the LaTeX kernel and the fonts
  included. It starts from two packages (kpathsea, whose `texmf.cnf` is
  used unchanged, and hyphen-base); `language.dat`, `language.def`,
  `language.dat.lua`, `pdftex.map` and `ls-R` are generated from the
  package database and the installed packages. On a fresh Ubuntu
  system, an article with amsmath, graphicx and hyperref takes about
  30 s and 18 MB of downloads the first time, and a third of a second
  afterwards. `--version` names the tree.
* `--tl`, `RETEX_TL` or `texlive.year` naming a year other than the
  installed TeX Live's now uses retex's own tree of that year, with a
  warning, instead of failing.
* Without TeX Live and with downloads off, the run stops with one short
  error that says how to install TeX Live, instead of kpathsea's list
  of searched directories (printed twice).
* At the end of a build that lacked TeX Live packages, a summary names
  each package and the files that needed it, why it was not downloaded
  (downloads off and by which setting, paused after a network failure,
  a download error, the size limit of a run), and the commands that
  install it: `retex packages install`, or the system's package
  manager. With `--message-format=json` it is a `missing-packages`
  record. `--compat` output is unchanged.
* The package database is fetched again, up to twice, when its checksum
  or signature does not match, as happens while CTAN's mirrors update.

## 1.8.0-alpha.2 (2026-11-03)

PDF/X for the press, and missing TeX Live packages downloaded when a
document needs them. This replaces 1.8.0-alpha.1, which was withdrawn;
the manual's section on PDF/X is rewritten.

* PDF/X. `-output-format=pdf-x4` makes the PDF a PDF/X-4 as the Ghent
  Workgroup's specification (GWG 2022) asks, and `pdf-x1a` a PDF/X-1a:
  an output intent (FOGRA39 by default, `--output-intent=FILE.icc` for
  the printer's profile), XMP metadata that agrees with the document's,
  colour converted to CMYK (black and gray to black ink alone; images
  too for X-1a), transparency flattened for X-1a, and links, comments,
  forms, actions and JavaScript taken out (printable fields and stamps
  are drawn into the page first). Page boxes are made to nest. A
  document that asks for PDF/X itself (`\DocumentMetadata{pdfstandard=X-4}`,
  the pdfx package) gets one without the option. `-output-format=pdf-ua`
  is `--accessible`. The results are checked against PDF/X and GWG
  preflight profiles (`tests/preflight/`). The manual's section
  "PDF for the press" says what retex does and what is left to the
  author.
* PDF, outside `--compat`: page boxes are kept inside the MediaBox, and
  empty Info entries (hyperref's `/Subject ()`) are left out.
* Missing TeX Live packages are downloaded. When a document needs a file
  the installed TeX Live does not have, retex downloads the TeX Live
  package that holds it, from TeX Live's repository for the installed
  year, and the build goes on. The package database is checked against
  TeX Live's OpenPGP signature (verified by retex's own code) and each
  package against its checksum. Packages go to `texlive/<year>/` in
  the cache, searched after the installed tree. `--offline`,
  `RETEX_OFFLINE=1` or `retex config packages.download never` turn
  downloads off; without a network, a run waits at most a few seconds
  and the runs of the next 10 minutes do not try. The cargo feature
  `download` (on by default) holds all the network code.
* A missing file's message names its TeX Live package and the command
  that installs it with the system's package manager (apt, dnf,
  pacman, tlmgr...).
* The TeX Live year: `--tl=YEAR`, `RETEX_TL` and the setting
  `texlive.year`; by default the installed TeX Live's
  (`release-texlive.txt`). `--version`, `--verbose`, the log and the
  JSON `finished` record name the year and why it was chosen.
* `retex config` reads and changes the settings file, `retex.toml` (the
  manual's new section "The settings file"); `retex packages` lists,
  explains, installs, updates and prunes downloaded packages.

## 1.7.0 (2026-11-03)

retex as a library for Rust and Python programs, Japanese with
luatexja, minted without Python, and the documentation of every TeX
Live 2026 package compiled with retex. 1.7.0 is 1.7.0-beta.3 with no
changes; the details are in the sections of the pre-releases below.

Highlights since 1.6.0:

* A library. `retex::Retex::new().compile(source)` builds a document in
  process, as the `retex` program does, and returns its PDF, SVG, ODT,
  ODP, HTML or Markdown with the build's diagnostics; pages can be
  rendered as images (RGBA pixels, PNG). The manual's chapter "retex in
  programs" describes it.
* A Python package, `retex` (one abi3 wheel for CPython 3.9 and later):
  `retex.Retex()(source).to_pdf()`, page images as numpy arrays or
  Pillow images, display in Jupyter, and examples in
  `crates/retex-python/examples` (a formula in a matplotlib figure, one
  PDF per name from a template, a contact sheet of a document's pages,
  a check of documents for CI).
* luatexja (issue #6). Japanese text, JFM glue, ruby and vertical
  writing typeset as with lualatex, and luatexja's manuals are
  pixel-identical to lualatex's. This took many changes to the Lua node
  library and to retex's luaotfload: the fontloader's tables of OpenType
  fonts, variation sequences, colour bitmap fonts (emoji), the
  `extend=` and `slant=` options, `Identity-V` fonts for vertical text.
* minted without Python or the shell escape (issue #8). retex answers
  minted's calls to latexminted with its own lexers for 18 languages and
  Pygments' styles; documents written for minted 2 get minted 3.
  `RETEX_MINTED=external` runs the installed latexminted.
* TeX Live 2026. The documentation and examples of its 4049 packages
  were compiled with retex and with lualatex; of the 594 documents that
  failed with retex only, 441 now compile. Packages that call lualibs
  functions without loading lualibs (luadraw, penlightplus, luatexko's
  font reader) find them, with lualatex's results, and LuaTeX's `sha2`
  library is there.
* Speed. A macro's braced arguments are read in one pass, nodes take
  64 bytes, and whether a callback is set comes from bit masks:
  ProfCollege's benchmark needs 8% fewer instructions, and a paragraph
  with Lua callbacks went from 1.48 s to 0.91 s.
* `--accessible` fails the build when the PDF has no title or no
  language (the PDF is still written).
* The manual has a new front page and is attached to each release as a
  PDF, typeset by the release's Linux program. Its prose, the READMEs
  and the man page were rewritten in a plainer style.
* Samples: a research paper, slides with code, a multilingual document
  (twelve scripts, vertical writing) and a magazine, with retex's PDFs,
  linked from the README.

Known issues on Windows (checked under Wine): two samples
(`multilingual`, `babel-languages`) break some non-Latin paragraphs into
lines differently from Linux, with the same fonts; MetaPost's
double-precision mode differs from Linux in the last digit of some
numbers.

## 1.7.0-beta.3 (2026-11-02)

minted without Python; every TeX Live 2026 package's documentation
compiled, and what failed with retex alone fixed; the lualibs functions
packages call; a new front page for the manual, which each release now
carries.

* minted without Python or the shell escape (issue #8): in the default
  mode retex answers minted's calls to latexminted itself, with its own
  lexers for 18 languages (Python, Rust, C, C++, CUDA, Go, Java,
  JavaScript, TypeScript, JSON, bash, YAML, XML, TeX, R, Julia, MATLAB,
  Markdown) and Pygments' styles, giving latexminted's output. TeX
  Live 2026's minted 3.8 (latexminted 0.7.0, its new range options).
  Documents written for minted 2 (`pygmentize`, `-shell-escape`) get
  minted 3 through a `minted2.sty` that loads it. A language retex has
  no lexer for is typeset without colours, with a warning that says
  where to ask for it; a typo of a known one gets `did you mean`.
  `\inputminted` finds files in the TeX tree. `RETEX_MINTED=external`
  and the compatibility mode run the installed latexminted.
* TeX Live 2026: the documentation and examples of its 4049 packages
  compiled (`docs/design/tl2026-sweep.md`, `tools/tlsweep/`); of the
  documents that failed with retex but not with lualatex, 441 of 594
  now compile. The fixes: an index entry makeindex rejects is a
  warning; `token.new` reads its arguments as LuaTeX does;
  `tex.setmathcode` and `tex.setdelcode` with the parts as values;
  luatexja's `psft:` fonts (`fonts.definers.analyze`);
  `\pdfextension obj file` of a file the document wrote in retex's
  directory for auxiliary files, and writes anywhere in that directory;
  `\directlua` with a register number before its code; `tex.sp` of a
  string after a used-up macro; `token.unchecked_put_next`; a name of
  U+FFFF and one character is that active character; biber: unbraced
  values that are not numbers are macro names.
* Lua: the lualibs functions packages call without loading lualibs
  (lualatex loads it with luaotfload): `table` (`append`, `prepend`,
  `sortedkeys`, `sortedhash`, `tohash`, `fastcopy`, `merged`,
  `serialize`, `tofile`, `setmetatableindex`, `getn`, …), `string`
  (`split`, `strip`, …), `file` (`basename`, `join`, `replacesuffix`,
  `is_writable`, …), `io.loaddata` and `savedata`, `math.round`, `md5.hex`,
  `url.escape`, `utilities.parsers`, and `utilities.files`, the binary
  reader luatexko reads fonts with; their results as lualatex's.
  LuaTeX's `sha2` library (`digest256`, `digest384`, `digest512`) and
  `font.getparameters`.
* `\mathcode`: numbers above "8000 are packed math codes, as in LuaTeX
  (mathastext with hyperref's `\url`, issue #7).
* `--accessible`: a PDF without a title or a language fails the build
  (it is still written); for documents that turn tagging on themselves
  the checks only report, and `--compat` does not run them.
* Fonts: ActualText spans of `mode=harf` clusters, as luaotfload; one
  OpenType language system for GSUB and GPOS, as luaotfload (a language
  only GSUB lists gets no kerning); the members of collections (`.ttc`,
  `.otc`) by name; no lookups but single ones for a glyph's duplicate
  characters.
* Engine: braces saved by `\aftergroup` keep the alignment state
  balanced (tcolorbox's `tcboxfit` in a table).
* Manual: a new front page, triangles in the colours of a Haeckel
  lithograph, the hero page next; `retex` and `retex --compat=lualatex`
  side by side. `--compat=lualatex` runs the passes the document needs
  (one under the name `lualatex`, or with `--passes=1`); the help, the
  man page and the manual said one pass.
* Documentation: the manual, the READMEs, the man page and the
  contributor documents rewritten in plainer prose (no claim-colon
  sentences, bold lead-ins or rhetorical questions).
* Releases: the manual, typeset by the release's Linux program, is
  attached to the release (`retex-manual.pdf`); `RELEASING.md`, the
  checklist.
* Samples: a research paper, slides with code, a multilingual document
  (twelve scripts, vertical writing) and a magazine (full bleed, text
  around shapes, MetaPost, colour emoji), with retex's PDFs, linked
  from the README; the milestone documents became the gate's
  (`tests/gate/`).
* Windows: font file names with `/`, as kpathsea writes them (a font of
  a collection gave a path mixing `/` and `\`).

Known issues on Windows (checked under Wine): two samples
(`multilingual`, `babel-languages`) break some non-Latin paragraphs into
lines differently from Linux, with the same fonts; MetaPost's
double-precision mode differs from Linux in the last digit of some
numbers.

## 1.7.0-beta.2 (2026-10-31)

Examples for the Python package, and the manual's timings measured
again.

* Manual: the timings of the papers and of the large manuals measured
  again with 1.7.0-beta.1, on an idle machine (they were from 1.2.0 and
  1.4.0-beta.1); a full build is said to be two to three times faster
  than lualatex's (the corpus's median is 2.6×), not three to seven.
* Python: examples, in `crates/retex-python/examples`, in the README
  and in the manual: a formula in a matplotlib figure, one PDF per name
  from a template, a contact sheet of a document's pages, a check of
  documents for CI, an animated GIF from TikZ, and a halftone of TikZ
  dots. The package's PyPI page links to the repository, the manual,
  the issues and this changelog.

## 1.7.0-beta.1 (2026-10-31)

Pages as images, for scripts: numpy arrays, PNG files and Pillow images
from Python, RGBA pixels from Rust; the browser editor lands on its
Projects page.

* Library: pages as images, `Document::render(page, dpi)` (RGBA
  pixels, pages numbered from 0), `render_with` with `RenderOptions`
  (resolution, transparent background, cropped to the ink),
  `render_all`, and `to_png`. Drawn in process from the page's SVG
  with resvg, images (PNG, JPEG) included.
* SVG: Gouraud-shaded triangle meshes (shading types 4 and 5, as
  pgfplots' `shader=interp` writes them) are drawn, as small flat
  triangles, alone (`sh`) or as shading patterns; they were left out.
  The README's 3D surface plot now shows in the SVG and in page images.
* Python: `doc.to_numpy(page=0, dpi=150, alpha=False, crop=False)`, a
  numpy array (height, width, 3 or 4), `to_png`, `to_pil` (Pillow),
  `page=None` for every page, and `_repr_png_` for Jupyter. numpy and
  Pillow are imported when needed, not dependencies of the package.
* Browser editor: the page lands on the Projects page, a first visit
  too (the manual is the project waiting there); the bar starts with a
  Projects button, a house and its name, and the file panel's switch is
  at the top left of the source.
* Browser editor: the hints about the source are for TeX sources only
  (`.tex`, `.sty`, `.bib`…), not Markdown, Lua or data files.

## 1.7.0-alpha.3 (2026-10-31)

On top of 1.6.0: os.exit in embedded builds, florilegium in the browser
editor, and the luatexja manuals in the corpus's gate.

* Library and Python: Lua's `os.exit` in a document stops the build
  with an error (`RetexError` in Python), where it ended the program
  running the build. The `retex` program is unchanged.
* Browser editor: florilegium's showcase (Kevin Raymond's margins of
  flowers drawn in Lua, with his permission) is one of the examples.
* Corpus: the five luatexja entries are in the baseline, checked with
  TeX Live 2025's luatexja (Debian's `texlive-lang-japanese`).

## 1.7.0-alpha.2 (2026-10-31)

luatexja, a faster engine, and a test suite for the Python package; on
top of 1.6.0-beta.9's fixes.

* Speed: a macro's braced undelimited arguments are read from the
  current token list in one pass; whatsit text (specials, colour
  stacks) is shared by copies; nodes take 64 bytes, one cache line;
  whether a Lua callback is set comes from bit masks for all callbacks.
  ProfCollege's subset benchmark: 8% fewer instructions (353 G → 324 G),
  about 1.9× lualatex's speed; a plain paragraph with Lua callbacks
  1.48 s → 0.91 s (LuaTeX: 0.96 s). The same PDFs.
* Python: a full test suite of the package (155 tests: outputs,
  documents, diagnostics, threads, type stubs), run by
  `cargo xtask ci --full`; `Retex` and `Diagnostic` reprs in Python's
  notation.
* Library: `\include` of a file in a subdirectory works in an embedded
  build.
* Lua: `kpse.find_file('y')` finds `y.tex` in the output directory, as
  LuaTeX does (files given to a build with a working directory).
* Corpus: florilegium's five documents, all identical to lualatex's.
* Lua: `fonts.handlers.otf.readers.loadshapes(path)`, the outlines of a
  font's glyphs, which florilegium draws its decorated initials from:
  CFF outlines as luaotfload gives them (checked on all 821 glyphs of
  Latin Modern Roman Bold); TrueType glyphs without their outlines yet.
* luatexja (LuaTeX-ja, TeX Live 2026) works (#6): Japanese text, JFM
  glue, ruby, vertical writing (also with `luatexja_cmapidv`),
  `luatexja-fontspec`; its manuals are pixel-identical to lualatex's
  (the changes below; the manual has a section on it, and the corpus
  five entries tagged `luatexja`).
* Lua: the `zlib` library (compress, decompress, checksums, stream
  objects), which lualibs reads when luatexja loads it (#6).
* Lua: the register setters (`tex.setattribute`, `tex.setcount`, …)
  take any first argument of three as the prefix, `"global"` or not
  (luatexja passes `nil`).
* Lua: `font.getfont` returns the very table given to `font.define` or
  returned by the `define_font` callback, as LuaTeX does, and the same
  table each time for fonts of the native luaotfload, as luaotfload's
  (luatexja adds its data to them); such a table returned again by the
  callback stands for its font.
* Lua: `token.scan_glue` returns a glue_spec node, as in LuaTeX, not a
  table.
* luaotfload: `luaotfload.parsers.font_request`, the LPeg pattern that
  parses font requests into tables (luatexja reads the features asked
  for with it).
* luaotfload: the fontloader's tables of OpenType fonts in their Lua
  table, built when first read: `shared` (features, `rawdata` with the
  `metadata` and the glyph `descriptions`, vertical metrics included),
  `resources` (`cidinfo`, layout `features` and `sequences`,
  `duplicates`, `variants`, `marks`), `properties` and luaotfload's
  other fields, as lualatex has them (checked on Harano Aji Mincho:
  identical but for the unicode of unencoded glyphs). luaotfload's
  `define_font`, taken out of the callback by a package to call it
  itself, returns these tables.
* luatexja (TeX Live 2026, #6): documents typeset with it, the sample
  of the issue identical to lualatex's.
* luaotfload: variation selectors in fonts with variation sequences
  (cmap format 14): the selector goes and the character before it
  becomes its variant, as in lualatex (`葛` and U+E0100 in Harano Aji;
  they were a glyph and a space).
* Lua: a freed user_defined whatsit keeps its value until the node is
  used again, as in LuaTeX (luatexja reads its `\inhibitglue`
  whatsits after freeing them: `\inhibitglue` did nothing).
* Lua: `node.insert_before` and `node.remove` find the node before the
  current one from the head when its `prev` does not link back to it,
  as LuaTeX does (luatexja's ruby joins lists with `setnext`: the glue
  between groups of a jukugo ruby was missing).
* Box displays show rules of subtypes 3 and 4 as `\norule` and
  `\userrule`, and the math ones without a name, as LuaTeX does
  (luatexja's struts are empty rules).
* Lua: `node.insert_after` and `node.insert_before` insert the node
  only, not the list it may start, as LuaTeX does (luatexja's ruby
  made loops); without a current node, at the tail.
* Lua: `node.direct.getdata` and `setdata` of user_defined whatsits get
  and set their value (luatexja's ruby keeps its data there).
* The `process_input_buffer` callback, for the lines of files and
  `\read` streams (luatexja ends lines after Japanese characters with
  a comment character, and its listings support marks them).
* lualibs' `utf.len` counts an invalid byte as a character, as in
  lualatex (it was nil, and luatexja's input callback failed);
  `utf.characters` and `utf.values` are LuaTeX's string functions.
* Lua: math nodes made by `node.new` (noads, fractions, fences,
  kernels, delimiters, choices) have their fields, zero, as in LuaTeX;
  a `sub_box` or `sub_mlist` kernel takes its list (luatexja puts
  Japanese characters in math in such boxes).
* Lua: `node.direct.setfont(n, font, char)` sets the character too.
* lualibs' `utf.byte(s, i, j)` counts characters, as in lualatex (it
  gave the first character whatever `i`; luatexja's input callback
  looked at the wrong one, and lines after Japanese text got spaces).
* luaotfload: lualibs, loaded by luatexja, does not announce itself a
  second time in the log.
* Lua: `font.current(f)` is a local assignment, as in LuaTeX (it
  outlived the group; luatexja's `\ltjjachar` left the rest of the
  paragraph in a Japanese font).
* Speed: the current attribute list is made from the attribute
  registers up to the highest one set, not from all 65536, after each
  change (luatexja changes attributes all the time: its manual's
  passes take 30 s instead of 40, as lualatex's do).
* Alignments: an `\halign` row goes through the hyphenate, ligaturing
  and kerning callbacks before `hpack_filter`, as in LuaTeX (luatexja
  freed nodes twice, and table cells with a size change lost their
  contents).
* luaotfload: a list with a combining character is normalized whether
  the font has that character or makes it a mark in GDEF (Harano Aji
  composes `か` and U+3099, `A` and U+030A, as in lualatex; they were
  left apart, with a `.notdef` for U+030A).
* luaotfload: OpenType fonts' Lua tables have luaotfload's unrounded
  `parameters` and character metrics, italic corrections included
  (luatexja computes baseline shifts and its `\/` from them: vertical
  paragraphs were 1 sp off), the legacy
  `family` and `subfamily`, the design size, and a `defaultvheight` of
  0 without vertical metrics.
* luaotfload: OpenType features turned on or off in a font's
  `shared.features` after loading it apply to its later lists, as in
  luaotfload's node mode (luatexja turns `vrt2` on in its vertical
  fonts: vertical brackets and punctuation).
* Fonts: where a variation selector goes (in a font with variation
  sequences), the glyphs after it keep their own nodes: they took those
  of the characters before them, and with them what luatexja had
  recorded (the JFM glue around full-width commas after an ideographic
  variation sequence was wrong).
* Error context lines cut at their start ("...") leave out the rest of
  a character cut in the middle, as LuaTeX does (they showed its last
  bytes).
* Fonts: colour bitmap fonts (`CBDT`/`CBLC`, as Noto Color Emoji) in
  `mode=harf`, as luaotfload draws them: each glyph is a PNG image the
  size of the character, whose height and depth come from the image;
  emoji joined with zero width joiners make one glyph (HarfBuzz now
  shapes such text in harf mode); glyphs without an image (a joiner, a
  missing character) go to the null font. Unencoded glyphs of such fonts
  get codes from 0x130000. The PDF failed with "missing table loca"
  (luatexja's Japanese manual shows emoji).
* Lua: `node.family_font` takes the size as second argument (script,
  scriptscript), as in LuaTeX; it always gave the text font (luatexja
  shifted Japanese characters in scripts by its full
  `yalbaselineshift`).
* luaotfload: single adjustments (`palt`, `halt`) are kerns before
  and after the glyph, as in luaotfload's node mode, not an offset and
  one kern; the last glyph's kern stays at the end of the list. Pair
  kerns go before the second glyph (after marks between them). A glyph
  with such a kern after it has luaotfload's `injections` property,
  which luatexja reads to keep that kern with its character (the glue
  between Japanese characters came before it), and the GPOS sequences
  of a font's `resources` have luaotfload's coverage tables (where
  luatexja looks up pair kerns).
* luaotfload: `-normalize` turns normalization off: combining
  characters stay apart and compatibility ideographs stay themselves,
  as in luaotfload (luatexja's manual shows it); such a font is not
  shared with one of the same file and size that normalizes.
* luaotfload: the `extend=` and `slant=` font options: widths, italic
  corrections and the space and quad parameters are extended (heights
  and kerns are not), the font table has `extend` and `slant`, and the
  glyphs are drawn with LuaTeX's text matrix (`extend 0 slant 1`); a
  font first used extended has its `/W` widths and positions from the
  TeX widths. They were ignored.
* Vertical writing as with luatexja's `luatexja_cmapidv`: a font whose
  table has `writingmode = "vertical"` is drawn with its own
  `Identity-V` PDF font, its glyphs at the same x in one `TJ` array
  advancing downwards; hlist boxes of direction RTT are output as
  LuaTeX's backend does (the line running down from the box's top,
  glyphs centred on a vertical baseline). Vertical text in the
  luatexja manuals (which set `luatexja_cmapidv`) was drawn
  horizontally.
* luaotfload: font colours (`color=`) go into boxes packed without
  callbacks, the colour carried in and out of them, as luaotfload does
  (luatexja's boxes of single characters: its vertical text in
  `TateFeatures={Color=…}` was black); a box already coloured still
  ends a coloured run.
* luaotfload: a character the font has that NFC maps to one character
  of another width stays (Harano Aji's full-width U+212B, whose Å is
  proportional), as in luaotfload; it was replaced.
* Lua: the attribute nodes that walking an attribute list yields have
  their `id`, `subtype`, `number` and `value` for `node.direct.getid`,
  `getsubtype` and `getfield` too (they gave nil): luatexja's glue
  between characters inherited attributes it should not have (its ruby
  at the end of a paragraph failed with "attempt to index a nil
  value").
* Lua: `hpack_filter` and `vpack_filter` get the size and pack type of
  the box specification, `\boxmaxdepth` (vpack), the box's direction
  and its attribute list, as in LuaTeX; they got only the list and the
  group (lua-ul underlined the inside of luatexja's ruby boxes under
  `\underLine` and `\highLight`).

## 1.6.0 (2026-10-31)

A language server, the retex manual, and MetaPost in process. The
details are in the sections of the betas below.

Highlights since 1.5.0:

* **`retex lsp`**, a language server for editors (Neovim, Helix,
  Emacs…): the build's errors and warnings where they are, with retex's
  explanations and fixes as quick fixes; the hints about the source as
  you type; hover, go to definition (into the TeX tree too),
  references, completion of commands, environments, labels and
  citation keys, the outline.
* **The browser editor uses the language server** (compiled to
  WebAssembly, in its own worker, answering while a build runs); it
  opens **GitLab projects** and commits edits back, to the branch or
  to a merge request; a first build shows its pages after the first
  pass; rebuilds as you type are quiet.
* **The retex manual** (`docs/manual`, typeset by retex): installing
  and using retex, the messages, bibliographies and indexes, every
  option and environment variable, the comparison with lualatex,
  timings, provenance and testing; published on the site, and opened by
  the browser editor on a first visit.
* **MetaPost in process** (`retex-mp`, ported from MetaPost 2.11's
  public-domain sources, results matching mpost's) behind LuaTeX's
  `mplib` interface: luamplib figures are drawn without an external
  program. ProfCollege's 619-page manual, MetaPost throughout, is in
  the corpus and differs from lualatex's on 2 pages.
* **Faster multi-pass builds**: the natives now work in every pass,
  not only the first; ProfCollege's manual went from 1.29× to 1.54×
  lualatex's speed, the pgf/TikZ manual from 1.52× to 2.11×.
* **Closer to lualatex**: OpenType math kerns between characters and
  their scripts; luaotfload's kerning with spaces; luaotfload's font
  search order; `addfeature` kerns (libertinus-otf); xint and
  listofitems under `tex.write`; fontspec's feature tests;
  `tex.dimen.hoffset`-style parameter names (marginalia); `os.spawn`.
  florilegium's Lua ornaments build. 574 of the corpus's 617 documents
  (now with gregoriotex and marginalia) are pixel-identical to
  lualatex's.
* **TeX Live 2026**: the whole corpus checked with it as well as with
  TeX Live 2025; the cached format is rebuilt when TeX Live changes.
* **More image formats**: JBIG2 and JPEG 2000, embedded as LuaTeX
  embeds them, and GIF, WebP and TIFF, which lualatex refuses.

Since 1.6.0-beta.9:

* Lua: `kpse.find_file('y')` finds `y.tex` in the output directory, as
  LuaTeX does: LaTeX's `\IfFileExists{y}` and `\input{y}` failed for
  files there.

## 1.7.0-alpha.1 (2026-10-30)

retex as a library, from Rust and Python; a native datatool test.

* Library: the `retex` crate is a library under the program.
  `retex::Retex::new().compile(source)` (or `compile_file`) builds a
  document in process, as `retex doc.tex` does, to a `Document`: its PDF,
  `to_svg`, `to_odt`, `to_odp`, `to_html`, `to_markdown`, and its
  diagnostics, errors and log. Builds run one at a time, in a temporary
  directory; see the manual's new chapter, "retex in programs".
* Python: the `retex` package (`crates/retex-python`, PyO3, one abi3
  wheel for CPython 3.9 and later, built with maturin):
  `retex.Retex()(source).to_pdf()`, `to_svg()`, `to_odt()`, `to_html()`,
  `to_markdown()`, `save(path)`, diagnostics, `RetexError` for a build
  without output; `cargo xtask python` builds and tests the wheel.
* Natives: datatool's `\__datatool_if_starts_or_ends_with:nnTF`, which
  datatool runs for every known currency on every value it parses:
  ProfCollege's subset benchmark 16% fewer instructions, the same PDF.

## 1.6.0-beta.8 (2026-10-30)

ProfCollege's manual's last differences from lualatex's, which other
documents shared.

* Math: OpenType math kerns (`MathKernInfo`) between a character and its
  sub- and superscripts, as LuaTeX applies them. Erewhon, Garamond, New
  Computer Modern, KpMath, STIX Two and other math fonts have them;
  checked against lualatex on nine fonts, every script combination in
  three styles.
* Math: extensible delimiters asked for less than their shortest
  assembly keep that size (braces, `\underbrace`).
* `tex.runtoks`: a space starting a vertical list opened within it is
  ignored, as in TeX (luamplib's `TEX()` labels with a minipage were
  taller).
* luaotfload: kerning with spaces only for glue of positive width (not
  `\hspace*`'s zero-width glue, nor `\hfil`).
* Corpus: ProfCollege's manual differs from lualatex's on 2 pages (29
  before); the corpus on 87 pages (114 before), 574 of 617 documents
  identical.

## 1.6.0-beta.7 (2026-10-30)

Faster multi-pass builds: ProfCollege's manual 1.29× → 1.54× lualatex's,
the pgf/TikZ manual 1.52× → 2.11×.

* Natives: their state (pgfmath, the dependency tracker) is renewed for
  each engine. It kept the control sequences of the first pass, so in
  every later pass the natives' checks failed and the macros ran
  instead: later passes were a third slower than the first.
* luaotfload: in node and harf modes, the kerning between a glyph and
  the space is added to the interword glue next to it, as luaotfload
  does. ProfCollege's manual differs from lualatex's on 29 pages instead
  of 103.
* Lua: `os.spawn` runs programs (an argument table or a command line,
  no shell; restricted shell escape allows the listed commands only).
* Lua: font tables have the fontloader's `shared.rawdata.metadata`
  (version, font name, full name, family name).
* Benchmarks: the corpus re-run, 574 of 617 documents identical, a full
  build a median 2.6× faster, the corpus 2.0× in total; the manual's
  provenance chapter covers MetaPost.

## 1.6.0-beta.6 (2026-10-29)

MetaPost in process: luamplib figures are drawn.

* MetaPost: a new crate, `retex-mp`, ported from MetaPost 2.11's
  sources (in the public domain): the language, paths, pens, equations,
  pictures, fonts (TFM files), and the scaled, double and decimal number
  systems (decimal written from the General Decimal Arithmetic
  specification, up to 38 digits). Results match mpost's.
* Lua: the `mplib` library runs it, with LuaTeX's interface (figures and
  their objects, `pen_info`, the `get_*` functions from scripts, the
  file finder and the `btex` and `runscript` callbacks); a first
  luamplib document is identical to lualatex's at 300 dpi.
* Lua: `tex.write` passes token objects through. xint's comparisons,
  written that way under LuaTeX, were all wrong (`\xinteval{2>1}` gave
  `[1, 0]`), and with them listofitems lists in ProfCollege.
* Lua: `luaotfload.aux.provides_feature` ignores a leading `+` or `-`,
  as fontspec passes features; fontspec's feature tests were all false,
  so realscripts faked superscripts and footnote marks.
* Lua: `kpse.new` instances, the `mp` file format, and
  `kpse.record_input_file` and `record_output_file`.
* Passes: a file that a pass writes and then reads back is not a reason
  to rerun (the ProfCollege manual's `.listing` never settled).
* Fonts: small capitals encoded in the private use area (Erewhon's)
  extract as their letters.
* Corpus: the ProfCollege manual (619 pages, MetaPost throughout),
  reproducible (fixed random seeds); entries can give engine options
  (`args`); documentation archives that ship their sources as a zip are
  unpacked. The gregoriotex example.

## 1.6.0-beta.5 (2026-10-29)

* Lua: an `mplib` library, without MetaPost. luamplib requires it when
  it loads, and ProfCollege loads luamplib, so every document using
  ProfCollege stopped with "module 'mplib' not found" (issue #4); now a
  document that draws no MetaPost figure compiles, and drawing one stops
  with an error saying that retex has no MetaPost yet.
* The manual's history lists the releases, with their dates and what
  each added.

## 1.6.0-beta.4 (2026-10-29)

TeX Live 2026: the whole corpus checked with it, and with TeX Live 2025.

* The cached LaTeX format is built again when TeX Live changes, not only
  when retex does.
* Fonts found in luaotfload's order: the system's before TeX Live's,
  unless a package (libertine, newtx, newpx, cochineal, XCharter) asks
  for TeX Live's first with `fonts.names.set_location_precedence`;
  fontconfig directories inside a TeX tree are not the system's.
* Hyphenation: no word starts after a hyphen that follows a non-letter,
  as in LuaTeX.
* Corpus: the doc package's index style is found in logs whose lines are
  cut.

## 1.6.0-beta.3 (2026-10-28)

* Lua: `tex.dimen`, `tex.count` and `tex.skip` (and `tex.getdimen`,
  `tex.setcount`…) take the names of TeX's parameters as LuaTeX does:
  `tex.dimen.hoffset` is `\hoffset`. The marginalia package, which
  reads them so, works (issue #2); its manual is in the corpus,
  identical to lualatex's.
* Corpus: an entry can take files from more archives (`also`), next to
  its main file.

## 1.6.0-beta.2 (2026-10-28)

Fixes.

* TeX Live 2026: babel's right-to-left support (`bidi=basic`) no longer
  stops with a Lua error: retex has lualibs' `table.swapped`, which
  babel 26 calls. The site's manual builds again.
* A main file that TeX cannot find (as with `TEXINPUTS=../../`, whose
  missing final `:` drops the current directory and the TeX
  installation from the search path) is reported as "file not found",
  with the variable to use, instead of "Emergency stop".
* After an upgrade, retex runs biber, BibTeX and makeindex again rather
  than keep the files an older retex wrote in `.retex/`.
* Browser editor: on the first load after the site changed, an older
  service worker no longer serves its own retex with the new site's
  format ("building the lualatex format failed" until the next reload);
  the format is downloaded whole before a build, again when the network
  fails.

## 1.6.0-beta.1 (2026-10-28)

A language server, for editors and in the browser editor, and the
retex manual.

* **The retex manual** (`docs/manual`, typeset by retex, in the manner
  of LaTeX package manuals): installing and using retex, the messages,
  bibliographies and indexes, `--watch`, the other outputs, editors and
  the browser editor, every option and environment variable, the
  comparison with lualatex, timings, provenance, and how retex is
  tested. It replaces the Markdown pages of `docs/`, and the site
  publishes it as `retex-manual.pdf`. Its front page is the hero page,
  Arabic and Hindi included: the browser's TeX tree now has the Noto
  fonts it needs.
* The browser editor opens the manual on a first visit, in the editor
  rather than on the Projects page: it is a project like the others, and
  its last part is a sandbox to change.
* The browser editor's first build of a project shows its pages after
  its first pass (the manual's after about 12 s, instead of 50), and
  the next passes replace them.
* The browser editor's rebuilds are quiet: the status keeps what the
  last build said, with a faint running line, and the problems panel
  opens by itself only for the first build of a project and the builds
  asked for (Build, Ctrl+S), not as one types. Ctrl-click where there
  is no definition shows the line in the PDF again.
* Files that a document writes in a subdirectory (`\include{chapters/one}`
  writes `chapters/one.aux`) no longer stop the build in retex's own
  directory for auxiliary files: the subdirectory is made there.
* The hints about the source skip the verbatim environments a document
  defines (fancyvrb's `\DefineVerbatimEnvironment`, `\newtcblisting`,
  `\lstnewenvironment`, or an environment that uses
  `\VerbatimEnvironment`), in its files or its own packages.
* **`retex lsp`**, a language server for editors (Neovim, Helix, Emacs…):
  the build's errors and warnings where they are, with retex's
  explanations and fixes as quick fixes, rebuilt on save; the hints
  about the source as you type, with "Fix all hints"; hover, go to
  definition (into the TeX tree too), references, completion of
  commands with their arguments, environments, labels and citation
  keys, the outline of sections and links to inputs. `--symbols` writes
  the index it uses, and the JSON records' schema is now version 2,
  stable.
* **The browser editor uses the language server**, compiled to
  WebAssembly and run in a worker of its own, so that it answers while a
  build runs: hover a command, a label or a citation for what it is;
  completion of commands (with their arguments), environments, labels
  and citation keys as you type; F12 or Ctrl-click for a definition,
  in the project or read only in the TeX tree; the hints update as you
  type. The problems and their fixes come from it too, and keep their
  place when you type during a build.

* **GitLab projects in the browser editor**: a Projects page (the
  editor's landing page) with the projects kept in the browser, the
  examples, and your gitlab.com projects once signed in with GitLab;
  a project opens by its address too. Edits are committed back from the
  editor, to the branch or to a new branch with a merge request, and
  the branch's new commits are taken in, merged with the edits. Opening
  a project shows what it is downloading, the archive's size as it
  comes.
* **More image formats**: `\includegraphics` reads JBIG2 and JPEG 2000
  files, LuaTeX's two other formats (graphicx's driver leaves out
  `.jp2` and `.jpx`; retex declares them), and GIF (the first frame),
  WebP and TIFF files, which lualatex refuses. JBIG2 and JPEG 2000
  images are embedded as LuaTeX embeds them, with the same sizes and
  the same pages (checked against LuaTeX 1.22); the others are decoded
  once and kept in the image cache, transparency included.
* An image that cannot be decoded when the PDF is written is reported as
  an error and leaves an empty space; the PDF used to refer to an image
  it did not contain, silently.

## 1.5.0 (2026-10-27)

Accessible PDFs, rebuilds that skip what has not changed, and a faster
browser editor.

Highlights since 1.4.0:

* **Accessible PDFs**: `retex --accessible` makes a tagged PDF/UA-2
  with LaTeX's own tagging and says what screen readers would miss;
  the PDFs pass veraPDF's PDF/UA-2 profile. The browser editor exports
  them too.
* **The figure cache**: unchanged TikZ pictures are replayed instead of
  typeset, rebuilds of TikZ-heavy papers 22–35% faster, with the same
  PDF byte for byte.
* **Faster rebuilds in the browser editor**: they resume from
  `\begin{document}` from a memory image of the engine, about three
  times faster.

The details:

* `--accessible`: a tagged, accessible PDF (PDF/UA-2) with LaTeX's own
  tagging, for a document that does not ask for it, and checks of what
  screen readers need: a title, a language, alternative text for images
  and TikZ pictures (whose drawings LaTeX otherwise hides from screen
  readers without a word). The checks also run for documents with
  `\DocumentMetadata{tagging=on}`. retex's tagged PDFs have the same
  structure as lualatex's and pass veraPDF's PDF/UA-2 profile; LaTeX's
  tagging messages are explained (missing alternative text, formulas
  without MathML, the language taken by default, beamer).
* The browser editor exports an accessible PDF (the export menu's first
  item) and lists what screen readers would miss among the problems.
* The browser editor's rebuilds resume from `\begin{document}`: the
  first build of a project takes a memory image of the engine once the
  preamble is done, and the next builds start from it while the
  preamble's files are unchanged, every pass of the rebuild (the article
  example's rebuild after an edit: 1.3 s instead of 3.9 s; the beamer
  example's 2.2 s instead of 5.5 s).
* The figure cache: a TikZ picture
  that has not changed, in the same state, is replayed from the cache
  instead of typeset (`docs/design/figure-cache.md`), for now the
  pictures in a paragraph or a formula; on TikZ-heavy papers, rebuilds
  22–35% faster, with the same PDF byte for byte. On by default
  (`RETEX_FIGURES=off` turns it off), not in the compatibility mode.
  `RETEX_FIGURES=stats` shows what could be cached, `verify` checks.
* Messages that packages write from `\end{document}`'s hooks (tagpdf's,
  luamml's) are no longer shown as notes.
* `cargo xtask corpus run --prelude TEX`: TeX code both engines run
  before each document (to compare tagged builds, say); entries can
  run jobs before the document (`prepare`).

## 1.4.0 (2026-10-26)

Bibliographies and indexes without external programs, HTML and Markdown
output, and a browser editor that marks the problems in the source,
fixes them, and goes between the source and the PDF. The details are in
the sections of the betas below.

Highlights since 1.3.0:

* **BibTeX, biber and makeindex in process**: retex reimplements the
  three tools, with the same output byte for byte on almost all of their
  test cases (BibTeX 1249 of 1249, biber 148 of 149, makeindex 546 of
  549). No external program is needed, so bibliographies and indexes
  work in the browser editor too. biber's syntax errors are reported at
  their line of the `.bib` file, in words.
* **HTML and Markdown output** (experimental), from the same analysis as
  the ODT output.
* **The browser editor** (https://retex-ef747d.gitlab.io/):
  - problems marked in the source (gutter icons, wavy underlines, help in
    a popover), with fixes applied in one click or all hints at once;
  - SyncTeX between the source and the PDF, and the PDF's links;
  - the LaTeX format and the files each example reads come with the
    site, so a first visit no longer builds the format: its first build
    of the article takes about 18 s on GitLab Pages;
  - what a build is doing shown as it runs, and the version of retex in
    the page.
* **Fixes**: hints retex can fix (`...` for `\dots`, `x^10`, straight
  quotes, `{\bf …}`, a missing tie before `\ref`) and misspelled
  commands carry the change that fixes them; `--message-format=json`
  gives them as `fixes`, and writes `progress` records.
* **Clearer messages**: errors no rule explains no longer show TeX's
  help written for its interactive dialog; missing braces,
  `\endgroup` and `\left` without `\right` are explained; after a
  bibliography error, the warnings that follow from it are not shown.
* **A corpus of 614 documents** (arXiv papers and CTAN manuals, the
  beamer user guide among them) compared with lualatex's pages as
  images (`cargo xtask corpus`): 571 of 613 identical at beta.2, up
  from 559.
* **Engine fixes found with the corpus**, each checked against LuaTeX:
  - fonts: `\letterspacefont` and luaotfload's `kernfactor` and
    `letterspace` (microtype's `\textls`), `\ignoreligaturesinfont`,
    font names with spaces, font expansion of virtual characters,
    kerning of substituted characters in base mode;
  - paragraphs and math: hyphenation after explicit hyphens and around
    formulas, hyphens in formulas, `\prevgraf`, `\predisplaysize`,
    spacing after `\middle`, stretchy accents wider than their largest
    variant;
  - PDF: text extracted from TeX's dash and quote ligatures and from
    private-use ligatures, link rectangles under
    `\pdfextension setmatrix`;
  - Lua: the `append_to_vlist_filter` callback and
    `node.prepend_prevdepth` (lua-ul).
* Faster documents with multi-stream PDF figures (2–2.5× faster clean
  builds on a paper with 35 of them).
* `--watch`: page checkpoints that connect late are no longer lost, so a
  rebuild resumes from the page edited.

Since 1.4.0-beta.6:

* SyncTeX in the browser editor: a double-click in the PDF goes to the
  line under it. It went to the line where LaTeX's output routine ran
  (line 70 or 204 of the article example) because the lookup preferred
  the widest box around the point. From the source to the PDF, the mark
  covers the line's first stretch of text only.

## 1.4.0-beta.6 (2026-10-26)

* The browser editor shows what a build is doing after "Building…": the
  file it downloads, the file it reads in the preamble, the pass and the
  page (`pass 2, page 5 of 12`), the tools between passes; and the
  version of retex in the page, with its commit, beside the name.
* `--message-format=json` writes `progress` records: the pass, the pages
  shipped and expected, the file read before the first page, the step
  between passes.
* The browser version could fail to load the engine on a first visit in
  Chrome ("Response body loading was aborted"): the downloads through
  the service worker broke off together. The engine and the indexes are
  now downloaded again, and the service worker falls back to the
  network when its cache fails.
* The corpus includes the beamer user guide (238 pages,
  raster-identical): entries can run jobs before the document
  (`prepare`), here the decks that make its pictures of the themes.

## 1.4.0-beta.5 (2026-10-26)

* The browser version's first build of a project made from an example
  fetches the files the example reads all at once, instead of one after
  the other as retex reads them (listed when the site is built): a
  first visit takes about half as long.

## 1.4.0-beta.4 (2026-10-26)

* The browser version could stop at its first build ("not fetched"): a
  race between the page and the build worker over a fetched file, now
  fixed; the engine and the tree's index are fetched again when the
  network fails, as the tree's files are.

## 1.4.0-beta.3 (2026-10-26)

The browser editor marks the problems in the source and applies the
fixes retex knows, and no longer builds the LaTeX format on a first
visit; clearer bibliography errors.

* The browser editor shows the problems in the source: an icon in the
  gutter of their lines, the text they are about underlined with a wavy
  line, and their help in a popover (hover the text, click the icon, or
  Ctrl-. at the cursor).
* Fixes: hints that retex can fix (three periods for `\dots`, `x^10`,
  straight quotes, a hyphen in a range, `{\bf …}`, a missing tie before
  `\ref`, …) and misspelled commands (`\textbff` for `\textbf`) carry
  the change that fixes them; the browser editor applies them from the
  popover or the problem list, or all the hints' at once.
  `--message-format=json` gives them as `fixes` (column, end_column,
  replacement).
* The browser version fetches the LaTeX format, made with the site
  (`cargo xtask wasm --site` runs the engine on the editor's examples in
  Node), instead of building it on the first visit.
* biber's syntax errors are reported at their line of the `.bib` file,
  in words ("entry not closed before `@article`"), and marked there in
  the browser editor; after a bibliography error, the warnings that
  follow from it (empty bibliography, undefined citations, "Please
  (re)run Biber") are not shown.
* Errors no rule explains no longer show TeX's help, written for its
  interactive dialog; "Missing } inserted" and its kind are explained.

## 1.4.0-beta.2 (2026-10-25)

The browser editor goes between the source and the PDF (SyncTeX) and
follows the PDF's links; more corpus documents are identical to
lualatex's (571 of 613).

* SyncTeX in the browser editor: a double-click in the PDF preview goes
  to the source line there (in its file), a Ctrl- or Cmd-click in the
  source shows where the line is in the PDF.
* The browser editor's PDF preview has the document's links: internal
  ones (contents, references, the index) scroll the preview to their
  target, web ones open a tab.
* Hyphenation: after the discretionary of an explicit hyphen, the later
  words of a run of glyphs are hyphenated, only the word attached to the
  hyphen is not (as in LuaTeX: URLs set as text).

## 1.4.0-beta.1 (2026-10-25)

Bibliographies and indexes without external programs, HTML and Markdown
output, and a test corpus of 613 documents (arXiv papers and CTAN
manuals) compared page by page with lualatex.

Highlights:

* **BibTeX, biber and makeindex in process.** retex reimplements the
  three tools, with the same output byte for byte on almost all of their
  test cases (BibTeX 1249 of 1249, biber 148 of 149, makeindex 546 of
  549), so no external program is needed: bibliographies and indexes now
  work in the browser editor too.
* **HTML and Markdown output** (experimental), from the same analysis as
  the ODT output.
* **The corpus**: 613 documents that lualatex compiles, compared with
  lualatex's pages as images; the engine fixes it led to are listed
  below.

Changes:

* BibTeX runs in process: retex-bib reimplements BibTeX 0.99d, with the
  same `.bbl` file byte for byte on every case of the test corpus (1249
  runs: every style of TeX Live on three databases, the corpus
  documents). No `bibtex` program is needed, which is what bibliographies
  in the browser need. `RETEX_BIB=external` runs the installed `bibtex`
  and `biber` instead.
* biber runs in process too: retex-bib reimplements biber 2.21 for
  biblatex (`.bcf` control files, BibTeX data sources, names, dates,
  sorting with its own Unicode collation, labels, uniqueness, crossrefs,
  sets, source maps), with the same `.bbl` file as biber on 148 of the
  149 corpus cases. No Perl or `biber` program is needed.
* makeindex in process (`crates/retex-index`): the same `.ind` files as
  makeindex 2.17, its transcript and messages, without the external
  program, so documents with an index also build in the browser. The
  pass driver uses it, with doc's `gind.ist` for `.dtx` documentation,
  and now also makes doc's change history (`.glo` into `.gls` with
  `gglo.ist`); makeindex commands a document runs through the shell
  escape (imakeidx's indexes) run in process too, in the default mode.
  `RETEX_MAKEINDEX=external` runs the installed program.
  `cargo xtask index` compares it with the installed makeindex on
  hand-written, generated, style and corpus cases (`docs/makeindex.md`).
* `--output-format=html` and `--output-format=md` (experimental): the
  flowing text of the ODT output as one HTML file or as Markdown. HTML:
  headings, the title page as the header, lists, tables, floats as
  figures with their captions, footnotes at the end linked both ways,
  references linked to their labels; the text in the document's fonts
  (embedded) and sizes with TeX's alignment, indents and spaces,
  two-column text in two columns (one on narrow screens); formulas,
  TikZ pictures and PDF figures as SVG in the page, images as data URLs.
  Markdown (CommonMark with GitHub's tables and footnotes): emphasis,
  strong emphasis and code from the fonts, links, footnotes, pipe tables;
  pictures as PNG files in `<job>_files/`.
* Faster documents with PDF figures: a figure page whose contents are
  several streams (as many plotting tools write them) has them joined
  and compressed once, then kept in the cache for the next passes and
  builds. A paper with 35 such figures: 2–2.5× faster clean builds, 2×
  faster rebuilds; the PDF is unchanged.
* `\ignoreligaturesinfont` takes a font and no value, as in LuaTeX
  (microtype's `\DisableLigatures` stopped with "Missing number"), and
  the font then makes no ligatures.
* `\letterspacefont` makes a letterspaced font (it was the font itself),
  as microtype's `\textls` and letterspaced small caps ask for with
  TeX metric fonts.
* OpenType fonts with luaotfload's `kernfactor=` or `letterspace=`
  option (microtype's `\textls`) are letterspaced as luaotfload does:
  kerns between glyphs, wider word spaces, inside discretionaries too.
* OpenType fonts requested by a name with a space are named in quotes,
  as luaotfload does, so LaTeX's font substitution can reload them
  (`\slshape` in a sans family without slanted shape stopped with "not
  loadable").
* Hyphens in a formula no longer become discretionaries in a paragraph
  (apacite's URLs, set as math, broke after their hyphens).
* PDF text: ligatures whose character is in the private use area (Linux
  Libertine's "Th") are extracted as their letters, as with LuaTeX.
* Stretchy math accents wider than their font's largest variant use the
  font's assembly, as in LuaTeX (unicode-math's `\overbracket`,
  `\underbracket`, `\overbrace` over wide formulas).
* The `append_to_vlist_filter` callback is called, as in LuaTeX, for
  boxes, paragraph lines, displays and alignment rows appended to a
  vertical list, and `node.prepend_prevdepth` adds TeX's interline glue
  (lua-ul's underlines set the depth of their lines through them).
* The browser editor: the preview shows the PDF, HTML or Markdown; the
  examples use biber (the article), BibTeX (the ACM and IEEE papers) and
  makeindex (a new report with an index); links to the project.
* `--watch`: page checkpoints that connect late (on a busy machine) are
  no longer lost, so a rebuild resumes from the page edited.
* Engine fixes found with the corpus, each compared with LuaTeX's output:
  `\prevgraf` is that of the innermost vertical list (lineno numbered a
  phantom line after displays); `\predisplaysize` counts the replacement
  text of discretionaries; no hyphenation in a glyph run that ends at
  math, a mark or a discretionary, nor inside a formula's text; the atom
  after `\middle` is spaced as after a closing delimiter; font expansion
  stretches the moves of virtual characters; the local fonts of virtual
  fonts are shared with later `\font` requests of their size; a
  character substituted in base mode kerns with its new glyph; link and
  annotation rectangles follow `\pdfextension setmatrix`.
* ODT output: the letters of the LaTeX logo stay on their line (a line
  break was put before the raised A).

## 1.3.0 (2026-10-24)

retex in the browser, a reworked command line, much faster expl3 and pgf
documents, and OpenDocument output. The details are in the sections of
the alphas and release candidates below.

Highlights since 1.2.0:

* **retex in the browser** (experimental): an editor that typesets the
  document as you type, entirely in the browser, with errors marked at
  their lines and export to ODT, ODP and SVG. The engine is a
  WebAssembly module, and the TeX packages are fetched once and kept in
  the browser. Try it at https://severin-lemaignan.gitlab.io/retex; the
  site is built with `cargo xtask wasm --site` and published by GitLab
  CI.
* **A reworked command line**: errors no longer stop the run, and the
  reports are quieter and ordered (errors first, each with its line and
  help). BibTeX, biber and makeindex problems are reported with their
  `.bib` line. `--watch` shows each rebuild's status and never hangs at
  TeX's error prompt. `--message-format=short|json` is there for editors
  and tools, and terminals get colours, clickable locations and
  progress in the tab.
* **Faster expl3 and pgf**: expl3's regular expressions and intarrays,
  and more of pgfkeys and pgfmath, run natively. One pass of
  tabularray's documentation takes 21 s (158 s in 1.2.0, lualatex 76 s),
  of pgf's manual 122 s (lualatex 268 s).
* **OpenDocument output** (experimental): `--output-format=odp` turns a
  beamer presentation into an Impress presentation, with editable text,
  lists, overlays as animations, notes, transitions and embedded media.
  `--output-format=odt` turns an article, report or book into a Writer
  document with headings, lists, footnotes, tables, cross-references and
  floats.
* **SVG output with editable text**, the pages side by side for
  Inkscape, and files about five times smaller.
* `retex profile doc.tex` shows where a pass spends its time (phases,
  pages, packages, macros), and `retex explain '\cmd' doc.tex` shows
  what a command is and where it was defined.
* Fixes found by a corpus of arXiv papers and CTAN documentation, and
  luapstricks support.

Since 1.3.0-rc.3:

* The editor in the browser builds the LaTeX format again on the
  deployed site: the site's TeX tree now holds every file the format
  reads (`glyphtounicode.tex` was missing, and the format waited on it
  forever).
* The editor starts compiling while the TeX tree downloads, instead of
  once it is in the browser's cache.
* New examples in the editor: a longer article that presents retex, with
  made-up mathematics, a TikZ diagram and a pgfplots chart, and slides in
  a modern Beamer class of their own (`retexslides.cls`). The site's tree
  holds whatever the examples load.
* A logo, used as the editor's favicon; the README links to the editor
  on GitLab Pages.

## 1.3.0-rc.3 (2026-10-24)

* SVG output: the text is editable text (in the fonts' families, each
  character at its place) instead of glyph outlines with an invisible
  copy on top, which Inkscape let one edit without changing what it
  showed. With the fonts installed, the pages differ from the outlines by
  anti-aliasing only; math and scripts that need shaping stay outlines.
  Files are much smaller (22 KB instead of 118 KB for the editor's
  article).
* SVG output: the pages are side by side, and the document has the first
  page's size, as Inkscape expects (its first page held all the others).
* The editor in the browser keeps the LaTeX format in the browser's
  cache: after a reload, the first build takes 1.6 s instead of 4.9 s.
  A build or export that fails without an error shows what the engine
  printed.

## 1.3.0-rc.2 (2026-10-24)

The second release candidate of 1.3.0: retex in the browser.

The browser version (experimental, see `docs/design/browser.md`):

* retex builds as a WebAssembly module (`cargo xtask wasm`, with a
  nightly toolchain and wasi-sdk), and `cargo xtask wasm --site DIR`
  builds a static site: an editor page that typesets the document as you
  type, entirely in the browser, with the PDF beside the source, errors
  and warnings marked at their lines and listed with retex's help, the
  project's files (dropped or chosen) kept in the browser, example
  projects, and export to ODT, ODP and SVG.
* The site carries a selection of TeX Live (the classes of papers,
  theses and slides, and the packages papers use most: 8080 files,
  185 MB), of which a document fetches the files it reads.
* GitLab CI publishes the site on GitLab Pages, at every push to the
  default branch and every release.

Fixes:

* `-recorder` lists the OpenType fonts loaded by name, the font map and
  the Type 1 fonts the PDF embeds, as LuaTeX does.
* Messages that packages write to the terminal are no longer shown as
  warnings when their files are in a TeX tree under the working
  directory (`texmf…`).

## 1.3.0-rc.1 (2026-10-23)

The release candidate of 1.3.0: OpenDocument text output, and fixes found
by the corpus.

OpenDocument text documents (experimental, see `docs/design/odf.md`):

* `--output-format=odt` writes an article, a report or a book as an
  OpenDocument text document that LibreOffice Writer treats as its own:
  the paragraphs flow in reading order (a column after the other, the
  hyphens of TeX's hyphenations dropped), with their alignment, indents
  and spacing, in the document's fonts (embedded); headings are
  headings with outline levels, the title, authors and date paragraphs
  of their styles; lists are lists, footnotes notes; formulas and TikZ
  pictures are pictures in the lines, displayed ones paragraphs of their
  own; floats keep their pictures and captions together, the captions
  numbered by Writer; labels are bookmarks and references links;
  tabulars are tables; two-column text is two columns; the page is the
  PDF's, its margins LaTeX's text block, the page number a field.
* The presentation output shares the conversion (the crate is now
  `retex-odf`): tabulars become tables there too, the URW fonts of
  `times` & co. are replaced by TeX Gyre's, and words set with spaces
  of a fifth of an em or less no longer run together.

Fixes:

* `--compat=lualatex`: what BibTeX and makeindex report (entries defined
  twice in a `.bib` file, entries makeindex rejected) no longer changes
  the exit status, which is lualatex's own.
* makeindex runs with doc's style (`gind.ist`) for documentation made
  with doc, l3doc or ltxdoc, whose index entries it rejected by the
  thousands.

The README is shorter: the highlights first, then installation
(`docs/install.md`), usage (`docs/usage.md`), the comparison with
lualatex (`docs/lualatex.md`), benchmarks (`docs/benchmarks.md`) and the
clean-room provenance (`docs/provenance.md`) on pages of their own.

## 1.3.0-alpha.2 (2026-10-23)

Fixes to the OpenDocument presentation output (`--output-format=odp`):

* A PDF figure included with `\includegraphics` keeps its text: it is a
  picture of its own, as TikZ pictures are (its labels used to be piled
  up in a text frame over the slide).
* Text frames follow TeX's boxes: the paragraphs set in one vertical
  list (the frame's body, a column, a block's body, a table cell) share
  a frame, which makes the slides easier to edit and keeps TeX's line
  breaks in more places (paragraphs were grouped by their positions
  alone, a line above a row of blocks with the first block, say).

## 1.3.0-alpha.1 (2026-10-23)

An alpha release, to test three larger changes before 1.3.0: a reworked
command line, much faster expl3 and pgf documents, and an experimental
OpenDocument output for beamer presentations. One pass of tabularray's
documentation takes 21 s (lualatex 76 s), of pgf's manual 122 s
(lualatex 268 s); see the README for more timings. The output of all
the corpus documents is unchanged.

* `retex profile doc.tex`: one pass with a sampling profiler, then where
  the time went: phases and slowest pages, the time reading each
  package's files, the time in each package's macros, Lua, font loading
  and the rest of the engine's work, and the slowest macros.
  `--stacks=FILE` writes the samples for flame graph tools. It replaces
  the `RETEX_MACRO_PROFILE` environment variable.
* `retex explain '\section' doc.tex`: what commands are at
  `\begin{document}` (macro, primitive, …; what a macro expands to),
  where they were defined (file and line) and redefined, the other names
  with the same meaning, the command behind a robust command, a command
  with an optional argument or a document command (with its argument
  specification), whether retex runs it natively, and similar names for
  undefined ones. Without a document, in a minimal `article` document.
* The formats retex builds record where their macros are defined
  (`\newcommand` at `latex.ltx:1237`), for `retex explain` and
  `retex profile`; formats built before load as they did.
* Faster expl3 intarrays, and so l3regex and the packages built on it
  (mhchem's `\ce`, tabularray, codehigh): their Lua functions run
  natively. One pass of tabularray's documentation: 158 s to 101 s
  (lualatex 91 s).
* expl3's regular expressions (l3regex) run natively: matching,
  counting, extracting, splitting, replacing and regex cases, with
  exactly the TeX code's results and the state it leaves (syntax with
  errors and a few rare features still run as TeX). One pass of
  tabularray's documentation: 91 s to 26 s; arXiv 2207.01162 (mhchem's
  `\ce`): 4.1 s to 1.1 s; an l3regex benchmark: 3.0 s to 0.05 s.
* pgfkeys and pgfmath run natively in more cases: the dispatch of a key
  (trimming, paths, `\pgfkeys@unpack`), `\pgfutil@ifnextchar`, and
  expressions with `\pgfkeysvalueof`, `\csname`, `\expandafter` and
  `\ifcsname`. One pass of pgf's manual: 12% faster, chemfig's 9%.
* luapstricks (pstricks with LuaLaTeX): virtual fonts from Lua, the `vf`
  library, `\latelua` functions and `\luafunction` calls.
* Fixes found by the corpus of arXiv papers and CTAN documentation
  (`xtask corpus`, see `docs/corpus.md`): bitmap (PK) fonts, font names
  shared by several members of a family, a shipped `.bbl` file kept when
  its databases are missing, BibTeX databases looked up as BibTeX does,
  discretionary kerns of base-mode OpenType fonts, left protrusion, math
  delimiters, `\pdfextension fontattr`, `node.current_attr`, and more
  of luaotfload's and the `token` library's functions.
* `--watch` no longer stops when a build after an error finds an output
  file gone, and no longer watches the files the build writes.
* Several retex started at once after an update no longer fail with
  "not a format file for this version of retex": each builds the format
  in a directory of its own.

The command line, reworked (see `docs/design/cli-ux.md`):

* **Errors no longer stop the run** in the default mode, on a terminal
  or not: every error is reported and the passes that settle the
  references run. `--interactive` brings back TeX's error dialog (never
  with `--watch`, which used to hang at it until someone pressed Enter);
  `-interaction` and `--compat=lualatex` behave as before.
* **Quieter, ordered reports**: no banner, the passes and tools named
  only with `--verbose`; errors before warnings, ten of each in full and
  ten more on one line, the rest counted; more than three layout
  warnings on one line each. The summary leaves out zero counts, says
  whether an older PDF is kept, and is one line with ✓ or ✗ on a
  terminal. `-q` shows only errors; `-h` and `-v` are `--help` and
  `--version`.
* **BibTeX, biber and makeindex** problems are diagnostics with the
  `.bib` line, shown once per build and counted (they used to be dumped
  raw after every pass, with exit status 0).
* **What the document writes or shows** (`\typeout`, `\message`,
  `\show`, `\showthe`) is listed as notes; `\show` no longer makes the
  exit status 1.
* **`--watch`**: on a terminal each rebuild clears the screen and ends
  with a status line (the time, where it resumed, whether the errors are
  fixed, what changed); separator lines through a pipe; the window title
  shows the state; Enter forces a full rebuild; `--no-clear`, `--notify`,
  `--open`.
* **For editors and tools**: `--message-format=short` (`file:line:col:
  error: …`, also selected by `-file-line-error`) and
  `--message-format=json` (JSON Lines on stdout, also for `profile` and
  `explain`).
* **Terminals**: `--color=auto|always|never`, the real terminal width,
  ASCII symbols without a UTF-8 locale, long source lines cut to the
  window, clickable locations, PDF and log (`--hyperlinks`,
  `--hyperlink-format=vscode`, …), progress in the tab or taskbar on
  terminals that show it, Ctrl-C leaving the terminal clean (status 130),
  internal errors reported as bugs (status 101).
* `--help` is grouped, with examples; `--version` names the TeX Live
  release and the LaTeX version.

OpenDocument presentations (experimental, see `docs/design/odp.md`):

* `--output-format=odp` writes a beamer presentation as an OpenDocument
  presentation for LibreOffice Impress (and, through it, PowerPoint):
  editable text in the document's fonts, at TeX's positions with its
  line breaks; frame titles and the title page as title placeholders;
  itemize, enumerate and description lists as lists; TikZ pictures and
  the formulas that cannot be text as pictures; overlays as animations,
  paragraph by paragraph; `\note` in the notes view; links; slide
  transitions; and movies, sounds and launched media files embedded and
  played in place.

## 1.2.0 (2026-10-21)

Faster `--watch` rebuilds, programs for Linux, Windows and macOS, and a
manual page. `--watch` resumes from the last page before an edit and
reuses the previous build's pages after it: on the 30-page proposal, an
edit shows in the PDF in 0.5 to 1.1 s (Linux). **Windows and macOS
support is experimental**: retex builds for both, and the Windows build
passes the tests and typesets the samples identically under Wine, but
neither has been run on a real Windows or macOS machine yet. Reports are
welcome. From this release on, each release has programs for Linux
(x86_64), Windows (x86_64) and macOS (Apple silicon and Intel), and tags
are the version without a `v`.

* Release programs: a tag's GitLab pipeline (`.gitlab-ci.yml`) builds
  retex for Linux, Windows and macOS and creates the release with them;
  in a pipeline run from the web UI, the build is started by hand. Tags
  are the version without a `v` from now on (`1.2.0`).

* Windows and macOS (experimental): retex builds and runs. On Windows, kpathsea paths use
  `;`, the fonts of `%WINDIR%\Fonts` and the user's font directory are
  found by name, the cache is under `%LOCALAPPDATA%`, the console shows
  colours, and every pass runs from the start (no `fork` for preamble
  snapshots). On macOS, the standard font directories, the cache under
  `~/Library/Caches`, and preamble snapshots. Checked from Linux
  (`cargo xtask cross`): the Windows build typesets the samples identically
  under Wine; neither has been run on the real systems yet.

* SVG output: the text layer and the link areas are invisible in
  Inkscape too (`fill-opacity` 0 instead of CSS's `transparent`, which
  SVG 1.1 does not have and Inkscape painted black: the text appeared
  twice).

* A manual page, `retex.1`. `cargo install` puts nothing but programs in
  place, so a retex installed by cargo writes its page to
  `<cargo home>/share/man/man1` when it first runs, where `man retex`
  finds it. `--help` lists `-output-format=svg`.
* The hero sample shows Arabic and Hindi text set with babel.

* `--watch` reuses the pages after an edit too: from the first page where
  the state of the engine is again the previous build's (compared by
  fingerprint), the PDF is written at once from the new pages and the
  previous build's following ones; the rebuild goes on to the end to check
  it, and replaces it if they differ. The 30-page proposal: the PDF of an
  edit on page 2 is written in 0.6 s (2.7 s for the whole rebuild), of an
  edit on page 15 in 1.1 s (1.9 s).
* `--watch` resumes from the last page before an edit. Each pass keeps a
  checkpoint (a forked copy of the process, at most one every 150 ms of
  typesetting) once `\begin{document}` is done and after each page; a
  rebuild continues from the last one whose files are unchanged up to
  that point, with the PDF, the log and the `\write` files cut back to
  it. The 30-page proposal: an edit on page 29 rebuilds in 0.5 s, on
  page 9 in 1.8 s (2.5 s from the preamble snapshot), near the start in
  2.7 s; the PDF is the same as a fresh build's. Linux only. See
  `docs/design/incremental-rebuilds.md`.
* Preamble snapshots are taken where the document's own file begins the
  document. Packages that expand `\document` in the preamble to patch it
  (auxhook, loaded by zref and mdframed) made the snapshot come at that
  point, so every later pass and every `--watch` rebuild ran most of the
  preamble again (the 30-page proposal: full build 14.6 s → 11.7 s,
  rebuild 4.1 s → 2.5 s).

## 1.1.0 (2026-10-20)

Native macros, SVG images and SVG output, and TeX Live 2026. Hot macros of
LaTeX, expl3, pgf, xcolor, etoolbox and hyperxmp run as engine operations
(one pass of real-world documents up to 2× faster); `\includegraphics`
reads SVG files without Inkscape and `--output-format=svg` writes the
document as one multi-page SVG file; with TeX Live 2026's LaTeX format,
retex typesets as TeX Live 2026's lualatex (LuaTeX 1.24). Conformance:
with TeX Live 2025, unchanged from 1.0.0; with TeX Live 2026
(`--tl 2026`), retex passes every suite test that LuaHBTeX 1.24 passes
except the three accepted for 1.0 that also apply there. Fixes: `--watch`
no longer panics or hangs on rebuilds.

* SVG output: `--output-format=svg` writes the document as one SVG file
  instead of the PDF, laid out as Inkscape lays out a multi-page
  document (pages one below the other, each an `inkscape:page` and a
  layer group `pageN`). The PDF is translated: paths, colours, clipping,
  opacity, blend modes and soft masks, shadings, patterns, forms,
  images and links; glyphs are shared outlines from the embedded Type 1,
  CFF and TrueType fonts, with the text in an invisible layer for
  searching and copying. All samples look the same as their PDF (within
  anti-aliasing, in rsvg and Chrome).
* SVG images: `\includegraphics{figure.svg}`, and `\includegraphics{figure}`
  when only `figure.svg` exists, without Inkscape or `-shell-escape`
  (the default mode adds a `.svg` rule to graphicx's driver;
  `--compat=lualatex` does not). An SVG file becomes a one-page PDF file
  in memory: shapes, strokes, gradients, patterns, clip paths, masks,
  opacity, blend modes and embedded images; its text is drawn as glyph
  outlines with an invisible copy over them, so it can be searched and
  copied, in fonts found by family name like fontspec's. Filters (blur,
  shadows) and GIF and WebP images are left out, with a warning. A
  damaged SVG file is reported with the place of the XML error.
  The `svg` package's `\includesvg` includes the SVG file the same way
  (with its `width`, `height`, `scale` and `angle` options; no Inkscape
  run, `inkscapelatex` is ignored), and a misspelt name gets suggestions.
* Native macros: hot macros of LaTeX (`\@ifnextchar`), expl3 (l3fp
  expressions, `\keyval_parse:nnn`, `\__tl_trim_spaces:nn`), pgfmath
  (`\pgfmathparse`, its functions, `\pgfmathsetlength`), pgf's PDF
  protocol, xcolor (`\colorlet`, `\color`, colour expressions), etoolbox
  (`\ifblank`) and hyperxmp run as engine operations, with the same
  results as their TeX code (differential tests, also against the
  definitions of TeX Live 2022 to 2026). Each native replaces one known
  definition and leaves anything else to TeX; `RETEX_NO_NATIVE=1` turns
  them off. One pass of an ACM article: 4.0 s to 1.8 s; of a longer ACM
  article: 6.2 s to 4.2 s; of a 30-page proposal: 4.8 s to 4.1 s.
* TeX Live 2026: documents typeset with TeX Live 2026's LaTeX format
  come out as with its lualatex (LuaHBTeX 1.24): with a format of LaTeX
  2026-06-01 or later, math adds the italic corrections that LuaTeX 1.24
  adds (text characters of text fonts, OpenType characters at the end of
  a list or before other noads, delimiter variants, operators); TeX Live
  2025 is unchanged. Any token whose command is a parameter character
  (`\alignmark`, a control sequence `\let` to `#`) is one in definitions,
  as in LuaTeX, so the 2026 format builds. Direction nodes take the
  current attributes (pgf 3.1.12 sets `\textdirection` in every picture;
  tagpdf reads its attribute on them). The suites run against other
  TeX Live years with `--tl YEAR` (`xtask/*-tl2026.lock`,
  `tools/tl-wrappers.sh`).
* OpenType math: a delimiter takes a larger variant before the assembly
  of a smaller one (TeX Gyre Pagella Math's `\left|`).
* Log: the files at the end are listed in LuaTeX's order, encoding files
  included; luaotfload's "Lookup cache loaded" line at the first font
  looked up by name; box displays show the components of luaotfload's
  ligatures (`of-fice`, not `of-ﬁce`).
* `--watch`: a rebuild no longer panics ("failed to join thread") or hangs
  when the progress line is shown.
* xtask oracle: the font list at the end of LuaTeX's log is no longer
  dropped with the statistics before it.
* xtask: the l3 suite installs l3kernel and l3backend for every module,
  so its result no longer depends on the order of the workers.

## 1.0.0 (2026-10-20)

The first stable release. Milestones M0–M6 are done, and so are the
command-line and SyncTeX gates. Five suite tests that luatex passes still
fail and are accepted for 1.0: the four latex2e `tlb-utf8-*-cp1252`
tests (one character of the error context LuaTeX prints after invalid
UTF-8, read from stale bytes of its input buffer) and the pgf test
`pgfmanual-en-base-images` (image objects differ from luatex's).
Changes since 1.0.0-rc.2:

M6, languages and scripts: babel and polyglossia documents, right-to-left
text and complex scripts are pixel-identical to lualatex's (seven new
samples in `samples/m6/`). Conformance: the babel suite is new (`cargo
xtask babel`): 16 of 147 tests, all those that luatex passes (most were
written for pdfTeX); latex2e 1105 of 1114 (a test that depended on the
order of the suite harness's workers now passes), expl3 and pgf unchanged.

* Right-to-left text: `\textdir TRT`/`\pardir TRT` boxes, lines and
  segments are output as LuaTeX outputs them (from their right end, text
  in one `TJ` moving left); lines take the direction of their
  paragraph's start; direction nodes at the start of a paragraph and
  in the Lua API (`"+TRT"`, `tex.textdir`) as in LuaTeX; direction
  parameters read as numbers (`\ifnum\pardirection=…`). babel's
  `bidi=basic` works.
* Complex scripts: shaping through HarfRust (the HarfBuzz project's
  Rust port) where luaotfload's `mode=harf` uses HarfBuzz: Arabic,
  Hebrew, the Indic scripts and right-to-left text; Arabic in node mode
  too. `mode=harf` discretionaries and character codes as luaotfload's.
* Fonts: name resolution as luaotfload's (typographic families, plain
  style names only, fonts without optical sizes first, a user's font
  directories first); `fonts.hashes.parameters`; `\fontdimen8` without
  a cap height; `font.fonts[id]` with `properties.mode`.
* Indexes: makeindex runs between passes when the index entries change
  (makeidx); index and bibliography tools a document runs (imakeidx)
  work in retex's directory for auxiliary files.
* PDF: a change of TeX font sets the font again even with the same PDF
  font (babel's per-language fonts), as LuaTeX does.
* `tex.get` gives back what is not a name (babel's French); glue
  parameters by name in `tex.setglue`.
* The minimum Rust version is 1.88 (Ubuntu 24.04's `rustc-1.89` and
  `rustc-1.91` packages build retex). The empty `retex-format` crate is
  gone.

## 1.0.0-rc.2 — release candidate 2 for 1.0 (2026-10-19)

Conformance: 1104 of the 1114 LaTeX kernel tests (luatex passes 1108; the
four left differ in one character of the error context LuaTeX prints for
invalid UTF-8 input), 255 of 257 expl3 tests and 110 of 122 pgf tests
(unchanged).

* Default output mode:
  * `retex` without a document prints the usage. A document that cannot
    be found, or that does not look like TeX (Markdown, HTML, PDF,
    images, binary files, other files in which no line starts with a TeX
    command), is reported before compiling, with a close `.tex` name if
    there is one.
  * Misspelt packages and classes get suggestions from what is installed
    (`\usepackage{fancyhdr}` for `fancyhdrr`); unknown package and class
    options point at the option and suggest the declared options with a
    close name (LaTeX options, keyval and l3keys keys);
    "Unused global option(s)" suggests the class's options.
* luaotfload: the `color=` font option (colour stack whatsits around the
  glyphs, the literal from `luaotfload.parse_color`, so colour names work
  with LaTeX's l3color; not the transparency part). Node mode handles
  characters as luaotfload does: text is normalized only when it holds a
  combining mark of the font; characters NFC changes are replaced
  (U+2126 by U+03A9); U+1E9E missing from the font becomes `SS`; default
  ignorable characters become a space glyph cancelled by a kern. Base
  mode adds no `.notdef` glyph. Scaled requests get their own fonts.
* Lua: `token.scan_list`; while a `tex.runtoks` function runs its end
  marker is already in the input; `tex.extraprimitives()` without
  arguments lists the e-TeX and LuaTeX primitives only; `tex.linebreak`,
  `tex.shipout`, `tex.setglue`, `tex.getglue`, `tex.getlist`,
  `tex.lists` and other missing functions; the `linebreak_filter`,
  `hpack_quality`, `vpack_quality`, `buildpage_filter`,
  `contribute_filter`, `hyphenate`, `ligaturing`, `kerning` and pack
  callbacks; node functions and argument checks as in LuaTeX (found by
  fuzzing).
* Engine: a UTF-8 byte order mark is ignored (U+FEFF has catcode 9 in
  IniTeX); a malformed `^^^^` sequence reads on as `^^^`, with LuaTeX's
  "end of input" variant of the error; a paragraph of only local par and
  direction nodes is discarded; the warning for a Lua-loaded font
  without characters; LuaTeX's fatal errors for nodes in the wrong
  lists, circular lists and double frees.
* PDF: Type 1 fonts, images used in forms, structure destinations and
  `\pdfvariable omitinfodict` as LuaTeX writes them; characters missing
  from their font are reported, not output.
* Fix: a two-pass run whose preamble wrote a form or an image with
  `\immediate` (TikZ's fadings, tcolorbox's vignettes) wrote the PDF
  twice into the same file.
* Samples: each sample has retex's PDF next to lualatex's
  (`NAME.retex.pdf`); `samples/hero/` is a one-page showcase.
* Each library crate has its own short README.
* xtask: l3build tests that write the same file with `filecontents` run
  together, in name order, as in l3build's sequential run.

## 0.9.9 — release candidate 1 for 1.0 (2026-10-19)

The first release candidate for 1.0. Of the 1.0 gates (ROADMAP.md), the
command line and SyncTeX are done; conformance stands at 1016 of the
1114 LaTeX kernel tests (luatex passes 1108; 92 left, mostly latex-lab
tagging), 255 of 257 expl3 tests (all that luatex passes) and 110 of 122
pgf tests (one left of those luatex passes). TeX Live 2025 is the
reference; TeX Live 2026 comes after 1.0 (ROADMAP.md, P14).

* Default output mode:
  * Errors and warnings say what is wrong and how to fix it: unknown
    commands and environments (with the package that defines them or a
    close name), unescaped special characters, missing braces located in
    the source, environment mismatches, missing files, images, themes and
    fonts found elsewhere in the project (with the search path to set),
    option clashes, undefined references and citations (close labels and
    `.bib` keys), lines that stick into the margin (URLs, unhyphenatable
    words, tables, images), stretched lines grouped by paragraph, slides
    that are too tall. Follow-on errors are dropped and repeated ones
    counted. `crates/retex-cli/tests/errors/` holds a document per common
    mistake.
  * Hints about common pitfalls in the document's source (`$$`,
    `eqnarray`, `\bf`, straight quotes, `x^10`, `sin(x)`, hard-coded
    section numbers, `\label` before `\caption`, …); `RETEX_HINTS=all`
    or `0`.
  * On a terminal: errorstopmode, as LuaTeX (the error is shown as a
    diagnostic before TeX's dialog), a progress line (pass, pages, time),
    and errors as they happen. Not on a terminal: nonstopmode.
  * The banner and what shell commands print go to the log only.
* Every `luatex` command-line option is accepted, parsed as luatex parses
  them (values as the next argument, abbreviations, unknown options
  reported and skipped). New: `-halt-on-error`, `-draftmode`,
  `-output-format`, `-output-comment`, `-recorder` (`.fls` files for
  latexmk), `-lua`, `-safer`, `-progname`, `-cnf-line`, `--luaonly`,
  `--luaconly`.
* SyncTeX: `-synctex=1` (or `\synctex=1` in the document) writes
  `<job>.synctex.gz` next to the PDF, with the records lualatex writes
  (byte-identical on the samples, paths aside), so forward and inverse
  search give the same results. A negative `-synctex` value gives an
  uncompressed `<job>.synctex`; `-synctex=0` forbids SyncTeX. With
  automatic passes the file comes from the last pass. `node.direct`'s
  `get_synctex_fields` and `set_synctex_fields`. `tools/synctex-compare.py`
  compares retex's file with lualatex's through the `synctex` tool.
* Math: the kern above a radical's rule is the default rule thickness, as
  in LuaTeX, also where the sign's height differs from it (newtxmath);
  the parts of OpenType extensible delimiters are as high as their glyphs
  (Libertinus Math).
* OpenType fonts loaded in base mode (fontspec's `Renderer=Basic`, as
  with acmart's Libertine) kern in math too, as luaotfload's lig/kern
  program makes them do (not OpenType math fonts).
* Hyphenation: a word next to an explicit hyphen that stays a hyphen
  (`--word` after a space, `word--`) is not hyphenated, as in LuaTeX.
* The `start_page_number` and `stop_page_number` callbacks.
* `os.setenv` sets variables for `os.getenv` and the commands run;
  `os.tmpdir` follows LuaTeX's manual.
* Subset-tag normalisation in the l3build suites (`pass-tags`).
* Crash fixes from fuzzing (`crates/retex-fuzz`), and LuaTeX's fatal
  errors where it has them (node functions given no node, invalid
  `\pdffeedback` arguments, nesting limits).
* TrueType fonts are embedded (CIDFontType2 with FontFile2).
* Environment and texmf.cnf, as kpathsea and LuaTeX use them:
  `TEXFONTS` and the other fallback variables of each format (the
  environment before texmf.cnf), `openout_any`/`openin_any`,
  `TEXMFOUTPUT`, `TEXMF_OUTPUT_DIRECTORY`, `shell_escape`,
  `texmf_casefold_search`, `TEXEDIT`, `LUATEXDIR`, `TEXMFCACHE`, the
  fontconfig font directories luaotfload indexes. Font names prefer the
  TeX tree's copy of a font, as luaotfload.
* Tagged PDF (latex-lab): the nodes of formulas carry their attributes,
  alignment rows go through the pack filters, `tex.lists`,
  `\mathflattenmode`, OpenType display operators and horizontal
  variants: 30 of the 32 math tagging tests now match.
* Faster: fewer allocations for backed-up tokens, macro arguments scanned
  in place, skipped conditional branches read without a call per token
  (about 9% fewer instructions on a large beamer document).

## 0.9.0 — beta (2026-10-17)

First public release. Complex LaTeX documents compile to PDFs that are
raster-identical to lualatex's at 300 dpi: text, mathematics (TFM and
OpenType, amsmath, unicode-math), graphics (PNG, JPEG, PDF inclusion),
hyperref, microtype, TikZ/pgf, virtual and Type 1 fonts, OpenType fonts of
any units per em, biblatex/BibTeX bibliographies. See ROADMAP.md for the
milestone gates and the conformance suites (pgf, LaTeX kernel, expl3).

* Readable default output (compiler-style errors and warnings);
  `--compat=lualatex` for LuaTeX's exact terminal output.
* Automatic multi-pass compilation, with BibTeX and biber.
* Pass driver: later passes resume from a snapshot of the process taken at
  `\begin{document}`, so the preamble runs once per build.
* `--watch`: rebuild when an input file changes, from the preamble snapshot.
* Auxiliary files go to `.retex/<job>-<hash>/` in the default mode; only
  the PDF is written next to the document (`--no-aux-dir` to opt out).
* Math typesetting, microtype (protrusion and expansion), graphicx and
  hyperref structures.
* Faster macro expansion, font loading and PDF output; mimalloc allocator;
  cache of decoded images between runs.
* Shell escape (restricted by default, `-shell-escape`), with
  `TEXMF_OUTPUT_DIRECTORY` for the commands it runs.
* Known gaps: TrueType (glyf) font embedding, font subset tags differ from
  LuaTeX's (bytes only).

## 0.1.0 — M0 (2026-10-16)

`samples/m0.tex` (article class, "Hello World") compiles to a PDF that is
raster-identical to lualatex's at 300 dpi.

* Workspace scaffold, roadmap, architecture and contribution docs; `xtask`
  (ci, oracle, bench, pgf).
* `retex-arith`: TeX-exact scaled arithmetic (TeX82 §99–§108, e-TeX expression routines).
* `retex-kpath`: native kpathsea (texmf.cnf, variable and brace expansion,
  ls-R databases, cached index).
* `retex-engine`: TeX82 + e-TeX + LuaTeX macro processor, typesetting
  (boxes, paragraphs, line breaking, page builder, alignments), DVI and
  PDF shipout, format dump/load, interactive error recovery.
* `retex-lua`: embedded Lua 5.3 with the LuaTeX API subset LaTeX needs,
  `sio`/`fio`, Lua 5.1/5.2 compatibility functions, native luaotfload.
* `retex-lpeg`: clean-room LPeg 1.0.1.
* `retex-hyph`, `retex-font` (OpenType/CFF, TFM), `retex-pdf` (CID-keyed
  CFF subsetting, ToUnicode).
* Automatic multi-pass compilation; formats are built on first use and
  cached.

Known limits: m0 takes about 80 ms (lualatex: about 0.45 s), short of the
10x target, which is revisited with larger documents in M1. LuaTeX's `pdf`
Lua library is still missing, so m0's log shows two errors that do not
affect the output.
