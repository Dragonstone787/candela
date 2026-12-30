// The sensor history's client (js/lib/history.js): the questions it asks the
// service, with a fetch of the test's own, and the kit's graph series and
// timeline marks it makes from the answers.
import { test, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { ApiError } from '../js/lib/api.js';
import {
  bandOf, combineReadings, exportUrl, fillSeries, getEvents, getHistory, getHistoryReadings, getHistorySettings, eventRows, graphSeries,
  historySeries, joinAnswers, putHistorySettings, stepTimes,
} from '../js/lib/history.js';
import { Series } from '../js/lib/series.js';

const realFetch = globalThis.fetch;
afterEach(() => { globalThis.fetch = realFetch; });

/** A fetch that answers `body` with `status` and keeps each request. */
function fakeFetch(body, status = 200) {
  /** @type {{ path: string, method: string, body: unknown }[]} */
  const asked = [];
  globalThis.fetch = async (path, opts) => {
    asked.push({ path: String(path), method: opts.method, body: opts.body === undefined ? undefined : JSON.parse(opts.body) });
    return new Response(JSON.stringify(body), { status });
  };
  return asked;
}

// Five-minute steps over the last 20 minutes, with a gap, as the service answers.
const T0 = Date.UTC(2026, 11, 12, 8, 0, 0);
const MIN = 60_000;
const STEPPED = {
  from: T0 + 2 * MIN, to: T0 + 22 * MIN, step_s: 300, source: 'minutes',
  t: [T0, T0 + 5 * MIN, T0 + 10 * MIN, T0 + 15 * MIN, T0 + 20 * MIN],
  readings: [
    { name: 'cpu.temp', label: 'CPU', unit: '°C',
      min: [41.25, 44, null, 50, 52.5], avg: [45.07, 46.5, null, 55.25, 53], max: [61.5, 49, null, 71, 54] },
    { name: 'fan:corsair:ABC/fan1', label: 'Rear fan (Commander PRO)', unit: 'RPM',
      min: [900, 900, null, 1100, 1200], avg: [910, 905, null, 1150, 1210], max: [930, 910, null, 1300, 1220] },
  ],
  latest_ms: T0 + 21 * MIN + 30_000,
};

test('a history question names its readings, its time and its points or step', async () => {
  const asked = fakeFetch(STEPPED);
  const answer = await getHistory({ readings: ['cpu.temp', 'fan:corsair:ABC/fan1'], from: '-24h', to: 'now', points: 1200.4 });
  assert.deepEqual(answer, STEPPED);
  assert.equal(asked[0].path, '/api/history?readings=cpu.temp,fan%3Acorsair%3AABC%2Ffan1&from=-24h&to=now&points=1200');
  // Times as numbers, Dates or ISO with an offset (its + must reach the service as %2B).
  await getHistory({ readings: ['coolant'], from: new Date(T0), to: T0 + 1000.6, step: 1 });
  assert.equal(asked[1].path, `/api/history?readings=coolant&from=${T0}&to=${T0 + 1001}&step=1`);
  await getHistory({ readings: ['coolant'], from: '2026-12-12T09:00:00+01:00', points: 1e9 });
  assert.equal(asked[2].path, '/api/history?readings=coolant&from=2026-12-12T09%3A00%3A00%2B01%3A00&points=4000');
  // The service's reason when it refuses.
  fakeFetch({ error: 'at most 32 readings at once' }, 400);
  await assert.rejects(getHistory({ readings: ['a'] }), (e) => e instanceof ApiError && e.status === 400 && /at most 32/.test(e.message));
});

test('the CSV file’s address asks the same', () => {
  assert.equal(exportUrl({ readings: ['cpu.temp', 'coolant'], from: '-7d', to: 'now', step: 60 }),
    '/api/history/export?readings=cpu.temp,coolant&from=-7d&to=now&step=60');
  assert.equal(exportUrl({ readings: ['cpu.temp'], from: 1, to: 2, session: '12' }), '/api/history/export?readings=cpu.temp&from=1&to=2&session=12');
});

test('the readings and the settings: read anywhere, changed from this PC only', async () => {
  let asked = fakeFetch({ readings: [{ name: 'cpu.temp', label: 'CPU', unit: '°C', group: 'Common', default: true, logged: true, available: true, stored: true }], max_logged: 512, max_asked: 32 });
  const list = await getHistoryReadings();
  assert.equal(asked[0].path, '/api/history/readings');
  assert.equal(list.readings[0].group, 'Common');

  const settings = { enabled: true, readings: ['gpu.hotspot'], excluded: [], raw_hours: 48, days: 30, max_mb: 256 };
  asked = fakeFetch({ settings, status: { logging: true, readings: 9, error: null, bytes: 1, files: 3, oldest_ms: T0 }, defaults: [], limits: {} });
  assert.equal((await getHistorySettings()).settings.raw_hours, 48);
  await putHistorySettings({ raw_hours: 48, readings: ['gpu.hotspot'] });
  assert.deepEqual(asked.map((a) => [a.method, a.path, a.body]), [
    ['GET', '/api/history/settings', undefined],
    ['PUT', '/api/history/settings', { raw_hours: 48, readings: ['gpu.hotspot'] }],
  ]);
  fakeFetch({ error: 'only possible from the PC Candela runs on' }, 403);
  await assert.rejects(putHistorySettings({ days: 7 }), (e) => e instanceof ApiError && e.status === 403);
});

test('events by time and kind, and as marks on a graph’s timeline', async () => {
  const events = [
    { t: T0 + 1000, kind: 'game', what: 'started', text: 'War Thunder started', subject: 'War Thunder' },
    { t: T0 + 9000, kind: 'alert', what: 'raised', text: 'Critical temperature: too hot (CPU 96.0 °C)', subject: 'a2' },
    { t: T0 + 12000, kind: 'device', what: 'error', text: 'Commander PRO: no answer' },
    { t: T0 + 15000, kind: 'alert', what: 'cleared', text: 'Critical temperature: cooled down' },
  ];
  const asked = fakeFetch({ from: T0, to: T0 + 60_000, more: false, events });
  const answer = await getEvents({ from: T0, to: '-1m', kinds: ['game', 'alert'], limit: 50 });
  assert.equal(asked[0].path, `/api/history/events?from=${T0}&to=-1m&kinds=game,alert&limit=50`);
  await getEvents();
  assert.equal(asked[1].path, '/api/history/events');
  assert.deepEqual(eventRows(answer.events), [
    { t: T0 + 15000, first: T0 + 15000, count: 1, text: 'Critical temperature: cooled down', tone: '' },
    { t: T0 + 12000, first: T0 + 12000, count: 1, text: 'Commander PRO: no answer', tone: 'warn' },
    { t: T0 + 9000, first: T0 + 9000, count: 1, text: 'Critical temperature: too hot (CPU 96.0 °C)', tone: 'bad' },
    { t: T0 + 1000, first: T0 + 1000, count: 1, text: 'War Thunder started', tone: '' },
  ]);
});

test('the same event again right after is one row with how often, in the newest one’s words', () => {
  const ev = (/** @type {number} */ min, /** @type {string} */ kind, /** @type {string} */ what, /** @type {string} */ text, subject = '') => (
    /** @type {any} */ ({ t: T0 + min * MIN, kind, what, text, ...(subject ? { subject } : {}) }));
  const rows = eventRows([
    ev(0, 'device', 'error', 'Card stopped working: lost; again in 30 s', 'gpu'),
    ev(4, 'device', 'error', 'Card stopped working: lost; again in 30 s', 'gpu'),
    ev(12, 'device', 'error', 'Card stopped working: lost; again in 2 min', 'gpu'),
    ev(13, 'device', 'error', 'Hub stopped working: lost; again in 30 s', 'hub'),
    ev(14, 'device', 'error', 'Card stopped working: lost; again in 2 min', 'gpu'),
    ev(15, 'device', 'failed', 'Candela gave up on Card: lost', 'gpu'),
    ev(16, 'profile', 'switched', 'Profile A'),
    ev(17, 'profile', 'switched', 'Profile B'),
  ]);
  assert.deepEqual(rows.map((r) => [(r.first - T0) / MIN, (r.t - T0) / MIN, r.count, r.tone]), [
    [17, 17, 1, ''], [16, 16, 1, ''], [15, 15, 1, 'bad'], [14, 14, 1, 'warn'], [13, 13, 1, 'warn'], [0, 12, 3, 'warn'],
  ]);
  assert.match(rows[5].text, /2 min$/);
  assert.deepEqual(eventRows([]), []);
});

test('a history answer becomes the kit graph’s series, steps in their middle and gaps kept', () => {
  const s = historySeries(STEPPED, 'cpu.temp', { size: 100 });
  assert.ok(s instanceof Series);
  assert.equal(s.size, 100);
  const points = Array.from({ length: s.count }, (_, k) => [s.time(k) - T0, s.at(k)]);
  assert.deepEqual(points.map(([t]) => t), [2.5 * MIN, 7.5 * MIN, 12.5 * MIN, 17.5 * MIN, 21.5 * MIN],
    'each step in its middle, the last one not past the last second logged');
  assert.deepEqual(points.map(([, v]) => (Number.isNaN(v) ? 'gap' : v)), [45.07, 46.5, 'gap', 55.25, 53]);
  // The graph's statistics leave the gap out.
  assert.deepEqual(s.stats(), { min: 45.07, avg: (45.07 + 46.5 + 55.25 + 53) / 4, max: 55.25, n: 4 });
  // The highest of each step, for a graph of the peaks.
  const peaks = historySeries(STEPPED, 'cpu.temp', { pick: 'max' });
  assert.deepEqual(Array.from({ length: peaks.count }, (_, k) => peaks.at(k)).filter((v) => !Number.isNaN(v)), [61.5, 49, 71, 54]);

  // Each second's own value at its second; live values go on after it in order,
  // and a graph watching the series hears of each.
  const T1 = T0 + 3600_000;
  const seconds = {
    from: T1, to: T1 + 3000, step_s: 1, source: 'seconds', t: [T1, T1 + 1000, T1 + 2000, T1 + 3000],
    readings: [{ name: 'coolant', label: 'Coolant', unit: '°C', v: [31.2, 31.25, null, 31.3] }],
    latest_ms: T1 + 3000,
  };
  const live = new Series(10);
  let heard = 0;
  live.watch(() => { heard++; });
  assert.equal(fillSeries(live, seconds, 'coolant'), 4);
  live.push(31.35, T1 + 4000);
  assert.equal(heard, 5);
  assert.deepEqual(Array.from({ length: live.count }, (_, k) => live.time(k) - T1), [0, 1000, 2000, 3000, 4000]);
  assert.ok(Number.isNaN(live.at(2)));
  assert.equal(live.last, 31.35);

  // Every reading, as <cd-graph .series=…> takes them; a reading the answer lacks fills nothing.
  const all = graphSeries(STEPPED, { size: 600 });
  assert.deepEqual(all.map((g) => [g.key, g.label, g.unit, g.data.count, g.data.size]), [
    ['cpu.temp', 'CPU', '°C', 5, 600],
    ['fan:corsair:ABC/fan1', 'Rear fan (Commander PRO)', 'RPM', 5, 600],
  ]);
  assert.equal(fillSeries(new Series(4), STEPPED, 'gpu.temp'), 0);
});

test('several readings as one line: their highest each step, or their sum (a reading not kept left out, a step one of them lacks a gap)', () => {
  const T0 = Date.UTC(2026, 11, 21, 8, 0, 0);
  const seconds = {
    from: T0, to: T0 + 2000, step_s: 1, source: 'seconds', t: [T0, T0 + 1000, T0 + 2000], latest_ms: T0 + 2000,
    readings: [
      { name: 'a', label: 'A', unit: 'W', v: [300, 310, null] },
      { name: 'b', label: 'B', unit: 'W', v: [100, null, 120] },
    ],
  };
  assert.deepEqual(combineReadings(/** @type {any} */ (seconds), ['a', 'b']), [300, 310, 120]);
  assert.deepEqual(combineReadings(/** @type {any} */ (seconds), ['a', 'b'], 'sum'), [400, null, null]);
  assert.deepEqual(combineReadings(/** @type {any} */ (seconds), ['a', 'gone'], 'sum'), [300, 310, null]);
  assert.deepEqual(combineReadings(/** @type {any} */ (seconds), ['a']), [300, 310, null]);
  assert.equal(combineReadings(/** @type {any} */ (seconds), ['gone'], 'sum'), null);
  // In minutes: the highest of the peaks, the sum of the averages.
  const minutes = {
    from: T0, to: T0 + 60_000, step_s: 60, source: 'minutes', t: [T0, T0 + 60_000], latest_ms: T0 + 90_000,
    readings: [
      { name: 'a', label: 'A', unit: 'W', min: [1, 1], avg: [300, 320], max: [350, 400] },
      { name: 'b', label: 'B', unit: 'W', min: [1, 1], avg: [80, 90], max: [150, 160] },
    ],
  };
  assert.deepEqual(combineReadings(/** @type {any} */ (minutes), ['a', 'b']), [350, 400]);
  assert.deepEqual(combineReadings(/** @type {any} */ (minutes), ['a', 'b'], 'sum'), [380, 410]);
  assert.deepEqual(combineReadings(/** @type {any} */ (minutes), ['a']), [300, 320]);
});

test('a line with its band: each step’s average between its lowest and highest', () => {
  const r = STEPPED.readings;
  assert.deepEqual(bandOf(STEPPED, ['cpu.temp']), { avg: r[0].avg, low: r[0].min, high: r[0].max });
  const two = { ...STEPPED, readings: [r[0], { ...r[0], name: 'gpu.temp', min: [40, 45, 38, 49, 60], avg: [42, 48, 39, 50, 61], max: [70, 49, 41, 52, 66] }] };
  // The highest of two at a time; where one has no value, the other's.
  assert.deepEqual(bandOf(two, ['cpu.temp', 'gpu.temp']), {
    avg: [45.07, 48, 39, 55.25, 61], low: [41.25, 45, 38, 50, 60], high: [70, 49, 41, 71, 66],
  });
  // A sum has no band: they needn't have been at their highest together.
  assert.deepEqual(bandOf(two, ['cpu.temp', 'gpu.temp', 'not.kept'], 'sum'), { avg: [45.07 + 42, 94.5, null, 105.25, 114], low: null, high: null });
  assert.deepEqual(bandOf(two, ['cpu.temp', 'not.kept'], 'sum')?.high, r[0].max, 'one of them kept: it alone');
  assert.equal(bandOf(two, ['not.kept']), null);
  const seconds = { ...STEPPED, step_s: 1, readings: [{ name: 'a', label: 'a', unit: '', v: [1, 2, null, 4, 5] }] };
  assert.deepEqual(bandOf(seconds, ['a']), { avg: [1, 2, null, 4, 5], low: null, high: null });
  assert.deepEqual(stepTimes(STEPPED).map((t) => t - T0), [2.5 * MIN, 7.5 * MIN, 12.5 * MIN, 17.5 * MIN, 21.5 * MIN]);
  assert.deepEqual(stepTimes(seconds), STEPPED.t);
});

test('an answer goes on with its end asked again, takes other readings in, and drops what is too old', () => {
  const reading = (/** @type {string} */ name, /** @type {(number | null)[]} */ v) => ({ name, label: name, unit: '', min: v, avg: v, max: v });
  const at = (/** @type {number[]} */ k) => k.map((x) => T0 + x * 5 * MIN);
  const have = { ...STEPPED, t: at([0, 1, 2]), readings: [reading('a', [1, 2, 3])], latest_ms: T0 + 11 * MIN };
  const end = { ...STEPPED, to: T0 + 23 * MIN, t: at([2, 3, 4]), readings: [reading('a', [3.5, null, 5])], latest_ms: T0 + 23 * MIN };
  const on = joinAnswers(have, end, T0 + 1);
  assert.deepEqual(on.t, at([1, 2, 3, 4]));
  assert.deepEqual(on.readings, [reading('a', [2, 3.5, null, 5])], 'the step that was still running counts anew');
  assert.deepEqual([on.latest_ms, on.to], [T0 + 23 * MIN, T0 + 23 * MIN]);
  const more = joinAnswers(on, { ...STEPPED, t: at([0, 1, 2, 3, 4]), readings: [reading('b', [9, 8, 7, 6, 5])] }, T0 + 1);
  assert.deepEqual(more.readings, [reading('a', [2, 3.5, null, 5]), reading('b', [8, 7, 6, 5])]);
});
