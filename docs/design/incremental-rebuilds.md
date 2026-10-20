# Design: incremental rebuilds (P4)

`--watch` rebuilds a document when one of its files changes. Since 1.0 it
skips the preamble: the process forks when LaTeX begins the document,
and each rebuild continues from that snapshot (`retex-cli/src/snapshot.rs`).
P4 reuses the pages too: the pages before the edit (step 1, done), then
the pages after it (step 2).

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

## Step 2: converging runs

At each page after the edit, a fingerprint of the engine state would be
compared with the previous build's at the same page: the parameter and
register table, the macros defined since the preamble, the material held
for later pages (floats, inserts, marks), the input positions shifted by
the size of the edit, and the PDF writer's counters. Once they match, the
rest of the previous build is reused: its pages, its `\write` output and
its log.

- **PDF**: pages cannot be spliced as bytes, since font subsets are
  written at the end and objects are numbered in order. The backend would
  record what each page writes (content, annotations, destinations,
  images, glyphs used) and replay it.
- **Lua state** cannot be fingerprinted at a reasonable cost (luaotfload's
  font tables are tens of MB), and packages keep real state there
  (tagpdf, luacolor, lua-ul). So the spliced PDF is a preview: it is
  written at the match, the resumed pass goes on to the end, and the file
  is replaced if the result differs (reported in debug mode, to improve
  the fingerprint). Stopping at the match can come later, once the
  samples and suites show the fingerprint is reliable.

## Later

A preview server for `--watch`, pushing changed pages to a browser (the
SVG output can draw them). Edits that change the `.aux` file could use
checkpoints too if the pass from the preamble snapshot took checkpoints
of its own at the same places and converged with them (step 2).
