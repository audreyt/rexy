export { watchLayout, resolveLayout, applyTheme };

const postures = ['cover', 'unfolded', 'tabletop', 'desktop'];
const splitAxis = { unfolded: 'x', tabletop: 'y' };
const rect = (x, y, w, h) => ({ x, y, w, h });
const clamp = (n, lo, hi) => Math.max(lo, Math.min(hi, n));

function intersect(a, b) {
  const x = clamp(b.x, a.x, a.x + a.w), y = clamp(b.y, a.y, a.y + a.h);
  return rect(x, y, Math.max(0, Math.min(a.x + a.w, b.x + b.w) - x),
    Math.max(0, Math.min(a.y + a.h, b.y + b.h) - y));
}

function measured({ segments, width, height }) {
  if (segments.length !== 2 || !segments.every(({ x, y, w, h }) =>
    [x, y, w, h].every(Number.isFinite) && x >= 0 && y >= 0 && w > 0 && h > 0 &&
    x + w <= width && y + h <= height)) return null;
  for (const [axis, size] of [['x', 'w'], ['y', 'h']]) {
    const [a, b] = [...segments].sort((l, r) => l[axis] - r[axis]);
    if (a[axis] + a[size] <= b[axis]) return { axis, a, b };
  }
  return null;
}

function split(bounds, axis, pair) {
  const horizontal = axis === 'x', size = horizontal ? 'w' : 'h';
  const start = bounds[axis], end = start + bounds[size];
  const before = pair ? pair.a[axis] + pair.a[size] : (start + end) / 2;
  const after = pair ? pair.b[axis] : before;
  const center = (before + after) / 2;
  const lo = Math.max(start, Math.floor(Math.min(before, center - 6)));
  const hi = Math.min(end, pair ? Math.ceil(Math.max(after, center + 6)) : lo + 12);
  const slice = (from, to) => horizontal
    ? rect(from, bounds.y, to - from, bounds.h)
    : rect(bounds.x, from, bounds.w, to - from);
  const a = slice(start, lo), b = slice(hi, end);
  return { hinge: slice(lo, hi), panels: pair ? [intersect(a, pair.a), intersect(b, pair.b)] : [a, b] };
}

function resolveLayout(sample) {
  const { width, height, visual, insets, folded, fine, hover, override, keyboard } = sample;
  const [top, right, bottom, left] = insets;
  const safe = rect(left, top, Math.max(0, width - left - right), Math.max(0, height - top - bottom));
  const pair = measured(sample), axis = pair?.axis ?? sample.axis, ratio = width / height;
  const posture = postures.includes(override) ? override
    : axis === 'x' ? 'unfolded' : axis === 'y' || folded ? 'tabletop'
    : fine && hover && width >= 1100 && ratio >= 1.2 ? 'desktop'
    : Math.min(width, height) >= 600 && ratio >= .75 && ratio <= 1.34 ? 'unfolded' : 'cover';
  const wanted = splitAxis[posture];
  const full = rect(0, 0, width, height);
  let { panels, hinge } = axis ? split(full, axis, pair) : { panels: [full], hinge: null };
  if (axis && axis !== wanted) {
    const [a, b] = panels.map(panel => intersect(panel, safe));
    const delta = a.w * a.h - b.w * b.h;
    panels = [delta > 0 || (delta === 0 && axis === 'y') ? a : b];
  }
  if (wanted && wanted !== axis) {
    const synthetic = split(panels[0], wanted, null);
    panels = synthetic.panels;
    hinge ??= synthetic.hinge;
  }
  const visible = intersect(safe, visual);
  return { posture, panels: panels.map(panel => intersect(panel, visible)), hinge, keyboard };
}

function preference() {
  const pins = new URLSearchParams(location.search).getAll('posture');
  if (pins.length === 1 && postures.includes(pins[0])) return pins[0];
  try {
    const saved = localStorage.getItem('rexy.v1.posture');
    return postures.includes(saved) ? saved : null;
  } catch (error) {
    if (error.name !== 'SecurityError') throw error;
    return null;
  }
}

// Keep the preview entirely local. A handle reports one normalized change
// to its owner on release, never for intermediate mouse positions.
function beginDrag(event) {
  const handle = event.target.closest('.divider, .pane[data-float] > :is(button, .grip)');
  if (!handle || event.button !== 0) return;
  const divider = handle.classList.contains('divider');
  const node = divider ? handle : handle.parentElement;
  const region = node.parentElement.getBoundingClientRect();
  const [x, y, width, height] = JSON.parse(node.dataset.bounds);
  const resize = handle.classList.contains('grip');
  const vertical = handle.dataset.axis === 'x';
  const gesture = new AbortController(), options = { signal: gesture.signal };
  handle.setPointerCapture(event.pointerId);
  let detail;
  function move(e) {
    if (e.pointerId !== event.pointerId) return;
    const dx = (e.clientX - event.clientX) / region.width;
    const dy = (e.clientY - event.clientY) / region.height;
    if (divider) {
      const ratio = clamp(vertical ? ((e.clientX - region.x) / region.width - x) / width
        : ((e.clientY - region.y) / region.height - y) / height, .05, .95);
      detail = { ratio };
      node.style.translate = vertical ? `${dx * region.width}px 0` : `0 ${dy * region.height}px`;
    } else if (resize) {
      const w = clamp(width + dx, .05, 1 - x), h = clamp(height + dy, .05, 1 - y);
      detail = { bounds: [x, y, w, h] };
      node.style.scale = `${w / width} ${h / height}`;
    } else {
      const left = clamp(x + dx, 0, 1 - width), top = clamp(y + dy, 0, 1 - height);
      detail = { bounds: [left, top, width, height] };
      node.style.translate = `${(left - x) * region.width}px ${(top - y) * region.height}px`;
    }
  }
  function finish(e) {
    gesture.abort();
    node.style.translate = node.style.scale = '';
    if (detail && e.type === 'pointerup') node.dispatchEvent(new CustomEvent('change', { detail }));
  }
  handle.addEventListener('pointermove', move, options);
  for (const type of ['pointerup', 'lostpointercapture', 'pointercancel']) handle.addEventListener(type, finish, options);
}

function watchLayout(report) {
  const controller = new AbortController(), { signal } = controller;
  const media = ['horizontal-viewport-segments: 2', 'vertical-viewport-segments: 2',
    'device-posture: folded', 'pointer: fine', 'hover: hover'].map(q => matchMedia(`(${q})`));
  const [wide, stacked, folded, fine, hover] = media;
  const probe = document.createElement('div');
  probe.style.cssText = 'position:fixed;visibility:hidden;pointer-events:none;inset:0';
  for (const indexes of ['0 0', '1 0', '0 1']) {
    const node = document.createElement('div');
    node.style.position = 'absolute';
    for (const key of ['left', 'top', 'width', 'height']) {
      node.style[key] = `env(viewport-segment-${key} ${indexes}, 0px)`;
    }
    probe.append(node);
  }
  probe.style.padding = ['top', 'right', 'bottom', 'left'].map(k => `env(safe-area-inset-${k}, 0px)`).join(' ');
  document.body.append(probe);
  let raf, previous, topology, resolution;
  const box = r => rect(r.x, r.y, r.width, r.height);
  function sample() {
    raf = 0;
    const width = window.innerWidth, current = window.innerHeight;
    const vv = window.visualViewport, device = navigator.devicePosture;
    const visual = vv ? rect(vv.offsetLeft, vv.offsetTop, vv.width, vv.height) : rect(0, 0, width, current);
    const axis = wide.matches ? 'x' : stacked.matches ? 'y' : null;
    const native = Array.from(window.viewport?.segments ?? [], box);
    const isFolded = device?.type === 'folded' || folded.matches;
    const shape = [width, screen.orientation?.angle, axis, isFolded, native.length, native[1]?.x, native[1]?.y].join();
    const baseline = topology === shape ? previous : current;
    const editing = document.activeElement?.matches('input, textarea, [contenteditable]');
    const keyboard = Boolean(editing && baseline - visual.h > 120 && (vv?.scale ?? 1) === 1);
    const height = keyboard ? baseline : current;
    topology = shape;
    previous = height;
    const style = getComputedStyle(probe);
    const insets = ['Top', 'Right', 'Bottom', 'Left'].map(side => parseFloat(style[`padding${side}`]));
    const segments = measured({ segments: native, width, height }) ? native :
      axis ? [0, axis === 'x' ? 1 : 2].map(i => box(probe.children[i].getBoundingClientRect())) : [];
    report({ width, height, visual, insets, segments, axis: measured({ segments, width, height })?.axis ?? axis,
      folded: isFolded, fine: fine.matches, hover: hover.matches, override: preference(), keyboard });
    resolution?.removeEventListener('change', schedule);
    resolution = matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
    resolution.addEventListener('change', schedule, { signal });
  }
  function schedule() { raf ||= requestAnimationFrame(sample); }
  for (const source of [...media, navigator.devicePosture, screen.orientation]) {
    source?.addEventListener('change', schedule, { signal });
  }
  for (const event of ['resize', 'orientationchange', 'popstate', 'focusin', 'focusout']) {
    window.addEventListener(event, schedule, { signal });
  }
  for (const event of ['resize', 'scroll']) window.visualViewport?.addEventListener(event, schedule, { signal });
  window.addEventListener('pointerdown', beginDrag, { signal });
  sample();
  return () => {
    controller.abort();
    cancelAnimationFrame(raf);
    probe.remove();
  };
}

const applied = new WeakMap();

function applyTheme(root, name, theme, screen) {
  const signature = JSON.stringify([name, screen ? [screen.bg, screen.ansi] : theme]);
  if (applied.get(root) === signature) return;
  applied.set(root, signature);
  root.dataset.theme = name;
  root.style.colorScheme = name === 'light' ? 'light' : 'dark';
  const roles = ['failed', 'done', 'waiting', 'accent'];
  for (const role of ['view', 'card', 'popover', ...roles]) root.style.removeProperty(`--${role}`);
  const rgb = n => [n >> 16, (n >> 8) & 255, n & 255];
  const hex = channels => '#' + channels.map(c => c.toString(16).padStart(2, '0')).join('');
  const luma = ([r, g, b]) => (299 * r + 587 * g + 114 * b) / 1000;
  const rel = ch => {
    const [r, g, b] = ch.map(v => (v /= 255) < .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4);
    return .2126 * r + .7152 * g + .0722 * b + .05;
  };
  const parse = color => parseInt(color?.slice(1), 16);
  const bg = screen?.bg ?? parse(theme?.background);
  if (name === 'dark' && Number.isFinite(bg)) {
    const ground = rgb(bg), light = luma(ground);
    const lift = amount => ground.map(c => c + Math.floor((255 - c) * amount / 1000));
    if (light < 64) {
      root.style.setProperty('--card', hex(ground));
      root.style.setProperty('--view', hex(lift(55)));
      root.style.setProperty('--popover', hex(lift(115)));
    }
    const surface = rel(light < 64 ? lift(125) : [52, 52, 56]);
    const palette = Object.fromEntries((theme?.palette ?? []).map(pair => pair.split('=')));
    roles.forEach((role, i) => {
      const n = screen?.ansi[i] ?? parse(palette[i + 1]);
      if (!Number.isFinite(n) || luma(rgb(n)) - light < 80) return;
      let col = rgb(n);
      for (let t = 1; t <= 10 && rel(col) / surface < 5; t++) col = rgb(n).map(c => Math.round(c + (255 - c) * t / 10));
      root.style.setProperty(`--${role}`, hex(col));
    });
  }
  const meta = root.ownerDocument?.querySelector('meta[name="theme-color"]');
  if (meta) meta.content = getComputedStyle(root).getPropertyValue('--view').trim();
}
