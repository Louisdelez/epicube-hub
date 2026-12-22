// Service worker du Hub mobile d'Epicube (PWA).
//
// Il garde l'interface (page, style, script, icônes) et le dernier catalogue reçu, pour que la
// boutique s'ouvre tout de suite, même sans réseau. Réseau d'abord : une nouvelle version de
// l'interface ou du catalogue est prise dès qu'elle est en ligne. Le catalogue (/api/store) est
// public ; aucune autre réponse de l'API n'est jamais gardée.
// Les jeux hébergés sous /jeux/<nom>/ ont leur propre service worker : celui-ci n'y touche pas.

const CACHE = "epicube-mobile-v2";
const SHELL = [
  "/",
  "/mobile/assets/store.css",
  "/mobile/assets/store.js",
  "/mobile/manifest.webmanifest",
  "/favicon.png",
  "/mobile/icons/icon-192.png",
  "/mobile/icons/apple-touch-icon.png",
];
const CATALOG = "/api/store";

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k.startsWith("epicube-mobile-") && k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  const url = new URL(req.url);
  if (req.method !== "GET" || url.origin !== self.location.origin) return;
  const isCatalog = url.pathname === CATALOG;
  const ours = url.pathname === "/" || url.pathname.startsWith("/mobile/") || url.pathname === "/favicon.png" || isCatalog;
  if (!ours) return;
  const key = req.mode === "navigate" ? "/" : url.pathname;
  const keep = req.mode === "navigate" || isCatalog || SHELL.includes(url.pathname);
  event.respondWith(
    fetch(req)
      .then((res) => {
        if (res.ok && keep) {
          const copy = res.clone();
          caches.open(CACHE).then((c) => c.put(key, copy));
        }
        return res;
      })
      .catch(() => caches.match(key).then((hit) => hit || Response.error())),
  );
});
