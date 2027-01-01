// The page's key, the second half of a browser's sign-in on this PC: sent with
// requests to the API only, in a link's address only there, and as the live
// connection's second subprotocol.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { keyed, liveProtocols, toApi, withKey } from '../js/lib/page-key.js';

const HERE = 'http://127.0.0.1:7733/#/fans';
const KEY = `${'0'.repeat(24)}.${'a'.repeat(64)}`;

test('the key goes to this service’s API and nowhere else', async () => {
  assert.equal(toApi('/api/devices', HERE), true);
  assert.equal(toApi('http://127.0.0.1:7733/api/live', HERE), true);
  assert.equal(toApi('http://127.0.0.1:8080/api/devices', HERE), false, 'another port');
  assert.equal(toApi('/js/main.js', HERE), false);
  assert.equal(toApi('https://github.com/api/x', HERE), false);
  /** @type {any[]} */
  const sent = [];
  const fetchNow = /** @type {any} */ (async (/** @type {any} */ input, /** @type {any} */ init) => { sent.push([input, init]); return new Response('{}'); });
  const f = withKey(fetchNow, () => KEY, () => HERE);
  await f('/api/devices', { method: 'POST', headers: { 'Content-Type': 'application/json' } });
  assert.equal(sent[0][1].headers.get('X-Candela-Key'), KEY);
  assert.equal(sent[0][1].headers.get('Content-Type'), 'application/json');
  assert.equal(sent[0][1].method, 'POST');
  await f('http://127.0.0.1:8080/api/devices');
  assert.equal(sent[1][1], undefined, 'nothing added for another port');
  await withKey(fetchNow, () => '', () => HERE)('/api/devices');
  assert.equal(sent[2][1], undefined, 'no key, nothing added');
});

test('a link to the API carries the key in its address; the live connection as a subprotocol', () => {
  assert.equal(keyed('/api/setup/backups/a.candela-setup', KEY, HERE), `/api/setup/backups/a.candela-setup?candela_key=${KEY}`);
  assert.equal(keyed('/api/history/export?from=1', KEY, HERE), `/api/history/export?from=1&candela_key=${KEY}`);
  assert.equal(keyed('/api/x', '', HERE), '/api/x');
  assert.equal(keyed('blob:http://127.0.0.1:7733/1', KEY, HERE), 'blob:http://127.0.0.1:7733/1');
  assert.deepEqual(liveProtocols(KEY), ['candela', `candela-key.${KEY}`]);
  assert.equal(liveProtocols(''), undefined, 'a browser without a key offers none');
});
