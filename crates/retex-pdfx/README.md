# retex-pdfx

PDF/X for [retex](https://gitlab.com/severin-lemaignan/retex): a finished
PDF rewritten as a PDF/X-4 or a PDF/X-1a (ISO 15930), the restricted PDF
that printers ask for.

- the identification a PDF/X needs: the version in the XMP metadata (and
  the Info dictionary for X-1a), `Trapped`, an output intent with its ICC
  profile, a TrimBox on every page; metadata the document wrote itself
  (pdfx, `\DocumentMetadata`) is kept and completed;
- for PDF/X-4, RGB colour tagged with an ICC profile (sRGB): `DefaultRGB`
  in every resource dictionary, transparency groups blended in sRGB;
- for PDF/X-1a, colour converted to CMYK through the output intent's
  profile (moxcms; neutral grays and black to black ink alone), in
  content streams, colour spaces, images and shadings; and transparency
  flattened: the regions transparent objects cover (a soft-masked
  image's are bands along its silhouette) are drawn by retex's renderer
  and laid over the page as CMYK images, while text and drawings above
  the last transparent object stay vectors.

`retex --output-format=pdf-x4 doc.tex` (or `pdf-x1a`) runs it on the document's
PDF.
