// The time series under the kit's graphs and sparklines (js/lib/series.js): the
// ring buffer and its times, statistics over a stretch of time, the points a graph
// draws (and the bars it draws them with where they are dense), and the round
// marks of its axes.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Series, columnBars, decimate, emptyStretches, markLabel, niceTicks, pace, timeLabel, timeTicks } from '../js/lib/series.js';
import { setLanguage } from '../js/lib/i18n.js';

test('a series keeps the last values with their times, oldest first, and says when it changed', () => {
  const s = new Series(4);
  let heard = 0;
  const stop = s.watch(() => { heard++; });
  for (let k = 0; k < 6; k++) s.push(k * 10, 1000 + k * 1000);
  assert.equal(s.count, 4);
  assert.deepEqual([0, 1, 2, 3].map((k) => [s.time(k), s.at(k)]), [[3000, 20], [4000, 30], [5000, 40], [6000, 50]]);
  assert.equal(s.last, 50);
  assert.equal(s.lastTime, 6000);
  assert.equal(s.version, 6);
  assert.equal(heard, 6);
  stop();
  s.push(null, 7000);
  assert.equal(heard, 6, 'no longer listened to');
  assert.ok(Number.isNaN(s.last), 'null is a gap');
  // The clock went back: the time stays where it was.
  s.push(1, 500);
  assert.equal(s.lastTime, 7000);
  s.clear();
  assert.equal(s.count, 0);
  assert.ok(Number.isNaN(s.last));
});

test('a series finds times and gives min, average and max over a stretch, without its gaps', () => {
  const s = Series.from([0, 1000, 2000, 3000, 4000], [5, NaN, 1, 9, 3]);
  assert.equal(s.lower(1500), 2);
  assert.equal(s.lower(-1), 0);
  assert.equal(s.lower(9000), 5);
  assert.equal(s.nearest(2400), 2);
  assert.equal(s.nearest(2600), 3);
  assert.equal(s.nearest(-50), 0);
  assert.equal(s.nearest(1e9), 4);
  assert.deepEqual(s.stats(), { min: 1, avg: 4.5, max: 9, n: 4 });
  assert.deepEqual(s.stats(1000, 3000), { min: 1, avg: 5, max: 9, n: 2 });
  const none = s.stats(1000, 1500);
  assert.ok(Number.isNaN(none.min) && none.n === 0);
  assert.equal(new Series(10).nearest(5), -1);
});

test('the points to draw: each column keeps its first, lowest, highest and last value, and gaps break the line', () => {
  // A thousand values a millisecond apart, a sawtooth, in ten columns.
  const times = Array.from({ length: 1000 }, (_, k) => k);
  const s = Series.from(times, times.map((k) => k % 100), 1000);
  const out = new Float64Array(8 * 12);
  const n = decimate(s, 0, 999, 10, 50, out);
  assert.ok(n <= 4 * 2 * 11, `at most four points a column: ${n / 2}`);
  const pts = [];
  for (let k = 0; k < n; k += 2) pts.push([out[k], out[k + 1]]);
  assert.deepEqual(pts.slice(0, 2), [[0, 0], [99, 99]], 'the first column: its low and its high, in order');
  assert.ok(pts.every(([, v]) => !Number.isNaN(v)), 'no gap in an even series');
  const vs = pts.map(([, v]) => v);
  assert.equal(Math.min(...vs), 0);
  assert.equal(Math.max(...vs), 99);

  // A gap in the values and a gap in time each break the line once.
  const g = Series.from([0, 1, 2, 3, 100, 101], [1, 2, NaN, 4, 5, 6]);
  const out2 = new Float64Array(80);
  const m = decimate(g, 0, 101, 200, 10, out2);
  const vals = Array.from(out2.subarray(0, m)).filter((_, k) => k % 2);
  assert.deepEqual(vals.map((v) => (Number.isNaN(v) ? 'gap' : v)), [1, 2, 'gap', 4, 'gap', 5, 6]);
});

test('the pace of a series is its usual step', () => {
  const s = Series.from([0, 1000, 2000, 3000, 9000, 10000], [1, 1, 1, 1, 1, 1]);
  assert.equal(pace(s), 1000);
  assert.equal(pace(new Series(5), 250), 250);
});

test('axis marks are round, cover the range, and a flat range still gets one', () => {
  assert.deepEqual(niceTicks(0, 100, 5), { lo: 0, hi: 100, step: 20, ticks: [0, 20, 40, 60, 80, 100] });
  const t = niceTicks(33.2, 71.9, 4);
  assert.equal(t.step, 10);
  assert.deepEqual([t.lo, t.hi], [30, 80]);
  const flat = niceTicks(50, 50, 4);
  assert.ok(flat.lo < 50 && flat.hi > 50 && flat.ticks.length > 1);
  const small = niceTicks(0.91, 1.34, 4);
  assert.equal(small.step, 0.2);
  assert.deepEqual(small.ticks, [0.8, 1, 1.2, 1.4], 'without rounding errors');
  assert.deepEqual(niceTicks(NaN, 1).ticks, [0, 0.25, 0.5, 0.75, 1]);
});

test('time marks: round steps on the clock, or counting back from now', () => {
  const MIN = 60000;
  const clock = timeTicks(0, 30 * MIN, 4, { offset: 0 });
  assert.equal(clock.step, 10 * MIN);
  assert.deepEqual(clock.ticks, [0, 10 * MIN, 20 * MIN, 30 * MIN]);
  const back = timeTicks(1e6, 1e6 + 10 * MIN, 3, { end: true });
  assert.equal(back.step, 5 * MIN);
  assert.deepEqual(back.ticks, [1e6, 1e6 + 5 * MIN, 1e6 + 10 * MIN]);
  assert.equal(timeLabel(1e6 + 10 * MIN, { end: 1e6 + 10 * MIN }), 'now');
  assert.equal(timeLabel(1e6, { end: 1e6 + 10 * MIN, step: 5 * MIN }), '−10 min');
  assert.equal(timeLabel(1e6, { end: 1e6 + 30000, step: 10000 }), '−30 s');
  assert.equal(timeLabel(0, { end: 3 * 3600000, step: 3600000 }), '−3 h');
  const as = (/** @type {string} */ region) => Object.defineProperty(globalThis, 'navigator', { value: { languages: [region] }, configurable: true });
  as('en-GB');
  assert.match(timeLabel(Date.UTC(2026, 0, 1, 19, 40), { step: MIN }), /^\d\d:\d\d$/);
  assert.match(timeLabel(Date.UTC(2026, 0, 1, 19, 40, 30), { step: 1000 }), /^\d\d:\d\d:\d\d$/);
  // A 12-hour clock as the session above the graph writes it.
  as('en-US');
  assert.equal(timeLabel(new Date(2026, 0, 1, 19, 40).getTime(), { step: MIN }), '7:40 PM');
  assert.equal(timeLabel(new Date(2026, 0, 1, 8, 5, 30).getTime(), { step: 1000 }), '8:05:30 AM');
  as('en-GB');
  const midnight = new Date(2026, 11, 13).getTime();
  assert.match(markLabel(midnight, 6 * 3600000), /^(13 Dec|Dec 13)$/, 'a mark at midnight reads as the date');
  setLanguage('de');
  assert.equal(markLabel(midnight, 6 * 3600000), '13. Dez.', 'as the language writes it');
  setLanguage('en');
  assert.equal(timeLabel(midnight, { step: MIN }), '00:00', 'an event at midnight reads as the time');
  assert.equal(timeLabel(1e6, { end: 1e6 + 90000, step: 15000 }), '−90 s');
});

test('no two marks of a time axis read the same, however wide the graph (on the clock: not within a day)', () => {
  const S = 1000, M = 60 * S, H = 60 * M, D = 24 * H;
  const end = new Date(2026, 11, 13, 21, 7, 30).getTime();
  for (const span of [45 * S, 90 * S, 3 * M, 10 * M, 90 * M, 3 * H, 26 * H, 3 * D, 10 * D, 60 * D]) {
    for (const count of [2, 5, 12, 24, 56]) {
      for (const live of [true, false]) {
        const { step, ticks } = timeTicks(end - span, end, count, { end: live });
        const labels = ticks.map((t) => markLabel(t, step, live ? end : undefined));
        const why = `${span / S} s in ${count} marks${live ? ', counting back' : ''}: ${labels.join(' ')}`;
        if (live) assert.equal(new Set(labels).size, labels.length, why);
        // On the clock, a time of day comes again only after a new day's date.
        else labels.forEach((l, i) => assert.ok(labels.indexOf(l) === i || labels.slice(labels.indexOf(l) + 1, i).some((x) => /^(\d+ [A-Z][a-z]+|[A-Z][a-z]+ \d+)$/.test(x)), why));
      }
    }
  }
  // Ten minutes counted back on a wide graph: a mark a minute, not every half minute.
  assert.equal(timeTicks(0, 10 * M, 24, { end: true }).step, M);
});

test('dense values become a bar per pixel column that joins the one before, over whole device pixels', () => {
  /** The bars drawn, rounded: [x, top, width, height]. @param {number[]} pts @param {number} dpr */
  const bars = (pts, dpr = 1) => {
    /** @type {number[][]} */
    const out = [];
    const ctx = { fillRect: (/** @type {number[]} */ ...r) => { out.push(r.map((v) => Math.round(v * 100) / 100)); } };
    // Time is the column here (X), the value the y (Y).
    columnBars(ctx, Float64Array.from(pts), pts.length, (t) => t, (v) => v, 2, dpr);
    return out;
  };
  // Two values in column 0, one in column 1: column 1 reaches back to the last value of column 0.
  assert.deepEqual(bars([0.1, 10, 0.6, 14, 1.2, 20]), [[0, 9, 1, 6], [1, 13, 1, 8]]);
  // A gap (NaN) breaks the line: no joining across it.
  assert.deepEqual(bars([0.1, 10, 0.2, NaN, 1.2, 20]), [[0, 9, 1, 2], [1, 19, 1, 2]]);
  // Skipped columns get bars along the line between their neighbours.
  assert.deepEqual(bars([0.5, 0, 4.5, 40]), [[0, -1, 1, 2], [1, 4, 1, 12], [2, 14, 1, 12], [3, 24, 1, 12], [4, 34, 1, 7]]);
  // At 1.5 device pixels a column, the bars cover whole device pixels, side by side.
  const wide = bars([0.5, 5, 1.5, 5, 2.5, 5, 3.5, 5], 1.5);
  assert.deepEqual(wide.map((b) => [b[0], b[2]]), [[0, 0.67], [0.67, 1.33], [2, 0.67], [2.67, 1.33]]);
  for (let i = 1; i < wide.length; i++) assert.equal(wide[i][0], Math.round((wide[i - 1][0] + wide[i - 1][2]) * 100) / 100, 'no seam');
});

test('marks days apart sit on the local midnights, also where the clock was changed between them', () => {
  const DAY = 86400000;
  // A month with a change of the clock in it wherever there is one (this test's time zone may have none).
  for (const end of [new Date(2026, 3, 12, 15, 0), new Date(2026, 10, 9, 15, 0)]) {
    for (const [span, count] of [[30 * DAY, 4], [30 * DAY, 30], [7 * DAY, 4], [7 * DAY, 8]]) {
      const { step, ticks } = timeTicks(+end - span, +end, count);
      assert.ok(step >= DAY && ticks.length >= 2 && ticks.length <= count + 1, `${ticks.length} marks`);
      for (const t of ticks) assert.deepEqual([new Date(t).getHours(), new Date(t).getMinutes()], [0, 0]);
      assert.equal(new Set(ticks.map((t) => markLabel(t, step))).size, ticks.length);
    }
  }
});

test('a series takes other values in place of its own, growing when it must, and says so once', () => {
  const s = new Series(3);
  s.push(1, 10);
  let heard = 0;
  s.watch(() => { heard++; });
  s.replace([1, 2, 3, 4, 5], [10, null, 30, 40, 50]);
  assert.equal(heard, 1);
  assert.deepEqual([s.count, s.time(0), s.at(4)], [5, 1, 50]);
  assert.ok(Number.isNaN(s.at(1)));
  s.replace([7], [70]);
  assert.deepEqual([s.count, s.last, s.lastTime], [1, 70, 7]);
});

test('where no reading has a value: before the first, in a gap, after the last; what one has is not missing', () => {
  const t = Array.from({ length: 21 }, (_, k) => k * 10);
  const some = (/** @type {(k: number) => boolean} */ has) => Series.from(t, t.map((_, k) => (has(k) ? 1 : NaN)));
  // Values from 30 to 80 and from 120 to 200: each counts for half a step beside it.
  const a = some((k) => (k >= 3 && k <= 8) || k >= 12);
  assert.deepEqual(emptyStretches([a], 0, 200), [{ from: 0, to: 25 }, { from: 85, to: 115 }]);
  // Zoomed into a gap, all of it is empty; into the values, nothing is.
  assert.deepEqual(emptyStretches([a], 90, 105), [{ from: 90, to: 105 }]);
  assert.deepEqual(emptyStretches([a], 130, 190), []);
  // One step without a value is a gap as well; the end counts when it is more than three steps on.
  assert.deepEqual(emptyStretches([some((k) => k !== 5)], 0, 200), [{ from: 45, to: 55 }]);
  assert.deepEqual(emptyStretches([a], 100, 300), [{ from: 100, to: 115 }, { from: 205, to: 300 }]);
  // Values that skip times without saying so (a page that wasn't open).
  assert.deepEqual(emptyStretches([Series.from([0, 1, 2, 3, 9, 10, 11, 12], [1, 1, 1, 1, 1, 1, 1, 1])], 0, 12), [{ from: 3.5, to: 8.5 }]);
  // Another reading fills it, and only what both lack is left.
  assert.deepEqual(emptyStretches([a, some((k) => k >= 2 && k <= 10)], 0, 200), [{ from: 0, to: 15 }, { from: 105, to: 115 }]);
  assert.deepEqual(emptyStretches([new Series(4)], 0, 200), [{ from: 0, to: 200 }]);
  assert.deepEqual(emptyStretches([], 0, 200), []);
});

test('a dashed reading leaves columns out in turn', () => {
  /** @type {number[]} */
  const drawn = [];
  const ctx = { fillRect: (/** @type {number} */ x) => { drawn.push(x); } };
  const pts = Array.from({ length: 12 }, (_, k) => [k + 0.5, 5]).flat();
  columnBars(ctx, Float64Array.from(pts), pts.length, (t) => t, (v) => v, 2, 1, [3, 2]);
  assert.deepEqual(drawn, [0, 1, 2, 5, 6, 7, 10, 11]);
});
