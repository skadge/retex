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
