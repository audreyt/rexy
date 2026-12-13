const version = 'rexy-shell-v2';
const shell = new Set([
  '/index.html',
  '/manifest.webmanifest',
  '/icon.svg',
  '/fonts/Inter.ttf',
  '/fonts/JetBrainsMono.ttf',
  '/fonts/JetBrainsMono-Italic.ttf',
  '/styles/base.css',
  '/styles/layout.css',
  '/styles/deck.css',
  '/styles/overlays.css',
  '/src/posture.js',
  '/src/store.js',
  '/src/transport.js',
  '/src/app.js',
  '/src/box-drawing.js',
  '/src/terminal-canvas.js',
  '/src/input-ime.js',
  '/src/command-deck.js',
  '/src/overlays.js',
  '/src/network.js',
]);

// Only this credential-free install can write to the cache.
async function install() {
  const cache = await caches.open(version);
  await Promise.all([...shell].map(async path => {
    const response = await fetch(path, { credentials: 'omit', redirect: 'error', cache: 'reload' });
    const policy = response.headers.get('Cache-Control') || '';
    if (response.status !== 200 || response.redirected || /private|no-store/i.test(policy)) {
      throw new Error(`Not a public shell resource: ${path}`);
    }
    await cache.put(path, response);
  }));
}

self.addEventListener('install', event => event.waitUntil(install()));
self.addEventListener('activate', event => event.waitUntil((async () => {
  for (const key of await caches.keys()) {
    if (key.startsWith('rexy-shell-') && key !== version) await caches.delete(key);
  }
  await self.clients.claim();
})()));

async function cached(path) {
  return (await caches.open(version)).match(path);
}

self.addEventListener('fetch', event => {
  const request = event.request;
  const url = new URL(request.url);
  if (request.method !== 'GET' || url.origin !== self.location.origin || url.search ||
      url.pathname.startsWith('/api/') || url.pathname === '/ws') return;
  if (request.mode === 'navigate' && ['/', '/index.html'].includes(url.pathname)) {
    event.respondWith(fetch(request).catch(() => cached('/index.html')));
  } else if (shell.has(url.pathname)) {
    event.respondWith(cached(url.pathname).then(hit => hit || fetch(request)));
  }
});
