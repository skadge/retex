Formulas, pictures and short texts typeset by retex and placed in
another program: a note-taking application, a slide editor, a chat
client, a web page.

Three ways lead there:

1. a small document of its own for each fragment, compiled in the
   process ([`Retex::compile`]), when the fragment's box does not need
   to line up with surrounding text;
2. a batch of fragments in one document ([`fragments::Batch`]),
   compiled in the process, which also gives each fragment's width,
   height and depth for placing it on a baseline;
3. the same batch through a [`Worker`] ([`Worker::fragments`]), which
   keeps the preamble's snapshot between batches and cancels a batch
   that a newer one replaces, for an application that typesets as its
   user types.

# One formula as SVG, PDF and PNG

The `standalone` class makes the page as large as its content. The
PDF, an SVG of the page and a PNG at any resolution come from the same
build:

```no_run
use retex::{RenderOptions, Retex};

let doc = Retex::new().passes(1).compile(
    r"\documentclass{standalone}
\usepackage{amsmath}
\begin{document}
$\displaystyle \hat f(\xi) = \int_{-\infty}^{\infty} f(x)\, e^{-2\pi i x \xi}\,dx$
\end{document}",
)?;
std::fs::write("formula.pdf", doc.pdf())?;
std::fs::write("formula.svg", doc.page_to_svg(0)?)?;
let png = doc
    .render_with(0, &RenderOptions::new().dpi(300.0).transparent(true).crop(true))?
    .to_png()?;
std::fs::write("formula.png", png)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

[`Document::page_to_svg`] gives the page without a background and with
its glyphs as outlines, so it shows the same in a browser that does not
have the document's fonts; its `width` and `height` are in points. The
ids an SVG document defines (`id="p1-c1"`, `id="p1-f2"`, ...) start
with its page's number, so the pages of one document, a batch of
fragments, can be written inline into one HTML page. SVG documents of
different builds need a prefix each, given with [`SvgOptions`] to
[`Document::page_to_svg_with`]:

```no_run
# let doc = retex::Retex::new().compile("")?;
let options = retex::SvgOptions::new().id_prefix("eq7-");
let svg = doc.page_to_svg_with(0, &options)?; // id="eq7-p1-c1", ...
# let _ = svg;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Placed as images (`<img src>`, a `data:` URL) they need no prefix. The
transparent background and the crop (to the painted pixels, with a
margin of 2 points) suit an image laid over the application's own
background. A TikZ picture works the same way, with
`\documentclass[tikz]{standalone}`, where each `tikzpicture` is a page
of its own.

`standalone` gives no baseline: the page is cut at the content's
bounding box, so the depth of the formula below its baseline is lost.
For a formula in a line of text, a batch gives the metrics.

# Metrics and baselines

The crate [`retex::fragments`](crate::fragments) (`retex-fragments`)
writes the document of a batch: a preamble shared by all fragments,
then each fragment boxed on a page of its own with the `preview`
package, the page exactly as large as the box. The log of the build
records each box's width, height above the baseline and depth below
it, which [`fragments::Batch::results`] reads back together with the
diagnostics of each fragment.

```
use retex::fragments::{Batch, DiagnosticRef, Fragment, FragmentMode};
use retex::{Retex, Severity};

let fragments = [
    Fragment { id: 1, source: "x^2".into(), mode: FragmentMode::InlineMath },
    Fragment { id: 2, source: r"\int_0^1 f(x)\,dx".into(), mode: FragmentMode::DisplayMath },
    Fragment { id: 3, source: r"\oops".into(), mode: FragmentMode::InlineMath },
];
let batch = Batch::new("\\documentclass{article}\n\\usepackage{amsmath}", &fragments);

// The job name is the batch's file name, so that the diagnostics name
// the document as the batch expects.
let job = batch.file_name().trim_end_matches(".tex");
let doc = Retex::new().passes(1).job_name(job).compile(batch.text())?;
let places: Vec<DiagnosticRef> = doc
    .diagnostics()
    .iter()
    .map(|d| DiagnosticRef::new(d.file.as_deref(), d.line, d.severity == Severity::Error))
    .collect();
let results = batch.results(doc.log(), doc.pages(), &places);
let svgs = doc.pages_to_svg()?;

// x^2: 10.2 pt wide, 8.14 pt high, no depth (TeX points).
assert_eq!(results[0].page, Some(0));
assert!((results[0].width_pt - 10.2).abs() < 0.05);
assert!((results[0].height_pt - 8.14).abs() < 0.05);
// The integral reaches below the baseline.
assert!(results[1].depth_pt > 4.0);
// The third fragment has an error, on its own first line, and no page.
assert_eq!(results[2].page, None);
let error = &doc.diagnostics()[results[2].diagnostics[0].index];
assert!(error.message.contains("\\oops"));
assert_eq!(results[2].diagnostics[0].line, 1);

for r in &results {
    if let Some(page) = r.page {
        let _svg = &svgs[page as usize]; // the picture of fragment r.id
    }
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

The metrics are in TeX points (1/72.27 inch); the PDF page, its SVG
and its image are in PDF points (1/72 inch). The page is the box:
`width_pt` wide and `height_pt + depth_pt` high, with the baseline
`depth_pt` above its bottom edge. To place a fragment on the baseline
of a line of text:

* in HTML or CSS, with the SVG as an image, convert the metrics to
  PDF points (`bp = pt * 72 / 72.27`, the unit CSS calls `pt`) and
  lower the image by its depth:
  `<img src="f1.svg" style="vertical-align: -{depth}pt; height: {height + depth}pt">`;
* in pixels, for an image drawn at `dpi` without cropping, the
  baseline is `height_pt * dpi / 72.27` pixels below the top edge. The
  image is drawn from its top left corner at that exact scale and
  rounded up to whole pixels at the right and bottom. A cropped image
  loses the relation to the baseline, so the fragments of a batch are
  drawn without `crop`.

[`fragments::FragmentMode`] chooses how a fragment is typeset:
`InlineMath` as `$...$`, `DisplayMath` as `$\displaystyle ...$` (one
formula, or several lines in amsmath's `aligned` or `gathered`), and
`Text { width_pt }` as a paragraph of that width in a `minipage`, whose
box is that wide.

# Batches, preambles and errors

All fragments of a batch share the preamble: the class, packages,
macros (`\newcommand`), fonts (`\usepackage{fontspec}`,
`\setmathfont`), colours. One build typesets them all, so the time of a
fragment is a small part of the build once the preamble is loaded (see
the timings below).

An error in a fragment is in its own diagnostics and leaves the others
as they are. Each result's [`fragments::FragmentResult::diagnostics`]
holds the indices of its diagnostics in the slice given to
`results`, with the line counted from the fragment's first line; a
diagnostic of the preamble's files (a package, the class) is in no
fragment's list. Two cases stop more than one fragment:

* a fragment whose braces are not balanced is not typeset, since it
  would change the fragments after it; its
  [`fragments::FragmentResult::refused`] says so, and its page is empty;
* an error that ends the build (`\end{document}` in a fragment) leaves
  the fragments after it without a page.

The fragment's source goes into the document as it is: text from a
user that must not run arbitrary TeX is better typeset by a confined
worker (see [`worker`](super::worker)).

# A warm worker

[`Worker::fragments`] does the same through a worker process and gives
a [`Typeset`] per fragment, with the diagnostics already mapped to it
(lines from the fragment's first line, no file name). The worker keeps
the snapshot of the process at `\begin{document}` for the batch's
preamble (the batch's file name is a hash of the preamble), so a later
batch with the same preamble runs only the fragments. The generated
document and its build files are in `dir/.retex/fragments/`, where
`dir` is the directory the preamble's own files are found in (one of
the projects, for a confined worker).

```no_run
use retex::{Fragment, FragmentMode, Worker, WorkerConfig};

let worker = Worker::spawn(WorkerConfig::new())?;
let preamble = "\\documentclass{article}\n\\usepackage{amsmath}";
let fragments: Vec<Fragment> = ["a^2 + b^2 = c^2", r"\frac{1}{1-x} = \sum_k x^k"]
    .iter()
    .enumerate()
    .map(|(i, s)| Fragment { id: i as u64, source: s.to_string(), mode: FragmentMode::InlineMath })
    .collect();
let (doc, typeset) = worker.fragments("/home/me/notes", preamble, &fragments)?;
let svgs = doc.pages_to_svg()?;
for t in &typeset {
    match t.page {
        Some(page) => println!(
            "{}: {:.2} x {:.2} pt, depth {:.2} pt, {} bytes of SVG",
            t.id,
            t.width_pt,
            t.height_pt + t.depth_pt,
            t.depth_pt,
            svgs[page as usize].len()
        ),
        None => println!("{}: {:?}", t.id, t.diagnostics.first().map(|d| &d.message)),
    }
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

A worker runs one build at a time, and a new request cancels the one
that runs: an application typesetting as its user types sends the
newest batch, and the older one ends cancelled. On Windows, without
snapshots, every batch runs from the start.

A batch has a time limit, 60 seconds unless
[`WorkerConfig::fragments_timeout`](crate::WorkerConfig::fragments_timeout)
gives another (`Duration::MAX` for none): a fragment that never ends
(an endless `\loop`, say) gives [`Error::Failed`](crate::Error::Failed)
after it, with an error that names the limit, instead of a batch that
waits forever. The first batch of a preamble, which builds its
snapshot (and the format, the first time), runs within it too.

# Caching

retex keeps its LaTeX format in its cache directory (`RETEX_CACHE`),
made once by the first build of a process that finds none
([`Retex::prepare`](crate::Retex::prepare) makes it ahead of time);
later builds and processes load it. It keeps no cache of fragments: an
application that shows the same formula again keeps the SVG or image
itself, keyed by the preamble, the source and the mode, and sends only
the fragments it does not have.

# Timings

Measured on 2026-11-26 on a 4-core Intel Xeon W-2123 (8 threads) under
Linux, with a release build of this version (without link-time
optimization) and TeX Live 2025, while other jobs kept the machine's
load average between 17 and 20; each time is the range of two to four
runs. The preamble is `\documentclass{article}` with amsmath.

| What | Time |
|---|---|
| a `standalone` formula, in process | 0.21 to 0.26 s |
| a batch of 3 fragments, in process | 0.23 to 0.28 s |
| a batch of 50 display formulas, in process | 0.32 to 0.38 s |
| 50 pages to SVG ([`Document::pages_to_svg`]) | 0.03 to 0.06 s |
| 50 pages to images at 150 dpi ([`Document::render_all`]) | 0.04 to 0.06 s |
| a worker's first batch of one formula | 0.45 to 0.49 s |
| a worker's later batch of one formula, same preamble | 0.20 to 0.29 s |
| a worker's batch of 50 display formulas, same preamble | 0.30 to 0.36 s |

The time of a batch is mostly that of its preamble: with fontspec,
unicode-math and TikZ added to it, one fragment took 1.3 to 1.5 s, in
process and through a worker alike, and 50 fragments hardly longer. On
an idle machine the design note `docs/design/embedding.md` reports 50
display formulas in 130 ms through a worker after its first batch.

The program `examples/fragment_svg.rs` of the crate's repository
typesets one formula given on the command line and writes its SVG and
PNG files with its metrics.

[`Retex::compile`]: crate::Retex::compile
[`Worker`]: crate::Worker
[`Worker::fragments`]: crate::Worker::fragments
[`Typeset`]: crate::Typeset
[`Document::page_to_svg`]: crate::Document::page_to_svg
[`Document::pages_to_svg`]: crate::Document::pages_to_svg
[`Document::page_to_svg_with`]: crate::Document::page_to_svg_with
[`SvgOptions`]: crate::SvgOptions
[`Document::render_all`]: crate::Document::render_all
[`fragments::Batch`]: crate::fragments::Batch
[`fragments::Batch::results`]: crate::fragments::Batch::results
[`fragments::FragmentMode`]: crate::fragments::FragmentMode
[`fragments::FragmentResult::diagnostics`]: crate::fragments::FragmentResult::diagnostics
[`fragments::FragmentResult::refused`]: crate::fragments::FragmentResult::refused
