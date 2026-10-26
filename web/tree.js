// The TeX tree and the environment retex runs in, for the build worker
// (worker.js) and for the caches made with the site (prebuild.mjs): both
// must see the same files, at the same times, under the same paths, for
// the format and the indexes made with the site to be valid in the page.
//
// The tree is listed by `tree/index.txt`, a line per file: its size and
// its path (under `/texlive`), then, for the small files fetched with the
// others of their directory, the number of their pack (`tree/packs/N`)
// and their offset in it. A file is fetched the first time retex opens
// it: `read(path, size)` gets the bytes of a path of the site.

export const ENV = {
  HOME: '/home',
  RETEX_CACHE: '/cache',
  TEXMFCNF: '/texlive/texmf-dist/web2c',
  SELFAUTOLOC: '/texlive/bin/wasm32-wasi',
  SELFAUTODIR: '/texlive/bin',
  SELFAUTOPARENT: '/texlive',
  SELFAUTOGRANDPARENT: '/',
};

/// Adds the files of the tree listed by `index` to `fs`; returns their
/// number. `read(url, size, path)` fetches a file (`path`: the file read,
/// for the progress shown).
export function addTree(fs, index, read) {
  let files = 0;
  const packs = new Map();
  const packSizes = new Map();
  const pack = (n, path) => {
    if (!packs.has(n)) packs.set(n, read(`tree/packs/${n}`, packSizes.get(n), path));
    return packs.get(n);
  };
  for (const line of index.split('\n')) {
    const [size, path, n, offset] = line.split(' ');
    if (!path) continue;
    const bytes = Number(size);
    let fetch;
    if (n === undefined) {
      fetch = () => read(`tree${path}`, bytes, path);
    } else {
      const start = Number(offset);
      packSizes.set(n, Math.max(packSizes.get(n) ?? 0, start + bytes));
      fetch = () => pack(n, path).slice(start, start + bytes);
    }
    fs.add(path, null, fetch, bytes);
    files++;
  }
  return files;
}

/// Adds the caches made with the site, listed by `seed/index.txt` (size
/// and path under `/cache`), to `fs`, but those it has already; returns
/// the paths added.
export function addSeed(fs, index, read) {
  const added = [];
  for (const line of index.split('\n')) {
    const [size, path] = line.split(' ');
    if (!path || fs.lookup(path)) continue;
    const bytes = Number(size);
    fs.add(path, null, () => read(`seed${path}`, bytes, path), bytes);
    added.push(path);
  }
  return added;
}
