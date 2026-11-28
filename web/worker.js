// The build worker: retex's WebAssembly module over an in-memory file
// system. retex makes its own TeX tree from TeX Live packages it
// downloads (see tree.js): the worker serves its package repository,
// fetching each file the module asks for from the mirror. What a build
// writes under `/cache` is kept in the browser's cache for the next
// visit: retex's tree of the year under a name of its own, which a new
// site keeps, and the rest (the format, the indexes) under the site's
// build, as sw.js keeps the engine.

import { Exit, FileSystem, Wasi } from './wasi.js';
import { CONFIG, ENV, SERVER, YEAR, addFonts } from './tree.js';

const fs = new FileSystem();
let module = null;

/// The browser's caches of `/cache`: what a build wrote there, by path,
/// with its modification time. retex's tree (`/cache/texlive/`) is kept
/// from site to site (its packages do not change with retex); the rest
/// (the format, made by this retex) with the site's build.
const STATE = 'retex-@BUILD@-state';
const TREE = `retex-texlive-${YEAR}`;
const TREE_DIR = '/cache/texlive/';

/// The site's files are asked for with its build in their address: the
/// service worker of an earlier site, still in charge on the first load
/// after the site changed, would otherwise answer from its own cache (its
/// retex with the new site's format, which that retex then builds again
/// and fails: observed in Firefox, until the next reload).
const ofSite = (url) => `${url}${url.includes('?') ? '&' : '?'}build=@BUILD@`;
const saved = new Map();
const stateUrl = (path) => new URL(`state${path}`, self.location).href;
const cacheOf = (path) => (path.startsWith(TREE_DIR) ? TREE : STATE);

async function restoreState() {
  const prefix = stateUrl('');
  for (const name of [TREE, STATE]) {
    try {
      const cache = await caches.open(name);
      for (const req of await cache.keys()) {
        const res = await cache.match(req);
        const path = req.url.slice(prefix.length);
        const mtime = res.headers.get('x-mtime');
        fs.add(path, new Uint8Array(await res.arrayBuffer()), null, undefined, mtime ? BigInt(mtime) : undefined);
        saved.set(path, fs.lookup(path).mtime);
      }
    } catch { /* none kept: made again */ }
  }
}

async function saveState() {
  try {
    const open = new Map();
    for (const name of [TREE, STATE]) open.set(name, await caches.open(name));
    const changed = [...fs.files('/cache')].filter(([path, file]) => saved.get(path) !== file.mtime);
    // The list of the tree's packages last: a save cut short (the page
    // closed) leaves packages retex downloads again, not packages it
    // takes for installed without their files.
    const last = (path) => path.endsWith('/installed.tsv');
    changed.sort(([a], [b]) => last(a) - last(b));
    const put = async ([path, file]) => {
      // The time goes with the file: retex compares the times of the
      // tree's files with those its format and indexes were made from.
      const response = new Response(file.contents(), { headers: { 'x-mtime': String(file.mtime) } });
      await open.get(cacheOf(path)).put(stateUrl(path), response);
      saved.set(path, file.mtime);
    };
    const first = changed.filter(([path]) => !last(path));
    for (let i = 0; i < first.length; i += 64) await Promise.all(first.slice(i, i + 64).map(put));
    for (const entry of changed.filter(([path]) => last(path))) await put(entry);
  } catch { /* not kept */ }
}

/// The bytes at `url`, fetched while the module waits (WASI calls cannot
/// wait for a promise); `size`: their number, `undefined` when not known
/// (the files of the package repository); `null` for a file the server
/// does not have. When the page is cross-origin isolated (see sw.js),
/// the page fetches them into shared memory and the worker waits for it
/// (for a size not known, the page first says the size, then copies the
/// bytes into memory of that size); otherwise with a synchronous
/// request, which Firefox serves but Chrome fails once the worker has run
/// for a few seconds without returning to its event loop (observed).
function fetchSync(url, size, path = url, site = true) {
  const address = site ? ofSite(url) : url;
  const name = path.slice(path.lastIndexOf('/') + 1);
  if (self.crossOriginIsolated) {
    const control = new Int32Array(new SharedArrayBuffer(12));
    const data = size === undefined ? null : new SharedArrayBuffer(Math.max(size, 1));
    self.postMessage({ type: 'fetch', url: address, size, control, data, name });
    Atomics.wait(control, 0, 0);
    if (control[0] === 3) {
      // Its size: the bytes next, into memory of that size.
      const bytes = control[2];
      const copy = new Int32Array(new SharedArrayBuffer(12));
      const into = new SharedArrayBuffer(Math.max(bytes, 1));
      self.postMessage({ type: 'fetch-copy', url: address, control: copy, data: into });
      Atomics.wait(copy, 0, 0);
      return new Uint8Array(into).slice(0, bytes);
    }
    if (control[0] === 4) return null;
    if (control[0] !== 1) throw new Error(`${url}: ${control[1] ? `HTTP ${control[1]}` : 'not fetched'}`);
    return new Uint8Array(data).slice(0, size);
  }
  const req = new XMLHttpRequest();
  req.open('GET', address, false);
  req.responseType = 'arraybuffer';
  req.send();
  if (req.status === 404 && size === undefined) return null;
  if (req.status !== 200) throw new Error(`${url}: HTTP ${req.status}`);
  return new Uint8Array(req.response);
}

/// `fetch(url)`, again a few times when the network fails (Chrome cancels
/// requests when the machine's network changes: observed while Docker
/// starts containers).
async function fetchAgain(url, site = true) {
  for (let attempt = 0; ; attempt++) {
    try {
      return await fetch(site ? ofSite(url) : url, site ? {} : { signal: AbortSignal.timeout(15000) });
    } catch (e) {
      if (attempt >= 5) throw e;
      await new Promise((r) => setTimeout(r, 300 * (attempt + 1)));
    }
  }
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

// The package repository (tree.js). A small server's good client: the
// module asks for one file at a time, only the database's three files
// and `archive/<package>.tar.xz` are fetched, and each address at most
// once a visit (a file the server lacks, or that failed, is not asked
// for again).

/// The files of the repository, `/tlnet/<snapshot>/<file>`.
const REPOSITORY_FILE = /^\/tlnet\/([0-9A-Za-z_-]+)\/(tlpkg\/texlive\.tlpdb(?:\.xz|\.sha512|\.sha512\.asc)|archive\/[0-9A-Za-z_.+-]+\.tar\.xz)$/;
const asked = new Set();

/// The snapshot the server names as its newest (`current`), asked once a
/// visit; `null` when it does not answer.
let current = null;
async function newest() {
  if (current) return current;
  try {
    const response = await fetchAgain(`${SERVER}/${YEAR}/current`, false);
    const name = response.ok ? (await response.text()).split('\n')[0].trim() : '';
    if (/^[0-9A-Za-z_-]+$/.test(name)) current = name;
  } catch { /* no packages this time */ }
  return current;
}

/// The snapshot of the database retex keeps (`tlpdb/repository`): its
/// archives are in that snapshot.
const DATABASE = `${TREE_DIR}${YEAR}/tlpdb`;
function kept() {
  const file = fs.read(`${DATABASE}/repository`);
  const dir = file && new TextDecoder().decode(file).trim().match(/^\/tlnet\/([0-9A-Za-z_-]+)$/);
  return dir ? dir[1] : null;
}

/// The snapshot the build's repository is: the kept database's, else the
/// server's newest.
async function repositorySnapshot() {
  return kept() ?? await newest();
}

/// Whether an archive of the kept snapshot was missing: the server no
/// longer has it, and the database is dropped (fetched again, from the
/// newest snapshot, by the next build).
let staleSnapshot = false;

fs.missing = (path) => {
  const m = path.match(REPOSITORY_FILE);
  if (!m) return false;
  const url = `${SERVER}/${YEAR}/${m[1]}/${m[2]}`;
  if (asked.has(url)) return false;
  asked.add(url);
  let bytes = null;
  try {
    bytes = fetchSync(url, undefined, path, false);
  } catch { /* unavailable: retex says the package was not downloaded */ }
  if (!bytes) {
    if (m[2].startsWith('archive/')) staleSnapshot = true;
    return false;
  }
  fs.add(path, bytes);
  return true;
};

/// The environment of a build: with the repository when the server
/// answered.
async function environment() {
  const name = await repositorySnapshot();
  if (!name) return ENV;
  fs.mkdirs(`/tlnet/${name}`);
  return { ...ENV, RETEX_REPOSITORY: `/tlnet/${name}` };
}

/// After a build: the archives are installed (or not needed), and a
/// database whose snapshot the server no longer has (an archive was
/// missing, and `current` names another) is dropped: the next build
/// fetches the newest one.
async function afterBuild() {
  for (const [path] of [...fs.files('/tlnet')]) fs.remove(path);
  if (!staleSnapshot) return;
  staleSnapshot = false;
  current = null;
  const name = await newest();
  if (!name || name === kept()) return;
  for (const [path] of [...fs.files(DATABASE)]) {
    fs.remove(path);
    saved.delete(path);
    try { await (await caches.open(TREE)).delete(stateUrl(path)); } catch { /* not kept */ }
  }
}

async function init() {
  const [wasm, fonts] = await Promise.all([
    again(() => WebAssembly.compileStreaming(fetchAgain('retex.wasm'))),
    again(() => fetchAgain('fonts/index.txt').then((r) => (r.ok ? r.text() : ''))).catch(() => ''),
  ]);
  module = wasm;
  addFonts(fs, fonts, fetchSync);
  fs.add(ENV.RETEX_CONFIG, new TextEncoder().encode(CONFIG));
  fs.mkdirs('/cache');
  await restoreState();
  const formats = [...fs.files('/cache')].some(([path]) => path.endsWith('/lualatex.fmt'));
  return { seeded: formats };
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
async function build({ files, main, args, output, early }) {
  const env = await environment();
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
      env,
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
      await afterBuild();
      await saveState();
    } else if (data.type === 'read') {
      // A file of retex's tree, for the editor (a definition).
      const bytes = data.path.startsWith(TREE_DIR) ? fs.read(data.path)?.slice() : undefined;
      self.postMessage({ id: data.id, bytes }, bytes ? [bytes.buffer] : []);
    }
  } catch (e) {
    self.postMessage({ id: data.id, error: String(e.stack ?? e) });
  }
};
