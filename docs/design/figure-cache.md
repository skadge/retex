# Figures cached across builds (P5)

Status: design (2026-10-26).

The goal: a TikZ picture that has not changed is not typeset again, in
the next pass or the next build, with exactly the same result and
without `-shell-escape`. That is unlike `\tikzexternalize` and memoize,
which compile each picture as a document of its own through the shell
escape and include the PDF, and which trust the user to say when a
picture changes.

## What is at stake

`retex profile` on the corpus's TikZ-heavy arXiv papers (one pass):

| paper | pass | TikZ/pgf | of the pass |
|---|---|---|---|
| 1901.01952v2 | 1.62 s | 0.73 s | 45% |
| 2312.17519v1 | 1.12 s | 0.37 s | 33% |
| 1403.2150v1 | 1.90 s | 0.63 s | 33% |
| 2102.06148v1 | 1.67 s | 0.50 s | 30% |
| 2007.02459v2 (tkz-graph) | 1.72 s | 0.47 s | 27% |

That includes loading TikZ in the preamble, which the preamble snapshot
already saves in later passes, so a cache saves about a quarter to a
third of these builds. It saves much more where pictures are heavy (large
pgfplots plots, big diagrams), and in the browser editor, where every
build runs from the start (no snapshots without `fork`).

## Design

**What is cached**: a `tikzpicture` environment read from a file, from
`\begin{tikzpicture}` to its matching `\end{tikzpicture}`.

**The key**: hashes of
- the picture's source text (the file's characters up to the matching
  `\end`, nesting counted);
- the state it starts from: the table of equivalents (meanings,
  registers, parameters, codes), the current font, the mode, as the
  fingerprint of `--watch` hashes them (`fingerprint.rs`). The input
  still to be read, the page so far and the semantic nest are not part
  of the key: a picture cannot see them;
- the files it reads (`\input` in a picture), by content.

So typing in a paragraph leaves every picture's key as it was. A changed
macro definition, or a counter changed before a picture that the
pictures after it see, makes them miss, which is exact: their output
could depend on it.

**The value**: what the picture leaves behind once its group ends:
- the nodes it appended to the current list (an `\hbox`, after the
  `\leavevmode` that starts it), with the fonts and images they use by
  name and size, not by number (numbers differ between builds);
- the global assignments it made (local ones end with its group):
  `pgf`'s picture counters, `\pgf@...` resource lists, `remember picture`
  names;
- whatsits in the nodes (`\write` to the `.aux` file, `\pdfsavepos`)
  stay nodes: they act at shipout as they would.

**A hit**: when `\begin{tikzpicture}` is expanded at the start of a
picture read from a file and the key is in the cache, the engine skips
the input to after the matching `\end{tikzpicture}`, runs `\leavevmode`
if the picture started in vertical mode, appends the nodes (fonts and
images loaded or looked up by name), and makes the global assignments.

**What is not cached** (the picture runs as usual):
- pictures that run Lua (`\directlua`, Lua callbacks: graph drawing,
  luamplib): the Lua state is not in the key;
- pictures that create PDF objects (`\pdfextension obj`, `xform`,
  annotations: shadings, patterns, some arrow tips with fadings) or
  write files at once (`\immediate\write`, `\openout`): replaying them
  would need their numbers renumbered;
- pictures inside macro arguments or token lists (`\newcommand` bodies,
  `\foreach` bodies): their source is not a file's text.

The `.aux` file's data is in the key through the macros it defines
(`\r@label`), so a pass that reads new references misses the pictures
that could show them and hits the others.

**Where**: `<cache>/figures/`, one file per picture key (nodes and
assignments serialized), shared by the documents of the user, evicted by
age and size. In the browser, the same files in the browser's storage.

**Checks**: `RETEX_FIGURES=verify` runs every picture and compares its
result with the cache's (nodes and assignments), reporting a mismatch as
an internal error: the corpus runs with it, and the samples and
real-world documents must stay raster-identical with the cache on.

## Steps

1. The recording: at `\begin{tikzpicture}`, the key; at the end of its
   group, the appended nodes and global assignments, and the reasons a
   picture is not cacheable. `retex profile` shows how many pictures of
   a document could be cached and how much time they took (corpus
   statistics before any replay).
2. Serialization of node lists and assignments (fonts and images by
   name), and the cache files.
3. The replay, behind `RETEX_FIGURES=on`, checked with `verify` on the
   corpus.
4. On by default; the browser editor with it.
5. Later: `\tikz` commands, pgfplots' `axis` alone, pictures with PDF
   objects (renumbered), and other expensive environments (`forest`,
   `tikzcd`).
