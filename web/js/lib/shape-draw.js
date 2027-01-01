// @ts-check
// Shape tracks drawn as the service draws them (crates/candela-core/src/animation/shape.rs
// and shape/cover.rs): a form somewhere at one moment and elsewhere, larger or another
// form at the next, with the transition the keyframe it leaves describes. With `edge:
// whole` a light is on in full or off: a key counts as its real rectangle and is on when
// the shape covers enough of it, counted on eleven points along each key each way, and a
// shape of about one key lights exactly the one key it lies on most.
//
// js/lib/animation.js draws a track of the motion `shape` with these. What depends on the
// lights (each one's rectangle, how long a key is) is laid out once for the same lights,
// fit and area; a shape's keyframes are read once for the same shape object, and how
// often it flashes once for the same shape, colours and round. All in 64 bits in the
// service's order, with its own sine, so that both light the same keys.

import { FORMS, aroundLight, distanceAt, distanceOf, fillOf, isLetter, keyMiddle, steepOf } from './shape-forms.js';

/**
 * @typedef {[number, number, number]} Rgb
 * @typedef {[number, number, number, number] | 'hold' | 'bounce'} EaseGiven
 * @typedef {{ at: number, form: string, keys?: string[], cells?: string[], x: number, y: number, w: number, h: number,
 *   turn?: number, line?: number, color?: number, opacity?: number, ease?: EaseGiven, bend?: [number, number] }} Keyframe
 * @typedef {{ keyframes: Keyframe[], edge?: 'whole'|'soft', cover?: number, trail_ms?: number, end?: 'again'|'round'|'back' }} ShapeGiven
 * @typedef {{ kind: 'curve', c: [number, number, number, number] } | { kind: 'hold' } | { kind: 'bounce' }} Ease
 * @typedef {{ at: number, form: string, keys?: string[], cells?: string[], x: number, y: number, w: number, h: number,
 *   turn: number, line: number, color: number, opacity: number, ease: Ease, bend: [number, number] }} Frame
 * @typedef {{ frames: Frame[], forms: import('./shape-forms.js').Distance[], same: number[], fill: number[],
 *   edge: 'whole'|'soft', cover: number, trail: number, end: 'again'|'round'|'back' }} Figure
 * @typedef {{ a: number, b: number, m: number, c: number, from: [number, number], to: [number, number], bend: [number, number],
 *   half: [number, number], turn: [number, number], degrees: number, lines: [number, number], color: Rgb, opacity: number }} Pose
 * @typedef {{ x: number, y: number, edge?: boolean, few?: boolean, seed?: number }} Cell
 * @typedef {{ x: number, y: number, few?: boolean, device?: string, key?: string|null }} Light
 */

/** The bounds of a shape, as the service checks them. */
export const SHAPE_LIMITS = {
  keyframes: 32, minKeys: 0.25, maxKeys: 40, maxLine: 20, maxBend: 40, maxTrailMs: 3000, formKeys: 128, rows: 24, columns: 48,
  minCover: 0.2, maxCover: 0.8,
};
/** How high a picture without a keyboard is, in keys. */
export const KEYS_HIGH = 6.25;
/** The curve a keyframe has when it gives none: soft at both ends. */
export const SOFT = /** @type {[number, number, number, number]} */ ([0.4, 0, 0.2, 1]);
const FLASH_MS = 334;
const BLACK = /** @type {Rgb} */ ([0, 0, 0]);

const clamp = (/** @type {number} */ v, /** @type {number} */ lo, /** @type {number} */ hi) => Math.min(Math.max(v, lo), hi);
const num = (/** @type {unknown} */ v, /** @type {number} */ or) => (typeof v === 'number' && Number.isFinite(v) ? v : or);

/* ─── Eases ─── */

/** @param {unknown} e @returns {Ease} */
function easeOf(e) {
  if (e === 'hold') return { kind: 'hold' };
  if (e === 'bounce') return { kind: 'bounce' };
  if (Array.isArray(e) && e.length === 4 && e.every((v) => typeof v === 'number')) return { kind: 'curve', c: /** @type {[number, number, number, number]} */ (e) };
  return { kind: 'curve', c: SOFT };
}

/** @param {number} p1 @param {number} p2 @param {number} t */
function cubic(p1, p2, t) {
  const u = 1 - t;
  return 3 * u * u * t * p1 + 3 * u * t * t * p2 + t * t * t;
}

/** @param {number} s */
function bounce(s) {
  const N = 7.5625, D = 2.75;
  if (s < 1 / D) return N * s * s;
  if (s < 2 / D) { const t = s - 1.5 / D; return N * t * t + 0.75; }
  if (s < 2.5 / D) { const t = s - 2.25 / D; return N * t * t + 0.9375; }
  const t = s - 2.625 / D;
  return N * t * t + 0.984375;
}

/** How far along the way a transition is `s` of its time into it. @param {Ease} e @param {number} s */
export function easeAt(e, s) {
  if (s >= 1) return 1;
  if (!(s > 0)) return 0;
  if (e.kind === 'hold') return 0;
  if (e.kind === 'bounce') return bounce(s);
  const [a1, y1, a2, y2] = e.c;
  const x1 = clamp(a1, 0, 1), x2 = clamp(a2, 0, 1);
  let lo = 0, hi = 1;
  for (let i = 0; i < 40; i++) {
    const mid = (lo + hi) / 2;
    if (cubic(x1, x2, mid) < s) lo = mid; else hi = mid;
  }
  return cubic(y1, y2, (lo + hi) / 2);
}

/* ─── Reading a shape ─── */

/** @type {WeakMap<object, { keyframes: unknown, figure: Figure }>} */
const read = new WeakMap();

/** A track's shape with its forms worked out, read once for the same object (a change makes a new one); null without keyframes.
 * @param {ShapeGiven | null | undefined} shape @returns {Figure | null} */
export function readShape(shape) {
  if (!shape || typeof shape !== 'object' || !Array.isArray(shape.keyframes) || !shape.keyframes.length) return null;
  const kept = read.get(shape);
  if (kept && kept.keyframes === shape.keyframes) return kept.figure;
  const frames = shape.keyframes.map((k) => /** @type {Frame} */ ({
    at: num(k.at, 0), form: String(k.form), keys: k.keys, cells: k.cells, x: num(k.x, 0.5), y: num(k.y, 0.5),
    w: num(k.w, 1), h: num(k.h, 1), turn: num(k.turn, 0), line: num(k.line, 0), color: num(k.color, 1),
    opacity: num(k.opacity, 1), ease: easeOf(k.ease), bend: Array.isArray(k.bend) ? [num(k.bend[0], 0), num(k.bend[1], 0)] : [0, 0],
  }));
  const forms = frames.map((k) => distanceOf(k.form, k.keys, k.cells));
  const id = (/** @type {Frame} */ k) => JSON.stringify([k.form, k.keys ?? null, k.cells ?? null]);
  const ids = frames.map(id);
  const same = ids.map((v, i) => { const j = ids.indexOf(v); return j >= 0 ? j : i; });
  const figure = /** @type {Figure} */ ({
    frames, forms, same, fill: forms.map(fillOf),
    edge: shape.edge === 'soft' ? 'soft' : 'whole', cover: num(shape.cover, 0.5), trail: Math.max(0, num(shape.trail_ms, 0)),
    end: shape.end === 'round' || shape.end === 'back' ? shape.end : 'again',
  });
  read.set(shape, { keyframes: shape.keyframes, figure });
  return figure;
}

/** Whether a shape never changes: one keyframe. @param {ShapeGiven | null | undefined} shape */
export const isStillShape = (shape) => !shape || !Array.isArray(shape.keyframes) || shape.keyframes.length <= 1;

/* ─── Where the shape is ─── */

/** Sine and cosine of `degrees` clockwise, as the service works them out. @param {number} degrees @returns {[number, number]} */
export function turnOf(degrees) {
  let r = degrees % 360;
  if (r < 0) r += 360;
  const quarter = Math.min(Math.floor(r / 90), 3);
  let within = r - quarter * 90;
  const flipped = within > 45;
  if (flipped) within = 90 - within;
  const x = within * (Math.PI / 180);
  const x2 = x * x;
  let sin = 1, cos = 1;
  for (let k = 8; k >= 1; k--) {
    sin = 1 - x2 / ((2 * k) * (2 * k + 1)) * sin;
    cos = 1 - x2 / ((2 * k - 1) * (2 * k)) * cos;
  }
  sin *= x;
  const [s, c] = flipped ? [cos, sin] : [sin, cos];
  return quarter === 0 ? [s, c] : quarter === 1 ? [c, -s] : quarter === 2 ? [-s, -c] : [-c, s];
}

/** @param {number} v */
function linear(v) {
  const k = v / 255;
  return k <= 0.04045 ? k / 12.92 : ((k + 0.055) / 1.055) ** 2.4;
}
/** @param {number} v */
function srgb(v) {
  const k = clamp(v, 0, 1);
  const s = k <= 0.0031308 ? k * 12.92 : 1.055 * k ** (1 / 2.4) - 0.055;
  return clamp(Math.round(s * 255), 0, 255);
}
/** @param {Rgb} a @param {Rgb} b @param {number} k @returns {Rgb} */
function mixLight(a, b, k) {
  if (k <= 0) return a;
  if (k >= 1) return b;
  const m = (/** @type {number} */ x, /** @type {number} */ y) => srgb(linear(x) + (linear(y) - linear(x)) * k);
  return [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])];
}
/** Light as the eye takes it, 0 to 1. @param {Rgb} c */
export const luminance = (c) => 0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2]);

/** The keyframes around `k` of a run and how far from the first to the second. @param {Frame[]} kf @param {number} k @returns {[number, number, number]} */
function between(kf, k) {
  const n = kf.length;
  if (n <= 1 || k <= kf[0].at) return [0, 0, 0];
  for (let i = 1; i < n; i++) {
    if (k <= kf[i].at) {
      const span = kf[i].at - kf[i - 1].at;
      const s = span > 0 ? (k - kf[i - 1].at) / span : 1;
      return [i - 1, i, easeAt(kf[i - 1].ease, s)];
    }
  }
  return [n - 1, n - 1, 0];
}

/** The same when the last keyframe goes on into the first. @param {Frame[]} kf @param {number} k @returns {[number, number, number]} */
function round(kf, k) {
  const n = kf.length;
  if (n <= 1) return [0, 0, 0];
  const first = kf[0].at, last = kf[n - 1].at;
  const span = 1 - last + first;
  const wrap = (/** @type {number} */ s) => /** @type {[number, number, number]} */ ([n - 1, 0, easeAt(kf[n - 1].ease, s)]);
  if (k < first) return span > 0 ? wrap((k + 1 - last) / span) : [0, 0, 0];
  if (k > last) return wrap(span > 0 ? (k - last) / span : 1);
  return between(kf, k);
}

/** Where the shape is `runs` runs after it began, in colours `colors`. @param {Figure} fig @param {number} runs @param {Rgb[]} colors @returns {Pose} */
export function poseAt(fig, runs, colors) {
  const p = Number.isFinite(runs) ? runs - Math.floor(runs) : 0;
  const kf = fig.frames;
  const [a, b, m] = fig.end === 'back' ? between(kf, p < 0.5 ? 2 * p : 2 - 2 * p) : fig.end === 'round' ? round(kf, p) : between(kf, p);
  const ka = kf[a], kb = kf[b];
  const c = clamp(m, 0, 1);
  const lerp = (/** @type {number} */ x, /** @type {number} */ y, /** @type {number} */ k) => x + (y - x) * k;
  const w = Math.max(lerp(ka.w, kb.w, m), SHAPE_LIMITS.minKeys);
  const h = Math.max(lerp(ka.h, kb.h, m), SHAPE_LIMITS.minKeys);
  const degrees = lerp(ka.turn, kb.turn, m);
  const color = (/** @type {Frame} */ k) => colors[Math.min(Math.max(k.color, 1) - 1, colors.length - 1)] ?? BLACK;
  return {
    a, b, m, c, from: [ka.x, ka.y], to: [kb.x, kb.y], bend: a === b ? [0, 0] : ka.bend, half: [w / 2, h / 2], turn: turnOf(degrees), degrees,
    lines: [ka.line, kb.line], color: mixLight(color(ka), color(kb), c), opacity: clamp(lerp(ka.opacity, kb.opacity, c), 0, 1),
  };
}

/** Its middle, in keys, in a picture where one key is `k` of it each way. @param {Pose} pose @param {[number, number]} k @returns {[number, number]} */
export function poseMiddle(pose, k) {
  const a = [pose.from[0] / k[0], pose.from[1] / k[1]];
  const b = [pose.to[0] / k[0], pose.to[1] / k[1]];
  const m = pose.m;
  const p = (1 - m) * (1 - m), q = 2 * m * (1 - m), r = m * m;
  const at = (/** @type {number} */ i) => {
    const control = (a[i] + b[i]) / 2 + 2 * pose.bend[i];
    return p * a[i] + q * control + r * b[i];
  };
  return [at(0), at(1)];
}

/** Its middle in the picture, 0 to 1 each way. @param {Pose} pose @param {[number, number]} k @returns {[number, number]} */
export function posePlace(pose, k) {
  const [x, y] = poseMiddle(pose, k);
  return [x * k[0], y * k[1]];
}

/** A pose laid into one picture, ready to say how far any place is from its edge. */
class Laid {
  /** @param {Figure} fig @param {Pose} pose @param {[number, number]} k */
  constructor(fig, pose, k) {
    this.pose = pose;
    this.forms = [fig.forms[pose.a], fig.forms[pose.b]];
    this.steep = pose.c <= 0 ? steepOf(this.forms[0]) : pose.c >= 1 ? steepOf(this.forms[1]) : Math.max(steepOf(this.forms[0]), steepOf(this.forms[1]));
    this.same = fig.same[pose.a] === fig.same[pose.b];
    this.fill = pose.c >= 1 ? fig.fill[pose.b] : fig.fill[pose.a];
    this.middle = poseMiddle(pose, k);
    const [a, b] = pose.half;
    this.reach = Math.sqrt(a * a + b * b);
    /** The same as `d`, to be handed on. */
    this.at = (/** @type {number} */ x, /** @type {number} */ y) => this.d(x, y);
  }

  /** The distance in keys from `(x, y)` to its edge, negative inside. @param {number} x @param {number} y */
  d(x, y) {
    const dx = x - this.middle[0], dy = y - this.middle[1];
    const [s, c] = this.pose.turn;
    return this.local(dx * c + dy * s, dy * c - dx * s);
  }

  /** @param {number} u @param {number} v */
  local(u, v) {
    const k = this.pose.c;
    if (k <= 0) return this.one(0, u, v);
    if (k >= 1) return this.one(1, u, v);
    const da = this.one(0, u, v), db = this.one(1, u, v);
    return da + (db - da) * k;
  }

  /** The distance to one of its two forms, with its line. @param {number} n @param {number} u @param {number} v */
  one(n, u, v) {
    const d = distanceAt(this.forms[n], u, v, this.pose.half[0], this.pose.half[1]);
    const line = this.pose.lines[n];
    return line > 0 ? Math.max(d, -d - line) : d;
  }

  /** Whether it is about one key or less: an area of 1.3 keys at most. */
  small() {
    const SMALL = 1.3;
    const [a, b] = this.pose.half;
    const filled = this.fill * 4 * a * b;
    const outline = this.pose.lines[0] > 0 || this.pose.lines[1] > 0;
    if (this.same && this.pose.lines[0] === this.pose.lines[1]) {
      if (filled <= SMALL) return true;
      if (!outline) return false;
    }
    const inside = countInside((u, v) => this.local(u, v), this.steep, -a, -b, 2 * a / 16, 2 * b / 16, 0, 16, 0, 16);
    return inside / 256 * 4 * a * b <= SMALL;
  }
}

/**
 * How far a place `(u, v)` keys from the middle of a pose, not turned, is from its edge, in
 * keys (negative inside): for the editor's outline. @param {Figure} fig @param {Pose} pose
 * @returns {(u: number, v: number) => number}
 */
export function poseDistance(fig, pose) {
  const laid = new Laid(fig, pose, [1, 1]);
  return (u, v) => laid.local(u, v);
}

/**
 * How many of the points `(x0, y0) + ((i, j) + 0.5) × (sx, sy)`, for `i` from `i0` to
 * `i1` and `j` from `j0` to `j1`, lie inside the distance `d`, which changes at most
 * `steep` keys per key: a block at a time where its middle is clearly in or out.
 * @param {(x: number, y: number) => number} d @param {number} steep @param {number} x0 @param {number} y0 @param {number} sx @param {number} sy
 * @param {number} i0 @param {number} i1 @param {number} j0 @param {number} j1 @returns {number}
 */
function countInside(d, steep, x0, y0, sx, sy, i0, i1, j0, j1) {
  const ni = i1 - i0, nj = j1 - j0;
  const at = d(x0 + (i0 + i1) * 0.5 * sx, y0 + (j0 + j1) * 0.5 * sy);
  if (ni === 1 && nj === 1) return at < 0 ? 1 : 0;
  const ex = (ni - 1) * 0.5 * sx;
  const ey = (nj - 1) * 0.5 * sy;
  const r = Math.sqrt(ex * ex + ey * ey) * steep;
  if (at > r) return 0;
  if (at < -r) return ni * nj;
  if (ni >= nj) {
    const mid = i0 + Math.floor(ni / 2);
    return countInside(d, steep, x0, y0, sx, sy, i0, mid, j0, j1) + countInside(d, steep, x0, y0, sx, sy, mid, i1, j0, j1);
  }
  const mid = j0 + Math.floor(nj / 2);
  return countInside(d, steep, x0, y0, sx, sy, i0, i1, j0, mid) + countInside(d, steep, x0, y0, sx, sy, i0, i1, mid, j1);
}

/** The colour and cover of a shape at a point of a picture 6.25 keys high, for a picture without lights' rectangles.
 * @param {Figure} fig @param {number} runs @param {Rgb[]} colors @param {number} softness @param {number} x @param {number} y @returns {[Rgb, number]} */
export function shapeAtPoint(fig, runs, colors, softness, x, y) {
  const pose = poseAt(fig, runs, colors);
  const k = /** @type {[number, number]} */ ([1 / KEYS_HIGH, 1 / KEYS_HIGH]);
  const d = new Laid(fig, pose, k).d(x / k[0], y / k[1]);
  const cover = fig.edge === 'whole' ? (d < 0 ? 1 : 0) : clamp(0.5 - d / Math.max(softness, 0.01), 0, 1);
  return [pose.color, cover * pose.opacity];
}

/* ─── How often it flashes ─── */

/** How often at least a quarter of a picture goes from dark to bright in one run, the trail as `trail` of a run.
 * @param {Figure} fig @param {Rgb[]} colors @param {number} softness @param {number} trail */
export function shapeFlashes(fig, colors, softness, trail) {
  if (fig.frames.length <= 1) return 0;
  const ACROSS = 25;
  const cells = ACROSS * ACROSS;
  const steps = clamp(8 * fig.frames.length, 64, 256);
  const k = /** @type {[number, number]} */ ([1 / KEYS_HIGH, 1 / KEYS_HIGH]);
  const soft = Math.max(softness, 0.01);
  const light = [];
  for (let j = 0; j < steps; j++) {
    const pose = poseAt(fig, j / steps, colors);
    const laid = new Laid(fig, pose, k);
    const strength = luminance(pose.color) * pose.opacity;
    const row = new Float64Array(cells);
    for (let i = 0; i < cells; i++) {
      const x = ((i % ACROSS) + 0.5) / ACROSS / k[0];
      const y = (Math.floor(i / ACROSS) + 0.5) / ACROSS / k[1];
      const d = laid.d(x, y);
      const cover = fig.edge === 'whole' ? (d < 0 ? 1 : 0) : clamp(0.5 - d / soft, 0, 1);
      row[i] = strength * cover;
    }
    light.push(row);
  }
  const back = Math.min(Math.ceil(trail * steps), steps);
  const lit = [];
  for (let j = 0; j < steps; j++) {
    const row = new Uint8Array(cells);
    for (let i = 0; i < cells; i++) {
      let most = light[j][i];
      for (let b = 1; b <= back; b++) {
        const age = b / steps / trail;
        if (age >= 1) break;
        const w = (1 - age) * Math.sqrt(1 - age);
        most = Math.max(most, light[(j + steps - b) % steps][i] * w);
      }
      row[i] = most >= 0.1 ? 1 : 0;
    }
    lit.push(row);
  }
  const flash = [];
  for (let j = 0; j < steps; j++) {
    const before = lit[(j + steps - 1) % steps];
    let up = 0;
    for (let i = 0; i < cells; i++) if (lit[j][i] && !before[i]) up++;
    flash.push(up * 4 >= cells);
  }
  let begins = 0;
  for (let j = 0; j < steps; j++) if (flash[j] && !flash[(j + steps - 1) % steps]) begins++;
  return begins === 0 && flash[0] ? steps : begins;
}

/** The shortest a run may last for its flashes, in ms, when a run would last `runMs`.
 * @param {Figure} fig @param {Rgb[]} colors @param {number} softness @param {number} runMs */
export function shapeShortestRunMs(fig, colors, softness, runMs) {
  const first = shapeFlashes(fig, colors, softness, 0);
  if (fig.trail === 0 || first === 0) return first * FLASH_MS;
  const longest = Math.max(runMs, first * FLASH_MS, 1);
  return shapeFlashes(fig, colors, softness, fig.trail / longest) * FLASH_MS;
}

/* ─── The lights it lights ─── */

const SAMPLES = 11;
const SHIFT = 0.02;
const NEAR = 1;
const SOFT_SAMPLES = 2;
const DOWN_SAMPLES = 4;
const BUCKET = 2;
const SHARE_GRID = 12;
const FEW = 4;

/**
 * What a light stands for, in keys: its rectangles, the column of a strip's light, or
 * the points of a small device's picture nearest to it.
 * @typedef {{ j: number, rects: number[][] | null, column: [number, number] | null, points: number[][] | null, each: number,
 *   bounds: number[], area: number }} Foot
 * @typedef {{ k: [number, number], feet: Foot[], origin: [number, number], across: number, down: number, buckets: number[][] }} Group
 * @typedef {{ groups: Group[] }} Stage
 * @typedef {[number, number, Cell]} Member its place among the track's lights, its number among all, its cell
 */

/** @param {[number, number][]} pairs */
function slope(pairs) {
  if (pairs.length < 2) return null;
  const n = pairs.length;
  let ms = 0, mp = 0;
  for (const [s, p] of pairs) { ms += s; mp += p; }
  ms /= n;
  mp /= n;
  let v = 0, cov = 0;
  for (const [s, p] of pairs) { v += (s - ms) * (s - ms); cov += (s - ms) * (p - mp); }
  if (v < 1e-9) return null;
  const k = cov / v;
  return k > 1e-9 ? k : null;
}

/** @param {number[]} v */
const distinct = (v) => new Set(v).size;

/** @param {number[]} p @param {number[]} r */
function toRect(p, r) {
  const dx = Math.max(Math.max(r[0] - p[0], 0), p[0] - r[2]);
  const dy = Math.max(Math.max(r[1] - p[1], 0), p[1] - r[3]);
  return Math.sqrt(dx * dx + dy * dy);
}

/** @param {number[]} a @param {number[]} b */
const overlaps = (a, b) => a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3];

/** How long one key is, as a part of the picture each way.
 * @param {Light[]} lights @param {Member[]} members @param {string} fit @param {boolean} line @returns {[number, number]} */
function measure(lights, members, fit, line) {
  const keyedOf = (/** @type {Member} */ m) => !lights[m[1]].few;
  const byKeys = (/** @type {Member[]} */ ms) => {
    /** @type {[number[], Cell][]} */
    const keyed = [];
    /** @type {[number[], Cell][]} */
    const letters = [];
    for (const m of ms) {
      const code = lights[m[1]].key;
      if (!keyedOf(m) || !code) continue;
      const mid = keyMiddle(code);
      if (!mid) continue;
      keyed.push([mid, m[2]]);
      if (isLetter(code)) letters.push([mid, m[2]]);
    }
    const spread = (/** @type {[number[], Cell][]} */ v, /** @type {number} */ k) => distinct(v.map(([s]) => s[k]));
    const chosen = letters.length >= 4 && spread(letters, 0) >= 2 && spread(letters, 1) >= 2 ? letters : keyed;
    const kx = slope(chosen.map(([s, c]) => /** @type {[number, number]} */ ([s[0], c.x])));
    const ky = slope(chosen.map(([s, c]) => /** @type {[number, number]} */ ([s[1], c.y])));
    if (kx != null && ky != null && !line) return /** @type {[number, number]} */ ([kx, ky]);
    if (kx != null) return /** @type {[number, number]} */ ([kx, kx]);
    if (ky != null) return /** @type {[number, number]} */ ([ky, ky]);
    return null;
  };
  if (fit === 'canvas') {
    /** @type {string[]} */
    const devices = [];
    for (const m of members) {
      const d = String(lights[m[1]].device ?? '');
      if (keyedOf(m) && !devices.includes(d)) devices.push(d);
    }
    for (const d of devices) {
      const k = byKeys(members.filter((m) => String(lights[m[1]].device ?? '') === d));
      if (k) return k;
    }
  } else {
    const k = byKeys(members);
    if (k) return k;
  }
  const few = !members.some(keyedOf);
  if (fit !== 'canvas' && line && few) {
    const xs = members.map((m) => m[2].x);
    const lo = xs.reduce((a, b) => Math.min(a, b), Infinity), hi = xs.reduce((a, b) => Math.max(a, b), -Infinity);
    const n = distinct(xs);
    const k = n >= 2 ? (hi - lo) / (n - 1) : 1;
    return [k, k];
  }
  return [1 / KEYS_HIGH, 1 / KEYS_HIGH];
}

/** @param {Light[]} lights @param {Member[]} members @param {string} fit @returns {Group} */
function groupOf(lights, members, fit) {
  const line = members.length > 1 && members.every((m) => m[2].x === m[2].y);
  const keyed = (/** @type {Member} */ m) => !lights[m[1]].few;
  const k = measure(lights, members, fit, line);
  const iso = members.some((m) => lights[m[1]].key === 'IntlBackslash');
  const places = members.map((m) => [m[2].x / k[0], (line && keyed(m) ? 0.5 : m[2].y) / k[1]]);
  const fewOnly = fit !== 'canvas' && !members.some(keyed);
  /** @type {Foot[]} */
  const feet = [];
  members.forEach((m, n) => {
    const light = lights[m[1]];
    const [x, y] = places[n];
    const square = (/** @type {number} */ w) => [[x - w / 2, y - 0.5, x + w / 2, y + 0.5]];
    /** @type {number[][] | null} */
    let rects = null;
    /** @type {[number, number] | null} */
    let column = null;
    /** @type {number[][] | null} */
    let points = null;
    let each = 0;
    if (!light.few) {
      const around = light.key ? aroundLight(light.key, iso) : null;
      if (around) rects = around.map((r) => [x + r[0], y + r[1], x + r[2], y + r[3]]);
      else if (light.key) {
        let room = Infinity;
        for (let o = 0; o < members.length; o++) {
          if (o !== n && Math.abs(places[o][1] - y) < 0.5) room = Math.min(room, Math.abs(places[o][0] - x));
        }
        rects = square(Number.isFinite(room) ? clamp(room, 0.5, 1) : 1);
      } else rects = square(1);
    } else if (!fewOnly) rects = square(1);
    else if (line) column = columnOf(members, n, k);
    else if (members.length <= FEW) [points, each] = shareOf(places, n, k);
    else rects = square(1);
    let bounds, area = 0;
    if (rects) {
      bounds = rects[0].slice();
      for (const r of rects) {
        bounds = [Math.min(bounds[0], r[0]), Math.min(bounds[1], r[1]), Math.max(bounds[2], r[2]), Math.max(bounds[3], r[3])];
        area += (r[2] - r[0]) * (r[3] - r[1]);
      }
    } else if (column) {
      bounds = [column[0], -Infinity, column[1], Infinity];
      area = column[1] - column[0];
    } else {
      const ps = /** @type {number[][]} */ (points);
      bounds = [ps[0][0], ps[0][1], ps[0][0], ps[0][1]];
      for (const p of ps) bounds = [Math.min(bounds[0], p[0]), Math.min(bounds[1], p[1]), Math.max(bounds[2], p[0]), Math.max(bounds[3], p[1])];
      area = ps.length * each;
    }
    feet.push({ j: m[0], rects, column, points, each, bounds, area });
  });
  const g = /** @type {Group} */ ({ k, feet, origin: [0, 0], across: 1, down: 1, buckets: [] });
  sortFeet(g);
  return g;
}

/** @param {Member[]} members @param {number} n @param {[number, number]} k @returns {[number, number]} */
function columnOf(members, n, k) {
  const x = members[n][2].x;
  let lo = 0, hi = 1;
  members.forEach((m, o) => {
    const v = m[2].x;
    if (v < x || (v === x && o < n)) lo = Math.max(lo, (v + x) / 2);
    else if (v > x || (v === x && o > n)) hi = Math.min(hi, (v + x) / 2);
  });
  return [lo / k[0], hi / k[0]];
}

/** @param {number[][]} places @param {number} n @param {[number, number]} k @returns {[number[][], number]} */
function shareOf(places, n, k) {
  const points = [];
  for (let r = 0; r < SHARE_GRID; r++) {
    for (let c = 0; c < SHARE_GRID; c++) {
      const p = [(c + 0.5) / SHARE_GRID / k[0], (r + 0.5) / SHARE_GRID / k[1]];
      const away = (/** @type {number[]} */ q) => (q[0] - p[0]) * (q[0] - p[0]) + (q[1] - p[1]) * (q[1] - p[1]);
      const mine = away(places[n]);
      if (places.every((q, o) => { const a = away(q); return mine < a || (mine === a && n <= o); })) points.push(p);
    }
  }
  if (!points.length) points.push(places[n]);
  return [points, 1 / SHARE_GRID / k[0] * (1 / SHARE_GRID / k[1])];
}

/** @param {Group} g */
function sortFeet(g) {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const f of g.feet) {
    x0 = Math.min(x0, f.bounds[0]);
    x1 = Math.max(x1, f.bounds[2]);
    if (Number.isFinite(f.bounds[1])) { y0 = Math.min(y0, f.bounds[1]); y1 = Math.max(y1, f.bounds[3]); }
  }
  if (!Number.isFinite(y0)) { y0 = 0; y1 = 1; }
  g.origin = [x0, y0];
  g.across = Math.min(Math.floor((x1 - x0) / BUCKET) + 1, 4096);
  g.down = Math.min(Math.floor((y1 - y0) / BUCKET) + 1, 4096);
  g.buckets = Array.from({ length: g.across * g.down }, () => []);
  g.feet.forEach((f, n) => {
    const [c0, r0, c1, r1] = squares(g, f.bounds);
    for (let r = r0; r <= r1; r++) for (let c = c0; c <= c1; c++) g.buckets[r * g.across + c].push(n);
  });
}

/** @param {Group} g @param {number[]} b */
function squares(g, b) {
  const at = (/** @type {number} */ v, /** @type {number} */ o, /** @type {number} */ n) => {
    const i = Math.floor((v - o) / BUCKET);
    return Number.isNaN(i) || i < 0 ? 0 : Math.min(i, n - 1);
  };
  return [at(b[0], g.origin[0], g.across), at(b[1], g.origin[1], g.down), at(b[2], g.origin[0], g.across), at(b[3], g.origin[1], g.down)];
}

/** The feet whose bounds meet `b`, by their number, in order. @param {Group} g @param {number[]} b */
function near(g, b) {
  const [c0, r0, c1, r1] = squares(g, b);
  /** @type {number[]} */
  const out = [];
  for (let r = r0; r <= r1; r++) {
    for (let c = c0; c <= c1; c++) for (const n of g.buckets[r * g.across + c]) if (overlaps(g.feet[n].bounds, b)) out.push(n);
  }
  out.sort((a, b) => a - b);
  return out.filter((n, i) => i === 0 || out[i - 1] !== n);
}

/** @param {Laid} laid @param {number} x @param {number} top @param {number} step @param {number} j0 @param {number} j1 @returns {boolean} */
function anyDown(laid, x, top, step, j0, j1) {
  const n = j1 - j0;
  const d = laid.d(x, top + (j0 + j1) * 0.5 * step);
  if (n === 1) return d < 0;
  const e = (n - 1) * 0.5 * step * laid.steep;
  if (d > e) return false;
  if (d < -e) return true;
  const mid = j0 + Math.floor(n / 2);
  return anyDown(laid, x, top, step, j0, mid) || anyDown(laid, x, top, step, mid, j1);
}

const ramp = (/** @type {number} */ d, /** @type {number} */ soft) => clamp(0.5 - d / soft, 0, 1);

/** @param {Laid} laid @param {number} x @param {number} top @param {number} step @param {number} j0 @param {number} j1 @param {number} soft @returns {number} */
function brightestDown(laid, x, top, step, j0, j1, soft) {
  const n = j1 - j0;
  const d = laid.d(x, top + (j0 + j1) * 0.5 * step);
  if (n === 1) return ramp(d, soft);
  const e = (n - 1) * 0.5 * step * laid.steep;
  if (d - e >= soft / 2) return 0;
  if (d + e <= -soft / 2) return 1;
  const mid = j0 + Math.floor(n / 2);
  const first = brightestDown(laid, x, top, step, j0, mid, soft);
  if (first >= 1) return first;
  return Math.max(first, brightestDown(laid, x, top, step, mid, j1, soft));
}

/** How many of its points the shape covers, of how many. @param {Foot} foot @param {Laid} laid @returns {[number, number]} */
function count(foot, laid) {
  if (foot.rects) {
    let inside = 0, all = 0;
    for (const r of foot.rects) {
      const w = r[2] - r[0], h = r[3] - r[1];
      const nx = Math.max(Math.round(w * SAMPLES), 1);
      const ny = Math.max(Math.round(h * SAMPLES), 1);
      inside += countInside(laid.at, laid.steep, r[0] - SHIFT, r[1] - SHIFT, w / nx, h / ny, 0, nx, 0, ny);
      all += nx * ny;
    }
    return [inside, all];
  }
  if (foot.column) {
    const [x0, x1] = foot.column;
    const w = x1 - x0;
    const nx = Math.max(Math.round(w * SAMPLES), 1);
    const sx = w / nx;
    const r = laid.reach, my = laid.middle[1];
    const ny = Math.max(Math.round(2 * r * DOWN_SAMPLES), 1);
    const sy = 2 * r / ny;
    const ox = x0 - SHIFT;
    let inside = 0;
    for (let i = 0; i < nx; i++) if (anyDown(laid, ox + (i + 0.5) * sx, my - r, sy, 0, ny)) inside++;
    return [inside, nx];
  }
  const ps = /** @type {number[][]} */ (foot.points);
  let inside = 0;
  for (const p of ps) if (laid.d(p[0], p[1]) < 0) inside++;
  return [inside, ps.length];
}

/** How bright a soft edge `soft` keys wide makes it, 0 to 1. @param {Foot} foot @param {Laid} laid @param {number} soft */
function brightness(foot, laid, soft) {
  if (foot.rects) {
    const b = foot.bounds;
    const cx = (b[0] + b[2]) / 2, cy = (b[1] + b[3]) / 2;
    const ex = (b[2] - b[0]) / 2, ey = (b[3] - b[1]) / 2;
    const d = laid.d(cx, cy);
    const e = Math.sqrt(ex * ex + ey * ey) * laid.steep;
    if (d - e >= soft / 2) return 0;
    if (d + e <= -soft / 2) return 1;
    let sum = 0, all = 0;
    for (const r of foot.rects) {
      const w = r[2] - r[0], h = r[3] - r[1];
      const nx = Math.max(Math.round(w), 1) * SOFT_SAMPLES;
      const ny = Math.max(Math.round(h), 1) * SOFT_SAMPLES;
      for (let j = 0; j < ny; j++) {
        for (let i = 0; i < nx; i++) sum += ramp(laid.d(r[0] + (i + 0.5) * (w / nx), r[1] + (j + 0.5) * (h / ny)), soft);
      }
      all += nx * ny;
    }
    return sum / all;
  }
  if (foot.column) {
    const [x0, x1] = foot.column;
    const w = x1 - x0;
    const nx = Math.max(Math.round(w), 1) * SOFT_SAMPLES;
    const r = laid.reach + soft / 2, my = laid.middle[1];
    const ny = Math.max(Math.round(2 * r * DOWN_SAMPLES), 1);
    const sy = 2 * r / ny;
    let sum = 0;
    for (let i = 0; i < nx; i++) sum += brightestDown(laid, x0 + (i + 0.5) * (w / nx), my - r, sy, 0, ny, soft);
    return sum / nx;
  }
  const ps = /** @type {number[][]} */ (foot.points);
  let sum = 0;
  for (const p of ps) sum += ramp(laid.d(p[0], p[1]), soft);
  return sum / ps.length;
}

/**
 * The lights `laid` lights in full, `small` when it is about a key or less. Those `bright`
 * already may be left out where that changes nothing.
 * @param {Group} g @param {Laid} laid @param {number} cover @param {boolean} small @param {(j: number) => boolean} bright @returns {number[]}
 */
function whole(g, laid, cover, small, bright) {
  const r = laid.reach;
  const [mx, my] = laid.middle;
  /** @type {number[]} */
  const on = [];
  /** @type {[number, number] | null} */
  let best = null;
  const look = (/** @type {number} */ n) => {
    const foot = g.feet[n];
    const [inside, all] = count(foot, laid);
    if (inside === 0) return;
    const share = inside / all;
    const area = share * foot.area;
    if (!best || area > best[1] || (area === best[1] && n < best[0])) best = [n, area];
    if (!small && share >= cover) on.push(foot.j);
  };
  const left = [];
  for (const n of near(g, [mx - r, my - r, mx + r + SHIFT, my + r + SHIFT])) {
    if (!small && bright(g.feet[n].j)) left.push(n);
    else look(n);
  }
  if (!on.length) for (const n of left) look(n);
  if (!on.length) {
    if (best) on.push(g.feet[best[0]].j);
    else {
      const n = nearest(g, laid);
      if (n != null) on.push(g.feet[n].j);
    }
  }
  return on;
}

/** @param {Group} g @param {Laid} laid */
function nearest(g, laid) {
  const [a, b] = laid.pose.half;
  const reach = NEAR + Math.min(a, b);
  const [mx, my] = laid.middle;
  /** @type {[number, number] | null} */
  let best = null;
  for (const n of near(g, [mx - reach, my - reach, mx + reach, my + reach])) {
    const d = toRect(laid.middle, g.feet[n].bounds);
    if (d <= reach && (!best || d < best[1])) best = [n, d];
  }
  return best ? best[0] : null;
}

/** @param {Group} g @param {Laid} laid @param {number} soft @param {(j: number) => boolean} bright @returns {[number, number][]} */
function softly(g, laid, soft, bright) {
  const r = laid.reach + soft / 2;
  const [mx, my] = laid.middle;
  /** @type {[number, number][]} */
  const out = [];
  for (const n of near(g, [mx - r, my - r, mx + r, my + r])) {
    if (bright(g.feet[n].j)) continue;
    const b = brightness(g.feet[n], laid, soft);
    if (b > 0) out.push([g.feet[n].j, b]);
  }
  return out;
}

/** A shape track laid over its lights, as `placeLights` gives them for its fit and area.
 * @param {Light[]} lights @param {[number, Cell][]} cells @param {string|undefined} fit @returns {Stage} */
export function stageOf(lights, cells, fit) {
  /** @type {Member[]} */
  const members = cells.map(([i, c], j) => [j, i, c]);
  /** @type {Member[][]} */
  const groups = [];
  if (fit === 'canvas') groups.push(members);
  else {
    /** @type {Map<string, Member[]>} */
    const byDevice = new Map();
    for (const m of members) {
      const d = String(lights[m[1]].device ?? '');
      const g = byDevice.get(d);
      if (g) g.push(m);
      else { const fresh = [m]; byDevice.set(d, fresh); groups.push(fresh); }
    }
  }
  return { groups: groups.filter((g) => g.length).map((g) => groupOf(lights, g, fit || 'device')) };
}

/** How long one key is in each group's picture. @param {Stage} stage */
export const stageMeasures = (stage) => stage.groups.map((g) => g.k);

/** @param {Stage} stage @param {Figure} fig @param {Pose} pose @param {number} weight @param {number} softness @param {Float64Array} strength @param {Rgb[]} color */
function moment(stage, fig, pose, weight, softness, strength, color) {
  const s = pose.opacity * weight;
  if (s <= 0) return;
  const put = (/** @type {number} */ j, /** @type {number} */ v) => {
    if (v > strength[j]) { strength[j] = v; color[j] = pose.color; }
  };
  // Whether it is about a key or less doesn't depend on the picture: once for all.
  /** @type {boolean | null} */
  let small = null;
  // A light as bright already gains nothing from this moment.
  const bright = (/** @type {number} */ j) => strength[j] >= s;
  for (const g of stage.groups) {
    const laid = new Laid(fig, pose, g.k);
    if (fig.edge === 'whole') {
      if (small == null) small = laid.small();
      for (const j of whole(g, laid, fig.cover, small, bright)) put(j, s);
    } else for (const [j, b] of softly(g, laid, Math.max(softness, 0.01), bright)) put(j, b * s);
  }
}

/** @param {Stage} stage @param {Figure} fig @param {Pose} now @param {Rgb[]} colors @param {(ms: number) => number | null} past @param {number} trail */
function trailSamples(stage, fig, now, colors, past, trail) {
  const k = stage.groups.length ? stage.groups[0].k : /** @type {[number, number]} */ ([1 / KEYS_HIGH, 1 / KEYS_HIGH]);
  let prev = now;
  let change = 0;
  for (let i = 1; i <= 16; i++) {
    const then = past(trail * i / 16);
    if (then == null) break;
    const pose = poseAt(fig, then, colors);
    const a = poseMiddle(prev, k), b = poseMiddle(pose, k);
    const dx = a[0] - b[0], dy = a[1] - b[1];
    const most = Math.max(prev.half[0], prev.half[1]);
    change += Math.sqrt(dx * dx + dy * dy)
      + 2 * Math.abs(prev.half[0] - pose.half[0])
      + 2 * Math.abs(prev.half[1] - pose.half[1])
      + Math.abs(prev.degrees - pose.degrees) * (Math.PI / 180) * most
      + 2 * Math.abs(prev.opacity - pose.opacity);
    prev = pose;
  }
  return change < 1e-9 ? 0 : clamp(Math.ceil(change / 0.75), 1, 16);
}

/**
 * Draws a shape `runs` runs after it began, giving `out` each light that shows something,
 * by its place among the track's lights, with its colour and how much. `past(ms)` says
 * how many runs it had been going `ms` before, for its trail; null before it began.
 * @param {Stage} stage @param {Figure} fig @param {Rgb[]} colors @param {number} softness @param {number} runs
 * @param {(ms: number) => number | null} past @param {number} n @param {(j: number, color: Rgb, cover: number) => void} out
 */
export function drawShape(stage, fig, colors, softness, runs, past, n, out) {
  const strength = new Float64Array(n);
  /** @type {Rgb[]} */
  const color = new Array(n).fill(BLACK);
  const now = poseAt(fig, runs, colors);
  moment(stage, fig, now, 1, softness, strength, color);
  if (fig.trail > 0) {
    const trail = fig.trail;
    const samples = trailSamples(stage, fig, now, colors, past, trail);
    for (let i = 1; i <= samples; i++) {
      const age = trail * i / (samples + 1);
      const then = past(age);
      if (then == null) break;
      const w = 1 - age / trail;
      moment(stage, fig, poseAt(fig, then, colors), w * Math.sqrt(w), softness, strength, color);
    }
  }
  for (let j = 0; j < n; j++) if (strength[j] > 0) out(j, color[j], strength[j]);
}

/** Whether a form name is one Candela knows. @param {unknown} form */
export const isForm = (form) => typeof form === 'string' && FORMS.includes(/** @type {any} */ (form));
