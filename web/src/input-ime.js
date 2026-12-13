import { keyCode } from './command-deck.js';
export { mountIME };

const guard = '\u200b', encoder = new TextEncoder();
const segmenter = Intl.Segmenter && new Intl.Segmenter(undefined, { granularity: 'grapheme' });
const clusters = s => segmenter ? Array.from(segmenter.segment(s), part => part.segment)
  : s.match(/.\p{M}*(?:\u200d.\p{M}*)*/gsu) ?? [];
const controls = { deleteContentBackward: 'backspace', deleteContentForward: 'delete',
  insertLineBreak: 'enter', insertParagraph: 'enter' };
const mods = e => (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0);
const textOf = (key, code) => key === 'Enter' ? '\n' : key === 'Tab' ? '\t'
  : key === 'Space' || key === 'Spacebar' || !key && code === 'Space' ? ' ' : [...key].length === 1 ? key : '';
const same = (a, b) => a?.host === b?.host && a?.pane === b?.pane;

function mountIME(textarea, ctx) {
  const doc = textarea.ownerDocument, win = doc.defaultView, life = new AbortController(), held = new Map();
  const on = (type, fn, el = textarea) => el.addEventListener(type, fn, { signal: life.signal });
  let tail = '', sticky = 0, preview = '', epoch, target, focused, transaction, composition, echo, raf, paused;
  const value = () => textarea.value.replace(/^\u200b/, '');
  function reset(text = '') {
    tail = text;
    if (textarea.value !== guard + text) textarea.value = guard + text;
    textarea.setSelectionRange(textarea.value.length, textarea.value.length);
  }
  const editing = (text, mask) => ctx.editing(preview = text, sticky = mask);
  const live = t => t && ctx.read().phase === 'live' && !ctx.read().busy && !paused;
  const selected = t => ctx.read().frames.get(JSON.stringify([t.host, t.pane]))?.screen?.selected.length;
  function dispatch(t, stroke) {
    if (!live(t)) return false;
    if (selected(t) && !(stroke.code && /^(shift|control|alt|meta)_/.test(stroke.code))) {
      if (!ctx.request(t, { op: 'deselect' })) return false;
      if (stroke.code === 'escape') return true;
    }
    return ctx.input(t, stroke);
  }
  function pair(t, stroke) {
    const press = { kind: 'key', key: '', modifiers: 0, pressed: true, repeat: false, served: null, ...stroke };
    const escape = press.code === 'escape' && selected(t);
    return dispatch(t, press) && (Boolean(escape) || ctx.input(t, { ...press, pressed: false, repeat: false }));
  }
  function key(code, key, modifiers, repeat) {
    settle();
    if (composition || !live(target)) return false;
    const ok = pair(target, { code, key, modifiers: modifiers | sticky, repeat });
    if (ok) reset(code === 'backspace' && !sticky && !modifiers ? clusters(tail).slice(0, -1).join('') : '');
    editing('', 0);
    return ok;
  }
  function recover(t, text) {
    paused = true;
    if (!composition) reset(text);
    editing('', 0);
    ctx.notice(`Input paused for ${t?.host} / ${t?.pane}. Copy the draft, then press Escape to clear.`, 'error');
  }
  function insert(t, text, kind) {
    if (!text) return true;
    const fits = s => encoder.encode(JSON.stringify({ type: 'input', ...t, id: Number.MAX_SAFE_INTEGER,
      input: { kind, text: s } })).length <= 65536;
    if (fits(text)) return dispatch(t, { kind, text });
    if (kind === 'paste') {
      ctx.notice('Paste exceeds 65,536 bytes. Use Upload instead.', 'error');
      return false;
    }
    let chunk = '', bytes = 0;
    for (const grapheme of clusters(text)) {
      const size = encoder.encode(JSON.stringify(grapheme)).length - 2;
      if (bytes + size > 60000 && chunk) {
        if (!fits(chunk) || !dispatch(t, { kind, text: chunk })) return false;
        chunk = '';
        bytes = 0;
      }
      chunk += grapheme;
      bytes += size;
    }
    return fits(chunk) && dispatch(t, { kind, text: chunk });
  }
  function reconcile(base, actual) {
    const { t, peer, old, type } = base;
    if (base.lost || peer !== ctx.read().peer || !same(t, ctx.read().target) || !live(t)) return recover(t, actual);
    if (old === actual) return reset(old);
    const before = clusters(old), after = clusters(actual), paste = type === 'insertFromPaste';
    let i = 0;
    while (i < before.length && before[i] === after[i]) i++;
    const added = after.slice(i), first = added[0], mask = sticky;
    editing('', 0);
    if (!paste) for (let j = i; j < before.length; j++) {
      if (!pair(t, { code: 'backspace' })) return recover(t, actual);
    }
    if (!paste && mask && first && /^[ -~]$/.test(first)) {
      const shift = /[A-Z~!@#$%^&*()_+{}|:"<>?]/.test(first) ? 1 : 0;
      if (!pair(t, { code: keyCode({ key: first }), key: first, modifiers: mask | shift })) return recover(t, actual);
      added.shift();
    }
    if (!insert(t, added.join(''), paste ? 'paste' : 'text')) return recover(t, actual);
    const committed = paste ? [] : mask ? added : after;
    tail = committed.slice(-256).join('');
    if (tail !== actual || !textarea.value.startsWith(guard)) reset(tail);
  }

  const snapshot = type => ({ t: target, peer: epoch, old: tail, type, native: value(),
    start: Math.max(0, textarea.selectionStart - 1), end: Math.max(0, textarea.selectionEnd - 1) });
  function settle() {
    if (!composition?.ending) return;
    win.cancelAnimationFrame(raf);
    const base = composition, { old, start, end, data } = base;
    composition = transaction = null;
    const actual = value() === old && data ? old.slice(0, start) + data + old.slice(end) : value();
    if (actual !== value()) textarea.value = guard + actual;
    reconcile(base, actual);
    echo = { actual, data };
  }
  function start() {
    settle();
    composition ??= transaction && !transaction.ignore ? transaction : snapshot('insertCompositionText');
    echo = null;
  }
  on('compositionstart', start);
  on('compositionupdate', e => editing(e.data || '', sticky));
  on('compositionend', e => {
    if (!composition) return;
    Object.assign(composition, { ending: true, data: e.data || '' });
    editing('', sticky);
    raf = win.requestAnimationFrame(settle);
  });
  const tagged = e => /Composition/.test(e.inputType);
  on('beforeinput', e => {
    if (composition?.ending && !tagged(e) && !(e.inputType === 'insertText' && e.data && e.data === composition.data)) settle();
    if (e.isComposing && !composition && !echo) start();
    if (composition) return;
    if (!tagged(e)) echo = null;
    transaction = snapshot(e.inputType);
    const code = controls[e.inputType];
    if (!live(target) || code && e.cancelable || echo) {
      e.preventDefault();
      if (code && ![...held.values()].some(k => k.stroke.code === code)) key(code, code === 'enter' ? '\n' : '', 0, false);
      transaction.ignore = true;
    }
  });
  on('input', e => {
    if (echo && tagged(e)) return reset(tail);
    if (e.isComposing && !composition) start();
    if (composition) {
      if (composition.ending && !e.isComposing) settle();
      else if (!composition.ending) editing(e.data ?? value().slice(composition.start), sticky);
      return;
    }
    const base = transaction ?? snapshot(e.inputType);
    transaction = null;
    if (base.ignore || paused) return reset(tail);
    const code = controls[base.type];
    if (!code) return reconcile(base, value());
    if ([...held.values()].some(k => k.stroke.code === code)) reset(tail);
    else key(code, code === 'enter' ? '\n' : '', 0, false);
  });
  on('paste', e => {
    settle();
    if (composition || e.clipboardData?.files?.length) return;
    const text = e.clipboardData?.getData('text/plain')?.replaceAll('\r\n', '\n');
    if (!text) return;
    e.preventDefault();
    if (!live(target)) return;
    transaction = { ignore: true };
    editing('', 0);
    if (insert(target, text, 'paste')) reset();
    else recover(target, text);
  });

  function release(code, modifiers) {
    const k = held.get(code);
    if (!k) return;
    held.delete(code);
    if (ctx.read().peer === k.peer && ctx.read().phase === 'live')
      ctx.input(k.t, { ...k.stroke, modifiers: modifiers | k.mask, pressed: false, repeat: false });
  }
  function down(e) {
    if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || ['Process', 'Dead'].includes(e.key)
        || e.getModifierState?.('AltGraph') || composition && !composition.ending) return;
    if (paused && e.key === 'Escape') { paused = false; reset(); return e.preventDefault(); }
    if (!live(target)) return;
    settle();
    const code = keyCode(e), modifiers = mods(e), heldKey = held.get(e.code);
    const result = heldKey ? 'pass' : ctx.shortcut(e);
    if (result === 'handled') return e.preventDefault();
    const text = textOf(e.key, e.code);
    if (!code || text && code !== 'enter' && code !== 'tab' && !(modifiers & 14) && result === 'pass') return;
    e.preventDefault();
    const modifier = /^(control|meta|alt|shift)_/.test(code), mask = modifier ? 0 : sticky;
    const stroke = heldKey?.stroke ?? { kind: 'key', code, key: text, modifiers: modifiers | mask,
      served: Array.isArray(result) ? result : null, pressed: true, repeat: false };
    if (heldKey) return ctx.input(heldKey.t, { ...stroke, repeat: true });
    const consumed = code === 'escape' && selected(target);
    if (!dispatch(target, stroke)) return;
    if (!consumed) held.set(e.code, { stroke, t: target, peer: epoch, mask });
    if (!modifier) {
      editing('', 0);
      reset(code === 'backspace' && !stroke.modifiers ? clusters(tail).slice(0, -1).join('') : '');
    }
  }
  on('keydown', down);
  on('keydown', e => {
    if ((e.target === doc.body || e.target.tagName === 'CANVAS') && !ctx.read().busy) {
      focus();
      down(e);
    }
  }, doc);
  on('keyup', e => release(e.code, mods(e)), doc);
  on('keyup', e => release(e.code, mods(e)));
  function syncFocus() {
    const next = doc.activeElement === textarea && doc.hasFocus() && live(target) ? target : null;
    if (same(next, focused)) return;
    if (focused && epoch === ctx.read().peer && ctx.read().phase === 'live') ctx.input(focused, { kind: 'focus', gained: false });
    if (next) ctx.input(next, { kind: 'focus', gained: true });
    focused = next;
  }
  function blur() {
    settle();
    for (const code of held.keys()) release(code, 0);
    syncFocus();
  }
  for (const el of [win, textarea]) {
    on('blur', blur, el);
    on('focus', syncFocus, el);
  }
  on('pointerdown', e => { if (!composition && !paused && e.target.tagName === 'CANVAS') reset(); }, doc);
  function update() {
    const model = ctx.read();
    if (epoch !== model.peer || !same(target, model.target) || model.busy || model.phase !== 'live') {
      for (const code of held.keys()) release(code, 0);
      if (composition) composition.lost = true;
      else if (!paused) reset();
      if (sticky || preview) editing('', 0);
      if (epoch !== model.peer || model.phase !== 'live') focused = null;
      target = model.target;
      epoch = model.peer;
    }
    syncFocus();
  }
  function focus() {
    if (!composition) textarea.focus({ preventScroll: true });
  }
  function toggle(bit) {
    if (live(target)) editing(preview, sticky ^ bit);
  }
  function destroy() {
    life.abort();
    win.cancelAnimationFrame(raf);
    for (const code of held.keys()) release(code, 0);
  }
  return { update, focus, key, toggle, destroy };
}
