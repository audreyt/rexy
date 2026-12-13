export { createStore };

const by = (list, id) => list?.find(item => item.id === id);
const keyOf = ({ host, pane }) => JSON.stringify([host, pane]);
const place = a => JSON.stringify([a.host, a.session, a.tab]);
const groups = ['Needs you', 'Done', 'Working', 'Idle'];
const panels = {
  'session.switch': 'sessions', 'client.palette.toggle': 'palette', 'client.sidebar.activity.toggle': 'activity',
  'client.find.open': 'find', 'pane.paste': 'clipboard', 'client.tab.rename': 'rename', 'session.rename': 'rename',
  'client.host.add': 'hosts', 'client.host.remove': 'hosts', settings: 'settings', upload: 'upload',
};
const defaults = {
  'ctrl+shift+p': 'client.palette.toggle', 'ctrl+shift+k': 'session.switch', 'ctrl+shift+f': 'client.find.open',
  'ctrl+shift+space': 'client.activity.peek', 'ctrl+shift+t': 'client.tab.new', 'ctrl+shift+d': 'pane.split.right',
  'ctrl+shift+n': 'session.new', 'ctrl+shift+c': 'pane.copy', 'ctrl+shift+v': 'pane.paste',
};

function createStore() {
  let state = null, peer = null, back, armed, prefix = [], modes = [];
  const frames = new Map(), activity = new Map(), refreshed = new Set();
  function reset() {
    state = peer = back = armed = null;
    prefix = [];
    modes = [];
    frames.clear();
    refreshed.clear();
    activity.clear();
  }
  function current() {
    const { host, session, tab, pane } = state.active, server = by(state.hosts, host);
    const tabs = by(server?.sessions, session)?.tabs ?? [], view = by(tabs, tab);
    return { host, session, tab, pane, server, tabs, view };
  }
  function receive(m) {
    if (m.type === 'hello' && m.pong === null) {
      reset();
      peer = m.peer;
    }
    if (m.rev < state?.rev) return;
    if (m.type === 'frame' && m.rev === state?.rev) {
      const k = keyOf(m);
      const prior = frames.get(k)?.seq ?? -1;
      if (m.seq > prior || m.seq === prior && !refreshed.has(k)) {
        frames.set(k, m);
        refreshed.add(k);
      }
    }
    if (m.type !== 'state') return;
    if (state && place(state.active) !== place(m.active)) back = state.active;
    if (state && keyOf(state.active) !== keyOf(m.active)) {
      prefix = [];
      modes = [];
      armed = null;
    }
    state = m;
    refreshed.clear();
    const seen = new Set(), shown = new Set();
    if (m.peek) shown.add(keyOf(m.peek));
    for (const h of m.hosts) for (const s of h.sessions) for (const t of s.tabs) {
      for (const p of [...t.panes, ...t.hidden]) {
        const target = { host: h.id, pane: p.id }, k = keyOf(target), old = activity.get(k);
        if (place(m.active) === place({ host: h.id, session: s.id, tab: t.id }) && t.panes.includes(p)) shown.add(k);
        const same = old?.p.activity === p.activity, since = same ? old.since : Date.now();
        const ack = (same && old.ack) || (keyOf(m.active) === k && ['done', 'error'].includes(p.activity));
        const rank = ({ done: 1, working: 2, idle: 3 })[ack ? 'idle' : p.activity] ?? 0;
        activity.set(k, { target, p, rank, since, ack, title: `${h.label} › ${s.name} › ${t.name}` });
        seen.add(k);
      }
    }
    for (const k of activity.keys()) if (!seen.has(k)) activity.delete(k);
    for (const k of frames.keys()) if (!shown.has(k)) frames.delete(k);
  }
  const agents = () => [...activity.values()].filter(a => a.rank !== 3 || a.p.agent)
    .sort((a, b) => a.rank - b.rank || a.since - b.since);
  function run(name, ctx, args = null, origin = 'palette') {
    const { host, session, tab, pane, server, tabs, view } = current();
    const { target, prefs, layout } = ctx.read(), last = name.split('.').at(-1);
    const send = (op, fields) => ctx.action(host, { op, ...fields });
    const ask = (op, fields) => target && ctx.request(target, { op, ...fields });
    const next = (list, id) => list.at((list.indexOf(by(list, id)) + (name.endsWith('next') ? 1 : -1)) % list.length);
    const index = tabs.indexOf(view), n = args?.index;
    if (Object.hasOwn(panels, name)) return ctx.open(panels[name], name === 'session.rename' ? null : target);
    if (name.startsWith('client.font.')) return ctx.prefer({ font: last === 'reset' ? 15 : prefs.font + (last === 'increase' ? 1 : -1) });
    if (name.startsWith('client.activity.')) {
      const list = agents().filter(a => a.rank < 2 && !view?.panes.some(p => a.target.host === host && a.p.id === p.id));
      const a = list[list.findIndex(a => state.peek && keyOf(a.target) === keyOf(state.peek)) + 1];
      if (a) return ctx.action(a.target.host, { op: last === 'next' ? 'reveal' : 'peek', pane: a.p.id });
      return state.peek ? ctx.action(state.peek.host, { op: 'peek', pane: null }) : ctx.open('activity');
    }
    if (name.startsWith('client.select.')) {
      const motion = name.slice(14).replaceAll('.', '_');
      if (last === 'start') modes.push('select');
      if (last === 'copy') modes.pop();
      const kind = ({ start: 'begin', swap: 'swap', copy: 'yank' })[motion];
      const move = motion.includes('page_') ? { kind: 'halves', count: (last === 'up' ? -1 : 1) * (motion.startsWith('half') ? 1 : 2) }
        : motion.includes('word_') ? { kind: motion.replace('long_', ''), long: motion.startsWith('long_') } : { kind: motion };
      return ask('mark', { mark: kind ? { kind } : ['chars', 'lines', 'block'].includes(last)
        ? { kind: 'stretch', shape: last } : { kind: 'move', motion: move } });
    }
    if (name.startsWith('client.scroll.') || name.startsWith('client.prompt.')) {
      const to = last === 'bottom' ? { kind: 'bottom' } : last === 'top' ? { kind: 'row', row: 0 }
        : { kind: last.startsWith('page') ? 'pages' : 'prompts', count: ['previous', 'page_up'].includes(last) ? -1 : 1 };
      return ask('scroll', { to });
    }
    if (/^pane\.(split|move|focus|resize)\./.test(name)) {
      const op = name.split('.')[1];
      return send(['focus', 'resize'].includes(op) ? `${op}_direction` : op, { pane, direction: last });
    }
    switch (name) {
      case 'client.mode.enter': return modes.push(args.name);
      case 'client.mode.exit': case 'client.mode.exit_all':
        if (modes.pop() === 'select') ask('mark', { mark: { kind: 'end' } });
        if (last === 'exit_all') modes = [];
        return;
      case 'client.sidebar.toggle': return ctx.prefer({ rail: !prefs.rail });
      case 'fit': return ctx.subscribe(['desktop', 'unfolded'].includes(layout.posture) ? 'tab' : 'active', true);
      case 'client.host.next': case 'client.host.previous': {
        const h = next(state.hosts.filter(h => h.connected && h.sessions.length), host);
        return h && ctx.action(h.id, { op: 'select_session', session: h.selectedSession ?? h.sessions[0].id });
      }
      case 'session.new': return send('create_session', { name: null });
      case 'session.refresh': return send('reconnect');
      case 'session.next': case 'session.previous': return send('select_session', { session: next(server.sessions, session).id });
      case 'session.select': return args.window_id ? send('select_tab', { session: args.session_id, tab: args.window_id })
        : send('select_session', { session: args.session_id });
      case 'client.tab.new': return send('create_tab', { session });
      case 'client.tab.back': return back && ctx.action(back.host, { op: 'select_tab', session: back.session, tab: back.tab });
      case 'client.tab.previous': case 'client.tab.next': case 'client.tab.goto': {
        const t = last === 'goto' ? tabs.at(n > 0 ? n - 1 : n) : next(tabs, tab);
        return t && send('select_tab', { session, tab: t.id });
      }
      case 'client.tab.move.backward': case 'client.tab.move.forward':
        return send('edit', { session, tab, edit: { kind: 'move_before', before: tabs[index + (last === 'forward' ? 2 : -1)]?.id ?? null } });
      case 'client.tab.close': case 'pane.close': {
        const tile = name === 'pane.close', item = tile ? by(view.panes, pane) : view;
        const id = JSON.stringify([host, name, item.id]);
        if (!item.idle && !(armed?.id === id && Date.now() < armed.until)) {
          armed = { id, until: Date.now() + 4000 };
          return ctx.notice(tile ? 'Close?' : 'Close tab?', 'warning');
        }
        armed = null;
        return tile ? send('close_pane', { pane }) : send('edit', { session, tab, edit: { kind: 'close' } });
      }
      case 'pane.focus_previous': case 'pane.focus_next': return send('focus', { pane: next(view.panes, pane).id });
      case 'pane.balance': case 'client.float.new': return send(last === 'new' ? 'new_float' : 'balance', { session, tab });
      case 'client.pane.to_new_tab': return send('move_pane', { pane, tab: null });
      case 'client.float.toggle': return send('toggle_floats', { pane });
      case 'client.pane.float': return send('toggle_float', { pane });
      case 'pane.zoom': case 'client.pane.copy_all': return send(last, { pane });
      case 'pane.copy': case 'pane.select_all': return ask(last);
      case 'client.find.next': case 'client.find.previous': return ask('step', { older: last === 'previous' });
      default: if (byName(state.keymap.actions, name)) send('perform', { name, args, origin, pane });
    }
  }
  const byName = (items, name) => items.find(item => item.name === name);
  function entries(panel, ctx) {
    if (!state) return [];
    const { host, session, tab } = current(), { prefs } = ctx.read(), stamp = state.active;
    const places = [], commands = [], settings = [];
    const row = (key, group, title, run, under = '', detail = '', terms = []) =>
      ({ key, group, title, under, detail, terms: [title, under, key, ...terms], enabled: true, run });
    if (panel === 'clipboard' || panel === 'rename') return [];
    if (panel === 'hosts') return state.hosts.map(h => row(h.id, 'Hosts', h.label, () => {
      const current = by(state.hosts, h.id);
      if (current?.sessions.length) ctx.action(h.id, { op: 'select_session', session: current.selectedSession ?? current.sessions[0].id });
      else if (current) ctx.action(h.id, { op: 'reconnect' });
    }, h.status));
    if (panel === 'activity') {
      const previews = [...activity.values()].filter(a => keyOf(a.target) !== keyOf(stamp)).map(({ target, p, title }) =>
        row(`peek:${keyOf(target)}`, 'Peek', p.title || p.program || p.id, () => activity.has(keyOf(target)) &&
          ctx.action(target.host, { op: 'peek', pane: target.pane }), title));
      return agents().map(({ target, p, rank, title, since }) => {
        const age = Math.floor((Date.now() - since) / 60000);
        const ago = age < 1 ? 'now' : age < 60 ? `${age}m` : age < 1440 ? `${Math.floor(age / 60)}h` : `${Math.floor(age / 1440)}d`;
        return row(keyOf(target), groups[rank], title, () => activity.has(keyOf(target)) && ctx.action(target.host,
          { op: 'reveal', pane: p.id }), p.message || p.title || p.program, p.progress == null ? ago : `${p.progress}%`);
      }).concat(previews);
    }
    for (const h of state.hosts) for (const s of h.sessions) {
      const currentSession = h.id === host && s.id === session;
      const select = t => () => {
        const present = by(by(state?.hosts, h.id)?.sessions, s.id);
        if (present && (!t || by(present.tabs, t.id))) ctx.action(h.id, t ? { op: 'select_tab', session: s.id, tab: t.id }
          : { op: 'select_session', session: s.id });
      };
      if (panel !== 'tabs') places.push(row(JSON.stringify([h.id, s.id]), h.label, s.name, select(), '', currentSession ? 'Current' : ''));
      if (currentSession || panel === 'palette') s.tabs.forEach((t, i) => places.push(row(JSON.stringify([h.id, s.id, t.id]),
        currentSession ? 'Tabs' : 'Other tabs', t.name, select(t), currentSession ? '' : `${h.label} › ${s.name}`,
        currentSession && i < 9 ? `Alt+${i + 1}` : '', t.panes.flatMap(p => [p.title, p.program]))));
    }
    if (['tabs', 'sessions'].includes(panel)) return places;
    for (const [pref, names] of Object.entries({ posture: ['Auto', 'Cover', 'Unfolded', 'Tabletop', 'Desktop'],
      theme: ['Rexy Dark', 'True AMOLED Black', 'Rexy Light'], network: ['LAN, then WARP', 'LAN', 'WARP'] }))
      names.forEach((title, i) => {
        const value = { theme: ['dark', 'amoled', 'light'], network: ['auto', 'lan', 'warp'] }[pref]?.[i]
          ?? (i ? title.toLowerCase() : null);
        settings.push(row(`${pref}:${value}`, { posture: 'Posture', theme: 'Theme', network: 'Network' }[pref], title,
          () => ctx.prefer({ [pref]: value }), '', prefs[pref] === value ? 'Selected' : ''));
      });
    if (panel === 'settings') return settings;
    const extra = { settings: 'Settings', upload: 'Upload', fit: 'Fit here', 'client.find.open': 'Find',
      'pane.paste': 'Paste', 'pane.copy': 'Copy', 'client.sidebar.activity.toggle': 'Activity', 'client.activity.peek': 'Peek' };
    const map = state.keymap;
    for (const { name, title } of [...Object.entries(extra).map(([name, title]) => ({ name, title })), ...map.commands, ...map.actions]) {
      if (!title || commands.some(c => c.key === name) || /mode\.|\.goto|session.select|pane.send_key|palette.toggle/.test(name)) continue;
      if (name.startsWith('client.select.') && !name.endsWith('start') && !modes.includes('select')) continue;
      if (!tab && !name.startsWith('session.') || name === 'client.tab.back' && !back) continue;
      const hint = map.bindings.find(b => b.action === name && !b.mode)?.keys.join(' ') ?? '';
      commands.push(row(name, 'Commands', title, () => state && place(state.active) === place(stamp) &&
        keyOf(state.active) === keyOf(stamp) && run(name, ctx), '', hint));
    }
    return [...commands, ...settings, ...(panel === 'palette' ? places : [])];
  }
  function shortcut(event, ctx) {
    if (!state || event.isComposing || ctx.read().busy) return 'pass';
    const { key, code, ctrlKey, altKey, metaKey, shiftKey, repeat } = event, map = state.keymap;
    const mods = `${ctrlKey ? 'ctrl+' : ''}${altKey ? 'alt+' : ''}${shiftKey ? 'shift+' : ''}${metaKey ? 'cmd+' : ''}`;
    const logical = mods + (key === 'Escape' ? 'esc' : key === ' ' || key === 'Spacebar' || !key && code === 'Space' ? 'space' : key.toLowerCase().replace(/^arrow/, ''));
    const physical = `${mods}[${code}]`, matches = k => k === logical || k === physical;
    const invoke = (action, args) => {
      if (!repeat || byName([...map.commands, ...map.actions], action)?.repeats) run(action, ctx, args, 'key');
      return 'handled';
    };
    const held = prefix;
    prefix = [];
    if (key === 'Escape' && held.length) return 'handled';
    if (key === 'Escape' && modes.length) return invoke('client.mode.exit');
    if (!modes.length && /^ctrl\+[cxv+=0-]$/.test(logical)) return 'pass';
    for (const mode of [...modes].reverse().concat(null)) {
      const hits = map.bindings.filter(b => b.mode === mode && held.every((k, i) => k === b.keys[i]) && matches(b.keys[held.length]));
      const hit = hits[0], spec = byName(map.modes, mode);
      if (hit && hit.keys.length > held.length + 1) {
        prefix = hit.keys.slice(0, held.length + 1);
        ctx.notice(hits.map(b => b.keys[prefix.length]).slice(0, 18).join(' · '), 'info');
        return 'handled';
      }
      if (hit) return hit.action === 'client.key.forward' ? held : invoke(hit.action, hit.args);
      if (held.length) continue;
      if (mode === 'select' || spec?.exclusive || spec?.blocked.some(keys => matches(keys[0]))) return 'handled';
    }
    if (held.length) return shortcut(event, ctx);
    if (metaKey && shiftKey && (code === 'BracketLeft' || key === '[' || key === '{')) return invoke('client.tab.previous');
    if (metaKey && shiftKey && (code === 'BracketRight' || key === ']' || key === '}')) return invoke('client.tab.next');
    if (ctrlKey && key === 'Tab') return invoke(shiftKey ? 'client.tab.previous' : 'client.tab.next');
    const digit = Number(code?.match(/^Digit([1-9])$/)?.[1] ?? key);
    if ((metaKey || altKey) && digit >= 1 && digit <= 9) return invoke('client.tab.goto', { index: digit === 9 ? -1 : digit });
    if (/^ctrl\+alt\+(up|down|left|right)$/.test(logical)) return invoke(`pane.focus.${logical.slice(9)}`);
    return defaults[logical] ? invoke(defaults[logical]) : 'pass';
  }
  return { receive, read: () => ({ state, peer, frames }), entries, shortcut, reset };
}
