# retex-highlight

Syntax highlighting for retex: what minted (version 3) asks of Pygments
through its `latexminted` program, done natively, without Python. It
gives the `.highlight.minted` file of a piece of code (the code in
Pygments' LaTeX format, `\PYG{k}{def}`) and the `.style.minted` file of a
style, the same byte for byte as TeX Live's latexminted for the languages
it has lexers for. Code in another language Pygments knows is typeset
without colours.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
