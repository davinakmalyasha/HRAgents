/* Karier service worker — hand-written, zero dependencies.
   Strategy:
   - install: precache the app shell (core URLs known statically; hashed
     Vite assets are picked up cache-first at runtime below).
   - static assets (scripts/styles/images/fonts/manifest/icons): cache-first.
   - GET /api/jobs*: network-first, falling back to the cached copy so the
     job list survives a flaky connection.
   - every other API call (auth, /api/me*, apply POSTs, psikotes, CV
     download): network only — never cached.
   - navigations: network-first, then the cached shell, then an inline
     offline page.
*/
"use strict";

const CACHE_NAME = "karier-v1";
const CORE_URLS = [
  "/",
  "/index.html",
  "/manifest.webmanifest",
  "/icons/icon.svg",
  "/icons/icon-192.png",
  "/icons/icon-512.png",
  "/icons/maskable-512.png",
  "/icons/apple-touch-icon.png",
];

const OFFLINE_HTML = `<!doctype html>
<html lang="id">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="theme-color" content="#0f766e">
<title>Karier — Offline</title>
<style>
  body{font-family:system-ui,'Segoe UI',sans-serif;background:#f6f8f7;color:#16211f;margin:0;display:grid;place-items:center;min-height:100vh;padding:24px;text-align:center}
  .card{background:#fff;border:1px solid #d9e2dd;border-radius:16px;padding:28px;max-width:420px}
  h1{font-size:20px;margin:0 0 8px}p{color:#5b6b66;line-height:1.5}button{background:#0f766e;color:#fff;border:0;border-radius:999px;padding:10px 18px;font-weight:600;cursor:pointer}
</style>
</head>
<body>
  <main class="card">
    <h1>Anda sedang offline</h1>
    <p>Karier tidak dapat memuat halaman ini tanpa koneksi. Sambungkan kembali internet Anda, lalu coba lagi — lowongan yang pernah dibuka mungkin masih tersedia dari salinan terakhir.</p>
    <button type="button" onclick="window.location.reload()">Coba lagi</button>
  </main>
</body>
</html>`;

self.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      const cache = await caches.open(CACHE_NAME);
      // Cache each URL independently so one missing asset cannot abort
      // the whole install (hashed bundle names change every build).
      await Promise.allSettled(CORE_URLS.map((url) => cache.add(url)));
    })(),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      const keys = await caches.keys();
      await Promise.all(
        keys.filter((key) => key !== CACHE_NAME).map((key) => caches.delete(key)),
      );
      await self.clients.claim();
    })(),
  );
});

self.addEventListener("message", (event) => {
  if (event.data && event.data.type === "SKIP_WAITING") {
    self.skipWaiting();
  }
});

function isStaticAssetRequest(request) {
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return false;
  if (url.pathname.startsWith("/assets/") || url.pathname.startsWith("/icons/")) return true;
  if (url.pathname === "/manifest.webmanifest" || url.pathname === "/sw.js") return true;
  const dest = request.destination;
  if (["script", "style", "image", "font", "manifest"].includes(dest)) return true;
  return /\.(?:js|css|png|svg|jpg|jpeg|webp|ico|woff2?|webmanifest)$/i.test(url.pathname);
}

async function cacheFirst(request) {
  const cache = await caches.open(CACHE_NAME);
  const hit = await cache.match(request);
  if (hit) return hit;
  const response = await fetch(request);
  if (response && response.status === 200) {
    await cache.put(request, response.clone());
  }
  return response;
}

async function networkFirst(request, urlsToCache) {
  const cache = await caches.open(CACHE_NAME);
  try {
    const response = await fetch(request);
    if (response && response.status === 200 && urlsToCache) {
      await cache.put(request, response.clone());
    }
    return response;
  } catch (err) {
    const hit = await cache.match(request);
    if (hit) return hit;
    // Navigations fall back to the cached shell, then the offline page.
    if (request.mode === "navigate") {
      const shell = (await cache.match("/index.html")) || (await cache.match("/"));
      if (shell) return shell;
      return new Response(OFFLINE_HTML, {
        status: 200,
        headers: { "Content-Type": "text/html; charset=utf-8" },
      });
    }
    throw err;
  }
}

self.addEventListener("fetch", (event) => {
  const { request } = event;
  if (request.method !== "GET") return; // Never intercept/cache POSTs (auth, apply, psikotes).
  const url = new URL(request.url);

  if (url.pathname.startsWith("/api/")) {
    // Public job reads are cacheable (network-first). Everything else under
    // /api (auth, me, applications, CV download, export) is network-only.
    if (url.pathname === "/api/jobs" || url.pathname.startsWith("/api/jobs/")) {
      event.respondWith(networkFirst(request, true));
    } else {
      event.respondWith(fetch(request));
    }
    return;
  }

  if (request.mode === "navigate") {
    event.respondWith(networkFirst(request, false));
    return;
  }

  if (isStaticAssetRequest(request)) {
    event.respondWith(cacheFirst(request));
  }
});
