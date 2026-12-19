// SODcomplex: lets the page share memory between its worker threads.
//
// Browsers only allow that on "cross-origin isolated" pages, which needs two response headers
// that GitHub Pages can't send. This service worker adds them to every response from this
// site. The page registers it on the first visit and reloads once; later visits are isolated
// straight away. Without it the page falls back to the single-threaded build in st/.
self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));
self.addEventListener('fetch', (e) => {
  const req = e.request;
  if (req.cache === 'only-if-cached' && req.mode !== 'same-origin') return;
  if (new URL(req.url).origin !== self.location.origin) return;
  // the page itself is always checked with the site, so a new version shows on the next
  // visit instead of after the browser's cached copy expires
  const get = req.mode === 'navigate' ? fetch(req.url, { cache: 'no-cache', credentials: 'same-origin' }) : fetch(req);
  e.respondWith(
    get.then((res) => {
      if (res.status === 0) return res;
      const headers = new Headers(res.headers);
      headers.set('Cross-Origin-Embedder-Policy', 'require-corp');
      headers.set('Cross-Origin-Opener-Policy', 'same-origin');
      headers.set('Cross-Origin-Resource-Policy', 'same-origin');
      return new Response(res.body, { status: res.status, statusText: res.statusText, headers });
    })
  );
});
