export { mountDeck, keyCode };

const places = 'backquote digit_1 digit_2 digit_3 digit_4 digit_5 digit_6 digit_7 digit_8 digit_9 digit_0 minus equal bracket_left bracket_right backslash semicolon quote comma period slash space'.split(' ');
const plain = "`1234567890-=[]\\;',./ ", shifted = '~!@#$%^&*()_+{}|:"<>?';
const names = /^(Arrow(Left|Right|Up|Down)|Escape|Tab|Backspace|Enter|Insert|Delete|Home|End|Page(Up|Down)|Copy|Cut|Paste|F([1-9]|1\d|2[0-5]))$/;

function keyCode({ code, key }) {
  if (names.test(key)) return key.replace(/([a-z])([A-Z])/g, '$1_$2').toLowerCase();
  if (/^(Key[A-Z]|Digit\d)$/.test(code)) return `${code.slice(0, -1)}_${code.at(-1)}`.toLowerCase();
  if (code === 'NumpadEnter') return 'enter';
  if (code && !code.startsWith('Numpad') && code !== 'Unidentified') {
    const place = code.replace(/([a-z])([A-Z])/g, '$1_$2').toLowerCase();
    if (names.test(code) || places.includes(place) || /^(shift|control|alt|meta)_(left|right)$/.test(place)
        || place === 'intl_backslash') return place;
  }
  if (/^[a-z]$/i.test(key)) return 'key_' + key.toLowerCase();
  if (key?.length === 1) return places[Math.max(plain.indexOf(key), shifted.indexOf(key))] ?? null;
  return null;
}

const labels = [
  'Esc', 'Tab', 'Ctrl', 'Alt', 'Super', 'Ctrl+C', 'Ctrl+D', 'Ctrl+Z',
  'Home', 'End', 'PgUp', 'PgDn', 'Left', 'Down', 'Up', 'Right',
  '~', '/', '\\', '|', '-', '_', '=', '+',
  '(', ')', '[', ']', '{', '}', 'Backspace', 'Enter',
];
const accessory = [0, 1, 2, 3, 4, 12, 14, 15, 13, 5, 6, 7, 8, 9, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29];
const bits = { Ctrl: 2, Alt: 4, Super: 8 };
const aliases = { Esc: 'Escape', PgUp: 'PageUp', PgDn: 'PageDown',
  Left: 'ArrowLeft', Right: 'ArrowRight', Up: 'ArrowUp', Down: 'ArrowDown' };
const icons = { Left: '←', Down: '↓', Up: '↑', Right: '→' };

function mountDeck(root, ctx) {
  const doc = root.ownerDocument, win = doc.defaultView, life = new AbortController();
  const find = selector => root.querySelector(selector);
  const on = (node, type, fn) => node.addEventListener(type, fn, { signal: life.signal, capture: node === doc || type === 'beforeinput' });
  const button = text => Object.assign(doc.createElement('button'), { type: 'button', textContent: text });
  function makeKey(label, compact = false) {
    const b = button(compact ? icons[label] ?? label.replace('Ctrl+', '^') : label);
    b.setAttribute('aria-label', aliases[label] || label);
    if (bits[label]) {
      b.dataset.mod = bits[label];
      b.setAttribute('aria-pressed', 'false');
    } else {
      const chord = label.startsWith('Ctrl+');
      const key = chord ? label.at(-1).toLowerCase() : aliases[label] || label;
      const text = key.length === 1 ? key : key === 'Enter' ? '\n' : key === 'Tab' ? '\t' : '';
      Object.assign(b.dataset, { code: keyCode({ key }), key: text, bits: chord ? 2 : Number(shifted.includes(key)) });
      if (label.length === 1) b.setAttribute('aria-haspopup', 'true');
      if (key === 'Escape') {
        b.title = 'Escape (hold to latch)';
        b.setAttribute('aria-pressed', 'false');
      }
    }
    return b;
  }
  function panel(title, name) {
    const b = button(title);
    b.dataset.panel = name;
    return b;
  }
  const host = panel('Hosts', 'hosts'), tab = panel('Tabs', 'tabs');
  find('#switches').replaceChildren(host, tab);
  find('#tools').replaceChildren(...['Palette', 'Peek', 'Find', 'Upload'].map(s => panel(s, s.toLowerCase())));
  find('#keys').replaceChildren(...labels.map(label => makeKey(label)));
  find('#accessory').replaceChildren(...accessory.map(i => makeKey(labels[i], true)));
  const modifiers = root.querySelectorAll('[data-mod]');
  let held, timer, popup, consumed, escapeTarget;
  const target = () => {
    const { target, peer, busy, phase } = ctx.read();
    return target && !busy && phase === 'live' ? JSON.stringify([peer, target.host, target.pane]) : null;
  };
  function hide() {
    popup?.remove();
    popup = null;
  }
  // Escape is a prefix stroke, never a fourth modifier bit on the wire.
  function latchEscape(t) {
    escapeTarget = t;
    for (const b of root.querySelectorAll('[data-code="escape"]')) b.setAttribute('aria-pressed', String(!!t));
  }
  function prefix() {
    if (!escapeTarget) return;
    const send = escapeTarget === target();
    latchEscape(null);
    if (send) ctx.key('escape', '', 0, false);
  }
  function symbols(b) {
    hide();
    const right = b.getBoundingClientRect().left > root.getBoundingClientRect().left + root.clientWidth / 2;
    const split = ctx.read().layout.posture === 'tabletop';
    popup = doc.createElement('div');
    popup.setAttribute('role', 'group');
    popup.setAttribute('aria-label', 'Symbols');
    Object.assign(popup.style, {
      position: 'absolute', bottom: split ? '16%' : '0', [right ? 'right' : 'left']: split ? '16px' : '0',
      width: split ? 'calc(50% - 28px)' : '100%', maxHeight: '100%', overflow: 'auto',
      display: 'grid', gridTemplateColumns: 'repeat(4, minmax(44px, 1fr))', gridAutoRows: '48px',
      background: 'var(--popover)', borderRadius: '10px', boxShadow: 'var(--shadow)', zIndex: 1,
    });
    popup.replaceChildren(...[..."`'\":;!@#$%^&*<>?"].map(label => makeKey(label)));
    root.append(popup);
  }
  function activate(b, repeat = false) {
    const { code, key, bits, mod, panel } = b.dataset;
    hide();
    if (panel) ctx.open(panel, ctx.read().target);
    else if (b.hasAttribute('data-ime')) ctx.focusIME();
    else if (target()) {
      if (mod) ctx.toggle(Number(mod));
      else if (code) {
        if (code === 'escape' && escapeTarget) return latchEscape(null);
        if (!repeat) prefix();
        const explicit = Number(bits || 0);
        if (explicit === 2) {
          for (const bit of [2, 4, 8]) if (ctx.read().modifiers & bit) ctx.toggle(bit);
        }
        ctx.key(code, key || '', explicit | (repeat ? held.mask : 0), repeat);
      }
      update();
    }
  }
  function stop() {
    clearTimeout(timer);
    held = null;
  }
  function repeat() {
    if (!held || held.target !== target()) return stop();
    consumed = held.button;
    activate(held.button, held.repeating);
    if (held) {
      held.repeating = true;
      timer = setTimeout(repeat, 55);
    }
  }
  on(root, 'pointerdown', e => {
    const b = e.target.closest('button');
    if (!b || e.button !== 0) return;
    e.preventDefault();
    stop();
    consumed = null;
    held = { button: b, target: target(), mask: ctx.read().modifiers, repeating: false, pointer: e.pointerId };
    if (b.dataset.code === 'escape') timer = setTimeout(() => {
      consumed = b;
      latchEscape(escapeTarget ? null : held.target);
    }, 350);
    else if (/^(arrow_|home|end|page_|backspace|delete)/.test(b.dataset.code)) timer = setTimeout(repeat, 350);
    else if (b.hasAttribute('aria-haspopup') && !popup) timer = setTimeout(() => {
      consumed = b;
      symbols(b);
    }, 350);
  });
  for (const event of ['pointerup', 'pointercancel']) on(win, event, e => {
    if (held?.pointer === e.pointerId) stop();
  });
  on(win, 'blur', () => { stop(); hide(); latchEscape(null); });
  on(doc, 'keydown', e => {
    if (escapeTarget && e.target === find('#ime') && !/^(Shift|Alt|Meta|Control|Process|Dead)$/.test(e.key)) prefix();
  });
  on(find('#ime'), 'beforeinput', prefix);
  on(doc, 'pointerdown', e => { if (popup && !popup.contains(e.target)) hide(); });
  on(root, 'click', e => {
    const b = e.target.closest('button');
    if (b && (b !== consumed || !e.detail)) activate(b);
    consumed = null;
  });
  on(root, 'keydown', e => {
    if (e.key === 'Escape' && popup) {
      e.preventDefault();
      hide();
    } else if (e.key === 'ArrowDown' && e.target.hasAttribute('aria-haspopup')) {
      e.preventDefault();
      symbols(e.target);
      popup.firstElementChild.focus();
    }
  });
  on(root, 'contextmenu', e => { if (e.target.closest('button')) e.preventDefault(); });
  function update() {
    const { state, modifiers: mask } = ctx.read();
    if (escapeTarget && escapeTarget !== target()) latchEscape(null);
    if (held && held.target !== target()) {
      consumed = held.button;
      stop();
      hide();
    }
    for (const b of modifiers) b.setAttribute('aria-pressed', String(!!(mask & Number(b.dataset.mod))));
    const active = state?.active, server = state?.hosts.find(h => h.id === active.host);
    const session = server?.sessions.find(s => s.id === active.session);
    const current = session?.tabs.find(t => t.id === active.tab);
    host.textContent = server?.label || 'Hosts';
    tab.textContent = current?.name || 'Tabs';
    find('#place').textContent = [server?.label, current?.name].filter(Boolean).join(' › ') || 'Tabs';
  }
  function destroy() {
    life.abort();
    stop();
    hide();
  }
  return { update, destroy };
}
