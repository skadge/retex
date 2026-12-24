# Embedding retex in web pages

Status: proposal of 2026-12-18, in answer to issue #104 (a versioned
artifact of the browser build for third-party embedders); phases 1 and 2
(section 7) implemented on 2026-12-18. Decided with the reporter: a
release archive (option A of section 3), no npm package for now (phase
6). It complements `embedding.md` (the native and Rust embedding API)
and `browser.md` (the demo site).

## 1. The current state

The browser build is the WASI module `retex.wasm` (`wasm32-wasip1`),
built by `cargo xtask wasm` (`xtask/src/wasm.rs:80-117`) with a nightly
toolchain, `-Zbuild-std=std,panic_unwind`, legacy exception handling
(`wasm.rs:15-18`, `wasm.rs:59-60`), a 128 MiB stack (`wasm.rs:56`) and
`--no-default-features --features download`. It is built only by the
CI `pages` job (`.gitlab-ci.yml:388-426`, which installs a floating
`nightly`) and published as part of the demo site. Releases carry no
WASM file (`.gitlab-ci.yml:252-320`).

There are two hosts.

- The demo, `web/wasi.js` (WASI preview 1 over an in-memory file
  system), `web/worker.js` (builds, snapshots, package repository,
  persistence) and `web/tree.js` (environment and mirror address).
- TeXCraft, which builds its own module from the crates.io release
  (`texcraft/xtask/src/retex_wasm.rs`, nightly pinned to 2026-10-22 in
  its CI) and runs it through `texcraft-wasi`, a WASI host in Rust
  (`texcraft/crates/wasi`, `texcraft/crates/compile/src/web_engine.rs`).

The contract between the module and a host is written down nowhere as
a whole. It consists of the following.

**Imports.** The `wasi_snapshot_preview1` functions the module uses
(the demo implements them at `web/wasi.js:234-474`), and one function
of retex's own, `retex.snapshot()` (`crates/retex-cli/src/snapshot_wasm.rs:112-116`).
A WebAssembly import cannot be optional, so every host must provide
`retex.snapshot`, even as a no-op.

**Exports.** `memory`, `_start`, and `retex_resume`
(`wasm.rs:81`), which continues a pass from a memory image.

**Arguments.** The demo passes `--color=never` (`worker.js:308`) and
`--message-format=json --symbols` with `-synctex=-1` or
`--output-format=…` (`web/editor.js:650`, `2154`). TeXCraft passes
`--color=never --message-format=json --symbols --shell-in-process`
(`web_engine.rs:672-686`). #102 showed that a flag the browser hosts
pass can be rejected without any test failing.

**Environment.** `HOME`, `RETEX_CACHE`, `RETEX_CONFIG`, `RETEX_TL`
(`web/tree.js:25-30`); `RETEX_REPOSITORY` (`worker.js:207`,
`crates/retex-cli/src/texlive.rs:1281`); `PWD`, the module's current
directory (`enter_pwd` in `crates/retex-cli/src/lib.rs`); TeXCraft also sets
`RETEX_NO_SNAPSHOT` and `TMPDIR` for its warm-up runs
(`web_engine.rs:827-829`). `PATH` is optional since #99, which was a
case of the module assuming a variable that no browser host sets.

**File system.** One preopened directory, `/`, as descriptor 3
(`web/wasi.js:5`, `171`). Outputs are `<job>.pdf` and `<job>.synctex`
beside the main file. retex's own tree is under
`$RETEX_CACHE/texlive/<year>/`; both hosts read
`texlive/<year>/tlpdb/repository` to learn the snapshot of the kept
database (`worker.js:165-170`, TeXCraft `packages.rs:196`), and the demo
saves `installed.tsv` last (`worker.js:58`). Files must keep their
modification times across visits, since the format's validity depends
on them (`worker.js:61-63`). A resumed pass leaves `/.retex-resume`,
which the host removes (`snapshot_wasm.rs:44`, `worker.js:338`).

**Package repository.** `RETEX_REPOSITORY=/tlnet/<snapshot>` maps to
`<server>/<year>/<snapshot>/` with `<server>/<year>/current` naming the
newest snapshot (`web/tree.js:3-11`, `worker.js:147`; R14 in
`embedding.md`). The demo answers a missing file synchronously
(`FileSystem.missing`, `web/wasi.js:73-86`), with a synchronous
`XMLHttpRequest` or `Atomics.wait` on shared memory when the page is
cross-origin isolated (`worker.js:82-110`). TeXCraft instead stops the
run, fetches, and starts it again (`web_engine.rs:5-8`). That a run may
be abandoned at an import call and restarted from `_start` is relied on
and not stated.

**Snapshots and exit codes.** The first pass calls `retex.snapshot` at
`\begin{document}`; the host copies the memory. A later build
instantiates the same module, writes the image back and calls
`retex_resume`, which exits with 75 (`STALE`, run from the start) or
76 (`RERUN`, resume again) (`snapshot_wasm.rs:34-40`). The image is
valid only for the same module bytes, arguments and environment; each
host builds its own key (`worker.js:282`, `web_engine.rs:887`).

**Records.** With `--message-format=json`, stdout carries JSON Lines
documented in `crates/retex-cli/src/json.rs:1-50`; schema version 2
(`json.rs:59`, "fields are only added"), carried only by `finished`.
The demo treats a `pass` record as "the PDF of the previous pass is
complete" (`worker.js:297-301`). TeXCraft parses the records in
`texcraft/crates/compile/src/records.rs`. #103 was a suspected
diagnostic missing from the JSON (not reproduced).

**The TeX Live year.** TeXCraft runs `retex --version` and parses the
text after `TeX Live ` (`texcraft/crates/compile/src/packages.rs:191`).

The language server module `lsp.wasm` (`crates/retex-lsp-wasm`) has a
raw C ABI (`retex_lsp_input`, `retex_lsp_handle`,
`retex_lsp_output_len`). TeXCraft links the `retex-lsp` crate
directly and does not use it.

## 2. What to declare stable

A **host ABI**, versioned by an integer independent of retex's version,
starting at 1. It covers:

- the imports (the WASI preview 1 subset, listed, and `retex.snapshot`)
  and exports (`memory`, `_start`, `retex_resume`);
- the environment variables above, with their meaning and defaults
  (and that `PATH` and `PWD` are optional);
- the file-system conventions: preopen `/`, `PWD`, the outputs' names,
  that the whole of `$RETEX_CACHE` may be persisted and must keep
  modification times, and one documented file a host may read
  (`texlive/<year>/tlpdb/repository`);
- the repository layout and the two allowed ways of answering a missing
  file (block, or abandon the run and restart it with the same
  arguments);
- the snapshot protocol and the exit codes 0, 1 (the CLI's), 75, 76,
  and that an image is valid only for the module that took it;
- the arguments the module must accept (`--message-format=json`,
  `--symbols`, `-synctex=-1`, `--output-format`, `--shell-in-process`,
  `--color=never`).

The ABI version is exported by the module (a constant global or a
function `retex_abi_version`; adding an export does not break hosts)
and written to the release manifest (section 3). Rules: adding an
import, removing an export, changing an exit code or a variable's
meaning is a new ABI version, and happens only in a retex minor or
major release with a CHANGELOG entry under a "Browser host" heading.
Additions (a new optional variable, a new export) keep the version.

The **record schema** keeps its own version (2). Proposed additions:
publish it as a JSON Schema file and TypeScript types, carry `version`
on a first record of each build (not only on `finished`), and add
`retex --version --message-format=json` with `texlive_year`, `version`
and `abi`, so hosts stop parsing the human text.

Two small cleanups before freezing ABI 1 are worth considering: move
`/.retex-resume` under `$RETEX_CACHE` (or have the module remove it),
and decide whether the `installed.tsv` ordering is a host duty or
something the module guarantees by itself.

**Internal**: `web/editor.js`, `sw.js`, `projects.js`, `gitlab.js`, the
examples, the `@BUILD@` cache names, Cache Storage names, every other
file under `$RETEX_CACHE`, and `lsp.wasm` until a consumer asks for it.

## 3. Packaging

**A. Release tarball** `retex-wasm-X.Y.Z.tar.gz` in the generic package
registry, linked from the release like the native binaries. Contents:
`retex.wasm`; `retex-wasm.json` (version, ABI, record schema version,
TeX Live year, toolchain and wasi-sdk versions, SHA-256);
`SHA256SUMS`; the reference host (section 4); `records.schema.json`;
`README.md`, `CHANGELOG.md`, licences. CI: split a `wasm` job out of
`pages` (same image and setup, nightly pinned to a date as TeXCraft
does), which writes the tarball and uploads it on tags; `pages` then
`needs: [wasm]` and reuses the module; `release` adds one asset link
with `filepath: /retex-wasm.tar.gz`. A signature can follow whatever is
chosen for the native binaries (none today); checksums come first.

**B. npm package** (`retex-wasm`, or a scoped name) with the same files,
an ESM entry, TypeScript declarations and the module as a package
asset. It needs an npm account and a manual `npm publish` step in
`RELEASING.md` next to the PyPI one, and makes the JS API a semver
surface of its own. About 21 MB unpacked, within npm's limits.

**Recommendation**: A first (low cost, answers the issue), B once the
host API of section 4 has been used by two consumers for a few
releases. TeXCraft can then take the module from the tarball instead
of building it, which removes the duplicated build flags in
`texcraft/xtask/src/retex_wasm.rs` and makes TeXCraft ship the module
retex's CI tested.

`RELEASING.md` additions: check that the tag pipeline's `wasm` job
uploaded the tarball and that its `SHA256SUMS` matches; note ABI or
record schema changes in the CHANGELOG's "Browser host" heading; for
B, `npm publish` from the downloaded tarball (not a local rebuild), and
a smoke test with `npm pack` in a fresh directory.

## 4. A host API for embedders

Refactor `web/worker.js` into a library and the demo's glue, so that
the demo is the library's first consumer and its CI check covers the
library.

```js
import { createRetex } from 'retex-wasm';

const retex = await createRetex({
  wasm: new URL('retex.wasm', import.meta.url),  // URL, Response or WebAssembly.Module
  packages: { server: 'https://texlive.example.org/tlnet', year: 2026 }, // or null: no downloads
  persist: 'cache-storage',  // or null, or { load(), save(files) }
});

const job = retex.build({
  files: { 'main.tex': text, 'fig.png': bytes },
  main: 'main.tex',
  format: 'pdf',             // or 'html', 'md', ...
  synctex: true,
  args: [],                  // extra CLI flags
  signal,                    // AbortSignal: ends the worker
});
job.addEventListener('progress', (e) => show(e.detail));  // `progress` records
job.addEventListener('draft', (e) => preview(e.detail.pdf));
const { status, exitCode, pdf, synctex, outputs, records, log, resumed } = await job.result;
```

`createRetex` starts a module Web Worker and returns a client; the
worker holds the module, file system, snapshot and repository mapping.
Snapshots are reused automatically when the main file, arguments and
environment match, keyed with the module's hash. Cancellation
terminates the worker and starts a new one, which restores the
persisted `/cache` (the snapshot is lost). The records are typed from
the JSON Schema. The library chooses the blocking strategy itself
(shared memory when `crossOriginIsolated`, else synchronous requests)
and says so in a `capabilities` field, since the second is unreliable
in Chrome for long builds (`worker.js:79-81`).

TeXCraft keeps its Rust host: it has its own retry and back-off policy
(`packages.rs`), the restart model, and wasm-bindgen integration. It
shares the documented ABI instead of the JS code. To keep the two hosts
aligned, add a conformance suite to retex's CI: Node 22 runs the module
under the reference host with the minimal environment and each
consumer's exact argument list (TeXCraft's included), against a local
repository, checking records, outputs, snapshot resume and exit codes.
It would have caught #99 and #102. TeXCraft can run the same cases
against `texcraft-wasi`.

## 5. Documentation for web developers

The audience of the tarball and npm package works with npm, bundlers
and browser APIs, not LaTeX manuals. The documentation should follow
that ecosystem's conventions and live with the package, in Markdown,
not in `docs/manual` (the manual's embedding chapter can link to it).

- **README.md** in the package: install (`npm install`, or the tarball
  with its checksum), a minimal working example of 15 to 20 lines, the
  browser support matrix (legacy WebAssembly exceptions: Chrome 95,
  Firefox 100, Safari 15.2), the module size, and links to the rest.
- **API reference** generated from the TypeScript declarations and
  their TSDoc comments (TypeDoc or similar), published with the demo
  site under a versioned path, so that editors show the same text on
  hover.
- **Integration guides**, one short page each: Vite, webpack and plain
  `<script type="module">` (how `retex.wasm` and the worker are emitted
  as assets, `new URL(..., import.meta.url)`); server headers, with
  nginx, Caddy and static-host snippets for `Content-Type:
  application/wasm`, the `Cross-Origin-Opener-Policy` and
  `Cross-Origin-Embedder-Policy` pair needed for shared memory, and the
  `script-src 'wasm-unsafe-eval'` CSP directive; persistence and
  storage quotas (Cache Storage, eviction); hosting a package mirror
  (section 6).
- **Host ABI reference** (`ABI.md`) for those who write their own host,
  as TeXCraft does: the content of section 2, with a table of imports,
  exports, variables and exit codes, versioned with the ABI.
- **Record reference**: `records.schema.json` plus a page with one
  example line per record type.
- **CHANGELOG.md** in Keep a Changelog form, with the ABI and record
  schema versions of each release and a "Browser host" section, and an
  upgrade note whenever the ABI version changes.
- **A runnable example** directory (`examples/web-minimal/`) built in
  CI, which doubles as the conformance test's page.

The writing rules of `CLAUDE.md` apply to this text as to the manual.

## 6. Serving TeX Live packages to third parties

- **Self-hosting a mirror** (TeXCraft's `HOSTING_TEXCRAFT.md`, "TeX
  Live packages"): rsync tlnet into a dated folder, publish `current`,
  send `Access-Control-Allow-Origin` for the embedding site. About
  1.4 GB per snapshot; `rsync --link-dest` against the previous
  snapshot keeps unchanged archives as hard links. The recommended
  route for production use.
- **Same origin**: serving that mirror under the embedding site's own
  origin removes the CORS question entirely.
- **A proxy to a CTAN mirror**: CTAN's tlnet is not dated, and an
  archive can change under a database already kept by a browser; retex
  then refuses it by checksum and the build misses the package. A proxy
  that freezes a daily snapshot works but is a mirror in all but name.
  A proxy to `texlive.texcraft.online` moves load onto that server and
  is not advisable without an agreement.
- **`texlive.texcraft.online`**: it stays reserved for the demo and
  TeXCraft. Opening its CORS policy to others would make it a public CDN
  with bandwidth costs and no abuse control; at most, a few origins
  could be added on request for testing, with rate limits.
- **Bundles in the browser**: the `retex-data` core bundle could be
  shipped as a static file that the host unpacks into
  `$RETEX_CACHE/texlive/<year>/` before the first build, cutting the
  first visit's requests; a repository is still needed for other
  packages. Whether the module can read the bundle format on WASI is
  open.

The documentation should give a reference server configuration
(nginx) and a script that makes a dated snapshot.

## 7. Phases

1. Done (2026-12-18): `web/package/ABI.md` (version 1) and
   `web/test/conformance.mjs`. The test runs the module under `web/wasi.js`
   in Node 22 with the minimal environment, the demo's arguments at `/`
   and TeXCraft's in a project directory with `PWD`, a stub TeX Live and a
   format made by `-ini` (no network, no packages). It checks the
   records, the PDF's content, SyncTeX, an empty stderr (an option the
   module does not take is said there, which is how #102 went unseen),
   the snapshot, a resume (0), a stale snapshot (75) and another pass
   (76, then 0). The repository path (downloads) is not covered yet.
   The module now says why a snapshot is stale under
   `RETEX_DEBUG_PASSES`.
2. Done (2026-12-18): `cargo xtask wasm --dist DIR` writes
   `retex-wasm-<version>.tar.gz` (module, `retex-wasm.json`, `SHA256SUMS`,
   `ABI.md`, `README.md`, `wasi.js`, `test/conformance.mjs`, CHANGELOG,
   licence); the CI job `wasm` builds it with the nightly of
   `RETEX_NIGHTLY` (2026-10-22, TeXCraft's), checks the checksums, runs
   the conformance test, and on a tag uploads the archive, which the
   release links as `retex-wasm.tar.gz`. The pages job puts the same
   module on the demo site (`--module`) instead of building another.
   `RELEASING.md` has the step. Next: tell the reporter of #104 once a
   tag has the archive.
3. Export the ABI version; `--version --message-format=json`; the JSON
   Schema; the cleanups of section 2.
4. Extract the host library from `web/worker.js`, with TypeScript
   declarations and the documentation of section 5; the demo uses it.
5. TeXCraft takes the module from the tarball.
6. npm, when the API has been stable for a few releases. Recorded as a
   future step on 2026-12-18: the reporter of #104 is served by the
   archive, and a package needs an npm account, a publish step in
   `RELEASING.md` and the JavaScript API of phase 4 as a stable surface.

Each phase is a few small commits.

## 8. Risks and open questions

- The nightly toolchain and legacy exception encoding may drift; a
  newer Rust may drop the legacy encoding before Safari's `exnref`
  support is common enough.
- Freezing the ABI limits changes to the snapshot protocol (for
  example page checkpoints, `browser.md` step 5).
- A JS API is a second public API with its own maintenance and support
  load, while the demo editor may be retired.
- Settled: the archive first, npm later (phase 6). The conformance test
  runs in the `wasm` job, on tags and on pipelines started by hand.
- Open: Should `lsp.wasm` be in the archive? Which licence texts cover
  the distributed module (Lua, wasi-libc; the archive has retex's CC0
  `LICENSE`, as the native archives)? Signed artifacts?

