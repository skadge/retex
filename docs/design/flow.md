# The Flow document model

Status: design, version 0.1. The model exists in part in
`crates/retex-flow`. This document describes the complete
model, marks what does not exist yet, and sets out the steps from one to
the other. Once these steps are done, the marks and the part *Migration*
are to be removed, and the rest is the specification of the model.

The types of the model are in the crate `retex-flow`, which has no
dependency on a file format. The analysis and the writers are in
`retex-odf`. Entries are marked as follows.

| Mark | Meaning |
|---|---|
| present | in the crate today, with this meaning |
| changed | in the crate today in another form |
| new | not in the crate |

The words *must*, *should* and *may* state requirements on the code that
builds a `Flow` (the builder) and on the code that reads one (the
writers).

## Purpose

A `Flow` is a text document (an article, a report, a book) as a tree of
headings, paragraphs, lists, tables and groups, with the formatting that
TeX gave them. It is what the analysis of a PDF file and its structure
marks (`docs/design/odf.md`, *How*) produces, and what the writers of
ODT, DOCX, HTML and Markdown read. An EPUB writer is planned
(*EPUB* below).

Presentations have a model of their own, `slides::Deck`
(`docs/design/ooxml.md`, *The slide model*), because their elements have
positions on a page. They are outside the scope of this document.

### Present state

The analysis (`build.rs`) writes an ODT document as XML text. For ODT
output, `restyle.rs` parses this text again and edits it. For the other
formats, `flow::read` parses it into a `Flow`. This has four
consequences.

- What a `Flow` can hold is limited by what ODF can express, or by what
  can be hidden in it. The master page that a paragraph starts, for
  instance, travels as a bookmark named `retex-page:N:Master:12`.
- The intermediate document is a variant of the ODT output, built with
  other settings (`build_doc` with `numbered` false): it has no index
  elements, and the labels of chapters are text.
- Facts that the analysis knew are lost and worked out again by each
  writer (*What the writers recompute* below).
- `build.rs` mixes the analysis with the writing of XML, and neither can be
  tested alone.

### What the present model lacks

The ODT output has the following information, and a `Flow` does not.

| Information | In the ODT output |
|---|---|
| Font, colour and relative size of list labels | text properties of the list level |
| Tables of contents, lists of figures and tables, as units | index elements with their title and entry templates |
| Words and number of a chapter's label, apart from the title | outline numbering |
| Which part of a heading a running head shows (number, label, title) | `text:display` of the chapter field |
| Vertical alignment of a cell | `style:vertical-align` |
| Width of a table, space above and below it | table properties |
| Text style of the numbers of footnotes | `Footnote Symbol` |
| Kind of a font that is not embedded (serif, sans serif, fixed pitch) | font face declaration |

Other information is lost before the ODT document is written, so that no
output has it. The first three rows were checked on a test document.

| Information | Effect |
|---|---|
| Numbers of list items after a jump | after `\setcounter{enumi}{6}` an item that TeX numbers 7 is numbered 3 |
| Alternative text of images (`alt=` of `\includegraphics`) | HTML has `alt=""` |
| Author and title of the PDF's metadata (`pdfauthor`, `pdftitle`) | no output names the authors in its metadata; without `\maketitle` only HTML has the title |
| Whether a picture is a formula, a drawing or an image | all are pictures |
| Structure of matrices and aligned formulas | HTML has pictures of them |
| Language of a part of the text | only the document's language is known |
| Pages of the PDF, by number | no list of pages can be written |

### What the writers recompute

| Fact | Where it is worked out |
|---|---|
| Role of a paragraph (body, quotation, equation, list item) | `restyle.rs` on XML; `docx.rs` on `Flow`, with the same function; `html.rs` with its own |
| Heading of the abstract (a centred paragraph before it) | `restyle.rs`, `docx.rs` |
| Extent of a float | `html.rs`, from the chain of paragraphs kept with the next |
| Extent of a box and of its title | `html.rs`, from equal rules and a change of background |
| Extent and kind of a table of contents | `build.rs`, `docx.rs`, `html.rs` |
| Lines of the title that are paragraphs of their own | `Flow::joined_blocks` |
| Headings that the support code did not mark | `html.rs` only, so that DOCX and Markdown do not have them |

## Principles

1. **One analysis.** The builder decides what each part of the document
   is. A writer must not derive the role or the extent of a part from its
   formatting.
2. **Role and formatting are separate.** The role says what a part is and
   the style says how TeX set it. A writer may ignore the styles
   (Markdown does) and must still give a complete document.
3. **Names of the model are not names of a format.** Roles, alignments
   and number formats are enumerations. The names `First_20_line_20_indent`
   and `BodyTextFirstIndent` belong to the ODT and DOCX writers.
4. **Printed values are kept.** Where a number is generated by the target
   format (of a caption, a page, a chapter, a list item), the `Flow`
   holds the rule and the value that TeX printed. A writer that cannot
   generate the number shows the value.
5. **Unknown groups are transparent.** A writer that has no equivalent
   for a kind of group must write its blocks as if the group were absent.
   A new kind of group then needs no change in the existing writers.
6. **Losses are explicit.** Where the builder cannot represent what the
   PDF holds, it adds a warning or keeps the part as a picture.

## Conventions

**Lengths** are in PostScript points (1/72 inch), as in the PDF, and
finite. The builder must round them to a thousandth of a point. The ODT
document has this precision today, and the styles of two paragraphs are
compared after rounding.

**Colours** are RGB, eight bits a component. Text is black where TeX set
no colour.

**Sides** are in the order top, bottom, left, right.

**Text** is Unicode in logical order. It must not contain characters that
XML 1.0 forbids. The hyphens of TeX's hyphenations are removed. Spaces at
the ends of TeX's lines are ordinary spaces.

**Styles and resources** are referred to by index or by name in the
tables of the `Flow`. Text and paragraph styles are numbered in the order
of their first use, and equal styles are one entry.

**Names** of anchors are the keys of LaTeX's labels and of hyperref's
destinations. They are any text. A writer whose format restricts
identifiers maps them, and must map the links in the same way.

**Determinism.** The same PDF, fonts and options must give an equal
`Flow`. No part of a `Flow` may depend on the order of a hash table, the
date or the machine.

## The document

```rust
pub struct Flow {
    pub metadata: Metadata,
    pub page: Page,
    pub blocks: Vec<Block>,
    pub masters: Vec<Master>,
    pub notes: NoteNumbers,
    pub text_styles: Vec<TextStyle>,
    pub para_styles: Vec<ParaStyle>,
    pub list_styles: Vec<ListStyle>,
    pub fonts: Vec<Font>,
    pub resources: BTreeMap<String, Resource>,
    pub warnings: Vec<String>,
}
```

| Field | Mark | Remarks |
|---|---|---|
| `metadata` | changed | `title` and `lang` today |
| `page` | changed | seven separate fields today |
| `blocks`, `masters`, `text_styles`, `para_styles`, `fonts`, `warnings` | present | |
| `notes` | changed | `note_suffix` today |
| `list_styles` | new | each list has a copy of its levels today |
| `resources` | changed | `files`, a `HashMap` of pairs |

### Metadata

| Field | Type | Mark | Source |
|---|---|---|---|
| `title` | text, optional | present | paragraphs of role `Title`, otherwise the PDF's metadata |
| `authors` | list of texts | new | the PDF's metadata |
| `date` | ISO 8601 date, optional | new | the PDF's metadata, if the document states it |
| `language` | BCP 47 tag, optional | present (`lang`) | `\languagename` on the first page |
| `subject`, `keywords` | text, list of texts | new | the PDF's metadata |
| `identifier` | text, optional | new | the PDF's metadata (a DOI or an ISBN), or an option |

The metadata of the PDF are its XMP packet or, without one, its document
information dictionary. The paragraphs of role `Author` must not be used
as author names, since they also hold affiliations, addresses and
footnote marks. A document whose PDF has no author has an empty list and,
for the formats that show authors, a warning.

### Page

| Field | Mark | Meaning |
|---|---|---|
| `width`, `height` | present | the size of the first page |
| `text_left`, `text_width` | present | LaTeX's text block |
| `margin_top`, `margin_bottom` | present | from the page's edges to the text |
| `mirrored` | present | even pages have the margins of odd pages, mirrored |

HTML uses `text_width` as the greatest width of the text. Markdown uses
none of these fields, and EPUB would use none.

## Blocks

```rust
pub enum Block {
    Para(Para),
    Heading(Heading),
    List(List),
    Table(Table),
    Group(Group),
}
```

Blocks are in reading order, which is the order of TeX's output
(`docs/design/odf.md`, *Text documents*). `Para`, `Heading`, `List` and
`Table` are present. `Group` generalises the present `Columns`.

### Paragraphs

```rust
pub struct Para {
    pub role: Role,
    pub style: ParaId,
    pub start: Option<PageStart>,
    pub content: Vec<Inline>,
}
```

The role is `new` as an enumeration. Today the style holds an ODF style
name (`parent`), and most roles are derived by `restyle::role`.

| Role | Given to |
|---|---|
| `Body` | text, with or without a first-line indent |
| `Title`, `Subtitle`, `Author`, `Date` | the parts of `\maketitle` |
| `AbstractHeading`, `Abstract` | the abstract |
| `Quotation` | a paragraph with margins on both sides |
| `Equation` | a displayed formula, with its number if it has one |
| `Caption(sequence)` | a caption, with the sequence that numbers it (`Figure`, `Table`, a type of the document's own) or none |
| `Code` | a verbatim line |
| `ContentsEntry(level)` | a line of a table of contents or a list of floats |
| `Note` | a paragraph of a footnote |
| `Head`, `Foot` | a paragraph of a running head or foot |

A paragraph in a list or in a cell has the role it would have elsewhere,
usually `Body`. Its place in the tree says the rest, and a writer that has
styles for list items or cells chooses them from the place. The first-line
indent is a matter of the style.

The title is one paragraph. Its lines are separated by `Break`. Today
`Flow::joined_blocks` joins them after the fact.

`PageStart` says that TeX started a page with this paragraph.

| Field | Mark | Meaning |
|---|---|---|
| `right` | changed (`right_page` of the style) | the page is a right-hand one |
| `master` | changed (`Field::PageStart`) | the master page, where it is not the one that follows |
| `number` | changed (`Field::PageStart`) | the page number, where TeX's numbers restart |

A `PageStart` with no field set is a forced break (`page_break` of the
style today). Page starts are taken out of the paragraph styles because
two paragraphs that differ only by a page break have the same style, and
because formats without pages ignore them.

### Headings

```rust
pub struct Heading {
    pub level: u8,
    pub label: Option<HeadingLabel>,
    pub style: ParaId,
    pub start: Option<PageStart>,
    pub content: Vec<Inline>,
}

pub struct HeadingLabel {
    pub words: String,          // "Chapter", or empty
    pub number: String,         // "1", "2.3", "A"
    pub content: Vec<Inline>,   // as TeX printed it, with what separates it
}
```

Levels are from 1 to 10. Level 1 is the highest level in use in the
document, and there are no gaps between the levels in use, whatever
LaTeX's levels are.

The label is `new`. Today the number is part of the text of the heading.
The label's `content` followed by the heading's `content` is the line that
TeX printed. Its separator (a space, a tab, a line break) is the last
element of the label. A writer has three uses for it: the ODT writer shows
the chapters' labels by outline numbering, navigation lists may show the
number apart, and running heads refer to the number, the label or the
title.

A heading that the support code did not mark and that a table of contents
links to is a heading of the `Flow`. The recovery now in `html.rs`
(`recover_headings`) becomes a step of the builder.

### Lists

```rust
pub struct List {
    pub style: ListId,
    pub depth: u8,              // 1 for a list that is in no other
    pub items: Vec<Item>,
}

pub struct Item {
    pub value: Option<u32>,
    pub blocks: Vec<Block>,
}
```

| Part | Mark | Meaning |
|---|---|---|
| `items` | present | their blocks, nested lists included |
| `style`, `depth` | changed | an entry of `list_styles` and the level in it |
| `value` | new | the number TeX printed, where it is not the previous item's plus one |

A `ListStyle` is a list of levels. Each has a label, the text style of the
label and its place.

| Part of a level | Mark | Meaning |
|---|---|---|
| `label` | present | `Number { format, prefix, suffix, start }`, `Bullet(text)` or `Image(resource, width, height)` |
| `before`, `width` | present (`Indent`) | the space before the label, and the width it takes |
| `family`, `color`, `scale` | new | the label's font, its colour and its size relative to the text |

The number formats are arabic, lower and upper case roman, lower and upper
case letters. An item of a `description` list is a paragraph with a
hanging indent, not an item of a `List`, as today. An item with a label of
its own in a numbered list (`\item[x]`) starts a new list with the label
`Bullet("x")`, also as today, and the next numbered item starts another.

### Tables

```rust
pub struct Table {
    pub purpose: Purpose,           // Data or Layout
    pub columns: Vec<f64>,
    pub position: Position,         // Centred, or Left(margin)
    pub above: f64,
    pub below: f64,
    pub keep: bool,
    pub header_rows: usize,
    pub rows: Vec<Row>,
}

pub struct Row { pub height: Option<f64>, pub cells: Vec<Cell> }

pub struct Cell {
    pub columns: usize,
    pub rows: usize,
    pub rules: [Rule; 4],           // None, Single(width) or Double
    pub background: Option<Color>,
    pub padding: (f64, f64),
    pub align: VerticalAlign,       // Top or Middle
    pub blocks: Vec<Block>,
}
```

| Part | Mark | Remarks |
|---|---|---|
| `columns`, `position`, `keep`, `header_rows`, `rows`, `height` | present | under other names |
| `purpose` | new | `Layout` for boxes side by side (minipages, subfigures), which TeX did not set as a table |
| `above`, `below`, `align` | new | see *What the present model lacks* |
| `rules` | changed | two arrays today (`rules`, `rule_widths`) |

The width of a table is the sum of its columns. A cell covered by a cell
that spans columns or rows is not in `rows`. An empty cell is present,
with no blocks. For each row, the columns of its cells and those covered
from the rows above must add up to the number of columns. `header_rows`
are the first rows, which a paginated format repeats on each page.

A `Layout` table must not be announced as a table by formats that have
means to say so (`role="presentation"` in HTML and EPUB).

### Groups

```rust
pub struct Group { pub kind: GroupKind, pub blocks: Vec<Block> }
```

| Kind | Mark | Holds |
|---|---|---|
| `Columns { count, gap }` | present (`Block::Columns`) | text in columns |
| `Float { kind }` | new | the parts of a `figure`, `table` or other float, its captions included |
| `Box(Frame)` | changed | the text of a framed box, with a `BoxTitle` first if it has a title |
| `BoxTitle` | new | the title's paragraphs, in a `Box` only |
| `Contents { kind }` | new | a table of contents, a list of figures or a list of tables, its heading first if it has one |
| `Abstract`, `Quotation`, `Code` | new | consecutive paragraphs of these roles |

Groups may be nested, with two exceptions. `Columns` are not in one
another, and a `Contents` contains only its heading and its entries. The
heading of a `Contents` is a `Heading`, which the outline of the document
must leave out where the format generates the contents.

The `Frame` of a box has the space between the box and the text around it,
the thickness of the rules, the padding of the text and of the title, and
the colours of the rules, the interior and the title's background. The
margins of the paragraphs in a box are relative to the text area of the
box. Today each paragraph of a box has a copy of the frame in its style,
and its margins include those of the box.

## Inlines

```rust
pub enum Inline {
    Text(String, TextId),
    Link(Target, Vec<Inline>),
    Picture(Picture),
    Formula(Formula),
    Note(Note),
    Anchor(String),
    Page(String),
    Field(Field, Vec<Inline>),
    Tab,
    Break,
}
```

| Element | Mark | Meaning |
|---|---|---|
| `Text` | present | a run in one style; two consecutive runs have different styles |
| `Link` | changed | `Target` is `Uri(text)` or `Anchor(name)`; a text with `#` today |
| `Picture` | present | see below |
| `Formula` | present | a formula whose structure is known, see below |
| `Note` | present | a footnote, at the place of its mark |
| `Anchor` | present | a place that links go to |
| `Page` | new | a page of the PDF starts here; its printed number |
| `Field` | present | a generated text and its printed value |
| `Tab` | present | to the next tab stop of the paragraph's style |
| `Break` | present | the end of a line that the document asked for, in a title or a cell |

Links are not nested. The content of a note has no notes.

### Pictures

| Field | Mark | Meaning |
|---|---|---|
| `resource` | present (`file`) | an entry of `resources` |
| `width`, `height` | present | the size on the page |
| `above` | present | how far the top is above the baseline |
| `kind` | new | `Image`, `Drawing`, `Formula { display }` or `Rule` |
| `alt` | present | the alternative text |

For a formula the alternative text is today the text of its glyphs in the
order of the page (`a +bc` for $a+\frac{b}{c}$). The builder should prefer
the alternative text that the document gives (`alt=` of `\includegraphics`,
`/Alt` of a tagged PDF), then a text made from the structure of a formula,
and use the text of the glyphs last. A `Rule` is decoration and has an
empty alternative text. An `Image` or `Drawing` without a text has none,
which differs from an empty one, so that a writer can report it.

### Formulas in a line

| Field | Mark | Meaning |
|---|---|---|
| `math` | present | the structure of the formula (*Formulas*) |
| `block` | present | whether TeX set it on a line of its own |
| `size` | present | the size of its text |
| `color` | present | its colour, if it is in one that is not black |
| `shown` | present | the formula as TeX set it: text in its styles, or a picture |

A writer that does not use the structure writes `shown`
(`Flow::with_shown_formulas` puts it in the place of each formula). A
formula without a known structure is no `Formula`: its characters are in
the line as `Text`, or it is a `Picture` of kind `Formula`.

### Notes

| Field | Mark | Meaning |
|---|---|---|
| `label` | present | the mark as TeX printed it |
| `automatic` | new | whether the label is the number that counting the notes gives |
| `blocks` | present | the text, without the label |

`NoteNumbers` of the document has the text style of the numbers in the
notes (`new`) and what follows them (`present`, `note_suffix`).

### Fields

| Field | Mark | Value |
|---|---|---|
| `Sequence { name, format }` | present (`Seq`) | the next number of the captions of a type |
| `PageNumber` | present (`Page`) | the number of the page |
| `Chapter { level, part }` | changed | of the heading in effect on the page, the title, the number or the label (`part` is new) |

`PageNumber` and `Chapter` occur only in the heads and feet of master
pages. `PageStart` is no longer a field.

## Styles

Styles hold the formatting that TeX gave, in full. A style does not
inherit from another.

### Text styles

| Field | Mark | Meaning |
|---|---|---|
| `family` | present | an entry of `fonts` |
| `size`, `color` | present | |
| `bold`, `italic` | present | |
| `small_caps`, `underline` | present | |
| `case` | present | upper or lower case, in heads and feet |
| `raise` | present | the raise as a fraction of the size, rounded to a hundredth |
| `border` | present | the frame of `\fbox` |
| `language` | new | where it is not the document's |

Whether a text is typewriter text is a property of its font (`fixed`,
below). Today `TextStyle::mono`, `restyle::mono` and `styles.rs` each
search the name of the font for a list of words, and the three lists
differ.

### Paragraph styles

| Field | Mark | Meaning |
|---|---|---|
| `align` | present | start, centre, end or justified |
| `margin_top`, `margin_left`, `margin_right`, `indent` | present | |
| `line` | changed | none, `Exactly(v)` or `AtLeast(v)`, the distance of the baselines |
| `keep` | present | kept on the page of the next paragraph |
| `tabs` | present | stops with their kind, position and leader |
| `drop` | changed | the lines, characters and distance of a drop cap, in one structure |

The role, the page break, the right-hand page and the frame leave the
style, as described above.

### Styles of roles

The named styles of an ODT or DOCX document (`Text body`, `Heading 1`) are
not part of the model. They follow from it, by giving each role the
formatting that most of its paragraphs have. `restyle.rs` computes this for
ODT and `wordstyles.rs` for DOCX. One function of the model replaces both,

```rust
pub fn role_styles(flow: &Flow) -> RoleStyles
```

and each writer maps the result to the names and the inheritance of its
format. HTML and EPUB may use it later to shorten their style sheets.

## Pages and running heads

A `Master` is a group of pages with the same head and foot. All its fields
are present: `name`, `next`, `right`, the number `format`, the margins, and
the `header` and `footer` with their variants for left-hand pages. The
first master is that of the ordinary pages.

Formats without pages ignore the masters, `PageStart` and the fields of
heads and feet. The `Page` elements remain useful to them: EPUB has a list
of the pages of the printed document.

## Fonts and resources

| Field of a font | Mark | Meaning |
|---|---|---|
| `family`, `bold`, `italic` | present | |
| `resource` | changed | none for a font that is not embedded, which is absent from the list today |
| `generic` | new | serif or sans serif |
| `fixed` | new | whether the pitch is fixed |

A `Resource` has a media type and data. Its name is a relative path of ASCII
letters, digits, `-`, `_`, `.` and `/`, unique without regard to case. No
part of the path ends with a period. Such a name is valid in ZIP packages,
on the file systems retex supports and in EPUB containers. Resources are
PNG, JPEG or SVG pictures and OpenType fonts. A writer that needs another
form (PNG for Markdown, WOFF for HTML) derives it.

## Validity

A function `Flow::check` (`new`) must report every violation of the rules
of this document that can be decided from the `Flow` alone:

- indices of styles and names of resources that do not exist;
- anchors that occur twice, and links to anchors that do not exist;
- levels of headings outside 1 to 10, or with gaps;
- rows of tables whose cells do not add up to the columns;
- notes in notes, links in links, `Columns` in `Columns`;
- lengths that are not finite, sizes that are negative;
- characters that XML 1.0 forbids.

The tests and the fuzz targets call it on each `Flow` they build. A
damaged PDF may give an incomplete `Flow`, which must still be valid. The
writers may rely on validity, but must not panic without it.

## JSON form

A `Flow` can be written as JSON (new). The form is internal. It serves the
tests, which compare two models, and no option of retex writes it. It is
defined by a schema from the beginning, so that it can be made public
later without a change of form.

The schema is `crates/retex-flow/schema/flow-0.1.schema.json` (JSON Schema,
draft 2020-12), with a document that conforms to it in
`flow-0.1.example.json`. Where this document and the schema differ, one of
them has an error, and the change that corrects it must name both.

- **Version.** The member `flow` holds the version of the schema, for
  example `"0.1"`. A version is a major and a minor number.
- **Names.** Members have the names of the fields in this document, in
  lower case with underscores. A value with several forms is an object
  whose `type` names the form.
- **Absence.** An optional field without a value is left out. `null` does
  not occur.
- **Resources** are given by media type, size and SHA-256 digest, without
  their data.
- **Strictness.** The schema refuses members it does not define. The rules
  of *Validity* that relate several parts (indices, anchors, columns of
  tables) are not in the schema.

The version changes as follows.

| Change | Before 1.0 | From 1.0 |
|---|---|---|
| a new optional field, a new kind of group | minor number | minor number |
| a field removed, renamed or made required, a new meaning, a new form of another value | minor number | major number |

A new version is a new pair of files. The schema of a version that is in a
release of retex must not be edited. From 1.0, a reader must refuse a
document of another major version. It must accept a later minor version of
its own major version, ignore the fields it does not know, and treat
unknown groups as transparent. Version 1.0 is reached when the form is
made public.

## Formulas

Ordinary formulas are present. Matrices and alignments (`Table` below) and
the classic mathematical fonts other than Computer Modern, Latin Modern and
the AMS fonts are new. A formula is recorded as TeX's math list, after
the expansion of macros and before TeX turns the list into boxes. The
document's own macros and those of packages need no particular treatment
then, which a converter of LaTeX source would have to give them.

### Route

1. The support code reads each math list in
   `pre_mlist_to_hlist_filter` and transcribes it, without interpreting
   it, into the mark of the formula (`retex-math.lua`; the notation is
   documented in `math/transcript.rs`). Characters are written as their
   font and code. The marks themselves (`math`, `mathc`, `mathd`) are made in
   `post_mlist_to_hlist_filter`, as today.
2. The builder parses the transcription into the tree below. It maps
   characters of classic fonts to Unicode with tables of its own
   (`math/encodings.rs`). They were compared with the 281 symbols that
   LaTeX and `amssymb` define by a code and that `unicode-math` names.
3. The writers convert the tree. HTML and EPUB make Presentation MathML.
   Browsers set it with a mathematical font of their own, so that a
   formula does not look exactly as in the PDF. In exchange it can be read
   by assistive technology, searched, copied and scaled with the text. For
   these two formats the structure of the formula has priority over its
   appearance, and there is no option for pictures. One difference was
   observed: Chromium with Latin Modern Math does not stretch the bar of
   `\overline{ab}` over both letters, and Firefox does.
   The sizes given by `\bigl` and its variants are not recorded, so that
   these delimiters have the size of the text.
   The same tree can later give the formulas of DOCX (`m:oMath`) and the
   formula objects of ODT.

The interpretation is thus in Rust, where it can be tested on
transcriptions without a TeX run, and the support code stays small.

The converter is written from the LuaTeX manual and the MathML
specification, under the rules of `CONTRIBUTING.md` on provenance. The
`luamml` package of TeX Live makes MathML by a similar route for
documents that load `unicode-math` and are tagged. Its output, stored in
the PDF, can be compared with that of retex. Its code is not consulted.

### Tree

| Node | Content |
|---|---|
| `Row` | nodes in sequence |
| `Atom { class, text, variant }` | a symbol, a number or a name. `class` is `Identifier`, `Number`, `Symbol`, `Binary`, `Relation`, `Operator`, `Opening`, `Closing` or `Punctuation`, from TeX's class of the noad; `variant` is the alphabet (bold, script, blackboard and others) |
| `Script { base, sub, sup, limits }` | sub- and superscripts, beside the base or above and below it |
| `Fraction { num, denom, rule }` | `rule` tells whether there is one; binomials have none |
| `Root { radicand, degree }` | |
| `Accent { base, mark, below }` | |
| `Fence { open, close, content }` | delimiters that TeX sized |
| `Text(text)` | the text of `\text` or of a box, without its styles |
| `Table { rows, columns }` | (new) a matrix, `cases`, an alignment |
| `Space(width)` | in ems |

Consecutive digits form one number, and letters set as a word (operator
names) form one identifier.

### Cases that need care

These were observed in the math lists of small documents.

- `\text` and `\operatorname` give a `choice` noad with a version for each
  of TeX's four styles. The binomial of amsmath and the degree of a root
  have also been typeset four times when the formula is complete. The
  style in effect decides which version belongs to the formula. The others
  must not be recorded, nor the formulas they contain.
- A matrix reaches the outer formula as a finished box
  (`sub_box`), and its cells were formulas of their own. The boxes of rows
  and cells must be recognised and the transcriptions of the cells joined.
- amsmath typesets displayed alignments twice, the first time to measure
  them. The numbers of equations are part of the line, not of the formula.
- Some symbols are composed of several characters (`\not=`, long arrows).
  They need a table of the known compositions.

### Incomplete structures

A formula that contains anything the converter does not know, or a
character without a known Unicode value, has no `math`. A partial tree
must not be recorded. The builder also compares the letters and digits of
the tree with those that the formula draws in the PDF. If they differ, the
tree is discarded. Other symbols are not compared, because delimiters and
roots are drawn in pieces and the PDF gives some symbols a wrong text. The
formula is then text or a picture, as without a structure. A warning with
the number of these formulas is new.

Diagrams (`tikz-cd`, `xy`) are not formulas in this sense and remain
pictures.

## The writers

| Part of the model | ODT | DOCX | HTML | Markdown | EPUB (planned) |
|---|---|---|---|---|---|
| Heading | `text:h` | `Heading N` | `h2` to `h6` | `#` | `h1` to `h6` |
| Heading's label | outline numbering for chapters, otherwise text | text | text | text | text |
| List | list style | numbering definition | `ol`, `ul` | list | `ol`, `ul` |
| Item's value | `text:start-value` | restarted numbering | `value` | the number | `value` |
| Data table | table | table | `table` | pipe table | `table` |
| Layout table | table without borders | as ODT | `role="presentation"` | blocks in sequence | as HTML |
| `Columns` | section | section | CSS columns | transparent | transparent |
| `Float` | paragraphs kept together | as ODT | `figure` | transparent | `figure` |
| `Box` | paragraph borders | paragraph borders | `div` | transparent | `aside` or `div` |
| `Contents` | index | field | `nav` | transparent | navigation document |
| `Note` | `text:note` | footnote | end of page, links both ways | `[^n]` | end of file, links both ways |
| Formula | picture | picture | MathML, SVG without a structure | PNG | as HTML |
| `Field` | field | field | value | value | value |
| `PageStart`, masters | page styles | sections | none | none | none |
| `Page` | none | none | none | none | page list |
| Styles | role styles and deviations | as ODT | CSS | emphasis only | CSS, reduced |

The table gives the intended state. The rows on item values, layout
tables and pages have no counterpart today, for lack of the data.

## EPUB

The target is EPUB 3.3, a W3C Recommendation. Version 3.4 is a Candidate
Recommendation Draft as of December 2026. An EPUB publication is a ZIP
container of XHTML documents, style sheets, fonts and pictures, with a
package document that lists them and gives their reading order.

### Consequences for the model

Most of the additions above serve several writers. EPUB depends on these.

| Requirement of EPUB | Part of the model |
|---|---|
| `dc:title`, `dc:language` and `dc:identifier` are required | `Metadata` |
| exactly one navigation document with a table of contents | headings and their labels, also those now recovered in `html.rs` only |
| optional list of pages, whose links point into the content | `Page` |
| text that the reading system lays out | roles and groups, without page geometry |
| accessibility metadata, alternative texts | `alt`, the `kind` of a picture, the `purpose` of a table |
| MathML restricted to Presentation MathML | `math`, from which the writer makes it |

An EPUB reader chooses the size of the page and the text, and the user
often chooses the font. The writer therefore depends on roles where the
HTML writer can still rely on TeX's measured lengths. This is the main
argument for principle 1.

### The package

| File | Content |
|---|---|
| `mimetype` | `application/epub+zip`, first in the archive and not compressed |
| `META-INF/container.xml` | the path of the package document |
| `EPUB/package.opf` | metadata, manifest, spine |
| `EPUB/nav.xhtml` | contents, list of pages |
| `EPUB/text/*.xhtml` | the document, one file per chapter |
| `EPUB/style.css`, `EPUB/fonts/`, `EPUB/images/` | resources |

`zip.rs` already writes an archive with a stored first entry and without
timestamps, for ODF.

**Metadata.** Besides the three required elements, the package has
exactly one `dcterms:modified` in UTC. It is the date of the build, which
`SOURCE_DATE_EPOCH` fixes, so that a build can be reproduced. A document
without an identifier receives a UUID computed from its title, its authors
and its job name (RFC 9562, version 5). It is then the same for successive
builds of a document. A document without a title takes the name of the job,
and one without a known language the tag `und`. Both cases give a warning.

**Files.** The document is divided at the headings where
`--html-split=chapter` divides it. The function `split` of `html.rs` works
on blocks and can be shared. Links between files are resolved in the same
way as for HTML.

**Navigation.** The contents are generated from the headings. A
`Contents` group of the document is left out of the text, or kept with its
page numbers removed, depending on an option. A document without headings has
one entry, its title, since the list may not be empty.

**Notes** are at the end of the file that refers to them, in an `aside`
with `epub:type="footnote"` and `role="doc-footnote"`. The marks have
`epub:type="noteref"` and `role="doc-noteref"`. Reading systems that know
these types show the note in place, and in others the links work.

**Style sheet.** EPUB forbids the properties `direction` and
`unicode-bidi`, and warns against fixed and absolute positions. The writer
keeps alignment, relative sizes, margins relative to the size of the text,
the borders of tables and boxes, and the colours. It leaves out the
distances of the baselines, the width of the text block, and columns.

**Fonts** are optional. WOFF, TrueType and OpenType fonts are core media
types, and `webfont.rs` writes subsets as WOFF. The text remains readable
in the reader's font.

**Pictures.** PNG, JPEG and SVG are core media types. Files with SVG or
MathML in the text have the manifest properties `svg` and `mathml`.
Scripts and remote resources are not used.

**Accessibility.** EPUB Accessibility 1.1 requires the properties
`accessMode`, `accessibilityFeature` and `accessibilityHazard` of
schema.org. The writer can derive the first two from the `Flow`. It must
not claim alternative texts where a picture lacks one, nor state
conformance to WCAG, which needs an assessment by a person.

### Sharing with the HTML writer

EPUB content must follow the XML syntax of HTML. The HTML writer produces
elements such as `<br>` and `<hr>` without an end, and documents rather
than fragments. It is to be divided into the conversion of blocks to
markup (with the syntax as a parameter), the page around them, and the
style sheet. The first part is common to both formats. The other two are
specific to each.

The output is checked with EPUBCheck, the conformance checker of the
W3C, on the documents of `tests/odt/`. As for the validation of
DOCX, the check is a development tool, and the tests do not require it.

## Migration

The analysis does not change during these steps. Each step is a branch
that leaves all outputs as they are, byte for byte. The exceptions are
named. Corrections that the new model allows come after the step that
makes them possible, each in a commit of its own with a test.

1. **Typed styles.** `styles.rs`, `para.rs` and `running.rs` pass the
   formatting of text, paragraphs, cells, list levels and boxes as
   structures. The conversion to XML moves to one place, the style table
   of the ODT.
2. **The model of this document** in `retex-flow`. `flow::read` fills it as
   far as the ODT document allows, the new fields stay empty, and the
   writers use the new types. `Flow::check` and the JSON form are added, and
   the tests validate each JSON document they write against the schema.
3. **Direct construction.** The analysis produces blocks and inlines
   instead of XML in `Chunk::xml`, and `flow::build` returns a `Flow`. The
   old route remains, and a test compares the JSON forms of the two on
   `tests/odt/` (60 documents), `samples/` and the cached corpus.
4. **Switch.** DOCX, HTML and Markdown use `flow::build`. `flow::read` and
   the bookmarks of page starts are deleted.
5. **ODT as a writer.** `build.rs` is divided into the analysis and
   `odt/write.rs`, which writes the ODT from a `Flow`. `role_styles`
   replaces the editing of XML in `restyle.rs`.
6. **Roles and groups** are determined by the builder, one kind at a time,
   and the code that each writer has for it is deleted. The recovery of
   headings moves here, which changes DOCX and Markdown for documents
   whose headings are not marked.
7. **Data that no output has today**: values of items, alternative texts,
   metadata, kinds of pictures.
8. **Formulas**, in stages that can each be merged: the transcription and
   the tree for ordinary formulas with OpenType and Computer Modern fonts
   (present, handed over through an attribute in the ODT XML that step 4
   removes); matrices and alignments; the other classic mathematical fonts. The
   HTML writer is the first to use them.
9. **EPUB**, after the division of `html.rs`.

Steps 1 to 5 remove the parsing of XML from the route of every format.
Steps 6 and 7 are independent of each other, and EPUB needs both. The
transcription and the tree of step 8 depend on no other step and can be
developed beside them. EPUB can be written before step 8 is complete, with
pictures for the formulas that have no structure.

### Risks

- **The two variants of the build.** The ODT output and the intermediate
  document differ in the labels of chapters, the indexes and the master
  pages. The new builder produces a single `Flow` with the information of
  both. The DOCX and HTML writers must then reduce it to what they read
  today. Step 3 must compare them against the variant each one uses.
- **Names of automatic styles.** `P12` or `T3` in the ODT follow the order
  in which the analysis creates the styles, unused ones included. A writer
  that works from a `Flow` numbers them in the order of use. In step 5 the
  comparison is made after renaming the styles in both files, and the
  expected outputs change once, in a commit that does nothing else.
- **Order of the analysis.** Some functions edit the XML of a paragraph
  after it is written: the placement of footnotes, the removal of repeated
  bookmarks, the label of a note. Each needs an equivalent on inlines.
  They are the most likely places for differences in step 3.
- **Size of step 3.** It concerns most of `build.rs` (3,847 lines) and
  `para.rs` (1,429 lines), which the presentations also use. It can be
  divided by the kind of content (tables, notes, running heads) while
  `Chunk` holds both forms.

## Open questions

1. **Public JSON form.** The form stays internal for now. It remains to be
   decided when it becomes public, and whether the resources are then in
   the document or beside it.
2. **Baselines in EPUB.** The style sheet described above drops TeX's
   vertical spacing. An option to keep it would make the EPUB closer to the
   PDF, and less adaptable to small screens.
3. **Generated or original contents.** In EPUB, the document's own table of
   contents duplicates the navigation document. The proposal is to leave it
   out by default.

## References

- W3C, *EPUB 3.3*, Recommendation. <https://www.w3.org/TR/epub-33/>
- W3C, *EPUB Accessibility 1.1*, Recommendation.
  <https://www.w3.org/TR/epub-a11y-11/>
- W3C, *EPUB 3 Structural Semantics Vocabulary 1.1*, Group Note (the values
  of `epub:type`). <https://www.w3.org/TR/epub-ssv-11/>
- W3C, *Digital Publishing WAI-ARIA Module 1.1*, Recommendation.
  <https://www.w3.org/TR/dpub-aria-1.1/>
- W3C, *MathML Core* and *Mathematical Markup Language (MathML)*.
- *LuaTeX Reference Manual*, on math nodes and callbacks.
- OASIS, *Open Document Format for Office Applications Version 1.3*.
- ECMA-376, *Office Open XML File Formats*.
- IETF, BCP 47, *Tags for Identifying Languages*.
- IETF, RFC 9562, *Universally Unique IDentifiers*.
