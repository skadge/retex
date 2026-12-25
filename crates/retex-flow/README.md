# retex-flow

The model of a text document for retex's conversions.

Holds a document as headings, paragraphs, lists, tables and the text and
pictures in their lines, with the formatting TeX gave them. `retex-odf`
makes it from the pages of a PDF file and writes it in other formats. The
crate itself knows no file format.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
