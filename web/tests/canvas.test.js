import { expect, onTestFinished, test } from 'bun:test';
import { measureGrid, paintRow, paintCursor } from '../src/box-drawing.js';
import { mountTerminal } from '../src/terminal-canvas.js';

const target = { host: 'home', pane: 'p1' };
const grid = { cw: 10, ch: 20, font: 15, dpr: 1, baseline: 15, scale: 1, x: 0, y: 0 };
const span = (text, x = 0, flags = 1024) => [x, 1, 0xeeeeee, 0, flags, null, text];
const frame = spans => ({
  cols: 8, rows: 1, fg: 0xeeeeee, bg: 0, ansi: [0, 0, 0, 0], selected: [], pictures: [],
  history: 0, scrollOffset: 0, lines: [[false, spans, []]], cursor: null,
});
function recorder() {
  const calls = [], stack = [];
  let x = 0, y = 0;
  const g = {
    calls, globalAlpha: 1, measureText: () => ({ width: 9.6, actualBoundingBoxAscent: 13, actualBoundingBoxDescent: 3 }),
    save() { stack.push([x, y, g.fillStyle, g.globalAlpha, g.font]); },
    restore() { [x, y, g.fillStyle, g.globalAlpha, g.font] = stack.pop(); },
    translate(dx, dy) { x += dx; y += dy; },
    fillRect(a, b, w, h) { calls.push(['fill', x + a, y + b, w, h, g.fillStyle, g.globalAlpha]); },
    fillText(s, a, b) { calls.push(['text', s, x + a, y + b, g.fillStyle, g.globalAlpha, g.font]); },
    drawImage(image, ...args) { calls.push(['image', image.id, ...args]); },
  };
  for (const op of ['beginPath', 'clip', 'rect', 'moveTo', 'lineTo', 'arcTo', 'stroke', 'strokeRect', 'setTransform'])
    g[op] = (...args) => calls.push([op, ...args]);
  return g;
}

test('grid uses backing pixels once and clamps even an occluded viewport', () => {
  const g = recorder();
  expect(measureGrid(g, 809, 968, 15, 2)).toEqual({ ...grid, dpr: 2, cols: 80, rows: 24, ch: 40, baseline: 25 });
  expect(g.font).toContain('30px');
  expect(measureGrid(g, 0, 0, 15, 1)).toMatchObject({ cols: 2, rows: 1 });
  expect(measureGrid(g, 1e6, 1e6, 15, 1)).toMatchObject({ cols: 1000, rows: 1000 });
});

test('lines meet at shared edges and the top and right half-blocks have the correct orientation', () => {
  const g = recorder();
  paintRow(g, grid, frame(['─', '━', '▀', '▐', '⢁'].map((s, x) => span(s, x))), 0, 'dark', true);
  expect(g.calls.filter(c => c[0] === 'fill').slice(1).map(c => c.slice(1, 5))).toEqual([
    [0, 10, 5, 1], [5, 10, 5, 1], [10, 9, 5, 2], [15, 9, 5, 2],
    [20, 0, 10, 10], [35, 0, 5, 20], [41, 1, 3, 3], [46, 16, 3, 3],
  ]);
  expect(g.calls.some(c => c[0] === 'text')).toBe(false);
});

test('effective inverse, faint italic bold, curly underline, strike and hidden ink survive shaping', () => {
  const g = recorder(), flags = 1 | 2 | 4 | 8 | 16 | (3 << 7);
  paintRow(g, grid, frame([[0, 1, 0, 0xeeeeee, flags, 0x123456, 'a'], span('x', 1, 32),
    span('b', 2, 64), [3, 2, 0xeeeeee, 0, 1024, null, '👨‍👩‍👧‍👦']]), 0, 'dark', false);
  expect(g.calls.filter(c => c[0] === 'text')).toEqual([
    ['text', 'a', 0, 15, '#000000', .65, expect.stringContaining('italic 700')],
    ['text', '👨‍👩‍👧‍👦', 30, 15, '#eeeeee', 1, expect.any(String)],
  ]);
  expect(g.calls.filter(c => c[0] === 'lineTo')).toHaveLength(8);
  expect(g.strokeStyle).toBe('#123456');
  expect(g.calls.filter(c => c[0] === 'fill').slice(-2).map(c => c[2])).toEqual([10, 1]);
});

for (const [shape, expected] of [
  ['bar', ['fill', 0, 0, 2, 20]], ['underline', ['fill', 0, 18, 10, 2]],
  ['hollow', ['strokeRect', .5, .5, 9, 19]], ['block', ['fill', 0, 0, 10, 20]],
]) test(`cursor ${shape} respects blink and loses focus to an inset hollow cursor`, () => {
  const g = recorder(), screen = frame([span('a')]);
  screen.cursor = { x: 0, y: 0, shape, blink: true, color: 0xff0000 };
  paintCursor(g, grid, screen, 'dark', true, false);
  expect(g.calls).toEqual([]);
  paintCursor(g, grid, screen, 'dark', true, true);
  expect(g.calls[0].slice(0, 5)).toEqual(expected);
  if (shape === 'block') expect(g.calls.at(-1).slice(0, 5)).toEqual(['text', 'a', 0, 15, '#000000']);
  paintCursor(g, grid, screen, 'dark', false, false);
  expect(g.calls.at(-1)).toEqual(['strokeRect', .5, .5, 9, 19]);
});

function mount(screen, role = 'main') {
  const g = recorder(), canvas = new EventTarget(), doc = new EventTarget(), view = new EventTarget();
  const callbacks = new Map(), requests = [], sizes = [], pictures = [], closed = [];
  const fonts = Object.assign(new EventTarget(), { load: async () => [], ready: Promise.resolve() });
  let serial = 0;
  Object.assign(view, {
    devicePixelRatio: 2,
    requestAnimationFrame(fn) { callbacks.set(++serial, fn); return serial; },
    cancelAnimationFrame: key => callbacks.delete(key),
    ResizeObserver: class { observe() {} disconnect() {} },
    ImageData: class { constructor(bytes) { this.id = bytes[0]; } },
    createImageBitmap: async ({ id }) => ({ id, close: () => closed.push(id) }),
  });
  Object.assign(doc, { defaultView: view, fonts, hasFocus: () => true });
  Object.assign(canvas, { ownerDocument: doc, dataset: {}, style: {}, getContext: () => g, hasAttribute: () => true,
    getBoundingClientRect: () => ({ left: 5, top: 10, width: 100, height: 60 }), setPointerCapture() {} });
  const model = { frames: new Map([['["home","p1"]', { screen }]]), target, state: { sizeOwner: 1 },
    peer: 1, phase: 'live', prefs: { theme: 'dark', font: 15 } };
  const api = mountTerminal(canvas, {
    read: () => model, request: (t, r) => requests.push(r), resize: (t, size) => !!sizes.push(size), focusIME() {},
    async picture(t, id) {
      pictures.push([t, id]);
      const rgba = new Uint8ClampedArray(32);
      rgba[0] = Number(id);
      return { width: 4, height: 2, rgba };
    },
  }, target, role);
  onTestFinished(api.destroy);
  const tick = () => {
    const batch = [...callbacks.values()];
    callbacks.clear();
    for (const fn of batch) fn(100);
  };
  const pointer = (type, clientX, clientY) => canvas.dispatchEvent(Object.assign(new Event(type),
    { pointerId: 1, pointerType: 'mouse', clientX, clientY, button: 0, shiftKey: false, ctrlKey: true, altKey: true }));
  return { api, g, sizes, callbacks, tick, pointer, pictures, requests, closed, model };
}

test('frames coalesce and only the owner resizes once after two settled frames', async () => {
  const { api, g, tick, callbacks, sizes } = mount(frame([span('x')]));
  await new Promise(queueMicrotask);
  await new Promise(resolve => setImmediate(resolve));
  api.update();
  api.update();
  expect(callbacks.size).toBe(1);
  tick();
  expect(sizes).toEqual([]);
  tick();
  expect(sizes).toEqual([{ cols: 20, rows: 3, cellWidth: 10, cellHeight: 40 }]);
  expect(g.calls.filter(c => c[0] === 'text')).toHaveLength(1);
  expect(callbacks.size).toBe(0);
});

test('the owner scales a pane another client keeps wider than the canvas instead of clipping it', async () => {
  const { api, g, tick, sizes } = mount({ ...frame([span('x')]), cols: 40, rows: 3 });
  await new Promise(resolve => setImmediate(resolve));
  api.update();
  tick();
  tick();
  expect(sizes).toEqual([{ cols: 20, rows: 3, cellWidth: 10, cellHeight: 40 }]);
  expect(g.calls.findLast(c => c[0] === 'setTransform')[1]).toBe(.5);
});

test('Peek maps letterboxed fractional drag coordinates back into the original screen without a resize', async () => {
  const { api, sizes, tick, pointer, requests } = mount(frame([]), 'peek');
  await new Promise(resolve => setImmediate(resolve));
  api.update();
  tick();
  pointer('pointerdown', 42.5, 40);
  pointer('pointermove', 47, 42);
  pointer('pointermove', 55, 45);
  tick();
  pointer('pointerup', 55, 45);
  expect(requests).toEqual([{ op: 'press', at: [1.5, .5], extend: false },
    { op: 'drag', at: [4, .75], block: true }, { op: 'release' }]);
  expect(sizes).toEqual([]);
});

test('Peek anchors tall sparse screens to keep active top rows visible instead of blank bottom rows', async () => {
  const lines = Array.from({ length: 36 }, (_, i) => [false, i < 3 ? [span(`row${i}`)] : [], []]);
  const screen = { ...frame([]), cols: 40, rows: 36, lines, cursor: { x: 4, y: 2, shape: 'block', blink: false, color: 0xffffff } };
  const { api, g, tick } = mount(screen, 'peek');
  await new Promise(resolve => setImmediate(resolve));
  api.update();
  tick();
  const transform = g.calls.findLast(c => c[0] === 'setTransform');
  expect(transform[6]).toBe(0);
  expect(g.calls.filter(c => c[0] === 'text').length).toBeGreaterThan(0);
});

test('Kitty UV cropping, selection, ink, overlays and cursor compose in order and bitmaps close on eviction', async () => {
  const screen = frame([[0, 1, 0xeeeeee, 0x445566, 0, null, 'A']]);
  screen.pictures = ['1', '2'].map(id => ({ id, under: id === '1', size: [4, 2], at: [1, 0, 2, 1], part: [.25, 0, .75, 1] }));
  screen.selected = [[0, 1]];
  screen.cursor = { shape: 'bar', x: 1, y: 0, color: 0xabcdef };
  const { api, g, tick, pictures, closed, model } = mount(screen);
  api.update();
  tick();
  g.calls.length = 0;
  await new Promise(resolve => setImmediate(resolve));
  tick();
  expect(pictures).toEqual([[target, '1'], [target, '2']]);
  const order = g.calls.filter(c => ['image', 'text', 'fill'].includes(c[0]));
  expect(order.map(c => c[0] === 'fill' ? c[5] : c[1])).toEqual(['#000000', 1, '#445566', '#5b9cf566', 'A', 2, '#abcdef']);
  expect(order[1].slice(2)).toEqual([1, 0, 2, 2, 10, 0, 20, 40]);
  model.frames.clear();
  api.update();
  tick();
  expect(closed).toEqual([1, 2]);
});
