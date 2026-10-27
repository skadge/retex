# Using retex

```sh
retex paper.tex
```

retex runs the passes the document needs and reports what went wrong, with
its location in the source:

```text
error: undefined command \textbff
  --> paper.tex:3:6
  |
3 | Some \textbff{bold} text.
  |      ^^^^^^^^
  │ help: did you mean \textbf or \textbar or \textsf?

warning: undefined reference `sec:result`
  --> paper.tex:4:27
  |
4 | See Section~\ref{sec:result}.
  |                           ^
  │ help: did you mean `sec:results`? (\label{sec:results} in paper.tex, line 3)

✗ paper.pdf · 1 page · 7 KB · 0.21 s (2 passes) · 1 error, 1 warning · log .retex/paper-1a2b3c4d/paper.log
```

Errors come first, then warnings; a long list is cut short (the log has
everything), and many layout warnings (lines too wide, stretched
spacing) are shown on one line each (`--verbose` shows them all in
full, with the passes run). `-q` shows only the errors. What the document itself writes to the
terminal (`\typeout`, `\message`) or shows (`\show`, `\showthe`) is
listed first, as notes with their line. Through a pipe,
the last line is a sentence (`retex: wrote paper.pdf with 1 error and
1 warning (1 page, 7 KB) in 0.21 s, 2 passes; log in …`).

retex does not stop at errors: it reports them all and finishes the
build, so the passes that settle the references run too
(`--interactive` brings back TeX's error dialog). On a terminal it shows
the pass and the pages done so far while it runs. After the
build it may print a few hints about the source, such as `$$ … $$`
display math or a `\label` placed before its `\caption`; `RETEX_HINTS=0`
turns them off.

Bibliographies: retex runs BibTeX or biber between passes when their
inputs changed. Both run in process, as retex's own implementations
(the same `.bbl` file as BibTeX 0.99d and biber 2.21, see
[bib.md](bib.md));
`RETEX_BIB=external` runs the installed `bibtex` and `biber` programs
instead.

Indexes: retex runs makeindex between passes when the index entries
changed (with doc's styles for `.dtx` documentation, its change history
included). makeindex runs in process, as retex's own implementation (the
same `.ind` file as makeindex 2.17, see [makeindex.md](makeindex.md)),
and so do the makeindex commands a document runs itself through the
shell escape, as imakeidx does for its indexes (in the compatibility
mode the installed program runs, as with lualatex);
`RETEX_MAKEINDEX=external` runs the installed `makeindex` instead.

Other options:

* `--no-aux-dir` keeps the auxiliary files next to the document, as do
  `-shell-escape`, `-output-directory` and `--compat=lualatex`.
* `retex -synctex=1 paper.tex` writes `paper.synctex.gz` next to the PDF
  for forward and inverse search in editors and viewers.
* `retex --watch paper.tex` stays running and rebuilds when a file the
  document uses changes, starting from the last page before the edit and
  reusing the pages after it once the rebuild has caught up. On a
  terminal each rebuild replaces the previous one's messages, and a
  status line says when it ran, what changed and whether the errors are
  fixed (`--no-clear` keeps everything); Enter forces a full rebuild,
  and `--open` opens the PDF once it is built.
* `--message-format=json` writes the diagnostics as JSON Lines on
  stdout, for editors and other tools; `--message-format=short` one line
  each.
* `--output-format=svg`, `odp`, `odt`, `html` or `md` write an SVG file
  (all pages, the text as text, to edit in Inkscape), an OpenDocument
  presentation, an OpenDocument text document, an HTML file or a Markdown
  file (its pictures in `<job>_files/`) instead of the PDF (see
  [lualatex.md](lualatex.md) and [design/odf.md](design/odf.md)).
* TikZ pictures are cached from build to build (`<cache>/figures`, at
  most 128 MB): a picture whose source and starting state are unchanged
  is replayed instead of typeset, with the same output, so rebuilds of
  documents with many pictures are faster (a quarter to a third on
  TikZ-heavy papers). For now these are the pictures in a paragraph or
  a formula; a picture that starts its own paragraph (alone in a
  `figure`, say), runs Lua code, makes PDF objects (shadings, patterns)
  or gives messages is typeset every time.
  `RETEX_FIGURES=off` turns the cache off, `stats` shows what it does at
  the end of each pass, and `verify` typesets every picture and compares
  it with its record. The compatibility mode does not use it.
* `retex --accessible paper.tex` makes a tagged, accessible PDF
  (PDF/UA-2) with LaTeX's own tagging, for a document that does not ask
  for it, and reports what screen readers would miss: no title or
  language, images and TikZ pictures without alternative text
  (`\includegraphics[alt={…}]`, `\begin{tikzpicture}[alt={…}]`). The
  checks also run for documents with `\DocumentMetadata{tagging=on}`.
  In our tests the PDFs pass veraPDF's PDF/UA-2 profile as lualatex's
  do; tagging changes the layout a little and takes longer, so it is not
  the default.
* `retex profile doc.tex` shows where the time of a pass goes, and
  `retex explain '\section' doc.tex` what a command is and where it was
  defined.
* `retex --help` lists the options; every option of `luatex` is accepted.

## In editors: `retex lsp`

`retex lsp` is a language server (LSP, over stdio). When a `.tex` file
is opened or saved it builds the document and shows its errors and
warnings where they are, with retex's explanations, and its fixes as
quick fixes; the hints about the source (`$$`, `\bf`, a missing tie…)
follow the text as you type, with "Fix all hints" as a source action.
The main file is the one a `%!TEX root = main.tex` comment names, the
file itself if it has a `\documentclass`, or else a `.tex` file with a
`\documentclass` in its directory or above. Builds read the saved files
and write the PDF as `retex main.tex` would. From the last build it
also answers hovers (a command's arguments, package and definition; a
label's number, page and title; a citation's entry), goes to
definitions (a command's, even in the TeX tree; a label; a `.bib`
entry; an input file), finds a label's or a key's references,
completes commands (with their arguments), environments, labels and
citation keys, and gives the outline of sections and links to inputs.

* Neovim (0.11):
  `vim.lsp.config('retex', { cmd = { 'retex', 'lsp' }, filetypes = { 'tex' } })`
  then `vim.lsp.enable('retex')`.
* Helix, in `languages.toml`: `[language-server.retex] command = "retex"`,
  `args = ["lsp"]`, and `language-servers = ["retex"]` for `latex`.
* Emacs (eglot):
  `(add-to-list 'eglot-server-programs '((latex-mode LaTeX-mode) "retex" "lsp"))`.
* VS Code needs an extension that starts it (not written yet).

## As LuaTeX

retex can also run under the name `luatex` or `lualatex`, or with
`--compat=lualatex`: it then behaves as LuaTeX for the tools that drive TeX
themselves (latexmk, l3build), with LuaTeX's terminal output and a single
pass.

