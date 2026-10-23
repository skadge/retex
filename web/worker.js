// The build worker: retex's WebAssembly module over an in-memory file
// system. The TeX tree is listed by `tree/index.txt` (one path per line,
// as in the TeX installation retex expects) and each file is fetched from
// `tree/<path>` the first time retex opens it. The format and the other
// caches stay in memory from build to build.

import { Exit, FileSystem, Wasi } from './wasi.js';

const fs = new FileSystem();
let module = null;

/// The bytes at `url`, fetched synchronously (allowed in workers: WASI
/// calls cannot wait for a promise).
function fetchSync(url) {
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
  for (const path of index.split('\n')) {
    if (!path) continue;
    fs.add(path, null, () => fetchSync(`tree${path}`));
    files++;
  }
  fs.mkdirs('/cache');
  return files;
}

/// Runs retex on the project's files; returns its output and the PDF.
async function build({ files, main, args }) {
  // The project is at the root: wasi-libc resolves relative paths from
  // its current directory, `/` when a program starts.
  for (const [name, text] of Object.entries(files)) {
    fs.add(`/${name}`, new TextEncoder().encode(text));
  }
  const out = [];
  const decoder = new TextDecoder();
  const wasi = new Wasi({
    fs,
    args: ['retex', '--color=never', ...(args ?? []), main],
    env: {
      HOME: '/home',
      RETEX_CACHE: '/cache',
      SELFAUTOLOC: '/usr/bin',
      SELFAUTODIR: '/usr',
      SELFAUTOPARENT: '/',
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
  const job = main.replace(/\.tex$/, '');
  const pdf = fs.read(`/${job}.pdf`);
  return { code, output: out.join(''), pdf, seconds: (performance.now() - started) / 1000 };
}

self.onmessage = async ({ data }) => {
  try {
    if (data.type === 'init') {
      self.postMessage({ id: data.id, files: await init() });
    } else if (data.type === 'build') {
      const result = await build(data);
      self.postMessage({ id: data.id, ...result }, result.pdf ? [result.pdf.buffer] : []);
    }
  } catch (e) {
    self.postMessage({ id: data.id, error: String(e.stack ?? e) });
  }
};
