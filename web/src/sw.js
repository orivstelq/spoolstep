// Only the immutable application shell is cached, after the user opts in.
const PREFIX =
  "spoolstep-shell:" + new URL("./", self.location.href).pathname + ":";
const CACHE = PREFIX + "BUILD_ID";
const URLs = [
  "./",
  "./index.html",
  "./landing.html",
  "./landing.js",
  "./styles.css",
  "./app.js",
  "./bridge.js",
  "./worker.js",
  "./engine.wasm",
  "./examples.json",
  "./manifest.webmanifest",
  "./icon.svg",
  "./fixtures/replay-v1.json",
  "./fixtures/trap-v1.json",
  "./fixtures/shipping-failure-v1.json",
  "./fixtures/shipping-view-v1.json",
].map((path) => new URL(path, self.location.href).href);
self.addEventListener("install", (event) =>
  event.waitUntil(
    caches
      .open(CACHE)
      .then((cache) => cache.addAll(URLs))
      .then(() => self.skipWaiting()),
  ),
);
self.addEventListener("activate", (event) =>
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys
            .filter((key) => key.startsWith(PREFIX) && key !== CACHE)
            .map((key) => caches.delete(key)),
        ),
      )
      .then(() => self.clients.claim()),
  ),
);
self.addEventListener("fetch", (event) => {
  if (event.request.method !== "GET" || !URLs.includes(event.request.url))
    return;
  event.respondWith(
    caches
      .open(CACHE)
      .then((cache) => cache.match(event.request))
      .then((cached) => cached || fetch(event.request)),
  );
});
