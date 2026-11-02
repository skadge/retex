# retex-index

Index processing for retex. It implements makeindex, which sorts the entries of an
`.idx` file (written by LaTeX's `\index`), merges their page numbers into
lists and ranges and writes the `.ind` file that `\printindex` reads, in
the format an `.ist` style file describes. It runs in process, reading
its inputs through a file access trait, so that it also works in the
browser where no external program can be started. The target is
makeindex 2.17 as TeX Live ships it, byte for byte on the `.ind` file.
See the retex manual (`docs/manual` in the retex repository, "How retex
is tested") for the differential test harness (`cargo xtask index`) and
the test corpus.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
