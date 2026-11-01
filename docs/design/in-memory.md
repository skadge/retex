# Evaluation: an "in-memory" mode for intermediate files

Question: would a default mode that keeps the intermediate files (`.aux`,
`.toc`, `.out`, `.log`, `.bbl`/`.bcf`, `.nav`/`.snm`, `.lof`/`.lot`,
`.idx`, …) in memory instead of writing and rereading them open the door
to performance improvements? `--compat` would keep writing them as
LuaTeX does. This note has the measurements, the candidate
optimisations ranked, the hazards and a recommendation. It is an
evaluation (October 2026); of its recommendations, the cache of
recompressed PDF figure pages (#1) is implemented (`<cache>/pdfpages`,
`PdfImport::with_cache`), and in-process BibTeX (#2) is under way.

Short answer: **no general in-memory mode.** Intermediate-file I/O is
0.1–0.5% of a build and tmpfs is not measurably faster than disk; the
structural wins an in-memory design would aim for are either already
there (hash-based fixed point on in-memory copies, preamble snapshots)
or do not depend on where the files live. The measurements found other,
larger targets; a subset is recommended at the end.

## How passes work today

- The driver (`Driver::run`, `after_pass` in `retex-cli/src/main.rs`)
  reruns until a pass reads what it wrote: every file the pass read is
  recorded with a content hash (`Engine::read_file_recorded`,
  `FileState::read_log`), and every `\openout` stream goes through a
  `RecordingWriter` that keeps a copy of all bytes written in memory
  (`Engine::written_sink`). A pass is final when no file it read differs
  from what it (or a tool after it) wrote; oscillation is detected from
  the hashes of earlier passes. So **the comparison already runs on
  in-memory copies**; the disk copies are only reread by the next pass
  (`std::fs::read` of the whole file, once per `\input`/`\openin`).
- **Preamble snapshots** (`retex-cli/src/snapshot.rs`): the first pass
  forks at `\begin{document}`; every later pass is a new child of that
  snapshot, so the format, Lua, the packages and the fonts loaded in the
  preamble are reused in memory, not reloaded. The snapshot is checked
  against the files read before it (and the files written before it,
  truncated back to their length at the snapshot). Not on Windows or in
  the WASI build (no `fork`): there every pass runs from the start.
- **BibTeX, biber, makeindex** run as external processes between passes
  (`bib.rs`, `index.rs`), only when a hash of their inputs changed
  (`<job>.retex-bib`, `<job>.retex-idx` next to the `.bbl`).
- Intermediate files go to `.retex/<job>-<hash>/` in the default mode
  (not next to the document); the PDF goes to the current directory.
  Nothing calls `fsync`; only caches (font names, kpathsea, PNG rasters)
  and `--watch` splicing use write-then-rename.
- `--watch` adds page checkpoints and converging runs
  (`incremental-rebuilds.md`).

## Setup

Release build of `main` at 2aeafdb (`cargo build --release -p retex`,
own target directory), retex's own cache in a private directory
(format built once beforehand). Documents, copied to a scratch
directory before each run (clean build: no `.retex/`, no `.aux`, no
shipped `.bbl`):

| name | what | pages |
|---|---|---|
| m0 | `tests/gate/m0.tex` | 1 |
| report-ch | `tests/gate/text/report-chapters.tex` | 9 |
| bench-report | `bench/docs/report.tex` (figures, TOC, LOF/LOT) | 127 |
| book | synthetic book: 25 chapters, TOC/LOF/LOT, 150 equations with `\eqref`/`\pageref`, hyperref, makeidx (3000 `\index`) | 213 |
| acm-bibtex | private ACM article, BibTeX | 3 |
| acm-biber | private ACM article, biblatex + biber | 9 |
| proposal | private 30-page EU proposal, biblatex + biber | 30 |
| icml | arXiv 2206.01646 (ICML style, BibTeX) | 30 |
| figs | arXiv 1903.01138 (35 included PDF figures) | 35 |
| scirep | arXiv 2404.01865 (Sci. Rep. class, BibTeX, large images) | 13 |
| beamer | `samples/beamer-presentation` (82 frames, TikZ, minted, `--shell-escape`) | 82 |

The machine was shared with other agents' builds during all
measurements (load 8–15 on 8 cores), so wall times vary by ±10–30%
between repetitions; numbers below are the minimum of 3 unless noted,
and conclusions rely on differences much larger than the noise, or on
counts (syscalls, bytes) that do not depend on load.

## Measurement 1: disk vs tmpfs, and system time

Clean build (as many passes as needed), warm build (rerun on the
converged state: 1 pass) and a single pass (`--passes=1`), wall time in
seconds, with system CPU time (`S`), on ext4 (NVMe) and on tmpfs (RAM):

| doc | passes | clean disk | S | clean tmpfs | warm disk | warm tmpfs | single disk |
|---|---|---|---|---|---|---|---|
| m0 | 2 | 0.13 | 0.04 | 0.09 | 0.09 | 0.07 | 0.06 |
| report-ch | 2 | 0.25 | 0.05 | 0.23 | 0.17 | 0.16 | 0.14 |
| bench-report | 3 | 3.64 | 0.22 | 3.26 | 1.41 | 1.26 | 1.35 |
| book | 3 | 6.57 | 0.22 | 6.29 | 2.41 | 2.19 | 2.24 |
| acm-bibtex | 3 | 2.95 | 0.21 | 2.84 | 1.89 | 1.77 | 1.87 |
| acm-biber | 3 | 11.59 | 0.54 | 10.47 | 4.91 | 4.45 | 4.80 |
| proposal | 3 | 11.79 | 0.40 | 16.90* | 4.38 | 6.17* | 4.14 |
| icml | 4 | 3.93 | 0.22 | 6.38* | 1.40 | 2.12* | 1.35 |
| figs | 3 | 7.25 | 0.18 | 9.60* | 2.61 | 3.24* | 2.65 |
| scirep | 3 | 2.32 | 0.23 | 2.56 | 1.22 | 1.28 | 1.11 |
| beamer | 3 | 26.5 (one run) | 0.50 | | | | |

\* user time rose by the same amount: load from other jobs, not I/O.

- **tmpfs against disk: no difference above the noise.** Where tmpfs is
  faster (3–10%), user time is lower by the same amount; where it is
  slower, user time is higher. Writes land in the page cache either way
  (no `fsync`), and reads of files just written hit the page cache.
- **System time is 2–6% of a build in total**, and that includes forks
  (copy-on-write page faults), thread creation, `mmap`/`madvise` of the
  allocator, the kernel side of reading TeX Live's files and fonts, and
  the external tools. File I/O on intermediate files is a small part of
  it (next section).

## Measurement 2: syscalls on intermediate files (strace)

Clean builds under `strace -f -T -y`, syscalls classified by the file
they touch. "Intermediate" is everything under `.retex/` except the log;
times are inflated several-fold by ptrace and are an upper bound:

| doc | intermediate syscalls | time (strace) | bytes read+written | log syscalls | TeX Live input syscalls | time | bytes |
|---|---|---|---|---|---|---|---|
| book | 741 | 14 ms | 1.8 MB | 25 | 6 181 | 82 ms | 30 MB |
| bench-report | 2 537 | 38 ms | 0.6 MB | 21 | 67 696 | 804 ms | 7 MB |
| acm-bibtex | 1 190 | 21 ms | 0.1 MB | 22 | 38 488 | 508 ms | 77 MB |
| acm-biber | 2 460 | 38 ms | 1.9 MB | – | 60 250 | 711 ms | 124 MB |
| proposal | 2 213 | 40 ms | 2.5 MB | – | 41 952 | 533 ms | 56 MB |
| icml | 1 452 | 26 ms | 0.5 MB | – | 20 711 | 281 ms | 47 MB |
| figs | 1 329 | 23 ms | 0.7 MB | 20 | 8 177 | 117 ms | 32 MB |
| scirep | 1 158 | 19 ms | 0.5 MB | – | 13 939 | 197 ms | 32 MB |

(The intermediate counts include the external tools' own reads of
`.aux`/`.bcf`/`.bib` and writes of `.bbl`/`.blg`.) The intermediate
directory holds 0.1–0.5 MB at the end of a build.

**Intermediate-file I/O is at most 15–40 ms per clean build under
strace, so a few ms in reality: 0.1–0.5% of the build.** The log is
negligible (about 20 syscalls, 0.1–0.2 MB). Even the TeX Live inputs
cost more, and that is unrelated to intermediate files.

Side finding (unrelated to in-memory, but cheap): in bench-report,
60 000 of the 68 000 TeX Live syscalls are `getdents64`/`openat`/`statx`
on `/etc/texmf/tex/generic/config` and its parents (TEXMFSYSCONFIG,
which has no `ls-R`): every failed lookup of an image name
(`figs/photo1.jpg`, tried as `photo1.jpg.tex` and `photo1.jpg` in every
tree) rescans that directory, 288 times per name in a clean build. With
`TEXMFSYSCONFIG` pointing nowhere the pass is not measurably faster
(about 20 ms of system time), so this is a cleanliness item for
retex-kpath (cache directory listings of trees without `ls-R` for the
run), not a performance one.

## Measurement 3: what the preamble snapshot (state kept in memory) already buys

Clean and warm builds with and without preamble snapshots
(`RETEX_NO_SNAPSHOT=1`, which is what Windows and WASI do), wall
seconds, two runs each (machine heavily loaded at this point, so the
absolute numbers are higher than above):

| doc | clean, snapshots | clean, none | saved |
|---|---|---|---|
| bench-report | 4.28 / 4.45 | 5.46 / 5.34 | 20% |
| book | 7.98 / 10.28 | 9.49 / 8.71 | (noise) |
| acm-bibtex | 3.74 / 4.45 | 8.47 / 6.99 | 45–55% |
| acm-biber | 12.55 / 17.35 | 21.07 / 25.20 | 30–40% |
| proposal | 17.49 / 14.92 | 23.41 / 23.50 | 25–35% |
| figs | 8.27 / 8.30 | 10.68 / 9.48 | 12–22% |

This is the "reuse state across passes" benefit an in-memory design
would aim for, and on Linux and macOS it is already there: passes after
the first skip the preamble, fonts, format and Lua initialisation. What
remains in a clean build is the document body, once per pass.

## Measurement 4: where a pass spends its time (`retex profile`)

One pass with the converged auxiliary files present:

| doc | start | preamble | body | end (PDF) | shipping pages (PDF) | Lua | fonts |
|---|---|---|---|---|---|---|---|
| book | 1% | 8% | 90% | 1% | 2% | 13% | 0% |
| bench-report | 3% | 15% | 81% | 1% | 3% | 13% | 2% |
| figs | 3% | 22% | 74% | 1% | **59%** | 4% | 1% |
| scirep | 2% | 42% | 54% | 2% | 7% | 8% | 3% |
| proposal | 0% | 5% | 94% | 1% | 0% | 6% | 3% |
| acm-biber | 0% | 48% | 51% | 0% | 0% | 9% | 3% |
| icml | 1% | 47% | 50% | 1% | 5% | 8% | 2% |

Time spent with an intermediate file on the input stack (book, from
`--stacks`): `.aux` 14 ms (0.4%, the `\newlabel`/`\@writefile` lines
executed at `\begin{document}` and again at `\end{document}`), `.toc`
51 ms, `.lof`/`.lot` 23 ms, `.out` 8 ms, `.ind` 95 ms. Except for the
`.aux`, that is typesetting the table of contents and the index, which
an in-memory representation would not remove. So **replacing the
rereading of the `.aux` by structured data could save at most 0.4% of
a pass**, and only the tokenising part of that.

External tools between passes (wall, one run, from the `.retex/`
directory): biber 1.7 s (acm-biber), 3.9 s (proposal), against clean
builds of about 11.6 s: 15–33% of the build. BibTeX 0.1 s, makeindex
0.1 s. This is Perl start-up and biber's own work, not file I/O; the
native retex-bib work addresses it.

## Measurement 5: what changes between passes

The auxiliary directory after 1, 2, 3 and 4 passes of clean builds
(`--passes=N` from scratch each time), compared:

| doc | pass 1 → 2 | pass 2 → 3 | pass 3 → 4 |
|---|---|---|---|
| report-ch | – | – | – |
| bench-report | aux, lof, lot, toc (page numbers +3: the TOC/LOF/LOT pages exist now) | – | – |
| book | aux (16 lines of 705), idx (54 of 1500), lof, lot; ind appears | – | – |
| acm-bibtex | aux (`\bibcite`), out; bbl appears | – | – |
| figs | aux (page fields of `\newlabel`), out | – | – |
| proposal | aux (446 of 480: biblatex), run.xml; bbl appears | run.xml | – |
| icml | aux (`\bibcite`); bbl appears | aux | – |

In most documents the files written by pass 3 are identical to pass
2's: the last pass is the confirmation that LaTeX's fixed point
requires (it read pass 2's files, which differ from what pass 2 read).
Its PDF is not the same as pass 2's, though (bench-report's TOC shows
page 7 instead of 4), so it cannot be skipped. The changed entries are
mostly consumed early in the document (TOC, LOF, LOT at the front;
citations on the first pages), so a rerun that resumes from a page
checkpoint of the previous pass at the first use of a changed entry
would skip little on these documents (figs: the first changed label is
used on page 5 of 35).

## Measurement 6: PDF work repeated in every pass

The figs paper spends 59% of a pass "shipping pages". `perf` puts 60%
of the pass in `miniz_oxide::deflate::core::compress_inner`: all 35
figures are PDFs whose pages have a `/Contents` *array*, which
`retex-pdf/src/import.rs` decodes, joins and recompresses (as LuaTeX
does), at level 9, on the main thread, again in every pass and every
build. That is PDF work, not intermediate-file I/O, but it is exactly
the "do not redo the output work in passes that are thrown away" item.

Prototype (since implemented as `PdfImport::with_cache`): the compressed joined stream is kept in
retex's cache directory, keyed by the content hash, length and level of
the joined data, as `compressed_png` already does for PNG rasters
(written under a temporary name and renamed). User CPU seconds, three
runs each (wall times were too noisy on the shared machine):

| figs | clean build | warm build |
|---|---|---|
| no cache | 7.6 / 9.3 / 9.6 | 2.7 / 3.3 / 3.9 |
| cache empty at start | 4.6 / 5.7 / 5.4 | 1.5 / 1.6 / 1.3 |
| cache filled | 3.0 / 3.5 / 3.0 | 1.4 / 1.5 / 1.5 |

The PDF is byte-identical with and without the cache
(`SOURCE_DATE_EPOCH` fixed). So **2–3× on clean builds and 2× on warm
builds** of a figure-heavy paper, with a few dozen lines. Within one
build the cache must be shared between passes, which are separate
processes (forks of the snapshot): a disk cache, or a pipe back to the
snapshot holder, not process memory.

## Candidate optimisations, ranked

Expected gain on the measured documents against effort. "In-memory?"
says whether keeping intermediate files in memory is what enables it.

| # | optimisation | gain (evidence) | effort | in-memory? |
|---|---|---|---|---|
| 1 | Cache recompressed content streams of included PDF pages across passes and builds (or at least compress them on worker threads with `write_stream_deferred`) | figs: clean 2–3×, warm 2× (measured, prototype); any document including PDFs with content arrays | small | no |
| 2 | BibTeX/biber in-process (retex-bib, under way) | biber is 1.7–3.9 s, 15–33% of a clean build of the biblatex documents; BibTeX 0.1 s | large (under way) | marginally: the `.bcf` and `.aux` can be handed over from `written_sink` instead of reread, a few ms |
| 3 | Snapshots without `fork` (Windows, WASI): resume later passes from an in-process copy of the engine and Lua state | 20–55% of clean builds (measured with `RETEX_NO_SNAPSHOT=1`), only where `fork` is missing | large (the Lua state; WASI memory images are already on the browser roadmap) | no (state, not files) |
| 4 | "Dry" PDF backend in passes known to be thrown away: pass 1 of a build that starts without an `.aux` (LaTeX always writes one, so that pass always reruns) allocates object numbers and measures images but writes, compresses and subsets nothing | the PDF share of one pass: 1–3% of a clean build for text documents (profile: shipping 0–7%, end 1–2%); larger for figure documents before #1, small after | medium; must keep `\pdflastobj`, page objects, image sizes, and fall back to a real pass if the pass turns out final (`
ofiles`) | no |
| 5 | Partial reruns: resume pass N+1 from a checkpoint of pass N at the first use of an auxiliary entry that changed (use tracking on the control sequences defined from the `.aux`) | small on these documents: the changed entries are TOC/LOF/LOT lines and citations used on the first pages (figs: first use on page 5 of 35, about 10% of a pass) | large, risky (state patching, Lua state not covered) | no (needs checkpoints and use tracking, not memory files) |
| 6 | Read the `.aux` as structured data instead of TeX | at most 0.4% of a pass (book: 14 ms of 3.5 s) | medium, and it bypasses package hooks on `
ewlabel`, `\@writefile`, … | yes |
| 7 | Keep `.aux`/`.toc`/… and the log in memory, write nothing | ≤0.5% (Measurement 2); tmpfs shows no difference (Measurement 1) | medium (overlay for TeX, Lua `io`, `lfs`, kpse, `\pdffilesize`/`\pdfmdfivesum`, flush before shell escape) | yes |
| 8 | (side) retex-kpath: cache listings of trees without `ls-R` (`/etc/texmf`) for the run | about 20 ms of system time per pass in bench-report | small | no |

Not writing the files at all would cost far more than #7 gains: they
are what makes the next build a single pass. A warm build is one pass
only because the converged `.aux` of the last build is on disk: book
2.4 s instead of 6.6 s, proposal 4.4 s instead of 11.8 s. So an
in-memory mode would still have to write them at the end of the build;
the only saving left is the rereading within a build, which is the
0.1–0.5% above.

## Compatibility hazards of keeping files in memory

Any overlay would have to make every reader see the files, and some
readers are outside retex:

- **Files reread in the same run.** LaTeX rereads the `.aux` at
  `\end{document}` (label-change check); `filecontents` writes then
  `\input`s; beamer writes `.vrb` for fragile frames and inputs it at
  once; fancyvrb `\VerbatimOut`; tikz externalization writes and reads
  its `.dpth`/`.md5`; rerunfilecheck (loaded by hyperref) hashes `.out`
  with `\pdf@filemdfivesum`; attachfile2, biblatex and minted use
  `\pdffilemdfivesum` / file size and date primitives too.
- **Lua code bypassing the engine**: `io.open`, `io.lines`,
  `lfs.attributes`, `kpse.find_file` (expl3 file tests), luaotfload's own
  caches. The overlay would need replacements for all of them.
- **External programs** see only the disk: `\write18`/`os.execute`/
  `io.popen` users such as minted (pygmentize on a written `.pyg`),
  imakeidx (runs makeindex on the `.idx` itself), tikz externalization
  (runs a TeX engine on a job of the same document), gnuplottex,
  pythontex, sagetex, svg (inkscape), glossaries' `\makeglossaries`
  with automake. Every file would have to be flushed before each shell
  escape.
- **Tools reading the results**: latexmk (`.log`, `.fls`, `.aux`),
  l3build (`.log`), editors (SyncTeX, `.log` for errors), arXiv-style
  pipelines that ship the `.bbl`; hyperxmp reads the size of the
  previous PDF. These belong to `--compat`, but users also run them on
  the default mode's output.
- **Divergence**: a third file-access path besides the default mode's
  `.retex/` directory and `--compat`'s cwd, to keep identical in the
  suites and the differential tests.

Memory is not an issue (the intermediate directory is 0.1–0.5 MB at the
end of these builds), and in the browser build the file system is
already an in-memory tree (`web/wasi.js`), so there is nothing to gain
there from an in-memory mode either; its missing piece is #3.

## Recommendation

**Do not build an in-memory mode.** Do a subset of what the evaluation
found, none of which needs one:

1. **Cache imported-PDF stream recompression** (#1): the measured 2–3×
   on figure-heavy papers for a small change. Design: in
   `retex-pdf/src/import.rs`, the joined `/Contents` array data goes
   through a cache keyed by (content hash, length, compression level);
   the CLI passes the cache directory (`<cache>/pdfpages`, like
   `<cache>/images`), write-then-rename for concurrent runs, size-capped
   like the other caches. Also compress such streams with
   `write_stream_deferred` on cache misses, so the first pass overlaps
   compression with typesetting. Check the other places where retex
   recompresses data that does not change between passes (PNG is
   already cached; content streams of pages are per pass and must stay).
2. **Native bibliography in-process** (#2, retex-bib, under way): keep
   writing the `.bbl`/`.blg` (they are inputs to the next build's
   single pass and to arXiv submissions), but hand the `.aux`/`.bcf`
   bytes from `written_sink` to the processor and its `.bbl` to the
   driver's comparison directly.
3. **Later, for Windows and WASI** (#3): fork-free snapshots; that is
   where reusing state across passes still has 20–55% to give.
4. **Maybe** (#4) the dry backend for a first pass started without an
   `.aux`, once #1 is in and if profiles of real documents still show
   PDF work above a few percent of that pass.

Keep the files as they are: the `.retex/` directory already keeps them
out of the user's way, writing them costs nothing measurable, and they
are the cache that makes the next build a single pass.

## Method notes

Scripts and raw results were kept outside the repository (scratch
directory): `bench2.sh` (clean/warm/single with `/usr/bin/time`),
`strace.sh` + `st.py` (clean build under `strace -f -T -y`, syscalls
classified by path), `snap.sh` (`RETEX_NO_SNAPSHOT`), `auxdiff.sh`
(`--passes=N` from scratch, the `.retex/` directory compared), `retex
profile [--stacks]`, `perf record`. The machine was shared and at times
overloaded (the session was killed twice by the OOM killer), so wall
times carry ±10–30% noise; the conclusions rest on counts, user CPU
time, profiles and differences well above that noise.
