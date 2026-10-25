# Benchmarks

Measured on the same machine (8 cores, TeX Live 2025, warm font caches;
one pass: median of five runs with the auxiliary files present; full
build: from a clean directory, lualatex with BibTeX or biber and two more
lualatex runs against a single `retex doc.tex`):

| document | lualatex | retex |
|---|---|---|
| one-page article ("Hello world"), one pass | 0.58 s | 0.077 s |
| 3-page ACM article (acmart, BibTeX), one pass | 5.6 s | 1.8 s |
| the same, full build | 17.0 s | 2.5 s |
| 9-page ACM article (acmart, biblatex), one pass | 7.7 s | 4.3 s |
| the same, full build | 26.9 s | 7.3 s |
| 30-page project proposal (biblatex, TikZ, many packages), one pass | 7.6 s | 4.2 s |
| the same, full build | 23.8 s | 7.5 s |

The full builds were measured again on 2026-10-25 (retex 1.4.0-beta.1,
median of three runs), now that retex runs BibTeX and biber in process:
the biblatex documents gained most (biber took 1.7 to 3.9 s of each
build). The bibliographies and the pages are identical to lualatex's.

On large package manuals and presentations from CTAN (same machine, one
document at a time; one pass: the third lualatex run against a second
`retex --compat=lualatex` run, both with the auxiliary files of a
finished build; full build: three lualatex runs against a single `retex
doc.tex` from a clean directory, which reruns until the auxiliary files
settle). All of them give pages pixel-identical to lualatex's:

| document | pages | lualatex, one pass | retex, one pass | lualatex, 3 runs | retex, full build |
|---|---|---|---|---|---|
| pgf/TikZ manual (`pgfmanual`) | 1323 | 268 s | 122 s | 800 s | 505 s |
| chemfig manual | 93 | 73 s | 57 s | 220 s | 173 s |
| tabularray manual | 222 | 76 s | 21 s | 228 s | 64 s |
| forest (`forest.dtx`) | 170 | 5.5 s | 2.3 s | 16.5 s | 7.1 s |
| tikz-cd manual | 18 | 4.5 s | 2.6 s | 13.4 s | 7.0 s |
| metropolis beamer demo | 33 | 3.5 s | 3.8 s | 10.8 s | 3.9 s |

(Measured on 2026-10-23 with retex 1.2.0 plus the native pgfkeys code;
the tikz-cd full build includes building retex's format cache.)
