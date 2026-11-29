import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fmtInt, fmtCompact, fmtPct, fmtRatio, compare, escapeHtml, timeAgo } from '../public/js/format.js';

test('number formatting', () => {
  assert.equal(fmtInt(1234.6), '1,235');
  assert.equal(fmtInt(null), '–');
  assert.equal(fmtCompact(950), '950');
  assert.equal(fmtCompact(1500), '1.5k');
  assert.equal(fmtCompact(25000), '25k');
  assert.equal(fmtCompact(3_400_000), '3.4M');
  assert.equal(fmtPct(0.9876), '98.8%');
  assert.equal(fmtRatio(2.345), '2.3×');
  assert.equal(fmtRatio(123.4), '123×');
  assert.equal(fmtRatio(null), '–');
});

test('compare: lower is better by default', () => {
  assert.deepEqual(compare(100, 60), { text: '−40.0%', good: true });
  assert.deepEqual(compare(100, 120), { text: '+20.0%', good: false });
  assert.deepEqual(compare(100, 100), { text: '±0%', good: null });
  assert.deepEqual(compare(null, 1), { text: '–', good: null });
});

test('compare: points for rates where higher is better', () => {
  assert.deepEqual(compare(0.95, 0.98, { lowerIsBetter: false, asPoints: true }), { text: '+3.0 pts', good: true });
  assert.deepEqual(compare(0.98, 0.95, { lowerIsBetter: false, asPoints: true }), { text: '−3.0 pts', good: false });
});

test('escapeHtml neutralises markup', () => {
  assert.equal(escapeHtml('<img src=x onerror="a">'), '&lt;img src=x onerror=&quot;a&quot;&gt;');
});

test('timeAgo', () => {
  const now = Date.parse('2026-01-01T12:00:00Z');
  assert.equal(timeAgo('2026-01-01T11:59:30Z', now), '30s ago');
  assert.equal(timeAgo('2026-01-01T11:00:00Z', now), '1h ago');
  assert.equal(timeAgo('2025-12-30T12:00:00Z', now), '2d ago');
});
