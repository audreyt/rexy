export { createTransport };

function failure(status, code, message) {
  return Object.assign(new Error(message), { status, code });
}

function createTransport({ onMessage, onPhase, onError }) {
  const encode = new TextEncoder(), life = new AbortController();
  let phase, socket, generation = 0, session, attempts = 0, serial = 0;
  let retry, heartbeat, deadline, pending, peer, maxBytes = 65536;
  const visible = () => !globalThis.document?.hidden;
  function change(next) {
    if (next !== phase) onPhase(phase = next);
  }
  function clearPing() {
    clearInterval(heartbeat);
    clearTimeout(deadline);
    pending = null;
  }
  function end() {
    generation++;
    clearTimeout(retry);
    clearPing();
    session?.abort();
    socket?.close();
    socket = peer = null;
  }
  function unpair() {
    end();
    change('pair');
  }
  async function http(path, options = {}, timeout = 15000) {
    const signal = AbortSignal.any([session.signal, AbortSignal.timeout(timeout), ...options.signal ? [options.signal] : []]);
    try {
      const response = await fetch(path, { ...options, signal, credentials: 'same-origin', cache: 'no-store', redirect: 'error' });
      signal.throwIfAborted();
      if (response.ok) return response;
      const { status } = response;
      const body = await response.json().catch(() => null);
      signal.throwIfAborted();
      if (status === 401) unpair();
      throw failure(status, body?.error?.code ?? 'internal', body?.error?.message ?? `Request failed (${status})`);
    } catch (error) {
      if (error.name === 'AbortError' || error.status != null) throw error;
      throw failure(0, 'disconnected', 'Cannot reach Rexy');
    }
  }
  async function api(path, options) {
    return (await http(path, options)).json();
  }
  async function upload({ host, pane }, file) {
    if (file.size > 16777216) throw failure(413, 'too_large', 'Upload limit: 16 MiB (16,777,216 bytes)');
    const name = file.name;
    if (!name || /[\\/\x00-\x1f\x7f]/.test(name) || /^\.{1,2}$/.test(name) || encode.encode(name).length > 255) {
      throw failure(400, 'bad_request', 'Invalid file name');
    }
    const query = `host=${encodeURIComponent(host)}&pane=${encodeURIComponent(pane)}&name=${encodeURIComponent(name)}`;
    const result = await http(`/api/upload?${query}`, {
      method: 'POST', headers: { 'Content-Type': 'application/octet-stream' }, body: file,
    }, 70000);
    return result.json();
  }
  async function picture({ host, pane }, id, signal) {
    const path = [host, pane, id].map(encodeURIComponent).join('/');
    const result = await http(`/api/picture/${path}`, { signal });
    const width = Number(result.headers.get('X-Rexy-Width')), height = Number(result.headers.get('X-Rexy-Height'));
    const bytes = 4 * width * height;
    if (![width, height].every(n => Number.isInteger(n) && n > 0) || bytes > 67108864) {
      throw failure(400, 'bad_request', 'Invalid picture dimensions');
    }
    const rgba = new Uint8ClampedArray(await result.arrayBuffer());
    if (rgba.length !== bytes) throw failure(400, 'bad_request', 'Incomplete picture');
    return { width, height, rgba };
  }
  function send(message) {
    try {
      if (phase !== 'live' || socket?.readyState !== 1) throw failure(0, 'disconnected', 'Not Connected');
      if (socket.bufferedAmount > 262144) throw failure(0, 'busy', 'Connection busy');
      const text = JSON.stringify({ ...message, id: ++serial });
      if (encode.encode(text).length > maxBytes) throw failure(413, 'too_large', 'Message exceeds 64 KiB. Use Upload instead.');
      socket.send(text);
      return true;
    } catch (error) {
      onError(error.message);
      return false;
    }
  }
  function pulse() {
    clearPing();
    if (!visible() || phase !== 'live') return;
    heartbeat = setInterval(() => {
      if (!send({ type: 'ping' })) return;
      pending = serial;
      deadline = setTimeout(() => socket?.close(), 10000);
    }, 20000);
  }
  function retryLater() {
    end();
    change('offline');
    const delay = Math.min(15000, 500 * 2 ** attempts++);
    retry = setTimeout(recover, delay * (.8 + .4 * Math.random()));
  }
  function recover() {
    if (phase === 'offline' && !life.signal.aborted) start().catch(report);
  }
  function report(error) {
    if (error.name !== 'AbortError' && error.status !== 401) onError(error.message);
  }
  function connect(epoch) {
    const url = new URL('/ws', location.href);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(url.href);
    socket = ws;
    serial = 0;
    deadline = setTimeout(() => ws.close(), 15000);
    ws.onclose = () => {
      if (epoch === generation) retryLater();
    };
    ws.onerror = () => {
      if (epoch === generation) ws.close();
    };
    ws.onmessage = event => {
      if (epoch !== generation) return;
      let m;
      try {
        m = JSON.parse(event.data);
      } catch {
        onError('Invalid server response');
        return ws.close();
      }
      if (m.type === 'hello') {
        if (m.version !== 1) {
          onError('Unsupported Rexy protocol');
          return ws.close();
        }
        if (m.pong !== null) {
          if (m.peer !== peer || m.pong !== pending) return;
          clearTimeout(deadline);
          pending = null;
        } else {
          peer = m.peer;
          maxBytes = Math.min(65536, m.maxMessageBytes);
        }
      }
      if (!peer) return;
      if (m.type === 'error' && m.code === 'unauthorized') return unpair();
      onMessage(m);
      if (m.type === 'state' && phase !== 'live') {
        attempts = 0;
        change('live');
        pulse();
      }
    };
  }
  // `credential` is the bridge's { token }, or the { pass } another of its addresses gave.
  async function start(credential = null) {
    if (life.signal.aborted) return;
    end();
    const epoch = generation;
    session = new AbortController();
    change('connecting');
    try {
      if (credential !== null) {
        await http('/api/auth', {
          method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(credential),
        });
      } else {
        const snapshot = await (await http('/api/state')).json();
        if (epoch === generation && !attempts) onMessage(snapshot);
      }
      if (epoch === generation) connect(epoch);
    } catch (error) {
      if (epoch === generation) {
        if (error.status && error.status < 500) unpair();
        else retryLater();
      }
      if (credential === null && error.status === 401) return;
      throw error;
    }
  }
  globalThis.window?.addEventListener('online', recover, { signal: life.signal });
  globalThis.document?.addEventListener('visibilitychange', () => {
    if (visible()) recover();
    if (phase === 'live') pulse();
  }, { signal: life.signal });
  function stop() {
    life.abort();
    end();
  }
  return { start, pair: start, send, api, upload, picture, stop };
}
