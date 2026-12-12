// Loop Gizmo Web — service worker: makes the page work offline and lets it be
// installed as an app.
//
// a) On install, every file of this version is stored in a cache named after
//    the version (__VERSION__ is replaced by tools/build-site.sh with main.js's
//    VERSION, so a new version is a new service worker).
// b) The page and its unversioned scripts (HTML, main.js, the panel's JS
//    loader, the manifest) are fetched from the network first, so a new
//    version is seen at once when online; the cache is the fallback offline.
// c) Versioned files (?v=…: panel and engine wasm, worklet) and icons come from
//    the cache first.
// d) Old versions' caches are deleted when the new worker takes over.
const VERSION = '__VERSION__';
const CACHE = 'loop-gizmo-' + VERSION;
const V = '?v=' + VERSION;
const FILES = [
  './', 'loop-gizmo.html', 'index.html', 'style.css', 'main.js', 'manifest.webmanifest',
  'icon-192.png', 'icon-512.png', 'icon-maskable-512.png',
  'pkg/loop_gizmo_gui.js', 'pkg/loop_gizmo_gui_bg.wasm' + V, 'engine.wasm' + V, 'worklet.js' + V,
];
const NETWORK_FIRST = /(\/|\.html|main\.js|loop_gizmo_gui\.js|\.webmanifest)$/;

self.addEventListener('install', (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(FILES)).then(() => self.skipWaiting()));
});

self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k.startsWith('loop-gizmo-') && k !== CACHE)
        .map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (e) => {
  const req = e.request;
  const url = new URL(req.url);
  if (req.method !== 'GET' || url.origin !== location.origin) return;
  if (req.mode === 'navigate' || NETWORK_FIRST.test(url.pathname)) {
    e.respondWith(
      fetch(req)
        .then((res) => {
          if (res.ok) {
            const copy = res.clone();
            caches.open(CACHE).then((c) => c.put(req, copy));
          }
          return res;
        })
        .catch(() => caches.match(req, { ignoreSearch: req.mode === 'navigate' })
          .then((r) => r || caches.match('loop-gizmo.html'))),
    );
  } else {
    e.respondWith(caches.match(req).then((r) => r || fetch(req)));
  }
});
