// The environment retex runs in, for the build worker (worker.js).
//
// The site has no TeX tree: retex makes its own under
// `/cache/texlive/<YEAR>/` from the TeX Live packages it downloads, the
// first time a document needs each one. Its repository is a directory,
// `/tlnet/<snapshot>/` (`RETEX_REPOSITORY`), whose files the worker
// fetches from a mirror of TeX Live by year and snapshot that allows
// this site to read it (CORS): `/tlnet/<snapshot>/<file>` is
// `<SERVER>/<YEAR>/<snapshot>/<file>`, and `<SERVER>/<YEAR>/current`
// names the newest snapshot. retex checks the database's signature and
// each archive's checksum, so the server is not trusted.
//
// The site has only fonts that TeX Live lacks (the Arabic and Devanagari
// of the manual's front page), listed by `fonts/index.txt` (size and
// name), in the user's tree (`$HOME/texmf`).

/// The TeX Live year of retex's tree, and the mirror its packages come
/// from.
export const YEAR = 2026;
export const SERVER = 'https://texlive.texcraft.online/tlnet';

/// Where the site's fonts are, in the file system of the module.
export const FONTS = '/home/texmf/fonts/truetype/site';

export const ENV = {
  HOME: '/home',
  RETEX_CACHE: '/cache',
  RETEX_CONFIG: '/home/retex.toml',
  RETEX_TL: String(YEAR),
};

/// The settings of retex (`RETEX_CONFIG`): packages are downloaded
/// without asking (the page says so).
export const CONFIG = 'packages.download = "always"\n';

/// Adds the fonts listed by `index` to `fs`, each fetched the first time
/// retex reads it with `read(url, size, path)`; returns their number.
export function addFonts(fs, index, read) {
  let files = 0;
  for (const line of index.split('\n')) {
    const [size, name] = line.split(' ');
    if (!name || name.includes('/')) continue;
    const bytes = Number(size);
    const path = `${FONTS}/${name}`;
    fs.add(path, null, () => read(`fonts/${name}`, bytes, path), bytes);
    files++;
  }
  return files;
}
