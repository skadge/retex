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

The model of text documents that the writers share, and its planned
extension, are described in `docs/design/flow.md`.

## How

The conversion has two halves, shared by the two formats.

**In TeX.** retex runs `crates/retex-odf/src/retex-odf.lua` before the
document. The Lua code tags the document's structure in the PDF as
marked content (`/ODF <<…>> BDC … EMC`), with literals in origin mode
so that the conversion also knows where each mark is:

| What | How it is found | Marked as |
|---|---|---|
| paragraphs | `post_linebreak_filter`: the first and last line boxes | `p`, with `\hsize`, alignment (from `\leftskip`/`\rightskip`), `\@totalleftmargin`, `\baselineskip`; the ends of the other lines, those at a hyphenation apart (`eol`, `hyphen`) |
| headings | `\@startsection`'s level, set at `\@sect`/`\@ssect` when the heading is displayed; the chapter heads; titlesec's, around `\ttl@select` (which typesets each of its headings), the level from the command's name (`part` -1, `chapter` 0, `section` 1, ...) or hyperref's `\toclevel@` | `/H` level and `/N` number in the heading paragraph's mark (one number for the paragraphs of a chapter head or of a titlesec heading) |
| list labels | LaTeX's `\@item` (beamer's items end there too) | `label` |
| formulas | `post_mlist_to_hlist_filter` | `math` (characters only), `mathc` (built: fractions, roots, stacked scripts), `mathd` (displayed), each with `/F`, the math list before it is boxes, if all its parts are known (`retex-math.lua`) |
| tabulars | the same filter, in a `tabular` environment (LaTeX before 2026-06-01 sets tabulars in mathematics); from 2026-06-01, the box `\endtabular` built; LuaTeX's alignment rows and cells | `mathc` with `/Table`, or `table` when they hold paragraphs; `row` (rules above and below, their thickness, the row's height), `cell` (columns spanned, rules beside, `\tabcolsep`, colortbl's background) |
| longtable's rows | `\LT@echunk`'s box of rows; the head's and foot's boxes at `\LT@get@widths`; `\LT@makecaption` | each row a `table` with `/LT` (the table's number) and `/Hd` or `/Ft`, which the conversion joins; `caption` |
| tabularray's tables | its macros that put a row, a cell, and build a table (boxes, no alignment) | `table`, `row`, `cell` (spans and rules from its data; the cells a cell spans not marked) |
| TikZ/pgf pictures | `\pgfsys@beginpicture`/`\pgfsys@endpicture` | `picture` |
| tcolorbox's boxes of text (text documents only) | the hook `env/tcb@drawing/begin`: a box whose `before` is not empty (not `nobeforeafter`, not `\tcbox`), of its natural height, whose upper part holds paragraphs or verbatim lines | `box` in place of the `picture` of its frame's picture, with its width, rules, paddings (the upper part's and the title's), height, corners' radius and colours (interior, frame, title); `boxtitle` around the title's box |
| `\fbox`'s and `\framebox`'s frames (text documents only) | `\@frameb@x` (and xcolor's `\XC@frameb@x`, `\fcolorbox`'s), the box it frames looked at | `fbox` around text, with the rules' thickness `/W` and the space `/S`; `picture` around a box without glyphs (`\includegraphics`), so that its picture has the frame; `framed` around paragraphs (a `\parbox`), left as they are |
| TeX's rules (text documents only) | `pre_shipout_filter`: rule nodes of a width and a height (not struts), the rules of leaders (`\hrulefill`), outside the marks of tables, frames, formulas, pictures, labels and boxes and outside the rows of alignments (longtable's `\hline` between its chunks); not those made with the attribute `retexodf@norule` (set at the start of the output routine: the rules of running heads and feet, the footnotes' rule, what is drawn at shipout such as geometry's `showframe`) | `picture` with `/Rule 1` around each, `/Leader 1` for leaders |
| verbatim lines (text documents only) | fancyvrb's `\FV@ListProcessLine` (`Verbatim`, the environments built on it, minted's); LaTeX's `\@verbatim` | `code` around each line, with the list's left margin `/X`; `/C 1` in the marks of LaTeX's verbatim lines |
| LaTeX's parts | `\maketitle`'s `\@title`, `\@author`, `\@date` (standard classes, IEEEtran, KOMA-Script); `\@makefntext`, `\@makefnmark`; `\@xfloat` to `\@endfloatbox`; `\@makecaption`; `\label`, `\ref` | `doctitle`, `author`, `date`; `fn`, `fnmark`; `float` (with its type), `caption`, `capnum`; points `label`, `ref` (with the key) |
| the page | `pre_shipout_filter`: LaTeX's text block and `\languagename`; `\outputpenalty` and, from `pre_output_filter`, the natural height of `\box255` | a point with the block and the language, and the natural height where a forced break ended the page |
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
  (`\href`) cut at their boxes' edges. Glyphs that an OpenType font's
  `smcp` or `pcap` puts for lowercase letters (`\textsc`) are the
  letters in a style with small capitals. Glyphs that `sups` puts for
  a character (realscripts' `\textsuperscript`, which kpfonts loads;
  TeX sets them on the baseline) are the character at 70% of the size,
  raised by 36% of the text's size, as LaTeX's `\textsuperscript` with
  Computer Modern's mathematics; those of `subs` and `sinf` are lowered
  by 15%. A line's baseline is that of its run with the most
  characters, unless that run is a script of a run 1.15 to 1.6 times
  its size, near its baseline.
- **Lists**: paragraphs inside a list margin are list items, nested by
  the margins of the items; the label gives the list style: a number
  format (`1.`, `a)`, `(iv)`, `[1]`), a bullet character in the label's
  font and colour, or, for labels that are pictures (beamer's balls), an
  image bullet. Of the labels before a paragraph's text, an empty one
  followed by another is not the item's: the first item of a list in
  `center` or `flushleft` carries the environment's empty label too.
  A top-level label of another kind, or a number that
  does not follow the previous one (two `enumerate`s in a row), starts
  a new list. An item whose label is a word (`description`, enumitem's
  `leftmargin=*` labels) is a paragraph with a hanging indent, in the
  lists whose margins are left of its label only.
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

### Presentations (`slides.rs`, `odp.rs`)

- **Text frames** in the box TeX set the paragraphs in, with TeX's line
  breaks (`text:line-break`), its baselines (fixed line heights; the
  first baseline placed from the font's descent), alignment and
  indentation; the paragraphs of one vertical list share a frame, unless
  other text lies between them. So that readers do not break TeX's lines
  again, flush-left and justified placeholders are 3% and 2pt wider than
  TeX's box (justified paragraphs have this as their right margin), and
  the characters of a line whose spaces TeX shrank are moved closer
  (`fo:letter-spacing`, `spc` in PPTX), as readers set the font's own
  spaces. The same property gives the text of listings, in a monospaced
  font, the width of its columns.
- **Tabs**: text after a picture (a formula in a font that cannot be
  embedded) or after a gap wider than a space starts at a tab stop at
  TeX's place. The tab is in the style of the text after it, because a
  larger default size would move the baseline of the line.
- Everything else that is drawn (backgrounds, rules, the theme's head and
  foot lines) is one SVG picture per slide, under the rest. Navigation
  symbols are left out. Tabulars whose text can be text are table shapes;
  those whose cells hold paragraphs (role `table`) stay drawn, with the
  text of each cell in a frame at its place.
- **Titles**: frame titles and the title page's title are `title`
  placeholders, the subtitle a `subtitle` placeholder.
- **Overlays**: the pages of a beamer frame make one slide (frames are
  counted from `begindocument/before`, as packages can typeset frames in
  `\AtBeginDocument`). Their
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

### Text documents (`build.rs`)

- **Reading order** is the order of the content streams, which is TeX's:
  a page's floats at its top, then the columns one after the other, the
  footnotes at their feet. A paragraph that a page break interrupts (its
  sequence is closed at the end of the page) goes on with the text at the
  top of the next page; what TeX put between the lines of a paragraph
  split across columns or pages (a float, a footnote's text) comes after
  it. Paragraphs before a page's chapter head in the stream that lie
  below the head's top (epigraph's `\epigraphhead`, a minipage in a
  picture of the page's head that reaches into the text block) come
  after the head, at their place across the column, so that the head's
  page break does not leave them on a page of their own.
- **Paragraphs flow**: their lines are joined for Writer to break again,
  the hyphens of hyphenations dropped (the support code tells them from
  the hyphens of the text); the lines of boxes in a line (a tabular in a
  title) are line breaks. Paragraph styles carry the alignment, the
  margins and the first line's indent, the space above (from the
  baselines, at most a few lines, but on the pages that start where
  Writer's do, the first or after a page TeX ended early, and end
  early: there all of it, `\vfill`'s, and the space at the top, so that
  a title page's parts and text centred by `\vspace*{\stretch{1}}` are
  where TeX put them, shortened in proportion where the page's last
  line would come within 4% of the text block's height of its bottom,
  for Writer's taller lines; notes that stay paragraphs keep the
  limit), TeX's baselines (at least, where a
  picture in a line is taller). Writer hyphenates in the document's
  language. Drop caps are drop caps; wide skips are tabs (to right tab
  stops at the line's end; leaders of dots, a table of contents', are
  dotted tab leaders, whether the dots are one run or, as in LaTeX's
  `\@dottedtocline`, three or more runs of one dot evenly spaced on a
  baseline, each a formula of its own), between pictures too (wider than two of 10pt's
  ems, whatever the pictures' heights), the first picture of a line of
  pictures indented to where TeX put it. TeX's rules are pictures, at
  their height above or below the baseline (`\rule[0.5ex]`); the rule of
  a leader (`\hrulefill`) that text follows on its line is a tab whose
  leader is a solid line (`style:leader-style="solid"`), so that Writer's
  wider words do not push the text after it to the next line. Rules
  across, under or behind a word (ulem's, the ground of `\colorbox`) and
  thin rules under the space between two words are left out.
- **Headings** are `text:h` with outline levels from LaTeX's levels
  (`Heading N` styles; chapter heads, their paragraphs one heading, start
  pages). The label of book's and report's chapter heads (`Chapter 1`,
  a paragraph of its own) is the outline numbering's: the label's words
  as its prefix, the number, a new line after it (LibreOffice's
  `loext:label-followed-by="newline"`; ODF's value is a space), in the
  label's font (`Chapter Label`), so that a chapter field shows the
  number and the title apart. Unnumbered chapters (`\chapter*`,
  `\frontmatter`'s) are list headers, without a number; appendices
  (`Appendix A`, other words) too, their labels text. In the model (`docs/design/flow.md`)
  the label is a part of the heading, which the other writers put in the
  text, and a `PageStart` names the master page that starts with a
  paragraph. The HTML, EPUB and Markdown writers have no use for it. The title, authors and date are
  paragraphs of their styles, the title the document's; the abstract's
  paragraphs are `Abstract`.
- **Boxes of text** (tcolorbox's, marked `box`): their paragraphs, those
  of the title included, have the box's rules (`fo:border-*`, in the
  frame's colour), the space between them and the text
  (`fo:padding-*`; above on the box's first paragraph, below on its
  last) and the background (the title's on the title's paragraphs); the
  last paragraph ends the border (`style:join-border="false"`), so that
  boxes in a row are apart. Their margins are from the box's text; the
  first has the space from the last baseline to the box's top, the next
  paragraph after the box the space from its foot. The corners' radius,
  shadows and overlays are lost.
- **Framed text** (`\fbox`, `\framebox`, marked `fbox`): its runs have a
  character border of TeX's rule and space, in the text's colour
  (`loext:border`, `loext:padding`: ODF has no borders in text
  properties, and Writer reads LibreOffice's extension; `w:bdr` in
  DOCX, a CSS border in HTML); the spaces before and after are outside
  it. Writer joins the borders of runs in a row (of different fonts
  too). The paragraph's lines are at least TeX's baselines apart, so
  that Writer widens a line for its frame, as TeX does. The width of a
  `\framebox[3cm]` is lost, the text inside it set at TeX's place.
- **Verbatim lines** (`code`, `/C`) are paragraphs of style
  `Preformatted Text`, aligned left, their indent spaces (`text:s`, in
  characters of the line's first run, from where the list's text
  starts).
- **Boxes side by side**: a paragraph whose lines hold only paragraphs
  of other vertical lists (minipages, subfigures), in boxes that do not
  overlap and share a line, is a table without borders of one row: a
  cell for each box, with its paragraphs, and an empty one for each gap
  (`\hfill`'s), the columns as wide as TeX's boxes; the cells are
  aligned at the top where the boxes' first baselines are, in the middle
  otherwise. A paragraph of pictures only has the space above it from
  the last baseline to the pictures' top (`\bigskip` between lines of
  pictures).
- **Underlined text**: `\underline`, a formula of a box over a thin rule
  as wide as it, is marked `uline` by the support code instead of a
  formula, and its runs are text with `style:text-underline-style`
  (`w:u` in DOCX); an underlined fraction or other built formula stays
  a picture.
- **Formulas and pictures** are pictures anchored as characters (those of
  formulas whose structure is known the replacement images of formula
  objects: `flow.md`, *Formulas*), at their
  place in the line, on its baseline; displayed ones and pictures between
  paragraphs are paragraphs of their own, where TeX put them (centred, or
  from the left), a formula's number at the column's right edge. The
  cells of displayed alignments are pictures in the lines of their rows.
- **Footnotes** are `text:note`s, their text at the first mark in the
  text with its label (LaTeX's symbols are the notes' labels). The
  citation style of the numbers in the notes has the font, size and
  raise of the first note's mark (its fnmark's run and the baseline of
  the text after it), and the notes' paragraphs keep TeX's first-line
  indents, the mark's for the first. A text
  that sets its number without `\@makefnmark` (babel-french's `1. Text`)
  goes to the first mark whose label starts it, and loses the label,
  which the notes' citations then show full size with a full stop
  (`style:num-suffix`), the note's paragraph indented as TeX's; marks
  of superior figures (kpfonts' `¹`) are their digits. The notes of
  `\thanks`, which `\maketitle` sets with a mark and a note text of
  its own (`\@makefnmark`, `\@makefntext`), are notes of the author's
  mark: the support code marks them too (fn with `/K (thanks)`), and
  the note's text loses its leading label. Texts without a mark stay
  paragraphs.
- **Other notes** have a key (`/K`) in their mark and in their text,
  which pairs them: `end:1` for end notes (endnotes, memoir's and
  pagenote's page notes), `side:1`, `par:1` and `margin:3` for those of
  sidenotes, parnotes and of `\marginpar`, marginnote and marginalia. A
  note that prints no mark has a point (`notemark`) where its command
  is. End notes are `text:note`s of class `endnote`; the rest of their
  printed list (its heading) is in an `fn` of key `list`, which is
  dropped where the document has end notes. The others are footnotes,
  and the footnotes are then numbered from 1 through the document, their
  references with them (`count_notes`). A marginal note with a picture, a
  table, a box or a note in it is what it was, in reading order. The
  output routines reset the attribute of the notes, since pages end
  within the list of end notes. HTML, EPUB and Markdown make end notes
  footnotes and number all of them in one series (`one_kind_of_notes`).
  In a document with end notes, each file of an EPUB, and each page of a
  split HTML document, numbers its notes from 1 (`number_notes_by_page`).
- **Floats** are their paragraphs kept together: their pictures, and what
  they draw outside pictures (rules, boxes) as a picture first, their
  captions (`Caption` style) whose numbers are the values of a sequence
  of the float's type (`Figure`, `Table`), for Writer to number them.
  Labels are bookmarks, references (`\ref`, `\pageref`) fields that
  repeat a number (`references.rs`): the mark of a footnote
  (`text:note-ref`), the page of a bookmark, the number of a list item, or
  the text of a bookmark around the number of a heading, a caption, an
  equation or a theorem (`text:bookmark-ref`). A reference whose text is
  not at its label is a link to the bookmark; hyperref's
  anchors between paragraphs (a heading's) are bookmarks at the start
  of the next paragraph.
- **Tables**: tabulars are `table:table`s, their columns from the cells,
  the rules the cells' borders (of TeX's thickness), formulas and
  pictures in the cells' lines; the rows at least TeX's height. Cells of
  paragraphs (`p`, `m`, `b`, `X` columns) have TeX's `\tabcolsep` less
  1pt as padding (Writer's words are a little wider than TeX's, and a
  line that just fits would be broken); colortbl's colours are their backgrounds. A longtable is one
  table, its first head the header rows that Writer repeats, its last
  foot at its end, its caption a paragraph before it. A one-column
  tabular without rules in a cell (makecell) is lines of the cell. See
  *Tables* below.
- **The page** is the PDF's first page, its margins LaTeX's text block.
  What is outside the block (running heads and feet) is the header and
  footer of master pages (`running.rs`): each page's head and foot line
  cut at wide spaces into parts at the left, centre and right (tab
  stops), page numbers as fields, pictures (fancyhdr's
  `\includegraphics`) as pictures anchored as characters, each a marker
  in the line's text (of its size and text, the same on all pages), the
  header or footer as high as they are. A part whose text is that of a heading
  in effect on the page (on it, or the last of its level before it),
  ignoring case, is chapter fields (`text:chapter`) of the heading's
  level: its name, and the outline numbering's label (`CHAPTER 1. A
  CHAPTER`: `display="number"`, then the name) or number
  (`plain-number`); capitals are the span's `fo:text-transform`. A
  number in a heading's text is in its name, and the head's punctuation
  after it is lost (book's `1.1.` is `1.1`). The parts that most pages
  of a master page have are its header's or footer's, or their page
  numbers only when the text changes and is no heading's. Where odd and
  even pages differ (by their page numbers' parity, as in Writer), the
  even pages' are the left pages' header or footer. Where the even
  pages' text block is the odd pages' mirrored (two-sided documents),
  or nearer that than the odd pages' (the standard classes compute
  `\evensidemargin` for letter paper: on A4 it is 16pt off the mirror),
  the page layouts are mirrored (`style:page-usage="mirrored"`, the DOCX
  `w:mirrorMargins`); the support code reads an even page's side margin
  from `\evensidemargin`.

  The pages are grouped by their page numbers' format (arabic, or roman:
  `\frontmatter`) and, where chapters have labels, by whether their
  chapter has one (appendices' and unnumbered chapters' heads show
  their titles only); each group is a master page (`Standard` for the
  largest, `Roman Pages`, `Unnumbered Pages`), its layout with the
  format (`style:num-format`). The pages that start chapters
  (`\thispagestyle{plain}`), where their heads and feet differ, are a
  master page per group (`Chapter`, `Roman Chapter`) followed by the
  group's; the first page, where it differs, is `First Page` (not the
  master page's first-page header: Writer shows that on the first page
  of each run of the master page, after a chapter's page too). The
  paragraph that starts a page whose master page is not the one Writer
  would use (the last page's next) starts it (`style:master-page-name`);
  where TeX's numbers restart (`\mainmatter`), the paragraph that starts
  the page (or the closest page before it) starts the number
  (`style:page-number`). Two-column text is in sections of two columns (what spans both,
  a `figure*`, between them); a page TeX ended early (`\newpage`, a title
  page, a chapter's end) makes the next start a page. A page ended
  early when its last baseline is above two thirds of the text block,
  its lines are spread (a space of more than 30% of the block between
  them), or a forced break (`\outputpenalty` at most -10000) ended it
  with material of a natural height below two thirds of the block.
  Stretched glue (`\vspace*{\stretch{1}}` after each line, #56) can put
  the last line of such a page at its bottom. Empty pages
  (`\cleardoublepage` in two-sided documents) make the next start a page
  too, a right-hand one (master page `Right Page`, or `Right` and the
  page's master page, for which Writer adds an empty page where needed)
  when it is odd.

### Named styles (`odtstyles.rs`)

In the model each paragraph and each run has a style that carries TeX's
measured formatting in full. The ODT writer gives each paragraph the
named style of its role and moves the formatting that the role's
paragraphs share into that style, so that editing the style in a word
processor changes every paragraph of the role.

| Role | Paragraph style (ODF name) | Parent |
|---|---|---|
| body text, first after a heading or not indented | `Text body` (`Text_20_body`) | `Standard` |
| body text with a first-line indent | `First line indent` | `Text body` |
| margins at both sides (`quote`, `quotation`) | `Quotations` | `Text body` |
| a displayed formula with its number (a centred tab stop) | `Equation` | `Text body` |
| list item at depth N (1 to 5) | `List N`, numbered lists `Numbering N` | `List` |
| verbatim lines | `Preformatted Text` | `Standard` |
| table cells | `Table Contents` | `Text body` |
| captions | `Figure`, `Table` (by the caption's sequence), `Caption` | `Caption` |
| headings | `Heading 1` to `Heading 10` | `Heading` |
| `\maketitle` | `Title`, `Subtitle`, `Author`, `Date` | `Heading`, `Standard` |
| the abstract and its heading | `Abstract`, `Abstract Heading` | `Text body`, `Heading` |
| footnotes | `Footnote` | `Standard` |
| table of contents | `Contents Heading`, `Contents 1` to `Contents 10` | `Heading`, `Index` |
| lists of figures and tables | `Figure Index Heading`, `Figure Index 1`, `Table Index ...` | `Heading`, `Index` |

The names are LibreOffice's for its own styles where it has one (seen
in documents LibreOffice writes; `Equation`, `Author`, `Date`,
`Abstract` and `Abstract Heading` are retex's).

- **The role's formatting** is, for each property (alignment, space
  above, left and right margins, first-line indent, line height, tab
  stops), the value most of the role's paragraphs have, within a
  tolerance: 0.35 of the value or 1.5pt for the space above (TeX's glue
  stretches), 0.6pt for margins and indents, 0.3pt for line heights,
  tab stops to the point; the median of that group. The text
  properties (font, size, weight, style, colour) are the combination
  most of the role's characters have. `Standard` has the font of the
  body text; each style writes only what differs from its parent.
- **A paragraph** keeps an automatic style (child of its role's style)
  only for the properties that differ from its role's beyond the
  tolerance: a centred paragraph, a `\vspace`, the space above at the
  top of a page, a box's rules, a page break, a master page. A
  property its role has and it has not is written with its default
  (`fo:text-indent="0pt"`, an empty `style:tab-stops`).
- **Runs** lose their span where their text properties are their
  paragraph's. A run that differs by the italic shape is `Emphasis`, by
  the bold weight `Strong Emphasis`, by the typewriter font most such
  runs have `Source Text` (whose font that is); what else differs (a
  size, a colour, small capitals, a raise) is an automatic text style,
  child of the character style where one applies. Links to URLs have
  `Internet link` (`text:a`'s style, without properties of its own: the
  colour of `colorlinks` stays on the runs).
- **Lists**: the list style most lists of a kind use (bullets; numbers
  in arabic, alphabetic or roman numerals) is a named list style,
  `List Bullet`, `Numbering 123`, `Numbering abc`, `Numbering ABC`,
  `Numbering ivx`, `Numbering IVX`; lists whose labels or indents
  differ keep automatic list styles.
- **Tables of contents** are indexes: the support code marks the
  entries (`/T`, `\contentsline`'s type), the heading before them is
  the index's title, and `text:table-of-content` (or
  `text:illustration-index`, `text:table-index` for `\listoffigures` and
  `\listoftables`) holds the entries as TeX set them, with a template
  per level (a link to the heading's text, a right tab stop, dotted
  where TeX's are, the page number), from which Writer builds the index
  again when it is updated.
- **Section numbers stay text** in the headings: LaTeX's numbers can be
  of any form (`\thesection` redefined, appendices' letters, numbers
  set by `\setcounter`, unnumbered headings among numbered ones), which
  outline numbering represents only in part; references (`\ref`) repeat
  this text, and follow it when it is edited. The headings keep their
  outline levels (the navigator lists them), and an updated table of
  contents shows the numbers with the titles. Chapter labels of books
  remain outline numbering (see *Headings* above).

`cargo xtask odt-check` reports the **style coverage** of each
document: the share of its paragraphs whose style is a named style
without overrides (or with overrides that only start a page or keep it
with the next), and the share of its characters without an automatic
text style, by role and in total; `--styles FILE...` reports it for
ODT and DOCX files without LibreOffice. `tests/odt/style-coverage.txt`
and `style-coverage-docx.txt` set a least coverage for some documents,
which the check fails below. On the torture suite (60 documents), the
paragraphs went from 2% to 71% and the characters from 0% to 99.7%
(ODT; DOCX from 0% to 69% and from 0% to 99.6%); what remains is mostly the space above headings and paragraphs
after lists, tables and figures, the alignment of table cells by column,
and the tab stops of lines with several tabs.

### HTML, EPUB and Markdown (`markup.rs`, `html.rs`, `epub.rs`, `md.rs`)

`--output-format=html`, `epub` and `md` are the text document's. The
analysis (`build.rs`) gives the model of `docs/design/flow.md`, which the
ODT, DOCX, HTML, EPUB and Markdown writers read. The EPUB output is
described there.

- **Layouts** (`Layout`, `--layout`). `Accurate` has one class per
  look of a paragraph, named after its role (`body`, `heading-1`,
  `caption-2`), which also carries the style of its text. `Simple` has
  classes only where a paragraph differs from the others, and a fixed style
  sheet (`webstyle.rs`). In both, the main text has no element, emphasis is
  `em` and `strong` (`webtext.rs`), and `pruned` removes the rules whose
  elements and classes are in no page.
- **References to pages** (`webreferences.rs`, `--page-references`). The
  text has no pages, so a link to a page (`Field::Reference`) becomes
  `here` after `see` and similar words or alone in brackets, and goes
  after another reference to the same line or a word such as `above`. The
  words are in `pagewords.rs`, by language (the document's; one that is
  not there changes nothing). Any other sentence keeps its number: the
  converter does not know the grammar of what is around it. Pages that
  varioref describes in words ("on the previous page") stay too.
- **HTML** is one file by default. The title page's paragraphs are the `header`
  (the title an `h1`, headings `h2` and below), floats `figure`s (their
  parts kept together, with a caption: `figcaption`), the abstract a
  `section`, a table of contents' lines a `nav.toc`, a quotation's
  paragraphs a `blockquote`, footnotes `div`s at the end linked both
  ways, labels
  anchors that references link to. A box of text's paragraphs (those
  whose style has rules or a background, up to the one that ends the
  border) are a `div.box` with the rules as CSS borders and the
  background, the title's paragraphs (at its start, on another
  background) a `div.box-title`, the others a `div.box-body` with the
  padding; verbatim lines in a row (`Preformatted Text`) are one `pre`
  (lines wrapped where the window is narrower). The text is in the
  document's fonts (WOFF files, as data URLs) and sizes; paragraphs keep TeX's
  alignment, indents, spaces (at most a couple of lines: larger ones are
  between parts TeX put apart) and baselines. Lengths are in `rem` of
  the size of most of the text, so that the page has the PDF's
  proportions (its text block's width) and follows the browser's font
  size. Sections of two columns are CSS columns, one on screens narrower
  than the text block. Lists keep their labels: those every browser draws
  alike (`1.`, a disc) are the list's, the others (`(a)`, `[1]`, a dash)
  text in the list's margin; a formula with its number at the
  right (tab stops) is a grid, a table of contents' line a flex row with
  its dotted leader. A formula whose structure is known (`flow.md`,
  *Formulas*) is Presentation MathML, in the size of the text around it.
  Pictures (the other formulas, TikZ pictures, PDF figures) are SVG in
  the page (their ids prefixed with the picture's number), images data
  URLs; tables are auto-sized, TeX's rules their cells' borders.
  A font keeps its tables and glyph ids (`cmap`, `GSUB` and `GPOS` for
  the browser's shaping), but only the outlines of the glyphs of the
  characters of the text in its family (all the text for the body's
  font, which the navigation and the lists' labels use; ASCII for all),
  with those `GSUB`'s substitutions give from them and the components
  of composite glyphs (`webfont.rs`); it is written as WOFF 1.0, its
  tables compressed with zlib. Links to hyperref's page anchors
  (`page.N`, an index's) that no paragraph holds go to the closest page
  before that has one.

  Options (`HtmlOptions`): `--html-assets=files` puts the fonts, images,
  SVG pictures over 16 kB and the style sheet in `<job>_files/` (the
  fonts' URLs relative to the style sheet); formulas stay in the page.
  `--html-split=chapter|section` cuts the blocks at the headings of the
  top level that is not a part (one more level for `section`) and at
  parts, text in columns included (a `Columns` block is cut in two); a
  paragraph of anchors only just before such a heading goes with it.
  Page 0 is `<job>.html`, the others `<job>-N.html`. Footnotes are at
  the end of their page; after all pages are written, each `href="#id"`
  whose id is on another page gets that page's name. Each page has a
  `nav.contents` (all pages, the current one's next-level headings,
  fixed at the left when the window is wider than the text block plus
  16 rem) and `.pager`s above and below. SVG pictures larger than
  `--html-raster-above` (500 kB by default) are drawn with `resvg` at
  twice their width in CSS pixels, on white, and written as PNG, or as
  JPEG (quality 85) when that is less than a third of the PNG.

  Repairs in the HTML writer only (the ODT is unchanged):
  - Headings that the support code did not mark (a package that
    replaces `\@sect` other than titlesec): when the flow has no
    heading at all, the lines of the
    tables of contents whose link goes to a hyperref anchor of a
    sectioning unit (`part.`, `chapter.`, `section.`, ..., `appendix.`)
    give the headings: the paragraph holding that anchor (if its text is
    not much longer than the entry's), else the next paragraph whose
    text is the entry's (the anchor moved there). A part's number and
    title in two paragraphs become one heading. Parts are level 1, the
    others below.
  - The page number of a contents line (a link to an anchor, then dots
    or a tab and a number) is dropped.
  - Space at the top of a PDF page: a paragraph style without space
    above that is used only at page starts, or three times less than
    the otherwise identical style with space above, becomes that style.
  - After a paragraph that is one wide picture (a tcolorbox), the next
    paragraph's space above is at most 0.8 of the text size (the box's
    line puts the baseline at the box's foot, and the measured space
    counts part of the box again).
  - Typewriter text `a- ` followed by typewriter text starting with a
    letter loses the space (a hyphen at the end of a line).
  - Below the width of the text block: justified paragraphs aligned
    left, hanging indents (section numbers in the margin) brought in,
    tables scroll, and wide short pictures alone in a paragraph
    (`.wide`, width over 2.5 times the height) keep their size and
    scroll.
- **Markdown** is CommonMark with GitHub's tables and footnotes: bold,
  italic and typewriter text (from the fonts, families of bold fonts
  included) as strong emphasis, emphasis and code, raised and lowered
  text as `<sup>`/`<sub>` (but for the letters of the TeX and LaTeX
  logos), links, footnotes, pipe tables (cells' paragraphs on one line).
  Pictures become PNG files in `<job>_files/` (drawn by `resvg` at twice
  their size, on white) referred to with `<img>` and their size;
  images keep their files (`![]()` when alone in a paragraph). A formula
  of one letter is the letter, in italics.

## Tables

`tests/odt/tables.tex` holds one small case per kind of table. Its PDF
(identical to lualatex's, `cargo xtask oracle tests/odt/tables.tex`) is
the reference; the ODT is judged by converting it to PDF with
LibreOffice (`soffice --headless --convert-to pdf`) and comparing the
pages case by case. The DOCX column is the same comparison for
`--output-format=docx` (LibreOffice's PDF of the DOCX against its PDF of
the ODT). "Before" is 2.0.0-beta.4 with LaTeX 2025-11-01;
with LaTeX 2026-06-01 and later (TeX Live 2026), which sets tabulars in
text instead of in mathematics, no tabular-based case was a table
before (#34): their rows were lines of a paragraph, their rules a
picture.

`cargo xtask odt-check` makes this comparison for whole documents: the
torture suite `tests/odt/` (one topic or one reported issue a
document, one or two pages each) is converted and compared page by page
with tolerant measures (the text, the zone of each word and picture,
the placement of short lines and pictures), and
`tests/odt/expected-failures.txt` lists the differences that remain
(CONTRIBUTING.md, *ODT layout*).

| Case | Before | After | What remains | DOCX |
|---|---|---|---|---|
| `l c r p{}` columns | table; text of `p` cells against the borders | `p` cells padded by `\tabcolsep` | Writer breaks `p` cells' lines again | as the ODT |
| `\|` rules, `\hline`, `\hline\hline` | borders, double ones | borders; rows of TeX's height | | as the ODT; double rules double borders |
| `\cline` | borders of the cells | unchanged | | as the ODT |
| `\multicolumn` (1 and 3 columns, with and without rules) | spans and covered cells, borders | unchanged | | `w:gridSpan` |
| empty cells | double vertical borders (an empty cell's rules counted from both sides) | single borders | | as the ODT |
| `@{}`, `>{}`, `<{}` | table | unchanged | | as the ODT (columns of one line a point wider, or LibreOffice breaks a word that just fits) |
| `\\[2pt]`, `\\[12pt]` | extra space lost | `style:min-row-height` from TeX's row | | `w:trHeight` (at least) |
| #34, the example | table, rules | table, rules, rows of TeX's height | | as the ODT |
| #34 in `table` with `\caption`, `\label`, `\ref` | table, caption numbered by Writer, label a bookmark, reference a link | unchanged | the float does not float | as the ODT |
| booktabs | borders of 0.4pt | borders of TeX's thickness (0.8pt, 0.5pt) | `\cmidrule`'s trim | borders of TeX's thickness |
| multirow | rows spanned, centred | unchanged | | `w:vMerge` |
| tabularx, xltabular's `X` | `X` text against the borders; xltabular not a table | padded; xltabular a table | | as the ODT |
| tabulary | text against the borders | padded | | as the ODT |
| longtable | lines of text, its rules lost | one table, header rows, caption before it | a foot of rules only (`\hline\endfoot`) is lost | header rows (`w:tblHeader`); the foot of rules lost too |
| `m{}`, `b{}` | text against the left border | padded | Writer aligns `m` and `b` cells at the top | as the ODT |
| colortbl (`\rowcolor`, `\cellcolor`) | colours lost | cell backgrounds | not in the HTML output | cell shading |
| makecell | a table in the cell, its narrow column breaking words | lines of the cell | | as the ODT |
| threeparttable | table; notes a list | unchanged | the notes' labels are letters of the text, not raised | as the ODT |
| siunitx `S` | table, numbers aligned by TeX's positions | unchanged | | the decimals (pictures) on the baseline in LibreOffice, which ignores `w:position` on pictures (see `docs/design/ooxml.md`, *Results of phase 2*) |
| tabularray `tblr` | table without rules or spans, text against the rules | `hlines`/`vlines` borders, `\SetCell[c=2]` a span, cells padded by `leftsep` and `rightsep` | dashed and coloured rules are plain; an hline over some columns is a border of the whole row | as the ODT |
| `longtblr` | table; caption a paragraph | unchanged | | as the ODT |
| nicematrix `NiceTabular` | text and rules scattered | unchanged | not a table: its rules and blocks are pgf drawings | as the ODT |
| tabbing | lines | unchanged | | as the ODT |
| mathematics in cells | pictures in the cells' lines | unchanged | | pictures on the baseline in LibreOffice (not lowered by their depth) |
| `\footnote` in a cell (minipage), `\footnotemark` | notes; the minipage's table twice | notes; once | the cell's text sits low beside the note's mark | notes; the minipage's letter a custom mark (`w:customMarkFollows`) |
| nested tabular | a table in a cell | unchanged | the inner table can be wider than its cell | a table in the cell (its rows were also rows of the outer table, in the HTML and Markdown too, before the model had a table's own rows only) |
| table in a minipage | the table twice | once | | as the ODT |
| two tables side by side | one after the other | unchanged | Writer has no tables side by side in a paragraph | as the ODT |
| `sidewaystable` | the caption turned, the table lost | unchanged | rotated pages are not converted | as the ODT |
| `\resizebox` | table at TeX's scaled size | unchanged | | as the ODT |

## Limits and next steps

- Text is laid out by LibreOffice: words are spaced by its rules, not
  TeX's; Writer breaks the lines and pages again (more or fewer pages).
- In presentations, formulas could become formula objects as in ODT; themes could become master pages (what is the same on all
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
  not Writer's outline numbering (but chapters' labels; see *Named
  styles*); the headers' and footers' paragraphs keep automatic styles
  of `Header` and `Footer`; running heads
  that change from page to page and are not headings' texts are their
  page numbers only, and the rules under and over heads and feet
  (`\headrule`, fancyhdr's `\headrulewidth`) are lost; classes that typeset `\maketitle` their own way
  (revtex, amsart) get no title styles. Colour boxes outside floats and
  tables are lost, and so are the rules drawn across text (ulem's
  underlines) and the rules of running heads and feet.
