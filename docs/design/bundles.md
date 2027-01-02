# Design: bundled TeX Live packages

Status: implemented in part, 2026-11-26 (section 11 says what and how
it differs from the proposal). Extends
`docs/design/package-download.md` (downloads, own tree, years) and
`docs/design/browser.md` (the browser's subset tree).

The goal is a retex that typesets common documents with no TeX Live
installed and no network: a set of TeX Live packages chosen by
typesetting documents, shipped as one archive per TeX Live year.

Decided by the maintainer:

- `retex bundle` makes an archive `retex-core-<year>.tar.xz` of
  cherry-picked TeX Live packages with their licences. Any list file can
  be bundled; the `core` list is the one distributed.
- Distribution of `core`: a data-only crate `retex-data` (the archive
  through `include_bytes!`, with its TeX Live year, package list and
  checksum), used by retex behind a cargo feature `bundled`; a Debian
  package `retex-data` (in `/usr/share/retex/`); a PyPI package
  `retex-data`, pulled by `pip install retex[bundled]`; and a download
  next to the release binaries, found next to the executable or through
  `RETEX_BUNDLE`.
- `retex-data` is versioned by TeX Live year: 2026.0.0, then 2026.1.0
  for a refresh within the year, 2027.0.0 for the next year. retex
  depends on `retex-data = "2026"`.
- The bundle is a read-only tree searched after any installed TeX Live:
  a system TeX Live comes first.
- A larger list (`papers`, about 80 MB compressed) is not stored in git
  and not distributed for now. Its list is the second test case of
  `retex bundle`.
- git holds the list and its lock (the TeX Live year, the packages with
  their revisions, the archive's SHA-256), not the archive; the release
  job makes the archive with `retex bundle --locked`.
- The archive is extracted once into the cache, keyed by its SHA-256,
  and read as a read-only tree after any installed TeX Live. Builds in
  the calling process (`Retex`) get the same bundle and downloads as
  the program.

Decided on the open questions of the proposal (section 10):

- Latin Modern's Type 1, AFM and PFM files are left out of core.
- Documents with T1 encoding get Latin Modern's Type 1 files by
  download when online; there is no second crate.
- Beamer is not in core (it is since 2026.3.0, section 3).
- Hyphenation: English only.

All numbers below were measured on the maintainer's machine (x86_64,
8 cores, Linux 7.0) on 2026-11-26, with the scheme-full TeX Live 2026
installed on 2026-10-28 at `/run/media/severin/PInSoRo-backup2/texlive2026/2026`
(its `tlpkg/texlive.tlpdb`, 5257 entries) and the tlnet tlpdb that
retex's cache fetched on 2026-11-14 (8275 entries with the
architecture-specific ones). The measurement scripts are outside the
repository (open question 6).

## 1. Today

- **The program and the `Worker`** use the TeX Live that kpathsea finds
  (`kpsewhich` on the `PATH`, its `texmf.cnf`, the usual places). With
  the `download` feature, a missing file is looked up in the year's
  tlpdb and its package installed into `<cache-root>/texlive/<year>/`,
  searched after the system tree (top-up mode). Without an installed
  TeX Live, or for a `--tl`/`RETEX_TL` year other than the installed
  one, that directory is retex's own tree: `kpathsea` and `hyphen-base`
  are installed first, `language.dat*`, `pdftex.map` and `ls-R` are
  generated, and `retex_kpath::set_tree` points every kpathsea of the
  process at it. The format of an own tree lives in
  `<cache>/texlive-<year>/`; otherwise in `<cache>/<version>/`, rebuilt
  when `format_key` (path, size and time of `latex.ltx`, `expl3.ltx`,
  `language.dat`, `lualatex.ini`) changes.
- **In-process builds (`Retex`)** never download and never use the own
  tree (`crates/retex-cli/doc/lib.md`, "Requirements"). The selection of
  the year, the download policy, `enable_top_up` and
  `prepare_own_tree` are called only from `run_main`
  (`crates/retex-cli/src/lib.rs`). A library user
  without TeX Live gets no LaTeX at all.
- **The browser** gets a subset tree built by `cargo xtask wasm --site`
  (`xtask/src/wasm/tree.rs`) from `web/tree.txt`: documents typeset
  natively with `-recorder`, and whole directories
  (`tex/FORMAT/PACKAGE/`, `fonts/KIND/SUPPLIER/FAMILY/`) of the files
  they read. That is 8080 files, 185 MB. TeXCraft's
  `apps/texcraft-web/tree.txt` is derived from it and adds `read` lines
  for the files Lua opens itself, the publishers' BibTeX styles and the
  colour profiles. Neither maps files to TeX Live packages. (Since
  2026-11-28 retex's site has no tree: its module makes its own from
  downloaded packages, `browser.md`; `web/tree.txt` and `tree.rs` are
  gone, and TeXCraft keeps its own list.)

## 2. The core list

### Method

Each document was typeset twice with TeX Live 2026's `lualatex
-recorder`, under `strace` (`openat`, `stat`, `access`), with an empty
environment. Every existing file of the tree that was opened or found
by a probe was kept, from both sources, and mapped to its TeX Live
package through the `runfiles` of the installed tlpdb (the same data
`retex-texlive::tlpdb::Index` reads). The format build
(`luahbtex -ini -jobname=lualatex -progname=lualatex lualatex.ini`, as
`fmtutil.cnf` says) was recorded the same way. `strace` found what
lualatex's `-recorder` does not list: the OpenType fonts luaotfload
opens (`lmroman10-regular.otf` and others), the Lua files loaded with
`require` (`luaotfload-*.lua`, `lua-uni-*.lua`), `texfonts.map`,
`texmf.cnf` and `ls-R`. These are the files of TeXCraft's `read` lines.
retex's own `-recorder` lists the fonts loaded by name, the font map and
the embedded Type 1 fonts (browser.md, "Packages"); TeXCraft's comment
says it does not list Lua's `require` and `io.open` files, which
`retex bundle` needs (section 6).

The documents:

| document | what it exercises | packages reached |
|---|---|---|
| `article` | article class, babel english, geometry, amsmath/amssymb/amsthm, graphicx, xcolor, tools (array, tabularx, multicol, verbatim, calc, xspace, bm), url, hyperref, a theorem, a figure, a table, a footnote, a bibliography | 45 |
| `formula` | standalone class with a displayed formula | 22 |
| `tikz` | standalone with the `tikz` option, eight TikZ libraries, arrows, braces, patterns, shading | 29 |
| `fragments` | what `retex-fragments` writes: article, amsmath, `preview` (active, tightpage) | 15 |
| `unicode` | fontspec and unicode-math, `\setmainfont{Latin Modern Roman}`, `\setmathfont{Latin Modern Math}` | 18 |
| format | `lualatex.ini` | 17 |
| `beamer` | one frame (measured, not in the list) | 49 |

The union of these is 62 packages. Two more are named in the list
because no typesetting run reaches them: `bibtex` (the standard `.bst`
styles, which retex's BibTeX reads between passes) and `hyphen-english`
(British English patterns, for `babel` with `british` or `UKenglish`).
That makes 64.

### The packages (TeX Live 2026, tlpdb names)

LaTeX and expl3: `latex`, `latexconfig`, `latex-fonts`, `firstaid`,
`l3kernel` (TL2026 has no separate `l3backend` package; its files are
in `l3kernel`), `l3packages`, `tex-ini-files`, `unicode-data`.

Engine support: `kpathsea` (`texmf.cnf`, `fmtutil.cnf`), `pdftex`
(`glyphtounicode.tex` and the maps), `mptopdf` (`supp-pdf.mkii`,
read by graphics), `knuth-lib`, `fontname`, `luatex85`,
`lualatex-math`, `lualibs`, `luaotfload`, `lua-uni-algos`, `iftex`.

Hyphenation: `hyphen-base` (US English, in the format), `hyphen-english`.

Classes and packages: `amscls`, `amsmath`, `amsfonts`, `babel`,
`babel-english`, `bibtex`, `etoolbox`, `fontspec`, `geometry`,
`graphics`, `graphics-cfg`, `graphics-def`, `epstopdf-pkg`, `hyperref`
and its dependencies (`atbegshi`, `atveryend`, `bigintcalc`, `bitset`,
`gettitlestring`, `hycolor`, `infwarerr`, `intcalc`, `kvdefinekeys`,
`kvoptions`, `kvsetkeys`, `ltxcmds`, `pdfescape`, `pdftexcmds`,
`refcount`, `rerunfilecheck`, `stringenc`, `uniquecounter`), `pgf`,
`preview`, `standalone`, `tools`, `unicode-math`, `url`, `xcolor`,
`xkeyval`.

Fonts: `lm` (without its Type 1 and TFM files, see section 3), `lm-math`, `cm`
(TFM files of Computer Modern), `amsfonts` (the Type 1 Computer Modern
and AMS symbol fonts that legacy maths embeds).

Of these, 26 are named in the list (the decision's packages and the two
above); the other 38 were reached only through the recorded files.

**Beamer is left out.** One frame reaches `beamer`, `translator`,
`sansmathaccent` and, through `sansmathaccent`'s `\RequirePackage{scrlfile}`,
`koma-script`. These add 0.33 MB compressed (separately compressed:
beamer 167 KB, koma-script's `tex/` files 130 KB, translator 27 KB,
sansmathaccent 10 KB), which would leave 0.16 MB below 10 000 000
bytes (section 3). A beamer document gets these packages by download,
or from a larger list. Open question 1.

**`\usepackage[T1]{fontenc}` is not covered.** A T1 document reads Latin
Modern's TFM files (13) and Type 1 fonts (5), which the core list drops
for size (section 3), and its encodings (3), which it keeps. Offline,
such a document fails with
`Font \T1/lmr/m/n/10=ec-lmr10 at 10pt not loadable`; with downloads on,
the miss installs `lm` into the download tree.

## 3. Sizes

All archives were made with `tar --format=gnu --mtime=@0 --owner=0
--group=0 --numeric-owner --mode=u=rwX,go=rX` from a file list sorted
in the C locale, piped through `xz -9 -T1`. Two runs gave the same
SHA-256.

### Files LuaTeX never reads

Some runfiles are never read by lualatex or retex: Adobe font metrics
(`fonts/afm/`, 19 MB in `lm` alone), Windows metrics (`.pfm`),
command-line scripts (`scripts/`, three files in core), and the `doc/`
and `source/` files that a few packages (`koma-script`) list as
runfiles. No recorded run opened any of them. They are dropped by
default (`exclude` lines in the list, section 6). Metafont sources
(`fonts/source/`) are not read either, but they are the source of the
fonts of `cm`, `latex-fonts` and `knuth-lib` (Knuth's licence and the
LPPL, section 4); keeping them costs 140 516 bytes compressed (230
files), and core keeps them.

### Core

| variant | files | bytes | `xz -9` |
|---|---:|---:|---:|
| the 64 packages, all runfiles | 4247 | 79 318 448 | 19 034 112 |
| without the unread kinds above | 3524 | 56 944 285 | 17 851 984 |
| also without `lm`'s Type 1 and TFM files | 2836 | 42 798 915 | 9 373 192 |
| the same with the Metafont sources (**core**) | 3066 | 44 369 922 | **9 511 380** |

The other measurements of this note were made on the 2836-file variant
(before the Metafont sources were put back), 138 KB smaller:

| variant of the 2836 files | `xz -9` |
|---|---:|
| `xz -9e` | 9 321 164 |
| 4 MiB xz blocks (random access) | 9 821 252 |
| 1 MiB xz blocks | 10 240 284 |
| a zip (deflate, level 9) | 15 271 537 |

Largest contributors to core (each package compressed alone; the sum,
9.6 MB, exceeds the solid archive's 9.37 MB):

| package | files | bytes | `xz -9` |
|---|---:|---:|---:|
| amsfonts | 254 | 4 192 507 | 3 392 408 (Type 1: 3 352 524) |
| lm (OpenType, `.fd`, encoding and map files) | 186 | 7 716 908 | 2 473 336 |
| pgf | 495 | 4 997 336 | 716 600 |
| luaotfload | 95 | 7 616 059 | 611 644 |
| lm-math | 1 | 733 736 | 377 508 |
| unicode-data | 18 | 3 602 325 | 322 484 |
| latex | 171 | 2 881 422 | 262 916 |
| babel | 1050 | 2 772 438 | 248 244 |
| l3kernel | 32 | 1 775 983 | 206 300 |
| cm | 90 | 266 315 | 160 160 |
| lualibs | 37 | 780 197 | 132 708 |
| hyperref | 29 | 763 782 | 88 408 |

The fonts are 6.4 of the 9.6 MB. `lm` whole (Type 1 8.3 MB, OpenType
2.5 MB, TFM 0.26 MB compressed) does not fit with anything else, and
its runfile container on tlnet alone is 11 944 800 bytes.

**Fit.** crates.io's documented limit on a `.crate` file is 10 MB
(the registry's default is 10 MiB, 10 485 760 bytes: `upload_size` in
the source of crates.io, read on 2026-12-28; its team can set another for
a crate).
The `.crate` is a gzip-compressed tar of the crate's files, which does
not shrink an xz file, so the crate is the archive plus a few kilobytes.
Core leaves 0.49 MB below 10 000 000 bytes (4.9 %) and 0.97 MB below
10 MiB. Growth from one year to the next is small: the 64 packages'
runfile containers total 19 446 816 bytes in TL2025's `tlnet-final`
and 19 489 996 in TL2026's tlnet (+0.2 %), though 53 of the 64 changed
revision.

Update (2026-11-29, `core.txt`): 82 packages, with the common packages of
books that the manual uses (microtype, titlesec, fancyhdr, enumitem,
booktabs, fancyvrb, listings, tcolorbox, cleveref, csquotes, biblatex and
what they load). Added as they are they made 11.05 MB; leaving out what
retex never reads (METAFONT sources 1.4 MB uncompressed, pgf's ConTeXt
modules, luaotfload's generic loader and character table 5.2 MB,
latexrelease.sty 0.9 MB, the dvips bitmap fonts, amsfonts' Cyrillic Type 1
fonts) and pgfplots (0.5 MB of runfiles and 0.54 MB of GPL source archive)
brings the archive to 9 752 784 bytes. xz's extreme mode and an archive
ordered by file type each gained under 0.3 %. The rest of the space is
mostly fonts: Latin Modern's OpenType fonts 2.8 MB compressed and amsfonts'
Type 1 fonts 3.2 MB.

Update (2026-12-28, 2026.3.0): 129 packages, with those that the
documents of TeXCraft's browser version asked for most in a month, among
them KOMA-Script and beamer. The archive has 10 269 072 bytes and the
`.crate` 10 337 266, 148 494 below the limit. Leaving out the earlier
versions that caption keeps and beamer's EPS icons saved about 0.2 MB.
`soul` is not there: it loads `ectt1000.tfm` of the package `ec`, whose
licence allows redistribution of all its files together only.

Update (2026.4.0): the same packages and revisions, without the two fonts
of `pdftex` for its fake spaces, which retex does not write.
`dummy-space.pfb` has no published source.

### The format

The archive holds no format. retex's `lualatex.fmt` (10 318 617 bytes,
from Debian's TL2025) compresses to 557 088 bytes with `xz -9` (gzip:
1 132 502), which would take core to 10.07 MB, over 10 000 000 bytes.
It is also valid only for
the retex version that wrote it (its cache directory is
`<cache>/<version>/`, and `format_key` has a format revision), while
`retex-data` is versioned by TeX Live year and outlives many retex
releases. LuaTeX's own `lualatex.fmt` (6 860 238 bytes; xz 3 337 472,
as LuaTeX compresses its formats already) is of no use to retex. The
first build that needs the format makes it: on this machine a first
run of the `formula` document with an empty cache took 4.4 s, a second
1.7 s (198 MB peak).

### Hyphenation patterns per language

LuaLaTeX's format loads US English only (the format build read
`hyphen.tex` and `hyphen.cfg`, no other pattern file); other languages
are loaded at run time through `language.dat.lua`. The `hyphen-*`
packages are small (tlnet runfile containers): all 65 together are
1 482 180 bytes. Examples: `hyphen-english` 41 348, `hyphen-german`
229 712, `hyphen-french` 11 432, `hyphen-spanish` 16 428,
`hyphen-italian` 3 508, `hyphen-portuguese` 3 772, `hyphen-dutch`
37 984, `hyphen-polish` 12 500, `hyphen-russian` 34 300, `hyphen-latin`
102 028; the largest is `hyphen-hungarian`, 285 360. Adding all of them
to core would exceed 10 MB; a handful of the most common languages
(German, French, Spanish, Italian, Portuguese: 265 KB) would fit, with
their `babel-<language>` packages (open question 2).

### The `papers` list (not distributed)

The list of TeXCraft's `tree.txt` (23 classes and about 225 packages,
each in a document of its own, as `tree.rs` writes them; the seven
`web/seeds/` documents; its `dir` and `read` lines: the publishers'
BibTeX styles, `colorprofiles`, `makeindex`, what the format is built
from), plus core and beamer: 254 documents, one pass each, all of which
produced a PDF. They reach 349 packages: 13 565 files, 255 224 053
bytes after the default exclusions, 81 135 508 bytes with `xz -9 -T4`.
Fonts dominate (each compressed alone): `fira` 15.5 MB (from the
metropolis seed), `libertine` 13.8, `lm` 11.0 (whole), `mlmodern` 10.4,
`tex-gyre` 7.0, `newtx` 5.8, `amsfonts` 3.4, `media9` 1.9,
`libertinus-fonts` 1.8.

retex's `web/tree.txt` has `dir bibtex/bst`, which taken as packages
pulls every package with a `.bst` file: with it, 490 packages,
390 MB uncompressed, including `ciad-beamertheme` (34 MB) and
`context-legacy`. TeXCraft's per-publisher `dir bibtex/bst/<name>` lines
avoid this; the shared list should use them.

The papers archive is not stored in git (decided) and not published
for now. If it is published later, its size rules out crates.io
without an exception and fits PyPI's 100 MB file limit with 19 MB to
spare.

## 4. Licences

Every core package's `catalogue-license` in the TL2026 tlpdb, with
the licence files its documentation carries (`docfiles`; no core
package has a licence file among its runfiles):

| licence | packages |
|---|---|
| `lppl1.3c` | amscls (`00LICENSE.txt`), amsmath, atveryend, etoolbox, firstaid, fontspec (`LICENSE`), geometry, graphics, graphics-def, iftex, kvdefinekeys, l3kernel, l3packages, latex (`lppl.txt`, `lppl-1-0.txt` to `lppl-1-2.txt`), ltxcmds, lualatex-math, pdftexcmds, rerunfilecheck, tools, unicode-math (`LICENSE`), xcolor |
| `lppl1.3` | atbegshi, babel, babel-english, bigintcalc, bitset, epstopdf-pkg, gettitlestring, hycolor, hyperref, infwarerr, intcalc, kvoptions, kvsetkeys, lua-uni-algos, luatex85, pdfescape, refcount, standalone, stringenc, uniquecounter, xkeyval |
| `lppl1.2` | latex-fonts |
| `lppl` | url |
| `lppl1.3c gpl2 fdl` | pgf (the FDL covers the manual, which is not shipped) |
| `lppl1.3c other-free` | unicode-data (Unicode's data licence) |
| `gfl` (GUST Font License) | lm (`GUST-FONT-LICENSE.TXT`), lm-math (`GUST-FONT-LICENSE.txt`) |
| `ofl` (SIL Open Font License 1.1) | amsfonts (`OFL.txt`, `OFL-FAQ.txt`) |
| `knuth` | cm, knuth-lib, bibtex |
| `gpl` | pdftex, mptopdf, fontname |
| `gpl2` | luaotfload (`COPYING`), lualibs (`LICENSE`) |
| `gpl3` | preview |
| `lgpl2.1` | kpathsea |
| `pd` | graphics-cfg, tex-ini-files |
| none (no catalogue entry) | hyphen-base (headers: `language.us` public domain, `hyphen.tex` "unlimited copying and redistribution ... permitted"), hyphen-english (headers: `hyph-en-us` all-permissive, `hyph-en-gb` MIT), latexconfig (header: public domain) |

No core package has a non-free or non-redistributable licence; TeX Live
accepts only free software. Three conditions need care:

- **The LPPL and partial distribution.** LPPL 1.3c, clause 2: "Distribution
  of only part of the Work is considered modification of the Work."
  Clause 3 allows distributing a Compiled Work (the `.sty` files made
  from a `.dtx`) installed as the Work would install it, which is what
  TeX Live's runfile containers are and what the bundle ships for every
  LPPL package: all its runfiles, unmodified, at their TDS paths. From
  core's packages the exclusions remove only the three `scripts/` files
  of the GPL packages `luaotfload`, `mptopdf` and `pdftex`, the AFM and
  PFM metrics of `amsfonts` (OFL), and `lm`'s AFM, PFM, Type 1 and TFM
  files. `lm`'s GUST Font License is the LPPL 1.3c with a non-binding
  request (renaming of modified fonts). Dropping these files of `lm`,
  without changing any file, may count as a Derived
  Work under clause 2; clause 6 then asks that the complete, unmodified
  Work be available "from the same or some similar place". The
  manifest names the package, its revision and the tlnet URL of its
  complete containers, which we believe meets this. It should be
  confirmed with the GUST e-foundry, Latin Modern's maintainers (open
  question 3). `amsfonts` (OFL) is shipped whole apart from the default
  exclusions; the OFL permits redistribution of the files in any
  selection.
- **The GPL's source requirement.** `preview` (GPL 3), `luaotfload` and
  `lualibs` (GPL 2) ship Lua and TeX files that are their own source,
  except `preview.sty`, generated from `preview.dtx`. The source
  containers are small (`preview.source.tar.xz` 22 724 bytes,
  `luaotfload` 7 296, `lualibs` 8 616). The bundle ships them in
  `sources/` (under 40 KB), which meets GPL 3 section 6 and GPL 2
  section 3(a) without a written offer. The sources of `float` and
  `natbib` (first LPPL) are shipped too, since these files state that they
  may not be distributed without them. `pdftex`, `mptopdf`,
  `fontname` and `kpathsea` contribute only data and configuration
  files (maps, `glyphtounicode.tex`, `supp-pdf.mkii`, `texfonts.map`,
  `texmf.cnf`), each its own source.
- **Notices.** Every licence requires its text or notice to accompany
  the files.

**How the archive records them.** `LICENSES/` holds one text per
licence identifier (`LPPL-1.3c.txt`, `GPL-2.0.txt`, `GPL-3.0.txt`,
`LGPL-2.1.txt`, `OFL-1.1.txt`, `GUST-Font-License.txt`, `Knuth.txt`
with Knuth's statement from `cm`'s README, `Unicode-DFS.txt`) and, in
`LICENSES/<package>/`, the licence files of the packages that have
their own (amscls, amsfonts, fontspec, lm, lm-math, lualibs,
luaotfload, unicode-math). These come from the packages' `.doc.tar.xz`
containers, which `retex bundle` fetches only for these files (their
size, up to 10 MB for pgf, is a download cost at bundle time, not in the
archive); the texts add an estimated 30 KB compressed (not measured).
The manifest gives each package's licence identifiers and its licence
files.

A package's `catalogue-license` is read from the entry in its container,
which the lock's checksum fixes, and from the package database when the
container has none. The database of TeX Live 2026 had no `catalogue-`
lines when 2026.2.0 was made (revision 81692, December 2026).

**Files without a catalogue licence.** For a package without
`catalogue-license`, `licenses/files.toml` gives the licence of each
file (or of the files of a directory), its text and its basis (the
file's header). `retex bundle` copies
these entries to `[[files]]` tables of the manifest, and the
identifiers to the package's `licence`. A shipped file that no entry
names gets the licence `unknown` and a warning; `cargo xtask
bundle-check` fails on it. Six files of hyphen-base state no terms. Until
2026.3.0 they were recorded under TeX Live's general statement
(`LICENSE.TL`, identifier `tex-live`), which refers to each package for
its terms. Since 2026.4.0 they are recorded as public domain, on the
answer of TeX Live's maintainer that `Public-Domain.txt` quotes. Older
versions of retex ignore the `[[files]]` tables.

**A locked revision that the repository no longer has.** The entry in a
package's run-time container lists neither documentation nor sources. Its
licence files and sources are taken from the kept containers
(`--containers`) of the locked revision, and a missing one is an error.

## 5. The archive

### Layout

```
retex-core-2026/
  MANIFEST.toml        year, tlpdb, packages, licences, exclusions, checksums
  LICENSES/            section 4
  sources/             the GPL packages' source containers, as fetched
  texmf-dist/          the runfiles, RELOC/ mapped to texmf-dist/ as tlmgr does
    ls-R
    web2c/texmf.cnf    from kpathsea, unchanged
  texmf-var/
    ls-R
    tex/generic/config/language.dat, language.dat.lua, language.def
    fonts/map/pdftex/updmap/pdftex.map
```

The generated files in `texmf-var/` are made by the code of the own
tree (`retex-texlive::generated`), from the **year's full tlpdb**, not
from the bundle's packages: `language.dat.lua` lists every language,
and the map every `addMap` line. A bundle tree and an own tree of the
same tlpdb then give the same format, and a pattern or font file that
the bundle lacks is fetched on demand like any other file (offline,
LuaTeX warns that the patterns are missing, as it does today).

pdfTeX loads patterns only when it builds a format (`hyphen.cfg` reads
every line of `language.dat`), so a format built from the full list
needs every pattern package: offline from the bundle it stopped at the
first missing file (`dehypht-x-2024-02-28.tex`), and online it
downloaded 68 packages (1.7 MB) on the first run. In a bundle or an own
tree (no installed TeX Live), retex builds the pdfTeX identity's format
from a `language.dat` with only the languages of installed packages
(`retex_texlive::generated::installed_languages`, by the `% from
PACKAGE:` comments), written into the build's directory, which the
search finds first; the format key holds a hash of that list. After
loading the format, the engine watches the `\l@<name>` of the languages
left out (`CsTable::watch`): a control sequence of one of these names
made or looked for by `\ifcsname` is recorded, which covers babel's
tests (`\ifx\l@ngerman\@undefined`, `\ifdefined\l@french`), made
before its `\adddialect` defines the name. After the pass, with
downloads on, retex looks up the language's loader file through the
download hook, which installs its package; the build restarts from its
first pass, and the new key builds the format again (the format build
downloads `hyph-utf8` and the like as it needs them). With downloads
off, or when the download fails, the pass ends with a warning per
package. Measured: an English document as pdflatex typeset offline from
the 2026.0.0 archive; `ngerman` with downloads fetched `babel-german`,
then `hyphen-german`, `dehyph` and `hyph-utf8`, and the second build
hyphenated "Do-nau-dampf-schiff-fahrts-ge-sell-schafts-ka-pi-tän".

`MANIFEST.toml`:

```toml
format = 1
name = "core"
year = 2026
tlpdb = { url = "https://mirrors.ctan.org/systems/texlive/tlnet", sha512 = "…", date = "2026-11-14" }
retex-bundle = "2.6.0"           # the retex that made it
exclude = ["fonts/afm/", "scripts/", "doc/", "source/", "*.pfm",
           "fonts/type1/public/lm/", "fonts/tfm/public/lm/"]
tar-sha256 = "…"                 # the uncompressed tar

[[package]]
name = "latex"
revision = 80868
container-sha512 = "…"           # the tlpdb's containerchecksum
licence = ["lppl1.3c"]
licence-files = ["LICENSES/LPPL-1.3c.txt"]
files = 171
bytes = 2881422
```

The archive's own SHA-256 cannot be inside it; it is in the lock file
(section 6), in `retex-data`'s constants and in the release's checksum
file. A manifest with per-file checksums would add about 90 KB of
incompressible hashes; the container checksums and the tar's SHA-256
are enough to verify a rebuild.

The manifest's `tlpdb-url` of a `--locked` build is the lock's, not the
address its database was fetched from: the same packages fetched from
another mirror (`--from https://ftp.fau.de/ctan/systems/texlive/tlnet`)
make the same tar.

### Determinism

Sorted paths (C locale), mtime 0, owner and group 0, modes `0644` and
`0755` for directories, GNU tar format, no extended attributes, then
`xz -9` single-threaded (one block). Two runs here gave the same
SHA-256 (`34693aa5…`). `retex bundle` writes the tar with the `tar`
crate and compresses with `lzma-rust2`'s encoder; liblzma and
`lzma-rust2` need not give the same bytes, and encoder versions may
differ, so the lock records both the tar's and the archive's SHA-256: a
rebuild that matches the tar but not the archive is a changed encoder,
not changed content.

### Reading it in place

Measured on the 2836-file archive (9 373 192 bytes, 44 953 600 bytes of tar):

| how | time | peak memory |
|---|---:|---:|
| `xz -d` (liblzma), to `/dev/null` | 0.77 to 1.21 s | 46 MB |
| `lzma-rust2` 0.25 (retex's decoder), into memory | 0.80 to 1.12 s | 143 MB |
| indexing the tar in memory (2836 entries) | 0.01 s | |
| `xz -d | tar -x` into a directory | 1.50 s | 46 MB |

xz has no random access within a block, and the archive is one block.
The options:

1. **Decompress into memory on every run**: about 1 s and 100 MB more
   per process, for every build, including `--watch` restarts and each
   `Retex` host process. Rejected.
2. **Independent xz blocks with an index**, each file read by
   decompressing its block: 4 MiB blocks cost 448 KB (4.8 %) and 1 MiB
   blocks 867 KB (9.3 %), which takes core over 10 MB. Rejected.
3. **Extract once into the cache**, keyed by the archive's SHA-256:
   1.5 s once, 44 MB on disk, then an ordinary tree read by
   `retex-kpath` as today (with `ls-R`, parsed databases cached in
   `<cache>/kpse`).

**Recommendation: 3.** The tree goes to
`<cache-root>/bundle/<sha256, 16 hex digits>/`, made under the
download tree's lock file in a temporary directory and renamed into
place, after checking the archive's SHA-256 against the expected one
(the `retex-data` constant, or the lock of a downloaded file). Files get
mtime 0, so `format_key` stays stable for a given bundle and changes
with a new one (the path changes). `retex packages prune` removes
bundle trees no longer used. The Debian package installs the extracted
tree instead of the archive, so that no user extracts anything (section
9).

## 6. The list file and `retex bundle`

### The list format

A superset of `web/tree.txt`, so that one list can drive the bundles,
the browser's tree and TeXCraft's tree:

| directive | meaning | in tree.txt today |
|---|---|---|
| `doc PATTERN` | a document typeset with `-recorder` | yes |
| `class NAME…`, `package NAME…` | a document loading each alone (tree.rs's `test_document`) | yes |
| `examples FILE`, `blank`, `templates` | the editors' documents | retex, TeXCraft |
| `dir PATH` | the files under a directory of the tree | yes |
| `read PATH` | as `dir`, and in a first build's read list | TeXCraft |
| `font PATH` | fonts from outside TeX Live (browser only; ignored by bundles, as they are not TeX Live packages) | retex |
| `tlpkg NAME…` | TeX Live packages by tlpdb name | new |
| `exclude PATTERN…` | runfiles left out (a directory prefix, or `*.ext`) | new |
| `include FILE` | the lines of another list (`papers.txt` starts with `include core.txt`) | new |

Unknown directives are errors, so a TeXCraft line retex does not know
fails loudly instead of shrinking a bundle.

The difference between the consumers is the unit taken: the browser
tree takes directories (`tree.rs`'s `package_of`); a bundle takes
tlpdb packages. A tlpdb is available in both CI images (the
`texlive/texlive` image of the `pages` job is a TUG installation), so
`tree.rs` can take tlpdb packages too and share the bundle's
resolution code; then the browser tree is the `papers` bundle unpacked,
plus `font` lines. The default exclusions are the same for all three.

The lists live in `bundles/core.txt` and `bundles/papers.txt`, with
their documents in `bundles/core/`. `web/tree.txt` becomes
`include ../bundles/papers.txt` plus its browser-only lines, and
TeXCraft keeps its own file, as now, with its additions.

### The command

```
retex bundle LIST [--year YEAR] [--from REPOSITORY|installed]
             [--lock FILE] [--locked] [--out DIR] [--name NAME]
```

1. **The tlpdb.** From the repository (`--from`, default the year's
   repository as `package-download.md` section 2 chooses it), signature
   checked as for downloads; or from an installed TeX Live that has
   one (`--from installed`: a TUG installation). Debian's TeX Live has
   no tlpdb, so it can serve documents but not names or revisions;
   `retex bundle` then refuses, as the result would not be reproducible.
2. **The documents** are typeset by retex itself with `-recorder`, in
   a tree that has every package of the year: an installed scheme-full
   TeX Live of that year, or retex's own tree with downloads on. For the
   bundle, the recording must also list the files Lua opens (`require`,
   `io.open`, luaotfload's font files) and what BibTeX, biber and
   makeindex read when a document runs them. retex sees all of these
   opens, so this is a change of what `-recorder` writes, behind an
   option if the `.fls` file must stay as lualatex writes it.
3. **Mapping**: every recorded file under the tree is looked up by its
   path in the tlpdb's runfiles (the `Index` of `retex-texlive`); `dir`
   and `read` paths take every package with a runfile under them;
   `tlpkg` names are taken as they are. Recorded files that no package
   holds (`ls-R`, the generated files, the document's own files) are
   listed in the output, not an error.
4. **Fetching** each package's runfile container (and, for the licence
   files and GPL sources of section 4, its doc and source containers),
   checked against `containerchecksum`, from the repository or from
   a local cache of containers (`--containers DIR`, also used by CI).
5. **Writing** the tree (section 5), the generated files, `ls-R`,
   `LICENSES/`, `MANIFEST.toml`, then the deterministic tar and xz.
6. **The lock** `LIST.lock` (next to the list unless `--lock`): the
   year, the tlpdb's URL, date and SHA-512, each package with its
   revision and container checksum, the exclusions, the tar's and the
   archive's SHA-256. With `--locked`, steps 2 and 3 are skipped: the
   packages and revisions are the lock's, and the result must match
   its checksums. With `--relock` the packages and revisions are the
   lock's too, and the lock is written again.

Outputs: `retex-<name>-<year>.tar.xz` (`name` from `--name` or the
list's file name), its `.sha256`, the lock, and a report of the
packages with their sizes and licences (as the tables of sections 3 and
4). The same report in JSON (`--message-format=json`) lets `cargo
xtask` check the size limit.

### Reproducibility

A rebuild from the lock is bit-for-bit only if the locked revisions can
still be fetched:

- **A past year**: `tlnet-final` on the historic archive is frozen. A
  lock of TL2025 can be rebuilt at any time.
- **The current year**: tlnet keeps only the current revision of each
  package (`<pkg>.r<rev>.tar.xz` answers only for it). A lock is
  honoured, in order, from a local container cache keyed by checksum;
  from tlnet when the revision is still current; from a configured
  daily snapshot (`www.texlive.info/tlnet-archive/`, third party, as
  in `package-download.md` section 7); and from the **published
  archive**, which is the canonical copy: `retex bundle --locked
  --from-archive URL` verifies the published file's SHA-256 against the
  lock and unpacks it. The release CI keeps the containers it fetched
  (core: 64 containers, 19.5 MB on tlnet) as a job artefact of the
  release, so that the release itself can be rebuilt from its inputs
  until the year is frozen.

### In git or built in CI

Measured with a scratch repository (`git gc --aggressive`) on the
2836-file variant: the archive adds 9.37 MB to the history when first
committed. A refresh in which 9 of the 64 packages changed (the installed TL2026 of 2026-10-28
against tlnet of 2026-11-14) added 2.95 MB: xz streams of the same
order share their bytes up to the first change, and git found 6.4 MB
in common. A yearly refresh, in which 53 of the 64 packages change,
adds close to the archive's full size. retex's history is 33.7 MiB of
packs today, so a year of core with two refreshes (about 15 MB) adds
close to half of it. The uncompressed tar delta-compresses well
(13.4 MB once, +20 KB for the same refresh) but is a generated file of
45 MB in the working tree.

**Recommendation: core is built the same way as papers.** git holds
`bundles/core.txt`, its documents and `bundles/core.lock` (about 20 KB);
the release CI job runs `retex bundle bundles/core.txt --locked` and
publishes the archive. Reasons: the archive is a generated file whose
inputs are fully described by the lock; a refresh is a reviewable
change of the lock (package names and revisions) instead of an opaque
binary; and the history does not grow by megabytes per refresh. The
cost is that the archive exists only in the release job and in the
published channels, and that building it needs the network or the
container cache. `retex-data` is a crates.io dependency of retex
(`retex-data = "2026"`), not a workspace path dependency, so a
developer building with `--features bundled` gets the published crate
and never needs the archive locally.

## 7. Search order, years and downloads

### Where the bundle comes from

First found, among those whose year is the run's year:

1. `RETEX_BUNDLE`: an archive file or an extracted tree;
2. the bytes compiled into the program (`bundled` feature);
3. `retex-core-<year>.tar.xz` next to the executable (the release
   downloads), or in `../share/retex/` relative to it;
4. `/usr/share/retex/texlive-<year>/` (the Debian package) and
   `/usr/local/share/retex/`;
5. the Python package `retex_data`, whose path the `retex` module
   passes to the engine when it is installed.

`--version` and `--verbose` name the bundle used and why, beside the
TeX Live line (`package-download.md` section 5).

### The year and the order of trees

The rule of `package-download.md` stays: one year per run, never mixed.

| situation | year | trees, in search order |
|---|---|---|
| system TL of year Y, bundle of year Y | Y | TEXMFHOME, system trees, bundle, download tree of Y |
| system TL of year Y, bundle of another year | Y | TEXMFHOME, system trees, download tree of Y (bundle unused; `--verbose` says why) |
| no system TL, bundle of year B | B | TEXMFHOME, bundle, download tree of B |
| `--tl=B` (or `RETEX_TL`), bundle of year B, system of another year | B | TEXMFHOME, bundle, download tree of B |
| no system TL, no bundle | the default | own tree, as today |

With no system TL, the bundle's year becomes the default year, since it
is the only one available offline. In the third and fourth rows the
bundle is the root of retex's own tree: `set_tree` points at the
extracted bundle (its `texmf-dist/web2c/texmf.cnf` comes from the
`kpathsea` package, as an own tree's does), `TEXMFSYSVAR` is the
bundle's `texmf-var`, and the download tree of the same year is
searched after it; no bootstrap download is needed. This needs
`retex-kpath` to take a second distribution tree after `TEXMFDIST`
(today `set_tree` takes one root).

On Ubuntu 26.04 (TeX Live 2025), a `retex-data` of 2026 is therefore
unused unless TeX Live is removed or `--tl=2026` is given. Within the
same year, a system TL and the bundle differ by weeks at most; the
bundle fills gaps of a small system installation (Debian's
`texlive-latex-base` without pgf) with the same risk as top-up
downloads, which `package-download.md` accepts.

### Downloads, `--offline`, revisions

- `--offline` and `RETEX_OFFLINE=1` stop downloads only; the bundle is
  local and always used.
- A miss in the bundle goes to the download path unchanged (index of
  the year's tlpdb, install into `texlive/<year>/`). The bundle's
  packages count as installed: a miss on a file the bundle excluded (the
  T1 case) installs the whole package into the download tree, where the
  bundle's copies still win.
- Downloads come from the year's current tlpdb, so a download tree can
  hold newer revisions than the bundle (a package of December next to
  the bundle's kernel of November). This is the top-up risk again, and
  the `\NeedsTeXFormat` guard applies.
- Offline misses have no tlpdb to name the package unless one is
  cached. The tlpdb's binary index (`index.bin`, 9.6 MB, 1.65 MB
  compressed) is too large for core.

### Formats

The format of a bundle tree goes to
`<cache>/<version>/fmt/<tree key>/lualatex.fmt`, with the bundle's
SHA-256 prefix as the tree key, as `package-download.md` section 4
proposes for trees in general. `format_key` is unchanged. A refresh of
the bundle changes its path and so its key, and the format is rebuilt
once.

### In-process builds

Today `Retex` uses only kpathsea's TeX Live. For in-process builds to
get the bundle and downloads like the program:

1. Move the selection from `run_main` into a function of `texlive.rs`
   (year request, `select`, `set`, `decide_policy`, `enable_top_up`,
   `prepare_own_tree`, the bundle's lookup and extraction), run once
   per process (`OnceLock`) by `run_main`, the `Worker`'s child and the
   first `Retex::compile`.
2. Give `Retex` the options `package-download.md` section 8 already
   lists (`texlive(year)`, `packages(Download | Offline)`) and
   `bundle(path)`. As for the `Worker`, a build that cannot ask
   downloads by default, and `RETEX_OFFLINE` holds.
3. `set_tree` is process-global: two `Retex` values with different years
   in one process would conflict. Either the first selection wins (and
   a different one is an error), or the tree moves into the
   `Kpathsea` options. The second is cleaner; the first is enough for
   the first version.
4. The `bundled` feature needs the xz and tar decoders without the
   network code, so `lzma-rust2` and `tar` move from `download` to a
   feature both enable.

## 8. Testing

1. **The list's completeness.** For each document of the list, typeset
   it with nothing but the bundle visible and no network, and compare
   with lualatex on the full tree with `cargo xtask oracle`. The
   oracle's `--engine` takes a wrapper that runs retex in `bwrap` with
   `/usr/share/texlive`, `/usr/share/texmf` and the TL installations
   hidden by empty `tmpfs` mounts, `--unshare-net`, `--clearenv`, and
   `RETEX_BUNDLE` pointing at the archive. The reference is lualatex of
   the same TeX Live as the bundle's source, so the bundle is built
   from it (`--from installed`) for this test.
2. **A check done for this note** with TL2026's lualatex in place of
   retex: the core tree extracted, `ls-R` generated, the format built
   inside the sandbox from the bundle only (6 860 238 bytes, 0 errors),
   then each document typeset twice with only the bundle and the
   binaries visible, without network. `article`, `formula`, `tikz`,
   `fragments` and `unicode` gave no errors, and their pages rasterised
   at 100 dpi are identical (MD5 of `pdftoppm` output) to those of the
   full installation. `beamer` stopped at `beamer.cls' not found`,
   and the T1 document at `ec-lmr10 ... not loadable`, as expected.
3. **Determinism**: `retex bundle --locked` twice gives the same
   SHA-256, and the same as the lock.
4. **Size**: `cargo xtask ci` fails when core's archive exceeds
   9.8 MB (a 0.2 MB guard below 10 000 000 bytes).
5. **Search order**: unit tests in `retex-texlive` for the table of
   section 7 (the selection is already tested this way in `year.rs`).
6. **Channels**: the `deb` job installs `retex-data` and runs
   `debian/tests/typeset` in a container without TeX Live; the wheel
   job runs a Python build with `retex[bundled]` and no TeX Live.

## 9. Channels

**crates.io (`retex-data`).** A crate with `src/lib.rs` exposing
`ARCHIVE: &[u8]` (`include_bytes!`), `YEAR: u16`, `SHA256: &str`,
`PACKAGES: &[(&str, u32)]` (name, revision), generated by `retex
bundle --crate DIR`. Core fits the 10 MB limit (section 3). The
archive is not in git (section 6), so the release job writes it into
the crate directory before `cargo publish -p retex-data` (with
`--allow-dirty`, or with the file named in `include`; to check with
`cargo package --list`). crates.io keeps every version: a refresh
publishes a new one of about 9.5 MB, and yanked versions stay
downloadable for lock files. The papers archive (81 MB) would need the
crates.io team to raise the limit for the crate, which they do on
request by mail to the registry's help address, to our knowledge;
as papers is not distributed, there is no need to ask now.

**PyPI (`retex-data`).** A pure-Python wheel (`py3-none-any`), one for
all platforms, holding the archive (9.5 MB; the extracted tree zipped
would be 15.3 MB) and a module that gives its path. PyPI's limits are
100 MB per file and 10 GB per project (an increase is requested
through an issue on PyPI's support repository after a first release
under the limit). `retex`'s `pyproject.toml` gains
`[project.optional-dependencies] bundled = ["retex-data>=2026,<2027"]`.
Ten yearly releases and their refreshes stay far below 10 GB.

**Debian (`retex-data`).** A second binary package, `Architecture:
all`, version `2026.0.0-1`, built from the archive: it installs the
extracted tree into `/usr/share/retex/texlive-2026/` (the `.deb` is
xz-compressed, about 9.5 MB). `retex` gets `Suggests: retex-data`.
Constraints:

- `debian/copyright` must name every package's copyright and licence:
  generated from `MANIFEST.toml` in DEP-5 form by `retex bundle`.
- The lintian gate fails on any tag not overridden. Tags to expect,
  each to be fixed or overridden with a reason:
  `font-in-non-font-package` (Latin Modern, AMS fonts),
  `duplicate-font-file` (the same fonts are in `fonts-lmodern` and
  `texlive-fonts-recommended`), `extra-license-file` (`LICENSES/`),
  and probably `package-contains-documentation-outside-usr-share-doc`
  (`README` runfiles). None of these was checked with lintian yet.
- The package is for retex's own releases, not for the Debian archive:
  Debian discourages embedded copies of packaged software, and its
  policy wants the preferred form for modification (`.dtx` files) in
  the source package, which the bundle does not carry. A Debian or
  Ubuntu system has TeX Live packages, and retex uses them.
- `retex-data` changes once a year or at a refresh, `retex` at every
  release: they are separate source packages, or one source package
  whose `retex-data` version is set independently.

**Release downloads.** The archive and its `.sha256` go to the generic
package registry under `retex-data/<version>/`, and the release gains
an asset link ("TeX Live 2026 packages for use without TeX Live").
A user unpacks a release binary and places the archive beside it, or
sets `RETEX_BUNDLE`.

**The release CI job.** A job `bundle` on tags `retex-data-<version>`
(the data's own versions, independent of retex's):
`retex bundle bundles/core.txt --locked` with the container cache, the
checksums compared with the lock, the sandboxed oracle run of section
8, then upload to the package registry, the `deb` and wheel builds of
`retex-data`, and the crate's publication. retex's own release only
links the current `retex-data` version.

## 10. Decisions on the open questions

1. Beamer is not in core (reversed in 2026.3.0, see the update of
   2026-12-28 in section 3).
2. Hyphenation: English only (`hyphen-base` and `hyphen-english`).
3. Latin Modern's Type 1, AFM and PFM files (and its TFM files) are
   left out of core. The manifest names `lm`'s revision and the
   repository with its complete containers.
4. Core is built in CI from the list and lock in git (section 6).
5. T1 documents get Latin Modern's Type 1 fonts by download when
   online; there is no `retex-data-lm`.
6. The measurement scripts stay outside the repository; `retex bundle
   --sizes` gives the per-package sizes of section 3 for any list.

## 11. Implementation (2026-11-26)

### What exists

- `retex-texlive::bundle` (`crates/retex-texlive/src/bundle/`): the
  list format (`list`), the lock (`lock`), the small TOML subset of the
  manifest and lock (`toml`), the extra fields of tlpdb entries
  (`entry`), extraction (`read`, feature `archive`) and making (`make`,
  feature `download`). `Selection::choose_with_bundles` in `year.rs`
  implements the table of section 7, with unit tests.
- `retex bundle LIST [--year] [--from URL|installed] [--containers DIR]
  [--lock FILE] [--locked|--relock] [--out DIR] [--name] [--licences DIR]
  [--sizes] [--message-format=json]` (`crates/retex-cli/src/bundle.rs`).
- The search order, extraction and use in `crates/retex-cli/src/bundles.rs`
  and `texlive.rs`; `Retex::texlive`, `Retex::downloads` and
  `Retex::bundle`; the guide's chapter `texlive`.
- The crate `crates/retex-data` with the list `core.txt`, its documents
  `core/`, the lock `core.lock`, the generic licence texts `licenses/`,
  and a `build.rs` that includes the archive when it is in the crate's
  directory; the cargo feature `bundled` of `retex`.
- `cargo xtask bundle-check [ARCHIVE] [--online]`, the sandboxed test of
  section 8, on the archive of `core.lock` (see "The pdftex incident"
  below).

### Differences from the proposal

- **Where the lists are.** `crates/retex-data/` instead of `bundles/`,
  so that the published crate carries its list and lock, and `build.rs`
  reads the constants from the lock.
- **The manifest** has no `tar-sha256` (a file cannot hold the checksum
  of the tar it is in), no `retex-bundle` version and no tlpdb checksum
  or date: each would change the tar with every retex release or every
  day of tlnet, and `--locked` could never match. The lock has the
  tlpdb's URL and SHA-512, the tar's and the archive's SHA-256 and the
  archive's size.
- **The bundle's database.** `tlpkg/texlive.tlpdb` holds, for each
  package, its entry reduced to the name, revision, container,
  licence, `execute` lines and run-time files, the excluded ones
  included, and a fixed `00texlive.config` (`depend release/YEAR`;
  tlnet's has a revision that changes daily). retex reads it to find
  files of the bundle after an installed TeX Live, and to name the
  package of an excluded file offline ("`ec-lmr10.tfm` is in the TeX
  Live package `lm`, which retex's bundle retex-core-2026 has only in
  part"). It costs about 25 KB compressed.
- **The recording.** retex's `-recorder` file and every file found by
  its kpathsea, written to the file `RETEX_RECORD_FILES` names (one
  write per line, so that forked passes can share it). The format is
  rebuilt in the first document's run so that its files are recorded.
  Files recorded in a tree of another state of the year are mapped by
  their area (`tex/latex`, `fonts/tfm`) and name when their path is in
  no package: `nameref.sty` moved from `hyperref` to a package of its
  own in tlnet after the installed TeX Live 2026 was made.
- **63 packages, not 64.** The documents reach `nameref` (new), and
  neither `lualibs` nor `fontname`: retex's luaotfload is native and
  does not load lualibs, and retex reads no `texfonts.map`. Core is
  therefore for retex only; lualatex cannot run from it.
- **retex-data is a path dependency with a version**
  (`path = "../retex-data", version = "2026.0.0"`): crates.io resolves
  the version, the workspace the path. A build from a Git checkout has
  no archive unless `retex bundle crates/retex-data/core.txt --locked
  --out crates/retex-data` made it; `retex_data::available()` is then
  false and retex looks for bundles elsewhere. `build.rs` refuses to
  build a package (`Cargo.toml.orig` present) without the archive.
- **The download tree beside a bundle** keeps its own font map
  (`texmf-var/fonts/map/pdftex/updmap/pdftex.map`), which the PDF
  writer reads for the Type 1 fonts of packages downloaded there; the
  bundle's map already has `lm.map`'s lines.
- **The format** of a bundle tree is in
  `<cache>/<version>/fmt/<key>/`, with `key` a 64-bit hash of the
  bundle's `MANIFEST.toml`, so that a tree installed by a package
  manager (no archive checksum) gets a key too.
- **In-process builds**: the first `Retex` build of a process chooses
  the TeX Live; a later build with other `texlive`, `downloads` or
  `bundle` values fails with `Error::InvalidArgument` (section 7, item
  3, first option).

### Measurements

On the maintainer's machine, with a debug build of retex (the `dev`
profile, optimized):

| | |
|---|---:|
| core: packages, files | 63, 3055 |
| tar | 47 114 240 bytes |
| archive (lzma-rust2, preset 9) | 9 668 508 bytes |
| the same tar with `xz -9` / `xz -9e` (liblzma 5.8) | 9 688 728 / 9 635 300 bytes |
| `retex bundle core.txt` (five documents, fetching from tlnet with a container cache) | 292 s, 0.91 GB peak |
| `retex bundle core.txt --locked` (containers cached) | 158 s, 0.90 GB peak |
| two `--locked` runs | the same SHA-256 (`80340ce1…`) |

The archive leaves 331 492 bytes below 10 000 000. Most of the time of
`retex bundle` is the xz compression of 45 MB at preset 9. The
`.crate` of retex-data is 9 723 416 bytes; the wheel of the Python
package retex-data 9 674 544 bytes.

Using it: a first run of `unicode.tex` with the bundle compiled in
(feature `bundled`), in a sandbox without TeX Live, took 10.9 s and 193
MB (extraction about 1.6 s, the format 5.2 s, two passes); the next
runs need neither.

### The offline check

`cargo xtask bundle-check` with a bundle made by `retex bundle
core.txt --from installed` from the installed TeX Live 2026 (62
packages: there `nameref.sty` is still in `hyperref`; 9 662 756 bytes),
and that TeX Live's lualatex as the reference: the five documents of
`core/`, typeset by retex in `bwrap` with only the archive, gave the
same PDF fonts and 0 differing pixels at 300 dpi. Their logs differ
only where TeX breaks lines, since the bundle's tree is at another
path (the check passes `--no-log` to the oracle, and the log normalizer
maps `…/bundle/<key>/texmf-dist` to `<TEXMFDIST>`). `checks/t1.tex`
offline wrote a PDF without its text fonts and ended with errors such
as

```
error: font `ec-lmr10` not found
  | ec-lmr10.tfm is in the TeX Live package `lm`, which retex's bundle
  |   retex-core-2026 has only in part
  | help: connect to the network: retex then downloads the TeX Live package `lm`
  |       or install it now: `retex packages install lm`
```

and with the network it downloaded the package database and `lm`
(11.9 MB) and typeset in 8.9 s. Against Debian's TeX Live 2025
lualatex, the tlnet bundle gave identical pages for four of the five
documents (the fifth differs by 264 pixels, from TikZ's versions).

### The pdftex incident

A lock made from tlnet lacked the package `pdftex`. LaTeX 2026 reads
`glyphtounicode.tex` (in `pdftex`) with `\file_get:nnN` when its format
is built and puts the contents in `\everyjob`; without the file the
variable is `\q_no_value`, an expl3 quark (a macro whose replacement
text is itself), and every job expanded it forever before reading its
first line. The program embedding retex hung at full CPU without a log.
Three things let it through:

- **The recording ran in another kernel.** The documents were typeset
  in the installed TeX Live (2025 on the machine that made the lock),
  whose `latex.ltx` does not read `glyphtounicode.tex` under LuaTeX at
  all. The packages of a bundle come from the year's repository, so the
  recording now runs there: `--tl=YEAR`, the installed TeX Live hidden
  (`TEXMFCNF` set to an empty directory), no bundle (`RETEX_BUNDLE=none`),
  and retex's own tree of the year downloading from the bundle's
  repository (`RETEX_REPOSITORY` for `--from`). The files read in that
  tree, which is in the recording's cache, are kept, the format's build
  included (a run there downloads `pdftex` "for glyphtounicode.tex").
  `--from installed` still records in the installed TeX Live, which is
  then of the bundle's year.
- **Nothing typeset with the archive before the lock was written.**
  `retex bundle` now typesets the list's documents with the new archive
  alone (an empty `TEXMFCNF` directory, `RETEX_BUNDLE` the archive,
  `--offline`, a new cache so that the format is built from it, an
  empty `HOME`, no other variable), each within `--timeout` seconds
  (600), and writes no lock when one fails; with `--locked` it fails.
  On the archive of the lock before the fix, each document fails with
  "Macro \q_no_value expands to itself", after the warning that the
  format is broken.
- **bundle-check ran on another archive.** It was given an archive
  made `--from installed`, which still had `pdftex`. Without ARCHIVE it
  now makes the lock's archive with `retex bundle --locked`; an ARCHIVE
  given must have the lock's SHA-256 (`--any-archive` overrides). Its
  runs of retex have a time limit (`timeout` around `bwrap`, 300 s).

The engine's side (an error for a self-expanding macro, the watchdog
for expansions without progress, the check of a format's `\everyjob`
with the files the build did not find, the log written as the run
goes, `Retex::timeout`) is described in `docs/design/cli-ux.md`,
section 14.

### What remains

- **The Debian package `retex-data`** (section 9): not written. It
  needs a source package of its own (its version is the data's), with a
  `debian/rules` that unpacks the archive into
  `/usr/share/retex/texlive-YEAR/` (retex finds trees there), a
  `debian/copyright` generated from `MANIFEST.toml` in DEP-5 form (one
  `Files:` stanza per package, its licence identifiers mapped to SPDX
  names), the lintian overrides of section 9 checked with the deb job's
  strict gate, and a `deb` job step that installs it in a container
  without TeX Live and typesets `core/`.
- **The release CI job** `bundle` is written (`.gitlab-ci.yml`) and not
  run: whether `bwrap` works in GitLab's container runners (user
  namespaces) is not known; without it, `cargo xtask bundle-check`
  stops with an error, and the step would have to go.
- **Publishing**: retex-data 2026.0.0 must be on crates.io before the
  next `cargo publish` of retex (its optional dependency must resolve);
  `RELEASING.md` has the steps.
- **`tree.rs` sharing the list format** (section 6): `web/tree.txt` is
  unchanged, and the browser's tree still takes directories.
- **The `papers` list**: not written; `include`, `dir` and the
  `class`/`package` documents are tested on small lists only.
- **`retex bundle` without a container cache on a moved tlnet**: a
  locked revision that tlnet no longer has is taken from `--containers`
  only; the snapshot service and `--from-archive` of section 6 are not
  implemented. Before it fetches any container, `--locked` compares
  each package's revision and container checksum in the repository's
  tlpdb with the lock's; when they differ and `--containers` does not
  have the locked container, the build stops at once and names the
  packages (`lock r73984, repository r74120`). A container whose
  checksum is not the lock's is never used.
