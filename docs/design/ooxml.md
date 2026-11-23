# DOCX and PPTX output

retex writes OpenDocument text and presentations (`-output-format=odt`,
`odp`, `docs/design/odf.md`), and HTML and Markdown from the same
analysis. This note plans the Office Open XML formats of Word and
PowerPoint (ECMA-376, ISO/IEC 29500) on the same front end. The
reference is ECMA-376 Part 1 (WordprocessingML, PresentationML,
DrawingML) and Part 2 (the packages), transitional, as Word and
PowerPoint write them. A route without new code exists already:
LibreOffice converts retex's ODT and ODP (`soffice --convert-to docx`).
A native writer serves users without LibreOffice, the library and the
Python package.

## The shared front end

`crates/retex-odf` analyses the PDF and the structure marks of a build
(`collect.rs`, `para.rs`) and writes an ODT document (`odt.rs`). The HTML
and Markdown writers read that document back into a typed model,
`flow::Flow` (`flow.rs`: blocks, lines, text and paragraph styles,
lists, tables, notes, pictures, fonts), so that one analysis serves the
three formats. DOCX is a fourth writer of `Flow`:
`docx::write(&flow::read(odt::build(pdf, opts)))`.

Presentations have a model of their own, `slides::Deck` (`slides.rs`,
see *The slide model* below), which `odp.rs` writes and a PPTX writer
is to write: `pptx::write(&slides::build(pages, marks, fonts))`.

## The slide model

`slides.rs` analyses the pages into a `Deck`, the slides' size and a
list of `Slide`s; `odp.rs` serialises it and holds no analysis. The
lengths are TeX's, in points from the page's top left corner. A slide
has:

* `states`, the number of PDF pages of its beamer frame (one more than
  its clicks);
* `shapes`, in the order drawn, each with the states it is shown in
  (`Vec<bool>`). A `Shape` is a `Background` (the SVG picture of what
  the page draws besides the rest, at the page's size), a `Picture` (a
  marked sequence cut out as SVG, its box and its text as alternative),
  an `Image` (PNG or JPEG data and its box), a `Table` (the columns'
  widths, the rows' heights, a `Slot` per column: empty, covered, or a
  cell with the columns and rows it spans, its vertical alignment,
  TeX's rules as `Rules` and its lines), a `Media` (box, file name,
  embedded data, loop and mute) or a `Line` (a line of text outside
  paragraphs, in a frame of its own);
* `frames`, the `TextFrame`s over the shapes: a box, a placeholder
  class (`title`, `subtitle`), whether the frame may grow wider, the
  levels of its lists (`ListLevel`, an image bullet or a text label with
  its indents), and its `Paragraph`s, each with its lines, alignment,
  space before, left margin, first-line indent, line height, list and
  level in it, and the states it is shown in;
* `pictures`, the SVG files that the shapes and image bullets name, in
  the order first shown;
* `notes`, the `Transition` (PDF's `/S`, `/Dm`, `/M`, `/Di` and `/D`)
  and the time after which the slide advances (`/Dur`).

Text is in `SpanLine`s (with their ascent and descent) of `Span`s: a
run (font, size, colour, small capitals), its raise above the baseline,
whether a tab comes before it, and its text in pieces, each with its
`Link` (a URI, or a slide by number). A text frame's links are those of
the slide's last page.

The elements of a frame's pages are matched by keys built from their
data: a picture's SVG; for the other shapes their kind, lengths to a
thousandth of a point, colours to eight bits, and their text with its
font (family, weight, style), size and raise; a paragraph's place,
label and runs. `Slide::clicks` lists, for each click, the targets that
appear or disappear: shapes, then text frames, or the paragraphs of a
frame whose paragraphs are not shown in the same states.

The ODP output of the model was checked against the output before the
split on nine decks (the sample talk, a corpus talk of 38 pages, the
decks of `crates/retex-cli/tests/odp_output.rs`, and decks of
overlays, notes, transitions, media and tables): every package,
`content.xml`, `styles.xml` and each file in it, was the same byte for
byte.

A PPTX writer takes from the model:

* a `p:sp` text box per `TextFrame` (a `p:ph` of type `title` or
  `subTitle` for the classes), an `a:p` per paragraph with `a:spcBef`,
  `a:lnSpc` (`a:spcPts`), `marL`, `indent`, `algn` and `lvl`, and the
  bullets from the list's levels (`a:buChar` in the label's font and
  colour, `a:buAutoNum` for numbers, `a:buBlip` for image bullets);
* `a:r` runs whose `a:rPr` has `sz` (hundredths of a point), `b`, `i`,
  `baseline` (from the raise), `cap="small"`, `a:solidFill` and
  `a:latin`, with `a:hlinkClick` for links (to a slide, a relationship
  to its part and `ppaction://hlinksldjump`);
* `p:pic` for the background, the pictures and the images,
  `p:graphicFrame` with an `a:tbl` for the tables (`gridSpan`,
  `rowSpan`, `hMerge`, `vMerge`, the borders `a:lnL`, `a:lnR`, `a:lnT`
  and `a:lnB`), and `p:pic` with a video or audio relationship for the
  media;
* the animations (`p:timing`) from `Slide::clicks`: a click group per
  click, an appear or disappear effect (`presetClass` `entr` or `exit`,
  `presetID` 1) per target, by shape id, or by paragraph (`p:txEl`
  with `p:pRg`, the paragraph's index in its frame);
* the notes slide from `notes`, and `p:transition` from the
  `Transition` (`p:split`, `p:blinds`, `p:zoom`, `p:wipe`,
  `p:dissolve`, `p:cover`, `p:pull`, `p:push`, `p:fade`), with `advTm`
  from the advance time.

What the model does not give a PPTX writer yet: PNG renderings of the
SVG pictures (see *Risks*); a master and layouts (the theme's head and
foot lines are in each slide's background picture); and the files of
the media and fonts, which the ODP writer reads through `Styles` and a
PPTX writer reads the same way.

## Done

* `opc.rs`: OOXML packages, their parts, content types
  (`[Content_Types].xml`) and relationships (`_rels/*.rels`, ids and
  relative targets), the core and extended properties, and the units
  (EMU, twips, half points, eighths and hundredths of a point,
  colours). Tested for consistency: every part has a content type,
  every internal relationship leads to a part, every XML part parses.
* `slides.rs`: the slide model, from `odp.rs`, whose ODP output is
  unchanged.
* `Flow` has what DOCX needs besides the running heads: tab-stop
  positions, the page height and top and bottom margins, the header
  rows of a table (a longtable's head), each row's least height, and
  each cell's background (colortbl) and padding. The HTML output uses
  the tables' data (`<thead>`, `background-color`, row heights,
  padding).
* Phase 1, `-output-format=docx` (`docx.rs`), described below. `Flow`
  has two more data for it, which the HTML and Markdown writers do not
  use (their output is unchanged): where each list level puts its
  labels (`Indent`: the space before the label and its width), and the
  thickness of each cell's rules and whether they are double (`Rule`).
* Phase 2 but for the running heads: caption numbers as fields, the
  starts of right-hand pages, drop caps, picture bullets and embedded
  fonts (see *Results of phase 2*). `Flow` has fields
  (`Inline::Field`, a sequence's name and number format, its value
  inside), which the HTML and Markdown writers show as their value
  (`flow::plain`), the size of an image bullet, the space after a drop
  cap, and whether a paragraph starts a right-hand page.
* Three faults of the shared front end that phase 1 found, fixed where
  they arose (`docs/design/odf.md`): `flow.rs` reads a table's own rows
  (a nested tabular's were rows of the outer table too); a numbered
  list whose numbers start again is a new list (two `enumerate`s in a
  row were one list in the ODT); hyperref's anchors between paragraphs
  start the next paragraph (a heading's anchor was in the line of the
  table of contents before it).

## The DOCX writer

* **Styles** (`styles.xml`): `Normal`, and for the roles Word's
  built-in styles under the names Word knows them by: `heading 1` to
  `heading 9` (with their outline levels), `Title`, `Subtitle`,
  `caption`, `footnote text`, `footnote reference`; `Author`, `Date`
  and `Abstract` are styles of their own. The defaults are the main
  font and size of the text and the language (`w:lang`). Paragraphs
  carry TeX's alignment, indents, space above and baselines (exact, or
  at least where a picture is taller) as direct formatting, runs the
  font (by name), size, colour, bold, italic, small capitals and the
  raise (`w:position`).
* **Lists** (`numbering.xml`): an abstract definition and a `w:num` for
  each list, so that each list counts from its own start (Word continues
  the count of lists that share a `w:num`); nested lists are levels of
  the same list. Labels: the number formats of the ODT's list styles
  (`1`, `a`, `A`, `i`, `I`, with what comes before and after) or the
  bullet's character. A picture label is a picture bullet
  (`w:numPicBullet`, the PNG image in a VML shape, `w:lvlPicBulletId`),
  with `•` as the level's text for readers without picture bullets.
  The levels' indents are the list style's.
* **Footnotes** (`footnotes.xml`, the separators `-1` and `0` as Word
  writes them): numbered by Word while LaTeX's numbers are Word's
  (1, 2, ...), otherwise LaTeX's mark follows the reference
  (`w:customMarkFollows`) and starts the note's text.
* **Tables**: the grid from the ODT's columns, `w:gridSpan` for spans
  across columns, `w:vMerge` for spans across rows (the cells spanning
  down are placed again in the rows below, since `Flow` leaves out the
  ODT's covered cells), the rules as the cells' borders of TeX's
  thickness, `double` for double rules; where two cells share a side,
  both get the stronger rule (Word and LibreOffice choose between two
  different borders in different ways). Fixed layout; the columns of
  one line of text are a point wider than TeX's, or LibreOffice breaks
  a word that just fits. Header rows (`w:tblHeader`), least row heights,
  shading, the cells' padding (`w:tcMar`). Two tables in a row are kept
  apart by a paragraph of a point's height (Word would join them).
* **Pictures**: inline drawings (`wp:inline`); PNG and JPEG images keep
  their files, SVG pictures are `asvg:svgBlip` in the extension list of
  a PNG `a:blip` drawn by resvg at 192 pixels per inch (at most 4096
  pixels a side, on a transparent background). A picture's depth lowers
  its run (`w:position`).
* **Links**: `w:hyperlink` with a relationship for URLs, `w:anchor` for
  labels; labels are bookmarks, their names made of letters, digits
  and underscores, starting with a letter (`b_` before one that does
  not), at most 40 characters, made unique by a number.
* **Sections**: a section ends with the paragraph whose `w:pPr` holds
  its `w:sectPr` (or with an empty paragraph of a point after a table);
  text in two columns is a continuous section of two columns, the rest
  of one. A paragraph that starts a right-hand page (after
  `\cleardoublepage`, a chapter of a two-sided book) starts a section
  of type `oddPage`, and has no page break of its own. Every section
  has the page and its margins.
* **Captions**: the number of a figure's or table's caption is a
  sequence field (`SEQ Figure \* ARABIC`, `ROMAN` and `roman` for
  roman numbers), a complex field (`w:fldChar`, `w:instrText`) with
  LaTeX's number as its result, so that a reader that updates fields
  numbers the captions itself.
* **Drop caps**: lettrine's letters are a paragraph of their own before
  the paragraph, in a frame (`w:framePr w:dropCap="drop"`, `w:lines`,
  `w:hSpace` from the space after them), its line height that of the
  lines beside it; the letters have the size that makes a capital as
  high as those lines (a capital's height taken as 0.7 of the size).
* **Fonts** (`fontTable.xml`): each font of the text, and for those
  whose files the ODT embeds, the files as obfuscated parts
  (`word/fonts/fontN.odttf`, Part 1, 17.8.1: the first 32 bytes XORed
  with the bytes of the key's GUID taken from the last), as
  `w:embedRegular`, `w:embedBold`, `w:embedItalic` or
  `w:embedBoldItalic` with the key (`w:fontKey`, made from the font's
  name and data, so that a build gives the same package), and
  `w:notTrueType` for CFF-based fonts; `w:embedTrueTypeFonts` in the
  settings.
* **Text**: Unicode's mathematical italic and bold letters and digits
  (unicode-math's) are the plain ones in italic or bold, for readers
  that lack the document's fonts (few installed fonts have the
  mathematical ones).

## Plan

| Phase | Content | Estimate |
|---|---|---|
| 1, DOCX | styles from roles (`Title`, `Heading1` to `Heading9`, `Caption`, footnote styles), paragraphs and runs, lists (`numbering.xml`, one `w:num` per list), footnotes with LaTeX's marks (`w:customMarkFollows`), tables (`w:gridSpan`, `w:vMerge`, borders, shading, header rows), pictures (PNG, JPEG; SVG with a PNG fallback, lowered by their depth), links and bookmarks, page size and margins, two-column sections, page breaks, tab stops with leaders, the language | 9 to 12 days |
| 2, DOCX | the page-number header or footer and the running heads (after the ODT work on them, still open), embedded fonts (obfuscated parts), drop caps, odd-page sections, caption numbers as `SEQ` fields, picture bullets (done) | 6 to 8 days |
| 3, PPTX | master, layouts and theme; text boxes, bullets, title placeholders, the slide background, pictures, notes, transitions, links; overlays (appear and disappear by shape and by paragraph) | 14 to 17 days |
| 4, PPTX | tables, image bullets, media (the `p14` extension), links to slides | 8 to 10 days |

Mathematics stays pictures, as in ODT. Editable formulas (OMML in DOCX,
formula objects in ODT) need the structure of each formula, which the
marks do not keep (they are taken after `mlist_to_hlist`): MathML from
luamml, or a pass over the noads, then a mapping to OMML (`m:f`,
`m:sSup`, `m:rad`, `m:nary`, `m:d`, `m:m`). A project of its own.

## Risks

* **SVG.** Formulas, TikZ pictures and slide backgrounds are SVG in
  ODF. OOXML has SVG only as an extension (`asvg:svgBlip` in the
  `a:extLst` of a `a:blip`), with a PNG beside it for readers without
  it: every such picture is rasterised (resvg, as `md.rs` does), which
  makes the files larger.
* **Fonts.** DOCX embeds fonts as obfuscated parts (Part 1, 17.8.1).
  LibreOffice and WordCraft use embedded CFF-based OpenType (Latin
  Modern's `.otf`, see *Results of phase 2*); whether Word does is
  untested (Word itself embeds TrueType fonts only).
* **Strict readers.** Word rejects child elements out of the schema's
  order (`w:pPr`, `w:rPr`, `w:tcPr`) that other readers accept. Each
  writer follows the order of the XSDs, and the tests check it.

## Validation

Word and PowerPoint are not available for the tests. The checks:

1. Structure tests (`crates/retex-cli/tests/docx_output.rs`,
   `pptx_output.rs`), as for ODT: every part parses, has a content
   type, and every relationship resolves; the expected elements are
   present.
2. The schemas: the ECMA-376 transitional XSDs, with `xmllint
   --schema`, as an optional `xtask` step (the schemas are not in the
   repository).
3. Independent readers, as black boxes:
   * LibreOffice: `soffice --headless --convert-to pdf`, compared with
     retex's PDF page by page;
   * WordCraft and DeckCraft (Flathub, `ai.storyteller.wordcraft`,
     `ai.storyteller.deckcraft`), whose command-line tools read DOCX
     and PPTX without a window: `wordcraft-cli inspect` (the document's
     structure as JSON), `wordcraft-cli render --strict` (a page as PNG;
     exit status 3 if a character or picture is lost), `deckcraft-cli
     info` and `render`. Run with `flatpak run
     --command=wordcraft-cli ai.storyteller.wordcraft`; their sandbox
     reads files under `~/Documents` only.
4. A list of documents for a check in Word and PowerPoint by hand
   (`tests/odt/tables.tex`, the article and beamer samples).

The formats are marked experimental, as ODT and ODP are.

### Results of phase 1

Documents: an article with sections, lists, footnotes (numbered and with
a symbol), a table, a figure of a PNG and a JPEG image, links and a
table of contents; an article in two columns with a `figure*`;
`tests/odt/tables.tex`; the samples' article (`samples/paper`).

* **Schemas**: `document.xml`, `styles.xml`, `numbering.xml`,
  `footnotes.xml` and `settings.xml` of the four documents validate
  against the transitional XSDs (`cargo xtask ooxml`).
* **LibreOffice** (26.2, `--convert-to pdf`): the DOCX reads as the
  ODT does (see the DOCX column of the tables' comparison in
  `docs/design/odf.md`). Differences: LibreOffice ignores `w:position`
  on a run that holds a picture, so formulas in lines sit on the
  baseline (Word lowers them; LibreOffice's own DOCX export loses the
  offset as well, keeping it only in a VML fallback); the fonts are
  not embedded, so text shows in substitutes where the document's fonts
  are not installed.
* **WordCraft** (`wordcraft-cli`, 0.18.1): `convert --strict` loses no
  character or picture in the four documents. `inspect` finds the
  heading and title styles, the lists (levels, a `w:num` each), the
  footnotes (the symbol as the custom mark), the tables, the images and
  the bookmarks; two-column sections are two columns. It lowers the
  pictures by `w:position`, as Word does, where LibreOffice does not.
* What both readers showed the same, and came from the shared front
  end: two `enumerate` lists in a row were one list (the ODT's); a
  nested tabular's rows were also rows of the outer table (`flow.rs`).
  Both are fixed (phase 2).

### Results of phase 2

Documents: those of phase 1; a book with a drop cap (lettrine), a list
whose labels are TikZ pictures and chapters on right-hand pages; an
article with hyperref's table of contents, two `enumerate`s in a row, a
nested tabular and captions of figures and tables; an article with
formulas in its lines.

* **Schemas**: the parts of phase 1 and `fontTable.xml` validate
  against the transitional XSDs (`cargo xtask ooxml`).
* **Fixes in the front end**: the ODT has a list for each `enumerate`
  and the heading anchors in the headings; the DOCX, HTML and Markdown
  have the nested tabular in its cell only. LibreOffice shows the two
  lists from 1 each, the nested table once; the links of the table of
  contents lead to the headings. `tests/odt/tables.tex`'s ODT is
  unchanged.
* **Caption numbers**: WordCraft (`inspect`) finds the `SEQ` fields
  with their results; `convert --update-fields` numbers them as LaTeX
  does. LibreOffice reads them as its number sequences (`Figure`,
  `Table`), as in the ODT.
* **Right-hand pages**: in both readers each chapter of the book starts
  on an odd page (LibreOffice inserts the empty pages, which its PDF
  export leaves out unless `IsSkipEmptyPages` is false, as for the
  ODT); WordCraft finds three sections, the later ones starting on odd
  pages.
* **Drop caps**: LibreOffice draws the letter over its two lines, the
  text beside it, as in the ODT. WordCraft reads the drop cap
  (`dropCap` in `inspect`) but scales the letter by its size over the
  size of the text: the letter of the size Word needs is drawn about
  2.7 times too large, over the heading above it. Without a size, both
  readers size the letter to its lines; Word draws the letter in the
  size of its run, so the run keeps the size.
* **Picture bullets**: LibreOffice shows the pictures (the VML form;
  it ignores a `w:drawing` in `w:numPicBullet`, which the schema also
  allows). WordCraft shows the level's bullet character in either form.
* **Fonts**: with fontconfig limited to fonts outside TeX's trees,
  LibreOffice's PDF of the book has the Latin Modern fonts of the DOCX
  (their CFF outlines, as Type 1 in its PDF), where it substituted
  DejaVu fonts before; so does the ODT. WordCraft, whose sandbox has no
  TeX fonts, draws the text in Latin Modern too. Each font is
  embedded whole (about 110 kB for a Latin Modern face).
* **Formulas in lines** (item 6 of the plan for phase 2): an anchored
  picture placed relative to the line (`wp:anchor`,
  `wp:positionV relativeFrom="line"`, no wrapping, its width held by a
  space widened with `w:spacing`) puts the formulas at their depth in
  LibreOffice, but WordCraft draws such pictures at the start of the
  paragraph; a VML picture (`v:shape` with `position:relative;top`)
  is lowered in WordCraft and drawn outside the line in LibreOffice.
  No form works in both, so pictures stay inline with `w:position`,
  which Word and WordCraft honour and LibreOffice ignores.
* **WordCraft** `convert --strict` loses no character or picture in the
  documents.
