import { measureGrid, paintRow, paintCursor } from './box-drawing.js';
export { mountTerminal };

const { min, max, round, floor, abs, trunc } = Math;
const clamp = (x, lo, hi) => max(lo, min(hi, x));
const idOf = t => JSON.stringify([t?.host, t?.pane]);

function mountTerminal(canvas, ctx, target, role) {
  const g = canvas.getContext('2d'), doc = canvas.ownerDocument, win = doc.defaultView;
  const life = new AbortController(), { signal } = life, id = idOf(target), peek = role === 'peek';
  const on = (node, name, fn) => node.addEventListener(name, fn, { signal, passive: false });
  const ask = request => ctx.request(target, request), send = input => ctx.input(target, input);
  const images = new Map(), pointers = new Map();
  let screen, grid, raf, timer, ready = false, settled, sent, origin = 0, position;
  let gesture, hold, drag, zoom, pending = 0, speed = 0, last, mode, lastWheel = [0, 0];
  const update = () => { if (!raf && !signal.aborted && !doc.hidden) raf = win.requestAnimationFrame(draw); };
  const observer = new win.ResizeObserver(update), invalidate = () => { if (grid) grid.stamp = null; update(); };
  observer.observe(canvas);
  canvas.tabIndex = 0;
  on(canvas, 'focus', invalidate);
  on(canvas, 'blur', () => canvas.removeAttribute('aria-description'));
  Object.assign(canvas.dataset, target);
  if (!canvas.hasAttribute('aria-label')) canvas.setAttribute('aria-label', `${target.host} / ${target.pane}`);
  const faces = ['400', '700', 'italic 400', 'italic 700'].map(f => doc.fonts.load(`${f} 15px "JetBrains Mono"`));
  Promise.all(faces).then(() => doc.fonts.ready)
    .catch(() => ctx.notice('Using fallback terminal font', 'warning'))
    .then(() => { ready = true; invalidate(); });
  on(doc.fonts, 'loadingdone', invalidate);
  for (const name of ['resize', 'focus']) on(win, name, update);
  on(doc, 'visibilitychange', () => {
    if (!doc.hidden && role === 'main') ctx.subscribe(['desktop', 'unfolded'].includes(ctx.read().layout.posture) ? 'tab' : 'active', false);
    invalidate();
  });

  function syncImages(placements) {
    const needed = new Set(placements.map(p => p.id));
    for (const [key, item] of images) if (!needed.has(key) || item.missing && item.missing !== screen) {
      item.load.abort();
      item.bitmap?.close();
      images.delete(key);
    }
    let bytes = [...images.values()].reduce((sum, item) => sum + item.bytes, 0);
    let loading = [...images.values()].filter(item => !item.done).length;
    for (const { id: key, size: [w, h] } of placements) {
      if (images.has(key) || loading >= 4) continue;
      const item = { load: new AbortController(), bytes: w * h * 4 };
      images.set(key, item);
      if (bytes + item.bytes > 67108864) {
        Object.assign(item, { done: true, bytes: 0 });
        ctx.notice('Terminal image exceeds the 64 MiB cache', 'warning');
        continue;
      }
      bytes += item.bytes;
      loading++;
      ctx.picture(target, key, item.load.signal).then(async ({ width, height, rgba }) => {
        if (w !== width || h !== height || rgba.byteLength !== item.bytes) throw new RangeError('Invalid image dimensions');
        const bitmap = await win.createImageBitmap(new win.ImageData(rgba, width, height));
        if (item.load.signal.aborted) bitmap.close();
        else item.bitmap = bitmap;
      }).catch(error => {
        if (error.status === 404) item.missing = screen;
        else if (!item.load.signal.aborted) ctx.notice(error.message, 'error');
      }).finally(() => { item.done = true; update(); });
    }
  }
  function draw(now) {
    raf = null;
    clearTimeout(timer);
    const { frames, prefs: { theme, font: configured }, state, peer, target: current, preedit, busy, phase } = ctx.read();
    const rect = canvas.getBoundingClientRect(), dpr = win.devicePixelRatio;
    const width = round(rect.width * dpr), height = round(rect.height * dpr);
    const owner = !peek && peer && peer === state?.sizeOwner && phase === 'live', font = zoom?.font ?? configured;
    const focused = !busy && doc.hasFocus() && idOf(current) === id;
    if (gesture && (!frames.get(id)?.screen || gesture.target !== idOf(current))) cancel();
    screen = frames.get(id)?.screen;
    syncImages(screen?.pictures ?? []);
    const tail = !owner && screen ? max(screen.cursor?.y ?? 0, screen.lines.findLastIndex(l => l[1].length > 0)) + 1 : 0;
    const stamp = JSON.stringify([width, height, dpr, font, theme, owner, screen?.cols, screen?.rows, screen?.bg, screen?.fg, screen?.ansi, tail]);
    if (stamp !== grid?.stamp) {
      Object.assign(canvas, { width, height });
      grid = { ...measureGrid(g, width, height, font, dpr), stamp, damage: [] };
      if (!owner) sent = null;
      // The owner asks for its size, but a pane another client keeps larger is shrunk to fit, not clipped.
      if (screen && (!owner || screen.cols > grid.cols || screen.rows > grid.rows)) {
        const w = grid.cw * screen.cols, h = grid.ch * screen.rows;
        grid.scale = max(peek ? .6 : 0, min(1, width / w, height / h));
        grid.x = max(0, round((width - grid.scale * w) / 2));
        grid.y = height >= grid.scale * h ? round((height - grid.scale * h) / 2) : min(0, round(height - grid.scale * grid.ch * tail));
      }
    }
    const { cw, ch, cols, rows: count, scale, x, y, damage } = grid;
    if (owner && ready && !zoom && width >= 2 * cw && height >= ch) {
      const tuple = [peer, cols, count, cw, ch].join();
      if (tuple !== settled) { settled = tuple; update(); }
      else if (sent !== tuple && ctx.resize(target, { cols, rows: count, cellWidth: cw, cellHeight: ch })) sent = tuple;
    } else settled = null;
    if (!screen || !width || !height) return;
    const { pictures, cursor, history, scrollOffset, mouseTracking, alternateScreen, alternateScroll } = screen;
    const next = [mouseTracking, alternateScreen, alternateScroll, idOf(current)].join();
    if (mode !== next) { speed = pending = 0; mode = next; }
    if (drag) { ask(drag); drag = null; }
    if (speed) {
      pending += speed * (now - last) * dpr / (ch * scale);
      speed *= Math.exp((last - now) / 240);
      if (abs(speed) < .02 || (speed > 0 ? !scrollOffset : scrollOffset >= history)) speed = 0;
      last = now;
      if (speed) update();
    }
    const step = mouseTracking || alternateScreen ? 3 : 1, lines = trunc(pending / step);
    pending -= lines * step;
    if (lines && step === 1) ask({ op: 'scroll', to: { kind: 'lines', count: lines } });
    else for (let i = 0; i < abs(lines); i++) {
      if (mouseTracking) send({ kind: 'wheel', ...cell(lastWheel), lines: Math.sign(lines) });
      else if (alternateScroll) for (const pressed of [true, false]) send({ kind: 'key', key: '', modifiers: 0,
        code: lines < 0 ? 'arrow_up' : 'arrow_down', served: null, pressed, repeat: false });
    }
    const at = [cursor?.x, cursor?.y, focused].join();
    if (position !== at) { position = at; origin = now; }
    const lit = floor((now - origin) / 600) % 2 === 0, dirty = [];
    let blinking = focused && cursor?.blink;
    const layers = pictures.map(p => [p, !!images.get(p.id)?.bitmap]);
    screen.lines.forEach((line, i) => {
      const blink = line[1].some(span => span[4] & 64);
      const caret = cursor?.y === i ? [cursor, focused, screen.caret, focused && preedit, cursor.blink && lit] : null;
      const overlaps = layers.filter(([{ at: [, top, , h] }]) => top < i + 1 && top + h > i);
      const row = JSON.stringify([line, screen.selected[i], blink && lit, caret, overlaps, history, scrollOffset]);
      if (row !== damage[i]) dirty.push(i);
      damage[i] = row;
      blinking ||= blink;
    });
    if (blinking && !doc.hidden) timer = setTimeout(update, 600 - (now - origin) % 600);
    if (!dirty.length) return;
    const h = ch * screen.rows, thumb = min(h, max(18 * dpr, h * screen.rows / (screen.rows + history)));
    Object.assign(grid, { images, preedit, thumb });
    g.save();
    g.setTransform(scale, 0, 0, scale, x, y);
    for (const i of dirty) paintRow(g, grid, screen, i, theme, lit);
    g.beginPath();
    for (const i of dirty) g.rect(0, i * ch, cw * screen.cols, ch);
    g.clip();
    paintCursor(g, grid, screen, theme, focused, lit);
    g.restore();
  }

  const point = e => {
    const rect = canvas.getBoundingClientRect(), { cw, ch, dpr, x, y, scale } = grid;
    return [((e.clientX - rect.left) * dpr - x) / (cw * scale), ((e.clientY - rect.top) * dpr - y) / (ch * scale)];
  };
  const cell = ([x, y]) => ({ x: clamp(floor(x), 0, screen.cols - 1), y: clamp(floor(y), 0, screen.rows - 1) });
  on(canvas, 'wheel', e => {
    if (!screen) return;
    e.preventDefault();
    speed = 0;
    lastWheel = point(e);
    pending += e.deltaY * [grid.dpr / (grid.ch * grid.scale), 3, screen.rows][e.deltaMode];
    update();
  });
  const distance = ([a, b]) => Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
  const mouse = (event, e) => send({ kind: 'mouse', event, ...cell(point(e)), button: gesture.button,
    modifiers: (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0) });
  function select() {
    gesture.action = 'select';
    ask({ op: 'press', at: point(gesture.start), extend: gesture.start.shiftKey || gesture.extend });
  }
  function release(e) {
    clearTimeout(hold);
    if (drag) { ask(drag); drag = null; }
    if (gesture?.action === 'select') ask({ op: 'release' });
    if (gesture?.action === 'mouse') mouse('release', e ?? gesture.prev);
    gesture = null;
  }
  on(canvas, 'pointerdown', e => {
    if (!screen || e.button > 2) return;
    canvas.setPointerCapture(e.pointerId);
    pointers.set(e.pointerId, e);
    speed = 0;
    if (pointers.size > 1) {
      zoom = { distance: max(1, distance(pointers.values())), font: grid.font };
      return release();
    }
    const [x, y] = point(e), touch = grid.touch = e.pointerType === 'touch';
    const extend = touch && !!grid.handles?.some(([a, b]) => Math.hypot((x - a) * grid.cw, (y - b) * grid.ch) < 18 * grid.dpr);
    gesture = { start: e, prev: e, extend, target: idOf(ctx.read().target), button: ['left', 'middle', 'right'][e.button] };
    if (extend) select();
    else if (screen.history && x >= screen.cols - .5) gesture.action = 'thumb';
    else if (touch) hold = setTimeout(select, 350);
    else if (screen.mouseTracking && !e.shiftKey) { gesture.action = 'mouse'; mouse('press', e); }
    else if (!e.metaKey) select();
  });
  on(canvas, 'pointermove', e => {
    if (!pointers.has(e.pointerId) || (!zoom && !gesture)) return;
    pointers.set(e.pointerId, e);
    if (zoom) zoom.font = clamp(round(ctx.read().prefs.font * distance(pointers.values()) / zoom.distance), 9, 32);
    if (!gesture) return update();
    const { start, prev } = gesture, at = lastWheel = point(e);
    if (!gesture.action && distance([start, e]) > 8) {
      clearTimeout(hold);
      if (abs(e.clientY - start.clientY) > abs(e.clientX - start.clientX)) gesture.action = 'scroll';
      else select();
    }
    if (gesture.action === 'scroll') {
      pending += point(prev)[1] - at[1];
      gesture.velocity = clamp((prev.clientY - e.clientY) / max(1, e.timeStamp - prev.timeStamp), -3, 3);
    } else if (gesture.action === 'select') drag = { op: 'drag', at, block: e.ctrlKey && e.altKey };
    else if (gesture.action === 'mouse' && point(prev).some((p, i) => floor(p) !== floor(at[i]))) mouse('motion', e);
    else if (gesture.action === 'thumb') ask({ op: 'scroll', to: { kind: 'row',
      row: round(screen.history * clamp((at[1] * grid.ch - grid.thumb / 2) / max(1, screen.rows * grid.ch - grid.thumb), 0, 1)) } });
    gesture.prev = e;
    update();
  });
  for (const name of ['pointerup', 'pointercancel']) on(canvas, name, e => {
    if (!pointers.delete(e.pointerId)) return;
    if (zoom) { ctx.prefer({ font: zoom.font }); zoom = null; }
    if (gesture && e.type === 'pointerup') {
      const { x, y } = cell(point(e)), link = screen.lines[y][2].find(([a, b]) => a <= x && x < b);
      if (gesture.action === 'scroll' && !screen.mouseTracking && !screen.alternateScreen &&
          !win.matchMedia('(prefers-reduced-motion: reduce)').matches && e.timeStamp - gesture.prev.timeStamp < 80) {
        [speed, last] = [gesture.velocity, e.timeStamp];
      } else if (!gesture.action && (e.metaKey || e.pointerType === 'touch') && link && /^(https?:|ftp:|mailto:)/i.test(link[2]))
        win.open(link[2], '_blank', 'noopener,noreferrer');
      else if (distance([gesture.start, e]) <= 8 && gesture.action !== 'thumb') {
        if (!peek && idOf(ctx.read().target) !== id) ctx.action(target.host, { op: 'focus', pane: target.pane });
        if (!gesture.action && screen.mouseTracking) { gesture.action = 'mouse'; mouse('press', e); }
        if (!gesture.action) select();
        ctx.focusIME();
      }
    }
    release(e);
    update();
  });
  function cancel() {
    release();
    for (const key of pointers.keys()) canvas.releasePointerCapture(key);
    pointers.clear();
    [zoom, speed] = [null, 0];
  }
  on(win, 'blur', () => { cancel(); update(); });
  function destroy() {
    life.abort();
    cancel();
    observer.disconnect();
    win.cancelAnimationFrame(raf);
    clearTimeout(timer);
    syncImages([]);
  }
  return { update, destroy };
}
