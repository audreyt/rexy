import { watchLayout, resolveLayout, applyTheme } from './posture.js';
import { createStore } from './store.js';
import { createTransport } from './transport.js';
import { mountTerminal } from './terminal-canvas.js';
import { mountIME } from './input-ime.js';
import { mountDeck } from './command-deck.js';
import { mountOverlays } from './overlays.js';
import { createNetwork } from './network.js';

const root = document.documentElement, $ = id => document.getElementById(id);
const url = new URL(location.pathname + location.search, location.origin), fragment = new URLSearchParams(location.hash.slice(1));
if (location.hash) history.replaceState(null, '', url);
const store = createStore(), views = new Map();
const prefs = { posture: null, theme: 'dark', font: 15, rail: true, network: 'auto' };
const model = { prefs, phase: 'connecting', overlay: null, modifiers: 0, preedit: '' };
const key = t => JSON.stringify([t.host, t.pane]);
const by = (list, id) => list?.find(item => item.id === id);
let raf, sample, scope, synced, section = 'sessions', navState, previous, learned, away;
function schedule(patch) {
  Object.assign(model, patch);
  raf ||= requestAnimationFrame(render);
}
const transport = createTransport({ onMessage, onPhase, onError: text => ctx.notice(text, 'error') });
const network = createNetwork({ api: transport.api });
function read() {
  const { state, frames, peer } = store.read(), a = state?.active;
  const target = state?.peek ?? (a?.pane ? { host: a.host, pane: a.pane } : null);
  const busy = model.phase !== 'live' || !!(model.overlay && model.overlay !== 'peek');
  return { ...model, state, frames, peer, target, busy };
}
const ctx = {
  read, prefer, input: (t, input) => model.phase === 'live' && transport.send({ type: 'input', ...t, input }),
  request: (t, request) => transport.send({ type: 'terminal_request', ...t, request }),
  resize: (t, size) => transport.send({ type: 'resize', ...t, ...size }),
  action: (host, action) => transport.send({ type: 'action', host, action }),
  subscribe: (scope, takeSize) => transport.send({ type: 'subscribe', scope, takeSize }),
  upload: transport.upload, picture: transport.picture,
  entries: panel => store.entries(panel, ctx), shortcut: event => store.shortcut(event, ctx),
  editing: (preedit, modifiers) => schedule({ preedit, modifiers }),
  open(panel, target = read().target) {
    schedule({ overlay: panel });
    overlays.open(panel, target);
  },
  close() {
    schedule({ overlay: null });
    overlays.close();
  },
  notice: (...args) => overlays.notice(...args), focusIME: () => ime.focus(),
  key: (...args) => ime.key(...args), toggle: bit => ime.toggle(bit),
};
const ime = mountIME($('ime'), ctx), deck = mountDeck($('deck'), ctx), overlays = mountOverlays($('overlays'), ctx);
function onMessage(m) {
  if (m.type === 'frame' && m.rev > store.read().state?.rev && !synced) synced = ctx.subscribe(scope, false);
  store.receive(m);
  if (m.type === 'state') synced = false;
  if (m.type === 'copied') overlays.copied(m);
  if (m.type === 'toast' || m.type === 'error') ctx.notice(m.message, m.level ?? 'error');
  schedule();
}
function onPhase(phase) {
  root.dataset.phase = phase;
  if (phase === 'pair') {
    store.reset();
    if (model.overlay) overlays.close();
    for (const field of document.querySelectorAll('textarea,input')) field.value = '';
    for (const id of ['toasts', 'transfers', 'rail-list', 'tab-list', 'companions', 'results']) $(id).replaceChildren();
  }
  scope = 'tab';
  if (phase === 'live') {
    clearTimeout(away);
    away = null;
    // Passes live as long as the bridge does, so each connection draws them afresh.
    learned ||= network.learn().then(() => {
      schedule();
      return network.settle(prefs.network, { stay: fragment.has('stay') });
    }).catch(() => { /* the page stays where it is */ }).finally(() => { learned = null; });
  } else if (phase === 'offline') away ||= setTimeout(() => {
    away = null;
    network.fallback(prefs.network);
  }, 4000);
  schedule({ phase, overlay: phase === 'live' ? model.overlay : null });
}
function prefer(patch, save = true) {
  for (const [name, value] of Object.entries(patch)) {
    const select = $(name);
    if (name === 'font' && Number.isInteger(value)) prefs.font = Math.max(9, Math.min(32, value));
    else if (name === 'rail' && typeof value === 'boolean') prefs.rail = value;
    else if (select?.options && [...select.options].some(o => o.value === (value ?? ''))) {
      prefs[name] = value || null;
      select.value = value ?? '';
      if (save) value ? url.searchParams.set(name, value) : url.searchParams.delete(name);
    } else continue;
    if (save) try {
      localStorage.setItem(`rexy.v1.${name}`, String(prefs[name] ?? ''));
    } catch { ctx.notice('Preferences available for this window only', 'info'); }
  }
  if (url.href !== location.href) history.replaceState(history.state, '', url);
  if (save && 'network' in patch) network.settle(prefs.network, { chosen: true });
  if (sample) layout(sample);
}
function layout(next) {
  sample = next;
  const result = resolveLayout({ ...sample, override: prefs.posture });
  const { panels, posture, keyboard } = result, unfolded = posture === 'unfolded';
  const [p, s = p] = unfolded ? [panels[1], panels[0]] : panels;
  for (const [name, box] of [['p', p], ['s', s]])
    for (const [k, n] of Object.entries(box)) root.style.setProperty(`--${name}${k}`, `${n}px`);
  const rail = prefs.rail && (unfolded ? s.w >= 394 || s.w < 250 : p.w >= 600);
  Object.assign(root.dataset, { posture, rail: rail ? 'open' : 'closed', keyboard: keyboard ? 'open' : 'closed',
    deck: posture !== 'tabletop' ? '' : s.h < 48 ? 'upper' : s.h < 400 ? 'compact' : 'full' });
  $('fold-rail').setAttribute('aria-expanded', String(rail));
  if (model.layout?.posture !== posture) navState = null;
  schedule({ layout: result });
}
function button(parent, title, onclick, detail = '') {
  const node = Object.assign(document.createElement('button'), { textContent: title, onclick, title });
  if (detail) node.append(Object.assign(document.createElement('small'), { textContent: detail }));
  parent.append(node);
  return node;
}
function navigation(state, h, session, tab) {
  for (const id of ['rail-list', 'tab-list', 'companions']) $(id).replaceChildren();
  const list = $('rail-list'), side = $('companions');
  for (const node of document.querySelectorAll('[data-section]')) node.setAttribute('aria-pressed', String(node.dataset.section === section));
  for (const entry of ctx.entries(section)) {
    if (entry.group === 'Tabs') continue;
    const node = button(list, entry.title, entry.run, entry.under || entry.group);
    if (section === 'activity') node.dataset.activity = entry.group;
    if (entry.detail === 'Current') node.setAttribute('aria-current', 'true');
  }
  if (section === 'sessions') button(list, 'New Session', () => ctx.action(h.id, { op: 'create_session', name: null }));
  for (const t of session.tabs) {
    const select = () => ctx.action(h.id, { op: 'select_tab', session: session.id, tab: t.id });
    const pane = by(t.panes, t.focus);
    button($('tab-list'), t.name, select).setAttribute('aria-current', String(t === tab));
    button(side, t.name, select, pane?.message || pane?.program).setAttribute('aria-current', String(t === tab));
  }
  for (const p of tab.panes) button(side, p.title || p.program, () => ctx.action(h.id, { op: 'focus', pane: p.id }), p.task);
  $('new-tab').onclick = () => ctx.action(h.id, { op: 'create_tab', session: session.id });
  $('crumb').textContent = `${h.label} › ${session.name} › ${tab.name}`;
  for (const node of $('panes').querySelectorAll('.divider')) node.remove();
  if (model.layout.posture === 'desktop' && !tab.zoomed) tab.borders.forEach(({ room, upright, at }, border) => {
    const node = Object.assign(document.createElement('div'), { className: 'divider' });
    const [x, y, w, height] = room;
    Object.assign(node.dataset, { bounds: JSON.stringify(room), axis: upright ? 'x' : 'y' });
    Object.assign(node.style, upright ? { left: `${at*100}%`, top: `${y*100}%`, height: `${height*100}%` }
      : { top: `${at*100}%`, left: `${x*100}%`, width: `${w*100}%` });
    node.onchange = e => ctx.action(h.id, { op: 'divide', session: session.id, tab: tab.id, border, ...e.detail });
    $('panes').append(node);
  });
  navState = state;
}
function position(node, [x, y, w, h]) {
  const { clientWidth: width, clientHeight: height } = $('panes');
  const edge = (fraction, size) => Math.round(fraction * size) + (fraction > 0 ? 3 : 0) + 'px';
  node.style.inset = `${edge(y, height)} ${edge(1-x-w, width)} ${edge(1-y-h, height)} ${edge(x, width)}`;
}
function terminals(state, tab) {
  const { posture } = model.layout, desktop = posture === 'desktop', live = new Set();
  const { host, pane } = state?.active ?? {};
  function mount(t, role, p) {
    const id = role + key(t), preview = role === 'peek';
    live.add(id);
    if (!views.has(id)) {
      const node = preview ? $('preview') : $('tile').content.firstElementChild.cloneNode(true);
      if (!preview) $(role === 'companion' ? 'companion' : 'panes').append(node);
      views.set(id, { node, ...mountTerminal(node.querySelector('canvas'), ctx, t, role) });
    }
    const { node } = views.get(id);
    if (preview) return;
    const [header, canvas, , status] = node.children;
    header.textContent = canvas.ariaLabel = p.title || p.program || p.id;
    header.hidden = !desktop || !(tab.panes.length > 1 || p.float || tab.zoomed);
    header.onclick = () => ctx.action(host, { op: 'focus', pane: p.id });
    status.textContent = store.read().frames.get(key(t))?.screen ? '' : p.status;
    node.dataset.active = String(p.id === pane);
    node.toggleAttribute('data-float', desktop && !!p.float);
    if (p.float) {
      node.dataset.bounds = JSON.stringify(by(tab.floats, p.float).bounds);
      node.onchange = e => ctx.action(host, { op: 'place', session: state.active.session, tab: tab.id, layer: p.float, ...e.detail });
    }
    node.style.zIndex = p.float ? 3 + tab.floats.findIndex(f => f.id === p.float) : 0;
    if (desktop && !tab.zoomed) position(node, p.rect);
    else node.style.removeProperty('inset');
  }
  if (tab) {
    const other = posture === 'unfolded' && root.dataset.rail === 'closed' && $('companion').clientWidth >= 192
      && tab.panes.find(p => p.id !== pane);
    $('companions').hidden = !!other;
    for (const p of tab.panes) {
      if (p.float && (tab.zoomed || by(tab.floats, p.float)?.away)) continue;
      if (p.id === pane || p === other || desktop && !tab.zoomed)
        mount({ host, pane: p.id }, p.id === pane ? 'main' : p === other ? 'companion' : 'tile', p);
    }
  }
  if (state?.peek) mount(state.peek, 'peek');
  for (const [id, view] of views) if (!live.has(id)) {
    view.destroy();
    if (view.node !== $('preview')) view.node.remove();
    views.delete(id);
  }
}
function render() {
  raf = 0;
  const { state, peer, frames, phase, overlay, layout, modifiers } = read(), a = state?.active;
  const h = by(state?.hosts, a?.host), s = by(h?.sessions, a?.session), t = by(s?.tabs, a?.tab);
  const screen = a && frames.get(key(a))?.screen, live = phase === 'live';
  applyTheme(root, prefs.theme, state?.theme, screen);
  const desired = ['cover', 'tabletop'].includes(layout.posture) ? 'active' : 'tab';
  if (live && desired !== scope && ctx.subscribe(desired, false)) scope = desired;
  const status = !live ? { pair: 'Pair with Rexy', offline: 'Offline', connecting: 'Connecting…' }[phase]
    : !h?.connected ? 'Not Connected' : !s ? 'No Terminals' : !t ? 'No Tabs' : !a.pane ? 'Waiting for pane' : '';
  $('gate').hidden = !status;
  $('status').textContent = status;
  $('reason').textContent = live && !h?.connected ? h?.status ?? '' : '';
  $('retry').hidden = !(phase === 'offline' || live && status);
  $('retry').textContent = !live ? 'Retry' : !h?.connected ? 'Reconnect' : !s ? 'New Session' : 'New Tab';
  $('retry').onclick = () => !live ? launch() : ctx.action(h.id, !h.connected ? { op: 'reconnect' }
    : !s ? { op: 'create_session', name: null } : { op: 'create_tab', session: s.id });
  if (t && navState !== state) navigation(state, h, s, t);
  const bits = ['Ctrl', 'Alt', 'Super'].filter((_, i) => modifiers & (2 << i));
  $('indicators').textContent = [screen?.scrollOffset ? `↑ ${screen.scrollOffset}` : '', ...bits, network.kind(),
    peer === state?.sizeOwner ? 'Connected' : 'Mirror'].filter(Boolean).join(' · ');
  if (live && (!overlay || overlay === 'peek') && state.questions.length) ctx.open('question');
  else if (live && !overlay && state.peek && state.peek !== previous) ctx.open('peek', state.peek);
  else if (overlay === 'question' && !state?.questions.length || overlay === 'peek' && !state?.peek) schedule({ overlay: null });
  previous = state?.peek;
  terminals(state, t);
  for (const mount of [ime, deck, overlays, ...views.values()]) mount.update();
}
function launch(credential = null) {
  transport.start(credential).catch(e => { if (e.name !== 'AbortError') ctx.notice(e.message, 'error'); });
}
for (const name of Object.keys(prefs)) {
  let value;
  try { value = localStorage.getItem(`rexy.v1.${name}`); } catch { value = null; }
  const pins = url.searchParams.getAll(name), select = $(name);
  if (select?.options && pins.length === 1 && pins[0] && [...select.options].some(o => o.value === pins[0])) value = pins[0];
  if (value) prefer({ [name]: name === 'font' ? Number(value) : name === 'rail' ? value !== 'false' : value }, false);
  if (select?.options) select.onchange = () => prefer({ [name]: select.value || null });
}
for (const node of document.querySelectorAll('#primary [data-panel], #secondary [data-panel]')) node.onclick = () => ctx.open(node.dataset.panel);
for (const node of document.querySelectorAll('[data-section]')) node.onclick = () => {
  section = node.dataset.section;
  navState = null;
  if (root.dataset.rail === 'closed') ctx.open(section);
  else schedule();
};
$('fold-rail').onclick = () => prefer({ rail: !prefs.rail });
$('pair-form').onsubmit = event => {
  event.preventDefault();
  launch({ token: $('token').value });
  $('token').value = '';
};
const stop = watchLayout(layout);
const pass = fragment.get('pass'), token = fragment.get('token');
launch(pass ? { pass } : token ? { token } : null);
fragment.delete('token');
fragment.delete('pass');
if (isSecureContext && navigator.serviceWorker) navigator.serviceWorker.register('/sw.js', { scope: '/' })
  .catch(() => ctx.notice('Offline shell unavailable', 'warning'));
window.addEventListener('pagehide', event => {
  transport.stop();
  if (event.persisted) return;
  stop(); cancelAnimationFrame(raf);
  for (const mount of [...views.values(), ime, deck, overlays]) mount.destroy();
});
window.addEventListener('pageshow', event => { if (event.persisted) location.reload(); });
