// Service worker de l'application « Epicube Admin » (PWA).
//
// Il garde une copie de l'interface (page, style, script, icônes) pour que l'application s'ouvre
// tout de suite, même sans réseau. Les données (/api/…) ne sont jamais mises en cache : elles
// viennent toujours du serveur, et leur absence se voit dans le panneau.
// Réseau d'abord : une nouvelle version du panneau est prise dès qu'elle est en ligne.

const CACHE = "epicube-admin-v1";
const SHELL = [
  "/",
  "/admin/assets/admin.css",
  "/admin/assets/admin.js",
  "/favicon.png",
  "/admin/icons/icon-192.png",
  "/admin/icons/apple-touch-icon.png",
];

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  const url = new URL(req.url);
  if (req.method !== "GET" || url.origin !== self.location.origin || url.pathname.startsWith("/api/")) return;
  const key = req.mode === "navigate" ? "/" : url.pathname;
  event.respondWith(
    fetch(req)
      .then((res) => {
        if (res.ok && (req.mode === "navigate" || SHELL.includes(url.pathname))) {
          const copy = res.clone();
          caches.open(CACHE).then((c) => c.put(key, copy));
        }
        return res;
      })
      .catch(() => caches.match(key).then((hit) => hit || Response.error())),
  );
});
