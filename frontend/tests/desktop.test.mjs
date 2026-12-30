import assert from 'node:assert/strict';
import { test } from 'node:test';
import { describe, qrPath } from '../desktop/ui/view.js';

const base = { paused: false, phone: null, input: { status: 'ready', message: '' }, addresses: ['10.0.0.2'], code: null, devices: [] };
const view = (changes, error) => describe({ ...base, ...changes }, error);

test('the most urgent problem is shown first', () => {
  const code = { pin: '123456' };
  assert.equal(describe(null, 'port is taken').action, 'retry');
  assert.equal(view({ paused: true, code }).action, 'resume');
  assert.equal(view({ input: { status: 'pending' }, code }).code, undefined);
  assert.equal(view({ input: { status: 'unavailable', message: 'no portal' } }).text, 'no portal');
  assert.match(view({ addresses: [] }).title, /hotspot/);
});

test('a code stays visible while another phone is connected', () => {
  const v = view({ code: { pin: '123456' }, phone: 'A' });
  assert.equal(v.code, true);
  assert.equal(v.state, 'connected');
});

test('an older server without input details still works', () => {
  assert.equal(view({ input: null, phone: 'A' }).state, 'connected');
});

test('pairing is offered only when nothing is paired', () => {
  assert.equal(view({}).action, 'pair');
  assert.equal(view({ devices: [{}] }).action, undefined);
});

test('the QR path covers exactly the dark modules', () => {
  assert.equal(qrPath({ size: 3, modules: '110001000' }), 'M0 0h2v1h-2zM2 1h1v1h-1z');
});
