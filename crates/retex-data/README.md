# retex-data

TeX Live packages for [retex](https://gitlab.com/severin-lemaignan/retex)
without a TeX Live installation: the archive `retex-core-YEAR.tar.xz` of
retex's bundle `core`, which typesets common LaTeX documents (the
standard classes, KOMA-Script and beamer, with the AMS packages, graphics, hyperref and babel's
English, TikZ, fontspec and unicode-math with Latin Modern, and common
packages: caption, natbib, mathtools, algorithms, todonotes, microtype, titlesec, fancyhdr, enumitem, booktabs,
fancyvrb, listings, tcolorbox, cleveref, csquotes and biblatex) without
a TeX Live and without a network.

retex uses this crate behind its cargo feature `bundled`
(`cargo install retex --features bundled`). The archive is extracted
once into retex's cache and searched after any installed TeX Live of
the same year; a file the bundle lacks is downloaded, as without the
bundle, when downloads are on.

The version is the TeX Live year: 2026.0.0, 2026.1.0 for a refresh
within the year, 2027.0.0 for the next year.

## Making the archive

The archive is not in Git. `core.txt` lists the bundle's documents and
packages, and `core.lock` the packages' revisions and the archive's
checksums. From the repository's root:

```
retex bundle crates/retex-data/core.txt --locked --out crates/retex-data
```

makes `retex-core-YEAR.tar.xz` again and checks it against the lock
(the TeX Live repository must still have the locked revisions, or
`--containers DIR` must hold them). Without `--locked`, `retex bundle`
typesets the documents of `core/`, takes the current revisions and
writes a new lock. After a change of `licenses/` only, `--relock` keeps
the locked revisions and writes the lock again.

`licenses/files.toml` gives the licence of each file of the packages for
which TeX Live gives none.

## Licences

The crate's code is CC0-1.0. The TeX Live files keep their licences:
see [LICENSING.md](LICENSING.md).
