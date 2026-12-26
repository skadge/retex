The output formats of a [`Document`] besides its PDF.

The manual's section on output formats describes what each format
keeps of a document and what it leaves out; this chapter covers the
calls.

# SVG

[`Document::to_svg`] converts the whole PDF into one SVG document, its
pages side by side on one canvas as Inkscape lays out a multi-page
document (a browser shows the first page). Text is kept as `<text>`
elements where it can be, so that it stays editable; it is then drawn
with the viewer's fonts.

[`Document::page_to_svg`] converts one page into an SVG document of
its own, the size of the page in points, without a background, with
its glyphs as outlines. It shows the same without the document's fonts,
which suits a page or a fragment placed in a web page (see
[`fragments`](super::fragments)).

```no_run
let doc = retex::Retex::new().compile_file("slides.tex")?;
std::fs::write("slides.svg", doc.to_svg()?)?;
for page in 0..doc.pages() {
    std::fs::write(format!("slide-{page}.svg"), doc.page_to_svg(page)?)?;
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

# Images of pages

The pages are drawn in the process, from their SVG documents (those
of [`Document::page_to_svg`]) by resvg. Pages are numbered from 0.

* [`Document::render`] draws a page at a resolution in dots per inch,
  on white, as an [`Image`] of RGBA pixels (sRGB, alpha not
  premultiplied); [`Image::rgb`] gives the pixels on white, 3 bytes
  each.
* [`Document::render_with`] takes [`RenderOptions`]: the resolution
  (default 150 dpi), a transparent background, and a crop to what the
  page paints, with a margin of 2 points.
* [`Document::render_all`] draws every page, on as many threads as the
  machine has processors.
* [`Document::to_png`] and [`Image::to_png`] give PNG files (RGB when
  the image is opaque, RGBA otherwise).
* [`render_pdf`](crate::render_pdf) draws a page of any PDF file the
  same way, a figure of a project for instance.

A page `w` points wide is `w * dpi / 72` pixels wide, rounded up. A
resolution that is not a positive number, or an image of more than
2^28 pixels, gives [`Error::InvalidArgument`]; a page the document
does not have gives [`Error::NoSuchPage`].

```no_run
use retex::{Retex, RenderOptions};

let doc = Retex::new().passes(1).compile(
    r"\documentclass{standalone}
\begin{document}$\displaystyle \int_0^1 x^2\,dx = \frac13$\end{document}",
)?;
let options = RenderOptions::new().dpi(300.0).transparent(true).crop(true);
let image = doc.render_with(0, &options)?;
println!("{} x {} pixels", image.width, image.height);
std::fs::write("formula.png", image.to_png()?)?;

// Thumbnails of every page of a long document.
let thesis = Retex::new().compile_file("thesis.tex")?;
let thumbnails = thesis.render_all(&RenderOptions::new().dpi(24.0))?;
# let _ = thumbnails;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Cropping counts every non-white pixel as ink, page numbers included:
`\pagestyle{empty}` or the `standalone` class leaves the formula alone
on its page. What the SVG conversion leaves out is not drawn either.

# Office formats, HTML and Markdown

[`Document::to_odt`] (OpenDocument text), [`Document::to_docx`]
(Office Open XML text, experimental), [`Document::to_odp`]
(OpenDocument presentation, a slide per page), [`Document::to_pptx`]
(Office Open XML presentation, a slide per beamer frame, experimental),
[`Document::to_html`] (one HTML file with its fonts and pictures),
[`Document::to_epub`] (an EPUB publication, experimental) and
[`Document::to_markdown`] convert a document whose text flows again.
[`Document::to_html_with`] and [`Document::to_epub_with`] take
[`WebOptions`](crate::WebOptions): the layout, `Accurate` (the document's
fonts, sizes and spaces, the default of HTML) or `Simple` (the structure
with a short style sheet, the default of EPUB), and a style sheet to add.

These formats need marks of the document's structure in the PDF
(headings, paragraphs, lists), which a normal build does not write. The
first of these conversions on a [`Document`] therefore builds the
document again with the marks, with the same options and from the same
source (the same text, or the file as it is on disk at that time); the
later conversions reuse that build. A document built by a
[`Worker`](crate::Worker) is built again in the calling process, from
the project's files on disk: unsaved buffers of the overlay are not
used, and the build is not confined.

```no_run
let doc = retex::Retex::new().compile_file("report.tex")?;
std::fs::write("report.odt", doc.to_odt()?)?; // a second build
std::fs::write("report.html", doc.to_html()?)?; // no further build
let md = doc.to_markdown("report_files")?;
std::fs::create_dir_all("report_files")?;
for (name, data) in &md.files {
    std::fs::write(format!("report_files/{name}"), data)?;
}
std::fs::write("report.md", md.text)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

[`Document::to_markdown`] takes the name of the directory its pictures
go into: the text refers to them as `<media>/<name>`, and
[`Markdown::files`] holds their names and data.

# PDF/X and print checks

[`Retex::pdfx`] writes a PDF/X (PDF/X-4 or PDF/X-1a) for a printer
beside the PDF for the screen, as `-output-format=pdf,pdf-x4` does on
the command line. [`Retex::bleed_mm`], [`Retex::crop_marks`] and
[`Retex::output_intent`] (a registered printing condition such as
`FOGRA51`, or an ICC profile file) set it up. The build then checks
the PDF/X as GWG 2022 describes: [`Document::print_checks`] lists the
findings, each with its page (from 0), its area on the page in PDF
points from the top left corner, the worst value and its limit, and the
source line or image file when retex found it. [`Document::pdfx_rules`]
lists the rules of the standard and what breaks them.

```no_run
use retex::{PdfX, Retex, Severity};

let doc = Retex::new()
    .pdfx(PdfX::X4)
    .bleed_mm(3.0)
    .output_intent("FOGRA51")
    .compile_file("poster.tex")?;
std::fs::write("poster-x4.pdf", doc.pdfx().expect("asked for"))?;
for c in doc.print_checks() {
    if c.severity >= Severity::Warning {
        println!("page {}: {} ({} against {:?})", c.page, c.title, c.value, c.limit);
    }
}
for rule in doc.pdfx_rules().iter().filter(|r| !r.problems.is_empty()) {
    println!("{}: {:?}", rule.rule, rule.problems);
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

# Accessible PDF

[`Retex::accessible`] tags the PDF and checks it for PDF/UA-2, as
`--accessible` does. The findings are diagnostics of origin
`accessibility`, also given alone by
[`Document::accessibility_checks`]; a document that turns tagging on
itself gets the same checks.

```no_run
let doc = retex::Retex::new().accessible(true).compile_file("paper.tex")?;
for d in doc.accessibility_checks() {
    eprintln!("{d}");
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

[`Document`]: crate::Document
[`Document::to_svg`]: crate::Document::to_svg
[`Document::page_to_svg`]: crate::Document::page_to_svg
[`Document::render`]: crate::Document::render
[`Document::render_with`]: crate::Document::render_with
[`Document::render_all`]: crate::Document::render_all
[`Document::to_png`]: crate::Document::to_png
[`Document::to_odt`]: crate::Document::to_odt
[`Document::to_docx`]: crate::Document::to_docx
[`Document::to_odp`]: crate::Document::to_odp
[`Document::to_pptx`]: crate::Document::to_pptx
[`Document::to_html`]: crate::Document::to_html
[`Document::to_html_with`]: crate::Document::to_html_with
[`Document::to_epub`]: crate::Document::to_epub
[`Document::to_epub_with`]: crate::Document::to_epub_with
[`Document::to_markdown`]: crate::Document::to_markdown
[`Document::print_checks`]: crate::Document::print_checks
[`Document::pdfx_rules`]: crate::Document::pdfx_rules
[`Document::accessibility_checks`]: crate::Document::accessibility_checks
[`Image`]: crate::Image
[`Image::rgb`]: crate::Image::rgb
[`Image::to_png`]: crate::Image::to_png
[`RenderOptions`]: crate::RenderOptions
[`Markdown::files`]: crate::Markdown::files
[`Error::InvalidArgument`]: crate::Error::InvalidArgument
[`Error::NoSuchPage`]: crate::Error::NoSuchPage
[`Retex::pdfx`]: crate::Retex::pdfx
[`Retex::bleed_mm`]: crate::Retex::bleed_mm
[`Retex::crop_marks`]: crate::Retex::crop_marks
[`Retex::output_intent`]: crate::Retex::output_intent
[`Retex::accessible`]: crate::Retex::accessible
