// A long stretch of the history, followed (js/lib/history-range.js): asked for
// once, then only its end; a reading added later on its own; the finer steps of a
// zoom once it stays still; nothing twice, and nothing after it was stopped.
import { afterEach, beforeEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { HistoryRange } from '../js/lib/history-range.js';

const MIN = 60_000, HOUR = 60 * MIN, DAY = 24 * HOUR;
const START = Date.UTC(2026, 11, 20, 12, 0, 0);
const STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600];

const realFetch = globalThis.fetch;
/** What was asked, without the readings' values. @type {{ what: string, names: string[], from: number, to: number, step: number }[]} */
let asked = [];
let now = START;
/** What the service answers besides (an error, other steps). @type {{ fail?: boolean, finest?: number }} */
let is = {};

/** A service that has every second of every reading but `gone`: its value is the time in minutes. */
beforeEach(() => {
  asked = [];
  now = START;
  is = {};
  globalThis.fetch = async (path, opts) => {
    const u = new URL(String(path), 'http://x');
    const q = u.searchParams;
    const from = Number(q.get('from')), to = Number(q.get('to'));
    opts?.signal?.throwIfAborted();
    const names = String(q.get('readings')).split(',');
    const want = Number(q.get('step')) || (to - from) / 1000 / Number(q.get('points'));
    const step = Math.max(is.finest ?? 1, STEPS.find((s) => s >= want) ?? 21600);
    asked.push({ what: 'history', names, from, to, step });
    if (is.fail) return new Response(JSON.stringify({ error: 'no' }), { status: 500 });
    const t = [];
    for (let x = Math.floor(from / 1000 / step) * step * 1000; x <= to; x += step * 1000) t.push(x);
    const v = t.map((x) => (x - START) / MIN);
    return new Response(JSON.stringify({
      from, to, step_s: step, source: 'minutes', t, latest_ms: to,
      readings: names.map((name) => ({ name, label: name, unit: '', min: v, avg: v, max: v })),
    }));
  };
});
afterEach(() => { globalThis.fetch = realFetch; });

/** Until nothing is on its way. */
const settle = async () => { for (let k = 0; k < 20; k++) await new Promise((r) => { setImmediate(r); }); };
const made = () => { let changes = 0; const r = new HistoryRange({ changed: () => { changes++; }, now: () => now }); return { r, changes: () => changes }; };
const history = () => asked.filter((a) => a.what === 'history');

test('asked for once, then only its end', async () => {
  const { r, changes } = made();
  r.show(30 * DAY, ['a', 'b'], 300);
  assert.equal(r.loading, true);
  await settle();
  assert.deepEqual(history(), [{ what: 'history', names: ['a', 'b'], from: START - 30 * DAY, to: START, step: 10800 }]);
  assert.deepEqual([r.loading, changes(), r.end], [false, 1, START]);
  const steps = r.answer?.t.length ?? 0;
  assert.ok(steps > 235 && steps < 245, `${steps} steps`);

  // Each second the page asks what is due: nothing for a minute.
  for (let k = 0; k < 59; k++) { now += 1000; r.show(30 * DAY, ['a', 'b'], 300); await r.follow(); }
  assert.equal(history().length, 1);
  now += 1000;
  r.show(30 * DAY, ['a', 'b'], 300);
  await settle();
  assert.equal(history().length, 2);
  assert.deepEqual(history()[1], { what: 'history', names: ['a', 'b'], from: r.answer?.t.at(-1), to: now, step: 10800 }, 'the step still running, no more');
  assert.equal(r.answer?.t.length, steps);

  // Away for a day: the end is asked from where it stopped, and what is too old goes.
  now += DAY;
  await r.follow();
  assert.equal(history().length, 3);
  assert.ok(history()[2].to - history()[2].from < DAY + 6 * HOUR);
  assert.ok((r.answer?.t[0] ?? 0) >= now - 30 * DAY - 3 * HOUR);
  assert.ok(Math.abs((r.answer?.t.length ?? 0) - steps) <= 1);
  r.stop();
});

test('an hour is followed every step of a quarter of a minute', async () => {
  const { r } = made();
  r.show(HOUR, ['a'], 300);
  await settle();
  assert.equal(history()[0].step, 15);
  now += 14_000;
  await r.follow();
  assert.equal(history().length, 1);
  now += 1000;
  await r.follow();
  assert.equal(history().length, 2);
  r.stop();
});

test('a reading added later is asked for on its own, over all of it; one taken away is asked for no more', async () => {
  const { r } = made();
  r.show(7 * DAY, ['a'], 300);
  await settle();
  now += 5000;
  r.show(7 * DAY, ['a', 'b'], 300);
  await settle();
  const first = r.answer?.t[0];
  assert.deepEqual(history().slice(1).map((a) => [a.names, a.from === first, a.step]), [[['b'], true, 3600], [['a'], false, 3600]]);
  assert.deepEqual(r.answer?.readings.map((x) => [x.name, x.avg?.every((v) => v !== null)]), [['a', true], ['b', true]]);
  r.show(7 * DAY, ['b'], 300);
  await settle();
  assert.equal(history().length, 3, 'nothing new to ask');
  now += MIN;
  await r.follow();
  assert.deepEqual(history().at(-1)?.names, ['b']);
  r.stop();
});

test('more readings than one question takes are asked for in several, in the same steps', async () => {
  const { r } = made();
  const names = Array.from({ length: 40 }, (_, k) => `r${k}`);
  r.show(DAY, names, 300);
  await settle();
  assert.deepEqual(history().map((a) => [a.names.length, a.step]), [[32, 300], [8, 300]]);
  assert.equal(r.answer?.readings.length, 40);
  r.stop();
});

test('another span starts over, and what the old one still waited for counts no more', async () => {
  const { r } = made();
  r.show(DAY, ['a'], 300);
  r.show(7 * DAY, ['a'], 300);
  await settle();
  assert.equal(r.answer?.step_s, 3600);
  r.show(0, ['a'], 300);
  assert.deepEqual([r.answer, r.loading], [null, false]);
  now += HOUR;
  const before = asked.length;
  await r.follow();
  assert.equal(asked.length, before, 'nothing is followed');
});

test('without an answer it asks again after a minute, not each second', async () => {
  const { r, changes } = made();
  is.fail = true;
  r.show(DAY, ['a'], 300);
  await settle();
  assert.deepEqual([r.answer, r.loading, changes()], [null, false, 1]);
  for (let k = 0; k < 30; k++) { now += 1000; r.show(DAY, ['a'], 300); }
  await settle();
  assert.equal(history().length, 1);
  is.fail = false;
  now += 31_000;
  await r.follow();
  assert.equal(r.answer?.step_s, 300);
  r.stop();
});

test('zoomed in, the finer steps are asked for once it stays still, with room for panning', async (c) => {
  c.mock.timers.enable({ apis: ['setTimeout'] });
  const { r } = made();
  r.show(30 * DAY, ['a'], 300);
  await settle();
  const mid = START - 10 * DAY;
  for (const h of [20, 12, 6]) { r.zoom({ from: mid, to: mid + h * HOUR }, 300); c.mock.timers.tick(100); }
  assert.equal(history().length, 1, 'still moving');
  c.mock.timers.tick(250);
  await settle();
  assert.deepEqual(history()[1], { what: 'history', names: ['a'], from: mid - 3 * HOUR, to: mid + 9 * HOUR, step: 120 });
  assert.deepEqual([r.detail?.from, r.detail?.to, r.detail?.step_s], [mid - 3 * HOUR, mid + 9 * HOUR, 120]);
  // Panned within it: nothing to ask. Out of it: again.
  r.zoom({ from: mid + 2 * HOUR, to: mid + 8 * HOUR }, 300);
  c.mock.timers.tick(250);
  await settle();
  assert.equal(history().length, 2);
  r.zoom({ from: mid + 5 * HOUR, to: mid + 11 * HOUR }, 300);
  c.mock.timers.tick(250);
  await settle();
  assert.equal(history().length, 3);
  // Closer, where only the minutes are kept: asked once, then they do.
  is.finest = 60;
  r.zoom({ from: mid + 6 * HOUR, to: mid + 6 * HOUR + 10 * MIN }, 300);
  c.mock.timers.tick(250);
  await settle();
  assert.equal(r.detail?.step_s, 60);
  r.zoom({ from: mid + 6 * HOUR + MIN, to: mid + 6 * HOUR + 11 * MIN }, 300);
  c.mock.timers.tick(250);
  await settle();
  assert.equal(history().length, 4);
  // A reading added while zoomed in comes in the finer steps too.
  r.show(30 * DAY, ['a', 'b'], 300);
  await settle();
  c.mock.timers.tick(250);
  await settle();
  assert.deepEqual(r.detail?.readings.map((x) => x.name), ['a', 'b']);
  r.zoom(null, 0);
  assert.equal(r.detail, null);
  r.stop();
});
