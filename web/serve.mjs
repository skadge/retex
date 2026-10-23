// A static server for the site, for development and tests:
//   node web/serve.mjs SITE_DIR [PORT] [--result FILE]
// With --result, a POST to /result is written to FILE and the server
// stops (test.html, driven by a headless browser).

import { createServer } from 'node:http';
import { readFile, writeFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';

const args = process.argv.slice(2);
const resultAt = args.indexOf('--result');
const resultFile = resultAt >= 0 ? args.splice(resultAt, 2)[1] : null;
const [root, port = '8000'] = args;
const TYPES = {
  '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript',
  '.wasm': 'application/wasm', '.css': 'text/css', '.json': 'application/json',
  '.svg': 'image/svg+xml', '.pdf': 'application/pdf', '.txt': 'text/plain',
};

const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://localhost');
  if (req.method === 'POST' && url.pathname === '/result' && resultFile) {
    const chunks = [];
    for await (const c of req) chunks.push(c);
    await writeFile(resultFile, Buffer.concat(chunks));
    res.end('ok');
    server.close();
    process.exit(0);
  }
  const path = normalize(join(root, decodeURIComponent(url.pathname)));
  if (!path.startsWith(normalize(root))) { res.statusCode = 403; return res.end(); }
  try {
    const file = url.pathname.endsWith('/') ? join(path, 'index.html') : path;
    const data = await readFile(file);
    res.setHeader('Content-Type', TYPES[extname(file)] ?? 'application/octet-stream');
    res.end(data);
  } catch {
    res.statusCode = 404;
    res.end('not found');
  }
});
server.listen(Number(port), () => console.error(`serving ${root} on http://localhost:${port}/`));
