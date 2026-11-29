import { test } from 'node:test';
import assert from 'node:assert/strict';
import { validateInquiry, toPayload, TOPICS } from '../public/js/contact.js';

const ok = { name: 'Ada Lovelace', email: 'ada@example.com', company: 'Analytical', role: 'COO', topic: 'consulting', message: 'Inventory decisions come too late.', consent: true, website: '' };

test('a complete enquiry passes', () => {
  assert.deepEqual(validateInquiry(ok), []);
  assert.ok(TOPICS.includes('broadcast'));
});

test('each missing piece is reported', () => {
  const errors = validateInquiry({ ...ok, name: ' ', email: 'nope', message: 'short', consent: false, topic: 'pricing' });
  assert.equal(errors.length, 5);
});

test('payload is trimmed and carries the honeypot', () => {
  const p = toPayload({ ...ok, name: '  Ada  ', message: '  Hello there world  ' });
  assert.equal(p.name, 'Ada');
  assert.equal(p.message, 'Hello there world');
  assert.equal(p.website, '');
  assert.equal('consent' in p, false);
});
