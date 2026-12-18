# retex for the browser

`retex.wasm` is retex, a LuaLaTeX-compatible TeX engine, compiled to
WebAssembly (WASI preview 1). It typesets LaTeX documents to PDF in a
page's Web Worker, in Node, or in any WASI host, and makes its own TeX
tree from the TeX Live packages a document needs.

This archive is the build of one retex release:

| File | |
|---|---|
| `retex.wasm` | the module |
| `retex-wasm.json` | its manifest: retex's version, the host ABI version (`abi`), the record schema version (`records`), the default TeX Live year, the toolchain, the module's size and SHA-256 |
| `SHA256SUMS` | the checksums of the other files (`sha256sum -c SHA256SUMS`) |
| `ABI.md` | what the module expects of its host, and the versioning rules |
| `wasi.js` | a WASI preview 1 layer over an in-memory file system, the one the demo editor uses (an ES module, no dependencies) |
| `test/conformance.mjs` | the checks of `ABI.md`, run with Node 22: `node test/conformance.mjs retex.wasm` |
| `CHANGELOG.md`, `LICENSE` | retex's |

There is no npm package yet; the archive is attached to each release of
retex at <https://gitlab.com/severin-lemaignan/retex/-/releases>.

## Running it

Node 22 or later, or a browser that runs WebAssembly's legacy exception
handling (Chrome 95, Firefox 100, Safari 15.2). Node's own `node:wasi`
does not run the module.

```js
import { readFileSync } from 'node:fs';
import { Exit, FileSystem, Wasi } from './wasi.js';

const module = await WebAssembly.compile(readFileSync('retex.wasm'));
const fs = new FileSystem();
fs.mkdirs('/cache');
fs.mkdirs('/home');
fs.add('/main.tex', new TextEncoder().encode('\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n'));
// The package repository: a file of `/tlnet/<snapshot>/` that retex opens
// is fetched from a mirror, synchronously (see below).
fs.missing = (path) => {
  if (!path.startsWith('/tlnet/')) return false;
  const bytes = fetchSync(`https://texlive.example.org/2026/${path.slice(7)}`); // null if absent
  if (!bytes) return false;
  fs.add(path, bytes);
  return true;
};

const wasi = new Wasi({
  fs,
  args: ['retex', '--color=never', '--message-format=json', 'main.tex'],
  env: { HOME: '/home', RETEX_CACHE: '/cache', RETEX_REPOSITORY: '/tlnet/2026-12-18' },
  stdout: (bytes) => process.stdout.write(bytes),
  stderr: (bytes) => process.stderr.write(bytes),
});
const imports = wasi.imports();
imports.retex = { snapshot() {} };
const code = wasi.start(await WebAssembly.instantiate(module, imports));
const pdf = fs.read('/main.pdf');
```

A LaTeX document needs TeX Live packages. `wasi.js` asks its file
system for a file it does not have through `FileSystem.missing(path)`,
which adds the file and returns `true`, or returns `false`; `fetchSync`
stands for the host's way of fetching while the module waits. The demo's
worker
(`web/worker.js` in retex's repository) maps `/tlnet/<snapshot>/...` to a
mirror that way, with a synchronous request or with shared memory when
the page is cross-origin isolated. `ABI.md` describes the repository,
the snapshots of the preamble that make later builds quick, and the exit
codes.

## TeX Live packages

retex fetches the database and the archives of TeX Live (`tlnet`) and
checks them against TeX Live's signing key and checksums, so the server
need not be trusted. A page reads them from a server that allows its
origin (CORS). The demo's mirror, `texlive.texcraft.online`, serves only
the demo and TeXCraft. For another site, a mirror of its own is the
intended route: `tlnet` copied into a folder per date (about 1.4 GB
each; `rsync --link-dest` keeps unchanged archives as hard links), a
file `current` naming the newest, and the site's origin in
`Access-Control-Allow-Origin`. Served from the site's own origin, it
needs no CORS headers.

## Server headers

- `retex.wasm` as `application/wasm`, for `WebAssembly.compileStreaming`.
- For shared memory (`SharedArrayBuffer`, which lets the worker wait for
  a download without a synchronous request), the page must be
  cross-origin isolated: `Cross-Origin-Opener-Policy: same-origin` and
  `Cross-Origin-Embedder-Policy: require-corp` (or `credentialless`).
- A Content Security Policy must allow WebAssembly:
  `script-src 'wasm-unsafe-eval'`.

## Versions

The archive's version is retex's. The host ABI (`ABI.md`) has a version
of its own, which changes only in a minor or major release of retex,
under the heading "Browser host" of the CHANGELOG. The JSON records keep
their schema version (2); fields are only added.
