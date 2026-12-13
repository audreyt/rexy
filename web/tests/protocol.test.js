import { expect, onTestFinished, test } from 'bun:test';
import { createStore } from '../src/store.js';
import { createTransport } from '../src/transport.js';

const hello = { type: 'hello', version: 1, peer: 7, pong: null, maxUploadBytes: 16777216, maxMessageBytes: 65536 };
const target = { host: 'home', pane: 'p1' };
const tabs = [1, 2, 3].map(n => ({
  id: `t${n}`, name: `Tab ${n}`, focus: `p${n}`, label: null, zoomed: false, idle: true, hidden: [], borders: [], floats: [],
  panes: [{ id: `p${n}`, title: 'Shell', program: 'bash', label: '', agent: false, activity: 'idle', message: '',
    task: '', progress: null, status: '', owner: true, idle: true, rect: [0, 0, 1, 1], float: null }],
}));
function state(rev, index = 0) {
  const tab = tabs[index], active = { host: 'home', session: 's', tab: tab.id, pane: tab.focus };
  return {
    type: 'state', active, rev, peek: null, sizeOwner: 7, questions: [], theme: null,
    keymap: { bindings: [], modes: [], commands: [], actions: [] },
    hosts: [{ id: 'home', connected: true, editable: false, status: '', label: 'Local', selectedSession: 's',
      selectedTab: tab.id, sessions: [{ id: 's', name: 'Dev', active: tab.id, tabs }] }],
  };
}
const frame = {
  type: 'frame', ...target, rev: 2, seq: 8,
  screen: {
    rows: 1, cols: 4, fg: 16777215, bg: 0, ansi: [1, 2, 3, 4], cursor: null, caret: false,
    mouseTracking: false, alternateScreen: false, alternateScroll: false, scrollOffset: 0, history: 0,
    selected: [], found: null, pictures: [],
    lines: [[false, [[0, 1, 16777215, 0, 0, null, 'A'], [1, 2, 16777215, 0, 1024, null, '台'],
      [3, 1, 16777215, 0, 1, null, 'B']], []]],
  },
};
const wire = [
  { type: 'subscribe', id: 1, scope: 'tab', takeSize: false },
  { type: 'input', id: 2, ...target, input: { kind: 'text', text: '台灣 Pixel 11 Pro Fold' } },
  { type: 'resize', id: 3, ...target, cols: 80, rows: 24, cellWidth: 18, cellHeight: 40 },
  { type: 'action', id: 4, host: 'home', action: { op: 'answer', call: 'q1', answer: { kind: 'chosen', ids: ['a'] } } },
  { type: 'terminal_request', id: 5, ...target, request: { op: 'step', older: true } },
  { type: 'ping', id: 6 },
];

test('state revisions and frame sequence numbers exclude stale, premature and departed screens', () => {
  const store = createStore();
  const { receive, read } = store;
  receive(hello);
  receive(state(2));
  receive(frame);
  receive(state(1, 2));
  for (const [rev, seq] of [[1, 20], [2, 7], [3, 9]]) receive({ ...frame, rev, seq, screen: null });
  receive({ ...hello, pong: 9 });
  expect(read().frames.get('["home","p1"]')).toEqual(frame);
  expect(read().state.active.tab).toBe('t1');
  receive(state(3, 1));
  expect(read().frames.size).toBe(0);
  receive({ ...hello, peer: 8 });
  receive(state(1));
  expect(read().state.rev).toBe(1);
  expect(read().peer).toBe(8);
});

for (const [start, code, key, next] of [[0, 'BracketLeft', '{', 't3'], [2, 'BracketRight', '}', 't1'],
  [1, 'BracketLeft', '[', 't1'], [1, 'BracketRight', ']', 't3']]) {
  test(`Cmd Shift ${code} rotates from t${start + 1} to ${next}`, () => {
    const store = createStore(), actions = [];
    store.receive(hello);
    store.receive(state(2, start));
    const result = store.shortcut({ key, code, metaKey: true, shiftKey: true, repeat: false }, {
      read: () => ({ ...store.read(), target: { host: 'home', pane: tabs[start].focus }, busy: false }),
      action: (host, op) => !!actions.push([host, op]),
    });
    expect(result).toBe('handled');
    expect(actions).toEqual([['home', { op: 'select_tab', session: 's', tab: next }]]);
  });
}

function install(environment) {
  for (const [key, value] of Object.entries(environment)) {
    const before = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, value });
    onTestFinished(() => {
      if (before) Object.defineProperty(globalThis, key, before);
      else delete globalThis[key];
    });
  }
}
async function connect() {
  const sockets = [], phases = [], errors = [], messages = [], window = new EventTarget();
  let connected = Promise.withResolvers();
  class Socket {
    readyState = 1;
    bufferedAmount = 0;
    sent = [];
    constructor(url) {
      this.url = url;
      sockets.push(this);
      connected.resolve(this);
    }
    close() {
      if (this.readyState === 3) return;
      this.readyState = 3;
      this.onclose?.();
    }
    send(text) { this.sent.push(JSON.parse(text)); }
    deliver(m) { this.onmessage({ data: JSON.stringify(m) }); }
  }
  install({ window, WebSocket: Socket, location: new URL('https://rexy.test/?posture=cover'),
    fetch: async path => path === '/api/state' ? Response.json(state(1)) : new Response(null, { status: 404 }) });
  const transport = createTransport({ onMessage: m => messages.push(m), onPhase: p => phases.push(p), onError: e => errors.push(e) });
  onTestFinished(transport.stop);
  await transport.start(null);
  const ws = sockets[0];
  ws.deliver(hello);
  ws.deliver(state(2));
  const reconnect = () => {
    connected = Promise.withResolvers();
    window.dispatchEvent(new Event('online'));
    return connected.promise;
  };
  return { transport, ws, messages, phases, errors, reconnect };
}

test('transport assigns monotone IDs to all six Wire v1 envelopes and applies the UTF-8 limit', async () => {
  const { transport, ws, errors } = await connect();
  expect(ws.url).toBe('wss://rexy.test/ws');
  for (const { id, ...body } of wire) expect(transport.send(body)).toBe(true);
  expect(transport.send({ type: 'input', ...target, input: { kind: 'text', text: '台'.repeat(22000) } })).toBe(false);
  expect(ws.sent).toEqual(wire);
  expect(errors).toHaveLength(1);
});

test('a recovered socket waits for hydration, ignores old callbacks and never replays input', async () => {
  const { transport, ws, messages, phases, reconnect } = await connect();
  const input = { type: 'input', ...target, input: { kind: 'text', text: 'x' } };
  expect(transport.send(input)).toBe(true);
  ws.close();
  expect(transport.send(input)).toBe(false);
  const next = await reconnect();
  next.deliver({ ...hello, peer: 8 });
  expect(transport.send(input)).toBe(false);
  next.deliver(state(3));
  next.deliver(frame);
  ws.deliver(state(99));
  expect(messages.at(-1)).toEqual(frame);
  expect(phases).toEqual(['connecting', 'live', 'offline', 'connecting', 'live']);
  expect(next.sent).toEqual([]);
  expect(transport.send({ type: 'ping' })).toBe(true);
  expect(next.sent).toEqual([{ type: 'ping', id: 1 }]);
});

test('the worker serves static assets and offline navigation, bypassing private and query-bearing requests', async () => {
  const handlers = new Map(), origin = 'https://rexy.test';
  const cache = new Map([['/src/app.js', new Response('asset')], ['/index.html', new Response('index')]]);
  install({
    self: { location: { origin }, addEventListener: (type, fn) => handlers.set(type, fn) },
    caches: { open: async () => ({ match: path => cache.get(path) }) },
    fetch: async () => { throw new TypeError('offline'); },
  });
  await import('../sw.js');
  function fetchEvent(path, method = 'GET', mode = 'same-origin') {
    let response;
    const request = { url: new URL(path, origin).href, method, mode };
    handlers.get('fetch')({ request, respondWith: p => { response = p; } });
    return response;
  }
  expect(await fetchEvent('/src/app.js')).toBe(cache.get('/src/app.js'));
  expect(await fetchEvent('/', 'GET', 'navigate')).toBe(cache.get('/index.html'));
  for (const path of ['/api/state', '/api/auth', '/api/upload', '/api/action', '/api/picture/home/p1/1', '/ws',
    '/src/app.js?x=1', 'https://other.test/src/app.js']) expect(fetchEvent(path)).toBeUndefined();
  expect(fetchEvent('/?token=example', 'GET', 'navigate')).toBeUndefined();
  expect(fetchEvent('/src/app.js', 'POST')).toBeUndefined();
});
