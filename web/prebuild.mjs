// Makes retex's caches with the site, so that the page does not make them
// on its first build (the format takes seconds, the index of the fonts'
// names a scan of all of them):
//
//   node web/prebuild.mjs SITE_DIR
//
// runs the site's module on the examples of the editor (examples.js),
// over the site's tree, as the build worker does (tree.js), and writes
// the format and the indexes they made to `SITE_DIR/seed/`, listed by
// `seed/index.txt` (and which module made them, `seed/version.txt`); the
// worker fetches them when retex reads them. Then
// it builds each example again, as on a first visit, and lists what that
// fetches (`seed/reads/EXAMPLE.txt`): the worker fetches those files all
// at once before the first build of a project made from the example,
// instead of one after the other as retex reads them. Run by `cargo
// xtask wasm --site` when Node (20 or later) is there.

import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { Exit, FileSystem, Wasi } from './wasi.js';
import { ENV, addSeed, addTree } from './tree.js';
import { EXAMPLES, siteFiles } from './examples.js';

const site = process.argv[2];
if (!site) {
  console.error('usage: node prebuild.mjs SITE_DIR');
  process.exit(2);
}
const read = (path) => new Uint8Array(readFileSync(join(site, path)));

const index = readFileSync(join(site, 'tree/index.txt'), 'utf8');
let fs = new FileSystem();
addTree(fs, index, read);
fs.mkdirs('/cache');
const module = await WebAssembly.compile(readFileSync(join(site, 'retex.wasm')));

/// Builds `example` as the editor does; returns whether a PDF came out.
async function build(name, example) {
  const encoder = new TextEncoder();
  const files = example.files ?? await siteFiles(example, async (path) => read(path));
  for (const [path, content] of Object.entries(files)) {
    fs.add(`/${path}`, typeof content === 'string' ? encoder.encode(content) : content);
  }
  const out = [];
  const decoder = new TextDecoder();
  const wasi = new Wasi({
    fs,
    args: ['retex', '--color=never', '--message-format=json', '-synctex=-1', example.main],
    env: ENV,
    stdout: (b) => out.push(decoder.decode(b, { stream: true })),
    stderr: (b) => out.push(decoder.decode(b, { stream: true })),
  });
  // No snapshots here (the page takes them, see worker.js).
  const imports = { ...wasi.imports(), retex: { snapshot() {} } };
  const instance = await WebAssembly.instantiate(module, imports);
  const started = performance.now();
  try {
    wasi.start(instance);
  } catch (e) {
    if (!(e instanceof Exit)) throw e;
  }
  const job = example.main.replace(/\.tex$/, '');
  const ok = !!fs.read(`/${job}.pdf`);
  console.error(`${name}: ${ok ? 'built' : 'no PDF'} in ${((performance.now() - started) / 1000).toFixed(1)} s`);
  if (!ok) console.error(out.join(''));
  // The next example starts from an empty project.
  for (const path of [...fs.root.children.keys()]) {
    if (path !== 'texlive' && path !== 'cache') fs.remove(`/${path}`);
  }
  return ok;
}

let failed = 0;
for (const [name, example] of Object.entries(EXAMPLES)) {
  if (!(await build(name, example))) failed++;
}

// What every project uses: the formats and the indexes of the tree (not
// the logs, nor what belongs to one document).
const keep = (path) => /^\/cache\/([^/]+\.fmt|kpse\/[^/]+\.idx)$/.test(path);
const lines = [];
let bytes = 0;
for (const [path, file] of fs.files('/cache')) {
  if (!keep(path)) continue;
  const to = join(site, 'seed', path);
  mkdirSync(dirname(to), { recursive: true });
  const data = file.contents();
  writeFileSync(to, data);
  lines.push(`${data.length} ${path}`);
  bytes += data.length;
}
writeFileSync(join(site, 'seed/index.txt'), `${lines.join('\n')}\n`);
console.error(`${join(site, 'seed')}: ${lines.length} files, ${(bytes / 1e6).toFixed(1)} MB`);

// Which module made the seed, over which tree (`seed/version.txt`): a
// host whose module says the same version (`retex --version`), over the
// same tree and environment (tree.js), can use the seed. The format
// holds the version too, and retex makes it again when it differs.
{
  let out = '';
  const wasi = new Wasi({
    fs,
    args: ['retex', '--version'],
    env: ENV,
    stdout: (b) => { out += new TextDecoder().decode(b); },
    stderr: () => {},
  });
  const instance = await WebAssembly.instantiate(module, { ...wasi.imports(), retex: { snapshot() {} } });
  try {
    wasi.start(instance);
  } catch (e) {
    if (!(e instanceof Exit)) throw e;
  }
  const first = out.split('\n')[0];
  const version = first.split(' ')[1];
  if (!first.startsWith('retex ') || !version) throw new Error(`retex --version: ${out}`);
  const texlive = first.match(/TeX Live (\d{4})/)?.[1] ?? 'none';
  const tree = createHash('sha256').update(index).digest('hex').slice(0, 16);
  writeFileSync(
    join(site, 'seed/version.txt'),
    `retex ${version}\ntexlive ${texlive}\ntree ${tree}\n`,
  );
}

// What a first build of each example fetches, the seed with the tree.
const seedIndex = `${lines.join('\n')}\n`;
mkdirSync(join(site, 'seed/reads'), { recursive: true });
for (const [name, example] of Object.entries(EXAMPLES)) {
  const reads = [];
  const record = (path) => {
    reads.push(path);
    return read(path);
  };
  fs = new FileSystem();
  addTree(fs, index, record);
  fs.mkdirs('/cache');
  addSeed(fs, seedIndex, record);
  if (!(await build(name, example))) failed++;
  writeFileSync(join(site, 'seed/reads', `${name}.txt`), `${reads.join('\n')}\n`);
}
process.exit(failed ? 1 : 0);
