import { test } from 'node:test';
import assert from 'node:assert/strict';
import { backoff, clamp, clone, debounce, isObj, mod, num, r2, uid, watchdog } from '../js/lib/util.js';

test('numbers', () => {
  assert.equal(clamp(5, 0, 3), 3);
  assert.equal(clamp(-1, 0, 3), 0);
  assert.equal(num('3'), 0);
  assert.equal(num(NaN, 7), 7);
  assert.equal(num(2.5), 2.5);
  assert.equal(mod(-1, 6), 5);
  assert.equal(r2(1.23456), 1.23);
});

test('objects and ids', () => {
  assert.ok(isObj({}));
  assert.ok(!isObj([]) && !isObj(null) && !isObj('x'));
  const a = { b: [1, { c: 2 }] };
  const c = clone(a);
  assert.deepEqual(c, a);
  assert.notEqual(c.b, a.b);
  assert.equal(clone(undefined), undefined);
  assert.notEqual(uid(), uid());
  assert.match(uid('x'), /^x\d+$/);
});

test('backoff doubles up to the cap', () => {
  assert.deepEqual([0, 1, 2, 3, 4, 5].map((n) => backoff(n, 1000, 15000)), [1000, 2000, 4000, 8000, 15000, 15000]);
  assert.equal(backoff(-3), 1000);
});

test('debounce runs the last call once, and can flush or cancel', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const calls = [];
  const d = debounce((x) => calls.push(x), 100);
  d(1); d(2); d(3);
  assert.ok(d.pending());
  t.mock.timers.tick(99);
  assert.deepEqual(calls, []);
  t.mock.timers.tick(1);
  assert.deepEqual(calls, [3]);
  d(4);
  d.flush();
  assert.deepEqual(calls, [3, 4]);
  d(5);
  d.cancel();
  t.mock.timers.tick(200);
  assert.deepEqual(calls, [3, 4]);
  assert.ok(!d.pending());
});

test('a watchdog barks once after the quiet time, and never while it hears something', (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'Date'] });
  let quiet = 0;
  const w = watchdog(5000, () => { quiet++; });
  // A message a second (the live status): never quiet.
  for (let s = 0; s < 30; s++) { t.mock.timers.tick(1000); w.heard(); }
  assert.equal(quiet, 0);
  // Then nothing: quiet once 5 s have passed, looked at once a second.
  t.mock.timers.tick(4000);
  assert.equal(quiet, 0);
  t.mock.timers.tick(1000);
  assert.equal(quiet, 1);
  assert.equal(w.running(), false);
  t.mock.timers.tick(60000);
  assert.equal(quiet, 1, 'once only');
});

test('a watchdog counts a jump of the clock (a computer that slept) as quiet', (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'Date'] });
  let quiet = 0;
  const w = watchdog(5000, () => { quiet++; });
  t.mock.timers.setTime(Date.now() + 60000);
  t.mock.timers.tick(1000);
  assert.equal(quiet, 1);
  const stopped = watchdog(5000, () => { quiet++; });
  stopped.stop();
  t.mock.timers.tick(60000);
  assert.equal(quiet, 1, 'a stopped watchdog stays silent');
  assert.equal(w.running(), false);
});
