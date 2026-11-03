# retex-texlive

Which TeX Live retex uses, and what TeX Live's package database says.

Selects the TeX Live year of a run (from `--tl`, `RETEX_TL`, the
installed TeX Live's `release-texlive.txt` or LaTeX kernel, or a
built-in default) and reads `texlive.tlpdb` into an index from file
names to the TeX Live packages that hold them, so that a missing file
can be reported with the package to install, and with the command
that installs it on the system (apt, dnf, pacman, tlmgr).

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
