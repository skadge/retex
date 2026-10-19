# retex-image

Image inclusion for retex.

Reads the size and resolution of PNG and JPEG images and the boxes of PDF
pages, computes their natural size the way LuaTeX does, and prepares the data
the PDF backend embeds (JPEG and PNG data are passed through where possible).

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
