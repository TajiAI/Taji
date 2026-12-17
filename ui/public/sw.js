// The phone's "Can't reach Taji" page while the Mac sleeps: its sidecar, which serves `offline.html` when the kernel does
// not answer, sleeps with it, so only a worker on the phone can. It answers navigations alone, network first, and caches
// nothing but that page: no app file, answer or token.
const OFFLINE = "/app/offline.html";
// The build stamps the page's content hash here (`vite.config.ts`): a new page is a new worker and a new cache.
const CACHE = "offline-__OFFLINE_HASH__";

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll([OFFLINE])));
  void self.skipWaiting();
});

self.addEventListener("activate", (event) =>
  event.waitUntil(
    caches
      .keys()
      .then((names) => Promise.all(names.filter((name) => name !== CACHE).map((name) => caches.delete(name))))
      .then(() => self.clients.claim()),
  ),
);

self.addEventListener("fetch", (event) => {
  if (event.request.mode !== "navigate") return;
  event.respondWith(fetch(event.request).catch(() => caches.match(OFFLINE)));
});
