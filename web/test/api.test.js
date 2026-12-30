import { test, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { api, ApiError, apiMaybe, TIMEOUT, unanswered, whenPairingNeeded } from '../js/lib/api.js';

const realFetch = globalThis.fetch;
afterEach(() => { globalThis.fetch = realFetch; });

/** A fetch that answers `status` with `body` (a string or JSON). */
const answer = (status, body, statusText = '') => async (path, opts) => {
  answer.last = { path, opts };
  return new Response(typeof body === 'string' ? body : JSON.stringify(body), { status, statusText });
};

test('JSON in, JSON out', async () => {
  globalThis.fetch = answer(200, { ok: true });
  assert.deepEqual(await api.put('/api/x', { a: 1 }), { ok: true });
  assert.equal(answer.last.opts.method, 'PUT');
  assert.equal(answer.last.opts.headers['Content-Type'], 'application/json');
  assert.equal(answer.last.opts.body, '{"a":1}');
  globalThis.fetch = answer(200, '');
  assert.equal(await api.get('/api/x'), null);
});

test('a file comes with its headers, and an error in place of one is told', async () => {
  globalThis.fetch = async () => new Response(new Uint8Array([0x50, 0x4b, 3, 4]), { headers: { 'x-candela-signature': 'AB' } });
  const { blob, headers } = await api.post('/api/packs/export', {}, { file: true });
  assert.deepEqual([...new Uint8Array(await blob.arrayBuffer()), headers.get('x-candela-signature')], [0x50, 0x4b, 3, 4, 'AB']);
  globalThis.fetch = answer(400, { error: 'give the pack a name' });
  await assert.rejects(api.post('/api/packs/export', {}, { file: true }), /give the pack a name/);
});

test('a file is sent as it is', async () => {
  globalThis.fetch = answer(200, { import: 'x' });
  const file = new Blob([new Uint8Array([0x50, 0x4b, 3, 4])]);
  assert.deepEqual(await api.post('/api/themes/import?name=a.vsix', file), { import: 'x' });
  assert.equal(answer.last.opts.headers['Content-Type'], 'application/octet-stream');
  assert.equal(answer.last.opts.body, file);
});

test('errors carry the service’s words, or say the endpoint is missing', async () => {
  globalThis.fetch = answer(400, { error: 'bad fan', needs_replace: true });
  await assert.rejects(api.post('/api/x', {}), (e) => e instanceof ApiError && e.message === 'bad fan' && e.status === 400 && !e.missing && e.data.needs_replace === true);
  globalThis.fetch = answer(404, '');
  await assert.rejects(api.get('/api/new'), (e) => e.missing && /does not support/.test(e.message));
  globalThis.fetch = answer(404, { error: 'no device x' });
  await assert.rejects(api.get('/api/devices/x'), (e) => !e.missing && e.message === 'no device x');
  globalThis.fetch = answer(500, '', 'Internal Server Error');
  await assert.rejects(api.get('/api/x'), (e) => e.message === 'The service answered 500 Internal Server Error');
  globalThis.fetch = async () => { throw new TypeError('Failed to fetch'); };
  await assert.rejects(api.get('/api/x'), (e) => e.status === 0 && !e.timeout && /Can't reach/.test(e.message));
});

test('a request that gets no answer times out with a clear message', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  globalThis.fetch = (path, opts) => new Promise((_, reject) => {
    opts.signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')));
  });
  const slow = api.get('/api/slow');
  t.mock.timers.tick(TIMEOUT);
  await assert.rejects(slow, (e) => e.timeout === true && e.message === "The Candela service didn't answer within 15 s.");
  const longer = api.post('/api/update/install', undefined, { timeout: 120000 });
  t.mock.timers.tick(TIMEOUT);
  let settled = false;
  longer.catch(() => {}).finally(() => { settled = true; });
  await Promise.resolve();
  assert.equal(settled, false, 'long operations get longer');
  t.mock.timers.tick(120000 - TIMEOUT);
  await assert.rejects(longer, (e) => e.timeout && /120 s/.test(e.message));
});

test('a request nobody waits for any more ends at once, and that is no timeout', async () => {
  /** Whether the browser was told to drop it. */
  let dropped = false;
  globalThis.fetch = (path, opts) => new Promise((_, reject) => {
    opts.signal.addEventListener('abort', () => { dropped = true; reject(new DOMException('aborted', 'AbortError')); });
  });
  const wait = new AbortController();
  const long = api.post('/api/hotkeys/heard', { seconds: 60 }, { timeout: 70000, signal: wait.signal });
  wait.abort();
  await assert.rejects(long, (e) => e instanceof ApiError && !e.timeout && e.status === 0);
  assert.ok(dropped);
});

test('apiMaybe remembers endpoints this service lacks', async () => {
  let calls = 0;
  globalThis.fetch = async () => { calls++; return new Response('', { status: 404 }); };
  assert.equal(await apiMaybe('/api/lcds-maybe'), null);
  assert.equal(await apiMaybe('/api/lcds-maybe'), null);
  assert.equal(calls, 1);
  globalThis.fetch = answer(503, { error: 'busy' });
  await assert.rejects(apiMaybe('/api/other'), /busy/);
});

test('a browser on another computer is asked to pair, once per refusal', async () => {
  let asked = 0;
  whenPairingNeeded(() => { asked++; });
  globalThis.fetch = answer(401, { error: 'pair this browser with Candela first', pairing: true });
  await assert.rejects(api.get('/api/status'), (e) => e.pairing === true && e.status === 401 && /pair this browser/.test(e.message));
  assert.equal(asked, 1);
  // Other refusals aren't about pairing: a wrong code, a guard on this PC.
  globalThis.fetch = answer(401, { error: 'that isn’t the pairing code' });
  await assert.rejects(api.post('/api/pair', { code: 'x' }), (e) => e.pairing === false && e.status === 401);
  globalThis.fetch = answer(403, { error: 'only possible from the PC Candela runs on' });
  await assert.rejects(api.patch('/api/settings', {}), (e) => !e.pairing);
  assert.equal(asked, 1);
  whenPairingNeeded(null);
});

test('only a request without any answer counts as the service being away', async (t) => {
  const failure = (p) => p.then(() => assert.fail('no error'), (e) => e);
  globalThis.fetch = async () => { throw new TypeError('Failed to fetch'); };
  assert.ok(unanswered(await failure(api.get('/api/status'))), 'unreachable');
  t.mock.timers.enable({ apis: ['setTimeout'] });
  globalThis.fetch = (path, opts) => new Promise((_, reject) => {
    opts.signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')));
  });
  const slow = failure(api.get('/api/status'));
  t.mock.timers.tick(TIMEOUT);
  assert.ok(unanswered(await slow), 'no answer in time');
  // Answers, even refusals, mean the service is there.
  for (const [status, body] of [[500, ''], [503, { error: 'busy' }], [401, { error: 'pair first', pairing: true }], [404, '']]) {
    globalThis.fetch = answer(status, body);
    assert.ok(!unanswered(await failure(api.get('/api/status'))), `status ${status}`);
  }
  assert.ok(!unanswered(new Error('x')) && !unanswered(null) && !unanswered(undefined));
});
