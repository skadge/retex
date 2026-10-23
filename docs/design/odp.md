# ODP output (`--output-format=odp`)

Status: prototype (branch `odp`).

retex can write an OpenDocument presentation instead of a PDF. The goal
is not a picture of each page (that is what the SVG output is for) but a
presentation that LibreOffice Impress (and, through it, PowerPoint)
treats as its own: titles that are titles, lists that are lists, text
that can be edited, overlays that are animations, notes in the notes
view, videos that play.

## How

The conversion has two halves.

**In TeX.** With `--output-format=odp`, retex runs
`crates/retex-odf/src/retex-odf.lua` before the document. The Lua code
tags the document's structure in the PDF as marked content (`/ODF
<<…>> BDC … EMC`), with literals in origin mode so that the conversion
also knows where each mark is:

| What | How it is found | Marked as |
|---|---|---|
| paragraphs | `post_linebreak_filter`: the first and last line boxes | `p`, with `\hsize`, alignment (from `\leftskip`/`\rightskip`), `\@totalleftmargin`, `\baselineskip` |
| list labels | LaTeX's `\@item` (beamer's items end there too) | `label` |
| formulas | `post_mlist_to_hlist_filter` | `math` (characters only), `mathc` (built: fractions, roots, stacked scripts), `mathd` (displayed) |
| TikZ/pgf pictures | `\pgfsys@beginpicture`/`\pgfsys@endpicture` | `picture` |
| beamer's parts | `\addtobeamertemplate` on frametitle, headline, footline, sidebars, navigation symbols, backgrounds; the title page's `\inserttitle` & co | `title`, `header`, `footer`, … , `doctitle`, `subtitle`, `author`, `institute`, `date` |
| frames and overlays | `\frame` counted; `pre_shipout_filter` | a point with the frame's count, beamer's slide number and frame-break page |
| notes | beamer's `\beamer@framenotesend`: the notes typeset in a box, their text extracted | a point with the text |

**In Rust.** `retex-svg` interprets the PDF's content streams (as for the
SVG output) and tells `retex-odf` about text runs, marks, images and
annotations through a `Hooks` trait; it can draw a marked sequence as a
group of its own, whose box it reports. `retex-odf` builds the tree of
marks of each page and lays it out:

- **Paragraphs** become text frames in the box TeX set them in (its left
  edge and width from the marks' positions), with TeX's line breaks
  (`text:line-break`), its baselines (fixed line heights; the first
  baseline placed from the font's descent), alignment and indentation.
  The paragraphs set in one vertical list (the frame's body, a column, a
  block's body or a table cell: the support code numbers them at
  shipout, `/V`) share a frame, unless other text lies between them.
- **Lists**: paragraphs inside a list margin are list items, nested by
  the margins of the items on the page (LaTeX's `\@listdepth` is off by
  one at the paragraphs that a list's start or end breaks). The label
  gives the list style: a number format (`1.`, `a)`, `(iv)`, `[1]`), a
  bullet character in the label's font and colour, or, for labels that
  are pictures (beamer's balls), an image bullet.
- **Text** keeps its fonts: the font files are found by PostScript name
  and embedded in the package. Formulas whose fonts can be embedded stay
  text (with raised and lowered scripts); the others (beamer's Type 1
  Computer Modern mathematics) become SVG pictures of their own, as do
  built and displayed formulas and TikZ pictures, with their text as the
  picture's title. A pass over the pages first finds which formulas
  those are, so that a formula is all text or all picture.
- **Images** (`\includegraphics` of PNG and JPEG) become pictures from
  their files; included PDF pages (forms with `/PTEX.PageNumber` or
  `/PTEX.InfoDict`, which `retex-svg` reports as a marked sequence
  `Included`) become SVG pictures of their own, with their text; everything else that is drawn (backgrounds, rules, the
  theme's head and foot lines) is one SVG picture per slide, under the
  rest. Navigation symbols are left out.
- **Titles**: frame titles and the title page's title are `title`
  placeholders, the subtitle a `subtitle` placeholder.
- **Overlays**: the pages of a beamer frame make one slide. Their
  elements (pictures, paragraphs) are matched by what they look like
  and where; what is on some pages only appears or disappears on a click
  (`ooo-entrance-appear`, `ooo-exit-disappear`), by paragraph inside a
  text frame when its paragraphs differ. beamer hides covered material
  by moving it off the page: what is off the page is left out.
- **Links** (`\href`, `\hyperlink`) become `text:a` on the text in the
  link's box (runs are cut at the box's edges); links to pages go to
  their slides.
- **Notes** (`\note`) go to the slide's notes page.
- **Transitions** (`\transdissolve`, `\transwipe`, …, from the pages'
  `/Trans`) become slide transitions, `\transduration` (`/Dur`) a timed
  advance.
- **Movies and sounds** (`multimedia`'s `\movie`, `\sound`, and links
  that launch a media file) become media players (`draw:plugin`) where
  the PDF has them, the file embedded in the package (`Media/`).

LibreOffice exports such a presentation to PPTX with the animations by
paragraph, the notes, the links and the embedded video.

## Limits and next steps

- Text is laid out by LibreOffice: words are spaced by its rules, not
  TeX's (lines keep TeX's breaks, so they stay put, but justified lines
  are not stretched the same way).
- Inline formulas that are pictures sit over the text, after a tab stop
  that keeps the text after them in place; Impress cannot put a picture
  in a line of text.
- Formulas could become LibreOffice Math objects (MathML, e.g. from
  `luamml`); themes could become master pages (what is the same on all
  slides); `media9`'s RichMedia annotations are not converted yet.
- Text that is not in paragraphs (TikZ node text, `\hbox`es) is kept in
  pictures or in frames of one line each.
