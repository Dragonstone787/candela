import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createDrawingCache } from '../js/lib/drawing-cache.js';

const tick = () => new Promise((r) => setTimeout(r, 0));

/**
 * A fake service: `answers` decides what GET …/drawing does per device id
 * ('ok', 'missing', 'error'); requests stay pending until `release()`.
 */
function setup(answers) {
  const features = { drawing: null };
  const devices = new Map(Object.keys(answers).map((id) => [id, { id, zones: [] }]));
  const asked = [];
  const pending = [];
  let lookups = 0;
  const cache = createDrawingCache({
    lookup(id) {
      // A request that keeps waiting for itself would look its device up forever.
      if (++lookups > 100) throw new Error('getDrawing keeps calling itself');
      return { dev: devices.get(id) || null, lcd: null };
    },
    signature: (dev) => JSON.stringify(dev?.zones ?? null),
    feature: { get: () => features.drawing, set: (v) => { features.drawing = v; } },
    fetch(id) {
      asked.push(id);
      return new Promise((resolve, reject) => {
        pending.push(() => {
          const a = answers[id];
          if (a === 'ok') resolve({ id, from: 'service' });
          else if (a === 'missing') reject(Object.assign(new Error('404'), { missing: true }));
          else reject(new Error('500'));
        });
      });
    },
    generic: (dev) => ({ id: dev.id, from: 'generic' }),
    screen: (lcd) => ({ id: lcd.id, from: 'screen' }),
  });
  const release = async () => {
    while (pending.length) {
      pending.shift()();
      await tick();
    }
  };
  return { cache, features, asked, release, devices };
}

test('a failed first request does not leave the others waiting forever', async () => {
  const s = setup({ a: 'error', b: 'ok', c: 'ok' });
  const pa = s.cache.get('a');
  const pb = s.cache.get('b');
  const pc = s.cache.get('c');
  assert.deepEqual(s.asked, ['a'], 'one request finds out whether drawings exist');
  await s.release();
  assert.deepEqual(await pa, { id: 'a', from: 'generic' });
  assert.deepEqual(await pb, { id: 'b', from: 'service' });
  assert.deepEqual(await pc, { id: 'c', from: 'service' });
  assert.equal(s.features.drawing, true);
  assert.deepEqual(s.asked.sort(), ['a', 'b', 'c']);
});

test('the others ask on their own when the first request settles nothing', async () => {
  const s = setup({ a: 'error', b: 'error' });
  const pa = s.cache.get('a');
  const pb = s.cache.get('b');
  await s.release();
  assert.deepEqual(await pa, { id: 'a', from: 'generic' });
  assert.deepEqual(await pb, { id: 'b', from: 'generic' });
  assert.equal(s.features.drawing, null, 'still unknown');
  // Later requests ask again rather than wait for a question nobody asks.
  s.cache.get('b', { force: true });
  assert.equal(s.asked.filter((x) => x === 'b').length, 2);
  await s.release();
});

test('a missing endpoint answers every waiting device without asking again', async () => {
  const s = setup({ a: 'missing', b: 'ok' });
  const pa = s.cache.get('a');
  const pb = s.cache.get('b');
  await s.release();
  assert.deepEqual(await pa, { id: 'a', from: 'generic' });
  assert.deepEqual(await pb, { id: 'b', from: 'generic' });
  assert.equal(s.features.drawing, false);
  assert.deepEqual(s.asked, ['a']);
});

test('drawings are kept per signature', async () => {
  const s = setup({ a: 'ok' });
  const p1 = s.cache.get('a');
  assert.equal(s.cache.get('a'), p1, 'the same request while nothing changed');
  await s.release();
  assert.deepEqual(s.cache.cached('a'), { id: 'a', from: 'service' });
  s.devices.get('a').zones = [{ led_count: 3 }];
  const p2 = s.cache.get('a');
  assert.notEqual(p2, p1, 'a new shape asks again');
  await s.release();
  s.cache.forget('a');
  assert.equal(s.cache.cached('a'), null);
  assert.equal(await s.cache.get('nobody'), null, 'unknown ids are not remembered');
});

test('a request that failed is asked again at the next look; one the service has no drawing for keeps the plain one', async () => {
  const answers = { a: 'error', b: 'ok' };
  const s = setup(answers);
  s.features.drawing = true;
  const first = s.cache.get('a');
  await s.release();
  assert.deepEqual(await first, { id: 'a', from: 'generic' }, 'the plain drawing meanwhile');
  assert.equal(s.cache.cached('a'), null, 'not kept as if it were the right one');
  // The service is back.
  answers.a = 'ok';
  const again = s.cache.get('a');
  await s.release();
  assert.deepEqual(await again, { id: 'a', from: 'service' });
  assert.deepEqual(s.asked, ['a', 'a']);
  // "missing": the plain drawing is the answer, and stays.
  const m = setup({ c: 'missing' });
  const pc = m.cache.get('c');
  await m.release();
  assert.deepEqual(await pc, { id: 'c', from: 'generic' });
  assert.deepEqual(m.cache.cached('c'), { id: 'c', from: 'generic' });
  await m.cache.get('c');
  assert.deepEqual(m.asked, ['c'], 'asked once');
});
