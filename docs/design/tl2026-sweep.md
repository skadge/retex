# TeX Live 2026 sweep

Every package of TeX Live 2026 whose documentation (or examples) ships
with its source, compiled by retex; what fails with retex compiled by
TeX Live 2026's `lualatex` as well, to tell retex's failures from the
documents' own. Run in November 2026 on main at `aed9192`
(1.7.0-beta.2), with the scripts of `tools/tlsweep/`.

## How

The scripts work in a directory of their own (`TLSWEEP_DIR`; the TeX
Live tree is `TLSWEEP_TEXLIVE`), here on the backup drive.

- `fetch.sh FILE`, run from that directory for each `*.doc.tar.xz` and
  `*.source.tar.xz` of tlnet's archive (6833 files): unpacks the
  package's documentation and sources under `src/<package>/` (5.5 GB).
- `sweep.py`: for each PDF of a package's `doc/` tree whose source is
  found (a `.tex`/`.ltx`/`.dtx`/`.fdd` of the same name next to it, else
  in the package's source tree), the doc and source directories are
  copied into a fresh directory and the source compiled by retex
  (default mode, 600 s, 16 GB address space). A document retex fails on
  is compiled by `lualatex -interaction=nonstopmode -halt-on-error`,
  one pass. Results go to `results.jsonl`, one line per document; a
  run resumes where it stopped.
- `summarize.py`: the report, the retex-only failures grouped by their
  first error.
- `recheck.py`: compiles again, with another retex, the retex-only
  failures whose first error matches a pattern (to confirm fixes).

Caveat: the lualatex comparison is one pass and runs no index or
bibliography tool, while retex runs makeindex, BibTeX and biber itself.
A document whose index or bibliography is broken fails with retex but
"compiles" with one-pass lualatex; see the false positives below.

## Results (`aed9192`)

| | documents |
|---|---|
| documents (of 4049 packages) | 8130 |
| compile with retex | 4314 (53.1%) |
| fail with retex and lualatex | 3205 |
| **fail with retex only** | **611** (451 packages) |
| retex panicked | 0 |
| retex timed out (600 s) | 121 (52 time out with lualatex too; 22 compile with it) |

Most documents that fail with both need XeLaTeX or pdfLaTeX (fontspec
fonts, `\pdf…` primitives, Ghostscript), files missing from the
package's tree, or other tools.

## Fixed for 1.7

| problem | documents | commit |
|---|---|---|
| makeindex rejecting entries (doc + hyperref) was an error, not a warning | 172 | `9e5f9c0` |
| `token.new(nil, …)` (lua-unicode-math, 3 groups of packages) | 129 | `e7cbe8f` |
| minted 3.8 asks for latexminted 0.7.0 | 73 | `862d08d` |
| luatexja's `psft:` fonts (`fonts.definers.analyze`) | 56 | `dfcaa5e` |

Rechecked with these: 390 of those 430 documents compile; the others
fail on the next problem (below).

Then, each a few documents:

- `\pdfextension obj file` of a file the document just wrote in
  `.retex/` (pdfx, xmpincl, zugferd, tagpdf: 7);
- writes in retex's own `.retex/<job>` directory refused for its dot
  (markdown's cache: 5);
- `\directlua <number> {…}` (texosquery, tex-locale, datetime2: 6);
- `tex.sp("1in")` leaving a `\relax` in the input after a used-up macro
  (lua-widow-control loaded by expl3's `\lua_load_module:n`: 5);
- `token.unchecked_put_next` (luabidi, reledmac, na-cover: 4);
- lualibs' `table.getn` (piton, nicematrix, witharrows, cartonaugh,
  lualinalg: 8);
- `\csname ^^^^ffff<char>\endcsname` as the active character
  (lua-unicode-math's operators: 6);
- `\inputminted` of a file in the TeX tree (3);
- biber: unbraced values that are not numbers are macro names (2);
- `tex.setmathcode` / `tex.setdelcode` with the parts as separate
  arguments (correctness).

## After the fixes (`a3a5163`)

The 594 retex-only failures with an error message, compiled again:
441 compile, 152 fail, 1 times out. Of the 152, 51 are the false
positives below, so about 100 documents remain retex's to fix
(17 timeouts without a message were not rechecked).

## False positives

Byte-identical to what TeX Live's makeindex writes; `lualatex`,
`makeindex`, `lualatex` fails the same way (checked by hand):

- the 39 datetime2 language modules (`\hdclindex{…}{…}{…}` in their
  `.ind`: "Use of `\hyper@link@` doesn't match its definition");
- glossaries of answers, babel-greek, eledmac, ledmac, pracjourn,
  vmargin, revtex's ltxdocext ("`\verb` ended by end of line").

The same with BibTeX: translation-europecv's four CV templates
("`\item` outside a list" from their `.bbl`, as with `bibtex`).

## For 1.8

- **lualibs.** lualatex loads lualibs with luaotfload; retex adds its
  functions one by one (`table.copy`, `table.swapped`, `table.getn`,
  `utf`). Packages call others: `utilities` (luatexko), `table.append`
  (luadraw), `templates` (odsfile), … Loading lualibs itself, lazily on
  the first missing name, would close the group.
- **`unicode.utf8.find/match/gmatch/gsub`** (slnunicode patterns):
  selnolig, cstypo, impnattypo, lua-check-hyphen, uninormalize,
  lua-typo (~15 documents).
- **Lua identifiers with bytes ≥ 0x80**: LuaTeX's Lua accepts them
  (`{ “ = 0x22 }`, luaquotes, ukbill); retex's vendored Lua 5.3 needs
  `LUA_UCID`, which mlua's `vendored` build does not set.
- **Missing libraries and functions** (complete list from comparing
  `luatex -ini` with retex: `lua-api-missing-in-retex.txt` next to the
  results): `pdfe` (newpax, rpgicons), `font.setfont` (typewriter),
  `fontloader.open` (mfb-oldstyle, intexgral), `img` and `pdfscanner`
  as globals, `tex.*` synctex and box-resource functions, …
- **luatexja/ctex "attempt to double-free whatsit node"**:
  circledtext, chinesechess, joinbox, pascaltriangle, suanpan-l3.
- **`token.create(name).mode` of a macro** is 0 in retex (a reference to
  the macro in LuaTeX), so a token made from it is not the macro.
- **minted's `rangeregex`** (minted's own manual).
- **sf298**: "Missing number" at shipout (totpages + afterpage +
  geometry); not reduced yet.
- ~~Accessibility checks of documents that tag themselves~~: not a
  problem. Their "no title" error came after the document's real first
  error (tagpdf's `ex-AF-file`, babel-french's `frenchb3`, both fixed
  since); on its own it is reported but the build succeeds (exit 0),
  and `--compat` does not run the checks at all.
- **Timeouts**: 22 documents lualatex compiles in less than 600 s
  (circuitikz and datatool manuals, spath3, tocloft, zref, …).
