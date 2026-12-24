# retex-pdf-reader

Reads PDF files for retex.

Finds the objects of a file through its cross-reference data, parses them
when they are needed, decodes stream filters, and gives the pages with
their boxes and inherited resources. Serves the inclusion of PDF pages,
the conversion of retex's PDF output to SVG and office formats, and PDF/X.
Encrypted files are refused.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
