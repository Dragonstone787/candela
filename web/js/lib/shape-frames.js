// @ts-check
// Shapes with keyframes as the editor changes them (contract section 10): a new shape, a
// keyframe added, moved in time, copied, changed or taken out, the state a shape has at a
// moment (so that a change there adds a keyframe without a jump), when a keyframe comes in
// a track's time, and snapping to whole keys. No DOM.
//
// Places are in the track's picture (0 to 1), sizes in keys; `k` is how much of the picture
// one key is each way, as the drawing measures it (shape-draw.js, stageOf).

import { clamp, isObj, num } from './util.js';
import { SHAPE_LIMITS, SOFT, poseAt, poseMiddle, readShape } from './shape-draw.js';
import { keyPlace } from './shape-forms.js';
import { MOTIONS, trackTime } from './animation.js';

/** @typedef {import('./shape-draw.js').Keyframe} Keyframe */
/** @typedef {import('./shape-draw.js').ShapeGiven} ShapeGiven */
/** @typedef {[number, number, number, number]} Rect */

/** How near a keyframe's moment, in parts of a run, the clock is on it. */
export const ON_FRAME = 0.002;

/** The curves the editor names. */
export const EASES = Object.freeze({
  straight: [0, 0, 1, 1], soft: SOFT, fast: [0, 0.7, 0.2, 1], slow: [0.7, 0, 1, 0.4], over: [0.3, -0.3, 0.3, 1.45], hold: 'hold', bounce: 'bounce',
});

/**
 * A new shape: a circle of one key at the left that becomes a circle of three keys at the
 * right in the second colour, there and back.
 * @returns {ShapeGiven}
 */
export function startShape() {
  return {
    keyframes: [
      { at: 0, form: 'circle', x: 0.12, y: 0.58, w: 1, h: 1 },
      { at: 1, form: 'circle', x: 0.86, y: 0.58, w: 3, h: 3, color: 2 },
    ],
    end: 'back',
  };
}

/** A shape's keyframes, none when it has none. @param {any} shape @returns {Keyframe[]} */
export const framesOf = (shape) => /** @type {Keyframe[]} */ (isObj(shape) && Array.isArray(shape.keyframes) ? shape.keyframes.filter(isObj) : []);

/** @param {number} v @param {number} places */
const round = (v, places) => { const k = 10 ** places; return Math.round(v * k) / k; };

/** The same eases, the default one included. @param {any} a @param {any} b */
export function sameEase(a, b) {
  const x = a ?? SOFT, y = b ?? SOFT;
  if (typeof x === 'string' || typeof y === 'string') return x === y;
  return Array.isArray(x) && Array.isArray(y) && x.length === 4 && y.length === 4 && x.every((v, i) => Math.abs(v - y[i]) < 1e-9);
}

/**
 * A keyframe as it is kept: numbers rounded to what can be told apart, fields with their
 * default left out, no keys or cells its form doesn't use.
 * @param {any} k @returns {Keyframe}
 */
export function cleanFrame(k) {
  const L = SHAPE_LIMITS;
  /** @type {any} */
  const out = {
    at: round(clamp(num(k.at, 0), 0, 1), 5), form: String(k.form ?? 'circle'),
    x: round(clamp(num(k.x, 0.5), -0.5, 1.5), 6), y: round(clamp(num(k.y, 0.5), -0.5, 1.5), 6),
    w: round(clamp(num(k.w, 1), L.minKeys, L.maxKeys), 4), h: round(clamp(num(k.h, 1), L.minKeys, L.maxKeys), 4),
  };
  if (out.form === 'keys') out.keys = Array.isArray(k.keys) ? k.keys.map(String) : [];
  if (out.form === 'drawing') out.cells = Array.isArray(k.cells) ? k.cells.map(String) : ['1'];
  const turn = round(clamp(num(k.turn, 0), -3600, 3600), 3);
  if (turn) out.turn = turn;
  const line = round(clamp(num(k.line, 0), 0, L.maxLine), 4);
  if (line) out.line = line;
  const color = Math.round(clamp(num(k.color, 1), 1, 8));
  if (color !== 1) out.color = color;
  const opacity = round(clamp(num(k.opacity, 1), 0, 1), 4);
  if (opacity !== 1) out.opacity = opacity;
  if (k.ease === 'hold' || k.ease === 'bounce') out.ease = k.ease;
  else if (Array.isArray(k.ease) && k.ease.length === 4 && !sameEase(k.ease, SOFT)) {
    out.ease = k.ease.map((/** @type {number} */ v, /** @type {number} */ i) => round(i % 2 ? clamp(num(v, 0), -1, 2) : clamp(num(v, 0), 0, 1), 5));
  }
  if (Array.isArray(k.bend)) {
    const bend = [0, 1].map((i) => round(clamp(num(k.bend[i], 0), -L.maxBend, L.maxBend), 4));
    if (bend[0] || bend[1]) out.bend = bend;
  }
  return out;
}

/** The shape with other keyframes, in the order of their moments, each kept as cleanFrame() keeps it.
 * @param {any} shape @param {any[]} frames @returns {ShapeGiven} */
export function withFrames(shape, frames) {
  const kept = frames.map(cleanFrame);
  return { ...(isObj(shape) ? shape : {}), keyframes: kept };
}

/** The keyframe on which a moment `k` of a run lies, the one asked for first; -1 between keyframes.
 * @param {any} shape @param {number} k @param {number} [prefer] */
export function frameAt(shape, k, prefer = -1) {
  const kf = framesOf(shape);
  if (prefer >= 0 && prefer < kf.length && Math.abs(num(kf[prefer].at, 0) - k) <= ON_FRAME) return prefer;
  let best = -1, bd = ON_FRAME;
  kf.forEach((f, i) => { const d = Math.abs(num(f.at, 0) - k); if (d <= bd) { bd = d; best = i; } });
  return best;
}

/** Where a moment `runs` runs after the start is between the keyframes, 0 to 1, as `end` has it. @param {number} runs @param {string | undefined} end */
export function phaseOf(runs, end) {
  const p = runs - Math.floor(runs);
  // The last moment of a run is its end, not the start of the next.
  const q = p === 0 && runs > 0 ? 1 : p;
  if (end === 'back') return q <= 0.5 ? 2 * q : 2 - 2 * q;
  return q;
}

/* ─── Keyframes in a track's time ─── */

/** When a track shows within the round. @param {any} track @param {number} duration */
function spanOf(track, duration) {
  const start = clamp(num(track?.start_ms, 0), 0, duration);
  const end = track?.length_ms == null ? duration : Math.min(start + num(track.length_ms, 0), duration);
  return [start, Math.max(start, end)];
}

/** How many runs a shape track makes per millisecond (held back when it would flash). @param {any} track @param {number} duration */
export function runsPerMs(track, duration) {
  const [s, e] = spanOf(track, duration);
  if (!(e > s)) return 0;
  const mid = s + (e - s) / 2;
  const t = trackTime(track, duration, 0, mid);
  return t ? t.t / MOTIONS.shape.seconds / (mid - s) : 0;
}

/** How many runs a shape track has made at `ms` of the round: at its start 0, before and after it the nearest end. @param {any} track @param {number} duration @param {number} ms */
export function runsAt(track, duration, ms) {
  const [s, e] = spanOf(track, duration);
  return Math.max(0, Math.min(ms, e) - s) * runsPerMs(track, duration);
}

/**
 * Every moment of the round a keyframe at `at` of a run comes, in ms: once a run, or
 * twice there and back. The first is the one the editor goes to.
 * @param {any} track @param {number} duration @param {number} at
 */
export function framesMs(track, duration, at) {
  const [s, e] = spanOf(track, duration);
  const rate = runsPerMs(track, duration);
  if (!(rate > 0)) return [s];
  const back = track?.shape?.end === 'back';
  const phases = back ? [at / 2, 1 - at / 2] : [at];
  const out = [];
  for (let run = 0; s + run / rate < e + 0.5 && out.length < 400; run++) {
    for (const p of phases) { const ms = s + (run + p) / rate; if (ms <= e + 0.5 && !out.some((v) => Math.abs(v - ms) < 0.5)) out.push(ms); }
  }
  return out.length ? out : [s];
}

/**
 * A shape track's bar on the timeline as a CSS gradient: each keyframe's colour where it
 * comes in the track's time. Null when that is too much for a bar to show.
 * @param {any} track @param {number} duration @param {string[]} colours
 */
export function barColours(track, duration, colours) {
  const [s, e] = spanOf(track, duration);
  const stops = framesOf(track?.shape).flatMap((f, n) => framesMs(track, duration, f.at).map((ms) => ({ ms, n, colour: colours[clamp((f.color ?? 1) - 1, 0, colours.length - 1)] })));
  if (!stops.length || stops.length > 60 || !(e > s)) return null;
  // Where a run ends and the next starts at one moment, the run's last comes first.
  stops.sort((a, b) => a.ms - b.ms || b.n - a.n);
  while (stops.length > 1 && e - stops[stops.length - 2].ms < 0.5) stops.pop();
  return `linear-gradient(to right, ${stops.map((x) => `${x.colour} ${Math.round(((x.ms - s) / (e - s)) * 1000) / 10}%`).join(', ')})`;
}

/** The first moment a keyframe comes, in ms of the round. @param {any} track @param {number} duration @param {number} at */
export const frameMs = (track, duration, at) => framesMs(track, duration, at)[0];

/** The moment of a run shown at `ms` of the round: which keyframes it is between. @param {any} track @param {number} duration @param {number} ms */
export const phaseAt = (track, duration, ms) => phaseOf(runsAt(track, duration, ms), track?.shape?.end);

/** The moment of a run a place on the timeline stands for, for a keyframe moved there in time. @param {any} track @param {number} duration @param {number} ms */
export function atOfMs(track, duration, ms) {
  const [s, e] = spanOf(track, duration);
  const rate = runsPerMs(track, duration);
  if (!(rate > 0) || !(e > s)) return 0;
  const runs = (clamp(ms, s, e) - s) * rate;
  // Within the first run: a keyframe is put where it first comes.
  const p = clamp(runs, 0, 1);
  return track?.shape?.end === 'back' ? clamp(p <= 0.5 ? 2 * p : 2 - 2 * p, 0, 1) : p;
}

/* ─── The state between two keyframes ─── */

/** @param {number} a @param {number} b @param {number} k */
const lerp = (a, b, k) => a + (b - a) * k;

/**
 * A curve split where `s` of its time is gone: the curves of the two halves, so that the
 * shape moves on both as it did on the whole. A half that no curve within the limits
 * gives (in a swing over, right where it turns back) is soft instead. Null for a bounce,
 * which can't be split.
 * @param {any} ease @param {number} s @returns {[any, any] | null}
 */
export function splitEase(ease, s) {
  if (ease === 'hold') return ['hold', 'hold'];
  if (ease === 'bounce') return null;
  const whole = Array.isArray(ease) && ease.length === 4 ? ease : SOFT;
  if (!(s > 0 && s < 1)) return [whole, whole];
  const [x1, y1, x2, y2] = whole;
  const cx1 = clamp(x1, 0, 1), cx2 = clamp(x2, 0, 1);
  const cubic = (/** @type {number} */ p1, /** @type {number} */ p2, /** @type {number} */ t) => { const u = 1 - t; return 3 * u * u * t * p1 + 3 * u * t * t * p2 + t * t * t; };
  let lo = 0, hi = 1;
  for (let i = 0; i < 50; i++) { const mid = (lo + hi) / 2; if (cubic(cx1, cx2, mid) < s) lo = mid; else hi = mid; }
  const t = (lo + hi) / 2;
  /** @param {number[]} a @param {number[]} b */
  const mix = (a, b) => [lerp(a[0], b[0], t), lerp(a[1], b[1], t)];
  const p0 = [0, 0], p1 = [cx1, y1], p2 = [cx2, y2], p3 = [1, 1];
  const p01 = mix(p0, p1), p12 = mix(p1, p2), p23 = mix(p2, p3);
  const p012 = mix(p01, p12), p123 = mix(p12, p23), p = mix(p012, p123);
  const [sx, m] = p;
  const fits = (/** @type {number[]} */ c) => c.every((v, i) => Number.isFinite(v) && (i % 2 ? v >= -1 && v <= 2 : v >= -1e-9 && v <= 1 + 1e-9));
  const x = (/** @type {number} */ v) => clamp(v, 0, 1);
  const first = [x(p01[0] / sx), p01[1] / m, x(p012[0] / sx), p012[1] / m];
  const second = [x((p123[0] - sx) / (1 - sx)), (p123[1] - m) / (1 - m), x((p23[0] - sx) / (1 - sx)), (p23[1] - m) / (1 - m)];
  return [fits(first) ? first : SOFT, fits(second) ? second : SOFT];
}

/**
 * The state of a shape at moment `k` of a run (0 to 1, between its keyframes) as a
 * keyframe, and the curves and bends of the keyframe before it and of it, so that put in
 * there it changes nothing that can be helped: place, size and turn go on as they did,
 * the form, line and colour are those of the nearer keyframe.
 * @param {any} shape @param {number} k @param {[number, number]} [keyIs]  How much of the picture one key is each way.
 * @returns {{ frame: Keyframe, before: number, beforeEase: any, beforeBend: [number, number] | null, ease: any, bend: [number, number] | null }}
 */
export function stateAt(shape, k, keyIs = [1 / 22.5, 1 / 6.25]) {
  const kf = framesOf(shape);
  const fig = readShape(/** @type {any} */ ({ ...shape, end: shape?.end === 'round' ? 'round' : 'again' }));
  if (!fig || !kf.length) {
    return { frame: cleanFrame({ at: k, form: 'circle', x: 0.5, y: 0.5, w: 1, h: 1 }), before: -1, beforeEase: undefined, beforeBend: null, ease: undefined, bend: null };
  }
  // 1 as a run's count is its end: the last keyframe, not the first again.
  const pose = poseAt(fig, k >= 1 ? 1 - 1e-12 : k, [[0, 0, 0]]);
  const a = kf[pose.a], b = kf[pose.b];
  const m = pose.m, c = pose.c;
  const near = c < 0.5 ? a : b;
  const place = poseMiddle(pose, keyIs);
  const sameForm = a.form === b.form && JSON.stringify(a.keys ?? null) === JSON.stringify(b.keys ?? null) && JSON.stringify(a.cells ?? null) === JSON.stringify(b.cells ?? null);
  const frame = cleanFrame({
    ...near, at: k, x: place[0] * keyIs[0], y: place[1] * keyIs[1],
    w: lerp(num(a.w, 1), num(b.w, 1), m), h: lerp(num(a.h, 1), num(b.h, 1), m),
    turn: lerp(num(a.turn, 0), num(b.turn, 0), m),
    line: sameForm ? lerp(num(a.line, 0), num(b.line, 0), c) : num(near.line, 0),
    opacity: lerp(num(a.opacity, 1), num(b.opacity, 1), c),
    color: near.color,
  });
  if (pose.a === pose.b) return { frame: cleanFrame({ ...a, at: k }), before: pose.a, beforeEase: a.ease, beforeBend: a.bend ?? null, ease: a.ease, bend: null };
  // How far through its time the transition is: from the keyframes' moments.
  const span = pose.b > pose.a ? num(b.at, 0) - num(a.at, 0) : 1 - num(a.at, 0) + num(b.at, 0);
  const gone = pose.b > pose.a ? k - num(a.at, 0) : k >= num(a.at, 0) ? k - num(a.at, 0) : k + 1 - num(a.at, 0);
  const s = span > 0 ? gone / span : 0;
  const halves = splitEase(a.ease, s);
  // The path in keys, bent or not, split where the shape is.
  const A = [num(a.x, 0.5) / keyIs[0], num(a.y, 0.5) / keyIs[1]], B = [num(b.x, 0.5) / keyIs[0], num(b.y, 0.5) / keyIs[1]];
  const bend = Array.isArray(a.bend) ? a.bend : [0, 0];
  const C = [0, 1].map((i) => (A[i] + B[i]) / 2 + 2 * num(bend[i], 0));
  const N = place;
  const bendOf = (/** @type {number[]} */ p, /** @type {number[]} */ q, /** @type {number[]} */ ctl) => /** @type {[number, number]} */ ([0, 1].map((i) => (ctl[i] - (p[i] + q[i]) / 2) / 2));
  const bent = num(bend[0], 0) !== 0 || num(bend[1], 0) !== 0;
  const C1 = [0, 1].map((i) => lerp(A[i], C[i], m)), C2 = [0, 1].map((i) => lerp(C[i], B[i], m));
  return {
    frame, before: pose.a,
    beforeEase: halves ? halves[0] : a.ease, ease: halves ? halves[1] : a.ease,
    beforeBend: bent ? bendOf(A, N, C1) : null, bend: bent ? bendOf(N, B, C2) : null,
  };
}

/**
 * The shape with a keyframe at moment `k` of a run: the one there, else a new one with the
 * state the shape has there. The keyframe's number comes back with it.
 * @param {any} shape @param {number} k @param {[number, number]} [keyIs] @param {number} [prefer]
 * @returns {{ shape: ShapeGiven, index: number, added: boolean }}
 */
export function frameThere(shape, k, keyIs, prefer = -1) {
  const there = frameAt(shape, k, prefer);
  if (there >= 0) return { shape, index: there, added: false };
  const kf = framesOf(shape);
  if (kf.length >= SHAPE_LIMITS.keyframes) {
    // No room for one more: the nearest keyframe changes instead.
    let best = 0;
    kf.forEach((f, i) => { if (Math.abs(num(f.at, 0) - k) < Math.abs(num(kf[best].at, 0) - k)) best = i; });
    return { shape, index: best, added: false };
  }
  const got = stateAt(shape, k, keyIs);
  const frames = kf.map((f) => ({ ...f }));
  if (got.before >= 0 && got.before < frames.length) {
    const was = frames[got.before];
    if (got.beforeEase !== undefined) was.ease = got.beforeEase; else delete was.ease;
    if (got.beforeBend) was.bend = got.beforeBend;
  }
  const frame = /** @type {any} */ ({ ...got.frame });
  if (got.ease !== undefined) frame.ease = got.ease; else delete frame.ease;
  if (got.bend) frame.bend = got.bend; else delete frame.bend;
  let index = frames.findIndex((f) => num(f.at, 0) > k);
  if (index < 0) index = frames.length;
  frames.splice(index, 0, frame);
  return { shape: withFrames(shape, frames), index, added: true };
}

/**
 * The shape with keyframe `i` changed by `fields` (null: back to the default).
 * @param {any} shape @param {number} i @param {Record<string, any>} fields @returns {ShapeGiven}
 */
export function setFrame(shape, i, fields) {
  const frames = framesOf(shape).map((f, j) => {
    if (j !== i) return f;
    const next = { ...f };
    for (const [key, v] of Object.entries(fields)) { if (v === null || v === undefined) delete next[key]; else next[key] = v; }
    return next;
  });
  return withFrames(shape, frames);
}

/**
 * The shape changed at moment `k` of a run: on a keyframe that one, between two a new one
 * with the state there, then changed. What the editor does with every change of a shape:
 * a change at a moment between keyframes makes the transition.
 * @param {any} shape @param {number} k @param {Record<string, any> | ((frame: Keyframe) => Record<string, any>)} fields
 * @param {[number, number]} [keyIs] @param {number} [prefer] @returns {{ shape: ShapeGiven, index: number, added: boolean }}
 */
export function changeAt(shape, k, fields, keyIs, prefer = -1) {
  const got = frameThere(shape, k, keyIs, prefer);
  const frame = framesOf(got.shape)[got.index];
  const change = typeof fields === 'function' ? fields(frame) : fields;
  return { shape: setFrame(got.shape, got.index, change), index: got.index, added: got.added };
}

/**
 * The shape with keyframe `i` moved to moment `at`: it may pass others, and keeps the
 * transition it leaves with. Its new number comes back with it.
 * @param {any} shape @param {number} i @param {number} at @returns {{ shape: ShapeGiven, index: number }}
 */
export function moveFrame(shape, i, at) {
  const kf = framesOf(shape);
  if (i < 0 || i >= kf.length) return { shape, index: i };
  const moved = { ...kf[i], at: clamp(at, 0, 1) };
  const rest = kf.filter((_, j) => j !== i);
  let index = rest.findIndex((f) => num(f.at, 0) > moved.at);
  if (index < 0) index = rest.length;
  rest.splice(index, 0, moved);
  return { shape: withFrames(shape, rest), index };
}

/** The shape without keyframe `i`; the last one stays. @param {any} shape @param {number} i @returns {ShapeGiven} */
export function removeFrame(shape, i) {
  const kf = framesOf(shape);
  if (kf.length <= 1 || i < 0 || i >= kf.length) return shape;
  return withFrames(shape, kf.filter((_, j) => j !== i));
}

/** The shape without the track's colour `n`: its keyframes take the first, those of the colours after it count one lower. @param {any} shape @param {number} n */
export function withoutColour(shape, n) {
  return withFrames(shape, framesOf(shape).map((f) => {
    const { color: was = 1, ...rest } = f;
    const now = was === n ? 1 : was > n ? was - 1 : was;
    return now > 1 ? { ...rest, color: now } : rest;
  }));
}

/**
 * The shape with a copy of `frame` at moment `at`: over the keyframe there, if one is.
 * @param {any} shape @param {any} frame @param {number} at @returns {{ shape: ShapeGiven, index: number }}
 */
export function pasteFrame(shape, frame, at) {
  const kf = framesOf(shape);
  const copy = { ...frame, at };
  const there = frameAt(shape, at);
  if (there >= 0) return { shape: withFrames(shape, kf.map((f, j) => (j === there ? copy : f))), index: there };
  if (kf.length >= SHAPE_LIMITS.keyframes) return { shape, index: -1 };
  let index = kf.findIndex((f) => num(f.at, 0) > at);
  if (index < 0) index = kf.length;
  const frames = [...kf];
  frames.splice(index, 0, copy);
  return { shape: withFrames(shape, frames), index };
}

/* ─── Snapping to keys ─── */

/**
 * The rows of keys of a device, from its keys' rectangles in keys: each row's top and
 * bottom and its keys from left to right.
 * @param {Rect[]} rects @returns {{ top: number, bottom: number, keys: [number, number][] }[]}
 */
export function keyRows(rects) {
  /** @type {Map<number, { top: number, bottom: number, keys: [number, number][] }>} */
  const rows = new Map();
  for (const [x0, y0, x1, y1] of rects) {
    if (!(x1 > x0 && y1 > y0)) continue;
    // A key two rows high (the number pad's Enter) stands in the row of its top.
    const top = Math.round(y0 * 8) / 8;
    const row = rows.get(top) ?? { top: y0, bottom: y0 + Math.min(y1 - y0, 1.0001), keys: [] };
    row.keys.push([x0, x1]);
    rows.set(top, row);
  }
  return [...rows.values()].sort((a, b) => a.top - b.top).map((r) => ({ ...r, keys: r.keys.sort((a, b) => a[0] - b[0]) }));
}

/** @param {number} v */
const isOdd = (v) => Math.round(v) % 2 === 1;

/**
 * Where a shape snaps to, in keys: an odd size's middle on a key's middle, an even one's
 * on the border of two, in the row its middle is in; with no keys, on the grid of whole
 * keys. A shape turned a quarter goes by its turned size.
 * @param {[number, number]} middle @param {number} w @param {number} h @param {number} turn
 * @param {ReturnType<typeof keyRows>} rows @returns {[number, number]}
 */
export function snapMiddle(middle, w, h, turn, rows) {
  const quarter = Math.round(turn / 90);
  const straight = Math.abs(turn - quarter * 90) < 0.5;
  const [sw, sh] = straight && quarter % 2 !== 0 ? [h, w] : [w, h];
  const [mx, my] = middle;
  if (!rows.length) {
    const on = (/** @type {number} */ v, /** @type {number} */ size) => (isOdd(size) ? Math.floor(v) + 0.5 : Math.round(v));
    return [on(mx, sw), on(my, sh)];
  }
  let row = rows.find((r) => r.top <= my && my < r.bottom);
  if (!row) row = rows.reduce((best, r) => (Math.abs((r.top + r.bottom) / 2 - my) < Math.abs((best.top + best.bottom) / 2 - my) ? r : best), rows[0]);
  const y = isOdd(sh) ? (row.top + row.bottom) / 2 : Math.abs(row.top - my) <= Math.abs(row.bottom - my) ? row.top : row.bottom;
  let x = mx, bd = Infinity;
  for (const [x0, x1] of row.keys) {
    for (const at of isOdd(sw) ? [(x0 + x1) / 2] : [x0, x1]) { const d = Math.abs(at - mx); if (d < bd) { bd = d; x = at; } }
  }
  return [x, y];
}

/** A size snapped to whole keys, at least one. @param {number} v */
export const snapSize = (v) => Math.max(1, Math.round(v));

/* ─── Forms made of keys and cells ─── */

/** The box the keys `codes` take on a full-size keyboard, in keys; null when none has a place. @param {string[]} codes @returns {Rect | null} */
export function keysBox(codes) {
  const iso = codes.includes('IntlBackslash');
  const rects = codes.flatMap((c) => keyPlace(c, iso) ?? []);
  if (!rects.length) return null;
  let b = rects[0];
  for (const r of rects) b = [Math.min(b[0], r[0]), Math.min(b[1], r[1]), Math.max(b[2], r[2]), Math.max(b[3], r[3])];
  return /** @type {Rect} */ (b);
}

/**
 * The straight line `p = a + b × s` nearest to pairs `[s, p]`; null without two different `s`.
 * @param {[number, number][]} pairs @returns {[number, number] | null}
 */
export function lineThrough(pairs) {
  const n = pairs.length;
  if (n < 2) return null;
  let ms = 0, mp = 0;
  for (const [s, p] of pairs) { ms += s; mp += p; }
  ms /= n; mp /= n;
  let v = 0, cov = 0;
  for (const [s, p] of pairs) { v += (s - ms) ** 2; cov += (s - ms) * (p - mp); }
  if (v < 1e-9) return null;
  const b = cov / v;
  return [mp - b * ms, b];
}

/**
 * A keyframe that is the keys `codes`: its box their box on a keyboard, its middle where
 * that box lies in the picture (by `toPicture`, from a key's standard place), or where it
 * was without one.
 * @param {any} frame @param {string[]} codes @param {((s: [number, number]) => [number, number]) | null} toPicture
 */
export function keysFrame(frame, codes, toPicture) {
  const box = keysBox(codes);
  if (!box) return { ...frame, form: 'keys', keys: codes };
  const mid = /** @type {[number, number]} */ ([(box[0] + box[2]) / 2, (box[1] + box[3]) / 2]);
  const [x, y] = toPicture ? toPicture(mid) : [frame.x, frame.y];
  const next = { ...frame, form: 'keys', keys: codes, x, y, w: box[2] - box[0], h: box[3] - box[1] };
  delete next.cells;
  return next;
}

/**
 * The cells of a drawing that looks like a form: two cells a key, at most 48 × 24, a `1`
 * where the form is. `inside(u, v)` says it for a place from the middle, in keys.
 * @param {number} w @param {number} h @param {(u: number, v: number) => boolean} inside @returns {string[]}
 */
export function cellsLike(w, h, inside) {
  const cols = clamp(Math.round(w * 2), 2, SHAPE_LIMITS.columns), rows = clamp(Math.round(h * 2), 2, SHAPE_LIMITS.rows);
  const out = [];
  for (let r = 0; r < rows; r++) {
    let row = '';
    for (let c = 0; c < cols; c++) row += inside(((c + 0.5) / cols - 0.5) * w, ((r + 0.5) / rows - 0.5) * h) ? '1' : '.';
    out.push(row);
  }
  return out.some((r) => r.includes('1')) ? out : out.map((r, i) => (i === Math.floor(rows / 2) ? `${r.slice(0, Math.floor(cols / 2))}1${r.slice(Math.floor(cols / 2) + 1)}` : r));
}
