# retex-highlight's data files and their provenance

Both files are written by `tools/minted/gen-data.py` from Pygments 2.19.1,
the copy TeX Live 2025's latexminted bundles, through its public API only
(clean-room rule, see CONTRIBUTING.md): what the API returns, not its
source.

* `styles.txt`: for each style of `pygments.styles.get_all_styles()`, the
  token definitions that
  `LatexFormatter(style=name, commandprefix='PYG').get_style_defs()`
  returns, in a short form (`src/style.rs` writes them back, and the
  script checks that the short form gives back each line).
* `lexers.txt`: the aliases of every lexer of
  `pygments.lexers.get_all_lexers()`, one lexer per line: the names minted
  accepts for a language.

The expected outputs of the tests (`tests/data/*/*.minted`) are what TeX
Live's latexminted writes for the fixtures (`tools/minted/oracle.py`).
