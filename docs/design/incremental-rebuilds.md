# Design: incremental rebuilds (P4)

`--watch` rebuilds a document when one of its files changes. Since 1.0 it
skips the preamble: the process forks when LaTeX begins the document,
and each rebuild continues from that snapshot (`retex-cli/src/snapshot.rs`).
P4 reuses the pages too: the pages before the edit (step 1), then the
pages after it (step 2); both are done.

For the 30-page proposal, one pass takes 4.2 s: 1.7 s of preamble, about
0.2 s inside `\begin{document}`, and 2.25 s of pages, about 75 ms each,
with a few heavier ones (0.65 s for a page of figures, 0.2 s for the
bibliography). A rebuild from the preamble snapshot takes 2.5 s.

## Step 1: page checkpoints (done)

Once `\begin{document}` is done (when the document's file goes on to its
next line), and after each page is shipped out, the pass forks
(`Engine::page_hook`, `retex-cli/src/pages.rs`). The child is the
checkpoint: it waits; the parent goes on with the pass. After an edit,
the build resumes from the last checkpoint that is still valid.

- **Validity**, as for the preamble snapshot: every file read so far and
  closed must be unchanged (by content hash), the files being read must be
  unchanged up to the point read (`Engine::reloaded_inputs`), and every
  file written so far must still start with what was written. The `.aux`
  file is read at `\begin{document}`, so a checkpoint is valid only if the
  pass that took it read the `.aux` file it wrote, that is, if it was the
  final pass of its build. An edit that changes the `.aux` file (page
  numbers, labels) is followed by a pass from the preamble snapshot, as
  before.
- **Outputs**: the PDF, the log and the `\write` files are flushed at the
  checkpoint and cut back to their length there when a pass resumes. PDF
  page streams are compressed on worker threads; the checkpoint waits for
  them without writing them (`PdfWriter::settle_deferred`), so the file
  does not depend on where checkpoints were taken. SyncTeX data is kept
  in memory until the end.
- **Coordination**: the process holding the preamble snapshot listens on a
  Unix socket in Linux's abstract namespace (nothing is left in the file
  system). Each checkpoint connects, gives its pass and page, and waits for
  a command; a pass resumed from a checkpoint sends its result through a
  connection of its own. To resume, the holder bisects: a checkpoint asked
  checks its own validity, and validity only goes from valid to invalid
  along the document, so about five checks find the last valid one (each
  rereads the files read so far, about 10 ms). The holder drops the
  checkpoints after the one used, and all of them when a pass starts from
  the preamble snapshot; a checkpoint whose connection closes exits.
- **Spacing**: a checkpoint costs the pass 10 to 30 ms, in the fork and in
  the memory pages copied afterwards (Lua's collector touches its whole
  heap). Measured on the proposal, a whole pass takes 0.33 s more with
  checkpoints at least 50 ms apart, 0.22 s at 150 ms and 0.19 s at 300 ms;
  the default is 150 ms (`RETEX_CHECKPOINT_MS`).
- **Memory**: checkpoints share their memory with each other until one of
  them changes a page: 350 MB in all for the 9-page ACM article.
- **Limits**: only with `--watch`, on Linux, and not with
  `--output-format=svg` (the SVG file replaces the PDF a resumed pass
  would continue).

Results (release build, rebuild time as reported, PDF compared byte for
byte with a fresh build of the edited document: identical in every case):

| document | edit on | from | rebuild | without checkpoints |
|---|---|---|---|---|
| proposal (30 pages) | page 29 | page 26 | 0.5 s | 2.5 s |
| | page 9 | page 8 | 1.8 s | 2.5 s |
| | page 2 | `\begin{document}` | 2.7 s | 2.5 s |
| ACM article (9 pages) | page 6 | page 5 | 1.3 s | |
| | page 3 | page 2 | 1.5 s | |
| ACM article (3 pages) | page 2 | page 1 | 0.3 s | |

An edit near the start costs a little more than without checkpoints (the
checkpoints taken again on the way). Found on the way: the preamble
snapshot fired at the first expansion of `\document`, which auxhook
(loaded by zref and mdframed) does in the preamble to patch it, so every
rebuild ran most of the preamble again (4.1 s instead of 2.5 s for the
proposal); the snapshot now waits for the document's own file.

## Step 2: converging runs (done)

After an edit, the build resumes from the last valid checkpoint as in
step 1; the previous build's checkpoints after it stay, as its state at
their pages. At each of those pages the resumed pass compares the
fingerprint of its state with theirs (`Engine::fingerprint`,
`retex-engine/src/fingerprint.rs`). From the first page where they agree,
the previous build's output is what the resumed pass would write: the
PDF is written at once from the two builds, the resumed pass goes on to
the end under another name to check it, and replaces it if they differ.

- **Fingerprint**: the input still to be read (what follows the point
  read in each file, not the line numbers, which an edit shifts), the
  meanings, the registers and code tables, the save stack, the semantic
  nest, the page builder, marks, conditionals, the engine's PDF state, and
  the backend's: the objects allocated and written (not where), the
  object stream being filled, the streams waiting to be written, the
  fonts and images in use (not the glyphs used so far). Node lists are
  hashed by structure, hash maps in key order. Not covered: the Lua state.
  About 20 ms: the code-table pages and macros of the preamble are hashed
  once, at the preamble snapshot (each hash kept with a reference to its
  object, so that it cannot change in place or be freed).
- **Splicing**: each pass also forks a final checkpoint when it is over,
  before its PDF is finished. Before a resumed pass changes the file, it
  keeps the file's content. At a match, the resumed pass gives its file a
  second name and goes on writing it there, and sends what it wrote so
  far (`retex_pdf::Prefix`: length, where each object is, glyphs used). The
  final checkpoint writes the new prefix followed by its own output from
  the checkpoint's position at that page, moves the objects written after
  it by the difference in length, merges the glyphs used, finishes the PDF
  (and nothing else: the log and the other files come from the resumed
  pass) and replaces the PDF file with it.
- **Checkpoints before the one used** take the text the resumed pass reads
  (`RELOAD`), since the output after their pages is made from it from now
  on: else an earlier edit further on would keep them from ever matching.
- **Fonts**: a spliced PDF embeds the glyphs used by both builds; if the
  edit removed the last use of a glyph before the match, it has one more
  than a full build, and the check replaces it.

Results on the proposal (release build; every final PDF identical to a
fresh build, every spliced PDF identical to the rebuild's own):

| edit on | PDF written after | full rebuild |
|---|---|---|
| page 2 | 0.6 s | 2.7 s |
| page 15 | 1.1 s | 1.9 s |
| page 29 | (no match before the end) | 0.6 s |

The match can come late: scratch registers that keep a value set near
the edit (LaTeX's `\@savsf` after a `\label` in running text) differ
until both builds set them again; and checkpoints are 150 ms apart, so
the first comparison may be pages after the edit.

## Later

In the browser, where there is no `fork`, the preamble snapshot is a
memory image of the WebAssembly module (`docs/design/browser.md`, step
5); page checkpoints could be too, at the top of the main loop after
each shipout.

A preview server for `--watch`, pushing changed pages to a browser (the
SVG output can draw them). Edits that change the `.aux` file: the next
pass starts from the preamble snapshot and could converge with the pass
before it the same way. Stopping the resumed pass at the match, once the
samples and suites show the fingerprint reliable enough.

## Compared with Typst's memoization

Typst (`docs/design/typst.md`) caches its work across compilations with
comemo: evaluating a module or laying out a paragraph is mostly a pure
function of its inputs, comemo records what each call reads (files,
fonts, styles), and a call whose inputs did not change returns its
cached result, at a fine granularity. TeX is one machine with global
mutable state (meanings, registers, code tables, the save stack, the
page builder, open files, PDF objects), which any macro or Lua callback
may read and change: there is no pure unit smaller than the state
itself. Steps 1 and 2 give TeX documents the same outcome at the
granularity of pages: the state is checked as a whole, by its
fingerprint, where Typst checks each call's inputs.

Possible next steps, with an estimate of their cost:

| step | effort | gain |
|---|---|---|
| stop the resumed pass at the match | small, once the fingerprint has proved reliable on the samples and suites | less work per rebuild; the PDF comes as early as now |
| converge after edits that change the `.aux` file (they start from the preamble snapshot today) | moderate | edits that add a section or a citation become fast too |
| page checkpoints in the browser, as WebAssembly memory images | moderate | the same rebuild times in the browser editor |
| a cache of line breaking, by the paragraph's content and parameters | moderate, 1,000 to 2,000 lines with its invalidation | small: line breaking is a few percent of a pass, macro expansion most of it |
| Typst-style memoization of expansion: record what a stretch of the document reads, replay what it changes | large: every primitive records its reads; Lua, `\write` and the numbering of PDF objects are not pure | a finer granularity than pages, beyond what convergence already gives |

The first two extend what exists and are the ones worth doing first;
the last is not worth its cost while convergence works.
