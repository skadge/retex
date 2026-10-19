# retex-pdf

PDF backend for retex.

Turns shipped-out pages into PDF the way LuaTeX 1.22 does: fonts (Type 1,
OpenType CFF and TrueType, subset and with ToUnicode maps), images, forms,
annotations, links, outlines and the `\pdfextension` primitives. In
uncompressed mode the output matches LuaTeX's object for object.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
