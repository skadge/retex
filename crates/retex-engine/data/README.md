# Engine data files and their provenance

All files here were produced by running the installed LuaTeX 1.22.0
(TeX Live 2025) on test documents written for retex and recording what the
documented Lua API returns (clean-room rule, see CONTRIBUTING.md).

* `luatex-primitives.txt`: for each `tex.extraprimitives(group)` group
  (`tex`, `core`, `etex`, `pdftex`, `umath`, `omega`, `aleph`, `luatex`), the
  primitive names it returns; then `all`, the result of `tex.primitives()`.
* `luatex-cmds.txt`: for each primitive `n`, after
  `tex.enableprimitives("", tex.extraprimitives())`:
  `n token.create(n).cmdname token.create(n).mode token.create(n).command`.
* `luatex-cmdnames.txt`: `i token.commands()[i]`.

Regenerate by running `luatex -ini` on the dump scripts in
`tools/dump-primitives.tex`.
* `luatex-initex-params.txt` — `cmdname name value` for every integer,
  dimension, glue, token-list and direction parameter in IniTeX mode, read
  with `tex.get(name)` (`tools/dump-initex-params.tex`). `day`, `month`,
  `year` and `time` are run-dependent.
* `luatex-node-types.txt`: for each node type, its id, name,
  `node.fields(id)` and `node.subtypes(name)`; then `node.whatsits()` and
  the fields of each whatsit subtype (`tools/dump-node-types.tex`).
* `pdftex-primitives.txt`: pdfTeX's primitive names, observed with the
  installed pdfTeX 1.40.28 (TeX Live 2025) without reading its source:
  `tools/dump-pdftex-primitives.py` collects candidate names (every
  control sequence the TeX Live macro files mention, and LuaTeX's
  primitives) and keeps those whose `\meaning` under `pdftex -ini -etex`
  is the name itself. The one-character primitives (`\-`, `\/`, `\ `) are
  not in the list.
* `pdftex-primitives-retex.txt`: each of those names against retex's
  primitive table: `same` (retex has a primitive of that name), `luatex
  X` (LuaTeX's counterpart, as the macro file `luatex85.sty` defines the
  pdfTeX name), or `new`. Written by the same script.
* `pdftex-initex-params.txt`: pdfTeX's IniTeX values of the parameters
  where they differ from LuaTeX's (`\pdfcompresslevel` 9,
  `\pdfdecimaldigits` 3, the origins at one inch...), observed with
  `pdftex -ini -etex` (pdfTeX 1.40.28) by `\the` and `\number` of each of
  pdfTeX's parameters; set by the pdfTeX identity's IniTeX.
