// Game sessions (js/lib/sessions.js): the questions to the service, a session's figures
// as they are shown, and the difference to the last time: what counts as better or
// worse, what is only different, and what can't be compared.
import { afterEach, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { changedSince, dayOf, deleteSession, deleteSessions, figuresOf, gameOf, getSession, getSessions, GRAPHS, headlineOf, nameOf, partlyMeasured, powerOf, startSession, stopSession, whenOf } from '../js/lib/sessions.js';

const HOUR = 3_600_000;
/** @typedef {import('../js/lib/sessions.js').Session} Session */

/** @param {Partial<Session>} [more] @returns {Session} */
const session = (more = {}) => ({
  id: '1', kind: 'game', name: 'War Thunder', game: 'aces', begin: 0, end: HOUR, played_ms: HOUR, running: false,
  readings: { 'gpu.temp': { avg: 63.8, max: 70.6 }, 'cpu.temp': { avg: 61.2, max: 72.4 }, 'gpu.power': { avg: 241, max: 312 }, 'cpu.power': { avg: 88, max: 131 }, fan: { avg: 1130, max: 1480, of: 'Front intake' } },
  energy: { cpu_wh: 88, gpu_wh: 241 },
  frames: { fps: 117.6, low_1: 83.9, low_01: 61.2, under_60: 0.004, frames: 423_360, seconds: 3600 },
  ...more,
});
/** All figures by their key. @param {Session} s @param {Session | null} [previous] */
const byKey = (s, previous = null) => Object.fromEntries(figuresOf(s, previous).flatMap((g) => g.figures.map((f) => [f.key, f])));

describe('the questions', () => {
  const realFetch = globalThis.fetch;
  afterEach(() => { globalThis.fetch = realFetch; });

  test('each asks its route', async () => {
    /** @type {string[]} */
    const asked = [];
    globalThis.fetch = /** @type {any} */ (async (/** @type {string} */ path, /** @type {any} */ o) => {
      asked.push(`${o?.method ?? 'GET'} ${path} ${o?.body ?? ''}`.trim());
      return new Response('{}', { status: 200 });
    });
    await getSessions();
    await getSessions({ game: 'a game', limit: 3 });
    await getSession('1/2');
    await startSession('Cinebench');
    await stopSession();
    await deleteSession('1');
    await deleteSessions();
    assert.deepEqual(asked, [
      'GET /api/sessions', 'GET /api/sessions?game=a%20game&limit=3', 'GET /api/sessions/1%2F2', 'POST /api/sessions/start {"name":"Cinebench"}',
      'POST /api/sessions/stop {}', 'DELETE /api/sessions/1', 'DELETE /api/sessions',
    ]);
  });
});

test('names: a program without .exe, a recording without a name, today and yesterday', () => {
  assert.deepEqual([gameOf('Aces.EXE'), gameOf('aces'), gameOf(undefined)], ['aces', 'aces', '']);
  assert.deepEqual([nameOf(session()), nameOf(session({ name: '' })), nameOf(session({ kind: 'manual', name: '' }))], ['War Thunder', 'Game', 'Recording']);
  const now = new Date(2026, 11, 24, 0, 30).getTime();
  assert.equal(dayOf(new Date(2026, 11, 24, 0, 5).getTime(), now), 'Today');
  assert.equal(dayOf(new Date(2026, 11, 23, 23, 55).getTime(), now), 'Yesterday', 'by the calendar, not by hours');
  assert.match(dayOf(new Date(2026, 11, 22, 12).getTime(), now), /22/);
  assert.doesNotMatch(dayOf(new Date(2026, 11, 22, 12).getTime(), now), /2026/);
  assert.match(dayOf(new Date(2025, 11, 22, 12).getTime(), now), /2025/);
  assert.match(whenOf(new Date(2026, 11, 23, 20, 14).getTime(), now), /^Yesterday, .*14/);
  assert.equal(dayOf(new Date(2026, 11, 23, 12).getTime(), now, { within: true }), 'yesterday', 'in the middle of a sentence');
  assert.match(whenOf(new Date(2026, 11, 24, 0, 5).getTime(), now, { within: true }), /^today, /);
});

test('power is the sum of what is known, and says of what', () => {
  assert.deepEqual(powerOf(session()), { watts: 329, of: 'both' });
  assert.deepEqual(powerOf(session({ readings: { 'gpu.power': { avg: 241, max: 312 } } })), { watts: 241, of: 'gpu' });
  assert.equal(powerOf(session({ readings: {} })), null);
});

describe('figures', () => {
  test('without a last time there is nothing beside them; what the PC doesn’t have is left out', () => {
    const f = byKey(session());
    assert.deepEqual([f.fps.text, f.fps.was, f.fps.diff, f.fps.verdict], ['118 fps', '', '', '']);
    assert.equal(f.under60.text, '0.4 %', 'a little is not nothing');
    assert.equal(f.fan.note, 'Front intake');
    assert.equal(f.energy.text, '329 Wh');
    assert.ok(!('hotspot' in f) && !('coolant' in f) && !('gpuLoad' in f));
    assert.deepEqual(figuresOf(session({ readings: {}, energy: undefined, frames: undefined })), []);
  });

  test('the difference is that of the two numbers one sees', () => {
    // 70.6 → 71 and 68.4 → 68: 3, though 2.2 lie between them.
    const f = byKey(session(), session({ readings: { 'gpu.temp': { avg: 63.8, max: 68.4 } } })).gpu;
    assert.deepEqual([f.text, f.was, f.diff, f.verdict, f.word], ['71 °C', '68 °C', '+3', 'worse', 'worse']);
    assert.equal(f.spoken, '3 °C more', 'a screen reader says what the sign means');
  });

  test('better or worse only where one is, and past what chance does', () => {
    const was = (/** @type {number} */ fps, /** @type {number} */ gpu, /** @type {number} */ watts, under = 0.004) => session({
      frames: { fps, low_1: 83.9, low_01: 61.2, under_60: under, frames: 1, seconds: 3600 }, readings: { 'gpu.temp': { avg: 63.8, max: gpu }, 'gpu.power': { avg: watts, max: 312 } } });
    let f = byKey(session(), was(108.7, 75.2, 280, 0.031));
    assert.deepEqual([f.fps.diff, f.fps.verdict], ['+9', 'better']);
    assert.deepEqual([f.gpu.diff, f.gpu.verdict], ['−4', 'better'], 'cooler is better');
    assert.deepEqual([f.gpuPower.diff, f.gpuPower.verdict], ['−39', ''], 'less power is only less');
    assert.deepEqual([f.under60.diff, f.under60.verdict], ['−2.6', 'better']);
    assert.deepEqual([f.low1.diff, f.low1.verdict], ['same', '']);
    f = byKey(session(), was(115, 69.8, 241));
    assert.deepEqual([f.fps.diff, f.fps.verdict], ['+3', ''], 'under 3 %');
    assert.deepEqual([f.gpu.diff, f.gpu.verdict], ['+1', ''], 'one degree is the weather');
    f = byKey(session(), was(140, 60, 241));
    assert.deepEqual([f.fps.verdict, f.gpu.verdict], ['worse', 'worse']);
  });

  test('a figure the last time didn’t have stands alone; power of another kind isn’t compared', () => {
    const f = byKey(session(), session({ frames: undefined }));
    assert.deepEqual([f.fps.text, f.fps.was, f.fps.diff], ['118 fps', '', '']);
    const only = session({ readings: { 'gpu.power': { avg: 200, max: 300 } } });
    const power = (/** @type {Session} */ a, /** @type {Session} */ b) => headlineOf(a, b).find((x) => x.key === 'power');
    assert.deepEqual([power(session(), session())?.diff, power(session(), only)?.diff], ['same', '']);
    assert.equal(power(only, only)?.label, 'GPU power');
  });

  test('the headline: how it ran, how hot, what it drew', () => {
    assert.deepEqual(headlineOf(session()).map((f) => `${f.label}: ${f.text}`), ['Frame rate: 118 fps', '1 % low: 84 fps', 'GPU at most: 71 °C', 'CPU at most: 72 °C', 'CPU + GPU power: 329 W']);
  });
});

test('a frame rate of only a part of the time is said to be one', () => {
  const of = (/** @type {number} */ seconds) => partlyMeasured(session({ frames: { fps: 100, under_60: 0, frames: 1, seconds } }));
  assert.deepEqual([of(3600), of(3300), of(1800), partlyMeasured(session({ frames: undefined }))], [false, false, true, false]);
});

test('each graph has one unit', () => {
  const unit = (/** @type {string} */ r) => (r === 'game.fps' ? 'fps' : r.endsWith('.power') ? 'W' : r.endsWith('.load') ? '%' : '°C');
  for (const g of GRAPHS) assert.equal(new Set(g.readings.map(unit)).size, 1, g.key);
});

test('what the graphics card ran with is told only where it changed and is known of both', () => {
  /** @param {import('../js/lib/sessions.js').Card} [now] @param {import('../js/lib/sessions.js').Card} [was] */
  const since = (now, was) => changedSince(session({ gpu: now }), session({ gpu: was }));
  const quiet = /** @type {const} */ ({ kind: 'preset', preset: 'Quiet', power_limit_w: 450, core_offset_mhz: 120 });
  const stock = /** @type {const} */ ({ kind: 'default' });
  assert.equal(since({ driver: '581.15', tuning: quiet }, { driver: '576.02', tuning: stock }), 'driver 576.02 → 581.15, preset Default → Quiet');
  assert.equal(since({ driver: '581.15', tuning: quiet }, { driver: '581.15', tuning: { ...quiet } }), '', 'the same');
  assert.equal(since({ tuning: quiet }, { driver: '581.15' }), '', 'not known of both');
  assert.equal(since({ driver: '581.15', tuning: quiet }), '');
  assert.equal(changedSince(session({ gpu: { tuning: quiet } }), null), '');
  // No name says these: the numbers do.
  assert.equal(since({ tuning: { kind: 'own', power_limit_w: 400, core_offset_mhz: 90 } }, { tuning: stock }), 'preset Default → own settings, power limit 400 W, core +90 MHz');
  assert.equal(since({ tuning: { kind: 'own', core_offset_mhz: -15, mem_offset_mhz: 1000 } }, { tuning: { kind: 'own', core_offset_mhz: 90 } }), 'core +90 → −15 MHz, memory Default → +1,000 MHz');
  assert.equal(since({ tuning: { ...quiet, power_limit_w: 430 } }, { tuning: quiet }), 'power limit 450 → 430 W', 'the preset was changed');
  assert.equal(since({ tuning: { kind: 'own', power_limit_pct: -10, voltage_mv: 1050 } }, { tuning: { kind: 'own', voltage_mv: 1100 } }), 'power limit Default → −10 %, voltage 1,100 → 1,050 mV');
  assert.equal(since({ tuning: { kind: 'own', core_offset_mhz: 90 } }, { tuning: { kind: 'own', core_offset_mhz: 90, core_clock_max_mhz: 1905 } }), 'clock limit 1,905 MHz → Default');
  assert.equal(since({ tuning: stock }, { tuning: { kind: 'own', core_clock_max_mhz: 1905 } }), 'preset own settings → Default');
});
