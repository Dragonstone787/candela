// Where a card worked during a run, for <cd-clock-chart> and <cd-run-charts>
// (lib/clock-chart.js and the pure parts of kit/run-charts.js): from the readings
// of a made-up search (test/browser/gpu-run.js), from coverage cells, and from a
// crash's last seconds.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { chartOf, clockAxis, curveOf, elapsedTicks, fitOf, linesOf, lookOf, RunReadings, savesOf, voltAt, voltAxis } from '../js/lib/clock-chart.js';
import { coverageOf, LONG, samples, SEARCH, since } from './browser/gpu-run.js';

const RUN = samples();
/** @param {Partial<import('../js/lib/clock-chart.js').Point>[]} list @returns {import('../js/lib/clock-chart.js').Point[]} */
const points = (list) => list.map((p, i) => ({ at: 1000 * i, load_pct: 99, group: 0, ...p }));

test('how a group is drawn: stock by its kind, a value by how it went', () => {
  assert.deepEqual([['stock', 'now'], ['stock', 'held'], ['try', 'now'], ['try', 'held'], ['try', 'failed'], ['confirm', 'now'], ['result', 'held'], ['try', 'stopped']].map(([k, s]) => lookOf(k, s)),
    ['stock', 'stock', 'now', 'held', 'failed', 'now', 'result', 'stopped']);
});

test('a search: each value at its voltages under load, and how much less it needed than stock', () => {
  const c = chartOf({ points: RUN.points, groups: RUN.groups, cells: coverageOf(RUN) });
  assert.equal(c.mode, 'volt');
  assert.deepEqual(c.groups.map((g) => [g.look, g.text]), [
    ['stock', 'Stock'], ['held', '+60 MHz · 2820 MHz'], ['held', '+120 MHz · 2820 MHz'], ['failed', '+240 MHz · 2820 MHz'], ['now', '+180 MHz · 2820 MHz']]);
  // An offset of 60 MHz is about 24 mV on this card's curve; the more, the further left.
  assert.deepEqual(c.groups.map((g) => (g.saves === null ? null : Math.round(g.saves / 5) * 5)), [null, 25, 45, 95, 70]);
  // Idle seconds between two values are nobody's: no mark below the clocks under load, and no more time than there was.
  assert.ok(c.groups.every((g) => g.marks.every((m) => m.mhz > 2500)), 'an idle clock is a mark');
  const busy = RUN.points.filter((p) => p.load_pct >= 50).length;
  assert.ok(Math.abs(c.seconds - busy) <= 1, `${c.seconds} s of ${busy}`);
  // The wrong result in the middle of its cell.
  assert.equal(c.wrong.length, 1);
  assert.deepEqual([c.wrong[0].mhz % 15, /** @type {number} */ (c.wrong[0].mv) % 12.5], [7.5, 6.25]);
});

test('a point without a group is nobody’s, unless no point has one', () => {
  const c = chartOf({ points: points([{ clock_mhz: 2000, volt_mv: 900 }, { clock_mhz: 2400, volt_mv: 950, group: null }, { clock_mhz: 2100, volt_mv: 900, group: 1 }]), groups: [] });
  assert.deepEqual(c.groups.map((g) => [g.id, g.seconds, g.marks.map((m) => m.mhz)]), [[0, 1, [1995]], [1, 1, [2100]]]);
  const one = chartOf({ points: points([{ clock_mhz: 2010, volt_mv: 900, group: undefined }, { clock_mhz: 2025, volt_mv: 900, group: undefined }]) });
  assert.deepEqual(one.groups.map((g) => [g.id, g.look, g.seconds]), [[0, 'now', 2]]);
});

test('without voltages: the clock over the run’s time, broken where the card rested', () => {
  const r = samples(SEARCH, { volts: false });
  const c = chartOf({ points: r.points, groups: r.groups });
  assert.equal(c.mode, 'time');
  assert.equal(c.groups.length, 5);
  assert.ok(c.groups.every((g) => g.saves === null && g.curve.length === 0 && g.track.length > 10));
  const broken = chartOf({ points: points([{ clock_mhz: 2000 }, { clock_mhz: 300, load_pct: 1 }, { clock_mhz: 2010 }]) });
  assert.deepEqual(broken.groups[0].track.map(([, mhz]) => mhz), [2000, NaN, 2010]);
});

test('a saved run: its cells under load, in their middle; an older one all its time; without voltages by clock', () => {
  const cells = [
    { clock_mhz: 210, volt_mv: 675, seconds: 20, busy_seconds: 0 },
    { clock_mhz: 1905, volt_mv: 900, seconds: 12, busy_seconds: 11, errors: 1, max_temp_c: 64 },
  ];
  const c = chartOf({ cells });
  assert.equal(c.mode, 'volt');
  assert.deepEqual(c.groups.map((g) => g.marks), [[{ mv: 906.25, mhz: 1912.5, seconds: 11, temp: 64 }]]);
  assert.deepEqual(c.wrong, [{ mv: 906.25, mhz: 1912.5, errors: 1 }]);
  assert.equal(chartOf({ cells: cells.map((x) => ({ ...x, busy_seconds: undefined })) }).seconds, 32);
  const bars = chartOf({ cells: cells.map((x) => ({ ...x, volt_mv: null })) });
  assert.deepEqual([bars.mode, bars.groups[0].marks.length, bars.wrong], ['bars', 1, [{ mv: null, mhz: 1912.5, errors: 1 }]]);
  assert.equal(chartOf({}).mode, 'none');
  assert.equal(chartOf({ points: [], groups: [], cells: [] }).mode, 'none');
});

test('a crash: every second counts without its load, and its place is pointed at', () => {
  const c = chartOf({ points: [{ at: 0, clock_mhz: 300, volt_mv: 700 }, { at: 1000, clock_mhz: 1785, volt_mv: 875 }], mark: { clock_mhz: 1783, volt_mv: 875 } });
  assert.deepEqual([c.mode, c.groups[0].seconds, c.mark], ['volt', 2, { mv: 875, mhz: 1783 }]);
  // Nothing read but where it crashed: that alone.
  assert.equal(chartOf({ mark: { clock_mhz: 1783, volt_mv: 875 } }).mode, 'volt');
});

test('the axes show nearly all the time of every value, and only grow while a run goes on', () => {
  const early = chartOf({ points: RUN.points.slice(0, 60), groups: RUN.groups });
  const late = chartOf({ points: RUN.points, groups: RUN.groups });
  const first = fitOf(early);
  const next = fitOf(late, first);
  assert.ok(first.mv && next.mv && first.mhz && next.mhz);
  assert.ok(next.mv[0] < first.mv[0] && next.mv[1] >= first.mv[1], `${first.mv} then ${next.mv}`);
  assert.deepEqual(fitOf(early, next), next, 'back to fewer readings: nothing jumps');
  // A second on the way up doesn't stretch them.
  const slow = chartOf({ points: points([{ clock_mhz: 900, volt_mv: 700 }, ...Array.from({ length: 60 }, () => ({ clock_mhz: 2400, volt_mv: 950 }))]) });
  assert.deepEqual(fitOf(slow), { mv: [950, 950], mhz: [2400, 2400] });
  // Even axes, at least 100 mV and 200 MHz wide, so a steady clock isn't blown up.
  const [volts, clocks] = [voltAxis(fitOf(slow), 6), clockAxis(fitOf(slow), 5)];
  assert.ok(volts.hi - volts.lo >= 100 && clocks.hi - clocks.lo >= 200);
  for (const a of [volts, clocks]) assert.ok(a.ticks.every((v, i) => !i || Math.abs(v - a.ticks[i - 1] - a.step) < 1e-6), 'even steps');
  assert.deepEqual(voltAxis({ mv: null, mhz: null }, 5).ticks, []);
});

test('a curve from the marks, its voltage at a clock, and what a value saves only where stock ran too', () => {
  const marks = (/** @type {number[][]} */ list) => list.map(([mv, mhz, seconds]) => ({ mv, mhz, seconds, temp: null }));
  const stock = curveOf(marks([[900, 2000, 10], [950, 2080, 10], [1000, 2160, 10]]));
  assert.deepEqual(stock, [[900, 2000], [950, 2080], [1000, 2160]]);
  assert.equal(voltAt(stock, 2120), 975);
  assert.deepEqual([voltAt(stock, 2000), voltAt(stock, 2080), voltAt(stock, 2160)], [900, 950, 1000]);
  assert.deepEqual([voltAt(stock, 1990), voltAt(stock, 2170), voltAt([], 2000)], [null, null, null]);
  assert.equal(savesOf(marks([[925, 2080, 10], [975, 2160, 10]]), stock), 25);
  assert.equal(savesOf(marks([[1010, 2080, 10]]), stock), -60, 'more than stock is negative');
  // Nearly all its time at clocks stock never reached: nothing can be said. Nor after a moment.
  assert.equal(savesOf(marks([[950, 2400, 95], [925, 2080, 5]]), stock), null);
  assert.equal(savesOf(marks([[925, 2080, 3]]), stock), null);
  assert.deepEqual([curveOf([]), linesOf([])], [[], []]);
});

test('a gap in stock’s clocks: no line through it, and nothing said of a value that ran there', () => {
  // As an RTX 5090 did: stock at 2,445–2,655 and at 2,895–2,940 MHz, the value tried between them.
  const marks = (/** @type {number[][]} */ list) => list.map(([mv, mhz, seconds]) => ({ mv, mhz, seconds, temp: null }));
  const stock = marks([[945, 2445, 10], [950, 2535, 10], [965, 2595, 10], [970, 2655, 10], [1075, 2895, 10], [1085, 2940, 30]]);
  const lines = linesOf(stock);
  assert.deepEqual(lines.map((l) => [Math.round(l[0][1]), Math.round(l[l.length - 1][1])]), [[2445, 2625], [2929, 2929]]);
  assert.equal(savesOf(marks([[1060, 2835, 20], [1060, 2850, 20]]), curveOf(stock, Infinity)), null, 'a guess across the gap');
  assert.equal(savesOf(marks([[1080, 2940, 20]]), curveOf(stock, Infinity)), 5);
});

test('ticks of a run’s time: seconds, minutes, hours', () => {
  assert.deepEqual(elapsedTicks(50, 5), [0, 10, 20, 30, 40, 50]);
  assert.deepEqual(elapsedTicks(320, 6), [0, 60, 120, 180, 240, 300]);
  assert.ok(elapsedTicks(4 * 3600, 5).length <= 6);
});

test('a run’s readings: only what is new is asked for, another run starts them afresh, an older service is asked once', async () => {
  const r = new RunReadings();
  assert.equal(r.path, '/api/gpu-test/samples');
  assert.equal(r.of(RUN.run), false);
  const at = RUN.points[100].at;
  assert.equal(r.take({ ...RUN, points: RUN.points.slice(0, 100), next: at }), true);
  assert.equal(r.path, `/api/gpu-test/samples?since=${at}`);
  assert.equal(r.of(RUN.run), true);
  const before = r.points;
  // Nothing new: the same array, so nothing is drawn again.
  assert.equal(r.take({ ...RUN, points: [], next: at }), false);
  assert.equal(r.points, before);
  assert.equal(r.take(since(RUN, at)), true);
  assert.equal(r.points.length, RUN.points.length);
  // A point it has already isn't taken twice.
  assert.equal(r.take({ ...RUN, points: RUN.points.slice(-3) }), false);
  assert.deepEqual([r.powerLimit, r.pinRating, r.groups.length], [600, 9.5, 5]);
  // How a value went changes without a new point.
  assert.equal(r.take({ ...RUN, points: [], groups: RUN.groups.map((g) => ({ ...g, state: 'held' })) }), true);
  const other = samples(LONG.slice(0, 2), { run: 'b' });
  assert.equal(r.take(other), true);
  assert.deepEqual([r.of(RUN.run), r.of('b'), r.points.length], [false, true, other.points.length]);
  assert.equal(r.take({ run: null, card: null, points: [], groups: [], next: 0 }), true, 'before any run');
  assert.equal(r.take(null), false);

  let asked = 0;
  const old = new RunReadings();
  const none = async () => { asked++; throw Object.assign(new Error('not found'), { status: 404 }); };
  assert.equal(await old.ask(none), false);
  assert.equal(await old.ask(none), false);
  assert.equal(asked, 1);
  const flaky = new RunReadings();
  assert.equal(await flaky.ask(async () => { throw new Error('offline'); }), false);
  assert.equal(await flaky.ask(async (path) => { assert.equal(path, '/api/gpu-test/samples'); return RUN; }), true);
});
