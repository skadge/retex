# OpenDocument output (`--output-format=odp`, `odt`), HTML and Markdown

Status: experimental.

retex can write an OpenDocument file instead of a PDF: a presentation
(`odp`) for a beamer deck, a text document (`odt`) for an article, a
report or a book. The goal is not a picture of each page (that is what
the SVG output is for) but a document that LibreOffice (and, through
it, PowerPoint and Word) treats as its own: titles that are titles,
headings that are headings, lists that are lists, text that can be
edited; for presentations, overlays that are animations, notes in the
notes view, videos that play; for text documents, text that flows,
footnotes that are notes, tables that are tables.

## How

The conversion has two halves, shared by the two formats.

**In TeX.** retex runs `crates/retex-odf/src/retex-odf.lua` before the
document. The Lua code tags the document's structure in the PDF as
marked content (`/ODF <<…>> BDC … EMC`), with literals in origin mode
so that the conversion also knows where each mark is:

| What | How it is found | Marked as |
|---|---|---|
| paragraphs | `post_linebreak_filter`: the first and last line boxes | `p`, with `\hsize`, alignment (from `\leftskip`/`\rightskip`), `\@totalleftmargin`, `\baselineskip`; the ends of the other lines, those at a hyphenation apart (`eol`, `hyphen`) |
| headings | `\@startsection`'s level, set at `\@sect`/`\@ssect` when the heading is displayed; the chapter heads | `/H` level and `/N` number in the heading paragraph's mark |
| list labels | LaTeX's `\@item` (beamer's items end there too) | `label` |
| formulas | `post_mlist_to_hlist_filter` | `math` (characters only), `mathc` (built: fractions, roots, stacked scripts), `mathd` (displayed) |
| tabulars | the same filter, in a `tabular` environment: LuaTeX's alignment rows and cells | `mathc` with `/Table`, or `table` when they hold paragraphs; `row` (rules above and below), `cell` (columns spanned, rules beside) |
| tabularray's tables | its macros that put a row, a cell, and build a table (boxes, no alignment) | `table`, `row`, `cell` (one column each, no rules) |
| TikZ/pgf pictures | `\pgfsys@beginpicture`/`\pgfsys@endpicture` | `picture` |
| LaTeX's parts | `\maketitle`'s `\@title`, `\@author`, `\@date` (standard classes, IEEEtran, KOMA-Script); `\@makefntext`, `\@makefnmark`; `\@xfloat` to `\@endfloatbox`; `\@makecaption`; `\label`, `\ref` | `doctitle`, `author`, `date`; `fn`, `fnmark`; `float` (with its type), `caption`, `capnum`; points `label`, `ref` (with the key) |
| the page | `pre_shipout_filter`: LaTeX's text block and `\languagename` | a point with the block and the language |
| beamer's parts | `\addtobeamertemplate` on frametitle, headline, footline, sidebars, navigation symbols, backgrounds; the title page's `\inserttitle` & co | `title`, `header`, `footer`, … , `doctitle`, `subtitle`, `author`, `institute`, `date` |
| frames and overlays | `\frame` counted; `pre_shipout_filter` | a point with the frame's count, beamer's slide number and frame-break page |
| notes | beamer's `\beamer@framenotesend`: the notes typeset in a box, their text extracted | a point with the text |
| list boxes | at shipout, the vertical lists that hold paragraphs, numbered | `/V` in the paragraphs' marks |

**In Rust.** `retex-svg` interprets the PDF's content streams (as for the
SVG output) and tells `retex-odf` about text runs, marks, images and
annotations through a `Hooks` trait; it can draw a marked sequence as a
group of its own, whose box it reports. `retex-odf` builds the tree of
marks of each page (`collect.rs`). What the front ends share:

- **Paragraphs** (`para.rs`): a paragraph's runs, its lines, its list
  label (the runs left of its box, or LaTeX's marked label) and spans:
  text styles in the document's fonts, raised and lowered scripts, links
  (`\href`) cut at their boxes' edges.
- **Lists**: paragraphs inside a list margin are list items, nested by
  the margins of the items; the label gives the list style: a number
  format (`1.`, `a)`, `(iv)`, `[1]`), a bullet character in the label's
  font and colour, or, for labels that are pictures (beamer's balls), an
  image bullet.
- **Fonts** (`styles.rs`): the font files are found by PostScript name
  and embedded in the package; the URW Type 1 fonts (`times`, `helvet`,
  …) by TeX Gyre's, which have their metrics. Formulas whose fonts can
  be embedded stay text; the others become SVG pictures of their own, as
  do built and displayed formulas and TikZ pictures, with their text as
  the picture's alternative. A pass over the pages first finds which
  formulas those are, so that a formula is all text or all picture.
- **Pictures** (`picture.rs`): what a marked sequence draws, cut out of
  the page's SVG; images (`\includegraphics` of PNG and JPEG) from their
  files; included PDF pages (forms with `/PTEX.PageNumber` or
  `/PTEX.InfoDict`, which `retex-svg` reports as a marked sequence
  `Included`) as SVG pictures with their text.
- **Tables**: a tabular's grid (its columns where the cells of the rows
  with most start, the columns a cell spans), TeX's rules as the cells'
  borders.
- **The package** (`package.rs`): the ZIP file, its manifest, metadata
  (the title) and settings.

### Presentations (`odp.rs`)

- **Text frames** in the box TeX set the paragraphs in, with TeX's line
  breaks (`text:line-break`), its baselines (fixed line heights; the
  first baseline placed from the font's descent), alignment and
  indentation; the paragraphs of one vertical list share a frame, unless
  other text lies between them.
- Everything else that is drawn (backgrounds, rules, the theme's head and
  foot lines) is one SVG picture per slide, under the rest. Navigation
  symbols are left out. Tabulars whose text can be text are table shapes.
- **Titles**: frame titles and the title page's title are `title`
  placeholders, the subtitle a `subtitle` placeholder.
- **Overlays**: the pages of a beamer frame make one slide. Their
  elements are matched by what they look like and where; what is on some
  pages only appears or disappears on a click (`ooo-entrance-appear`,
  `ooo-exit-disappear`), by paragraph inside a text frame when its
  paragraphs differ. beamer hides covered material by moving it off the
  page: what is off the page is left out.
- **Links** to pages go to their slides; **notes** (`\note`) go to the
  slide's notes page; **transitions** (`/Trans`, `/Dur`) become slide
  transitions and timed advances; **movies and sounds** become media
  players (`draw:plugin`), the file embedded (`Media/`).

LibreOffice exports such a presentation to PPTX with the animations by
paragraph, the notes, the links and the embedded video.

### Text documents (`odt.rs`)

- **Reading order** is the order of the content streams, which is TeX's:
  a page's floats at its top, then the columns one after the other, the
  footnotes at their feet. A paragraph that a page break interrupts (its
  sequence is closed at the end of the page) goes on with the text at the
  top of the next page; what TeX put between the lines of a paragraph
  split across columns or pages (a float, a footnote's text) comes after
  it.
- **Paragraphs flow**: their lines are joined for Writer to break again,
  the hyphens of hyphenations dropped (the support code tells them from
  the hyphens of the text); the lines of boxes in a line (a tabular in a
  title) are line breaks. Paragraph styles carry the alignment, the
  margins and the first line's indent, the space above (from the
  baselines, at most a few lines), TeX's baselines (at least, where a
  picture in a line is taller). Writer hyphenates in the document's
  language. Drop caps are drop caps; wide skips are tabs (to right tab
  stops at the line's end; leaders of dots, a table of contents', are
  dotted tab leaders).
- **Headings** are `text:h` with outline levels from LaTeX's levels
  (`Heading N` styles; chapter heads, their paragraphs one heading, start
  pages). The title, authors and date are paragraphs of their styles, the
  title the document's; the abstract's paragraphs are `Abstract`.
- **Formulas and pictures** are pictures anchored as characters, at their
  place in the line, on its baseline; displayed ones and pictures between
  paragraphs are paragraphs of their own, where TeX put them (centred, or
  from the left), a formula's number at the column's right edge. The
  cells of displayed alignments are pictures in the lines of their rows.
- **Footnotes** are `text:note`s, their text at the first mark in the
  text with its label (LaTeX's symbols are the notes' labels); texts
  without a mark (`\thanks` in most classes) stay paragraphs.
- **Floats** are their paragraphs kept together: their pictures, and what
  they draw outside pictures (rules, boxes) as a picture first, their
  captions (`Caption` style) whose numbers are the values of a sequence
  of the float's type (`Figure`, `Table`), for Writer to number them.
  Labels are bookmarks, references (`\ref`) links to them.
- **Tables**: tabulars are `table:table`s, their columns from the cells,
  the rules the cells' borders, formulas and pictures in the cells' lines.
- **The page** is the PDF's first page, its margins LaTeX's text block.
  What is outside the block (running heads and feet) is left out; the
  page number, where most pages have it, is a field in the page's head or
  foot. Two-column text is in sections of two columns (what spans both,
  a `figure*`, between them); a page TeX ended early (`\newpage`, a title
  page, a chapter's end) makes the next start a page. Empty pages
  (`\cleardoublepage` in two-sided documents) make the next start a page
  too, a right-hand one (master page `Right Page`, for which Writer adds
  an empty page where needed) when it is odd.

### HTML and Markdown (`html.rs`, `md.rs`)

`--output-format=html` and `md` are the text document's: the ODT
document is built as for `odt`, then read back (`flow.rs`, with
`roxmltree`) as blocks (headings, paragraphs and their styles' roles,
lists and their labels, tables, sections of columns) and lines (text in
its style, links, pictures, footnotes, anchors), which the two writers
share. One analysis serves the three formats; what improves the ODT
output improves them.

- **HTML** is one file. The title page's paragraphs are the `header`
  (the title an `h1`, headings `h2` and below), floats `figure`s (their
  parts kept together, with a caption: `figcaption`), the abstract a
  `section`, footnotes `div`s at the end linked both ways, labels
  anchors that references link to. The text is in the document's fonts
  (the font files as data URLs) and sizes; paragraphs keep TeX's
  alignment, indents, spaces (at most a couple of lines: larger ones are
  between parts TeX put apart) and baselines. Lengths are in `rem` of
  the size of most of the text, so that the page has the PDF's
  proportions (its text block's width) and follows the browser's font
  size. Sections of two columns are CSS columns, one on screens narrower
  than the text block. Lists keep their labels (`::marker` with LaTeX's
  number format, a bullet's character); a formula with its number at the
  right (tab stops) is a grid, a table of contents' line a flex row with
  its dotted leader. Pictures (formulas, TikZ pictures, PDF figures) are
  SVG in the page (their ids prefixed with the picture's number), images
  data URLs; tables are auto-sized, TeX's rules their cells' borders.
- **Markdown** is CommonMark with GitHub's tables and footnotes: bold,
  italic and typewriter text (from the fonts, families of bold fonts
  included) as strong emphasis, emphasis and code, raised and lowered
  text as `<sup>`/`<sub>` (but for the letters of the TeX and LaTeX
  logos), links, footnotes, pipe tables (cells' paragraphs on one line).
  Pictures become PNG files in `<job>_files/` (drawn by `resvg` at twice
  their size, on white) referred to with `<img>` and their size;
  images keep their files (`![]()` when alone in a paragraph). A formula
  of one letter is the letter, in italics.

## Limits and next steps

- Text is laid out by LibreOffice: words are spaced by its rules, not
  TeX's; Writer breaks the lines and pages again (more or fewer pages).
- Formulas could become LibreOffice Math objects (MathML, e.g. from
  `luamml`); themes could become master pages (what is the same on all
  slides). `media9`'s RichMedia annotations are converted: the video is
  taken from the annotation's assets (or the file its Flash player's
  `source=` names), not the Flash player; their activation is not.
- Text that is not in paragraphs (TikZ node text, `\hbox`es) is kept in
  pictures, or is a paragraph per line; Impress cannot put a picture in a
  line of text (inline formulas that are pictures sit over the text,
  after a tab stop).
- Text documents: floats stay where TeX put them (they do not float in
  Writer); references are links with TeX's text, not fields; LaTeX's
  numbers of headings and list items are text or Writer's list numbers,
  not Writer's outline numbering; running heads are left out (but for
  page numbers); `\thanks` footnotes, marginal notes, side-by-side
  minipages and multi-page tables (`longtable`) are paragraphs in
  reading order; classes that typeset `\maketitle` their own way
  (revtex, amsart) get no title styles. Rules, frames and colour boxes
  outside floats and tables are lost.
