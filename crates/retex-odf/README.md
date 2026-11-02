# retex-odf

OpenDocument output for retex (experimental).

Translates a beamer presentation into an ODP file for LibreOffice
Impress, and an article, report or book into an ODT file for LibreOffice
Writer. Lua support code, run with the document, marks its structure in
the PDF (paragraphs, headings, lists, formulas, tables, pictures,
footnotes, floats, beamer's frames, titles and notes). This crate then
reads the marked PDF back, either into slides with editable text in the
document's fonts, lists, pictures, tables, overlays as animations,
notes, links, transitions and embedded media, or into flowing text with
headings, lists, footnotes, tables, floats with numbered captions,
pictures in the lines and links. See `docs/design/odf.md` in the retex
repository.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
