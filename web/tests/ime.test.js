import { expect, onTestFinished, test } from 'bun:test';
import { mountIME } from '../src/input-ime.js';
import { keyCode } from '../src/command-deck.js';

const pane = { host: 'home', pane: 'p1' };
const word = text => ({ kind: 'text', text });
const pair = (code, key = '', modifiers = 0) => [true, false].map(pressed =>
  ({ kind: 'key', code, key, modifiers, pressed, repeat: false, served: null }));

function fixture() {
  const input = new EventTarget(), doc = new EventTarget(), view = new EventTarget();
  const strokes = [], targets = [], shortcuts = [], notices = [], requests = [], frames = new Map();
  const model = { target: pane, phase: 'live', peer: 1, frames, busy: false };
  let callback;
  view.requestAnimationFrame = fn => { callback = fn; return 1; };
  view.cancelAnimationFrame = () => { callback = null; };
  Object.assign(doc, { defaultView: view, hasFocus: () => true });
  const fire = (type, fields = {}) => input.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), fields));
  Object.assign(input, {
    ownerDocument: doc, value: '', focus() { doc.activeElement = input; fire('focus'); },
    setSelectionRange(start, end) { input.selectionStart = start; input.selectionEnd = end; },
  });
  const ctx = {
    read: () => model,
    input(t, s) { targets.push(t); strokes.push(s); return true; },
    request: (t, r) => !!requests.push([t, r]),
    editing: (preedit, modifiers) => Object.assign(model, { preedit, modifiers }),
    notice: (...args) => notices.push(args),
    shortcut(e) {
      shortcuts.push(e.code);
      return e.metaKey && e.shiftKey ? 'handled' : 'pass';
    },
  };
  const ime = mountIME(input, ctx);
  ime.update();
  onTestFinished(ime.destroy);
  const native = s => {
    input.value = '\u200b' + s;
    input.setSelectionRange(input.value.length, input.value.length);
  };
  function edit(s, inputType = 'insertText', data = null) {
    const fields = { inputType, data, isComposing: inputType === 'insertCompositionText' };
    if (fire('beforeinput', fields)) {
      native(s);
      fire('input', fields);
    }
  }
  return { input, fire, edit, native, strokes, targets, model, ime, shortcuts, notices, requests, frame: () => callback?.() };
}

for (const order of ['before end', 'after end', 'end only', 'echo after frame']) {
  test(`CJK ${order} and a null-data swipe produce only the committed suffixes`, () => {
    const { fire, edit, frame, strokes, model } = fixture();
    fire('compositionstart');
    for (const data of ['ㄊ', '台', '台灣']) {
      fire('compositionupdate', { data });
      if (order !== 'end only') edit(data, 'insertCompositionText', data);
      expect(model.preedit).toBe(data);
    }
    fire('keydown', { key: 'Enter', code: 'Enter', isComposing: true });
    if (order === 'before end') fire('input', { inputType: 'insertText', data: '台灣' });
    expect(strokes).toEqual([]);
    fire('compositionend', { data: '台灣' });
    if (order === 'after end') edit('台灣', 'insertFromComposition', '台灣');
    frame();
    if (order === 'echo after frame') edit('台灣', 'insertFromComposition', '台灣');
    edit('台灣 Pixel 11 Pro Fold');
    expect(strokes).toEqual([word('台灣'), word(' Pixel 11 Pro Fold')]);
  });
}

test('a second identical physical edit is independent of the first', () => {
  const { fire, edit, strokes } = fixture();
  for (const value of ['a', 'aa']) {
    const key = { code: 'KeyA', key: 'a' };
    fire('keydown', key);
    edit(value, 'insertText', 'a');
    fire('keyup', key);
  }
  expect(strokes).toEqual([word('a'), word('a')]);
});

test('a cancelled composition and its candidate Enter never reach the program', () => {
  const { fire, edit, frame, strokes } = fixture();
  fire('compositionstart');
  edit('ㄊ', 'insertCompositionText');
  fire('keydown', { key: 'Enter', code: 'Enter' });
  edit('', 'deleteCompositionText');
  fire('compositionend', { data: '' });
  frame();
  fire('beforeinput', { inputType: 'insertParagraph' });
  expect(strokes).toEqual(pair('enter', '\n'));
});

test('consecutive end-only compositions insert at the new caret', () => {
  const { fire, frame, strokes, input } = fixture();
  for (let i = 0; i < 2; i++) {
    fire('compositionstart');
    fire('compositionend', { data: '台' });
    frame();
  }
  expect(strokes).toEqual([word('台'), word('台')]);
  expect(input.value.endsWith('台台')).toBe(true);
});

test('replacement deletes only the changed grapheme suffix and never preedit', () => {
  const { edit, strokes } = fixture();
  edit('teh');
  edit('the', 'insertReplacementText');
  edit('theé👨‍👩‍👧‍👦');
  edit('the!', 'insertReplacementText');
  const two = [...pair('backspace'), ...pair('backspace')];
  expect(strokes).toEqual([word('teh'), ...two, word('he'), word('é👨‍👩‍👧‍👦'), ...two, word('!')]);
});

test('empty backspace and an uncancellable line break each send exactly one key', () => {
  const { fire, input, native, strokes } = fixture();
  expect(fire('beforeinput', { inputType: 'deleteContentBackward' })).toBe(false);
  input.dispatchEvent(Object.assign(new Event('beforeinput'), { inputType: 'insertLineBreak' }));
  native('\n');
  fire('input', { inputType: 'insertLineBreak' });
  expect(strokes).toEqual([...pair('backspace'), ...pair('enter', '\n')]);
  expect(input.value).toBe('\u200b');
});

test('physical and sticky Ctrl+C are identical and leave no stray printable key', () => {
  const { ime, fire, edit, strokes, model } = fixture();
  const key = { key: 'c', code: 'KeyC', ctrlKey: true };
  fire('keydown', key);
  fire('keyup', key);
  ime.toggle(2);
  edit('cxyz');
  expect(strokes).toEqual([...pair('key_c', 'c', 2), ...pair('key_c', 'c', 2), word('xyz')]);
  expect(model.modifiers).toBe(0);
});

test('Cmd Shift bracket shortcuts are consumed before terminal key handling', () => {
  const { fire, strokes, shortcuts } = fixture();
  for (const [key, code] of [['{', 'BracketLeft'], ['}', 'BracketRight']]) {
    expect(fire('keydown', { key, code, metaKey: true, shiftKey: true })).toBe(false);
    fire('keyup', { key, code });
  }
  expect(shortcuts).toEqual(['BracketLeft', 'BracketRight']);
  expect(strokes).toEqual([]);
});

test('a fold preserves composition and effective focus; pane change releases the held key on its owner', () => {
  const { ime, model, fire, frame, strokes, targets } = fixture();
  ime.focus();
  fire('compositionstart');
  model.layout = { posture: 'tabletop' };
  ime.update();
  fire('compositionend', { data: '台' });
  frame();
  fire('keydown', { key: 'ArrowUp', code: 'ArrowUp' });
  model.target = { host: 'h1', pane: 'p1' };
  ime.update();
  fire('keyup', { code: 'ArrowUp' });
  const focus = gained => ({ kind: 'focus', gained });
  expect(strokes).toEqual([focus(true), word('台'), ...pair('arrow_up'), focus(false), focus(true)]);
  expect(targets).toEqual([pane, pane, pane, pane, pane, model.target]);
});

for (const change of [{ target: null }, { phase: 'offline', peer: null }, { target: { host: 'h1', pane: 'p1' } }]) {
  test(`draft stays recoverable across ${JSON.stringify(change)} without redirect`, () => {
    const { ime, model, input, fire, frame, strokes, notices } = fixture();
    fire('compositionstart');
    Object.assign(model, change);
    ime.update();
    fire('compositionend', { data: '台灣' });
    frame();
    expect(strokes).toEqual([]);
    expect(input.value.endsWith('台灣')).toBe(true);
    expect(notices.at(-1)[1]).toBe('error');
  });
}

test('clipboard text owns paste and selection Escape is consumed locally', () => {
  const { fire, strokes, model, requests } = fixture();
  fire('paste', { clipboardData: { getData: () => 'a\r\nb' } });
  model.frames.set('["home","p1"]', { screen: { selected: [[1, 2]] } });
  fire('keydown', { key: 'Escape', code: 'Escape' });
  fire('keyup', { code: 'Escape' });
  expect(strokes).toEqual([{ kind: 'paste', text: 'a\nb' }]);
  expect(requests).toEqual([[pane, { op: 'deselect' }]]);
});

test('physical identities take precedence for printable keys and logical keypad navigation wins', () => {
  const keys = [['KeyY', 'z'], ['Digit2', '@'], ['Numpad8', 'ArrowUp'], ['MetaLeft', 'Meta'], ['', '|'], ['F26', 'F26']];
  expect(keys.map(([code, key]) => keyCode({ key, code })))
    .toEqual(['key_y', 'digit_2', 'arrow_up', 'meta_left', 'backslash', null]);
});

test('Space and Spacebar flow through text editing and carry a space glyph when modified', () => {
  const { fire, edit, strokes } = fixture();
  for (const key of [' ', 'Space', 'Spacebar', '']) {
    expect(fire('keydown', { key, code: 'Space' })).toBe(true);
  }
  edit('echo ok', 'insertText', ' ');
  expect(fire('keydown', { key: 'Space', code: 'Space', ctrlKey: true })).toBe(false);
  fire('keyup', { key: 'Space', code: 'Space', ctrlKey: true });
  expect(strokes).toEqual([word('echo ok'), ...pair('space', ' ', 2)]);
});
