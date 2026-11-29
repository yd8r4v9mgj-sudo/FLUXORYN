import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ApiClient, ApiError, joinUrl, toWsUrl } from '../public/js/api.js';
import { RunStream, backoffDelay } from '../public/js/stream.js';

test('url helpers', () => {
  assert.equal(joinUrl('https://api.x/', '/api/runs'), 'https://api.x/api/runs');
  assert.equal(toWsUrl('https://api.x'), 'wss://api.x');
  assert.equal(toWsUrl('http://localhost:8080'), 'ws://localhost:8080');
});

function memoryStorage() {
  const m = new Map();
  return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v), removeItem: (k) => m.delete(k) };
}

function response(status, body) {
  return { status, ok: status >= 200 && status < 300, text: async () => (body === undefined ? '' : JSON.stringify(body)) };
}

test('ensureSession creates a guest when no token is stored, and sends bearer token', async () => {
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ url, init });
    if (url.endsWith('/api/auth/guest')) return response(201, { token: 'T1', user: { role: 'guest', display_name: 'Guest-1' } });
    return response(200, []);
  };
  const api = new ApiClient('http://api', { fetchImpl, storage: memoryStorage() });
  const user = await api.ensureSession();
  assert.equal(user.role, 'guest');
  await api.get('/api/runs');
  assert.equal(calls[1].init.headers.Authorization, 'Bearer T1');
});

test('expired token falls back to a new guest; API errors are typed', async () => {
  const storage = memoryStorage();
  storage.setItem('fluxoryn.token', 'OLD');
  const fetchImpl = async (url) => {
    if (url.endsWith('/api/auth/me')) return response(401, { error: { code: 'unauthorized', message: 'authentication required' } });
    if (url.endsWith('/api/auth/guest')) return response(201, { token: 'NEW', user: { role: 'guest' } });
    return response(422, { error: { code: 'validation_failed', message: 'validation failed', details: ['days must be between 28 and 730'] } });
  };
  const api = new ApiClient('http://api', { fetchImpl, storage });
  await api.ensureSession();
  assert.equal(storage.getItem('fluxoryn.token'), 'NEW');
  await assert.rejects(api.post('/api/runs', {}), (e) => e instanceof ApiError && e.status === 422 && e.details.length === 1);
});

test('backoff grows and is capped', () => {
  const r = () => 1;
  assert.equal(backoffDelay(0, { random: r }), 500);
  assert.equal(backoffDelay(3, { random: r }), 4000);
  assert.equal(backoffDelay(20, { random: r }), 10000);
});

class FakeWS {
  static instances = [];
  constructor(url) { this.url = url; FakeWS.instances.push(this); }
  close() { this.onclose?.(); }
}

test('RunStream reconnects until the run is finished', () => {
  FakeWS.instances = [];
  const timers = [];
  const messages = [];
  const states = [];
  const s = new RunStream('ws://x/ws/runs/1', { onMessage: (m) => messages.push(m), onState: (st) => states.push(st) }, {
    WebSocketImpl: FakeWS,
    setTimeoutImpl: (fn) => { timers.push(fn); return timers.length; },
    clearTimeoutImpl: () => {},
  });
  const first = FakeWS.instances[0];
  first.onopen();
  first.onmessage({ data: JSON.stringify({ type: 'tick', day: 0, frame: {} }) });
  first.onmessage({ data: 'not json' });
  first.onclose();
  assert.equal(timers.length, 1, 'scheduled a reconnect');
  timers[0]();
  const second = FakeWS.instances[1];
  second.onopen();
  second.onmessage({ data: JSON.stringify({ type: 'status', status: 'completed' }) });
  second.onclose();
  assert.equal(timers.length, 1, 'no reconnect after completion');
  assert.equal(messages.length, 2);
  assert.ok(states.includes('done'));
  s.close();
  assert.equal(states.at(-1), 'closed');
});
