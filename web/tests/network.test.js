import { expect, test } from 'bun:test';
import { createNetwork, order, reachable } from '../src/network.js';

const lan = { kind: 'lan', origin: 'http://192.168.0.20:7420' };
const warp = { kind: 'warp', origin: 'http://[2606:4700:cf1:1000::2]:7420' };

function memory(entries = {}) {
  const items = new Map(Object.entries(entries).map(([k, v]) => [`rexy.v1.${k}`, JSON.stringify(v)]));
  return { getItem: k => items.get(k) ?? null, setItem: (k, v) => items.set(k, v), items };
}
function on(origin, { routes = [lan, warp], passes = {}, answers = [], online = true } = {}) {
  const went = [], probed = [], store = memory({ routes, passes });
  const { host } = new URL(origin);
  const place = { origin, pathname: '/', search: '?posture=cover', host };
  const network = createNetwork({
    store, place, go: href => went.push(href),
    probe: async target => (probed.push(target), answers.includes(target)),
    api: async (path, options) => {
      if (path === '/api/routes') return { routes };
      if (options?.method !== 'POST' || !online) throw new Error('Cannot reach Rexy');
      return { pass: `fresh${++drawn}` };
    },
  });
  let drawn = 0;
  return { network, went, probed, store };
}

test('auto tries the home network before warp and a chosen kind alone', () => {
  expect(order([warp, lan], 'auto')).toEqual([lan, warp]);
  expect(order([warp, lan], 'lan')).toEqual([lan]);
  expect(order([warp, lan], 'warp')).toEqual([warp]);
  expect(order([warp, lan], 'nonsense')).toEqual([lan, warp]);
});

test('auto on warp moves to the home network only when it answers, carrying a pass', async () => {
  const home = on(warp.origin, { passes: { [lan.origin]: 'p-lan' }, answers: [lan.origin] });
  expect(await home.network.settle('auto')).toBe(true);
  expect(home.went).toEqual([`${lan.origin}/?posture=cover&network=auto#pass=fresh1`]);
  expect(JSON.parse(home.store.getItem('rexy.v1.passes'))).toEqual({});
  const away = on(warp.origin, { passes: { [lan.origin]: 'p-lan' } });
  expect(await away.network.settle('auto')).toBe(false);
  expect([away.probed, away.went]).toEqual([[lan.origin], []]);
  const fell = on(warp.origin, { answers: [lan.origin] });
  expect(await fell.network.settle('auto', { stay: true })).toBe(false);
  expect(fell.probed).toEqual([]);
});

test('a chosen kind moves at once, and nothing moves where the bridge has no route', async () => {
  const chosen = on(lan.origin, { passes: { [warp.origin]: 'p-warp' } });
  expect(await chosen.network.settle('warp', { chosen: true })).toBe(true);
  expect(chosen.went).toEqual([`${warp.origin}/?posture=cover&network=warp#pass=fresh1`]);
  const stale = on(lan.origin, { passes: { [warp.origin]: 'p-warp' }, online: false });
  expect(await stale.network.settle('warp', { chosen: true })).toBe(true);
  expect(stale.went).toEqual([`${warp.origin}/?posture=cover&network=warp#pass=p-warp`]);
  const settled = on(lan.origin);
  expect(await settled.network.settle('auto')).toBe(false);
  expect(await settled.network.settle('lan')).toBe(false);
  const tethered = on('http://127.0.0.1:7420');
  expect(await tethered.network.settle('warp')).toBe(false);
  expect(tethered.went).toEqual([]);
  expect(on(lan.origin).network.kind()).toBe('LAN');
  expect(on(warp.origin).network.kind()).toBe('WARP');
  expect(tethered.network.kind()).toBe('');
});

test('when the bridge stops answering the page goes to the next route that does and stays', async () => {
  const left = on(lan.origin, { passes: { [warp.origin]: 'p-warp' }, answers: [warp.origin], online: false });
  expect(await left.network.fallback('auto')).toBe(true);
  expect(left.probed).toEqual([warp.origin]);
  expect(left.went).toEqual([`${warp.origin}/?posture=cover&network=auto#pass=p-warp&stay=1`]);
  const nowhere = on(lan.origin);
  expect(await nowhere.network.fallback('auto')).toBe(false);
  const pinned = on(lan.origin, { answers: [warp.origin] });
  expect(await pinned.network.fallback('lan')).toBe(false);
});

test('an IPv6 route counts as answering while the device is online', async () => {
  const saved = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  try {
    Object.defineProperty(globalThis, 'navigator', { value: { onLine: false }, configurable: true });
    expect(await reachable(warp.origin)).toBe(false);
    Object.defineProperty(globalThis, 'navigator', { value: { onLine: true }, configurable: true });
    expect(await reachable(warp.origin)).toBe(true);
  } finally {
    if (saved) Object.defineProperty(globalThis, 'navigator', saved);
  }
});

test('learning keeps one pass for each other route and none for this one', async () => {
  const { network, store } = on(lan.origin, { routes: [lan, warp] });
  await network.learn();
  const passes = JSON.parse(store.getItem('rexy.v1.passes'));
  expect(Object.keys(passes)).toEqual([warp.origin]);
  expect(JSON.parse(store.getItem('rexy.v1.routes'))).toEqual([lan, warp]);
});
