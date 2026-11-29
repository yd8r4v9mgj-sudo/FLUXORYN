// WebSocket subscription to one run with automatic reconnect (exponential
// backoff with jitter). On reconnect the server sends hello + snapshot again,
// so the client state is rebuilt from scratch and nothing is lost.

export function backoffDelay(attempt, { base = 500, max = 10000, random = Math.random } = {}) {
  const exp = Math.min(max, base * 2 ** attempt);
  return Math.round(exp / 2 + random() * (exp / 2));
}

export class RunStream {
  /**
   * @param {string} url  ws(s)://.../ws/runs/{id}
   * @param {object} handlers { onMessage(msg), onState(state) }
   * @param {object} deps { WebSocketImpl, setTimeoutImpl, clearTimeoutImpl }
   */
  constructor(url, handlers, deps = {}) {
    this.url = url;
    this.onMessage = handlers.onMessage ?? (() => {});
    this.onState = handlers.onState ?? (() => {});
    this.WS = deps.WebSocketImpl ?? globalThis.WebSocket;
    this.setTimeout = deps.setTimeoutImpl ?? globalThis.setTimeout.bind(globalThis);
    this.clearTimeout = deps.clearTimeoutImpl ?? globalThis.clearTimeout.bind(globalThis);
    this.attempt = 0;
    this.closed = false;
    this.finished = false;
    this.ws = null;
    this.timer = null;
    this.connect();
  }

  connect() {
    if (this.closed) return;
    this.onState(this.attempt === 0 ? 'connecting' : 'reconnecting');
    let ws;
    try {
      ws = new this.WS(this.url);
    } catch {
      this.scheduleReconnect();
      return;
    }
    this.ws = ws;
    ws.onopen = () => {
      this.attempt = 0;
      this.onState('open');
    };
    ws.onmessage = (ev) => {
      let msg;
      try { msg = JSON.parse(ev.data); } catch { return; }
      if (msg.type === 'status' && ['completed', 'cancelled', 'failed'].includes(msg.status)) this.finished = true;
      if (msg.type === 'hello' && ['completed', 'cancelled', 'failed'].includes(msg.run?.status)) this.finished = true;
      this.onMessage(msg);
    };
    ws.onclose = () => {
      this.ws = null;
      if (this.closed) return;
      if (this.finished) {
        this.onState('done');
        return;
      }
      this.scheduleReconnect();
    };
    ws.onerror = () => {
      try { ws.close(); } catch { /* ignore */ }
    };
  }

  scheduleReconnect() {
    if (this.closed) return;
    const delay = backoffDelay(this.attempt++);
    this.onState('reconnecting');
    this.timer = this.setTimeout(() => this.connect(), delay);
  }

  close() {
    this.closed = true;
    if (this.timer) this.clearTimeout(this.timer);
    if (this.ws) {
      try { this.ws.close(1000, 'client closed'); } catch { /* ignore */ }
    }
    this.onState('closed');
  }
}
