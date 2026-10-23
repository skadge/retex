# retex-odf

OpenDocument presentation output for retex (experimental).

Translates a beamer presentation into an ODP file for LibreOffice Impress:
Lua support code run with the document marks its structure in the PDF
(paragraphs, lists, formulas, pictures, beamer's frames, titles and
notes), and this crate reads the marked PDF back into slides with
editable text in the document's fonts, lists, pictures, overlays as
animations, notes, links, transitions and embedded media. See
`docs/design/odp.md` in the retex repository.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
