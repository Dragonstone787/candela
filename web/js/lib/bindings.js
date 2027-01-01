// @ts-check
// Bindings of parameters to signals, and threshold rules (no DOM): the maths the
// service does with them, so the editors can preview it, and the words that
// describe them. The service's own code is candela-core's `param.rs` and
// `signals/thresholds.rs`; these follow it step for step.

import { clamp, isObj, num } from './util.js';
import { fmtNum } from './format.js';
import { messages } from './i18n.js';

const tr = messages('lighting.binding-words', {
  'of.sum': '{a} plus {b}',
  'of.diff': '{a} minus {b}',
  onCurve: 'on a curve',
  smoothing: 'smoothing {s} s',
  crosses: 'crosses {value}',
  or: '{a} or {b}',
  waits: 'Waits to {what}',
  'op.max': 'Higher of the two',
  'op.min': 'Lower of the two',
  'op.avg': 'Average',
  'op.sum': 'Sum',
  'op.diff': 'Difference',
  'of.max': 'higher of {a} and {b}',
  'of.min': 'lower of {a} and {b}',
  'of.avg': 'average of {a} and {b}',
  chooseASignal: 'Choose a signal',
  rises: 'rises above {value}',
  falls: 'falls below {value}',
  leaves: 'leaves {from}–{to}',
  enters: 'enters {from}–{to}',
  hasNoThresholdYet: 'has no threshold yet',
  'again.below': 'drops below {value}',
  'again.above': 'rises above {value}',
  off: 'Off',
  noValueRightNow: 'No value right now',
  'waits.below': 'drop below {value}',
  'waits.above': 'rise above {value}',
  ready: 'Ready',
  'need.signal': 'Choose the signal to watch.',
  'need.value': 'Give the value it fires at.',
  'need.numbers': 'The values must be numbers.',
  'need.margin': 'The margin can’t be negative.',
  'need.name': 'Give the event a name (1 to {max} characters).',
});

/**
 * Ways a binding joins its signal with a second one (`combine.op`), as the service
 * names them, with their names for people. The highest first: "the hotter of the
 * CPU and the GPU" is what people want most.
 */
export const COMBINE_OPS = [
  { value: 'max', get label() { return tr('op.max'); } },
  { value: 'min', get label() { return tr('op.min'); } },
  { value: 'avg', get label() { return tr('op.avg'); } },
  { value: 'sum', get label() { return tr('op.sum'); } },
  { value: 'diff', get label() { return tr('op.diff'); } },
];

/** Most points a binding's curve may have (the service's limit). */
export const MAX_CURVE_POINTS = 32;
/** Longest `smooth_ms` the service takes: ten minutes. */
export const MAX_SMOOTH_MS = 600000;
/** Longest signal and event names a threshold rule takes, in characters. */
export const MAX_NAME = 128;

/**
 * A finite number from a list of signal values, or null.
 * @param {Record<string, unknown> | null | undefined} values
 * @param {unknown} name
 * @returns {number | null}
 */
function valueOf(values, name) {
  if (!values || typeof name !== 'string' || !name) return null;
  const v = values[name];
  return typeof v === 'number' && Number.isFinite(v) ? v : null;
}

/**
 * `v` through a curve of `[in, out]` points sorted by input: straight lines between
 * them, flat beyond the first and the last. At a step (two points at one input)
 * the later point applies from that input on.
 * @param {number[][]} points
 * @param {number} v
 */
export function curveAt(points, v) {
  const first = points[0], last = points[points.length - 1];
  if (v < first[0]) return first[1];
  if (v >= last[0]) return last[1];
  for (let i = 0; i < points.length - 1; i++) {
    const [x0, y0] = points[i], [x1, y1] = points[i + 1];
    // The points before ended at or below v, so x0 <= v < x1 here.
    if (v < x1) return y0 + ((y1 - y0) * (v - x0)) / (x1 - x0);
  }
  return last[1];
}

/**
 * What a binding makes of input `v`: through its curve, or linearly from `input`
 * onto `output`; both clamp at their ends.
 * @param {Record<string, any>} b
 * @param {number} v
 */
export function mapBinding(b, v) {
  if (Array.isArray(b?.curve) && b.curve.length) return curveAt(b.curve, v);
  const [i0, i1] = Array.isArray(b?.input) ? b.input : [0, 1];
  const [o0, o1] = Array.isArray(b?.output) ? b.output : [0, 1];
  const span = i1 - i0;
  const t = Math.abs(span) < 1e-9 ? (v >= i1 ? 1 : 0) : clamp((v - i0) / span, 0, 1);
  return o0 + (o1 - o0) * t;
}

/**
 * Two values joined as `op` says (`a` is the binding's signal, `b` the second one).
 * @param {string} op
 * @param {number} a
 * @param {number} b
 */
export function combineValues(op, a, b) {
  switch (op) {
    case 'min': return Math.min(a, b);
    case 'max': return Math.max(a, b);
    case 'avg': return (a + b) / 2;
    case 'sum': return a + b;
    case 'diff': return a - b;
    default: return a;
  }
}

/**
 * The input a binding takes from `values` (signal name → value): its signal's
 * value, joined with the second signal when it combines two. With one of the two
 * missing, the lower, the higher and the average take the one there is; a sum and
 * a difference need both. Null while there is nothing to take.
 * @param {Record<string, any>} b
 * @param {Record<string, unknown> | null | undefined} values
 * @returns {number | null}
 */
export function bindingInput(b, values) {
  const a = valueOf(values, b?.signal);
  const c = b?.combine;
  if (!isObj(c) || typeof c.with !== 'string' || !c.with.trim()) return a;
  const other = valueOf(values, c.with);
  if (a !== null && other !== null) return combineValues(c.op, a, other);
  return ['min', 'max', 'avg'].includes(c.op) ? (a ?? other) : null;
}

/**
 * The input a binding uses with a deadband of `band`: `v`, unless it is within
 * `band` of the value held (`held`), which then stays. Nothing is held while the
 * value is missing. Gives the value used, which is also what is held next.
 * @param {number | null} held
 * @param {number | null} v
 * @param {number} band
 * @returns {number | null}
 */
export function holdInput(held, v, band) {
  if (v !== null && held !== null && Math.abs(v - held) < band) return held;
  return v;
}

/**
 * What a binding gives while its signal is missing or stale: its `fallback`, else
 * the bottom of its mapping (the first point of its curve, or `output[0]`).
 * @param {Record<string, any>} b
 */
export function fallbackValue(b) {
  if (typeof b?.fallback === 'number' && Number.isFinite(b.fallback)) return b.fallback;
  if (Array.isArray(b?.curve) && b.curve.length) return num(b.curve[0][1]);
  return num(Array.isArray(b?.output) ? b.output[0] : 0);
}

/**
 * A binding's smoothing time in seconds: `smooth_ms` when it has one (it wins over
 * `smoothing`), else `smoothing`.
 * @param {Record<string, any>} b
 */
export function smoothingSeconds(b) {
  return typeof b?.smooth_ms === 'number' && Number.isFinite(b.smooth_ms) ? b.smooth_ms / 1000 : Math.max(0, num(b?.smoothing));
}

/**
 * Sets a binding's smoothing time, in the field it uses: `smooth_ms` when it has
 * one, else `smoothing` in seconds. A binding without the newer field keeps the
 * form it had, so older versions of Candela read it the same.
 * @param {Record<string, any>} b
 * @param {number} seconds
 */
export function setSmoothingSeconds(b, seconds) {
  const s = Math.max(0, num(seconds));
  if (typeof b.smooth_ms === 'number') b.smooth_ms = Math.min(MAX_SMOOTH_MS, Math.round(s * 1000));
  else b.smoothing = s;
  return b;
}

/** Rounded to six significant digits, for numbers people read back. @param {number} v */
const tidy = (v) => Number(v.toPrecision(6));

/**
 * A curve that gives what a binding's straight line gives: its ends and its middle.
 * @param {Record<string, any>} b
 * @returns {number[][]}
 */
export function curveFromLinear(b) {
  const [i0, i1] = Array.isArray(b?.input) ? b.input.map((x) => num(x)) : [0, 1];
  const lo = Math.min(i0, i1), hi = Math.max(i0, i1);
  if (hi - lo < 1e-9) {
    const [o0, o1] = Array.isArray(b?.output) ? b.output.map((x) => num(x)) : [0, 1];
    return [[tidy(lo), tidy(o0)], [tidy(lo + 1), tidy(o1)]];
  }
  const linear = { input: [i0, i1], output: b?.output };
  return [lo, (lo + hi) / 2, hi].map((x) => [tidy(x), tidy(mapBinding(linear, x))]);
}

/**
 * The points sorted by input, the order the service needs (equal inputs keep their
 * order: a step).
 * @param {number[][]} points
 */
export const sortCurve = (points) => points.map((p, i) => ({ p, i })).sort((a, b) => a.p[0] - b.p[0] || a.i - b.i).map((x) => x.p);

/** Short names of the ways to combine, for summaries ("higher of a and b"). */
const COMBINE_TEXT = {
  max: (a, b) => tr('of.max', { a, b }),
  min: (a, b) => tr('of.min', { a, b }),
  avg: (a, b) => tr('of.avg', { a, b }),
  sum: (a, b) => tr('of.sum', { a, b }),
  diff: (a, b) => tr('of.diff', { a, b }),
};

/**
 * The input range when a binding gets another reading: the new reading's usual range,
 * unless somebody chose `input` for the old one and it still means something, so both
 * have the same unit. `before` and `after` are the readings as the pickers list them.
 * @param {number[]} input
 * @param {{ range?: number[], unit?: string } | null} before
 * @param {{ range?: number[], unit?: string }} after
 */
export function inputForReading(input, before, after) {
  if (!Array.isArray(after.range)) return input;
  const same = (/** @type {number[]} */ r) => input[0] === r[0] && input[1] === r[1];
  const chosen = !same([0, 1]) && !(Array.isArray(before?.range) && same(before.range));
  if (chosen && (!before || (before.unit || '') === (after.unit || ''))) return input;
  return [num(after.range[0]), num(after.range[1], 1)];
}

/**
 * The input range when a reading's name is typed in full and left (not picked):
 * as for a picked one ([`inputForReading`]) when it is another reading Candela
 * knows, `after`; as it was otherwise.
 * @param {number[]} input @param {string} current  The reading before. @param {string} name  The one typed.
 * @param {{ range?: number[], unit?: string } | null} before
 * @param {{ range?: number[], unit?: string } | null} after
 */
export function inputForTyped(input, current, name, before, after) {
  return after && name !== current ? inputForReading(input, before, after) : input;
}

/**
 * A binding in a few words, for its chip: "gpu.temp 30–90 → 0–1, smoothing 0.5 s",
 * "higher of cpu.temp and gpu.temp, on a curve".
 * @param {Record<string, any>} b
 */
export function bindingSummary(b) {
  if (!b?.signal) return tr('chooseASignal');
  const c = isObj(b.combine) && b.combine.with ? b.combine : null;
  const source = c && COMBINE_TEXT[c.op] ? COMBINE_TEXT[c.op](b.signal, c.with) : b.signal;
  const range = (r) => (Array.isArray(r) ? `${fmtNum(r[0])}–${fmtNum(r[1])}` : '');
  const mapping = Array.isArray(b.curve) && b.curve.length ? `, ${tr('onCurve')}` : ` ${range(b.input)} → ${range(b.output)}`;
  const s = smoothingSeconds(b);
  return `${source}${mapping}${s ? `, ${tr('smoothing', { s: fmtNum(s) })}` : ''}`;
}

/* ─── Threshold rules: events fired when a signal crosses a value ─── */

/**
 * Which way a rule fires: 'above' (rising past `above`), 'below' (falling past
 * `below`), 'both' (either), or null without a threshold.
 * @param {Record<string, any>} rule
 */
export function thresholdSide(rule) {
  const a = typeof rule?.above === 'number', b = typeof rule?.below === 'number';
  return a && b ? 'both' : a ? 'above' : b ? 'below' : null;
}

/**
 * What a rule watches for, in words: "rises above 80 °C", "falls below 20 %",
 * "leaves 20–95 %" (both, below under above), "crosses 80 °C" (both at one value).
 * @param {Record<string, any>} rule
 * @param {string} [unit]
 */
export function thresholdText(rule, unit = '') {
  const u = (/** @type {number} */ v) => `${fmtNum(v)}${unit ? ` ${unit}` : ''}`;
  switch (thresholdSide(rule)) {
    case 'above': return tr('rises', { value: u(rule.above) });
    case 'below': return tr('falls', { value: u(rule.below) });
    case 'both':
      if (rule.above === rule.below) return tr('crosses', { value: u(rule.above) });
      return rule.below < rule.above ? tr('leaves', { from: fmtNum(rule.below), to: u(rule.above) }) : tr('enters', { from: fmtNum(rule.above), to: u(rule.below) });
    default: return tr('hasNoThresholdYet');
  }
}

/**
 * When a side that fired can fire again, in words: "drops below 77 °C", "rises
 * above 23 %"; for both sides, both, joined by "or".
 * @param {Record<string, any>} rule
 * @param {string} [unit]
 */
export function rearmText(rule, unit = '') {
  const h = Math.max(0, num(rule?.hysteresis));
  const u = (/** @type {number} */ v) => `${fmtNum(v)}${unit ? ` ${unit}` : ''}`;
  const out = [];
  if (typeof rule?.above === 'number') out.push(tr('again.below', { value: u(rule.above - h) }));
  if (typeof rule?.below === 'number') out.push(tr('again.above', { value: u(rule.below + h) }));
  return out.length === 2 ? tr('or', { a: out[0], b: out[1] }) : out.join('');
}

/**
 * A rule's state from `GET /api/thresholds`, in words, and a kind for its badge:
 * ready to fire, or waiting for the value to come back first.
 * @param {Record<string, any>} rule
 * @param {Record<string, any> | null | undefined} status
 * @param {string} [unit]
 * @returns {{ text: string, kind: '' | 'ok' | 'warn' }}
 */
export function thresholdState(rule, status, unit = '') {
  if (rule?.enabled === false) return { text: tr('off'), kind: '' };
  if (!status || typeof status.value !== 'number') return { text: tr('noValueRightNow'), kind: '' };
  const h = Math.max(0, num(rule.hysteresis));
  const u = (/** @type {number} */ v) => `${fmtNum(v)}${unit ? ` ${unit}` : ''}`;
  const waits = [];
  if (status.above === 'tripped' && typeof rule.above === 'number') waits.push(tr('waits.below', { value: u(rule.above - h) }));
  if (status.below === 'tripped' && typeof rule.below === 'number') waits.push(tr('waits.above', { value: u(rule.below + h) }));
  if (waits.length) return { text: tr('waits', { what: waits.length === 2 ? tr('or', { a: waits[0], b: waits[1] }) : waits[0] }), kind: 'warn' };
  if (status.above === 'armed' || status.below === 'armed') return { text: tr('ready'), kind: 'ok' };
  return { text: tr('noValueRightNow'), kind: '' };
}

/**
 * What is wrong with a rule before the service would refuse it, in words, or ''.
 * @param {Record<string, any>} rule
 */
export function thresholdProblem(rule) {
  const named = (/** @type {unknown} */ s) => typeof s === 'string' && s.trim() !== '' && [...s].length <= MAX_NAME;
  if (!named(rule?.signal)) return tr('need.signal');
  if (!thresholdSide(rule)) return tr('need.value');
  for (const key of ['above', 'below', 'hysteresis']) {
    if (rule[key] != null && !(typeof rule[key] === 'number' && Number.isFinite(rule[key]))) return tr('need.numbers');
  }
  if (num(rule.hysteresis) < 0) return tr('need.margin');
  if (!named(rule.event)) return tr('need.name', { max: MAX_NAME });
  return '';
}

/**
 * Whether a reaction's event pattern takes event `name`, as the service matches
 * them: the same name, `*`, or a prefix ending in `.*` (`wt.*` takes `wt.kill`).
 * @param {unknown} pattern
 * @param {string} name
 */
export function eventMatches(pattern, name) {
  const p = String(pattern ?? '');
  if (p === '*' || p === name) return true;
  return p.endsWith('.*') && name.startsWith(p.slice(0, -1));
}

/**
 * A name for a new rule's event that no rule uses yet: "cpu_temp_high",
 * "cpu_temp_high_2", ….
 * @param {string} signal
 * @param {string[]} taken
 */
export function eventNameFor(signal, taken) {
  const base = `${String(signal || 'signal').replace(/^sensor:/, '').replace(/[^a-z0-9]+/gi, '_').replace(/^_+|_+$/g, '').toLowerCase().slice(0, 100) || 'signal'}_high`;
  let name = base;
  for (let k = 2; taken.includes(name); k++) name = `${base}_${k}`;
  return name;
}

/**
 * A value about `t` of the way up a range, rounded to what people would type.
 * @param {number[]} range
 * @param {number} t
 */
export function roundedAt(range, t) {
  const [lo, hi] = range;
  const v = lo + (hi - lo) * t;
  const span = Math.abs(hi - lo) || 1;
  const step = 10 ** Math.floor(Math.log10(span / 20));
  return tidy(Math.round(v / step) * step);
}
