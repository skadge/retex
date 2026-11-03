# PDF/X support

A **PDF/X** is a restricted subset of PDF, standardized as ISO 15930, built so a file prints predictably on a press. A regular PDF can contain almost anything: RGB images, fonts that aren't embedded, links, JavaScript, video, encryption. PDF/X removes everything that could be ambiguous or missing at the printer and adds the information a print workflow needs.

## What PDF/X requires

**Embedded fonts.** Every font, including subsets, must be inside the file. A regular PDF may only reference a font and rely on the viewer to substitute one.

**Defined color.** The file must declare an *output intent*, an ICC profile describing the target printing condition. Common examples are FOGRA39 or FOGRA51 for coated paper in Europe and GRACoL or SWOP in the US. All colors must be either device colors that match that intent or properly profiled.

**Page boxes.** The TrimBox, which marks the final cut size, must be defined. The BleedBox is usually defined too. Regular PDFs often only have a MediaBox.

**Nothing interactive or external.** These are all forbidden: JavaScript, form fields, multimedia, encryption or passwords, and references to external files.

**Metadata.** The file needs a PDF/X version identifier and a "Trapped" flag (True or False).

## The main variants

| Version | Color | Transparency | Typical use |
|---|---|---|---|
| **PDF/X-1a** | CMYK and spot colors only, no RGB | Must be flattened | The most conservative option, accepted everywhere |
| **PDF/X-3** | Also allows ICC-based RGB/Lab | Flattened | Color-managed workflows; less common now |
| **PDF/X-4** | Device-independent color allowed | Live transparency and layers kept | The current recommended default for most printers |
| **PDF/X-6** | Same as X-4, based on PDF 2.0 | Live | Newer; not every RIP supports it yet |

Ask your printer which one they want. PDF/X-4 is the usual answer today, and PDF/X-1a is the safe fallback for older workflows.

## Things printers expect that aren't strictly part of the standard

A file can be valid PDF/X and still print badly. Most print shops also check for these:

- **Bleed:** artwork extends past the trim, typically 3 mm (0.125 in).
- **Image resolution:** around 300 ppi at final size for photos, and higher for line art.
- **Total ink coverage:** usually limited to roughly 280–320%, depending on paper and press.
- **Black text:** small text should be 100% K only, not rich black, so it doesn't misregister.
- **Safe margins:** important content should sit a few mm inside the trim.
- **Overprint and spot colors:** these should be set intentionally, with spot colors named correctly.
- **Image compression:** lossy compression should be high quality or not used at all.

## How to actually make one

**InDesign, Illustrator, or Photoshop:** Use File → Export (or Save As) → Adobe PDF, then choose the "PDF/X-4:2008" or "PDF/X-1a:2001" preset. Set the output intent profile under the Output tab, and turn on bleed and marks.

**Affinity Publisher or Designer:** Export as PDF and pick the PDF/X-4 or X-1a preset.

**Scribus:** It has a built-in PDF/X export option with a preflight check.

**Converting an existing PDF:** Use Acrobat Pro's Preflight, Print Production → Preflight → "Convert to PDF/X-4," or a dedicated commercial preflight tool. This can fix fonts and color conversion. It can't add bleed that was never in the design, and it can't improve low-resolution images.

**Word, Canva, and similar tools:** Their PDF export is generally *not* PDF/X. You can run the result through Acrobat's preflight to convert it, but it's better to design in a layout tool.

**Before sending:** Run a preflight check in Acrobat Pro, or use the printer's own preflight profile if they provide one. That check is what actually verifies compliance.

In practice, the easiest route is to get your printer's spec sheet or their joboptions preset file. If they provide a preset, load it into your layout app and export with it, and most of this is handled for you.

# PDF/X in TeX world

## 1. LaTeX with the `pdfx` package

`pdfx` is the established option. It supports PDF/X-1a, X-3, and X-4, as well as PDF/A. It works best with pdfLaTeX and LuaLaTeX; XeLaTeX support is more limited. You pass it the standard you want, put the metadata in a companion `.xmpdata` file, and it adds the output intent, XMP metadata, and PDF/X identifiers:

```latex
\begin{filecontents*}[overwrite]{\jobname.xmpdata}
\Title{My Book}
\Author{Jane Doe}
\end{filecontents*}
\documentclass{book}
\usepackage[x-4]{pdfx}   % or x-1a1, x-3, ...
\usepackage[cmyk]{xcolor}
...
```

Check the `pdfx` documentation for how to point it at the ICC profile your printer wants, such as FOGRA39, FOGRA51, or GRACoL. The defaults are not always what a given print shop uses.

## 2. LaTeX's new `\DocumentMetadata` mechanism

The LaTeX kernel's PDF management code is the modern direction. It accepts the values X-4, X-4p, X-5g, X-5n, X-5pg, X-6, X-6n, X-6p for a PDF/X, for example `\DocumentMetadata{pdfstandard=X-4, ...}` before `\documentclass`. The important caveat is that currently these keys set only the relevant XMP-metadata. They do not validate or enforce special requirements. The file is labeled PDF/X-4, but you still have to make it compliant yourself, including the output intent through the `colorprofiles` key. The code is still evolving, so check the current documentation for your TeX Live version.

## 3. ConTeXt

ConTeXt probably has the most mature built-in support. Its backend handles PDF/X formats, output intents, and ICC profiles directly:

```tex
\setupbackend[format=pdf/x-4, intent=...]   % plus the ICC profile name
```

It also has good built-in tools for bleed, crop marks, and imposition, which LaTeX handles less well. If you're starting a print-focused project from scratch, it's worth a look.

## What you still have to handle yourself in any TeX workflow

**Fonts.** Avoid bitmap Type 3 fonts, which come from old METAFONT sources. Use `lmodern`, `cm-super`, or OpenType fonts with LuaLaTeX/XeLaTeX, and check with `pdffonts file.pdf` that everything is embedded.

**Color.** Use `xcolor` in `cmyk` mode, and make sure the included images are CMYK as well. TeX does not convert colors for you. Convert images beforehand, for example with ImageMagick or Ghostscript and the right ICC profile. With PDF/X-4, you can instead keep profiled RGB images.

**Bleed and page boxes.** TeX doesn't set a TrimBox or BleedBox by default. `zwpagelayout` or `crop` can enlarge the page and add marks. You may need `\pdfpageattr` (pdfTeX) or the PDF management commands to write the boxes explicitly. ConTeXt is noticeably easier here.

**Transparency.** For PDF/X-1a, avoid transparency, for example from TikZ opacity, or flatten it afterwards.

## Fallback: convert after the fact

You can also produce a normal PDF from TeX and convert it in a separate step:

- **Ghostscript** has a `-dPDFX` mode with a definition file. It is fiddly but scriptable, and mainly targets the older X-3 standard.
- **Acrobat Pro Preflight** or a commercial preflight tool can convert reliably to PDF/X-4 or X-1a.

Whichever route you choose, validate the result with Acrobat Preflight or another preflight tool before sending it off. veraPDF, the free validator, only checks PDF/A and PDF/UA, not PDF/X. Neither `pdfx` nor `\DocumentMetadata` fully guarantees compliance on its own.

# Plan: PDF/X in retex

What retex can do that the TeX routes above cannot: it writes the PDF
itself, and it knows where every colour, image and transparent object
on a page came from. So it can check a PDF/X as it writes it, point at
the source line of each problem, and convert what can be converted.
That is what "first class" means here: one command
(`retex --pdfx=x-4 book.tex`) gives a file a printer's preflight
accepts, or a list of what stands in the way, with their places in the
source.

## Precisions to the notes above

To be checked against ISO 15930-1 (X-1a:2001), -4 (X-1a:2003) and -7
(X-4:2010), and the Ghent Workgroup's published material, before any
code relies on them:

- **PDF/X-1a forbids transparency outright.** "Must be flattened" means
  it has to be flattened before the file is written.
- **Page boxes:** each page needs a TrimBox *or* an ArtBox. A BleedBox,
  if given, must contain the TrimBox and lie within the MediaBox.
- **Output intent:** PDF/X-1a may name a registered printing condition
  (`OutputConditionIdentifier` such as `FOGRA39`) without embedding its
  profile. PDF/X-4 embeds the profile; PDF/X-4p is the variant that
  references it.
- **Identification:** PDF/X-1a puts `GTS_PDFXVersion` (and, for
  X-1a:2001, `GTS_PDFXConformance`) in the Info dictionary. PDF/X-4
  puts `pdfxid:GTS_PDFXVersion` in the XMP metadata, which must agree
  with the Info dictionary. Both need `/Trapped` set to True or False
  (not Unknown) and a document `/ID`.
- **PDF version:** X-1a:2003 is PDF 1.4, X-4 is PDF 1.6. retex writes
  1.7 by default.
- **Device RGB in PDF/X-4** is not enough: RGB must be ICC-based (or
  the output intent must itself be RGB).
- **Profiles in TeX Live:** the `colorprofiles` package ships
  `sRGB.icc` and `FOGRA39L_coated.icc` under free licences. They make
  sensible defaults that need no download.
- **`\DocumentMetadata`** offers X-4 and later, not X-1a. The `pdfx`
  package is the only LaTeX route to X-1a.

## Where retex stands

- **Fonts:** every font is embedded, OpenType ones as subsets. Colour
  emoji are drawn from images, which matters for the colour rules
  below.
- **Metadata:** the Info dictionary (with `/Trapped /False`) and `/ID`
  are written as LuaTeX writes them. XMP comes from LaTeX's own code
  (`\DocumentMetadata`, hyperxmp, pdfx), which retex runs.
- **Page boxes:** `\pdfpageattr` and `pdf.setpageattributes` work, so
  packages that write a TrimBox already do.
- **Colour:** retex writes what the document asks for: `rg`/`k`
  operators from xcolor, images as Device RGB, Gray or CMYK. Embedded
  ICC profiles (JPEG APP2, PNG `iCCP`) are dropped today. There is no
  colour management.
- **Transparency:** written as asked: ExtGState alpha, image SMasks,
  SVG gradients with opacity, emoji bitmaps with alpha.
- **Checks:** `--accessible` (PDF/UA-2) is the model to follow: a flag
  that sets `\DocumentMetadata` for the document, then checks of the
  PDF retex wrote, reported as diagnostics.

## Phases

### 0. Baseline (parity, no new behaviour)

1. Compile the `pdfx` package's documentation and small test documents
   (`x-1a1`, `x-4`) and `\DocumentMetadata{pdfstandard=X-4,
   colorprofiles=…}` with lualatex and retex. They must agree: same
   output intent, same XMP, same Info entries, pixel-identical pages.
   Fix what differs.
2. Add them to the corpus.
3. Choose a validator, since there is no free one for PDF/X. Options:
   a commercial preflight tool's command line (a trial licence), Acrobat Preflight, and the
   Ghent Workgroup's public test suites as inputs.

### 1. `--pdfx` and the preflight

- **`--pdfx=x-4` (and `x-4p`, `x-1a`):** on the model of
  `--accessible`. For X-4 it puts `\DocumentMetadata{pdfstandard=X-4,
  colorprofiles=…}` before the document. For X-1a it gives the writer
  what `pdfx` would. The checks below then run on the result.
- **Preflight of the written PDF (new module, like `a11y.rs`).** Each
  finding is an error for the standard or a warning from printers'
  practice. Where retex can trace the object back, the diagnostic
  points at its source line.
- **Errors for the standard:**
  - fonts not embedded
  - colour spaces the variant forbids: RGB or Lab in X-1a, untagged RGB
    in X-4
  - any transparency in X-1a: alpha below 1, SMask, blend modes,
    transparency groups
  - a missing TrimBox or ArtBox, or a BleedBox that does not contain
    the TrimBox
  - the output intent missing or invalid
  - `/Trapped` set to Unknown, or no `/ID`
  - forbidden content: encryption, JavaScript, forms, multimedia,
    annotations inside the BleedBox, external references
- **Warnings from printers' practice:**
  - **Image resolution at its placed size.** retex knows the scale of
    every image it places.
  - **Total ink coverage** of CMYK colours and images above a limit
    (default 300%).
  - **Small text in rich black.**
  - **Objects that touch the trim but stop short of the bleed.**
- `retex check --pdfx=x-4 file.pdf` could run the same preflight on a
  PDF made by anything else.

### 2. Writing a conforming file

- **Identification and versions:** the PDF version, the Info and XMP
  entries per variant, `/Trapped /False` unless the document says
  otherwise, and `/ID`.
- **Output intent:**
  - default: `FOGRA39L_coated.icc` from TeX Live
  - `--output-intent=FILE.icc`, or a registered name such as `FOGRA51`
    or `GRACoL2013`
  - X-1a may reference the profile by name; X-4 embeds it
- **Page boxes:**
  - The TrimBox defaults to the MediaBox when the document sets none.
  - **`--bleed=3mm`** (done, see Status): enlarges the MediaBox by the bleed on every
    side, shifts the page's content, makes the TrimBox the page as
    designed and the BleedBox the enlarged page. Art that eso-pic
    places over the page's edge (as in the magazine) then reaches the
    paper.
  - Optional crop marks.

### 3. Colour for PDF/X-4 (no conversion)

- Keep images' embedded ICC profiles and write them as `ICCBased`
  colour spaces. This is right for any PDF, not only PDF/X.
- **Untagged RGB** (xcolor's `rgb`, images without a profile, SVG,
  emoji): give it sRGB. One way is the page's `/DefaultRGB`; the other
  is an explicit `ICCBased` colour space for each use. Which one the
  validators accept must be checked before choosing.
- **Transparency stays.** Check what X-4 asks of transparency groups'
  blending colour space.

### 4. Colour for PDF/X-1a (conversion to CMYK)

- **A colour-management module (CMM)** to convert RGB and Gray to CMYK
  through the output intent's profile, with a rendering intent
  (relative colorimetric by default).
- **Candidate crates:**
  - `moxcms`: pure Rust, used by the `image` crate, builds for
    WebAssembly
  - `lcms2`: bindings to Little CMS, the reference implementation, in C
- **What gets converted:**
  - **Vector colours:** `rg` and `RG` become `k` and `K`. Neutral and
    near-black text goes to 100% K rather than a 4-colour black.
  - **Images:** their pixels, and their SMasks too, which have to go
    (phase 5).
  - **Generated colour:** MetaPost colours and SVG colour spaces.
- **Kept as they are:** spot colours (Separation and DeviceN from
  `xcolor`'s spot colour support) and Device CMYK.
- **Opt-in, retex's own behaviour.** lualatex does not convert, so
  pixel parity with lualatex does not apply. Tests compare against
  colours computed by the CMM instead.

### 5. Transparency for PDF/X-1a

1. **First, refuse.** Report each transparent object with its source
   line (TikZ `opacity`, a PNG with alpha, an SVG gradient) and suggest
   PDF/X-4.
2. **Then flatten what can be flattened exactly:**
   - an image with alpha over a plain area
   - a constant opacity over a solid fill, which can be composited
     into a plain colour
3. **Last, the general case:** draw the page's transparent regions as
   an image at the output resolution, through the page renderer, which
   would need to learn CMYK and JPEG. This is a large piece of work;
   it waits until someone asks for it.

### 6. Tests and documentation

- **Unit tests** for the writer's entries and boxes.
- **Preflight fixtures:** one document per violation, with the
  expected diagnostics.
- **Corpus entries:** `pdfx` documents and the Ghent Workgroup's test
  files.
- **The magazine sample as a PDF/X-4 showcase, with 3 mm bleed.**
- **One validation round with a preflight tool per variant**
  before calling a phase done.
- **A manual section:** "Printing: PDF/X".

## Status (2026-11-03)

Done:

- **Phase 1 and 2:** `-output-format=pdf-x4` and `pdf-x1a` (and a
  document that claims either) write a conforming file; the commercial
  preflight tool's PDF/X profiles find no error on the cases of
  `tests/preflight` (`pdfx-preflight.md`).
- **Bleed and crop marks** (`--bleed=LENGTH`, `--crop-marks`,
  `retex-pdfx/src/boxes.rs`). The page as designed (or the document's own
  TrimBox) becomes the TrimBox; the BleedBox is the trim enlarged by the
  bleed; with crop marks, the MediaBox grows further and the content is
  clipped to the BleedBox. The content is moved so that the MediaBox
  starts at (0, 0), which imposition software and RIPs handle best; the
  move is a `cm` at the start of each page, and what refers to the
  page's default coordinates moves with it: the matrices of the page's
  patterns (copied per move), annotation rectangles and explicit
  destinations. The marks are lines of 0.25 pt in the `All` separation,
  5 mm long, at least 3 mm (and at least the bleed) from the trim.
- **Two outputs:** `-output-format=pdf,pdf-x4` writes `NAME.pdf` and
  `NAME.pdf-x4.pdf` from one build: the PDF/X is a post-process of the
  finished PDF, which keeps its links. `pdf-x4` alone rewrites
  `NAME.pdf`, as before.
- **Output intent by name:** `--output-intent=FOGRA51` and the other
  registered conditions, resolved to a profile in the TeX tree or the
  system's ICC directories, or a clear error.
- **Print checks** (`retex-pdfx/src/check.rs`, reported by
  `retex-cli/src/preflight.rs`): what section 4 of `pdfx-preflight.md`
  lists, with places in the source. SyncTeX records are kept in memory
  for the build when no SyncTeX file is asked for; images carry the
  line that read them.
- **`retex check --pdfx=x-4 FILE.pdf`:** the conformance checks
  (`retex-pdfx/src/validate.rs`) and the print checks on any PDF.
- **The magazine** as a PDF/X-4 showcase, `samples/magazine/magazine.pdf-x4.pdf`,
  built and compared by `cargo xtask cross --wine`.

Open:

- Phase 5, step 3 (flattening the general case) and the gamut notes of
  phase 4 (a colour registry recording xcolor's names and lines through
  the colour stack).
- One note per conversion with its places (section 2 and 3 of
  `pdfx-preflight.md`): which pictures were flattened, which colours
  print noticeably duller.
- Art drawn at shipout (eso-pic, page styles) is placed at the line TeX
  was reading when the page was shipped out; recording the line of the
  hook's code would be more useful.
- Mixed page sizes and rotated pages are not reported; the GWG profiles
  warn about them.
- PDF/X-4p, PDF/X-6, and a key the document can set
  (`\DocumentMetadata`) for the bleed.

## Open questions

- **Interface:** a `--pdfx` flag only, or also a key the document can
  set itself (through `\DocumentMetadata`)?
- **Validator:** which one we can use, given there is no free one.
- **Default output intent:** FOGRA39 (Europe, free in TeX Live), or
  ask every time?
- **CMM:** `moxcms` (pure Rust, WebAssembly) or `lcms2` (the
  reference, C).
- **Flattening:** how far X-1a flattening should go (phase 5, step 3).
