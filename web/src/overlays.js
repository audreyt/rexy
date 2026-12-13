export { mountOverlays };

const normalize = s => s.normalize('NFKC').toLowerCase();
const same = (a, b) => a?.host === b?.host && a?.pane === b?.pane;
function score(field, token) {
  const at = field.indexOf(token);
  if (at === 0) return token.length === field.length ? 1000 : 700;
  if (at > 0) return 500 - [...field.slice(0, at)].length;
  const chars = [...field], [initial, ...rest] = token;
  const first = chars.indexOf(initial);
  let pos = first;
  for (const char of rest) if (pos < 0 || (pos = chars.indexOf(char, pos + 1)) < 0) return -Infinity;
  return first < 0 ? -Infinity : 200 - first - 2 * (pos - first - rest.length);
}
function rank(entries, query) {
  const groups = new Map(), tokens = query.trim().split(/\s+/).filter(Boolean).map(normalize);
  for (const entry of entries) {
    if (!entry.enabled) continue;
    const fields = [entry.title, entry.under, ...entry.terms].map(normalize);
    const total = tokens.reduce((sum, t) => sum + Math.max(...fields.map(f => score(f, t))), 0);
    if (!Number.isFinite(total)) continue;
    if (!groups.has(entry.group)) groups.set(entry.group, []);
    groups.get(entry.group).push({ ...entry, total });
  }
  return [...groups.values()].flatMap(list => list.sort((a, b) => b.total - a.total));
}

function mountOverlays(root, ctx) {
  const doc = root.ownerDocument, life = new AbortController(), timers = new Map();
  const $ = id => root.querySelector('#' + id);
  function make(tag, textContent, data) {
    const el = Object.assign(doc.createElement(tag), { textContent });
    if (data) Object.assign(el.dataset, data);
    return el;
  }
  const on = (el, type, fn) => el.addEventListener(type, fn, { signal: life.signal, capture: type === 'keydown' });
  const [sheet, filter, results, confirm, needle, files, copy] =
    ['sheet', 'filter', 'results', 'confirm', 'needle', 'files', 'copy-text'].map($);
  let panel, target, question, chosen, pending, invoker, active, previous, signature, term, search, picker, selection;
  const first = () => ctx.read().state?.questions[0];
  const current = () => question && question.call === first()?.call && question.host === first()?.host;
  function answer(answer) {
    if (pending || !current()) return;
    pending = ctx.action(question.host, { op: 'answer', call: question.call, answer });
    filter.disabled = confirm.disabled = results.inert = pending;
  }
  function close() {
    if (current() && ctx.read().phase === 'live') answer({ kind: 'refused' });
    if (panel === 'find') ctx.request(target, { op: 'find', text: '' });
    if (panel === 'peek' && target && same(target, ctx.read().state?.peek)) ctx.action(target.host, { op: 'peek', pane: null });
    panel = question = signature = pending = null;
    sheet.hidden = $('find').hidden = $('preview').hidden = true;
    filter.disabled = confirm.disabled = results.inert = false;
    invoker?.focus({ preventScroll: true });
    invoker = null;
  }
  function highlight(button) {
    if (!button) return;
    active?.setAttribute('aria-selected', 'false');
    active = button;
    button.setAttribute('aria-selected', 'true');
    filter.setAttribute('aria-activedescendant', button.id);
    button.scrollIntoView({ block: 'nearest' });
  }
  function list(reset = false) {
    if (sheet.hidden || pending) return;
    const query = filter.value, q = question, multiple = q?.several && q.choices;
    const entries = q ? (q.choices ?? []).map(c => ({
      ...c, enabled: true, key: c.id, group: '', terms: [c.id], run: () => {
        if (!multiple) return answer({ kind: 'chosen', ids: [c.id] });
        if (!chosen.delete(c.id)) chosen.add(c.id);
        list();
      },
    })) : ['clipboard', 'rename'].includes(panel) ? [] : ctx.entries(panel);
    const ranked = rank(entries, query);
    if (q?.other && query) ranked.push({ title: `Use “${query}”`, run: () => answer({ kind: 'text', text: query }) });
    if (panel === 'sessions' && query && !ranked.length) for (const h of ctx.read().state.hosts)
      ranked.push({ group: h.label, title: `New Session “${query}”`, run: () => ctx.action(h.id, { op: 'create_session', name: query }) });
    const next = JSON.stringify([ranked, [...chosen]]);
    if (signature === next && !reset) return;
    signature = next;
    const key = reset ? !query && previous : active?.dataset.key;
    results.replaceChildren();
    let group, match;
    for (const item of ranked) {
      if (item.group && group !== item.group) results.append(make('strong', item.group, { group: group = item.group }));
      const b = make('button', (q && item.icon ? '> ' : '') + item.title, { key: item.key ?? '' });
      b.id = `result-${results.childElementCount}`;
      b.setAttribute('role', 'option');
      b.setAttribute('aria-selected', 'false');
      if (multiple && item.key) {
        b.setAttribute('aria-checked', String(chosen.has(item.key)));
        b.prepend(chosen.has(item.key) ? '✓ ' : '□ ');
      }
      if (item.detail) b.prepend(make('span', item.detail, { detail: '' }));
      if (item.under) b.append(doc.createElement('br'), make('small', item.under));
      b.onpointerenter = () => highlight(b);
      b.onclick = () => {
        if (!q) { previous = item.key; ctx.close(); }
        item.run();
      };
      results.append(b);
      if (item.key === key) match = b;
    }
    active = null;
    highlight(match ?? results.querySelector('button'));
    if (multiple) confirm.textContent = `${q.confirm || 'Done'} · ${chosen.size} chosen`;
  }
  function open(name, t = ctx.read().target) {
    if (panel === 'peek' && name === panel) return $('preview').hidden && ctx.read().state?.peek
      ? update() : ctx.entries('palette').find(e => e.key === 'client.activity.peek')?.run();
    if (panel === name && same(target, t) && (!question || current())) return;
    if (panel) close();
    const { state } = ctx.read();
    panel = name;
    invoker = doc.activeElement;
    target = name === 'peek' ? state?.peek ?? t : t;
    if (name === 'upload') {
      picker = t;
      files.value = '';
      return files.click();
    }
    if (name === 'find') {
      $('find').hidden = false;
      if (!same(search, target)) needle.value = '';
      search = target;
      term = '';
      find();
      return needle.focus();
    }
    if (name === 'peek') return state?.peek ? update() : ctx.entries('palette').find(e => e.key === 'client.activity.peek')?.run();
    const q = question = name === 'question' ? first() : null;
    chosen = new Set(q?.choices?.filter(c => c.chosen).map(c => c.id));
    sheet.hidden = false;
    copy.hidden = true;
    $('sheet-title').textContent = q ? q.title + (state.hosts.length > 1 ? ` · ${state.hosts.find(h => h.id === q.host).label}` : '')
      : ({ palette: 'Command Palette', clipboard: 'Paste', rename: 'Rename' })[name] || name[0].toUpperCase() + name.slice(1);
    Object.assign(filter, { hidden: false, value: q?.value ?? (name === 'clipboard' ? selection ?? '' : ''), placeholder: q?.hint ?? 'Filter' });
    confirm.hidden = q ? !!q.choices && !q.several : !['clipboard', 'rename'].includes(name);
    confirm.textContent = q?.confirm || 'Done';
    // On a touch screen the keyboard would cover a list, so it rises only where typing is the point.
    const typing = q ? !q.choices : ['clipboard', 'rename'].includes(name);
    if (typing || !doc.defaultView?.matchMedia?.('(pointer: coarse)').matches) filter.focus();
    list(true);
  }
  function submit() {
    const q = question, text = filter.value;
    if (q) return answer(q.choices ? { kind: 'chosen', ids: q.choices.filter(c => chosen.has(c.id)).map(c => c.id) } : { kind: 'text', text });
    const { host, session, tab } = ctx.read().state.active;
    if (panel === 'rename' && text) ctx.action(host, { op: 'edit', session, tab: target ? tab : null, edit: { kind: 'rename', name: text } });
    if (panel === 'clipboard' && text) ctx.input(target, { kind: 'paste', text });
    ctx.close();
  }
  function find() { if (term !== needle.value && ctx.request(target, { op: 'find', text: needle.value })) term = needle.value; }
  function step(older) {
    ctx.request(target, { op: 'step', older });
    needle.focus();
  }
  function update() {
    const { state, frames, target: now, phase } = ctx.read();
    if (phase === 'pair') selection = null;
    if (panel && phase === 'pair' || panel === 'question' && !current() || panel === 'find' && !same(target, now)
        || panel === 'peek' && !state?.peek && !$('preview').hidden) return ctx.close();
    if (panel === 'find') {
      const found = frames.get(JSON.stringify([target.host, target.pane]))?.screen?.found;
      $('count').textContent = !found ? '' : found[1] ? `${found[0]} of ${found[1]}` : 'No matches';
    } else if (panel === 'peek' && state?.peek) {
      target = state.peek;
      $('preview').hidden = false;
      const entry = ctx.entries('activity').find(e => e.key === JSON.stringify([target.host, target.pane]));
      const h = state.hosts?.find(x => x.id === target.host), all = t => [...(t.panes ?? []), ...(t.hidden ?? [])], has = t => all(t).some(p => p.id === target.pane);
      const s = h?.sessions?.find(x => x.tabs?.some(has)), t = s?.tabs?.find(has), p = t && all(t).find(x => x.id === target.pane);
      $('preview-title').textContent = entry ? `${entry.title} — ${entry.under} ${entry.detail}`
        : t ? `${h.label} › ${s.name} › ${t.name}${p?.program ? ` — ${p.program}` : ''}` : `${h?.label ?? target.host} › ${target.pane}`;
    } else list();
  }
  on(filter, 'input', () => list(true));
  on(needle, 'input', e => { if (!e.isComposing) find(); });
  on(needle, 'compositionend', find);
  on(root, 'click', e => {
    const b = e.target.closest('button');
    if (b === confirm) submit();
    else if (b === $('dismiss') || b?.hasAttribute('data-close') || e.target === root) ctx.close();
    else if (b?.hasAttribute('data-go')) ctx.action(target.host, { op: 'reveal', pane: target.pane });
    else if (b?.matches('[data-older],[data-newer]')) step(b.hasAttribute('data-older'));
  });
  on(doc, 'keydown', e => {
    if (!panel || e.isComposing) return;
    if (e.key === 'Escape') ctx.close();
    else if (e.target === needle && e.key === 'Enter') step(!e.shiftKey);
    else if (e.target === filter && e.key === 'Enter') {
      (!confirm.hidden && (e.ctrlKey || !active) ? confirm : active)?.click();
    } else if (e.target === filter && /^Arrow(Up|Down)$/.test(e.key)) {
      const rows = [...results.querySelectorAll('button')];
      highlight(rows[(rows.indexOf(active) + (e.key === 'ArrowDown' ? 1 : -1)) % rows.length] ?? rows.at(-1));
    } else if (e.key === 'Tab' && !sheet.hidden) {
      const nodes = [...sheet.querySelectorAll('input,button,textarea')].filter(n => !n.hidden && !n.disabled);
      nodes.at((nodes.indexOf(e.target) + (e.shiftKey ? -1 : 1)) % nodes.length)?.focus();
    } else return;
    e.preventDefault();
  });
  function notice(message, level) {
    if (pending && level === 'error') pending = filter.disabled = confirm.disabled = results.inert = false;
    const b = make('button', message, { level });
    b.onclick = () => { timers.delete(b); b.remove(); };
    $('toasts').append(b);
    if (level !== 'error') timers.set(b, setTimeout(b.onclick, 4000));
  }
  async function upload(t, batch) {
    for (const [i, file] of batch.entries()) {
      if (life.signal.aborted) return;
      const prefix = `${file.name} · ${file.size} B · ${t.host}/${t.pane}`;
      const row = make('button', `${prefix} · Pending`);
      row.onclick = () => row.remove();
      $('transfers').append(row);
      try {
        if (file.size > 16777216) throw new RangeError('Limit: 16 MiB');
        const result = await ctx.upload(t, file);
        row.textContent = `${prefix} · Queued as ${result.name}`;
        row.dataset.level = 'success';
      } catch (error) {
        row.dataset.level = 'error';
        const reason = error.status === 413 ? 'Limit: 16 MiB' : error.status === 404 ? 'Pane disappeared' : error.message;
        row.textContent = `${prefix} · ${reason} · ${batch.length - i - 1} remaining`;
        break;
      }
    }
  }
  on(files, 'cancel', ctx.close);
  on(files, 'change', () => { ctx.close(); upload(picker, [...files.files]); });
  on(doc, 'dragover', e => e.preventDefault());
  for (const event of ['drop', 'paste']) on(doc, event, e => {
    const batch = (e.dataTransfer || e.clipboardData)?.files, data = e.target.closest('canvas')?.dataset;
    if (!batch?.length || !ctx.read().target || event === 'paste' && ctx.read().busy) return;
    e.preventDefault();
    upload(data?.pane ? { host: data.host, pane: data.pane } : ctx.read().target, [...batch]);
  });
  function copied(m) {
    if (m.source === 'selection') { selection = m.text; return; }
    if (m.source === 'program' && (doc.hidden || !doc.hasFocus() || ctx.read().busy || !same(m, ctx.read().target))) return;
    ctx.open('clipboard', { host: m.host, pane: m.pane });
    $('sheet-title').textContent = 'Copy';
    filter.hidden = confirm.hidden = true;
    Object.assign(copy, { hidden: false, value: m.text });
    copy.select();
  }
  function destroy() {
    life.abort();
    for (const timer of timers.values()) clearTimeout(timer);
  }
  return { open, close, update, notice, copied, destroy };
}
