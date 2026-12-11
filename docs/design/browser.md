# retex in the browser

Status: experimental, published at https://retex-ef747d.gitlab.io/ by
the `pages` job of each release (1.4.0-beta.6 on 2026-10-26). The
roadmap's integration target: a client-side editor with live preview,
deployed on GitLab Pages.

## What works (2026-10-24)

`cargo xtask wasm --site DIR` builds the site: retex as a WebAssembly
module (`wasm32-wasip1`, 12 MB, 3.5 MB compressed), the editor page
(`web/index.html`) and a TeX tree. In Chrome 129 and Firefox 153 the
editor typesets as you type: in Chrome the article example's first build
(with the LaTeX format) takes 4.8 s, a rebuild 0.5 s; in Firefox an ACM
paper (acmart) 9 s and 2.8 s, beamer slides 5.2 s and 0.9 s. The pages are those of the
native build. The build worker keeps retex's caches (the format, the
index of the tree's files: 10.7 MB) in the browser's cache, under the
site's build: after a reload, the article's first build takes 1.6 s. The `pages` job of `.gitlab-ci.yml` builds and publishes
the site.

## The editor

- The source in CodeMirror 5, the PDF drawn by pdf.js 3 (both from
  cdnjs): a new rendering replaces the old one when complete, at the same
  scroll position.
- A build starts 0.7 s after the last change, or at Ctrl+S; one at a
  time. retex runs with `--message-format=json`: errors and warnings are
  marked at their lines and listed under the source, with retex's help;
  the file list marks the files with errors.
- The project's files (text or bytes) are kept in IndexedDB. A file
  panel, which can be hidden, lists them: files and folders dropped on
  the page or chosen are added; a file can be renamed, deleted,
  downloaded, or made the file to build. Example projects: the manual
  (`docs/manual`, a first visit's project; its files are
  copied to the site's `manual/` with their list, `files.txt`, and
  fetched when a project is made from it), an article, beamer slides, a
  report with an index, an ACM and an IEEE paper, florilegium's
  showcase (`web/examples/florilegium`, copied to the site's
  `examples/florilegium/`). The page lands on the Projects page, which
  the Projects button, first in the bar, opens; the file panel's switch
  is at the top left of the source.
- On a phone the source and the PDF are tabs, the file panel over them.

## The module

- **Toolchain.** The bundled Lua is C, compiled with wasi-sdk's clang and
  sysroot. Lua's errors are `setjmp`/`longjmp`, which become WebAssembly
  exceptions (`-mllvm -wasm-enable-sjlj`, wasi-sdk's `libsetjmp`).
- **Unwinding.** TeX's `jump_out` (the end of every job, `\dump`
  included) unwinds to the top of the engine (`catch_unwind`). Rust's
  WebAssembly targets abort on panics unless the standard library is
  rebuilt with `panic=unwind` on WebAssembly exceptions, which needs a
  nightly toolchain with `rust-src` (`-Zbuild-std`) and the
  `wasm32-wasip1` target (its `libunwind.a`). Native builds stay
  on stable.
- **Exception encoding.** The first ("legacy") encoding, which Chrome 95,
  Firefox 100 and Safari 15.2 and later run, as does Node 22; the newer
  `exnref` needs Chrome 137 or Safari 18.4. (wasmtime runs only
  `exnref`: `cargo xtask wasm` could build both.)
- **Stack.** Natively the engine runs on a 256 MB thread; WASI has no
  threads, so the module's own stack is 128 MB (`-zstack-size`).
- **What WASI lacks**, handled in the code: process ids
  (`retex_kpath::process_id`, 0), threads (PDF streams compressed in
  place; the progress line and `--watch` do not apply), processor time
  (`os.clock` from the time since the start), `fork` (the preamble
  snapshot is a copy of the module's memory instead, see item 5 below;
  no page checkpoints yet), external programs (no shell escape, BibTeX or biber;
  makeindex runs in process, retex-index, also for the makeindex
  commands of the shell escape: an imakeidx document with two indexes
  builds in Chrome in two passes).
- Node 22 crashes now and then running the module (a segmentation fault
  in V8, about one run in six, also for `--version`); not seen in the
  browsers.

## The file system

`web/wasi.js` implements the 29 WASI functions the module imports over an
in-memory tree, with `/` preopened (wasi-libc resolves relative paths
from its current directory, `/` at the start, so the project is at the
root). The TeX tree is at `/texlive/texmf-dist`, with its own
`texmf.cnf` and `ls-R`; the environment sets `TEXMFCNF` and kpathsea's
`SELFAUTO…` variables.

`tree/index.txt` lists the tree's files with their sizes (so that looking
at a file does not fetch it), and a file is fetched when retex first
reads it. The small files (up to 64 KB) of a directory are fetched
together, in one pack (`tree/packs/N`); larger ones (fonts, mostly)
alone, as documents use few of a directory's fonts.

WASI calls cannot wait for a promise, so the build worker must block
while a file is fetched. A synchronous `XMLHttpRequest` from the worker
does that in Firefox, but Chrome fails those of a worker that has run for
a few seconds without returning to its event loop, before sending them
(observed: with 300 ms of work between requests, the eighth fails).
Instead the worker posts the request to the page and waits on shared
memory (`Atomics.wait`) while the page fetches the file into it. Shared
memory needs cross-origin isolation, whose headers GitLab Pages cannot
send: a service worker (`web/sw.js`) adds them (the page loads once more
on the first visit, when it is installed). It also keeps the module and
the tree's files in the browser's cache, under a name that changes with
each site. Without a service worker the worker sends synchronous
requests.

## Packages downloaded (2026-11-28)

The site no longer has a TeX tree. In the page, retex makes its own
tree of TeX Live (as natively without TeX Live, `package-download.md`)
under `/cache/texlive/<year>/`, from the packages a document needs.
Its repository is a directory, `RETEX_REPOSITORY=/tlnet/<snapshot>`,
that the build worker serves: when the module opens a file there that
the file system lacks (`FileSystem.missing` in `web/wasi.js`), the
worker fetches it from `https://texlive.texcraft.online/tlnet/<year>/<snapshot>/`,
a mirror of tlnet by dated snapshot that sends CORS headers for this
site (and `http://localhost:8768`), and the module goes on: the fetch
is synchronous, as the tree's files were, so no build stops and starts
again for a download. The page does not know a file's size before
fetching it: it says the size first, then copies the bytes into
shared memory of that size (`fetch-copy`). The snapshot is the one of
the database retex keeps (`tlpdb/repository`), else the server's
newest (`<year>/current`), so that a database and its archives come
from one snapshot; an archive missing from a kept snapshot when the
server names another drops the database. Each address is asked for at
most once a visit, one at a time. retex checks the database's
signature and each archive's checksum: the server is not trusted.

The tree stays in the browser's cache `retex-texlive-<year>`, which a
new site keeps (the packages do not change with retex); the format and
the indexes stay with the site's build. Files keep their modification
times in the cache (`x-mtime`), since the format's key has those of
the kernel's files; the list of installed packages is written last, so
that a save cut short leaves packages to download again. The site
keeps only the fonts TeX Live lacks (Noto Naskh Arabic and Noto Serif
Devanagari, for the manual's front page), in `$HOME/texmf`. Fonts
asked for by name (`\setmainfont{TeX Gyre Pagella}`) are downloaded by
retex's match of family names to font files (`Index::font_package`).

Measured in headless Chrome 129 on a local server (with the mirror over
the network), the manual, which a first visit opens: 197 s on a first
visit (80 packages, 29 MB of archives, the format built in the page),
135 s on the next visit (nothing downloaded, the format kept), which
is the manual's three passes. The site is 35 MB (the module, the
manual, the examples); the tree alone was 185 MB.
The sections below describe the tree the site had until then.

## Packages (until 2026-11-28)

CTAN's mirrors send no CORS headers (checked on `mirrors.ctan.org`, its
redirect targets and seven large mirrors): a page cannot fetch from them.
So the TeX files come from the site itself, chosen by `web/tree.txt`:

- makeindex's styles (`makeindex/`);
- documents typeset natively with `-recorder`: the samples, seeds in
  `web/seeds/`, and a document per class (the classes of papers, theses
  and slides) and per package (the 228 packages the corpus's papers use
  most, and others common);
- the packages of the files they read go in whole (`tex/FORMAT/PACKAGE/`,
  `fonts/KIND/SUPPLIER/FAMILY/`), so that options and commands the
  documents do not use still work, from the installation's trees merged
  in kpathsea's order.

That is 8080 files, 185 MB (GitLab.com allows 1 GB a site), of which a
document fetches what it reads: about 7 MB with the module for the
hello-world sample. Building the tree found three gaps in retex's
`-recorder` (fonts loaded by name, the font map, the Type 1 fonts the PDF
embeds), now fixed.

## Next steps

1. ~~Run the `pages` job~~: done, with each release; the site works on
   GitLab Pages (compressed files, the service worker under the
   project's path). A fresh visit's first build of the article: 18 s
   (beta.5). Open: Safari, not tried yet.
2. ~~Build the format with the site~~: done (2026-10-26).
   `web/prebuild.mjs` runs the site's module in Node on the editor's
   examples, over the site's tree, and keeps what every project uses
   (the format, the index of the tree's `ls-R`) in `seed/`; the worker
   fetches them when retex reads them. The tree's files have the time 0
   in the page's file system, so the caches made from them are valid
   there. A fresh visit's first build of the article example: 12.6 s
   without, 9.9 s with (Chrome, local server); the rest is fetching the
   packages it reads and its three passes. The examples use no font by
   name, so the index of the fonts' names is still made by the first
   document that does.
   The script also lists what a first build of each example fetches
   (`seed/reads/`); a project made from an example (the editor remembers
   which) fetches those files all at once, eight at a time, before its
   first build, instead of one after the other as retex reads them: the
   article's 118 requests, 27 MB. With 100 ms added to each request by
   the local server, a first visit takes 14 s instead of 25 s; on GitLab
   Pages, 37 s before.
3. A message for files outside the tree ("the browser version has no
   `mhchem`"), from an index of all of TeX Live.
4. ~~SyncTeX~~: done (1.4.0-beta.2): from the PDF to the source and
   back, and the links in the preview.
   Also done since: the problems marked in the source with their fixes
   (beta.3), what a build is doing shown as it runs and the version in
   the page (beta.6), and the language server in a worker of its own,
   for the problems, hover, completion and definitions
   (`docs/design/lsp.md`).
5. Speed: the preamble snapshot as a memory image is done
   (2026-10-27, `crates/retex-cli/src/snapshot_wasm.rs`). The first pass
   of a build stops at the top of its main loop once `\begin{document}`
   has begun, and calls the page's `retex.snapshot` import, which copies
   the module's memory; the next build with the same main file and
   arguments starts a new instance with that memory and calls
   `retex_resume` instead of `_start`, which checks the preamble's files
   (else it exits with 75 and the page builds from the start), reloads
   the main file and continues. In Chrome, the article example's rebuild
   after an edit in its body: 1.3 s instead of 3.9 s; the report's 0.5 s
   instead of 1.4 s. A second pass (new cross-references, more pages)
   resumes from the snapshot as well: the pass writes the driver's state
   to `/.retex-resume` and exits with 76, and the page resumes again (the
   beamer example's rebuild: 2.2 s instead of 5.5 s). Open: page
   checkpoints as memory images; the module's size (`opt-level = "z"`,
   `wasm-opt`).
6. Editing together from a shared link, without a server of ours:
   `docs/design/collaboration.md`.
7. Projects from GitLab: opened from a link, committed back through
   GitLab's API (`docs/design/gitlab.md`).
