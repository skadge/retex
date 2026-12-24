# retex-image

Image inclusion for retex.

Reads the size and resolution of PNG, JPEG, JPEG 2000 and JBIG2 images
and the boxes of PDF pages (through `retex-pdf-reader`), computes their natural size the way LuaTeX
does, and prepares the data the PDF backend embeds (JPEG, JPEG 2000,
JBIG2 and PNG data are passed through where possible). SVG files become
PDF pages; GIF, WebP and TIFF files, which LuaTeX does not read, are
decoded.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
