// The equaliser's maths (js/lib/eq.js) against the engine's: the curves in
// fixtures/eq/response.json are the engine's own numbers (candela-micfx's eq.rs
// test writes them, `UPDATE_GOLDEN=1 cargo test -p candela-micfx`), so the curve
// the editor draws is what the effects do.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  BAND_TYPES, MAX_BANDS, bandText, bandsOf, coefs, curve, gainAt, gainText, hasGain, hzAt, hzText, logPos, newBand, qFactor,
  responseDb, roundGain, roundHz, roundQ, stepHz,
} from '../js/lib/eq.js';

const GOLDEN = JSON.parse(readFileSync(new URL('./fixtures/eq/response.json', import.meta.url), 'utf8'));

test('the curve is the engine’s, at every frequency of every case', () => {
  assert.equal(GOLDEN.rate, 48000);
  assert.ok(GOLDEN.cases.length >= 10 && GOLDEN.hz.length >= 30);
  for (const c of GOLDEN.cases) {
    const bands = bandsOf({ bands: c.bands });
    assert.equal(bands.length, c.bands.length, c.name);
    GOLDEN.hz.forEach((/** @type {number} */ hz, /** @type {number} */ i) => {
      const got = responseDb(bands, GOLDEN.rate, hz);
      assert.ok(Math.abs(got - c.db[i]) < 1e-9, `${c.name} at ${hz} Hz: ${got} dB, the engine ${c.db[i]} dB`);
    });
  }
});

test('the cookbook’s filters have their gains', () => {
  const r = 48000;
  const db = (/** @type {number} */ x) => 20 * Math.log10(x);
  assert.ok(Math.abs(db(gainAt(coefs('peak', r, 1000, 6, 1), r, 1000)) - 6) < 1e-9);
  assert.ok(Math.abs(db(gainAt(coefs('low_shelf', r, 200, -4, 0.71), r, 10)) + 4) < 0.05);
  assert.ok(Math.abs(db(gainAt(coefs('high_shelf', r, 5000, 3, 0.71), r, 20000)) - 3) < 0.1);
  // A cut: −3 dB at its corner, flat far from it, whatever its gain says.
  assert.ok(Math.abs(db(gainAt(coefs('low_cut', r, 80, 12, Math.SQRT1_2), r, 80)) + 3.01) < 0.05);
  assert.ok(Math.abs(db(gainAt(coefs('high_cut', r, 8000, -6, Math.SQRT1_2), r, 100))) < 0.05);
  assert.deepEqual(BAND_TYPES.map((t) => t.value), ['peak', 'low_shelf', 'high_shelf', 'low_cut', 'high_cut']);
  assert.deepEqual(BAND_TYPES.map((t) => hasGain(t.value)), [true, true, true, false, false]);
});

test('bands that are off add nothing, and the bands as the service sends them are checked', () => {
  const peak = { type: /** @type {const} */ ('peak'), on: true, hz: 1000, gain_db: 6, q: 1 };
  assert.ok(Math.abs(responseDb([peak], 48000, 1000) - 6) < 1e-6);
  assert.equal(responseDb([{ ...peak, on: false }], 48000, 1000), 0);
  assert.equal(responseDb([], 48000, 1000), 0);
  assert.deepEqual(bandsOf({ bands: [peak, { type: 'wobble', hz: 1, gain_db: 0, q: 1 }, { type: 'peak', hz: 'x' }, null] }), [peak]);
  assert.deepEqual(bandsOf({ bands: Array.from({ length: 14 }, () => peak) }).length, MAX_BANDS);
  assert.deepEqual(bandsOf(null), []);
  // A band without `on` is on, as the service reads it.
  assert.equal(bandsOf({ bands: [{ type: 'low_cut', hz: 80, gain_db: 0, q: 0.71 }] })[0].on, true);
  const points = curve([peak], 101);
  assert.equal(points.length, 101);
  assert.deepEqual(points[0][0], 0);
  assert.deepEqual(points[100][0], 1);
  const top = points.reduce((a, b) => (b[1] > a[1] ? b : a));
  assert.ok(Math.abs(hzAt(top[0]) - 1000) / 1000 < 0.05, 'the curve peaks at the band');
});

test('positions across the editor, rounding and key steps', () => {
  assert.equal(logPos(20), 0);
  assert.equal(logPos(20000), 1);
  assert.ok(Math.abs(logPos(632.4555) - 0.5) < 1e-6, 'halfway in octaves');
  assert.ok(Math.abs(hzAt(logPos(1234)) - 1234) < 1e-9);
  assert.equal(logPos(5), 0, 'kept in the range');
  assert.deepEqual([roundHz(63.4), roundHz(1059.46), roundHz(10594), roundHz(25000), roundHz(3)], [63, 1060, 10600, 20000, 20]);
  assert.deepEqual([roundGain(2.74, 0.5, -18, 18), roundGain(-30, 0.5, -18, 18), roundGain(0.26, 0, -18, 18)], [2.5, -18, 0.5]);
  assert.deepEqual([roundQ(0.7071, 0.1, 10), roundQ(14, 0.1, 10)], [0.71, 10]);
  // Twelve small steps make an octave, as one big one does, up and down, on the
  // grid of twelfths around 1 kHz: the rounding never sticks or drifts.
  const near = (/** @type {number} */ a, /** @type {number} */ b) => Math.abs(a - b) / b < 0.03;
  for (const [from, to] of [[20, 40], [1000, 2000], [80, 160], [10000, 20000]]) {
    let hz = from;
    for (let i = 0; i < 12; i++) {
      const next = stepHz(hz, 1, false);
      assert.ok(next > hz, `a step up from ${hz} Hz moves`);
      hz = next;
    }
    assert.ok(near(hz, to), `twelve steps up from ${from} Hz: ${hz} Hz`);
    for (let i = 0; i < 12; i++) {
      const next = stepHz(hz, -1, false);
      assert.ok(next < hz, `a step down from ${hz} Hz moves`);
      hz = next;
    }
    assert.ok(near(hz, from), `and twelve down: ${hz} Hz`);
    assert.ok(near(stepHz(from, 1, true), to), `Shift: an octave up from ${from} Hz`);
  }
  assert.equal(stepHz(1000, 1, true), 2000, '1 kHz is on the grid');
  assert.equal(stepHz(stepHz(1000, 1, false), -1, false), 1000);
  assert.equal(stepHz(20, -1, false), 20, 'kept in the range');
  assert.equal(stepHz(20000, 1, true), 20000);
  assert.equal(stepHz(1000, 1, false, 20, 1020), 1020, 'and in the limits given');
  assert.ok(qFactor(true) > qFactor(false) && qFactor(false) > 1);
});

test('a band in words, and where a new band goes', () => {
  assert.equal(hzText(80), '80 Hz');
  assert.equal(hzText(1200), '1.2 kHz');
  assert.equal(hzText(12000), '12 kHz');
  assert.equal(hzText(999.6), '1000 Hz');
  assert.deepEqual([gainText(3), gainText(-2.5), gainText(0), gainText(-0.01)], ['+3 dB', '−2.5 dB', '0 dB', '0 dB']);
  assert.equal(bandText({ type: 'peak', on: true, hz: 1000, gain_db: 3, q: 1 }), 'Peak, 1 kHz, +3 dB, Q 1');
  assert.equal(bandText({ type: 'low_cut', on: true, hz: 80, gain_db: 0, q: 0.71 }), 'Low cut, 80 Hz, Q 0.71');
  // No bands: the middle (632 Hz). The four old bands (120 Hz, 400 Hz, 3 kHz,
  // 10 kHz): between 400 Hz and 3 kHz, the widest gap (2.9 octaves).
  assert.deepEqual(newBand([]), { type: 'peak', on: true, hz: 632, gain_db: 0, q: 1 });
  const four = [120, 400, 3000, 10000].map((f) => ({ type: /** @type {const} */ ('peak'), on: true, hz: f, gain_db: 0, q: 1 }));
  assert.equal(newBand(four).hz, 1100);
  // Between two bands when that is the widest gap.
  assert.equal(newBand([{ ...four[0], hz: 25 }, { ...four[0], hz: 16000 }]).hz, roundHz(Math.sqrt(25 * 16000)));
});
