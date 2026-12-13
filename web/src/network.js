export { createNetwork, order, reachable };

const kinds = { auto: ['lan', 'warp'], lan: ['lan'], warp: ['warp'] };
const names = { lan: 'LAN', warp: 'WARP' };

// The bridge's routes to try in turn: the kind the preference names, or in Auto the home network's before WARP's.
function order(routes, preference) {
  return (kinds[preference] ?? kinds.auto).flatMap(kind => routes.filter(route => route.kind === kind));
}

function reachable(origin) {
  // No policy can name an IPv6 address, so the page cannot ask one whether it answers: being online has to do.
  if (new URL(origin).hostname.startsWith('[')) return Promise.resolve(globalThis.navigator?.onLine !== false);
  const signal = AbortSignal.timeout(2500);
  return fetch(`${origin}/manifest.webmanifest`, { mode: 'no-cors', cache: 'no-store', credentials: 'omit', signal })
    .then(() => true, () => false);
}

function createNetwork({ api, store = globalThis.localStorage, place = globalThis.location,
  go = href => place.assign(href), probe = reachable }) {
  const load = (name, fallback) => {
    try { return JSON.parse(store.getItem(`rexy.v1.${name}`)) ?? fallback; } catch { return fallback; }
  };
  const save = (name, value) => {
    try { store.setItem(`rexy.v1.${name}`, JSON.stringify(value)); } catch { /* this window keeps them */ }
  };
  let routes = load('routes', []), passes = load('passes', {}), moving = false;
  const here = () => routes.find(route => route.origin === place.origin);
  // Each other route gets a pass of its own, as the cookie stays with this origin.
  async function learn() {
    const found = (await api('/api/routes')).routes, drawn = {};
    for (const { origin } of found) if (origin !== place.origin) drawn[origin] = await draw();
    [routes, passes] = [found, drawn];
    save('routes', routes);
    save('passes', passes);
  }
  const draw = async () => (await api('/api/handoff', { method: 'POST' })).pass;
  // Where the bridge still answers here, the pass is drawn as the page leaves; where not, the one kept is used.
  async function move({ origin }, preference, stay) {
    if (moving) return true;
    moving = true;
    if (!stay) passes[origin] = await draw().catch(() => passes[origin]);
    const next = new URL(place.pathname + place.search, origin), hash = new URLSearchParams();
    next.searchParams.set('network', preference);
    if (passes[origin]) hash.set('pass', passes[origin]);
    if (stay) hash.set('stay', '1');
    delete passes[origin];
    save('passes', passes);
    next.hash = hash.toString();
    go(next.href);
    return true;
  }
  async function first(candidates, preference, stay) {
    for (const route of candidates) if (await probe(route.origin)) return move(route, preference, stay);
    return false;
  }
  // Go where the preference points: a chosen kind at once, or in Auto to the home network when it answers here.
  async function settle(preference, { chosen = false, stay = false } = {}) {
    const current = here(), wanted = order(routes, preference);
    if (!current && !chosen || !wanted.length || current?.kind === wanted[0].kind) return false;
    if (preference !== 'auto') return move(wanted[0], preference, false);
    return !stay && first(wanted.filter(route => route.kind === 'lan'), preference, false);
  }
  // The bridge stopped answering here: go to the next route that answers, and stay there.
  function fallback(preference) {
    return first(order(routes, preference).filter(route => route.origin !== place.origin), preference, true);
  }
  return { learn, settle, fallback, kind: () => names[here()?.kind] ?? '' };
}
