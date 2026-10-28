// The build worker: retex's WebAssembly module over an in-memory file
// system, with the TeX tree (tree.js) fetched as retex reads it. The
// format and the other caches come with the site (made by prebuild.mjs,
// fetched when retex reads them), stay in memory from build to build, and
// what a build writes there is kept in the browser's cache for the next
// visit (under the site's build, as sw.js keeps the engine: a new site
// has new ones).

import { Exit, FileSystem, Wasi } from './wasi.js';
import { ENV, addSeed, addTree } from './tree.js';

const fs = new FileSystem();
let module = null;

/// The browser's cache of retex's caches (`/cache`): what a build wrote
/// there, by path, with the time it was saved at.
const STATE = 'retex-@BUILD@-state';

/// The site's files are asked for with its build in their address: the
/// service worker of an earlier site, still in charge on the first load
/// after the site changed, would otherwise answer from its own cache (its
/// retex with the new site's format, which that retex then builds again
/// and fails: observed in Firefox, until the next reload).
const ofSite = (url) => `${url}${url.includes('?') ? '&' : '?'}build=@BUILD@`;
const saved = new Map();
const stateUrl = (path) => new URL(`state${path}`, self.location).href;

async function restoreState() {
  try {
    const cache = await caches.open(STATE);
    const prefix = stateUrl('');
    for (const req of await cache.keys()) {
      const res = await cache.match(req);
      const path = req.url.slice(prefix.length);
      fs.add(path, new Uint8Array(await res.arrayBuffer()));
      saved.set(path, fs.lookup(path).mtime);
    }
  } catch { /* none kept: made again */ }
}

async function saveState() {
  try {
    const cache = await caches.open(STATE);
    for (const [path, file] of fs.files('/cache')) {
      if (saved.get(path) === file.mtime) continue;
      saved.set(path, file.mtime);
      await cache.put(stateUrl(path), new Response(file.contents()));
    }
  } catch { /* not kept */ }
}

/// The `size` bytes at `url`, fetched while the module waits (WASI calls
/// cannot wait for a promise). When the page is cross-origin isolated
/// (see sw.js), the page fetches them into shared memory and the worker
/// waits for it; otherwise with a synchronous request, which Firefox
/// serves but Chrome fails once the worker has run for a few seconds
/// without returning to its event loop (observed).
function fetchSync(url, size, path = url) {
  fetched.add(url);
  const ready = prefetched.get(url);
  if (ready) {
    prefetched.delete(url);
    return ready;
  }
  if (self.crossOriginIsolated) {
    const control = new Int32Array(new SharedArrayBuffer(8));
    const data = new SharedArrayBuffer(Math.max(size, 1));
    self.postMessage({ type: 'fetch', url: ofSite(url), size, control, data, name: path.slice(path.lastIndexOf('/') + 1) });
    Atomics.wait(control, 0, 0);
    if (control[0] !== 1) throw new Error(`${url}: ${control[1] ? `HTTP ${control[1]}` : 'not fetched'}`);
    return new Uint8Array(data).slice(0, size);
  }
  const req = new XMLHttpRequest();
  req.open('GET', ofSite(url), false);
  req.responseType = 'arraybuffer';
  req.send();
  if (req.status !== 200) throw new Error(`${url}: HTTP ${req.status}`);
  return new Uint8Array(req.response);
}

/// `fetch(url)`, again a few times when the network fails (Chrome cancels
/// requests when the machine's network changes: observed while Docker
/// starts containers).
async function fetchAgain(url) {
  for (let attempt = 0; ; attempt++) {
    try {
      return await fetch(ofSite(url));
    } catch (e) {
      if (attempt >= 5) throw e;
      await new Promise((r) => setTimeout(r, 300 * (attempt + 1)));
    }
  }
}

/// The site's files fetched so far, and those fetched ahead, not read yet.
const fetched = new Set();
const prefetched = new Map();
const prefetchedFor = new Set();

/// Fetches, all at once (a few at a time), the files a first build of
/// `example` reads (seed/reads/, made with the site): on a first visit,
/// the files retex reads one after the other would each wait for the
/// network.
async function prefetch(example) {
  if (!example || prefetchedFor.has(example)) return;
  prefetchedFor.add(example);
  let list = '';
  try {
    const response = await fetchAgain(`seed/reads/${encodeURIComponent(example)}.txt`);
    if (response.ok) list = await response.text();
  } catch { /* none: read as retex asks */ }
  const urls = list.split('\n').filter((url) => url && !fetched.has(url) && !prefetched.has(url));
  if (urls.length) self.postMessage({ type: 'progress', note: `downloading ${urls.length} files` });
  let next = 0;
  const fetchSome = async () => {
    while (next < urls.length) {
      const url = urls[next++];
      try {
        const response = await fetchAgain(url);
        if (response.ok) prefetched.set(url, new Uint8Array(await response.arrayBuffer()));
      } catch { /* fetched when read */ }
    }
  };
  await Promise.all(Array.from({ length: 8 }, fetchSome));
}

/// `task()` again, a few times, when it fails: a download can also break
/// off after its response began (on a first visit in Chrome, every
/// request through the service worker at once: observed).
async function again(task) {
  for (let attempt = 0; ; attempt++) {
    try {
      return await task();
    } catch (e) {
      if (attempt >= 3) throw e;
      await new Promise((r) => setTimeout(r, 500 * (attempt + 1)));
    }
  }
}

/// The caches the site comes with (the format, the indexes of the tree),
/// which every build reads.
const seeds = [];

/// Downloads the caches of the site not read yet, whole, before a build:
/// again when the network fails, as retex's reads cannot wait. A format
/// that retex cannot read, it builds again, which fails in the browser
/// ("building the lualatex format failed").
async function loadSeeds() {
  for (const path of seeds) {
    const file = fs.lookup(path);
    if (!file?.fetch) continue;
    const url = `seed${path}`;
    let data = prefetched.get(url);
    prefetched.delete(url);
    if (data?.length !== file.size) {
      data = await again(async () => {
        const response = await fetchAgain(url);
        if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
        const bytes = new Uint8Array(await response.arrayBuffer());
        if (bytes.length !== file.size) throw new Error(`${url}: ${bytes.length} bytes of ${file.size}`);
        return bytes;
      });
    }
    fetched.add(url);
    file.data = data;
    file.fetch = null;
  }
}

async function init() {
  const [wasm, index, seed] = await Promise.all([
    again(() => WebAssembly.compileStreaming(fetchAgain('retex.wasm'))),
    again(() => fetchAgain('tree/index.txt').then((r) => {
      if (!r.ok) throw new Error(`tree/index.txt: HTTP ${r.status}`);
      return r.text();
    })),
    // A site built without Node has none: the first build makes them.
    again(() => fetchAgain('seed/index.txt').then((r) => (r.ok ? r.text() : ''))).catch(() => ''),
  ]);
  module = wasm;
  const files = addTree(fs, index, fetchSync);
  fs.mkdirs('/cache');
  await restoreState();
  // Not copied to the browser's cache unless a build changes them: the
  // site has them.
  for (const path of addSeed(fs, seed, fetchSync)) {
    saved.set(path, 0n);
    seeds.push(path);
  }
  return { files, seeded: fs.lookup('/cache/lualatex.fmt') !== undefined };
}

/// The project's files written by the last build, removed from the file
/// system when the project no longer has them.
let written = new Set();

/// A memory image of the module at `\begin{document}` (the preamble
/// done), taken by the first pass of a build: the next builds with the same
/// main file and arguments resume from it (see `snapshot_wasm.rs`).
let snapshot = null;

/// The exit status of a resume whose snapshot no longer fits the files.
const STALE = 75;
/// The exit status of a resumed pass that calls for another.
const RERUN = 76;

/// Runs retex on the project's files (text or bytes, by path); returns
/// its output and the PDF, or the file of another output format
/// (`output`: its extension, with `--output-format` in `args`) and, for
/// Markdown, its pictures.
///
/// `early`: when a pass ends and another follows, the PDF of that pass is
/// sent to the page (`draft`), to be shown while the next ones run: the
/// first build of a project, which shows nothing until its last pass
/// otherwise, shows its pages after the first.
async function build({ files, main, args, output, example, early }) {
  await prefetch(example);
  await loadSeeds();
  // The project is at the root: wasi-libc resolves relative paths from
  // its current directory, `/` when a program starts.
  const encoder = new TextEncoder();
  for (const [name, content] of Object.entries(files)) {
    fs.add(`/${name}`, typeof content === 'string' ? encoder.encode(content) : content);
  }
  for (const name of written) {
    if (!(name in files)) fs.remove(`/${name}`);
  }
  written = new Set(Object.keys(files));
  const job = main.replace(/\.tex$/, '');
  fs.remove(`/${job}.pdf`);
  fs.remove(`/${job}.synctex`);
  if (output) fs.remove(`/${job}.${output}`);
  const decoder = new TextDecoder();
  const key = JSON.stringify([main, args ?? []]);
  let out = [];
  // retex's `progress` records, sent to the page as they are written;
  // with `early`, the PDF of each pass but the last, when the `pass`
  // record says that another pass follows (the PDF is complete then).
  let partial = '';
  let drafts = 0;
  const stdout = (b) => {
    const text = decoder.decode(b, { stream: true });
    out.push(text);
    const lines = (partial + text).split('\n');
    partial = lines.pop();
    for (const line of lines) {
      if (line.startsWith('{"type":"progress"')) {
        try { self.postMessage(JSON.parse(line)); } catch { /* not a record */ }
      } else if (early && !output && line.startsWith('{"type":"pass"')) {
        const pdf = fs.read(`/${job}.pdf`)?.slice();
        if (!pdf?.length) continue;
        const sync = fs.read(`/${job}.synctex`);
        self.postMessage({ type: 'draft', pdf, synctex: sync ? decoder.decode(sync) : null, draft: ++drafts }, [pdf.buffer]);
      }
    }
  };
  const run = async (image) => {
    const wasi = new Wasi({
      fs,
      args: ['retex', '--color=never', ...(args ?? []), main],
      env: ENV,
      stdout,
      stderr: (b) => out.push(decoder.decode(b, { stream: true })),
    });
    let instance;
    const imports = wasi.imports();
    imports.retex = {
      // Exports (another output format) keep the editor's snapshot.
      snapshot: () => {
        if (output) return;
        snapshot = { image: new Uint8Array(instance.exports.memory.buffer).slice(), nextFd: wasi.nextFd, key };
      },
    };
    instance = await WebAssembly.instantiate(module, imports);
    try {
      return image ? wasi.resume(instance, image.image, image.nextFd) : wasi.start(instance);
    } catch (e) {
      out.push(`\n[worker] ${e instanceof Exit ? `exit ${e.code}` : e.stack ?? e}\n`);
      return 134;
    }
  };
  const started = performance.now();
  let code;
  let resumed = false;
  if (snapshot && snapshot.key === key && !output) {
    code = await run(snapshot);
    // Another pass: from the snapshot again, with the driver's state that
    // the pass left (see snapshot_wasm.rs).
    for (let pass = 0; code === RERUN && pass < 10; pass++) code = await run(snapshot);
    fs.remove('/.retex-resume');
    resumed = code !== STALE;
    if (!resumed) {
      // The preamble's files changed: from the start, with a new snapshot.
      snapshot = null;
      out = [];
      partial = '';
    }
  }
  if (!resumed) code = await run(null);
  const pdf = output ? null : fs.read(`/${job}.pdf`);
  // SyncTeX (uncompressed, `-synctex=-1`), for going between the source
  // and the PDF.
  const sync = output ? null : fs.read(`/${job}.synctex`);
  const synctex = sync ? decoder.decode(sync) : null;
  const file = output ? fs.read(`/${job}.${output}`) : null;
  // Markdown's pictures, by their path from the document.
  const media = {};
  if (output === 'md') {
    for (const [path, f] of fs.files(`/${job}_files`)) media[path.slice(1)] = f.contents();
  }
  return { code, output: out.join(''), pdf, synctex, file, media, resumed, seconds: (performance.now() - started) / 1000 };
}

self.onmessage = async ({ data }) => {
  try {
    if (data.type === 'init') {
      self.postMessage({ id: data.id, ...(await init()) });
    } else if (data.type === 'build') {
      const result = await build(data);
      const buffers = [result.pdf, result.file, ...Object.values(result.media)].filter(Boolean).map((b) => b.buffer);
      self.postMessage({ id: data.id, ...result }, [...new Set(buffers)]);
      await saveState();
    }
  } catch (e) {
    self.postMessage({ id: data.id, error: String(e.stack ?? e) });
  }
};
