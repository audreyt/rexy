export { measureGrid, paintRow, paintCursor };

const { round, min, max, floor } = Math;
const hex = color => `#${color.toString(16).padStart(6, '0')}`;
const face = (size, flags = 0) =>
  `${flags & 2 ? 'italic ' : ''}${flags & 1 ? 700 : 400} ${size}px "JetBrains Mono", monospace`;

function measureGrid(g, width, height, font, dpr) {
  g.font = face(font * dpr);
  g.fontKerning = 'none';
  const m = g.measureText('M');
  const cw = max(1, round(m.width)), ch = max(1, round(font * 1.32 * dpr));
  const ascent = m.fontBoundingBoxAscent ?? m.actualBoundingBoxAscent ?? font * dpr;
  const descent = m.fontBoundingBoxDescent ?? m.actualBoundingBoxDescent ?? 0;
  const cols = min(1000, max(2, floor(width / cw)));
  const rows = min(1000, max(1, floor(height / ch)));
  return { cw, ch, cols, rows, dpr, font, baseline: round((ch + ascent - descent) / 2),
    x: 0, y: 0, scale: 1 };
}

// Two bits per arm, from left to right, up and down (src/ui/boxes.rs).
const arms = [
  0x05, 0x0a, 0x50, 0xa0, 0, 0, 0, 0, 0, 0, 0, 0, 0x44, 0x48, 0x84, 0x88,
  0x41, 0x42, 0x81, 0x82, 0x14, 0x18, 0x24, 0x28, 0x11, 0x12, 0x21, 0x22, 0x54, 0x58, 0x64, 0x94,
  0xa4, 0x68, 0x98, 0xa8, 0x51, 0x52, 0x61, 0x91, 0xa1, 0x62, 0x92, 0xa2, 0x45, 0x46, 0x49, 0x4a,
  0x85, 0x86, 0x89, 0x8a, 0x15, 0x16, 0x19, 0x1a, 0x25, 0x26, 0x29, 0x2a, 0x55, 0x56, 0x59, 0x5a,
  0x65, 0x95, 0xa5, 0x66, 0x69, 0x96, 0x99, 0x6a, 0x9a, 0xa6, 0xa9, 0xaa, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0x01, 0x10, 0x04, 0x40, 0x02, 0x20, 0x08, 0x80, 0x09, 0x90, 0x06, 0x60,
];

function shape(g, { cw: w, ch: h, font, dpr }, c) {
  const light = max(1, round(font * dpr / 14));
  const mid = (length, thickness) => round((length - thickness) / 2);
  const fill = (l, t, r, b) => g.fillRect(round(l), round(t), round(r) - round(l), round(b) - round(t));
  if (c >= 0x2800 && c <= 0x28ff) {
    const dot = max(1, round(min(w / 3, h / 6)));
    for (const [i, bit] of [1, 8, 2, 16, 4, 32, 64, 128].entries()) {
      if (c & bit) g.fillRect(round(w * (1 + i % 2 * 2) / 4 - dot / 2),
        round(h * (1 + 2 * floor(i / 2)) / 8 - dot / 2), dot, dot);
    }
  } else if (c >= 0x2580 && c <= 0x259f) {
    if (c === 0x2580) fill(0, 0, w, h / 2);
    else if (c <= 0x2588) fill(0, (0x2588 - c) * h / 8, w, h);
    else if (c < 0x2590) fill(0, 0, (0x2590 - c) * w / 8, h);
    else if (c === 0x2590) fill(w / 2, 0, w, h);
    else if (c <= 0x2593) {
      g.globalAlpha *= (c - 0x2590) / 4;
      fill(0, 0, w, h);
    } else if (c === 0x2594) fill(0, 0, w, h / 8);
    else if (c === 0x2595) fill(7 * w / 8, 0, w, h);
    else {
      const mask = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][c - 0x2596];
      for (let i = 0; i < 4; i++) if (mask & (1 << i)) {
        const x = i % 2 * w / 2, y = floor(i / 2) * h / 2;
        fill(x, y, x + w / 2, y + h / 2);
      }
    }
  } else if (arms[c - 0x2500]) {
    const [l, r, u, d] = [0, 2, 4, 6].map(bit => (arms[c - 0x2500] >> bit & 3) * light);
    const x = mid(w, max(u, d)), y = mid(h, max(l, r));
    if (l) g.fillRect(0, mid(h, l), x + max(u, d), l);
    if (r) g.fillRect(x, mid(h, r), w - x, r);
    if (u) g.fillRect(mid(w, u), 0, u, y + max(l, r));
    if (d) g.fillRect(mid(w, d), y, d, h - y);
  } else if ((c >= 0x2504 && c <= 0x250b) || (c >= 0x254c && c <= 0x254f)) {
    const count = c >= 0x254c ? 2 : c >= 0x2508 ? 4 : 3;
    const thick = light * (1 + (c & 1)), size = (c & 2 ? h : w) / count;
    for (let i = 0; i < count; i++) {
      const at = round(size * (i + .2)), len = max(1, round(size * (i + .8)) - at);
      if (c & 2) g.fillRect(mid(w, thick), at, thick, len);
      else g.fillRect(at, mid(h, thick), len, thick);
    }
  } else if (c >= 0x256d && c <= 0x2570) {
    const x = mid(w, light) + light / 2, y = mid(h, light) + light / 2;
    const side = c === 0x256d || c === 0x2570 ? w : 0;
    g.beginPath();
    g.moveTo(x, c < 0x256f ? h : 0);
    g.arcTo(x, y, side, y, min(w, h) / 2);
    g.lineTo(side, y);
    g.lineWidth = light;
    g.strokeStyle = g.fillStyle;
    g.stroke();
  } else return false;
  return true;
}

function luminance(color) {
  const [r, g, b] = [16, 8, 0].map(n => (color >> n & 255) / 255)
    .map(v => v < .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4);
  return .2126 * r + .7152 * g + .0722 * b + .05;
}

// Inverse is resolved by the worker. Map the two defaults symmetrically.
function palette(screen, theme) {
  const bg = theme === 'light' ? 0xffffff : 0;
  const fg = theme === 'light' ? 0x101820 : 0xf6f5f4;
  const map = c => theme === 'dark' ? c : c === screen.bg ? bg : c === screen.fg ? fg : c;
  return (color, ground) => {
    if (ground === undefined || theme === 'dark') return hex(map(color));
    const a = luminance(map(color)), b = luminance(map(ground));
    return max(a / b, b / a) >= 4.5 ? hex(map(color)) : b * b > .0525 ? '#000000' : '#ffffff';
  };
}

function glyph(g, grid, [, n, , , flags, , text]) {
  const { font, dpr, cw, baseline } = grid;
  g.font = face(font * dpr, flags);
  if (text.length === 1 && text.charCodeAt(0) >= 0x2500 && shape(g, grid, text.charCodeAt(0))) return;
  if (flags & 1024) g.fillText(text, 0, baseline, n * cw + (flags & 2 ? dpr : 0));
  else for (let i = 0; i < text.length; i++) if (text[i] !== ' ') g.fillText(text[i], i * cw, baseline);
}

function decorate(g, { cw, ch, font, dpr }, [, , , , flags, color], width) {
  const thick = max(1, round(font * dpr / 20)), y = round(ch * .9);
  if (flags & 8) g.fillRect(0, round(ch * .51), width, thick);
  if (flags & 16) g.fillRect(0, round(ch * .05), width, thick);
  const kind = flags >> 7 & 7;
  if (!kind) return;
  if (color != null) g.fillStyle = hex(color);
  if (kind === 3) {
    g.strokeStyle = g.fillStyle;
    g.lineWidth = thick;
    g.beginPath();
    g.moveTo(0, y);
    for (let i = 1; i <= width * 8 / cw; i++) g.lineTo(i * cw / 8, y + .07 * ch * Math.sin(i * Math.PI / 4));
    g.stroke();
  } else if (kind >= 4) {
    for (let x = cw / 4; x < width; x += kind === 4 ? cw / 2 : cw)
      g.fillRect(round(x), y, kind === 4 ? thick : round(cw / 2), thick);
  } else {
    if (kind === 2) g.fillRect(0, y - thick, width, thick);
    g.fillRect(0, kind === 2 ? y + thick : y, width, thick);
  }
}

function paintRow(g, grid, screen, y, theme, lit) {
  const { cw, ch } = grid, spans = screen.lines[y][1], color = palette(screen, theme);
  const layer = under => {
    for (const p of screen.pictures) {
      const bitmap = grid.images?.get(p.id)?.bitmap;
      const [a, b, c, d] = p.at;
      if (!bitmap || p.under !== under || b + d <= y || b >= y + 1) continue;
      const [l, t, r, bottom] = p.part, [iw, ih] = p.size;
      g.drawImage(bitmap, l * iw, t * ih, (r - l) * iw, (bottom - t) * ih, a * cw, b * ch, c * cw, d * ch);
    }
  };
  g.save();
  g.beginPath();
  g.rect(0, y * ch, screen.cols * cw, ch);
  g.clip();
  g.fillStyle = color(screen.bg);
  g.fillRect(0, y * ch, screen.cols * cw, ch);
  layer(true);
  for (const [x, n, , bg] of spans) if (bg !== screen.bg) {
    g.fillStyle = color(bg);
    g.fillRect(x * cw, y * ch, n * cw, ch);
  }
  const selection = screen.selected[y];
  if (selection) {
    const blue = screen.ansi[3], luma = c => 299 * (c >> 16) + 587 * (c >> 8 & 255) + 114 * (c & 255);
    const accent = luma(blue) - luma(screen.bg) >= 80000 ? blue : 0x5b9cf5;
    g.fillStyle = theme === 'light' ? '#075bb83d' : theme === 'amoled' ? '#76b3ff88' : hex(accent) + '66';
    g.fillRect(selection[0] * cw, y * ch, (selection[1] - selection[0]) * cw, ch);
  }
  for (const span of spans) {
    const [x, n, fg, bg, flags] = span;
    if ((flags & 32) || (!lit && (flags & 64))) continue;
    g.save();
    g.translate(x * cw, y * ch);
    g.fillStyle = color(fg, bg);
    g.globalAlpha = flags & 4 ? .65 : 1;
    const alpha = g.globalAlpha;
    glyph(g, grid, span);
    g.globalAlpha = alpha;
    decorate(g, grid, span, n * cw);
    g.restore();
  }
  layer(false);
  g.restore();
}

function paintCursor(g, grid, screen, theme, focused, lit) {
  const { cw, ch, dpr, preedit, thumb } = grid;
  const { cursor, history, scrollOffset } = screen;
  if (grid.touch && screen.selected.some(Boolean)) {
    const a = screen.selected.findIndex(Boolean), b = screen.selected.findLastIndex(Boolean);
    const radius = min(5 * dpr, ch / 3);
    grid.handles = [[screen.selected[a][0], a + .25], [screen.selected[b][1], b + .75]];
    g.fillStyle = theme === 'light' ? '#075bb8' : '#76b3ff';
    for (const [x, y] of grid.handles) {
      g.beginPath();
      g.arc(x * cw, y * ch, radius, 0, 2 * Math.PI);
      g.fill();
    }
  } else grid.handles = [];
  // Opt into reading the current screen by focusing the canvas, without a live region.
  if (g.canvas?.matches(':focus-visible')) {
    const text = screen.lines.map(([wrapped, spans]) => {
      let end = 0, line = '';
      for (const [start, count, , , , , value] of spans) {
        line += ' '.repeat(start - end) + (value || ' '.repeat(count));
        end = start + count;
      }
      return line + (wrapped ? ' '.repeat(screen.cols - end) : '\n');
    }).join('');
    g.canvas.setAttribute('aria-description', text);
  }
  if (history && thumb) {
    g.fillStyle = theme === 'light' ? '#0007' : '#fff7';
    const top = (screen.rows * ch - thumb) * (1 - scrollOffset / history);
    g.fillRect(screen.cols * cw - 3 * dpr, top, 3 * dpr, thumb);
  }
  if (!cursor) return;
  if (!focused || !cursor.blink || lit || screen.caret) cursorCell(g, grid, screen, theme, focused);
  if (focused && preedit) {
    const left = cursor.x * cw, top = cursor.y * ch, pad = 3 * dpr;
    const width = min(g.measureText(preedit).width + 2 * pad, screen.cols * cw);
    const x = min(left, screen.cols * cw - width);
    g.fillStyle = theme === 'light' ? '#ffffff' : '#26262b';
    g.beginPath();
    g.roundRect(x, top, width, ch, 4 * dpr);
    g.fill();
    g.fillStyle = theme === 'light' ? '#101820' : '#ffffff';
    g.fillText(preedit, x + pad, top + grid.baseline, width - 2 * pad);
    g.fillRect(x + pad, top + ch - dpr, width - 2 * pad, dpr);
  }
}

function cursorCell(g, grid, screen, theme, focused) {
  const cursor = screen.cursor;
  const { cw, ch, dpr } = grid, { x, y } = cursor, color = palette(screen, theme);
  const style = !focused ? 'hollow' : screen.caret ? 'block' : cursor.shape;
  g.save();
  g.translate(x * cw, y * ch);
  g.fillStyle = color(cursor.color, screen.bg);
  const bar = round(2 * dpr);
  if (style === 'hollow') {
    g.strokeStyle = g.fillStyle;
    g.lineWidth = 1 / grid.scale;
    const inset = g.lineWidth / 2;
    g.strokeRect(inset, inset, cw - g.lineWidth, ch - g.lineWidth);
  } else if (style === 'bar') g.fillRect(0, 0, bar, ch);
  else if (style === 'underline') g.fillRect(0, ch - bar, cw, bar);
  else {
    g.fillRect(0, 0, cw, ch);
    const span = screen.lines[y][1].find(([start, n]) => start <= x && x < start + n);
    if (span && !(span[4] & 32)) {
      g.beginPath();
      g.rect(0, 0, cw, ch);
      g.clip();
      g.translate((span[0] - x) * cw, 0);
      g.fillStyle = color(screen.bg);
      glyph(g, grid, span);
    }
  }
  g.restore();
}
