// @ts-check
// The equaliser of Candela's audio effects (candela-micfx, eq.rs): each band's
// filter as the engine makes it (the Audio EQ Cookbook's biquads), the gain of
// the bands together at a frequency for the curve the editor draws
// (kit/eq.js), the words a band is said in, and the steps the editor's keys
// move a band by. Pure, so the tests check it against the engine's own numbers
// (test/fixtures/eq/response.json, which the engine's test writes).

import { formatNumber, messages } from './i18n.js';
import { isObj } from './util.js';

/** The words a band is said in, in the shell's area, as the editor's own. */
const t = messages('shell.eq', {
  peak: 'Peak',
  low_shelf: 'Low shelf',
  high_shelf: 'High shelf',
  low_cut: 'Low cut',
  high_cut: 'High cut',
  band: '{type}, {hz}, {gain}, Q {q}',
  cut: '{type}, {hz}, Q {q}',
});

/** The most bands an equaliser has (`max_bands` of `GET /api/micfx`). */
export const MAX_BANDS = 10;
/** The rate the curve is drawn for: the effects' own (Windows' default). */
export const RATE = 48000;
/** The frequencies the editor shows and a band may have. */
export const MIN_HZ = 20;
export const MAX_HZ = 20000;

/** A type of band and its name in the language on show. @param {BandType} type */
const bandType = (type) => ({ value: type, get label() { return t(type); } });

/** The types of band, as the service names them, and their names. */
export const BAND_TYPES = /** @type {BandType[]} */ (['peak', 'low_shelf', 'high_shelf', 'low_cut', 'high_cut']).map(bandType);

/** @typedef {'peak' | 'low_shelf' | 'high_shelf' | 'low_cut' | 'high_cut'} BandType */

/**
 * A band as the service keeps it.
 * @typedef {{ type: BandType, on: boolean, hz: number, gain_db: number, q: number }} Band
 */

/** A filter's coefficients, divided by a0. @typedef {{ b0: number, b1: number, b2: number, a1: number, a2: number }} Coefs */

/** Whether a band of this type has a gain (a cut has none). @param {string} type */
export const hasGain = (type) => type !== 'low_cut' && type !== 'high_cut';

/** A type's name. @param {string} type */
export const typeName = (type) => BAND_TYPES.find((x) => x.value === type)?.label ?? type;

/** The engine keeps a band's values as 32-bit floats; the curve uses them as it does. */
const f32 = Math.fround;

/** `v` kept between `lo` and `hi`. @param {number} v @param {number} lo @param {number} hi */
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

/**
 * cos and sin of the corner's angle, the corner kept below Nyquist.
 * @param {number} rate @param {number} hz @returns {[number, number]}
 */
function angle(rate, hz) {
  const w0 = (2 * Math.PI * clamp(hz, 1, rate * 0.45)) / rate;
  return [Math.cos(w0), Math.sin(w0)];
}

/** @param {number} b0 @param {number} b1 @param {number} b2 @param {number} a0 @param {number} a1 @param {number} a2 @returns {Coefs} */
const coefsOf = (b0, b1, b2, a0, a1, a2) => ({ b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 });

/**
 * A band's filter at `rate` Hz, as the engine makes it (a cut ignores the gain).
 * @param {string} type @param {number} rate @param {number} hz @param {number} gainDb @param {number} q
 * @returns {Coefs}
 */
export function coefs(type, rate, hz, gainDb, q) {
  const [cos, sin] = angle(rate, hz);
  const alpha = sin / (2 * Math.max(q, 0.05));
  const a = 10 ** (gainDb / 40);
  const k = 2 * Math.sqrt(a) * alpha;
  switch (type) {
    case 'low_cut':
      return coefsOf((1 + cos) / 2, -(1 + cos), (1 + cos) / 2, 1 + alpha, -2 * cos, 1 - alpha);
    case 'high_cut':
      return coefsOf((1 - cos) / 2, 1 - cos, (1 - cos) / 2, 1 + alpha, -2 * cos, 1 - alpha);
    case 'low_shelf':
      return coefsOf(
        a * ((a + 1) - (a - 1) * cos + k), 2 * a * ((a - 1) - (a + 1) * cos), a * ((a + 1) - (a - 1) * cos - k),
        (a + 1) + (a - 1) * cos + k, -2 * ((a - 1) + (a + 1) * cos), (a + 1) + (a - 1) * cos - k,
      );
    case 'high_shelf':
      return coefsOf(
        a * ((a + 1) + (a - 1) * cos + k), -2 * a * ((a - 1) + (a + 1) * cos), a * ((a + 1) + (a - 1) * cos - k),
        (a + 1) - (a - 1) * cos + k, 2 * ((a - 1) - (a + 1) * cos), (a + 1) - (a - 1) * cos - k,
      );
    default:
      return coefsOf(1 + alpha * a, -2 * cos, 1 - alpha * a, 1 + alpha / a, -2 * cos, 1 - alpha / a);
  }
}

/**
 * A filter's gain at `hz`, as a factor: |H(e^jw)|.
 * @param {Coefs} c @param {number} rate @param {number} hz
 */
export function gainAt(c, rate, hz) {
  const w = (2 * Math.PI * hz) / rate;
  const c1 = Math.cos(w), s1 = -Math.sin(w), c2 = Math.cos(2 * w), s2 = -Math.sin(2 * w);
  const num = Math.sqrt((c.b0 + c.b1 * c1 + c.b2 * c2) ** 2 + (c.b1 * s1 + c.b2 * s2) ** 2);
  const den = Math.sqrt((1 + c.a1 * c1 + c.a2 * c2) ** 2 + (c.a1 * s1 + c.a2 * s2) ** 2);
  return num / den;
}

/** One band's filter, with its values as the engine keeps them. @param {Band} b @param {number} rate */
export const bandCoefs = (b, rate) => coefs(b.type, rate, f32(b.hz), f32(b.gain_db), f32(b.q));

/**
 * The gain (dB) at `hz` of `bands` in a row at `rate` Hz: the sum of the bands
 * that are on, as the engine's `response_db`.
 * @param {readonly Band[]} bands @param {number} rate @param {number} hz
 */
export function responseDb(bands, rate, hz) {
  let sum = 0;
  for (const b of bands) {
    if (!b.on) continue;
    sum += 20 * Math.log10(Math.max(gainAt(bandCoefs(b, rate), rate, hz), 1e-12));
  }
  return sum;
}

/**
 * The bands of `settings.eq` as the service sends them, checked: those with a
 * known type and numbers, at most MAX_BANDS.
 * @param {unknown} eq
 * @returns {Band[]}
 */
export function bandsOf(eq) {
  const list = isObj(eq) && Array.isArray(eq.bands) ? eq.bands : [];
  /** @type {Band[]} */
  const out = [];
  for (const b of list) {
    if (!isObj(b) || !BAND_TYPES.some((x) => x.value === b.type)) continue;
    if (![b.hz, b.gain_db, b.q].every((x) => typeof x === 'number' && Number.isFinite(x))) continue;
    out.push({ type: /** @type {BandType} */ (b.type), on: b.on !== false, hz: b.hz, gain_db: b.gain_db, q: b.q });
    if (out.length === MAX_BANDS) break;
  }
  return out;
}

/** Where `hz` is across the editor, 0 at 20 Hz to 1 at 20 kHz. @param {number} hz */
export const logPos = (hz) => Math.log(clamp(hz, MIN_HZ, MAX_HZ) / MIN_HZ) / Math.log(MAX_HZ / MIN_HZ);

/** The frequency at `pos` across the editor (logPos's inverse). @param {number} pos */
export const hzAt = (pos) => MIN_HZ * (MAX_HZ / MIN_HZ) ** clamp(pos, 0, 1);

/**
 * A frequency as a band keeps it: whole hertz below 100, three figures above
 * (1060, not 1059.46), between the limits.
 * @param {number} hz @param {number} [lo] @param {number} [hi]
 */
export function roundHz(hz, lo = MIN_HZ, hi = MAX_HZ) {
  const v = hz < 100 ? Math.round(hz) : Number(hz.toPrecision(3));
  return clamp(v, lo, hi);
}

/** A gain on the grid of `step` (0.5 dB), between the limits. @param {number} db @param {number} step @param {number} lo @param {number} hi */
export function roundGain(db, step, lo, hi) {
  const s = step > 0 ? step : 0.5;
  return clamp(Number((Math.round(db / s) * s).toFixed(2)), lo, hi);
}

/** A Q with two decimals, between the limits. @param {number} q @param {number} lo @param {number} hi */
export const roundQ = (q, lo, hi) => clamp(Math.round(q * 100) / 100, lo, hi);

/**
 * A frequency one key press away: the next twelfth of an octave up or down
 * (`dir` 1 or −1), or the next octave with Shift (`big`), on the grid of
 * twelfths around 1 kHz, so steps never drift with the rounding and twelve of
 * them make an octave.
 * @param {number} hz @param {number} dir @param {boolean} big @param {number} [lo] @param {number} [hi]
 */
export function stepHz(hz, dir, big, lo = MIN_HZ, hi = MAX_HZ) {
  const n = Math.round(12 * Math.log2(Math.max(hz, 1) / 1000)) + Math.sign(dir) * (big ? 12 : 1);
  return roundHz(1000 * 2 ** (n / 12), lo, hi);
}
/** How far one key press moves a gain (dB): the step, 3 dB with Shift. @param {number} step @param {boolean} big */
export const gainStep = (step, big) => (big ? 3 : step > 0 ? step : 0.5);
/** How far one key press moves a Q: a sixth of an octave's factor, half an octave's with Shift. @param {boolean} big */
export const qFactor = (big) => 2 ** (big ? 1 / 2 : 1 / 6);

/**
 * A frequency in words: "80 Hz", "1.2 kHz", "12 kHz".
 * @param {number} hz
 */
export function hzText(hz) {
  if (hz < 1000) return `${Math.round(hz)} Hz`;
  const k = hz / 1000;
  return `${formatNumber(k, { maximumFractionDigits: k < 10 ? 2 : 1 })} kHz`;
}

/** A gain in words: "+3 dB", "−2.5 dB", "0 dB". @param {number} db */
export function gainText(db) {
  const v = Math.round(db * 10) / 10;
  if (v === 0) return '0 dB';
  return `${v > 0 ? '+' : '−'}${formatNumber(Math.abs(v), { maximumFractionDigits: 1 })} dB`;
}

/** A band in words, for its handle and its toast: "Peak, 1 kHz, +3 dB, Q 1". @param {Band} b */
export function bandText(b) {
  const said = { type: typeName(b.type), hz: hzText(b.hz), q: formatNumber(b.q, { maximumFractionDigits: 2 }) };
  return hasGain(b.type) ? t('band', { ...said, gain: gainText(b.gain_db) }) : t('cut', said);
}

/**
 * The band "Add band" puts in: a flat peak in the middle of the widest gap
 * between the bands there are (by octaves, the edges of the range counting),
 * so it lands where nothing is yet.
 * @param {readonly Band[]} bands
 * @returns {Band}
 */
export function newBand(bands) {
  const at = [0, ...bands.map((b) => logPos(b.hz)).sort((a, b) => a - b), 1];
  let mid = 0.5;
  let widest = -1;
  for (let i = 0; i < at.length - 1; i++) {
    const gap = at[i + 1] - at[i];
    if (gap > widest + 1e-9) {
      widest = gap;
      mid = (at[i] + at[i + 1]) / 2;
    }
  }
  return { type: 'peak', on: true, hz: roundHz(hzAt(mid)), gain_db: 0, q: 1 };
}

/**
 * The curve of `bands` across the editor: `n` points from 20 Hz to 20 kHz, each
 * `[pos, dB]` (pos 0 to 1 across).
 * @param {readonly Band[]} bands @param {number} n @param {number} [rate]
 * @returns {[number, number][]}
 */
export function curve(bands, n, rate = RATE) {
  // Each band's filter once, then the sum at every point (responseDb's sum).
  const filters = bands.filter((b) => b.on).map((b) => bandCoefs(b, rate));
  /** @type {[number, number][]} */
  const out = [];
  const count = Math.max(2, Math.round(n));
  for (let i = 0; i < count; i++) {
    const pos = i / (count - 1);
    const hz = hzAt(pos);
    let sum = 0;
    for (const c of filters) sum += 20 * Math.log10(Math.max(gainAt(c, rate, hz), 1e-12));
    out.push([pos, sum]);
  }
  return out;
}

/**
 * Where a band's handle sits up the editor (dB): at its gain, or for a cut at
 * its gain at its corner, which its Q sets (20·log10 Q: −3 dB at 0.71), so
 * dragging a cut's handle up makes it ring.
 * @param {Band} b
 */
export const handleDb = (b) => (hasGain(b.type) ? b.gain_db : 20 * Math.log10(Math.max(b.q, 1e-3)));

/** A cut's Q from where its handle is dragged to (handleDb's inverse). @param {number} db */
export const qAtDb = (db) => 10 ** (db / 20);
