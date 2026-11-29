// FLUXORYN UI wiring: session, scenarios, run control, live stream, playback.

import { ApiClient, joinUrl, toWsUrl } from './api.js';
import { RunState, buildParams, paramsToControls } from './series.js';
import { RunStream } from './stream.js';
import { FlowView } from './flow.js';
import { LineChart } from './charts.js';
import { fmtInt, fmtPct, fmtRatio, fmtCompact, compare, escapeHtml, timeAgo } from './format.js';

const cfg = window.FLUXORYN_CONFIG ?? {};
const API = cfg.apiBaseUrl || `${location.protocol}//${location.hostname}:8080`;
const WS = cfg.wsBaseUrl || toWsUrl(API);

const $ = (sel) => document.querySelector(sel);
const api = new ApiClient(API);
const state = new RunState();

const ECHELON_COLORS = {
  traditional: ['#D6D3CC', '#B5B1A8', '#8C8F8A', '#5E615D'],
  demand_driven: ['#C9DACA', '#9BB59C', '#5B7C68', '#3B5244'],
};

const ui = {
  meta: null,
  defaults: null,
  scenarios: [],
  selectedScenario: null,
  stream: null,
  cursor: -1,
  follow: true,
  playing: false,
  playTimer: null,
  renderQueued: false,
  lastTickAt: 0,
  tickInterval: 120,
};

let flow;
let charts;

// ---------- helpers ---------------------------------------------------------

function toast(message, isError = false) {
  const el = $('#toast');
  el.textContent = message;
  el.classList.toggle('error', isError);
  el.classList.add('show');
  clearTimeout(toast.t);
  toast.t = setTimeout(() => el.classList.remove('show'), 3500);
}

function errorText(e) {
  if (e?.details?.length) return `${e.message}:\n• ${e.details.join('\n• ')}`;
  return e?.message ?? String(e);
}

function setConn(stateName) {
  const pill = $('#conn-pill');
  const labels = { open: 'live', connecting: 'connecting…', reconnecting: 'reconnecting…', done: 'replay', closed: 'offline' };
  pill.textContent = labels[stateName] ?? stateName;
  pill.classList.toggle('on', stateName === 'open');
  pill.classList.toggle('warn', stateName === 'reconnecting' || stateName === 'connecting');
}

// ---------- session ---------------------------------------------------------

function renderUser() {
  const u = api.user;
  const btn = $('#user-btn');
  if (!u) {
    btn.textContent = 'Sign in';
  } else if (u.role === 'guest') {
    btn.textContent = `${u.display_name} · Sign in`;
  } else {
    btn.textContent = `${u.display_name}${u.role === 'admin' ? ' (admin)' : ''} · Sign out`;
  }
  $('#save-btn').disabled = !u || u.role === 'guest';
  $('#save-btn').title = $('#save-btn').disabled ? 'Sign in to save scenarios' : '';
}

function setupAuthDialog() {
  const dialog = $('#auth-dialog');
  const form = $('#auth-form');
  let mode = 'login';
  const setMode = (m) => {
    mode = m;
    $('#auth-title').textContent = m === 'login' ? 'Sign in' : 'Create account';
    $('#auth-submit').textContent = m === 'login' ? 'Sign in' : 'Create account';
    $('#auth-switch').textContent = m === 'login' ? 'Create account instead' : 'I have an account';
    $('#name-row').hidden = m === 'login';
    form.display_name.required = m === 'register';
    form.password.autocomplete = m === 'login' ? 'current-password' : 'new-password';
    $('#auth-error').textContent = '';
  };
  $('#auth-switch').addEventListener('click', () => setMode(mode === 'login' ? 'register' : 'login'));
  $('#user-btn').addEventListener('click', async () => {
    if (api.user && api.user.role !== 'guest') {
      await api.logout().catch(() => {});
      renderUser();
      toast('Signed out');
      return;
    }
    setMode('login');
    form.reset();
    dialog.showModal();
  });
  form.addEventListener('submit', async (ev) => {
    if (ev.submitter?.value === 'cancel') return;
    ev.preventDefault();
    $('#auth-error').textContent = '';
    try {
      if (mode === 'login') await api.login(form.email.value, form.password.value);
      else await api.register(form.email.value, form.password.value, form.display_name.value);
      dialog.close();
      renderUser();
      toast(`Welcome, ${api.user.display_name}`);
    } catch (e) {
      $('#auth-error').textContent = errorText(e);
    }
  });
}

// ---------- scenarios & controls --------------------------------------------

function controlValues() {
  const f = $('#controls');
  const num = (n) => Number(f[n].value);
  return {
    days: num('days'),
    seed: num('seed'),
    noise: num('noise'),
    knownPromotion: f.knownPromotion.checked,
    shockOn: f.shockOn.checked,
    shockStart: num('shockStart'),
    shockDuration: num('shockDuration'),
    shockMultiplier: num('shockMultiplier'),
    disruptionOn: f.disruptionOn.checked,
    disruptionStart: num('disruptionStart'),
    disruptionDuration: num('disruptionDuration'),
    disruptionCapacity: num('disruptionCapacity'),
    ltRetailer: num('ltRetailer'),
    ltDistributor: num('ltDistributor'),
    ltFactory: num('ltFactory'),
    ltSupplier: num('ltSupplier'),
  };
}

function applyControls(values) {
  const f = $('#controls');
  for (const [k, v] of Object.entries(values)) {
    const el = f[k];
    if (!el) continue;
    if (el.type === 'checkbox') el.checked = !!v;
    else el.value = v;
  }
  syncOutputs();
}

function syncOutputs() {
  const f = $('#controls');
  const fmt = {
    days: (v) => `${v} d`,
    noise: (v) => fmtPct(Number(v), 0),
    shockMultiplier: (v) => `×${Number(v).toFixed(1)}`,
    shockStart: (v) => `${v}`,
    shockDuration: (v) => `${v} d`,
    disruptionCapacity: (v) => fmtPct(Number(v), 0),
    disruptionStart: (v) => `${v}`,
    disruptionDuration: (v) => `${v} d`,
    speed: (v) => `${v} d/s`,
  };
  f.querySelectorAll('output[data-for]').forEach((o) => {
    const name = o.dataset.for;
    o.textContent = fmt[name] ? fmt[name](f[name].value) : f[name].value;
  });
  f.shockMultiplier.closest('fieldset').querySelectorAll('input:not([name="shockOn"])').forEach((i) => (i.disabled = !f.shockOn.checked));
  f.disruptionCapacity.closest('fieldset').querySelectorAll('input:not([name="disruptionOn"])').forEach((i) => (i.disabled = !f.disruptionOn.checked));
}

function renderScenarios() {
  const list = $('#scenario-list');
  list.innerHTML = '';
  for (const s of ui.scenarios) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'scenario';
    b.setAttribute('role', 'radio');
    b.setAttribute('aria-checked', String(ui.selectedScenario?.id === s.id));
    b.innerHTML = `<b>${escapeHtml(s.name)}</b><span>${escapeHtml(s.description)}</span>${s.is_preset ? '' : '<i class="tag">community</i>'}`;
    b.addEventListener('click', () => selectScenario(s));
    list.appendChild(b);
  }
}

function selectScenario(s) {
  ui.selectedScenario = s;
  applyControls(paramsToControls(s.params, ui.defaults));
  renderScenarios();
}

function setupControls() {
  const f = $('#controls');
  f.addEventListener('input', syncOutputs);
  $('#reset-btn').addEventListener('click', () => ui.selectedScenario && selectScenario(ui.selectedScenario));
  f.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    $('#form-error').textContent = '';
    const btn = $('#start-btn');
    btn.disabled = true;
    try {
      if (!api.user) await api.ensureSession();
      const run = await api.post('/api/runs', {
        scenario_id: ui.selectedScenario?.id ?? null,
        params: buildParams(controlValues()),
        speed: Number(f.speed.value),
        label: ui.selectedScenario?.name ?? 'Custom scenario',
      });
      watch(run.id);
      refreshRuns();
    } catch (e) {
      $('#form-error').textContent = errorText(e);
    } finally {
      btn.disabled = false;
    }
  });

  const saveDialog = $('#save-dialog');
  const saveForm = $('#save-form');
  $('#save-btn').addEventListener('click', () => {
    saveForm.reset();
    saveForm.name.value = ui.selectedScenario ? `${ui.selectedScenario.name} (variant)` : 'My scenario';
    $('#save-error').textContent = '';
    saveDialog.showModal();
  });
  saveForm.addEventListener('submit', async (ev) => {
    if (ev.submitter?.value === 'cancel') return;
    ev.preventDefault();
    try {
      const s = await api.post('/api/scenarios', {
        name: saveForm.name.value,
        description: saveForm.description.value,
        is_public: saveForm.is_public.checked,
        params: buildParams(controlValues()),
      });
      saveDialog.close();
      ui.scenarios = await api.get('/api/scenarios');
      selectScenario(ui.scenarios.find((x) => x.id === s.id) ?? s);
      toast('Scenario saved');
    } catch (e) {
      $('#save-error').textContent = errorText(e);
    }
  });
}

// ---------- runs list ---------------------------------------------------------

async function refreshRuns() {
  try {
    const runs = await api.get('/api/runs?limit=20');
    const list = $('#run-list');
    list.innerHTML = '';
    if (!runs.length) {
      list.innerHTML = '<li class="muted small">No runs yet — start the first one.</li>';
      return;
    }
    for (const r of runs) {
      const li = document.createElement('li');
      const pct = r.total_days ? Math.round((r.current_day / r.total_days) * 100) : 0;
      const live = r.status === 'running' || r.status === 'queued';
      li.innerHTML = `<button type="button" aria-current="${state.run?.id === r.id}">
          <span class="lbl">${escapeHtml(r.label || 'Run')}</span>
          <span class="badge ${escapeHtml(r.status)}">${live ? '● ' : ''}${escapeHtml(r.status)}</span>
          <span class="meta">${r.total_days} days · ${escapeHtml(timeAgo(r.created_at))}${r.summary ? ` · −${Math.round(r.summary.improvement.inventory_reduction_pct)}% stock` : ''}</span>
          ${live ? `<span class="bar"><i style="width:${pct}%"></i></span>` : ''}
        </button>`;
      li.querySelector('button').addEventListener('click', () => watch(r.id));
      list.appendChild(li);
    }
  } catch {
    /* transient; next refresh will retry */
  }
}

// ---------- watching a run ------------------------------------------------------

function watch(runId) {
  if (ui.stream) ui.stream.close();
  stopPlayback();
  state.reset(null);
  flow.reset();
  ui.cursor = -1;
  ui.follow = true;
  $('#summary').hidden = true;
  history.replaceState(null, '', `#run=${runId}`);
  ui.stream = new RunStream(joinUrl(WS, `/ws/runs/${runId}`), {
    onMessage: onStreamMessage,
    onState: setConn,
  });
}

function onStreamMessage(msg) {
  const type = state.apply(msg);
  switch (type) {
    case 'hello': {
      flow.reset();
      flow.nodeNames = state.nodes;
      ui.cursor = -1;
      ui.tickInterval = 1000 / Math.max(1, state.run.speed);
      renderEchelonLegend();
      renderHead();
      break;
    }
    case 'snapshot': {
      const n = state.available;
      if (state.isLive) {
        ui.follow = true;
        ui.cursor = n - 1;
        flow.show(state.frameAt(ui.cursor));
      } else {
        // Finished run: replay it from the start.
        ui.follow = false;
        ui.cursor = 0;
        flow.show(state.frameAt(0));
        if (n > 0) startPlayback();
      }
      queueRender();
      break;
    }
    case 'tick': {
      if (ui.follow) {
        const now = performance.now();
        if (ui.lastTickAt) ui.tickInterval = ui.tickInterval * 0.7 + (now - ui.lastTickAt) * 0.3;
        ui.lastTickAt = now;
        ui.cursor = msg.frame.day;
        flow.push(msg.frame, ui.tickInterval);
      }
      queueRender();
      break;
    }
    case 'status': {
      renderHead();
      if (msg.status === 'completed') {
        toast('Simulation complete');
        refreshRuns();
      } else if (msg.status === 'failed') {
        toast(`Run failed: ${msg.error ?? 'unknown error'}`, true);
      } else if (msg.status === 'cancelled') {
        toast('Run stopped');
        refreshRuns();
      }
      queueRender();
      break;
    }
    case 'viewers':
      renderHead();
      break;
    case 'lagged':
      toast('Connection is slow — some frames were skipped.');
      break;
    default:
      break;
  }
}

// ---------- playback (finished runs) ------------------------------------------------

function startPlayback() {
  stopPlayback();
  ui.playing = true;
  const speed = Number($('#controls').speed.value) || 12;
  const interval = 1000 / speed;
  ui.playTimer = setInterval(() => {
    if (ui.cursor >= state.available - 1) {
      stopPlayback();
      queueRender();
      return;
    }
    ui.cursor += 1;
    flow.push(state.frameAt(ui.cursor), interval);
    queueRender();
  }, interval);
  renderHead();
}

function stopPlayback() {
  ui.playing = false;
  if (ui.playTimer) clearInterval(ui.playTimer);
  ui.playTimer = null;
  renderHead();
}

function setupPlayer() {
  $('#play-btn').addEventListener('click', () => {
    if (state.isLive) {
      ui.follow = !ui.follow;
      if (ui.follow) {
        ui.cursor = state.available - 1;
        flow.show(state.frameAt(ui.cursor));
      }
    } else if (ui.playing) {
      stopPlayback();
    } else {
      if (ui.cursor >= state.available - 1) ui.cursor = 0;
      startPlayback();
    }
    renderHead();
    queueRender();
  });
  $('#scrubber').addEventListener('input', (e) => {
    stopPlayback();
    ui.follow = false;
    ui.cursor = Math.min(Number(e.target.value), state.available - 1);
    flow.show(state.frameAt(ui.cursor));
    queueRender();
  });
  $('#share-btn').addEventListener('click', async () => {
    const url = `${location.origin}${location.pathname}#run=${state.run?.id}`;
    try {
      await navigator.clipboard.writeText(url);
      toast('Link copied — anyone with it can watch this run');
    } catch {
      toast(url);
    }
  });
  $('#cancel-btn').addEventListener('click', async () => {
    if (!state.run) return;
    try {
      await api.post(`/api/runs/${state.run.id}/cancel`);
    } catch (e) {
      toast(errorText(e), true);
    }
  });
}

// ---------- rendering ------------------------------------------------------------------

function renderHead() {
  const r = state.run;
  $('#run-title').textContent = r ? r.label || 'Simulation' : 'No run selected';
  $('#run-sub').textContent = r
    ? `${r.total_days} days · ${r.speed} days/s · started ${timeAgo(r.created_at)}${r.resume_count ? ` · resumed ${r.resume_count}× after failover` : ''}`
    : 'Start a simulation or join a live run on the right.';
  const status = state.status ?? 'idle';
  const badge = $('#run-status');
  badge.textContent = status;
  badge.className = `badge ${status}`;
  const total = state.totalDays;
  const avail = state.available;
  const scrub = $('#scrubber');
  scrub.disabled = avail === 0;
  scrub.max = String(Math.max(0, total - 1));
  scrub.value = String(Math.max(0, ui.cursor));
  $('#day-label').textContent = r ? `day ${Math.max(0, ui.cursor) + (avail ? 1 : 0)} / ${total}` : 'day – / –';
  const play = $('#play-btn');
  play.disabled = avail === 0;
  play.textContent = state.isLive ? (ui.follow ? '⏸ live' : '● go live') : ui.playing ? '⏸' : '▶ replay';
  $('#share-btn').disabled = !r;
  const vp = $('#viewers-pill');
  vp.hidden = !r;
  vp.textContent = `${state.viewers} watching`;
  const canCancel = r && state.isLive && api.user && (api.user.id === r.owner_id || api.user.role === 'admin');
  $('#cancel-btn').hidden = !canCancel;
}

function queueRender() {
  if (ui.renderQueued) return;
  ui.renderQueued = true;
  requestAnimationFrame(() => {
    ui.renderQueued = false;
    render();
  });
}

function bands() {
  const p = state.run?.params ?? {};
  const out = [];
  if (p.shock) out.push({ from: p.shock.start_day, to: p.shock.start_day + p.shock.duration, color: 'rgba(155, 181, 156,0.08)' });
  if (p.disruption) out.push({ from: p.disruption.start_day, to: p.disruption.start_day + p.disruption.duration, color: 'rgba(217, 114, 107,0.08)' });
  return out;
}

function render() {
  renderHead();
  const frame = state.frameAt(ui.cursor);
  renderKpis(frame);
  const upto = Math.max(0, ui.cursor + 1);
  const xMax = Math.max(2, state.totalDays);
  const b = bands();
  for (const policy of ['traditional', 'demand_driven']) {
    const series = state.nodes.map((name, i) => ({
      name,
      color: ECHELON_COLORS[policy][i],
      values: state.orders(policy, i, upto),
      width: i === 3 ? 2.2 : 1.4,
    }));
    charts[policy].set({ series, xMax, bands: b, cursor: ui.cursor >= 0 ? ui.cursor : null });
  }
  // Re-render the first chart so both order charts share the final y-scale.
  charts.traditional.render();
  charts.inventory.set({
    xMax,
    bands: b,
    cursor: null,
    series: [
      { name: 'Traditional', color: '#8C8F8A', values: state.totalInventory('traditional', upto), width: 2 },
      { name: 'Demand-driven', color: '#5B7C68', values: state.totalInventory('demand_driven', upto), width: 2 },
    ],
  });
  charts.demand.set({ xMax, bands: b, cursor: null, series: [{ name: 'Demand', color: '#9BB59C', values: state.demand(upto), width: 1.5 }] });
  renderSummary();
}

function renderKpis(frame) {
  const set = (key, tText, dText, cmp) => {
    const card = document.querySelector(`.kpi[data-kpi="${key}"]`);
    card.querySelector('.t').textContent = tText;
    card.querySelector('.d').textContent = dText;
    const delta = card.querySelector('.delta');
    delta.textContent = cmp.text === '–' ? '–' : `Demand-driven: ${cmp.text}`;
    delta.className = `delta ${cmp.good === true ? 'good' : cmp.good === false ? 'bad' : ''}`;
  };
  if (!frame) {
    for (const k of ['fill_rate', 'avg_inventory', 'total_cost', 'bullwhip']) set(k, '–', '–', { text: '–', good: null });
    return;
  }
  const t = frame.traditional.kpi;
  const d = frame.demand_driven.kpi;
  set('fill_rate', fmtPct(t.fill_rate), fmtPct(d.fill_rate), compare(t.fill_rate, d.fill_rate, { lowerIsBetter: false, asPoints: true }));
  set('avg_inventory', fmtInt(t.avg_inventory), fmtInt(d.avg_inventory), compare(t.avg_inventory, d.avg_inventory));
  set('total_cost', fmtCompact(t.total_cost), fmtCompact(d.total_cost), compare(t.total_cost, d.total_cost));
  const tb = t.bullwhip[3];
  const db = d.bullwhip[3];
  set('bullwhip', fmtRatio(tb), fmtRatio(db), compare(tb, db));
}

function renderSummary() {
  const el = $('#summary');
  const s = state.summary;
  const atEnd = ui.cursor >= state.totalDays - 1;
  if (!s || !atEnd) {
    el.hidden = true;
    return;
  }
  const i = s.improvement;
  const parts = [];
  const pct = (v) => `${Math.abs(v).toFixed(1)}%`;
  parts.push(i.inventory_reduction_pct >= 0
    ? `held <b>${pct(i.inventory_reduction_pct)} less inventory</b>`
    : `held ${pct(i.inventory_reduction_pct)} more inventory`);
  parts.push(i.cost_reduction_pct >= 0
    ? `cost <b>${pct(i.cost_reduction_pct)} less</b>`
    : `cost ${pct(i.cost_reduction_pct)} more`);
  if (Math.abs(i.fill_rate_delta_pts) >= 0.05) {
    parts.push(`served ${Math.abs(i.fill_rate_delta_pts).toFixed(1)} pts ${i.fill_rate_delta_pts > 0 ? 'more' : 'fewer'} customers on time`);
  } else {
    parts.push('matched the traditional fill rate');
  }
  const bw = i.bullwhip_reduction_pct;
  const verdict = i.cost_reduction_pct > 0 && i.fill_rate_delta_pts > -0.5 ? 'Demand-driven wins this scenario.' : 'A close call in this scenario.';
  el.innerHTML = `<h3>${verdict}</h3>
    <p>Over ${s.days} days the DDMRP chain ${parts.join(', ')}.</p>
    ${bw !== null && bw !== undefined ? `<p>Order amplification at the supplier was <b>${Math.abs(bw).toFixed(0)}% ${bw >= 0 ? 'lower' : 'higher'}</b> — the bullwhip effect ${bw >= 0 ? 'tamed' : 'not tamed here'} by decoupling buffers.</p>` : ''}
    <p class="muted small">Same demand, same lead times, same capacity — only the planning logic differs. Try more noise or a bigger shock to see the gap widen.</p>`;
  el.hidden = false;
}

function renderEchelonLegend() {
  const el = $('#echelon-legend');
  el.innerHTML = state.nodes
    .map((n, i) => `<span><i class="sw" style="background:${ECHELON_COLORS.traditional[i]}"></i><i class="sw" style="background:${ECHELON_COLORS.demand_driven[i]}"></i>${escapeHtml(n)}</span>`)
    .join('');
}

// ---------- boot -----------------------------------------------------------------------

async function boot() {
  flow = new FlowView($('#flow'), state.nodes);
  flow.start();
  const ordersMax = () => Math.max(charts?.traditional.maxValue() ?? 0, charts?.demand_driven.maxValue() ?? 0);
  charts = {
    traditional: new LineChart($('#chart-orders-t'), { sharedMax: ordersMax }),
    demand_driven: new LineChart($('#chart-orders-d'), { sharedMax: ordersMax }),
    inventory: new LineChart($('#chart-inventory')),
    demand: new LineChart($('#chart-demand')),
  };
  setupAuthDialog();
  setupControls();
  setupPlayer();
  renderHead();
  renderKpis(null);

  try {
    const [meta] = await Promise.all([api.get('/api/meta'), api.ensureSession().catch(() => null)]);
    ui.meta = meta;
    ui.defaults = meta.defaults;
    state.nodes = meta.nodes;
    renderUser();
    ui.scenarios = await api.get('/api/scenarios');
    if (ui.scenarios.length) selectScenario(ui.scenarios[0]);
    else applyControls(paramsToControls({}, ui.defaults));
  } catch (e) {
    toast(errorText(e), true);
    $('#form-error').textContent = 'The simulation service is unreachable right now.';
  }

  refreshRuns();
  setInterval(refreshRuns, 5000);
  const m = location.hash.match(/run=([0-9a-f-]{36})/i);
  if (m) watch(m[1]);
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) refreshRuns();
  });
}

boot();
