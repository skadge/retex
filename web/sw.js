// The service worker of the editor page. It makes the page cross-origin
// isolated, which GitLab Pages cannot do with headers of its own, so that
// the build worker can wait for the files the page fetches for it (see
// worker.js); and it keeps the engine, the TeX tree and the caches made
// with the site (the format) in the browser's cache. `cargo xtask wasm
// --site` puts the site's build in the cache's name: a new site replaces
// the cache.

const CACHE = 'retex-@BUILD@';

self.addEventListener('install', () => self.skipWaiting());

self.addEventListener('activate', (event) => {
  event.waitUntil((async () => {
    for (const key of await caches.keys()) {
      // The engine and the tree, and what the build worker keeps.
      if (key !== CACHE && key !== `${CACHE}-state`) await caches.delete(key);
    }
    await self.clients.claim();
  })());
});

self.addEventListener('fetch', (event) => {
  const url = new URL(event.request.url);
  if (url.origin !== location.origin || event.request.method !== 'GET') return;
  event.respondWith((async () => {
    const cached = url.pathname.endsWith('/retex.wasm') || url.pathname.includes('/tree/')
      || url.pathname.includes('/seed/');
    let response = cached ? await caches.match(event.request) : undefined;
    if (!response) {
      response = await fetch(event.request);
      // Kept while the response goes on, so that the engine compiles as
      // it downloads instead of once it is in the cache.
      if (cached && response.ok) {
        const copy = response.clone();
        event.waitUntil(caches.open(CACHE).then((cache) => cache.put(event.request, copy)).catch(() => {}));
      }
    }
    const headers = new Headers(response.headers);
    headers.set('Cross-Origin-Embedder-Policy', 'require-corp');
    headers.set('Cross-Origin-Opener-Policy', 'same-origin');
    return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
  })());
});
