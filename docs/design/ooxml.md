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
(`collect.rs`, `para.rs`) and gives a typed model of the text, a `Flow`
(`build.rs`), so that one analysis serves the five formats of text. DOCX
is one of its writers (`docx.rs`), beside ODT, HTML, EPUB and Markdown.
The model is specified in `docs/design/flow.md`.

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

A formula outside paragraphs whose glyphs are all text (a cell of an
`align` line, a formula of its own) is text outside paragraphs, with
the text around it (the equation's number); it was a picture of
nothing, its glyphs not drawn in the page's SVG.

The elements of a frame's pages are matched by keys built from their
data: a picture's SVG; for the other shapes their kind, lengths to a
thousandth of a point, colours to eight bits, and their text with its
font (family, weight, style), size and raise; a paragraph's place,
label and runs. `Slide::clicks` lists, for each click, the targets that
appear or disappear: shapes, then text frames, or the paragraphs of a
frame whose paragraphs are not shown in the same states.

The ODP output of the model was checked against the output before the
split on nine decks (the sample talk, a corpus talk of 38 pages, the
decks of `crates/retex-cli/tests/office/odp_output.rs`, and decks of
overlays, notes, transitions, media and tables): every package,
`content.xml`, `styles.xml` and each file in it, was the same byte for
byte.

The model has two additions for the PPTX writer, which the ODP writer
does not use (its output is unchanged): each paragraph's own label
(`Paragraph::label`, from which a numbered item's `startAt` is read),
and `slides::convert`, the analysis of a PDF file's pages into a `Deck`,
which both writers call with their own serialisation. The PNG images
of the SVG pictures are drawn by the PPTX writer, not kept in the model.

## Done

* `opc.rs`: OOXML packages, their parts, content types
  (`[Content_Types].xml`) and relationships (`_rels/*.rels`, ids and
  relative targets), the core and extended properties, and the units
  (EMU, twips, half points, eighths and hundredths of a point,
  colours). Tested for consistency: every part has a content type,
  every internal relationship leads to a part, every XML part parses.
* `slides.rs`: the slide model, from `odp.rs`, whose ODP output is
  unchanged.
* Phase 3 in part, `-output-format=pptx` (`pptx.rs`), described below
  with what is left of phases 3 and 4.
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
* The running heads and feet (see *Results of phase 2*). `Flow` has
  the ODT's master pages (`flow::Master`: the next pages' master page,
  right-hand pages, the number format, the margins, the header and
  footer and those of the left-hand pages, as blocks), the fields of
  page numbers and of headings' titles (`Field::Page`,
  `Field::Chapter`), the case of a running head's text, and the starts
  of master pages with their page numbers (`Field::PageStart`, which
  `Flow::joined_blocks` leaves out for the HTML and Markdown writers;
  their output is unchanged).
* Phase 2 but for the running heads: caption numbers as fields, the
  starts of right-hand pages, drop caps, picture bullets and embedded
  fonts (see *Results of phase 2*). `Flow` has fields
  (`Inline::Field`, a sequence's name and number format, its value
  inside), which the HTML and Markdown writers show as their value
  (`flow::plain`), the size of an image bullet, the space after a drop
  cap, and whether a paragraph starts a right-hand page.
* Three faults of the shared front end that phase 1 found, fixed where
  they arose (`docs/design/odf.md`): the model has a table's own rows (a nested tabular's were rows of the outer table too); a numbered
  list whose numbers start again is a new list (two `enumerate`s in a
  row were one list in the ODT); hyperref's anchors between paragraphs
  start the next paragraph (a heading's anchor was in the line of the
  table of contents before it).

## The DOCX writer

* **Styles** (`styles.xml`, `wordstyles.rs`): the roles of the ODT's
  named styles (`docs/design/odf.md`, *Named styles*, the same roles of the model) as Word's built-in styles, by the ids and
  names Word gives them: `BodyText` (`Body Text`),
  `BodyTextFirstIndent`, `Quote`, `ListBullet` and `ListNumber` (`2`
  to `5` for deeper levels), `Caption` (`caption`), `TOCHeading`,
  `TOC1` to `TOC9` (`toc 1`), `TableofFigures`, `FootnoteText`,
  `HTMLPreformatted`, `Heading1` to `Heading9` (`heading 1`, with their
  outline levels), `Title`, `Subtitle`, `Header`, `Footer`; `Author`,
  `Date`, `Abstract`, `AbstractHeading`, `Equation` and
  `TableContents` are styles of their own. Character styles:
  `Emphasis`, `Strong`, `HTMLCode` (`HTML Code`, the typewriter font of
  most such runs), `Hyperlink` (runs of links to URLs that have no
  other), `FootnoteReference`. The defaults are the main font and size
  of the text and the language (`w:lang`). A first pass over the
  document (the writer run without output, pictures not drawn) sees
  each paragraph's style, properties and runs; each style then has the
  alignment, space above, indents, line height and tab stops most of
  its paragraphs have, and the font, size, weight, style and colour of
  most of their characters, within the ODT's tolerances, less what the
  style it is based on has. A paragraph's `w:pPr` has its style and
  only what differs from it (the attributes of `w:spacing` and `w:ind`
  one by one; tab stops of the style cleared where the paragraph's
  differ); a run's `w:rPr` a character style where it differs by the
  italic shape, the bold weight or the typewriter font, and what else
  differs. Letters of unicode-math in italic or bold keep direct
  formatting (they are no emphasis). List items keep their numbering
  (`w:numPr`, each list its own `w:num`), whose levels hold the
  indents.
* **Tables of contents**: their entries (`TOC1` ...) are the result of
  a `TOC` field (`TOC \o "1-N" \h \z \u`; `TOC \h \z \c "Figure"`
  and `"Table"` for the lists of figures and tables), its start in the
  first entry and its end in the last, the heading before them
  `TOCHeading` (based on `Heading1`, outline level 9 as Word's own, so
  that it is not an entry).
* **Lists** (`numbering.xml`): an abstract definition and a `w:num` for
  each list, so that each list counts from its own start (Word continues
  the count of lists that share a `w:num`); nested lists are levels of
  the same list. Labels: the number formats of the ODT's list styles
  (`1`, `a`, `A`, `i`, `I`, with what comes before and after) or the
  bullet's character. A picture label is a picture bullet
  (`w:numPicBullet`, the PNG image in a VML shape, `w:lvlPicBulletId`),
  with `•` as the level's text for readers without picture bullets.
  The levels' indents are the list style's.
* **End notes** are the same in `endnotes.xml` (`EndnoteText`,
  `EndnoteReference`), numbered in Arabic numerals (`w:endnotePr`).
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
* **Cross-references**: `PAGEREF` for pages, `NOTEREF` for footnotes
  (its bookmark is around the reference mark), `REF` for the bookmark
  around a number, `REF ... \r` for a list item. A footnote with a mark of
  the author's keeps a link, since `NOTEREF` gives the number.
* **Sections**: a section ends with the paragraph whose `w:pPr` holds
  its `w:sectPr` (or with an empty paragraph of a point after a table);
  text in two columns is a continuous section of two columns, the rest
  of one. A paragraph that starts a right-hand page (after
  `\cleardoublepage`, a chapter of a two-sided book) starts a section
  of type `oddPage`, and has no page break of its own. A paragraph
  that starts a page of another master page (a chapter's first page,
  the first page, `\frontmatter`'s roman pages, `\mainmatter`'s pages
  numbered from 1) starts a section on the next page. Every section has
  the page and its margins.
* **Running heads and feet**: each section has the headers and footers
  (`header1.xml`, ..., `w:headerReference`, `w:footerReference`) of
  the master page of its pages after the first (`default`, and `even`
  for left-hand pages where a master page has its own, with
  `w:evenAndOddHeaders` in the settings); where its first page's master
  page is another (a chapter's opening page, the first page), that
  one's as `first`, with `w:titlePg` (an empty part where the first
  page has none). The parts at the left, the centre and the right are
  separated by tabs to a centre and a right tab stop (Word's `header`
  and `footer` styles); the page number is a `PAGE` field, a heading's
  title that changes from page to page a `STYLEREF "heading N"` field,
  in capitals (`w:caps`) where TeX's head is, the text of the ODT's
  field as its result. `w:pgNumType` gives the roman pages'
  `lowerRoman` format and the restart of the numbers (`w:start`). The
  header's and footer's distances from the page's edges are the ODT's
  margins.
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

## The PPTX writer

`pptx::write(&Deck)`, PresentationML and DrawingML in the order of the
transitional XSDs.

* **Fixed parts**: `ppt/presentation.xml` (the slide size from the
  deck, `p:notesSz` of a portrait letter page as PowerPoint has it, a
  default text style), one slide master (a white background, a title
  and a body placeholder, text styles without bullets or spacing, the
  title's and the body's levels in the font, size and colour of most of
  the titles' and bodies' characters at that level), four layouts
  (`blank`; `titleOnly` with a `title` placeholder; `title` with
  `ctrTitle` and `subTitle`; `obj`, *Title and Content*, with `title`
  and `body`), a theme (black on white, the links' colour
  that of the deck's first link, the deck's main font as both theme
  fonts, three of each format list as the schema has it), `presProps`,
  `viewProps` and `tableStyles` (PowerPoint's built-in style without
  lines or fills as the default, so that the cells' own lines are the
  only ones). A notes master, with a theme of its own, where a slide has
  notes. A slide's layout is the title slide's where it has a subtitle,
  title and content where it has a title and a body, title only where
  it has a title, blank otherwise. The body of a slide with a title
  (`slides::mark_body`) is its text frame of the most characters
  outside the title and subtitle, the class `outline` of the model: the
  `body` placeholder in PPTX, a frame of `presentation:class="outline"`
  in ODP. Its paragraphs and runs keep TeX's formatting as direct
  properties (the master's text styles apply to text typed in the
  placeholder).
* **The master's picture** (`master.rs`): the drawing elements that the
  background pictures of most slides share are one SVG picture (with
  its PNG image) in the master's shape tree, under its placeholders.
  A background picture is the page's SVG: definitions, two groups (the
  page's transformation and clip), the elements. Elements are compared
  by their text with the definitions they refer to in place of the
  ids, which differ from page to page (glyph outlines). An element moves
  to the master only when no element the slide keeps, drawn before it,
  overlaps it (boxes from the paths' end and control points, grown by
  the stroke's width), so that nothing changes in what is drawn; the
  moved elements keep their order. The set starts from the elements at
  least half the slides share, in the order of the slide that has most
  of them; the element most slides fail on is dropped while that makes
  the number of slides that take the set, times its weight, larger (a
  glyph weighs a tenth of a fill or a rule, so that a section's name in
  the head line weighs about one bar; title slides do not count, as
  their layout is their own). Slides that do not take the set have
  `showMasterSp="0"` and their whole picture; so do slides whose
  overlays have pictures of their own (each, with the page's fill,
  covers those under it where all states are drawn at once). The
  slides that take it have their picture without the master's
  elements, or none where nothing is left. The ODP writer does not
  use it: the ODP output is unchanged.
* **Shapes**, in the model's order, ids from 2:
  * the background, pictures and images are `p:pic`: PNG and JPEG
    files as they are; SVG pictures as `asvg:svgBlip` in the `a:blip`'s
    extension list, the blip itself a PNG image drawn by resvg at 192
    pixels per inch (at most 4096 pixels a side), as in DOCX. The same
    file is one media part, and its PNG image is drawn once;
  * text frames and lines of text are `p:sp` text boxes without insets,
    fill or autofit; frames set flush left are not wrapped (`wrap="none"`,
    their lines are TeX's), the others are. A paragraph per paragraph,
    its lines joined by `a:br`, with `marL`, `indent` (left out when 0:
    LibreOffice drops the tab stops of a paragraph that has one), `algn`,
    `lvl`, the exact line height (`a:lnSpc/a:spcPts`), the space before,
    the tab stops (`a:tabLst`, from the margin) and the bullet. A slide's
    first title and subtitle are placeholders (`p:ph`);
  * runs have the size, bold, italic, small capitals, colour and font
    (`a:latin`, by family name); raised text has `baseline`. Readers
    draw text with a `baseline` smaller, as superscripts: a raised run
    smaller than its line has the line's size, which LibreOffice and
    DeckCraft reduce to about TeX's script size;
  * bullets: a label's character (`a:buChar`) or number (`a:buAutoNum`,
    the scheme from the label's format, `startAt` the label's own
    number, so that no reader's counting matters), in the label's font,
    colour and size (`a:buSzPts`: the transitional schema types
    `a:buSzPct` as a percentage string, where PowerPoint writes
    thousandths); picture bullets (beamer's balls) as `a:buBlip` with
    the PNG image of the picture, without a size (LibreOffice leaves out
    a picture bullet sized in points). Continuation paragraphs of an
    item have `a:buNone` at the item's margin;
  * tables are `p:graphicFrame`s with an `a:tbl`: the grid, a cell for
    every slot (`gridSpan`, `rowSpan`, `hMerge` and `vMerge` for the
    slots that spans cover), TeX's rules as the cells' lines (of TeX's
    thickness, `cmpd="dbl"` for double rules, `a:noFill` where there is
    none), no margins, the cell's vertical alignment;
  * links: `a:hlinkClick` with a hyperlink relationship to a URL, or a
    slide relationship and `ppaction://hlinksldjump`;
  * movies and sounds: `p:pic` with `a:videoFile` or `a:audioFile`
    (ECMA-376's elements, `r:link` to a video or audio relationship: to
    the media part where the PDF embeds the file or retex reads it, to
    the file's name otherwise), a poster of one dark grey pixel, and
    `ppaction://media` as its click action; a media node in `p:timing`
    (`p:video` or `p:audio`) carries the loop (`repeatCount`) and the
    mute. An embedded file also has Office 2010's media extension, as
    PowerPoint writes it beside `a:videoFile` ([MS-PPTX] 2.2.4: an
    `p:ext` of URI `{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}` in the
    `p:nvPr`'s extension list, `p14:media` with `r:embed`, a
    relationship of type `http://schemas.microsoft.com/office/2007/relationships/media`
    to the same part), and `p14:trim` (2.3.3.18: `st` the milliseconds
    removed from the start, `end` those removed from the end) from
    pdfpc's `start=` and `stop=` and a movie's `/Start` and `/Duration`
    (PDF's `[units per-second]` times). The time off the end needs the
    file's length: MPEG-4 and QuickTime files' movie header (`mvhd`),
    WAV files' `data` chunk; other files are trimmed at the start only.
    Media that play when the slide is shown (pdfpc's `autostart`,
    media9's `autoPlay=true`) have a first group in the main sequence,
    begun with it (`evt="onBegin"` of the sequence's node), of
    `mediacall` effects whose `p:cmd` calls `playFrom(0.0)`.
* **Animations** (`p:timing`): the main sequence has a click group
  (`p:par`, its start `indefinite`) per click of `Slide::clicks` that
  changes something (empty clicks are left out, as in ODP); in it, an
  effect per target, the first `clickEffect`, the others
  `withEffect`: preset 1 of class `entr` (Appear) or `exit`
  (Disappear), a `p:set` of `style.visibility` to `visible` or
  `hidden`, its target a shape (`p:spTgt`) or a paragraph of it
  (`p:txEl/p:pRg`, the paragraph's index in the text box, which has a
  paragraph per model paragraph). The build list has a `p:bldP` per
  text shape and group (`grpId` 0 for entrances, 1 for exits): by
  paragraph (`build="p"`, `bldLvl` the deepest level animated) or as a
  whole (`animBg`). Pictures and tables have no build entry. The time
  nodes are numbered from 1 in each slide.
* **Notes**: a notes slide per slide with notes (the slide's picture
  placeholder, the notes a paragraph per line in the body placeholder).
* **Transitions** (`p:transition`): PDF's styles as `p:split` (`orient`,
  `dir`), `p:blinds`, `p:zoom` (Box), `p:wipe`, `p:dissolve` (Dissolve
  and Glitter), `p:cover` (Fly and Cover), `p:pull` (Uncover), `p:push`
  and `p:fade`, PDF's direction as the way the slide moves; the speed
  from the duration (`fast` under 0.75 s, `med` under 1.5 s, `slow`);
  `advTm` from the advance time.
* **Fonts**: the faces of the text and of the bullets whose files
  retex has are embedded (`p:embeddedFontLst`, Part 1, 19.2.1.9), the
  regular, bold, italic and bold italic face of each family, under the
  family name the runs' `a:latin` gives; the presentation has
  `embedTrueTypeFonts="1"`, without which LibreOffice does not read
  them. A font part (`.fntdata`, `application/x-fontdata`, a font
  relationship of the presentation) is an Embedded OpenType file, the
  format PowerPoint and LibreOffice write there (W3C Member Submission
  of 2008): version 0x00020001, a little-endian header of the font's
  OS/2 values (PANOSE, weight, italic, `fsType`, Unicode and code page
  ranges), the `head` table's checksum adjustment and the `name`
  table's family, style, version and full names in UTF-16LE, then the
  font file as it is, neither compressed (MicroType Express) nor XORed.
  The submission allows CFF outlines, which most of LaTeX's OpenType
  fonts have; PowerPoint writes TrueType fonts only. A font whose
  `fsType` restricts embedding is named only.

## Plan

| Phase | Content | Estimate |
|---|---|---|
| 1, DOCX | styles from roles (`Title`, `Heading1` to `Heading9`, `Caption`, footnote styles), paragraphs and runs, lists (`numbering.xml`, one `w:num` per list), footnotes with LaTeX's marks (`w:customMarkFollows`), tables (`w:gridSpan`, `w:vMerge`, borders, shading, header rows), pictures (PNG, JPEG; SVG with a PNG fallback, lowered by their depth), links and bookmarks, page size and margins, two-column sections, page breaks, tab stops with leaders, the language | 9 to 12 days |
| 2, DOCX | the page-number header or footer and the running heads (after the ODT work on them), embedded fonts (obfuscated parts), drop caps, odd-page sections, caption numbers as `SEQ` fields, picture bullets (done) | 6 to 8 days |
| 3, PPTX | done: master, layouts and theme; text boxes, bullets, title placeholders, the slide background, pictures, notes, transitions, links (to slides too); overlays (appear and disappear by shape and by paragraph); tables, image bullets, media without the `p14` extension | |
| 4, PPTX | done: what most slides draw alike (the theme's head and foot lines, the title bar) in the master; a slide per page as an option (`--overlays=slides`); the media extension (`p14:media`, trimming, autostart); embedded fonts (Embedded OpenType parts). Open: a check in PowerPoint (whether it uses CFF-based fonts embedded this way, bullets' sizes, raised text, the first baseline under exact line spacing) | 6 to 9 days |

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

1. Structure tests (`crates/retex-cli/tests/office/docx_output.rs`,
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
  nested tabular's rows were also rows of the outer table.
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
* **Running heads and feet**, with the documents of issues 39 to 44
  (fancyhdr's head and foot, titleps's head, `headings`, `myheadings`
  with a `plain` first page, a two-sided fancyhdr document, a book with
  titleps's head and `plain` chapter pages, book's own heads, and
  `\frontmatter` and `\mainmatter`): their parts validate against the
  schemas. LibreOffice shows the heads and feet as TeX does: the
  parts at their places, the left-hand pages' own, the chapters' first
  pages with their page number in the foot and no head, the roman
  numbers of the front matter and the main matter's from 1; it computes
  the `STYLEREF` fields on each page (`CHAPTER 2 SECOND CHAPTER` on the
  second chapter's pages, the section's title on the right-hand pages),
  in capitals. WordCraft shows the same and computes the fields too.
  Book's chapter heads are two lines of one heading (`Chapter 1`, the
  title), so the fields show `CHAPTER 1 A CHAPTER` where TeX shows
  `CHAPTER 1. A CHAPTER`.

### Results of the PPTX writer

Decks: the samples' talk (`samples/slides`, 13 slides), a talk of the
corpus (22 slides from 38 pages), the decks of
`crates/retex-cli/tests/office/odp_output.rs`, and decks of overlays, notes,
transitions, media (`multimedia`, `media9`), TikZ and tables (nine
decks, 72 slides, 226 appear and disappear effects, 86 of them by
paragraph).

* **ODP** is unchanged: the nine decks' ODP packages are the same byte
  for byte before and after the PPTX writer.
* **Schemas**: every XML part under `ppt/` of the nine decks (the
  presentation, slides, layouts, masters, notes, themes, properties)
  validates against the transitional XSDs (`cargo xtask ooxml`).
* **LibreOffice** (26.2): opens the nine decks with all their slides;
  its PDF of the PPTX shows what its PDF of the ODP shows (text,
  pictures, tables, bullets, numbers), and the code listings of the
  samples' talk closer to TeX (their tab stops). For the five decks
  with overlays, its own conversion of the PPTX to ODP has the same 224
  effects as retex's ODP, slide by slide, with the same visibility
  changes; in the overlays deck and the corpus talk, the 67 paragraph
  targets are paragraphs. The
  embedded `media9` video is a media player of the package's file.
  Three of its behaviours shaped the writer: it drops the tab stops of
  a paragraph that has an `indent` attribute, even 0; it leaves out a
  picture bullet whose size is in points; it draws text with a
  `baseline` smaller than its size. Links are underlined in the theme's
  link colour, as PowerPoint draws them.
* **DeckCraft** (`deckcraft-cli`): `info`, `render` and `run` read the
  nine decks: the titles, the layouts (title slide, title only), the
  notes, the transitions (Box as its `shape` transition) and the
  videos. `animation.get` lists the 226 effects slide by slide as
  retex writes them (appear and disappear, on click and with the
  previous, the paragraph of each paragraph target). It has no picture
  bullets, so beamer's balls do not show; text bullets and numbers do.
* What all readers show the same, and comes from the model: alternatives
  of an overlay (`\alert<2>`) are paragraphs at the same place, drawn
  over each other where a reader shows every state at once (a PDF
  export). `--overlays=slides` (`Options::slide_per_page`) makes each
  page a slide of its own, for ODP and PPTX alike. Other ways were
  weighed: an emphasis effect (`presetClass="emph"`, `p:animClr`) for
  `\alert<2>` needs a target smaller than a paragraph (`p:charRg`),
  which the ODP model cannot express and the readers at hand were not
  shown to import; it would still leave `\only` and `\alt`
  overlapping. Grouping the alternatives changes nothing in a view of
  all states.

### Results of the master's picture

Decks: the nine above, the samples' talk (metropolis with its progress
bar), and three decks of seven to nine frames in the Madrid, Warsaw and
metropolis themes (lists, blocks, columns, overlays, a table).

* The master has a picture in ten of the twelve decks (the `media9`
  deck has one slide, the TikZ deck two whose overlays change the
  drawing). Slides that hide it: the title pages (Madrid, Warsaw, the
  corpus talk), metropolis's section pages, and the slides whose
  overlays change the theme's drawing (the progress bar on the
  samples' talk's TikZ steps, the corpus talk's slides with overlays);
  19 of 95 slides. In Warsaw, the head
  line's current section stays on each slide and the rest moves.
* **LibreOffice** (26.2) draws the master's picture on the slides that
  show it and hides it where `showMasterSp="0"` (its ODP of the PPTX
  has `presentation:background-objects-visible="false"` on those
  pages). Its PDF of each PPTX, at 40 pixels per inch, is the same
  pixel for pixel as its PDF of the PPTX before the change, for the ten
  decks compared (the media decks aside).
* **DeckCraft** draws the master's picture under the slides, and the
  title pages without it.
* **Schemas**: every part validates (`cargo xtask ooxml`).
* Sizes: the corpus talk from 762 kB to 638 kB, Madrid from 111 kB to
  86 kB; decks whose slides differ in their head line (the samples'
  talk) stay about the same.

### Results of the media extension

Decks: `multimedia`'s `\movie` with `start=1s,duration=1s` of a
3-second MP4 file, a `run:` link with `?start=1&loop`, media9 with
`autoPlay=true`, and the earlier `multimedia` and media9 decks.

* **Schemas**: the slides validate (the extension's content is
  outside the transitional schemas, which allow any element in
  `p:ext`).
* **LibreOffice** (26.2): its ODP of each PPTX still has the media
  players with the embedded files (and draws a poster of the video's
  first frame); media9's `autoPlay` is an `anim:command` `play` of
  node type `after-previous` in the main sequence. It has no trimming
  of its own: it plays the whole file.
* **DeckCraft**: `animation.get` lists the automatic start as a
  `media` effect `play`, `afterPrevious`; saving the deck as PPTX
  again writes the same `p14:trim` (`st="1000" end="1000"` for the
  movie), so it reads the trim.
* **ODP** is unchanged: the media decks' ODP packages are the same
  byte for byte (the ODP writer does not use the start, stop and
  autostart of the model).
* `multimedia`'s `autostart` is not read: it is a widget's page-open
  action that plays the movie by its title (`/T`), outside the movie's
  annotation.

### Results of the embedded fonts

* **LibreOffice** (26.2), with a new profile, on a deck in Arsenal (a
  CFF-based OpenType font of TeX Live that fontconfig does not list):
  its PDF of the PPTX has Arsenal, from the font part; without the part
  it falls back to Noto Sans. On the metropolis deck its PDF now has
  Fira Sans and Fira Sans Light, where it had Noto Sans; on the decks
  whose fonts are installed (Latin Modern) its PDF is the same pixel
  for pixel.
* **DeckCraft** draws the metropolis deck in Fira Sans Light from the
  font parts, and the Arsenal deck in Arsenal.
* **Schemas**: every part validates.
* Sizes: the decks grow by the faces' files, 90 to 440 kB each (the
  samples' talk from 434 kB to 1.8 MB with seven faces, the corpus talk
  from 638 kB to 1.0 MB with eight, the Madrid deck from 86 kB to
  223 kB). PowerPoint subsets the fonts when it saves the deck again
  (`saveSubsetFonts`).
* Not checked: whether PowerPoint uses an embedded font with CFF
  outlines (it writes TrueType ones only).
