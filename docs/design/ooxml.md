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

Presentations have no such model yet. `odp.rs` matches the shapes of a
frame's overlay pages by their ODF XML, so PPTX needs the slides split
into a neutral model first (`slides.rs`: typed shapes, overlay
visibility, text frames, notes, transitions) with ODP as one of its
writers, whose output must not change.

## Done

* `opc.rs`: OOXML packages, their parts, content types
  (`[Content_Types].xml`) and relationships (`_rels/*.rels`, ids and
  relative targets), the core and extended properties, and the units
  (EMU, twips, half points, eighths and hundredths of a point,
  colours). Tested for consistency: every part has a content type,
  every internal relationship leads to a part, every XML part parses.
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
  bullet's character; picture bullets are bullets for now. The levels'
  indents are the list style's.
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
  of one. Every section has the page and its margins.
* **Text**: Unicode's mathematical italic and bold letters and digits
  (unicode-math's) are the plain ones in italic or bold, since the fonts
  are not embedded and few installed fonts have the mathematical ones.

## Plan

| Phase | Content | Estimate |
|---|---|---|
| 1, DOCX | styles from roles (`Title`, `Heading1` to `Heading9`, `Caption`, footnote styles), paragraphs and runs, lists (`numbering.xml`, one `w:num` per list), footnotes with LaTeX's marks (`w:customMarkFollows`), tables (`w:gridSpan`, `w:vMerge`, borders, shading, header rows), pictures (PNG, JPEG; SVG with a PNG fallback, lowered by their depth), links and bookmarks, page size and margins, two-column sections, page breaks, tab stops with leaders, the language | 9 to 12 days |
| 2, DOCX | the page-number header or footer and the running heads (after the ODT work on them), embedded fonts (obfuscated parts), drop caps, odd-page sections, caption numbers as `SEQ` fields | 6 to 8 days |
| 3, PPTX | `slides.rs` from `odp.rs`; master, layouts and theme; text boxes, bullets, title placeholders, the slide background, pictures, notes, transitions, links; overlays (appear and disappear by shape and by paragraph) | 14 to 17 days |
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
  Whether readers use embedded CFF-based OpenType (Latin Modern `.otf`)
  is to be tried; phase 1 names the fonts only.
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
* What both readers show the same, and comes from the shared front end:
  two `enumerate` lists in a row are one list (the ODT's); a nested
  tabular's rows are also rows of the outer table (`flow.rs`).
