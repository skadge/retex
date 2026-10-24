// The build worker: retex's WebAssembly module over an in-memory file
// system. The TeX tree is listed by `tree/index.txt`, a line per file: its
// size and its path (under `/texlive`), then, for the small files fetched
// with the others of their directory, the number of their pack
// (`tree/packs/N`) and their offset in it. A file is fetched the first
// time retex opens it, from `tree/<path>` or with its pack. The format
// and the other caches stay in memory from build to build.

import { Exit, FileSystem, Wasi } from './wasi.js';

const fs = new FileSystem();
let module = null;

/// The `size` bytes at `url`, fetched while the module waits (WASI calls
/// cannot wait for a promise). When the page is cross-origin isolated
/// (see sw.js), the page fetches them into shared memory and the worker
/// waits for it; otherwise with a synchronous request, which Firefox
/// serves but Chrome fails once the worker has run for a few seconds
/// without returning to its event loop (observed).
function fetchSync(url, size) {
  if (self.crossOriginIsolated) {
    const control = new Int32Array(new SharedArrayBuffer(8));
    const data = new SharedArrayBuffer(Math.max(size, 1));
    self.postMessage({ type: 'fetch', url, control, data });
    Atomics.wait(control, 0, 0);
    if (control[0] !== 1) throw new Error(`${url}: ${control[1] ? `HTTP ${control[1]}` : 'not fetched'}`);
    return new Uint8Array(data).slice(0, size);
  }
  const req = new XMLHttpRequest();
  req.open('GET', url, false);
  req.responseType = 'arraybuffer';
  req.send();
  if (req.status !== 200) throw new Error(`${url}: HTTP ${req.status}`);
  return new Uint8Array(req.response);
}

async function init() {
  const [wasm, index] = await Promise.all([
    WebAssembly.compileStreaming(fetch('retex.wasm')),
    fetch('tree/index.txt').then((r) => r.text()),
  ]);
  module = wasm;
  let files = 0;
  const packs = new Map();
  const packSizes = new Map();
  const pack = (n) => {
    if (!packs.has(n)) packs.set(n, fetchSync(`tree/packs/${n}`, packSizes.get(n)));
    return packs.get(n);
  };
  for (const line of index.split('\n')) {
    const [size, path, n, offset] = line.split(' ');
    if (!path) continue;
    const bytes = Number(size);
    let fetch;
    if (n === undefined) {
      fetch = () => fetchSync(`tree${path}`, bytes);
    } else {
      const start = Number(offset);
      packSizes.set(n, Math.max(packSizes.get(n) ?? 0, start + bytes));
      fetch = () => pack(n).slice(start, start + bytes);
    }
    fs.add(path, null, fetch, bytes);
    files++;
  }
  fs.mkdirs('/cache');
  return files;
}

/// The project's files written by the last build, removed from the file
/// system when the project no longer has them.
let written = new Set();

/// Runs retex on the project's files (text or bytes, by path); returns
/// its output and the PDF, or the file of another output format
/// (`output`: its extension, with `--output-format` in `args`).
async function build({ files, main, args, output }) {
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
  if (output) fs.remove(`/${job}.${output}`);
  const out = [];
  const decoder = new TextDecoder();
  const wasi = new Wasi({
    fs,
    args: ['retex', '--color=never', ...(args ?? []), main],
    env: {
      HOME: '/home',
      RETEX_CACHE: '/cache',
      TEXMFCNF: '/texlive/texmf-dist/web2c',
      SELFAUTOLOC: '/texlive/bin/wasm32-wasi',
      SELFAUTODIR: '/texlive/bin',
      SELFAUTOPARENT: '/texlive',
      SELFAUTOGRANDPARENT: '/',
    },
    stdout: (b) => out.push(decoder.decode(b, { stream: true })),
    stderr: (b) => out.push(decoder.decode(b, { stream: true })),
  });
  const instance = await WebAssembly.instantiate(module, wasi.imports());
  const started = performance.now();
  let code;
  try {
    code = wasi.start(instance);
  } catch (e) {
    out.push(`\n[worker] ${e instanceof Exit ? `exit ${e.code}` : e.stack ?? e}\n`);
    code = 134;
  }
  const pdf = output ? null : fs.read(`/${job}.pdf`);
  const file = output ? fs.read(`/${job}.${output}`) : null;
  return { code, output: out.join(''), pdf, file, seconds: (performance.now() - started) / 1000 };
}

self.onmessage = async ({ data }) => {
  try {
    if (data.type === 'init') {
      self.postMessage({ id: data.id, files: await init() });
    } else if (data.type === 'build') {
      const result = await build(data);
      self.postMessage({ id: data.id, ...result }, [result.pdf, result.file].filter(Boolean).map((b) => b.buffer));
    }
  } catch (e) {
    self.postMessage({ id: data.id, error: String(e.stack ?? e) });
  }
};
