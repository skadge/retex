# retex-bib

Bibliography processing for retex (in development): BibTeX, which runs a
`.bst` style over the citations of an `.aux` file and `.bib` databases,
and biber, which reads biblatex's `.bcf` control file and writes its
`.bbl` file. Both run in process, reading their inputs through a file
access trait, so that they also work in the browser where no external
program can be started. See `docs/bib.md` in the retex repository for
the plan, the differential test harness (`cargo xtask bib`) and the test
corpus.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
