import { expect, onTestFinished, test } from 'bun:test';
import { resolveLayout, watchLayout } from '../src/posture.js';

const rect = (x, y, w, h) => ({ x, y, w, h });
const sample = (width, height, options = {}) => ({
  width, height, visual: rect(0, 0, width, height), insets: [0, 0, 0, 0], segments: [],
  axis: null, folded: false, fine: false, hover: false, override: null, keyboard: false, ...options,
});
const inner = options => resolveLayout(sample(842, 873, options));

test('cover and desktop use the whole safe single panel with different pointer affordances', () => {
  const cover = resolveLayout(sample(412, 892, { insets: [24, 0, 16, 0] }));
  const desktop = resolveLayout(sample(1440, 900, { fine: true, hover: true }));
  expect(cover).toEqual({ posture: 'cover', panels: [rect(0, 24, 412, 852)], hinge: null, keyboard: false });
  expect(desktop).toEqual({ posture: 'desktop', panels: [rect(0, 0, 1440, 900)], hinge: null, keyboard: false });
  expect(resolveLayout(sample(1440, 900, { fine: true })).posture).toBe('cover');
});

test('side by side segments sort left to right and expand a narrow measured crease to twelve pixels', () => {
  const layout = inner({ folded: true, segments: [rect(423, 0, 419, 873), rect(0, 0, 419, 873)] });
  expect(layout).toEqual({ posture: 'unfolded', keyboard: false, hinge: rect(415, 0, 12, 873),
    panels: [rect(0, 0, 415, 873), rect(427, 0, 415, 873)] });
});

test('tabletop never narrows an asymmetric hardware hinge, even with the IME obscuring the deck', () => {
  const layout = inner({ segments: [rect(0, 422, 842, 451), rect(0, 0, 842, 398)],
    visual: rect(0, 0, 842, 475), keyboard: true });
  expect(layout).toEqual({ posture: 'tabletop', keyboard: true, hinge: rect(0, 398, 842, 24),
    panels: [rect(0, 0, 842, 398), rect(0, 422, 842, 53)] });
});

test('a square defaults to unfolded, but folding or a vertical media axis reserves the deck gutter', () => {
  expect(inner({}).posture).toBe('unfolded');
  for (const options of [{ folded: true }, { axis: 'y' }, { override: 'tabletop' }]) {
    expect(inner(options)).toEqual({ posture: 'tabletop', keyboard: false, hinge: rect(0, 430, 842, 12),
      panels: [rect(0, 0, 842, 430), rect(0, 442, 842, 431)] });
  }
});

test('incompatible forced layouts stay inside a single physical segment', () => {
  expect(inner({ axis: 'x', override: 'desktop' }).panels).toEqual([rect(427, 0, 415, 873)]);
  const result = inner({ axis: 'x', override: 'tabletop' });
  expect(result.panels).toEqual([rect(427, 0, 415, 430), rect(427, 442, 415, 431)]);
});

function observe(query, preference) {
  const visualViewport = Object.assign(new EventTarget(), { width: 842, height: 873, offsetLeft: 0, offsetTop: 0, scale: 1 });
  const window = Object.assign(new EventTarget(), { innerWidth: 842, innerHeight: 873, visualViewport, devicePixelRatio: 2 });
  const createElement = () => ({ style: {}, children: [], append(n) { this.children.push(n); }, remove() {} });
  const document = { createElement, body: createElement(), activeElement: null };
  let scheduled;
  const hosted = {
    window, document, screen: {}, navigator: {}, location: { search: query },
    localStorage: { getItem: key => key === 'rexy.v1.posture' ? preference : null },
    matchMedia: () => Object.assign(new EventTarget(), { matches: false }),
    getComputedStyle: () => ({ paddingTop: '0', paddingRight: '0', paddingBottom: '0', paddingLeft: '0' }),
    requestAnimationFrame: callback => { scheduled = callback; return 1; },
    cancelAnimationFrame: () => { scheduled = null; },
  };
  const previous = Object.fromEntries(Object.keys(hosted).map(k => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
  let stop;
  onTestFinished(() => {
    stop?.();
    for (const [k, desc] of Object.entries(previous)) {
      if (desc) Object.defineProperty(globalThis, k, desc);
      else delete globalThis[k];
    }
  });
  for (const [k, value] of Object.entries(hosted)) Object.defineProperty(globalThis, k, { value, configurable: true });
  const reports = [];
  stop = watchLayout(data => reports.push(resolveLayout(data)));
  function keyboard(height) {
    document.activeElement = { matches: () => true };
    window.innerHeight = visualViewport.height = height;
    for (const el of [window, visualViewport]) el.dispatchEvent(new Event('resize'));
    scheduled();
  }
  return { reports, keyboard };
}

for (const [query, saved, expected] of [
  ['?posture=cover&theme=light', 'desktop', 'cover'],
  ['?posture=cover&posture=desktop', 'tabletop', 'tabletop'],
  ['?posture=bad', 'desktop', 'desktop'],
  ['', 'invalid', 'unfolded'],
]) test(`URL ${query} and stored choice ${saved} resolve to ${expected}`, () => {
  expect(observe(query, saved).reports[0].posture).toBe(expected);
});

test('visualViewport and window resize coalesce; keyboard compression clips both panels without a fold', () => {
  const { keyboard, reports } = observe('', null);
  keyboard(410);
  keyboard(873);
  expect(reports).toHaveLength(3);
  expect(reports[1]).toMatchObject({ posture: 'unfolded', keyboard: true,
    panels: [rect(0, 0, 415, 410), rect(427, 0, 415, 410)] });
  expect(reports[2]).toEqual(reports[0]);
});
