# retex-svg

SVG output for retex.

Translates the pages of a PDF file (the one retex writes, with the PDF
files it includes) into one SVG document laid out as Inkscape lays out a
multi-page document: the pages one below the other on one canvas, each
declared as an `inkscape:page` and drawn in its own layer group. Glyphs
become shared outlines from the embedded fonts, with an invisible copy of
the text for searching and copying.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
