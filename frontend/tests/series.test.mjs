import { test } from 'node:test';
import assert from 'node:assert/strict';
import { RunState, buildParams, paramsToControls } from '../public/js/series.js';

const node = (order) => ({ on_hand: 10, backlog: 0, on_order: 0, demand_in: 5, shipped: 5, received: 5, order });
const frame = (day) => ({
  day,
  demand: 100 + day,
  traditional: { nodes: [node(day), node(1), node(2), node(3)], kpi: {} },
  demand_driven: { nodes: [node(0), node(1), node(2), node(3)], kpi: {} },
});

test('applies hello, snapshot, ticks and status', () => {
  const s = new RunState();
  s.apply({ type: 'hello', run: { id: 'r', status: 'running', total_days: 10, speed: 5 }, nodes: ['A', 'B', 'C', 'D'], viewers: 2 });
  assert.equal(s.viewers, 2);
  assert.deepEqual(s.nodes, ['A', 'B', 'C', 'D']);
  s.apply({ type: 'snapshot', frames: [frame(0), frame(1), frame(2)] });
  assert.equal(s.available, 3);
  s.apply({ type: 'tick', day: 4, frame: frame(4) });
  assert.equal(s.available, 3, 'gap at day 3 stops the contiguous count');
  s.apply({ type: 'tick', day: 3, frame: frame(3) });
  assert.equal(s.available, 5);
  assert.deepEqual(s.orders('traditional', 0, 5), [0, 1, 2, 3, 4]);
  assert.deepEqual(s.demand(2), [100, 101]);
  assert.equal(s.totalInventory('demand_driven', 1)[0], 40);
  s.apply({ type: 'status', status: 'completed', summary: { days: 5 } });
  assert.equal(s.isLive, false);
  assert.equal(s.summary.days, 5);
  s.apply({ type: 'viewers', count: 7 });
  assert.equal(s.viewers, 7);
});

test('duplicate frames are idempotent', () => {
  const s = new RunState();
  s.addFrames([frame(0), frame(0), frame(1)]);
  assert.equal(s.available, 2);
});

const defaults = {
  days: 180, seed: 42, noise_cv: 0.2, known_promotion: false,
  shock: { start_day: 60, duration: 14, multiplier: 1.6 }, disruption: null,
  lead_times: { retailer: 2, distributor: 4, factory: 6, supplier: 10 },
};

test('controls round-trip through params', () => {
  const c = paramsToControls({ days: 120, shock: null, lead_times: { supplier: 20 } }, defaults);
  assert.equal(c.days, 120);
  assert.equal(c.shockOn, false);
  assert.equal(c.ltSupplier, 20);
  assert.equal(c.ltRetailer, 2);
  const p = buildParams(c);
  assert.equal(p.shock, null);
  assert.deepEqual(p.lead_times, { retailer: 2, distributor: 4, factory: 6, supplier: 20 });
});

test('buildParams keeps events inside the horizon', () => {
  const c = paramsToControls({ days: 56 }, defaults);
  c.shockStart = 200;
  const p = buildParams(c);
  assert.ok(p.shock.start_day < p.days);
});
