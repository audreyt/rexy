import { expect, onTestFinished, test } from 'bun:test';
import { mountOverlays } from '../src/overlays.js';

// A small bubbling event tree. The controller supplies all option nodes and handlers.
class Node {
  dataset = {};
  children = [];
  attributes = new Map();
  listeners = new Map();
  value = '';
  constructor(tag, doc) { this.tag = tag; this.ownerDocument = doc; }
  addEventListener(type, fn, { signal }) {
    this.listeners.set(type, fn);
    signal.addEventListener('abort', () => this.listeners.delete(type));
  }
  fire(type, props = {}) {
    const e = { target: this, preventDefault() {}, ...props };
    this['on' + type]?.(e);
    for (let n = this; n; n = n.parent) n.listeners.get(type)?.(e);
  }
  click() { this.fire('click'); }
  focus() { this.ownerDocument.activeElement = this; }
  select() { this.selected = this.value; }
  scrollIntoView() {}
  append(...nodes) {
    for (const n of nodes) if (typeof n !== 'string') n.parent = this;
    this.children.push(...nodes);
  }
  prepend(n) { this.children.unshift(n); }
  replaceChildren() { this.children = []; }
  get childElementCount() { return this.children.length; }
  remove() { this.parent.children = this.parent.children.filter(c => c !== this); }
  setAttribute(k, v) { this.attributes.set(k, v); }
  hasAttribute(k) { return this.attributes.has(k); }
  closest(tag) { return tag === this.tag ? this : null; }
  matches(s) { return s.split(',').some(part => this.hasAttribute(part.slice(1, -1))); }
  querySelectorAll(tag) { return this.children.filter(c => c.tag === tag); }
  querySelector(tag) { return this.querySelectorAll(tag)[0]; }
}

const target = { host: 'home', pane: 'p1' }, remote = { host: 'h1', pane: 'p2' };
const choices = ['one', 'two', 'three'].map(id => ({ id, title: id, under: '', detail: '', chosen: id === 'two' }));
function fixture(prompt) {
  const doc = new Node('document'), root = new Node('root', doc);
  doc.append(root);
  doc.hasFocus = () => true;
  doc.createElement = tag => new Node(tag, doc);
  const elements = new Map(), actions = [], requests = [], runs = [], uploads = [];
  const get = id => {
    if (!elements.has(id)) {
      const node = doc.createElement(['confirm', 'dismiss'].includes(id) ? 'button' : id);
      node.hidden = ['sheet', 'find', 'preview'].includes(id);
      root.append(node);
      elements.set(id, node);
    }
    return elements.get(id);
  };
  root.querySelector = selector => get(selector.slice(1));
  const button = attr => {
    const b = doc.createElement('button');
    b.setAttribute(`data-${attr}`, '');
    root.append(b);
    return b;
  };
  const state = { hosts: [{ id: 'home' }, { id: 'h1', label: 'Remote' }], active: target, peek: null,
    questions: prompt ? [{ host: 'h1', call: 'q1', title: 'Select', choices: null, ...prompt }] : [] };
  const model = { state, target, frames: new Map(), phase: 'live' };
  const ctx = {
    read: () => model,
    open: (...args) => api.open(...args), close: () => api.close(),
    action: (host, action) => !!actions.push([host, action]),
    request: (t, req) => !!requests.push([t, req]),
    entries: () => ['P a l', 'Open Palette', 'Palette', 'Pal', 'Tab'].map((title, i) => ({
      key: String(i), group: 'Commands', enabled: true, title, terms: ['tools'], detail: '', under: '', run: () => runs.push(i),
    })),
    async upload(t, file) {
      uploads.push([t, file]);
      if (file.name === 'bad') throw Object.assign(new Error(), { status: 404 });
      return { ok: true, ...t, bytes: file.size, name: 'upload.txt' };
    },
  };
  const api = mountOverlays(root, ctx);
  onTestFinished(api.destroy);
  const rows = () => get('results').querySelectorAll('button');
  const type = (id, text, isComposing = false) => {
    get(id).value = text;
    get(id).fire('input', { isComposing });
  };
  return { api, model, get, rows, type, button, actions, requests, uploads, runs };
}

test('all tokens must match; exact, prefix, substring and subsequence rank in that order', () => {
  const { api, get, rows, type, runs } = fixture();
  api.open('palette');
  type('filter', 'ＰＡＬ tools');
  expect(rows().map(b => b.dataset.key)).toEqual(['3', '2', '1', '0']);
  get('filter').fire('keydown', { key: 'ArrowDown' });
  get('filter').fire('keydown', { key: 'Enter' });
  expect(runs).toEqual([2]);
});

test('on a touch screen a list sheet leaves the keyboard down and a typing sheet raises it', () => {
  const { api, get } = fixture();
  const doc = get('filter').ownerDocument;
  doc.defaultView = { matchMedia: query => ({ matches: query === '(pointer: coarse)' }) };
  api.open('palette');
  expect(doc.activeElement).not.toBe(get('filter'));
  api.close();
  api.open('rename');
  expect(doc.activeElement).toBe(get('filter'));
});

test('a single choice replies to its server once even with a double tap and later settlement', () => {
  const { api, rows, actions, model } = fixture({ choices });
  api.open('question');
  rows()[2].click();
  rows()[2].click();
  model.state.questions = [];
  api.update();
  expect(actions).toEqual([['h1', { op: 'answer', call: 'q1', answer: { kind: 'chosen', ids: ['three'] } }]]);
});

test('multi-choice preserves server preselection and confirms in offered order, not tap order', () => {
  const { api, rows, get, actions } = fixture({ choices, several: true });
  api.open('question');
  rows()[2].click();
  rows()[0].click();
  get('filter').fire('keydown', { key: 'Enter', ctrlKey: true });
  expect(actions[0][1].answer).toEqual({ kind: 'chosen', ids: ['one', 'two', 'three'] });
});

test('text prompts preserve edits through updates and retry only after explicit confirmation', () => {
  const { api, get, actions, type } = fixture({ value: 'default' });
  api.open('question');
  type('filter', '台灣');
  api.update();
  get('confirm').click();
  api.notice('conflict', 'error');
  type('filter', 'Fold');
  get('confirm').click();
  expect(actions.map(([, a]) => a.answer)).toEqual([{ kind: 'text', text: '台灣' }, { kind: 'text', text: 'Fold' }]);
});

test('dismissal refuses the call, whereas remote settlement sends nothing', () => {
  const local = fixture({}), remote = fixture({});
  for (const f of [local, remote]) f.api.open('question');
  remote.model.state.questions = [];
  remote.api.update();
  local.get('dismiss').click();
  expect(local.actions).toEqual([['h1', { op: 'answer', call: 'q1', answer: { kind: 'refused' } }]]);
  expect(remote.actions).toEqual([]);
});

test('Peek Go reveals the preview pane and authoritative clearing does not send a second dismissal', () => {
  const { api, get, model, button, actions } = fixture();
  model.state.peek = remote;
  api.open('peek', remote);
  expect(get('preview').hidden).toBe(false);
  button('go').click();
  model.state.peek = null;
  api.update();
  expect(actions).toEqual([['h1', { op: 'reveal', pane: 'p2' }]]);
  expect(get('preview').hidden).toBe(true);
});

test('Find ignores preedit, sends the whole query, steps older then newer and closes on departure', () => {
  const { api, requests, get, type, model } = fixture();
  api.open('find', target);
  type('needle', 'ㄊ', true);
  type('needle', '台');
  model.frames.set('["home","p1"]', { screen: { found: [2, 7] } });
  api.update();
  expect(get('count').textContent).toMatch(/2\D+7/);
  for (const shiftKey of [false, true]) get('needle').fire('keydown', { key: 'Enter', shiftKey });
  model.target = remote;
  api.update();
  api.close();
  expect(requests).toEqual([{ op: 'find', text: '台' }, { op: 'step', older: true },
    { op: 'step', older: false }, { op: 'find', text: '' }].map(r => [target, r]));
});

test('picker binds its original target, marks admission queued and stops at the first rejected file', async () => {
  const { api, get, uploads, model } = fixture();
  api.open('upload', remote);
  model.target = { host: 'home', pane: 'replacement' };
  const batch = ['note', 'bad', 'remaining'].map(n => new File(['body'], n));
  get('files').files = batch;
  get('files').fire('change');
  expect(uploads).toEqual([[remote, batch[0]]]);
  await new Promise(resolve => setImmediate(resolve));
  expect(uploads.map(([t, f]) => [t, f.name])).toEqual([[remote, 'note'], [remote, 'bad']]);
  const [queued, failed] = get('transfers').children;
  expect(queued.textContent).toMatch(/note.*Queued.*upload.txt/);
  expect(failed.dataset.level).toBe('error');
  expect(failed.textContent).toMatch(/1 remaining/);
});

test('a background program cannot offer a copy; the active one selects a read-only fallback', () => {
  const { api, get } = fixture();
  api.copied({ ...remote, source: 'program', text: 'remote' });
  expect(get('copy-text').selected).toBeUndefined();
  api.copied({ ...target, source: 'program', text: '<script>' });
  expect(get('copy-text').selected).toBe('<script>');
});
