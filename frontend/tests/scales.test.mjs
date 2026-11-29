import { test } from 'node:test';
import assert from 'node:assert/strict';
import { niceScale, linear, lerp, clamp } from '../public/js/scales.js';

test('niceScale produces round ticks covering the range', () => {
  const s = niceScale(0, 437, 5);
  assert.equal(s.min, 0);
  assert.ok(s.max >= 437);
  assert.ok([50, 100, 200].includes(s.step));
  assert.equal(s.ticks[0], 0);
  assert.equal(s.ticks.at(-1), s.max);
});

test('niceScale handles degenerate input', () => {
  assert.ok(niceScale(0, 0).max > 0);
  assert.ok(niceScale(5, 5).max > 5);
  assert.deepEqual(niceScale(NaN, 1).ticks.length, 5);
});

test('linear, lerp, clamp', () => {
  const f = linear(0, 10, 100, 200);
  assert.equal(f(5), 150);
  assert.equal(lerp(0, 10, 0.25), 2.5);
  assert.equal(lerp(0, 10, 2), 10);
  assert.equal(clamp(-1, 0, 1), 0);
});
