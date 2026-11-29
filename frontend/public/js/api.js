// REST client with token handling. `fetchImpl` and `storage` are injectable for tests.

export class ApiError extends Error {
  constructor(status, code, message, details = []) {
    super(message);
    this.status = status;
    this.code = code;
    this.details = details;
  }
}

const TOKEN_KEY = 'fluxoryn.token';

function safeStorage(storage) {
  return {
    get(k) {
      try { return storage?.getItem(k) ?? null; } catch { return null; }
    },
    set(k, v) {
      try { storage?.setItem(k, v); } catch { /* storage unavailable */ }
    },
    remove(k) {
      try { storage?.removeItem(k); } catch { /* storage unavailable */ }
    },
  };
}

export function joinUrl(base, path) {
  return `${String(base).replace(/\/+$/, '')}/${String(path).replace(/^\/+/, '')}`;
}

/** http(s)://host -> ws(s)://host */
export function toWsUrl(httpUrl) {
  return String(httpUrl).replace(/^http(s?):\/\//i, (_m, s) => `ws${s}://`);
}

export class ApiClient {
  constructor(baseUrl, { fetchImpl = globalThis.fetch?.bind(globalThis), storage = globalThis.localStorage } = {}) {
    this.baseUrl = baseUrl;
    this.fetch = fetchImpl;
    this.store = safeStorage(storage);
    this.token = this.store.get(TOKEN_KEY);
    this.user = null;
  }

  setToken(token) {
    this.token = token;
    if (token) this.store.set(TOKEN_KEY, token);
    else this.store.remove(TOKEN_KEY);
  }

  async request(method, path, body) {
    const headers = { Accept: 'application/json' };
    if (body !== undefined) headers['Content-Type'] = 'application/json';
    if (this.token) headers.Authorization = `Bearer ${this.token}`;
    let res;
    try {
      res = await this.fetch(joinUrl(this.baseUrl, path), {
        method,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
      });
    } catch (e) {
      throw new ApiError(0, 'network', 'Cannot reach the FLUXORYN API. Check your connection.');
    }
    if (res.status === 204) return null;
    let data = null;
    const text = await res.text();
    if (text) {
      try { data = JSON.parse(text); } catch { data = { error: { message: text } }; }
    }
    if (!res.ok) {
      const err = data?.error ?? {};
      throw new ApiError(res.status, err.code ?? 'error', err.message ?? `Request failed (${res.status})`, err.details ?? []);
    }
    return data;
  }

  get(path) { return this.request('GET', path); }
  post(path, body = {}) { return this.request('POST', path, body); }
  put(path, body) { return this.request('PUT', path, body); }
  del(path) { return this.request('DELETE', path); }

  /** Restores the session, or creates a guest identity when none is valid. */
  async ensureSession() {
    if (this.token) {
      try {
        this.user = await this.get('/api/auth/me');
        return this.user;
      } catch (e) {
        if (e.status !== 401) throw e;
        this.setToken(null);
      }
    }
    const res = await this.post('/api/auth/guest');
    this.setToken(res.token);
    this.user = res.user;
    return this.user;
  }

  async login(email, password) {
    const res = await this.post('/api/auth/login', { email, password });
    this.setToken(res.token);
    this.user = res.user;
    return this.user;
  }

  async register(email, password, displayName) {
    const res = await this.post('/api/auth/register', { email, password, display_name: displayName });
    this.setToken(res.token);
    this.user = res.user;
    return this.user;
  }

  async logout() {
    this.setToken(null);
    this.user = null;
    return this.ensureSession();
  }
}
