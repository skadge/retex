# retex-pdfx

PDF/X for [retex](https://gitlab.com/severin-lemaignan/retex): a finished
PDF rewritten as a PDF/X-4 or a PDF/X-1a (ISO 15930), the restricted PDF
that printers ask for.

- the identification a PDF/X needs: the version in the XMP metadata (and
  the Info dictionary for X-1a), `Trapped`, an output intent with its ICC
  profile, a TrimBox on every page;
- for PDF/X-4, RGB colour tagged with an ICC profile (sRGB): `DefaultRGB`
  in every resource dictionary, transparency groups blended in sRGB.

`retex --pdfx=x-4 doc.tex` runs it on the document's PDF.
