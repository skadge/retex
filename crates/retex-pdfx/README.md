# retex-pdfx

PDF/X for [retex](https://gitlab.com/severin-lemaignan/retex): a finished
PDF rewritten as a PDF/X-4 or a PDF/X-1a (ISO 15930), the restricted PDF
that printers ask for.

- the identification a PDF/X needs: the version in the XMP metadata (and
  the Info dictionary for X-1a), `Trapped`, an output intent with its ICC
  profile, a TrimBox on every page; metadata the document wrote itself
  (pdfx, `\DocumentMetadata`) is kept and completed;
- what a press cannot use taken out: links, comments, form fields,
  actions, JavaScript, transfer functions (what prints of them drawn into
  the page first); for PDF/X-1a, layers merged into the content; page
  boxes kept inside the MediaBox and nested;
- for PDF/X-4, as the Ghent Workgroup's GWG 2022 specification asks,
  colour other than images converted to CMYK through the output intent's
  profile (moxcms; gray and black to black ink alone), transparency
  blended in CMYK, soft masks in gray, and images kept in RGB, tagged as
  sRGB (`DefaultRGB`); with `Options::gwg` off, the plain ISO PDF/X-4:
  RGB colour only tagged as sRGB;
- for PDF/X-1a, colour converted to CMYK through the output intent's
  profile in content streams, colour spaces, images (JPEG ones decoded
  and encoded again) and shadings, 16-bit images reduced to 8 bits; and
  transparency flattened: the regions transparent objects cover (a
  soft-masked image's are bands along its silhouette) are drawn by
  retex's renderer and laid over the page as CMYK images, while text and
  drawings above the last transparent object stay vectors.

`retex --output-format=pdf-x4 doc.tex` (or `pdf-x1a`) runs it on the document's
PDF, as does a document that claims to be a PDF/X itself
(`\DocumentMetadata{pdfstandard=X-4}`, the pdfx package).
