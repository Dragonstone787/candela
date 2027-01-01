// @ts-check
// Animations drawn as the service draws them (crates/candela-core/src/animation.rs and
// animation/motion.rs), for the animation editor's preview and the demo. The same
// numbers go in and the same colours come out, at most 2 of 255 apart:
// web/test/fixtures/animation.json is written by the service's tests and read by
// test/animation.test.js. A change to the drawing goes into both.
//
// An animation is a round of `duration_ms` with up to eight tracks over each other,
// each a motion in its colours over an area. Lights are given as the page knows them:
// where each is in its device (any unit), where on the desk (0 to 1), whether its
// device has keys, its device's id and kind, its key and its number. A track of the
// motion `pattern` draws what the user drew (lib/pattern-draw.js), one of the motion
// `shape` a form with keyframes (lib/shape-draw.js).

import { isStill, patternAt, patternFlashes, patternMoment, patternOver, readFrames, sharesOf, startsAgain } from './pattern-draw.js';
import { drawShape, isStillShape, readShape, shapeShortestRunMs, stageOf } from './shape-draw.js';

/* ─── Types ─── */

/**
 * @typedef {{ keys?: string[], kinds?: string[], devices?: string[], leds?: [number, number][], box?: [number, number, number, number] }} AreaPart
 * @typedef {{ motion: string, colors?: string[], area?: AreaPart[], fit?: 'device'|'area'|'canvas', start_ms?: number,
 *   length_ms?: number, runs?: number, fade_in_ms?: number, fade_out_ms?: number, angle?: number, size?: number,
 *   softness?: number, origin?: [number, number], opacity?: number, blend?: string,
 *   pattern?: import('./pattern-draw.js').Pattern, shape?: import('./shape-draw.js').ShapeGiven }} Track
 * @typedef {{ duration_ms: number, pause_ms?: number, tracks: Track[] }} Animation
 * @typedef {{ x: number, y: number, cx?: number, cy?: number, few?: boolean, seed?: number, device?: string,
 *   kind?: string, key?: string|null, led?: number }} Light
 * @typedef {{ x: number, y: number, edge: boolean, few: boolean, seed: number }} Cell
 * @typedef {[number, number, number]} Rgb
 * @typedef {{ group: string, uses: string[], colors: string[], seconds: number, goesOn: boolean, size: number,
 *   softness: number, flashes: number|null, settles: number|null, once: boolean, fills: boolean }} MotionInfo
 */

const f = Math.fround;
const TAU = f(Math.PI * 2);

/* ─── The motions ─── */

/**
 * @param {string} group @param {string[]} uses @param {string[]} colors @param {number} seconds @param {boolean} goesOn
 * @param {{ size?: number, softness?: number, flashes?: number, settles?: number, once?: boolean, fills?: boolean }} [more]
 * @returns {MotionInfo}
 */
const info = (group, uses, colors, seconds, goesOn, more = {}) => ({
  group, uses, colors, seconds: f(seconds), goesOn, size: f(more.size ?? 0.3), softness: f(more.softness ?? 0.5),
  flashes: more.flashes == null ? null : f(more.flashes), settles: more.settles == null ? null : f(more.settles),
  once: !!more.once, fills: !!more.fills,
});

/** What each motion is like, in the order the editor offers them. @type {Record<string, MotionInfo>} */
export const MOTIONS = {
  still: info('whole', [], ['#ff7814'], 3, true, { settles: 0, fills: true }),
  gradient: info('whole', ['angle'], ['#ff005a', '#5000ff'], 3, true, { settles: 0, fills: true }),
  flash: info('whole', [], ['#ffffff'], 0.95, false, { flashes: 0.95, once: true }),
  breathe: info('whole', [], ['#0078ff'], 3, true, { flashes: 3 }),
  blink: info('whole', ['softness'], ['#ff0000'], 1, true, { softness: 0.2, flashes: 1 }),
  heartbeat: info('whole', [], ['#ff001e'], 1.2, true, { flashes: 0.35 }),
  alarm: info('whole', [], ['#ff0000'], 0.8, true, { flashes: 0.8 }),
  glow: info('whole', [], ['#ff4100', '#ff0000'], 2, true, { flashes: 2.6 }),
  faint: info('whole', [], ['#4c3a38', '#481507'], 3, true, { flashes: 2.4 }),
  fade_to: info('whole', [], ['#003cff'], 3, true, { settles: 0.8, fills: true }),
  course: info('whole', [], ['#ff0000', '#ff9600', '#00c850', '#0050ff'], 3, true, { settles: 2.3, fills: true }),
  cycle: info('whole', [], ['#ff0000', '#ff9600', '#00c850', '#0050ff'], 3, true, { flashes: 1.2, fills: true }),
  hint: info('whole', [], ['#ffb400'], 1.3, true, { flashes: 1.3 }),
  wave: info('moving', ['angle', 'size', 'softness'], ['#ff2200', '#ffaa00'], 1, false, { size: 0.25, softness: 1, flashes: 1 }),
  wipe: info('moving', ['angle', 'softness'], ['#00c8ff', '#003cff'], 1, false, { softness: 0.3, flashes: 1 }),
  drain: info('moving', ['angle', 'softness'], ['#ff2800', '#ffa000'], 1, false, { softness: 0.3, flashes: 1 }),
  chase: info('moving', ['angle', 'size', 'softness'], ['#ffffff', '#008cff'], 1.5, true, { flashes: 1.5 }),
  scanner: info('moving', ['angle', 'size', 'softness'], ['#ff0000'], 2, true, { size: 0.18, softness: 0.7, flashes: 1 }),
  stripes: info('moving', ['angle', 'size', 'softness'], ['#ffc800', '#140800'], 2, true, { size: 0.25, softness: 0.3, flashes: 2, fills: true }),
  rainbow: info('moving', ['angle', 'size'], ['#ff0000', '#ffc800', '#00ff00', '#00ffff', '#0028ff', '#dc00ff'], 3, true, { size: 1, flashes: 1, fills: true }),
  up: info('moving', ['angle'], ['#00ffff', '#006eff'], 1.15, false, { flashes: 1.15, once: true }),
  down: info('moving', ['angle'], ['#00ffff', '#006eff'], 1.15, false, { flashes: 1.15, once: true }),
  left: info('moving', ['angle'], ['#00ff00'], 1.15, false, { flashes: 1.15, once: true }),
  right: info('moving', ['angle'], ['#00ff00'], 1.15, false, { flashes: 1.15, once: true }),
  rise: info('moving', ['angle'], ['#ff960a'], 3.1, false, { flashes: 3.1, once: true }),
  fill: info('moving', ['angle'], ['#005aff', '#ffffff'], 3.5, true),
  finish: info('moving', ['angle'], ['#00e600'], 3.5, true, { settles: 3 }),
  burn: info('moving', ['angle'], ['#f5ebd7', '#ff9628', '#781e00', '#000000'], 3, false, { fills: true }),
  drift: info('moving', ['angle'], ['#ff005a', '#ff8c00', '#00c8a0', '#5000ff'], 3, true, { flashes: 1.1, fills: true }),
  turns: info('moving', ['angle'], ['#ff0000', '#0000ff'], 2, true, { flashes: 0.52 }),
  span: info('moving', ['angle'], ['#463ca0', '#aa3c82', '#f05a32', '#ff9628'], 3, true, { fills: true }),
  pattern: info('shapes', ['pattern', 'angle', 'size', 'softness', 'origin'], ['#ff2a6d', '#ffe9d0'], 1, true, { size: 1, softness: 0 }),
  shape: info('shapes', ['shape', 'softness'], ['#2f7bff', '#ff2a6d'], 1, true, { size: 1, softness: 0.5 }),
  pulse: info('shapes', ['origin', 'softness'], ['#ff4100'], 2, false, { softness: 0.3, flashes: 2 }),
  ring: info('shapes', ['origin', 'size', 'softness'], ['#00ffff', '#006eff'], 0.95, false, { size: 0.2, softness: 1, flashes: 0.95, once: true }),
  ring_in: info('shapes', ['origin', 'size', 'softness'], ['#aa00ff'], 0.95, false, { size: 0.15, softness: 1, flashes: 0.95 }),
  burst: info('shapes', ['origin'], ['#ffffff', '#ffcd1e', '#eb5000', '#820c00'], 2.4, false, { flashes: 2.4, once: true }),
  beam: info('shapes', ['origin', 'size', 'softness'], ['#ffffff'], 2, true, { size: 0.25 }),
  halo: info('shapes', ['origin'], ['#ffc878', '#f05a1e', '#78143c', '#140028'], 3, true, { fills: true }),
  wheel: info('shapes', ['angle', 'origin', 'size', 'softness'], ['#ff5a00'], 2, true, { size: 0.25, softness: 0.4, flashes: 1 }),
  spin: info('shapes', ['origin'], ['#ffffff'], 2.7, true, { flashes: 1.2 }),
  heart: info('shapes', ['origin'], ['#ff0000', '#500000'], 1.8, true, { flashes: 0.5 }),
  aid: info('shapes', ['origin'], ['#00ff00'], 2.7, false, { flashes: 2.7, once: true }),
  arc: info('shapes', ['origin'], ['#ffffff'], 2, true, { settles: 0.75 }),
  cross: info('shapes', [], ['#ff0000'], 1.5, true, { settles: 0.85 }),
  claws: info('shapes', [], ['#ff0000'], 1.5, true, { settles: 0.4 }),
  slash: info('shapes', ['size'], ['#d80000', '#560000'], 2.7, false, { size: 0.13, flashes: 2.7, once: true }),
  sides: info('shapes', [], ['#ff0000'], 1.5, true, { settles: 0.4 }),
  middle: info('shapes', [], ['#ff0000'], 1.5, true, { settles: 0.4 }),
  band: info('shapes', ['angle', 'size'], ['#ffd700'], 2, true, { size: 0.34, settles: 0 }),
  bar: info('shapes', ['angle'], ['#ff0000'], 2, false, { flashes: 2, once: true }),
  border: info('shapes', [], ['#ffffff'], 2, true, { settles: 0 }),
  edges: info('shapes', [], ['#ff0000'], 3.1, false, { flashes: 3.1, once: true }),
  throb: info('shapes', [], ['#ff0000'], 2, true, { flashes: 2 }),
  frame: info('shapes', [], ['#ffffff', '#001e3c', '#003c69', '#3c2d96'], 3, true, { fills: true }),
  flag: info('shapes', [], ['#002896', '#ffffff', '#ff0000', '#000000'], 3, false, { fills: true }),
  recoil: info('shapes', ['angle'], ['#ff0000'], 0.7, false, { flashes: 0.7, once: true }),
  checker: info('shapes', ['angle', 'size', 'softness'], ['#ff0050', '#003cff'], 2, true, { size: 0.25, flashes: 1, fills: true }),
  splatter: info('shapes', ['size'], ['#e60000', '#780000'], 3.1, false, { size: 0.55, flashes: 3.1, once: true }),
  dead: info('shapes', [], ['#ffffff', '#9b1818'], 3.5, true, { settles: 2.9 }),
  sky: info('nature', ['angle'], ['#00afff', '#28b4ff', '#5fc8ff', '#87dcff'], 3, true, { fills: true }),
  land: info('nature', ['angle'], ['#3c698c', '#5f915a', '#78af23', '#6e9b14'], 3, true, { fills: true }),
  ground: info('nature', ['angle'], ['#081e05', '#234b0f', '#467814', '#699b19'], 3, true),
  shore: info('nature', ['angle'], ['#081437', '#14418c', '#235fb4', '#4b91d7'], 3, true),
  clouds: info('nature', [], ['#c8cdd2'], 3, true),
  flight: info('nature', [], ['#055a96', '#1973b4', '#3c91cd', '#64afe1'], 3, true, { fills: true }),
  fall: info('nature', ['angle'], ['#050709', '#30363c', '#55707d', '#8ca8e1'], 3, true, { flashes: 0.67 }),
  snow: info('nature', ['angle', 'size'], ['#ebf0ff'], 4, true),
  flames: info('nature', ['angle'], ['#0a0400', '#783000', '#d75f05', '#ff9b23'], 2, true),
  water: info('nature', ['angle', 'size'], ['#00143c', '#005aaa', '#78dcff'], 4, true, { size: 0.5, fills: true }),
  aurora: info('nature', ['angle', 'size'], ['#00ff78', '#00b4c8', '#8c28ff'], 6, true, { size: 0.6 }),
  lightning: info('nature', ['size'], ['#ffffff'], 2, false, { size: 0.18, flashes: 2, once: true }),
  grain: info('texture', [], ['#001e3c', '#003c69', '#193c82', '#3c2d96'], 3, true, { fills: true }),
  noise: info('texture', [], ['#141414', '#3c3c3c', '#6e6e6e', '#bebebe'], 2, true, { fills: true }),
  sparkle: info('texture', [], ['#ffffff', '#ff960a', '#ff0000', '#006eff'], 1.8, true),
  confetti: info('texture', ['size'], ['#ff2850', '#ffc800', '#00dc78', '#008cff', '#c83cff'], 2, true),
  matrix: info('texture', ['angle', 'size'], ['#b4ffb4', '#00aa28'], 2, true, { size: 0.5 }),
  stars: info('shapes', ['origin'], ['#ff4100', '#ffffff'], 2.4, false, { flashes: 2.4, once: true }),
  pillars: info('shapes', [], ['#ffffff'], 2.4, false, { flashes: 2.4, once: true }),
};

/** The bounds of an animation's numbers, as the service checks them. */
export const LIMITS = {
  minDuration: 100, maxDuration: 20000, maxPause: 10000, maxTracks: 8, maxColors: 8, minRuns: 0.1, maxRuns: 50,
  minSize: 0.02, maxSize: 2, maxAreaParts: 16,
};
/** A flash comes again after this long at the soonest: three times a second. */
const FLASH_MS = 334;
/** How many times faster than its own pace a motion that doesn't flash may run. */
const FASTEST = 4;

/* ─── Small pieces, as animation/paint.rs has them ─── */

const WHITE = /** @type {Rgb} */ ([255, 255, 255]);
const BLACK = /** @type {Rgb} */ ([0, 0, 0]);
const clamp = (/** @type {number} */ v, /** @type {number} */ lo, /** @type {number} */ hi) => Math.min(Math.max(v, lo), hi);
/** Rust's `x as u32` of a 32-bit float: nothing below 0, not a number gives 0. The
 * service works in 32 bits, so a number just under a whole one may be that one there. @param {number} k */
const whole = (k) => { const v = f(k); return v >= 4294967295 ? 4294967295 : v > 0 ? Math.floor(v) : 0; };
/** Rust's `floor` of a 32-bit float. @param {number} k */
const floor = (k) => Math.floor(f(k));
/** Rust's `fract`: what is left after the whole part, with the sign of `k`. @param {number} k */
const fract = (k) => { const v = f(k); return v - Math.trunc(v); };
/** @param {number} k @param {number} n */
const remEuclid = (k, n) => { const r = k % n; return r < 0 ? r + n : r; };
/** @param {number} v */
const byte = (v) => (v >= 255 ? 255 : v > 0 ? Math.round(v) : 0);

/** @param {string} hex @returns {Rgb} */
function rgbOf(hex) {
  const n = parseInt(String(hex).slice(1, 7), 16);
  return Number.isFinite(n) ? [(n >> 16) & 255, (n >> 8) & 255, n & 255] : [0, 0, 0];
}

/** `a` to `b`, `k` of the way. @param {Rgb} a @param {Rgb} b @param {number} k @returns {Rgb} */
function blend(a, b, k) {
  const t = clamp(k, 0, 1);
  return [byte(a[0] + (b[0] - a[0]) * t), byte(a[1] + (b[1] - a[1]) * t), byte(a[2] + (b[2] - a[2]) * t)];
}
const scaled = (/** @type {Rgb} */ c, /** @type {number} */ k) => blend(BLACK, c, k);

/** A number from 0 to 1 that looks like chance and is always the same for `n`. @param {number} n */
function noise(n) {
  let h = (Math.imul(n >>> 0, 0x9e3779b9) ^ 0x5bd1e995) >>> 0;
  h = (h ^ (h >>> 15)) >>> 0;
  h = Math.imul(h, 0x85ebca6b) >>> 0;
  h = (h ^ (h >>> 13)) >>> 0;
  return (h & 0xffff) / 65535;
}

/** A light's own brightness, 0 to 1, going softly from one to the next about `pace` times a second. */
function grain(/** @type {number} */ seed, /** @type {number} */ t, /** @type {number} */ pace) {
  const at = t * pace + noise((seed ^ 0x51) >>> 0) * 8;
  const step = floor(at);
  let k = fract(at);
  const one = (/** @type {number} */ s) => noise((Math.imul(seed, 31) + Math.imul(whole(s), 131)) >>> 0);
  k = k * k * (3 - 2 * k);
  return one(step) * (1 - k) + one(step + 1) * k;
}

/** Comes until `there`, stays until `goes` and is over at `over`, 0 to 1. */
const held = (/** @type {number} */ t, /** @type {number} */ there, /** @type {number} */ goes, /** @type {number} */ over) =>
  Math.min(t / there, 1) * clamp(1 - (t - goes) / (over - goes), 0, 1);
const beat = (/** @type {number} */ t, /** @type {number} */ at) => clamp((1 - Math.abs((t % 1.2) - at) / 0.24) * 1.7, 0, 1);
const flicker = (/** @type {number} */ t) => (t < 0.75 ? 0.35 + 0.35 * Math.abs(Math.sin(TAU * t * 2)) : 1);
function dying(/** @type {number} */ t) {
  const k = t < 0.6 ? 0 : Math.min((t - 0.6) / 0.3, 1) - 0.62 * clamp((t - 1.3) / 1.6, 0, 1);
  return scaled(WHITE, k);
}
const struck = (/** @type {Rgb} */ c, /** @type {number} */ t) => blend(WHITE, c, (t - 0.15) / 0.25);
function band(/** @type {number} */ away, /** @type {number} */ half, /** @type {number} */ softness) {
  const soft = half * softness;
  if (soft <= 1e-4) return away <= half ? 1 : 0;
  return clamp((half - away) / soft, 0, 1);
}
const triangle = (/** @type {number} */ k) => 1 - Math.abs(2 * remEuclid(k, 1) - 1);
const inRange = (/** @type {number} */ v, /** @type {number} */ lo, /** @type {number} */ hi) => lo <= v && v < hi;

/** A motion's colours: at least one, and the last goes on. */
class Colors {
  /** @param {Rgb[]} list */
  constructor(list) { this.list = list; }
  get count() { return Math.max(this.list.length, 1); }
  /** @param {number} i */
  get(i) { return this.list[Math.min(i, this.list.length - 1)] || BLACK; }
  last() { return this.list[this.list.length - 1] || BLACK; }
  /** @param {number} k */
  mix(k) {
    const n = this.count;
    if (n === 1) return this.get(0);
    const x = clamp(k, 0, 1) * (n - 1);
    const i = Math.min(whole(x), n - 2);
    return blend(this.get(i), this.get(i + 1), x - i);
  }
  /** @param {number} k */
  turn(k) {
    const n = this.count;
    const x = remEuclid(k, 1) * n;
    const i = Math.min(whole(x), n - 1);
    return blend(this.get(i), this.get((i + 1) % n), x - i);
  }
}

/** @typedef {{ angle: number, size: number, softness: number, origin: [number, number] }} Shape */

/** The cell as a motion whose way is turned by `angle` degrees sees it. @param {Cell} cell @param {number} angle @returns {Cell} */
function turned(cell, angle) {
  if (angle === 0 || !Number.isFinite(angle)) return cell;
  // In 32 bits step by step, as the service turns it.
  const r = f(angle * f(Math.PI / 180));
  const s = f(Math.sin(r)), c = f(Math.cos(r));
  const along = f(f(cell.x * c) + f(cell.y * s));
  const across = f(f(cell.y * c) - f(cell.x * s));
  const a0 = Math.min(0, c, s, f(c + s)), a1 = Math.max(0, c, s, f(c + s));
  const b0 = Math.min(0, -s, c, f(c - s)), b1 = Math.max(0, -s, c, f(c - s));
  return { ...cell, x: f(f(along - a0) / Math.max(f(a1 - a0), 1e-6)), y: f(f(across - b0) / Math.max(f(b1 - b0), 1e-6)) };
}

/** A motion with its colours and shape, ready to draw lights. */
class Pen {
  /** @param {string} motion @param {Colors} colors @param {Shape} shape */
  constructor(motion, colors, shape) {
    const m = MOTIONS[motion] || MOTIONS.still;
    this.motion = MOTIONS[motion] ? motion : 'still';
    this.colors = colors;
    this.shape = shape;
    this.seconds = m.seconds;
    // A pattern turns and moves its picture itself, in its cells, and a shape its form;
    // a wheel turns itself.
    const pattern = motion === 'pattern' || motion === 'shape';
    this.turns = m.uses.includes('angle') && motion !== 'wheel' && !pattern && shape.angle !== 0;
    this.moves = m.uses.includes('origin') && !pattern && (shape.origin[0] !== 0.5 || shape.origin[1] !== 0.5);
    /** @type {import('./pattern-draw.js').Pattern | null} */
    this.pattern = null;
  }

  /** @param {Cell} cell @param {number} t @param {number} u @returns {[Rgb, number]} */
  draw(cell, t, u) {
    let c = cell;
    if (this.moves) c = { ...c, x: f(c.x - f(this.shape.origin[0] - 0.5)), y: f(c.y - f(this.shape.origin[1] - 0.5)) };
    if (this.turns) c = turned(c, this.shape.angle);
    const asWhole = c.few ? few(this, c, t, u) : null;
    return asWhole || picture(this, c, t, u);
  }
}

const shapeOf = (/** @type {string} */ motion) => {
  const m = MOTIONS[motion] || MOTIONS.still;
  return /** @type {Shape} */ ({ angle: 0, size: m.size, softness: m.softness, origin: [0.5, 0.5] });
};

/** The same for a fan, a strip or a mouse: shapes that need keys come and go as a whole. */
function few(/** @type {Pen} */ pen, /** @type {Cell} */ cell, /** @type {number} */ t, /** @type {number} */ u) {
  const { colors, seconds } = pen;
  const main = colors.get(0), other = colors.get(1);
  /** @type {(c: Rgb, a: number) => [Rgb, number]} */
  const out = (c, a) => [c, a];
  switch (pen.motion) {
    case 'hint': case 'border': case 'band': case 'clouds': return out(main, 0);
    case 'beam': return out(main, 0.25);
    case 'throb': return picture(pen, { ...cell, edge: true }, t, u);
    case 'edges': return out(main, held(t, 0.35, 1.2, 2.2));
    case 'burst': return out(colors.mix((t - 0.15) / 2.1 + noise(cell.seed) * 0.2), held(t, 0.2, 1.7, seconds));
    case 'arc': return out(main, flicker(t) * (0.95 + 0.05 * Math.sin(TAU * t * 0.5)));
    case 'middle': case 'claws': case 'cross': return out(struck(main, t), 1);
    case 'slash': return out(main, held(t, 0.3, 0.6, 1.7));
    case 'splatter': return out(blend(main, other, u), (1 - u) ** 2 * Math.min(t * 5, 1));
    case 'aid': return out(main, held(t, 0.35, 1.4, seconds));
    case 'heart': return out(blend(other, main, Math.max(beat(t, 0.15), 0.7 * beat(t, 0.65))), 0.85);
    case 'ring': return out(blend(other, main, u), (1 - u) ** 2);
    case 'bar': case 'pulse': case 'stars': case 'pillars': return out(main, held(t, 0.35, 1.1, 1.9));
    case 'recoil': return out(main, (1 - u) * Math.min(t * 12, 1));
    case 'flight': return out(colors.mix(clamp((cell.y - 0.08) / 0.84, 0, 1)), 1);
    case 'fill': return out(main, clamp((t - 0.5) / 1.4, 0, 1));
    case 'dead': return out(dying(t), 1);
    default: return null;
  }
}

/** How many lines of keys the lower part of a picture leaves to the sky. */
const HORIZON = 0.34;

/** @param {Pen} pen @param {Cell} cell @param {number} t @param {number} u @returns {[Rgb, number]} */
function picture(pen, cell, t, u) {
  const { colors, shape, seconds } = pen;
  const { x, y, edge, seed } = cell;
  const main = colors.get(0), other = colors.get(1);
  const own = noise(seed);
  const crossing = (/** @type {number} */ at) => clamp((t - at * 0.25) / 0.25, 0, 1) * clamp(1 - (t - 0.5 - at * 0.3) / 0.3, 0, 1);
  const down = clamp((y - 0.08) / 0.84, 0, 1);
  switch (pen.motion) {
    case 'still': return [main, 1];
    case 'fade_to': return [main, Math.min(t / 0.8, 1)];
    case 'sky': return [colors.mix(down), 1];
    case 'land': return [scaled(colors.mix(down + (own - 0.5) * 0.55), 0.6 + 0.6 * grain(seed, t, 0.5)), 1];
    case 'ground': {
      const g = grain(seed, t, 0.3);
      return [colors.mix(g * g * 1.1), y > HORIZON + (own - 0.5) * 0.35 ? 1 : 0];
    }
    case 'shore': return [colors.mix(grain(seed, t, 1)), y > 0.5 ? 1 : 0];
    case 'clouds': {
      const a = Math.sin(TAU * (x * 1.3 - t * 0.28)) * Math.cos(TAU * (y * 0.6 + x * 0.4 + t * 0.11));
      return [main, clamp((a - 0.55) * 2.2, 0, 0.8)];
    }
    case 'flight': {
      const [white, cloud] = picture(new Pen('clouds', new Colors([[235, 240, 245]]), shape), cell, t, u);
      return [blend(colors.mix(down), blend(colors.mix(1), white, 0.8), cloud), 1];
    }
    case 'grain': return [colors.mix(grain(seed, t, 1.1)), 1];
    case 'noise': return [colors.mix(grain(seed, t, 3)), 1];
    case 'fall': {
      const column = seed % 97;
      const way = t * (3 + 2.5 * noise(column)) - y * 6 + noise(column + 40) * 60;
      const drop = noise((Math.imul(column, 57) + whole(Math.max(floor(way), 0))) >>> 0);
      const bright = Math.min(0.05 + drop * (0.85 + 0.6 * (1 - fract(way))), 1);
      return [colors.mix(bright), 0.55 + 0.45 * bright];
    }
    case 'flames': {
      const heat = clamp(grain(seed, t, 1.7) * 0.75 + y * 0.45, 0, 1);
      return [colors.mix(heat), Math.min(0.35 + heat, 1)];
    }
    case 'pulse': {
      const d = Math.sqrt(((x - 0.5) * 1.1) ** 2 + ((y - 0.5) * 0.4) ** 2);
      const ramp = Math.max(0.15 * (shape.softness / f(0.3)), 0.005);
      const at = (/** @type {number} */ s) => clamp((t - s - d * 0.9) / ramp, 0, 1);
      return [main, at(0.05) * (1 - at(1))];
    }
    case 'recoil': return [main, clamp((Math.abs(x - 0.5) - 0.12) / 0.3, 0, 1) * (1 - u) * Math.min(t * 12, 1)];
    case 'flash': return [main, Math.min(u < 0.45 ? u / 0.4 : (1 - u) / 0.5, 1)];
    case 'lightning': {
      const bolt = own > 1 - shape.size ? held(t, 0.35, 0.9, 1.8) : 0;
      const sky = Math.max(held(t - 0.4, 0.3, 0.7, 1.6), 0) * (0.4 + 0.5 * noise(seed + 21));
      return [main, Math.max(bolt, sky)];
    }
    case 'glow': return [blend(other, main, 0.65 + 0.35 * Math.sin(TAU * t / 2.6)), 0.8];
    case 'hint': return [blend(WHITE, main, Math.min((t % 1.3) / 0.6, 1)), 1];
    case 'alarm': {
      const at = t % 0.8;
      return [main, at < 0.12 ? at / 0.12 : Math.max(1 - (at - 0.12) / 0.45, 0)];
    }
    case 'turns': {
      const turn = t / 0.52;
      const cover = clamp(1.5 - Math.abs(fract(turn) - 0.18 - x * 0.45) * 5, 0, 1);
      return [whole(turn) % 2 === 0 ? main : other, cover];
    }
    case 'ring': {
      const d = Math.sqrt((x - 0.5) ** 2 + ((y - 0.5) * 0.6) ** 2);
      return [blend(other, main, u), band(Math.abs(d - u * 0.75), shape.size, shape.softness) * (1 - u * u)];
    }
    case 'burst': {
      const d = Math.sqrt((x - 0.4) ** 2 + ((y - 0.5) * 0.4) ** 2);
      const since = u - d * 0.12;
      const heat = 0.92 - since * 1.1 + (own - 0.5) * 0.9;
      return [colors.mix(1 - heat), since < 0 ? 0 : clamp(heat * 3, 0, 1)];
    }
    case 'bar': {
      const half = 0.6 - 0.25 * clamp((t - 0.2) / 0.4, 0, 1) - 0.12 * clamp((t - 0.7) / 0.5, 0, 1);
      const between = clamp((half - Math.abs(y - 0.5)) * 5 + 0.5, 0, 1);
      return [main, 0.85 * between * held(t, 0.6, 0.9, 2)];
    }
    case 'up': return [blend(main, other, 1 - y), crossing(1 - y)];
    case 'down': return [blend(main, other, y), crossing(y)];
    case 'left': return [main, crossing(1 - x)];
    case 'right': return [main, crossing(x)];
    case 'rise': {
      const comes = clamp((t - (1 - y) * 0.3) / 0.25, 0, 1);
      return [colors.mix(x), comes * clamp((seconds - t) / 1, 0, 1)];
    }
    case 'fill': {
      const comes = clamp((t - 0.5 - (1 - y) * 0.9) / 0.25, 0, 1);
      const glitter = clamp((grain(seed, t, 1.4) - 0.8) * 6, 0, 1);
      return [blend(main, other, t > 1.8 ? glitter : 0), comes];
    }
    case 'finish': {
      const first = 0.35 * Math.max(1 - Math.abs(1 - y - (t * 3 - 0.4)) / 0.5, 0);
      const then = clamp((t - 1.1 - (1 - y) * 0.5) / 1.4, 0, 1);
      return [scaled(main, Math.max(first, then)), 1];
    }
    case 'edges': return [main, edge ? clamp(Math.min(t / 0.3, (seconds - t) / 0.8), 0, 1) : 0];
    case 'throb': {
      const at = t % 2;
      const k = at < 0.25 ? at / 0.25 : Math.max(1 - (at - 0.25) / 1.3, 0);
      return [main, edge ? k : 0];
    }
    case 'border': return [main, edge ? 1 : 0];
    case 'sides': return [struck(main, t), inRange(x, 0.18, 0.8) ? 0 : 1];
    case 'middle': return [struck(main, t), inRange(x, 0.1, 0.62) && inRange(y, 0.33, 0.84) ? 1 : 0];
    case 'claws': {
      const across = (x * 22 + y * 7 - 6) / 4.5;
      const there = inRange(across, 0, 3) && fract(across) < 0.5;
      const behind = !same(other, main) && !there;
      return [behind ? other : struck(main, t), there || behind ? 1 : 0];
    }
    case 'cross': {
      const stroke = (/** @type {number} */ k) => Math.abs((x - 0.34) * 1.7 * k - (y - 0.5)) < 0.12;
      const first = stroke(-1), second = stroke(1) && t > 0.45;
      const bandOn = !same(other, main) && !first && !second && inRange(y, 0.33, 0.67);
      const color = bandOn ? other : struck(main, second ? t - 0.45 : t);
      return [color, first || second || bandOn ? 1 : 0];
    }
    case 'slash': {
      const away = Math.abs(x + y * 0.45 - 0.55);
      const k = shape.size / f(0.13);
      const color = away < 0.13 * k ? blend(WHITE, main, (t - 0.1) / 0.35) : other;
      return [color, away < 0.3 * k ? held(t, 0.17, 0.9, seconds) : 0];
    }
    case 'splatter': {
      const goes = 0.7 + noise(seed + 3) * 1.3;
      return [blend(other, main, noise(seed + 9)), own > 1 - shape.size ? held(t, 0.25, goes, goes + 1.1) : 0];
    }
    case 'beam': {
      const k = shape.size / 0.25;
      const d = Math.sqrt(((x - 0.46) / (0.25 * k)) ** 2 + ((y - 0.5) / (0.62 * k)) ** 2);
      const soft = Math.max(shape.softness / 0.5, 0.01);
      return [main, clamp((1.25 - d) * 1.6 / soft, 0, 1)];
    }
    case 'arc': {
      const d = Math.sqrt(((x - 0.37) / 0.3) ** 2 + ((y - 0.8) / 0.56) ** 2);
      const there = y < 0.8 && inRange(d, 0.68, 1.15);
      return [main, there ? flicker(t) * (0.95 + 0.05 * Math.sin(TAU * t * 0.5)) : 0];
    }
    case 'band': {
      const half = shape.size / 2;
      return [main, inRange(y, 0.5 - half, 0.5 + half) ? 1 : 0];
    }
    case 'sparkle': {
      const twinkle = Math.max(Math.sin(TAU * (t * 0.9 + own)), 0) ** 3;
      return [colors.get(whole(noise(seed + 7) * (colors.count - 0.01))), twinkle];
    }
    case 'heart': {
      const away = Math.abs(x - 0.3) - 0.19 * (1 - Math.max(y - 0.25, 0) / 0.72);
      const arch = y > 0.17 || inRange(Math.abs(x - 0.3), 0.05, 0.16);
      const cover = !arch || away > 0.02 ? 0 : away > -0.06 ? Math.max(beat(t, 0.15), beat(t, 0.65)) : beat(t, 0.65);
      return [main, cover];
    }
    case 'aid': {
      const cover = held(t, 0.35, 1.6, seconds);
      const there = Math.abs(y - 0.5) < 0.17 || Math.abs(x - 0.47) < 0.046;
      return there ? [main, cover] : [scaled(WHITE, 0.3), cover * Math.max(1 - t / 1.3, 0)];
    }
    case 'spin': {
      const [middle, wide, high] = cell.few ? [0.5, 8, 8] : [0.34, 22, 6];
      const dx = (x - middle) * wide, dy = (y - 0.5) * high;
      const sin = Math.sin(t * 2.6), cos = Math.cos(t * 2.6);
      const away = Math.abs(dx * sin - dy * cos), along = Math.abs(dx * cos + dy * sin);
      return [main, along < 4.6 ? clamp(1.7 - away, 0, 1) : 0];
    }
    case 'faint': {
      const turn = 0.5 - 0.5 * Math.cos(TAU * t / 2.4);
      return [scaled(blend(other, main, turn), 0.35 + 0.65 * grain(seed, t, 0.8)), 1];
    }
    case 'span': return [scaled(colors.mix(x + (own - 0.5) * 0.4), 0.6 + 0.6 * grain(seed, t, 0.5)), 1];
    case 'halo': {
      const d = Math.sqrt(((x - 0.4) / 0.5) ** 2 + ((y - 0.5) / 0.9) ** 2);
      return [scaled(colors.mix(d + (own - 0.5) * 0.3), 0.7 + 0.45 * grain(seed, t, 0.7)), 1];
    }
    case 'frame': {
      if (edge) return [main, 1];
      const inner = new Colors(Array.from({ length: colors.count }, (_, i) => colors.get(i + 1)));
      return [inner.mix(grain(seed, t, 0.8)), 1];
    }
    case 'drift': return [colors.turn(x + y * 0.12 - t * 0.22), 1];
    case 'flag': {
      const stripe = whole(y * 6) % 2 === 0 ? other : colors.get(2);
      const flag = x < 0.38 && y < 0.6 ? main : stripe;
      const after = scaled(colors.last(), Math.min(0.3 + 0.9 * grain(seed, t, 1.2), 1) * clamp(1 - (t - 1.3) / 1.7, 0, 1));
      return [blend(flag, after, (t - 0.75 - (1 - x) * 0.5) / 0.25), clamp(1 - (t - 2.6) / 0.4, 0, 1)];
    }
    case 'stars': case 'pillars': {
      const [color, disc] = picture(new Pen('pulse', colors, shapeOf('pulse')), cell, t * 1.2, u);
      let there, white;
      if (pen.motion === 'stars') {
        const twinkle = 0.5 + 0.5 * Math.sin(TAU * (t * 0.8 + noise(seed + 5)));
        there = own > 0.66 ? twinkle * held(t - 0.3, 0.3, 1.3, 2.1) : 0;
        white = true;
      } else {
        const column = Math.floor(whole(x * 22) / 3);
        const lit = clamp(Math.sin(TAU * (t * 0.6 + noise(column + 11))) * 2 - 0.6, 0, 1);
        there = lit * held(t - 0.5, 0.2, 1, 1.9);
        white = own > 0.82;
      }
      there = Math.max(there, 0);
      return [blend(color, white ? WHITE : other, there), Math.max(disc, there)];
    }
    case 'burn': return [colors.mix((y - 1.2 + (t - 0.2) * 0.55 + (own - 0.5) * 0.35) * 3), clamp(1 - (t - 2.5) / 0.4, 0, 1)];
    case 'course': {
      const over = same(colors.last(), BLACK);
      return [colors.mix(t / 2.2), over ? clamp(1 - (t - 1.9) / 0.4, 0, 1) : 1];
    }
    case 'cycle': return [colors.turn(t / 4.8), 1];
    case 'dead': return edge ? [scaled(other, 0.3 + 0.7 * own), Math.min(t * 3, 1)] : [dying(t), 1];
    case 'wave': {
      const half = shape.size / 2;
      const middle = -half + u * (1 + 2 * half);
      return [colors.mix(x), band(Math.abs(x - middle), half, shape.softness)];
    }
    case 'gradient': return [colors.mix(x), 1];
    case 'rainbow': return [colors.turn(x / Math.max(shape.size, 0.02) - t / seconds), 1];
    case 'chase': {
      const tail = Math.max(shape.size, 0.02);
      const head = remEuclid(t / seconds, 1) * (1 + tail);
      const behind = head - x;
      const ahead = Math.max(shape.softness * 0.06, 1e-3);
      const cover = behind >= 0 ? clamp(1 - behind / tail, 0, 1) ** 2 : clamp(1 + behind / ahead, 0, 1);
      return [blend(main, other, behind / tail), cover];
    }
    case 'scanner': {
      const half = shape.size / 2;
      const middle = half + (0.5 - 0.5 * Math.cos(TAU * t / seconds)) * (1 - 2 * half);
      const away = Math.abs(x - middle);
      return [blend(main, other, away / Math.max(half, 1e-3)), band(away, half, shape.softness)];
    }
    case 'stripes': {
      const k = triangle(x / Math.max(shape.size, 0.02) - t / seconds);
      const soft = Math.max(shape.softness, 0.01);
      return [blend(main, other, clamp((k - 0.5) / soft + 0.5, 0, 1)), 1];
    }
    case 'wipe': {
      const soft = Math.max(shape.softness * 0.3, 1e-3);
      const front = Math.min(u / 0.7, 1) * (1 + soft);
      return [colors.mix(x), clamp((front - x) / soft, 0, 1)];
    }
    case 'drain': {
      const soft = Math.max(shape.softness * 0.3, 1e-3);
      const front = (1 - clamp((u - 0.3) / 0.7, 0, 1)) * (1 + soft);
      return [colors.mix(x), clamp((front - x) / soft, 0, 1)];
    }
    case 'ring_in': {
      const d = Math.sqrt((x - 0.5) ** 2 + ((y - 0.5) * 0.6) ** 2);
      const radius = 0.85 - u * (0.85 + shape.size);
      return [main, band(Math.abs(d - radius), shape.size, shape.softness) * Math.min(u / 0.15, 1)];
    }
    case 'breathe': {
      const k = 0.5 - 0.5 * Math.cos(TAU * t / seconds);
      return [colors.get(whole(t / seconds) % colors.count), k * k * (3 - 2 * k)];
    }
    case 'blink': {
      const at = remEuclid(t / seconds, 1);
      const soft = shape.softness * 0.25;
      const on = at >= 0.5 ? 0 : soft <= 1e-3 ? 1 : clamp(Math.min(at, 0.5 - at) / soft, 0, 1);
      return [colors.get(whole(t / seconds) % colors.count), on];
    }
    case 'heartbeat': {
      const at = t % seconds;
      const bump = (/** @type {number} */ since) => (since < 0 ? 0 : since < 0.05 ? since / 0.05 : Math.max(1 - (since - 0.05) / 0.25, 0));
      return [main, Math.max(bump(at), 0.75 * bump(at - 0.35))];
    }
    case 'wheel': {
      const n = colors.count;
      const around = Math.atan2(y - 0.5, x - 0.5) / TAU - t / seconds - shape.angle / 360;
      const k = remEuclid(around * n, 1);
      const i = whole(remEuclid(floor(around * n), n)) % n;
      const half = clamp(shape.size, 0.02, 1) / 2;
      return [colors.get(i), band(Math.abs(k - half), half, shape.softness)];
    }
    case 'snow': {
      const column = whole(x * 24);
      const fall = y * 2 - t / seconds * (0.8 + 0.6 * noise(column + 3)) - noise(column) * 7;
      const flake = remEuclid(fall, 1);
      const near = Math.max(shape.size * 0.4, 0.02);
      const cover = flake < near ? 1 - flake / near : 0;
      const lit = cover * (0.6 + 0.4 * noise((column * 7 + whole(remEuclid(floor(fall), 64))) >>> 0));
      return colors.list.length > 1 ? [blend(other, main, lit), 1] : [main, lit];
    }
    case 'water': {
      const k = 1 / Math.max(shape.size, 0.02);
      const w = t / seconds * TAU;
      const a = Math.sin(TAU * x * 1.7 * k + w) + Math.sin(TAU * y * 1.1 * k - w * 0.7) + Math.sin(TAU * (x + y) * 0.9 * k + w * 0.5);
      const v = clamp(a / 3 * 0.5 + 0.5, 0, 1);
      return [colors.mix(v * v * (3 - 2 * v)), 1];
    }
    case 'aurora': {
      const k = 1 / Math.max(shape.size, 0.02);
      const w = t / seconds;
      const sway = 0.3 * Math.sin(TAU * (x * 0.5 * k + w));
      const curtain = 0.5 + 0.5 * Math.sin(TAU * (x * 0.8 * k + sway - w * 0.5));
      const height = clamp(1.1 - y * 1.3 + 0.35 * curtain, 0, 1);
      return [colors.mix(0.5 + 0.5 * Math.sin(TAU * (x * 0.6 * k + w * 0.4))), clamp(curtain * height, 0, 1)];
    }
    case 'confetti': {
      const period = seconds * (0.6 + 0.8 * noise(seed + 1));
      const run = t / period + noise(seed + 2);
      const at = remEuclid(run, 1);
      const lasts = clamp(shape.size, 0.02, 1);
      const color = colors.get(whole(noise((seed + Math.imul(whole(Math.max(floor(run), 0)), 13)) >>> 0) * (colors.count - 0.01)));
      return [color, at < lasts ? (1 - at / lasts) ** 2 : 0];
    }
    case 'matrix': {
      const column = whole(x * 24);
      const head = t / seconds * (0.7 + 0.6 * noise(column + 5)) + noise(column + 9) * 5;
      const behind = remEuclid(head - y * 0.9, 1.5);
      const tail = clamp(shape.size, 0.02, 1.5);
      const cover = behind < tail ? (1 - behind / tail) ** 1.5 : 0;
      return [blend(main, other, behind / Math.max(tail * 0.25, 1e-3)), cover];
    }
    case 'checker': {
      const size = Math.max(shape.size, 0.02);
      const odd = (whole(x / size) + whole(y / size)) % 2 === 0;
      const soft = Math.max(shape.softness, 0.01);
      const k = clamp((triangle(t / seconds) - 0.5) / soft + 0.5, 0, 1);
      return [odd ? blend(main, other, k) : blend(other, main, k), 1];
    }
    case 'pattern': {
      const p = pen.pattern;
      if (!p) return [main, 0];
      const fr = readFrames(p);
      return patternAt(fr, p, patternMoment(fr, p, f(t / seconds), shape), colors.list, shape, x, y);
    }
    default: return [main, 0];
  }
}

const same = (/** @type {Rgb} */ a, /** @type {Rgb} */ b) => a[0] === b[0] && a[1] === b[1] && a[2] === b[2];

/* ─── Tracks in time ─── */

/** @param {number} v @param {number} lo @param {number} hi @param {number} or */
const fine = (v, lo, hi, or) => (Number.isFinite(v) ? clamp(v, lo, hi) : or);

/** A track's shape fields, with the motion's where it gives none. @param {Track} track @returns {Shape} */
export function trackShape(track) {
  const own = shapeOf(track.motion);
  const origin = Array.isArray(track.origin) ? track.origin : [0.5, 0.5];
  return {
    angle: fine(f(Number(track.angle ?? 0)), -3600, 3600, 0),
    size: fine(f(Number(track.size ?? own.size)), LIMITS.minSize, LIMITS.maxSize, own.size),
    softness: fine(f(Number(track.softness ?? own.softness)), 0, 1, own.softness),
    origin: [fine(f(Number(origin[0])), 0, 1, 0.5), fine(f(Number(origin[1])), 0, 1, 0.5)],
  };
}

/** A track's colours, as many as its motion is made for at least. @param {Track} track */
function palette(track) {
  const own = (MOTIONS[track.motion] || MOTIONS.still).colors;
  const given = Array.isArray(track.colors) && track.colors.length ? track.colors.slice(0, LIMITS.maxColors) : own;
  const n = Math.min(Math.max(given.length, own.length), LIMITS.maxColors);
  return new Colors(Array.from({ length: n }, (_, i) => rgbOf(given[Math.min(i, given.length - 1)])));
}

const roundMs = (/** @type {Animation} */ a) => clamp(Math.round(Number(a.duration_ms) || 0), LIMITS.minDuration, LIMITS.maxDuration);

/** Whether a track's motion goes on from round to round: a pattern that grows or shrinks begins again. @param {Track} t */
export function goesOn(t) {
  return (MOTIONS[t.motion] || MOTIONS.still).goesOn && !(t.motion === 'pattern' && startsAgain(t.pattern?.move));
}

/** Whether its rounds follow each other without a seam. @param {Animation} a */
function goesOnSmoothly(a) {
  const duration = roundMs(a);
  return !(Number(a.pause_ms) > 0) && a.tracks.every((t) => !(t.start_ms > 0) && (t.length_ms == null || t.length_ms >= duration)
    && !(t.fade_in_ms > 0) && !(t.fade_out_ms > 0) && goesOn(t));
}

/** @type {WeakMap<object, { key: string, ms: number, keyframes?: unknown }>} */
const plans = new WeakMap();

/**
 * The shortest a run of a pattern or shape track may last for how often it flashes, in
 * ms, worked out once for the same pattern or shape (and again when its colours or shape
 * fields change). A shape's trail is counted in a round of `duration` ms, as the service
 * counts it; without one, in the longest round there can be.
 * @param {Track} track @param {number} [duration]
 */
export function shortestRunMs(track, duration = LIMITS.maxDuration) {
  if (track.motion === 'shape') return shapeRunMs(track, duration);
  const p = track.pattern;
  if (track.motion !== 'pattern' || !p || typeof p !== 'object') return 0;
  const shape = trackShape(track);
  const key = JSON.stringify([track.colors, shape, p.order, p.fade, p.move, p.repeat]);
  const known = plans.get(p);
  if (known && known.key === key) return known.ms;
  const ms = patternFlashes(readFrames(p), p, palette(track).list, shape) * FLASH_MS;
  plans.set(p, { key, ms });
  return ms;
}

/** @param {Track} track @param {number} duration */
function shapeRunMs(track, duration) {
  const s = track.shape;
  const fig = s && typeof s === 'object' ? readShape(s) : null;
  if (!fig) return 0;
  const start = Number(track.start_ms) || 0;
  const end = track.length_ms == null ? duration : Math.min(start + Number(track.length_ms), duration);
  const runsGiven = f(Number(track.runs ?? 1));
  const runs = Number.isFinite(runsGiven) ? clamp(runsGiven, f(LIMITS.minRuns), LIMITS.maxRuns) : 1;
  const run = Math.max(end - start, 0) / runs;
  const colors = palette(track).list, softness = trackShape(track).softness;
  const key = JSON.stringify([track.colors, softness, run]);
  const known = plans.get(s);
  if (known && known.key === key && known.keyframes === s.keyframes) return known.ms;
  const ms = shapeShortestRunMs(fig, colors, softness, run);
  plans.set(s, { key, ms, keyframes: s.keyframes });
  return ms;
}

/** Whether a track never changes from its start on: a motion that settles at once, a still pattern or shape. @param {Track} t */
export function settlesAtOnce(t) {
  if (t.motion === 'shape') return isStillShape(t.shape);
  return t.motion === 'pattern' ? isStill(t.pattern) : (MOTIONS[t.motion] || MOTIONS.still).settles === 0;
}

/** One round and the rest after it, when it repeats. @param {Animation} a */
export function periodMs(a) {
  const period = roundMs(a) + clamp(Number(a.pause_ms) || 0, 0, LIMITS.maxPause);
  return goesOnSmoothly(a) ? period : Math.max(period, FLASH_MS);
}

/** Which round it is in at `ms`, and how far into it; null once over or while it rests. @param {Animation} a @param {number} ms @param {boolean} heldOn */
export function roundAt(a, ms, heldOn) {
  const duration = roundMs(a);
  if (!(ms >= 0)) return null;
  if (!heldOn) return ms < duration ? [0, ms] : null;
  const period = periodMs(a);
  const round = Math.floor(ms / period);
  const within = ms - round * period;
  return within < duration ? [round, within] : null;
}

/** Where a track is: its motion's own seconds, how far into a run, and its opacity; null while it shows nothing.
 * @param {Track} track @param {number} duration @param {number} round @param {number} within */
export function trackTime(track, duration, round, within) {
  const start = Number(track.start_ms) || 0;
  const end = track.length_ms == null ? duration : Math.min(start + Number(track.length_ms), duration);
  const len = end - start;
  if (!(len > 0) || within < start || within >= end) return null;
  const at = within - start;
  const m = MOTIONS[track.motion] || MOTIONS.still;
  const runsGiven = f(Number(track.runs ?? 1));
  const runs = Number.isFinite(runsGiven) ? clamp(runsGiven, f(LIMITS.minRuns), LIMITS.maxRuns) : 1;
  const seconds = m.seconds;
  const on = goesOn(track);
  const fastest = track.motion === 'pattern' || track.motion === 'shape'
    ? Math.min(seconds * 1000 / Math.max(shortestRunMs(track, duration), 1), FASTEST)
    : m.flashes != null ? m.flashes * 1000 / FLASH_MS : on ? FASTEST : seconds * 1000 / FLASH_MS;
  let t, u;
  if (on) {
    const speed = Math.min(runs * seconds * 1000 / len, fastest);
    t = (round * len + at) / 1000 * speed;
    u = Math.min(t / seconds, 1);
  } else {
    const run = Math.max(len / runs, seconds * 1000 / fastest);
    u = (at % run) / run;
    t = u * seconds;
  }
  const fade = (/** @type {number} */ ms, /** @type {number} */ left) => (ms > 0 ? Math.min(left / ms, 1) : 1);
  const opacityGiven = f(Number(track.opacity ?? 1));
  const opacity = Number.isFinite(opacityGiven) ? clamp(opacityGiven, 0, 1) : 1;
  const alpha = opacity * f(fade(Number(track.fade_in_ms) || 0, at) * fade(Number(track.fade_out_ms) || 0, len - at));
  return { t: f(t), u: f(u), alpha };
}

/* ─── Lights in the picture ─── */

/**
 * A light's own number, for what looks like chance: the one the service gives light `n`
 * of device `id` (engine/animated.rs), so a preview sparkles where the lights do.
 * @param {string} id @param {number} n
 */
export function lightSeed(id, n) {
  let h = 0x811c9dc5;
  for (const b of new TextEncoder().encode(id)) h = Math.imul(h ^ b, 0x01000193) >>> 0;
  return (h ^ Math.imul(n, 0x9e3779b9)) >>> 0;
}

/** The lights `members` of one device fitted to a picture from 0 to 1, as animation.rs does it.
 * @param {Light[]} lights @param {number[]} members @returns {Cell[]} */
function fitToPicture(lights, members) {
  const axis = (/** @type {'x'|'y'} */ k) => {
    const v = members.map((i) => f(Number(lights[i][k]))).filter(Number.isFinite).sort((a, b) => a - b);
    const lo = v.length ? v[0] : 0, hi = v.length ? v[v.length - 1] : 0;
    const tol = Math.max(f(f(hi - lo) * f(1e-3)), f(1e-6));
    let steps = 0;
    for (let i = 1; i < v.length; i++) if (f(v[i] - v[i - 1]) > tol) steps++;
    return { lo, hi, steps };
  };
  const ax = axis('x'), ay = axis('y');
  const place = (/** @type {number} */ v, /** @type {{ lo: number, hi: number, steps: number }} */ a) => {
    if (a.steps === 0) return null;
    // In 32 bits step by step, as the service fits it: a light may lie just on a border.
    const step = f(f(a.hi - a.lo) / a.steps);
    return clamp(f(f(f(v - a.lo) + f(step / 2)) / f(f(a.hi - a.lo) + step)), 0, 1);
  };
  const near = (/** @type {number} */ v, /** @type {number} */ steps) => { const k = Math.max(f(1 / (steps + 1)), f(0.04)); return v < k || v > f(1 - k); };
  return members.map((i) => {
    const l = lights[i];
    const px = place(f(Number(l.x)), ax), py = place(f(Number(l.y)), ay);
    const cx = px ?? py ?? 0.5, cy = py ?? px ?? 0.5;
    const edge = px == null || py == null || near(cx, ax.steps) || near(cy, ay.steps);
    return { x: cx, y: cy, edge, few: !!l.few, seed: Number(l.seed) >>> 0 };
  });
}

/**
 * Where a device's picture lies over its lights, in the lights' own unit, as the drawing
 * fits it: from half a step before the first light to half a step after the last, each
 * way; null for a way the lights don't spread along (a single row, a single light).
 * @param {{ x: number, y: number }[]} lights @returns {{ x: [number, number] | null, y: [number, number] | null }}
 */
export function pictureBox(lights) {
  const axis = (/** @type {'x'|'y'} */ k) => {
    const v = lights.map((l) => f(Number(l[k]))).filter(Number.isFinite).sort((a, b) => a - b);
    if (!v.length) return null;
    const lo = v[0], hi = v[v.length - 1];
    const tol = Math.max(f(f(hi - lo) * f(1e-3)), f(1e-6));
    let steps = 0;
    for (let i = 1; i < v.length; i++) if (f(v[i] - v[i - 1]) > tol) steps++;
    if (!steps) return null;
    const step = (hi - lo) / steps;
    return /** @type {[number, number]} */ ([lo - step / 2, hi + step / 2]);
  };
  return { x: axis('x'), y: axis('y') };
}

/** @param {AreaPart} part @param {Light} light @param {Cell} at */
function holds(part, light, at) {
  if (Array.isArray(part.keys) && !(light.key && part.keys.includes(light.key))) return false;
  if (Array.isArray(part.kinds) && !(light.kind && part.kinds.includes(light.kind))) return false;
  if (Array.isArray(part.devices) && !part.devices.includes(String(light.device ?? ''))) return false;
  const led = Number(light.led) || 0;
  if (Array.isArray(part.leds) && !part.leds.some(([first, last]) => first <= led && led <= last)) return false;
  if (Array.isArray(part.box)) {
    const [l, t, r, b] = part.box.map((v) => f(Number(v)));
    if (!(l <= at.x && at.x <= r && t <= at.y && at.y <= b)) return false;
  }
  return true;
}

/** @typedef {{ devices: number[][], fitted: Cell[], places: Map<string, [number, Cell][]> }} Placed */
/** @type {WeakMap<Light[], Placed>} */
const placedOf = new WeakMap();

/** Each light fitted to its device, kept for as long as the same array of lights is drawn. @param {Light[]} lights */
function placed(lights) {
  let p = placedOf.get(lights);
  if (p) return p;
  /** @type {Map<string, number[]>} */
  const groups = new Map();
  lights.forEach((l, i) => {
    const id = String(l.device ?? '');
    const g = groups.get(id);
    if (g) g.push(i); else groups.set(id, [i]);
  });
  const devices = [...groups.values()];
  /** @type {Cell[]} */
  const fitted = new Array(lights.length);
  for (const members of devices) fitToPicture(lights, members).forEach((c, j) => { fitted[members[j]] = c; });
  p = { devices, fitted, places: new Map() };
  placedOf.set(lights, p);
  return p;
}

/** The lights in `area` (none: all), each with its place in a picture stretched as `fit` says.
 * @param {Light[]} lights @param {string|undefined} fit @param {AreaPart[]|undefined} area @returns {[number, Cell][]} */
export function placeLights(lights, fit, area) {
  const p = placed(lights);
  const key = `${fit || 'device'}|${area ? JSON.stringify(area) : ''}`;
  const known = p.places.get(key);
  if (known) return known;
  /** @type {[number, Cell][]} */
  const out = [];
  for (const all of p.devices) {
    const members = all.filter((i) => !area || area.some((part) => holds(part, lights[i], p.fitted[i])));
    if (fit === 'area') {
      fitToPicture(lights, members).forEach((c, j) => out.push([members[j], c]));
    } else if (fit === 'canvas') {
      for (const i of members) {
        const l = lights[i];
        out.push([i, { ...p.fitted[i], x: f(Number(l.cx ?? l.x)), y: f(Number(l.cy ?? l.y)), few: false }]);
      }
    } else {
      for (const i of members) out.push([i, p.fitted[i]]);
    }
  }
  out.sort((a, b) => a[0] - b[0]);
  if (p.places.size > 256) p.places.clear();
  p.places.set(key, out);
  return out;
}

/* ─── Drawing ─── */

/** @type {Record<string, (b: number, s: number) => number>} */
const MODES = {
  normal: (b, s) => s,
  add: (b, s) => Math.min(b + s, 1),
  multiply: (b, s) => b * s,
  screen: (b, s) => 1 - (1 - b) * (1 - s),
  lighten: (b, s) => Math.max(b, s),
  darken: (b, s) => Math.min(b, s),
};

/**
 * Draws `animation` at `ms` after it began over `lights`: for each its colour and how much
 * of what lies beneath it covers, `[r, g, b, cover]` with cover from 0 to 1. It plays
 * once, or over and over with its pause when `held`.
 * @param {Animation} animation @param {Light[]} lights @param {number} ms @param {{ held?: boolean }} [opts]
 * @returns {[number, number, number, number][]}
 */
export function drawAnimation(animation, lights, ms, { held: heldOn = false } = {}) {
  const n = lights.length;
  const mixed = new Float32Array(n * 4);
  const tracks = Array.isArray(animation?.tracks) ? animation.tracks.slice(0, LIMITS.maxTracks) : [];
  const at = tracks.length ? roundAt(animation, ms, heldOn) : null;
  if (at) {
    const duration = roundMs(animation);
    for (const track of tracks) {
      const time = trackTime(track, duration, at[0], at[1]);
      if (!time) continue;
      const colors = palette(track), shape = trackShape(track);
      const pen = new Pen(track.motion, colors, shape);
      const mode = MODES[track.blend || 'normal'] || MODES.normal;
      const placedCells = placeLights(lights, track.fit, track.area);
      // A pattern: where it is, once for all its lights, and what the lights of small devices stand for.
      const p = track.motion === 'pattern' && track.pattern && typeof track.pattern === 'object' ? track.pattern : null;
      const fr = p ? readFrames(p) : null;
      const moment = p && fr ? patternMoment(fr, p, f(time.t / pen.seconds), shape) : null;
      const shares = p && fr ? sharesFor(lights, track, fr, shape, placedCells) : null;
      /** @param {number} i @param {Rgb} color @param {number} cover */
      const add = (i, color, cover) => {
        const a = clamp(cover * time.alpha, 0, 1);
        if (!(a > 0)) return;
        const o = i * 4;
        const b = mixed[o + 3];
        for (let ch = 0; ch < 3; ch++) {
          const below = b > 0 ? mixed[o + ch] / b : 0;
          const s = color[ch] / 255;
          const s2 = (1 - b) * s + b * mode(below, s);
          mixed[o + ch] = a * s2 + mixed[o + ch] * (1 - a);
        }
        mixed[o + 3] = a + b * (1 - a);
      };
      // A shape: the lights near it, and its trail from where it was before.
      const figure = track.motion === 'shape' ? readShape(track.shape) : null;
      if (figure) {
        const stage = stageFor(lights, track, placedCells);
        const past = (/** @type {number} */ back) => {
          const then = roundAt(animation, ms - back, heldOn);
          const t = then && trackTime(track, duration, then[0], then[1]);
          return t ? t.t / pen.seconds : null;
        };
        drawShape(stage, figure, colors.list, shape.softness, time.t / pen.seconds, past, placedCells.length,
          (j, color, cover) => add(placedCells[j][0], color, f(cover)));
        continue;
      }
      if (track.motion === 'shape') continue;
      for (let j = 0; j < placedCells.length; j++) {
        const [i, cell] = placedCells[j];
        const from = shares ? shares.of[2 * j] : 0, to = shares ? shares.of[2 * j + 1] : 0;
        const [color, cover] = !(p && fr && moment) ? pen.draw(cell, time.t, time.u)
          : shares && to > from ? patternOver(fr, p, moment, colors.list, shape, shares.points, from, to)
            : patternAt(fr, p, moment, colors.list, shape, cell.x, cell.y);
        add(i, color, cover);
      }
    }
  }
  /** @type {[number, number, number, number][]} */
  const out = new Array(n);
  for (let i = 0; i < n; i++) {
    const o = i * 4, cover = mixed[o + 3];
    out[i] = cover > 0
      ? [byte(clamp(mixed[o] / cover, 0, 1) * 255), byte(clamp(mixed[o + 1] / cover, 0, 1) * 255), byte(clamp(mixed[o + 2] / cover, 0, 1) * 255), Math.min(cover, 1)]
      : [0, 0, 0, 0];
  }
  return out;
}

/** @type {WeakMap<Light[], Map<string, import('./shape-draw.js').Stage>>} */
const stagesKept = new WeakMap();

/** A shape track's lights laid out once for the same lights, fit and area. @param {Light[]} lights @param {Track} track @param {[number, Cell][]} cells */
function stageFor(lights, track, cells) {
  let kept = stagesKept.get(lights);
  if (!kept) { kept = new Map(); stagesKept.set(lights, kept); }
  const key = `${track.fit || 'device'}|${track.area ? JSON.stringify(track.area) : ''}`;
  let stage = kept.get(key);
  if (!stage) {
    stage = stageOf(lights, cells, track.fit);
    if (kept.size > 64) kept.clear();
    kept.set(key, stage);
  }
  return stage;
}

/** @type {WeakMap<Light[], Map<string, ReturnType<typeof sharesOf>>>} */
const sharesKept = new WeakMap();

/**
 * What the lights of devices without keys stand for in a pattern track's picture, worked
 * out once for the same lights, fit, area, size of the frames and of the picture.
 * @param {Light[]} lights @param {Track} track @param {import('./pattern-draw.js').Frames} fr @param {Shape} shape @param {[number, Cell][]} cells
 */
function sharesFor(lights, track, fr, shape, cells) {
  let kept = sharesKept.get(lights);
  if (!kept) { kept = new Map(); sharesKept.set(lights, kept); }
  const key = `${track.fit || 'device'}|${track.area ? JSON.stringify(track.area) : ''}|${fr.w}x${fr.h}|${shape.size}`;
  if (kept.has(key)) return kept.get(key) ?? null;
  const got = sharesOf(fr, shape, cells.map(([i, c]) => ({ device: String(lights[i].device ?? ''), x: c.x, y: c.y, few: c.few })));
  if (kept.size > 64) kept.clear();
  kept.set(key, got);
  return got;
}

/** Whether a motion id is one Candela knows. @param {unknown} id */
export const isMotion = (id) => typeof id === 'string' && Object.hasOwn(MOTIONS, id);
