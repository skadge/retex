# What printers' preflight finds, and what retex should say

Ground truth for retex's PDF/X work: 51 small documents
(`tests/preflight/cases`), each with one kind of problem a press cares
about, built by retex three ways (the plain PDF, `-output-format=pdf-x1a`,
`-output-format=pdf-x4`) and checked by a commercial preflight tool with 12
profiles: PDF/X-1a and PDF/X-4 compliance, the Ghent Workgroup's GWG 2022
profiles (sheet-fed offset in CMYK, in CMYK + RGB, digital print) and
seven prepress analyses (printing, fonts, rich black, hairlines,
overprint, spot colours, embedding). The reports, reduced to the checks
that fired (named and described in our own words in
`tests/preflight/checks.json`), are in `tests/preflight/results`. 76
distinct rules of the tool fired, which map to 68 checks. `tools/preflight/run.py` remakes it all.

## What the checks are about

Grouped by what they need from the author.

### 1. Identification and structure: no author action

Every plain PDF of a LaTeX document fails these, and retex's PDF/X pass
fixes them all:

- no output intent; no PDF/X version (Info for X-1a, XMP for X-4); no XMP
  metadata, or XMP without `pdf:Trapped`, `xmpMM:VersionID`,
  `xmpMM:RenditionClass`, `dc:title`; Info and XMP disagreeing (Trapped,
  Title, Subject, Keywords);
- no TrimBox (or ArtBox); compressed object streams (X-1a is PDF 1.3);
  PDF version.

The author needs to hear nothing about these, beyond "this is a PDF/X-4,
for FOGRA39 coated paper". The one place they matter is the title: an
empty title is an error for X-1a, and hyperref writes `/Title ()` when
none is given.

### 2. Colour spaces: fixed by conversion, sometimes visibly

- RGB anywhere (text, fills, strokes, shadings, images, a spot colour's
  alternate): an error for X-1a (checks `colour-rgb`,
  `spot-alternate-not-device-cmyk`); for X-4 allowed only if ICC-based.
- Device-independent colour (CalRGB, ICC-based, as JPEG 2000 images
  carry): an error for X-1a.
- GWG goes further than PDF/X-4: even its "CMYK + RGB" profiles allow RGB
  **only in images** (`colour-rgb-outside-images`), and want transparency
  blended in DeviceCMYK or DeviceGray; they flag black text in DeviceGray
  rather than in CMYK black (`black-small-text-gray`).

Conversion fixes all of it, but it changes what the reader sees when a
colour lies outside what the paper can print (a saturated RGB blue, a
bright green). That is worth a note, and the note is only useful if it
says which colour and where: "the RGB blue of `\textcolor{blue}` (line
12) prints duller on FOGRA39 coated paper".

### 3. Transparency: fixed by flattening, visibly

Alpha below 1, soft masks (TikZ fadings, SVG gradients with opacity, PNG
alpha channels), blend modes, transparency groups: errors for X-1a, each
counted per object. Flattening fixes them by drawing the regions as images;
the author may want to know which pictures became pixels (and that X-4
would keep them as they are).

### 4. Print quality: only the author can fix them, and they need a place

Not part of PDF/X; the GWG profiles and the analyses report them, most as
warnings. These are the checks worth turning into retex diagnostics:

| Finding | Profiles | What the author does |
|---|---|---|
| Small text in four colours (`small-text-several-inks`), rich black text, registration black | GWG, rich-black, printing-problems | use black only for small text |
| Small white or reversed text (< 5 pt digital, < 8 pt offset) | GWG, printing-problems | larger or bolder text |
| Hairlines (< 0.125 pt is an error, up to 0.5 pt informational), thin lines in several inks | hairlines, GWG | thicker rules, one ink |
| Total ink coverage above 320% | GWG, printing-problems | lighter colour, or let the conversion limit it |
| White object set to overprint (it vanishes on press); gray set to overprint | GWG, overprint-problems | remove the overprint |
| Image resolution too low (contone < 149/224 ppi; 1-bit < 549 ppi offset, < 349 ppi digital) | GWG, printing-problems | a better image, or a smaller one |
| Type 3 bitmap fonts: their glyphs are 1-bit images (550–800 ppi) | printing-problems | an outline font |
| Content closer than 1.5 mm to the trim | printing-problems | move it inside the margin |
| Spot colours (counted; one named like a process ink or "All"/"None" is a registration colour) | GWG, spot-colors | name them, or convert |
| Rotated pages, mixed page sizes | GWG | usually intended |

### 5. Interactive content: not allowed on press

Annotations inside the print area (hyperref's links, pdfcomment's notes),
form fields (hyperref, and ocgx2's reset button), actions, JavaScript,
embedded files, optional content (layers; X-1a forbids them, X-4 wants
named configurations without `AS`), transfer functions. A LaTeX document
gets most of these from hyperref without asking. The PDF/X pass should
take them out (links and actions, comments, JavaScript, attachments,
transfer functions; layers flattened to their default state) and say so
in one note.

## What retex's PDF/X pass leaves

The first results (2026-11-01) listed what the pass still left: interactive
content, metadata that disagreed (an empty `/Title`, Subject and Keywords
missing from the XMP), RGB JPEGs and 16-bit images, page boxes that did not
nest, and for GWG, vector RGB in PDF/X-4. All of these are fixed (commits
`309dc63`, `c671eeb`, `58ea81e`); the results of 2026-11-03 show no error
of the `pdfx-1a` and `pdfx-4` profiles on the `pdf-x1a` and `pdf-x4`
builds, except:

- `img-jpeg2000` in PDF/X-1a: the image was left in, and the build
  succeeded. retex writes JPEG 2000 images without `/ColorSpace` (the
  colour is in the file), and the check returned before it saw the
  filter. The build now fails, with a message (after 1.8.0-beta.2).
- GWG, on `pdf-x4`: a 1-bit image below 550 ppi (`img-gray`) and white
  text set to overprint (`color-white-overprint`). Both are properties of
  the document that the conversion keeps; they are for the author's
  checks below.

## What should reach the author

- **Section 1**: nothing, or one line naming the PDF/X and its paper.
- **Sections 2, 3, 5**: one note each, saying what the conversion did, with
  the places where it shows (a colour noticeably out of gamut; a picture
  flattened; links removed).
- **Section 4**: a diagnostic per finding, with its place in the source
  and what to do, as retex's other messages have.

## The source ↔ PDF correspondence that needs

Every finding of section 4 comes with a page and a box (the preflight tool gives
`llx lly urx ury`; retex's own checks would know them the same way). What
turns a box into a place in the source:

1. **A position on a page → a source line**, for text, rules, TikZ
   pictures, boxes: what SyncTeX already records (retex writes SyncTeX
   files). Enough for small or rich-black text, hairlines, content near
   the trim, white overprint, ink coverage of a fill, flattened regions.
2. **An image → its `\includegraphics`**: the file name, the line, the
   placed size. Images are XObjects, placed by one `Do`; SyncTeX gives the
   box's line but not the file. retex knows both when it reads the image
   (`\saveimageresource`): it should keep, per image object, the file and
   the source location. Needed for resolution, RGB/16-bit/JPEG 2000 images,
   ink coverage of an image, flattened soft-masked images.
3. **A colour → its name and where it was defined**: optional, for the
   gamut notes ("`brand` (rgb, line 12)"). xcolor's colour stack pushes go
   through retex's colour stack; recording the name and the line with each
   push would give it.
4. **Document-level content → the package that made it** (hyperref's
   links, embedfile's attachment, ocgx2's layers): known from the packages
   loaded; no PDF mapping needed.

So no object-by-object provenance in the PDF writer: SyncTeX positions,
an image registry and, for nicer colour notes, a colour registry.

## What retex's print checks report

retex-pdfx's `check` runs on the PDF/X it writes (and on any PDF with
`retex check`); `crates/retex-cli/tests/preflight.rs` keeps its results
on a subset of the cases. Its limits are those of GWG 2022 for sheet-fed
offset: contone images below 150 ppi (and, as a note, below 225 ppi),
one-bit images below 550 ppi, total
ink above 320%, rich black text under 12 pt, text under 8 pt in more
than one ink, white text under 8 pt (all sizes in PostScript points),
lines under 0.25 pt, a safety margin of 3 mm, and a bleed of 3 mm for art
at the trim. On the `pdf-x4` builds of the cases, against the tool's
GWG and prepress profiles (on any build):

- **The same cases:** `color-ink-coverage` (ink), `color-registration`
  (rich black text), `color-rich-black-text` (with its 4-colour gray at
  7.97 pt, in more than one ink), `color-spot-named-process`
  (registration colour), `color-white-overprint`, `font-tiny-text` (white
  text), `font-type3-bitmap` (bitmap fonts), `geom-near-trim`,
  `geom-no-bleed` (no bleed; the tool reports it as close to the trim),
  `img-gray` (the one-bit image, and the contone one at 190 ppi, a note)
  and `lines-hairline`. The control cases give nothing.
- **Resolution:** the tool reports a contone image as an error below 149.5
  ppi and as a warning below 224.5 ppi, RGB, gray or CMYK, 8 or 16 bits,
  JPEG or Flate alike, but only on a page that draws something besides
  the image: a page with one image and nothing else is not checked
  (found with fixtures of one image per page, with and without a line
  of text). This is why `img-low-resolution`, `img-cmyk-ink`,
  `img-rgb-png` and `img-rgb-jpeg` draw no resolution finding from it,
  and `img-gray` and `transp-png-alpha` do. retex checks every image,
  with a warning below 150 ppi and a note below 225 ppi.
- **Missed:** `geom-rotated-page`
  (pages that differ in orientation) and the counts of spot colours are
  not reported. `transp-fading` is close to the trim for the tool on the
  plain PDF, for its soft mask's group; retex does not look into soft
  masks.
- **More:** `img-low-resolution` (16 ppi) and `img-cmyk-ink` (102 ppi),
  each alone on its page (see above). `color-registration` also gets a total ink
  warning for its 400% black. `img-high-resolution` (5000 ppi) gets a
  note. On the `pdf-x1a` builds, the images that flatten transparency
  can lie within 3 mm of the trim (`transp-fading`, `transp-png-alpha`).

Bleed and safety margin: both were first judged object by object. A
drawing made of many small objects that runs off the page (the
magazine's lion, about 12,000 glyph outlines in an included SVG) then
gave hundreds of findings: each glyph that crosses the trim and ends
less than 3 mm beyond it stops short of the bleed, and each that ends
just inside the trim is within the safety margin, although the drawing
as a whole reaches well into the bleed. The bleed is now checked on the
rendered page (`crates/retex-pdfx/src/edges.rs`): strips along the
edges of the TrimBox, from 0.5 mm inside the trim to the end of the
bleed needed (the page's, up to 3 mm, or 3 mm without one), are
rendered at 100 ppi with the renderer of the X-1a flattening, and a
pixel is ink when one of its channels is below 247 of 255 (about a 3%
tint). At each pixel along an edge, ink within 0.5 mm inside the trim
and none from 0.75 mm to 0.25 mm before the end of the bleed, within
0.5 mm along the edge, is a fault (the reverse is harmless); stretches
under 1 mm are dropped and those under 2 mm apart merged. With a
threshold of 235 and no allowance along the edge, the light parts of the
magazine's cover photograph near the end of the bleed (which retex's
renderer draws lighter there than another renderer does) gave two
stretches of 1 to 2 mm.
The pages are converted and rendered on up to four threads, each
reading the file; on the magazine (4 pages, full-page photographs and
the lion), `retex check` takes about 2 s instead of 0.9 s, most of it
the conversion of the cover to SVG. The safety margin stays object-based, but the outermost
form XObject drawn from the page's content (how an included PDF or SVG
is placed; retex embeds an SVG as a form of paths) is one object, by
the box of what it and the forms inside it paint with ink. A form that
crosses the trim is art running off the page and is not checked for
the margin; text set in a form that also crosses the trim is not
checked either.

Black overprint: the tool asks for black text under 12 pt and black
lines under 2 pt (strokes, and rectangles filled as rules) to overprint
in overprint mode 1, where they lie over an object drawn before with
other inks; over the paper, or over black ink alone, it does not ask.
Black is DeviceCMYK with only the black component, at any tint (20% and
91% gray are counted); 1% cyan under the black makes it a mixture,
reported by the check of text in several inks instead. Overprint of the
fill alone (`op`) is enough for text that is filled. retex's PDF/X
conversion sets the overprint on all such text and lines, and its check
reports them where the tool does; on fixtures of each kind built with
`--no-black-overprint`, the pages reported are the same.

Text sizes: the tool takes the size of text as the PDF sets it (`Tf`
and the matrices). A CFF font of 2048 units per em is embedded as LuaTeX
embeds it, with a FontMatrix of 1/1000 and `Tf` divided by 2.048, so
its glyphs are drawn 2.048 times larger than the size set; the tool
reports 16 pt Playfair Display as 7.8 pt text. retex's checks of small
text use the smaller of the two sizes, as the tool does, and give the
size drawn in a note; the black overprint of the PDF/X conversion uses
the same size.

The PDF/X conversion (`units.rs`) writes such fonts with the FontMatrix
of their units per em, so that the two sizes agree. The units per em are
not in the PDF; they are found from the descriptor's FontBBox (in
thousandths of an em, truncated) against the CFF's (in font units): each
coordinate bounds them, and of the integers within all the bounds a
power of two, then a multiple of 100, is taken. The CFF is written again
with the FontMatrix `[1/2048 0 0 1/2048 0 0]` (the Top DICT keeps its
other entries; the layout is that of the subset), the `/W` widths and
`/DW` are divided by 2.048 (`/W2` and `/DW2` too, with their defaults
written out), `Tf` sizes are multiplied by 2.048 and `TJ` adjustments
divided by it. Glyph outlines, advances and positions in user space are
those of the original file. A font is left as it is when anything but
a font resource refers to it (a graphics state's `/Font`, an interactive
form's `/DR`), when its program, descriptor or descendant is shared with
a font that is not changed, or when a content stream of the file shows
text before its first `Tf` (a form that takes its font from the page
that draws it) or names a font its resources lack.

This is done in the conversion only. The PDF for the screen keeps
LuaTeX's FontMatrix and `Tf` sizes, which the tests compare with
LuaTeX's output byte for byte; a viewer draws both at the same size. On
the magazine (3 mm of bleed), the five pages of the PDF/X-4 rendered at
150 dpi by Ghostscript are identical except for 37 pixels at glyph
edges, and those of the PDF/X-1a are identical. Rendered by Poppler at
200 and 600 dpi, they differ only in the anti-aliasing of Playfair
Display's glyph edges, by less than 10% of the intensity range, so the
glyphs have not moved. The tool no longer reports the magazine's white
cover lines (14 pt and 16 pt Playfair Display Italic) as small white
text, in the PDF/X-4 and the PDF/X-1a, and retex's checks agree; white
text of 6 pt in the same font is still reported, at 6 pt. Black text
of 12 pt and more in such fonts is no longer set to overprint (157
objects of the magazine's PDF/X-1a instead of 171).

On the magazine sample (with 3 mm of bleed), the checks report its
photographs, 1024 pixels wide, at 120 ppi on the full page: two warnings.
They also found text in rich black (a near-black defined in RGB), white
text of 6.5 pt and a line of text 2.5 mm from the trim, which the sample
now avoids.
