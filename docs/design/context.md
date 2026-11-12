# ConTeXt documents (to be decided)

ConTeXt is a macro package of its own, not a LaTeX format. This note asks
what running ConTeXt documents with retex would take. Nothing is decided.
What follows comes from ConTeXt's and LuaMetaTeX's published
documentation, from what retex is, and from first experiments with
Debian's ConTeXt packages; the points marked *to verify* are still open.

## Installed, November 2026

Debian's `context` 2025.09.21 and `luametatex` 2.11.08 packages install
both MkIV (`tex/context/base/mkiv/cont-en.mkiv`) and LMTX
(`.../mkxl/cont-en.mkxl`); `context` and `mtxrun` are LuaMetaTeX under
other names. `context --luatex` does not work there: it hands over to
`luatex --luaonly /usr/bin/mtxrun.lua`, which does not exist. MkIV runs
with LuaTeX when its runner is given by its path:
`luatex --luaonly $(kpsewhich mtxrun.lua) --script context --luatex
--make en` makes the format (2.3 s), and the same with a file typesets
it (a page of text and a formula, checked).

## Two ConTeXts

- **MkIV** runs on LuaTeX. To our knowledge it is frozen: maintained for
  existing documents, without new features.
- **LMTX** (its files have the `.mkxl` extension) is the current ConTeXt.
  It runs on LuaMetaTeX, an engine derived from LuaTeX and developed
  with ConTeXt. LuaMetaTeX has no PDF backend and no font loader of its
  own: ConTeXt writes the PDF and reads fonts in Lua. Its primitives,
  node model and Lua interfaces have grown well beyond LuaTeX's, and its
  MetaPost (with MetaFun) is extended too.

Both are driven by `mtxrun` and its `context` script, a Lua program run
with `texlua` (or LuaMetaTeX itself), which makes the format, runs the
passes and the tools, and keeps its state in a `.tuc` file.

## MkIV with retex

retex reimplements LuaTeX with its Lua interfaces, so MkIV is in reach in
principle. What it would exercise:

- **The Lua interfaces at depth.** ConTeXt drives most of its work from
  Lua: `node`, `token`, `tex`, `lang`, `font`, `callback`, attributes,
  `mplib`. lualatex uses a smaller part of them; retex's coverage is
  tested against lualatex's packages and l3build suites, not against
  ConTeXt. Gaps would show as Lua errors.
- **Fonts.** ConTeXt reads OpenType fonts with its own loader, in Lua,
  and hands LuaTeX font tables through the `define_font` callback; retex
  replaced luaotfload natively, so ConTeXt's loader would run through
  retex's implementation of the callback and the tables (*to verify*:
  which parts of the font table ConTeXt sets that lualatex never does).
- **MetaFun.** ConTeXt's MetaPost macros, through `mplib` and its Lua
  callbacks; retex's MetaPost (`retex-mp`) is tested with luamplib.
- **The runner.** `mtxrun` is a Lua program; `retex --luaonly` runs Lua
  programs as `texlua` does. The runner calls the engine by name (making
  the format with `-ini cont-en.mkiv`, then running passes), so retex
  would stand in for `luatex` (*to verify*: the command lines it uses,
  and whether `--compat=lualatex` output is what it parses).

A first experiment is cheap once ConTeXt is installed: make MkIV's format
with retex, typeset a "Hello world", then ConTeXt's own test documents,
and compare with `context` run on LuaTeX.

The first steps of that experiment (November 2026), with retex as
`luatex` (a link named `luatex` to retex's binary, in a directory of its
own: the runner calls the engine from the directory it was started
from), stop before TeX is reached, in `mtxrun` itself under
`retex --luaonly`:

- `socket.core` and `mime.core` are missing: LuaTeX carries luasocket
  and loads it with `require`. Stand-ins after luasocket's documented
  interface (`gettime`, `sleep`, `newtry`, `protect`, `dns`, and `mime`'s
  encoders) let it go further; retex would provide these modules, with
  the network functions of luasocket or refusals.
- The `texconfig` table is missing under `--luaonly`; LuaTeX documents it
  as always there.

With `socket`, `mime` and `texconfig` in retex (November 2026), the
runner works through: it reads its configuration, hashes the TeX trees
and calls the engine as `luatex --ini --socket --shell-escape
--lua=luat-cod.lua cont-en.mkiv`. Two conditions to reproduce it: retex
must be installed under the name `luatex` in a tree whose `share/texmf`
holds `web2c/texmfcnf.lua` (the runner finds its configuration from the
engine's `selfautodir`, here a copy of the binary in `usr/bin` beside a
link `usr/share` to `/usr/share`), and its caches go to the user's
`texmf-var/luahbtex-cache/context`. The next gaps:

- Run from the runner, the format run stops with "kpse library is
  accessed (key: var_value)": ConTeXt fences off `kpse` in its startup
  script, and something reads `kpse.var_value` after that (*to verify*:
  which part of retex's startup).
- Run directly, the same command reaches TeX and stops in
  `syst-ini.mkiv` at `permitmathobsolete` ("attempt to call a string
  value"), a Lua interface ConTeXt expects of LuaTeX 1.22.

The failures were read from the error messages only (ConTeXt's Lua code
is a third-party implementation, which the clean-room rule keeps us from
reading).

## LMTX

LMTX needs LuaMetaTeX, which is a different engine: a LuaMetaTeX
identity would be a second reimplementation of the size of retex's
engine and Lua interfaces, from LuaMetaTeX's published manual and its
observed output. Much of retex would not serve: ConTeXt writes the PDF
and loads fonts itself, so retex's PDF writer, font loading and outputs
would be bypassed; retex's speed would be its main contribution, and
LuaMetaTeX is fast already. Not worth it unless ConTeXt support becomes a
goal of its own.

## Feasibility

| target | effort | value |
|---|---|---|
| MkIV with retex standing in for LuaTeX | an experiment of days, then the gaps it reveals (Lua interfaces, fonts, MetaFun) | ConTeXt's frozen line; documents written for MkIV |
| LMTX through a LuaMetaTeX identity | a second engine | the current ConTeXt, but little of retex's output side is used |

The MkIV experiment is the useful next step, after installing ConTeXt: it
measures how complete retex's LuaTeX is beyond what lualatex uses.
