// @ts-check
// Animations as the editor changes them (contract section 1): limits, a new track,
// moving and stretching a track on the timeline with snapping, the fields left out
// when they have their default, and `animationOf`, which turns any reaction into an
// animation that looks the same. No DOM.

import { clamp, clone, isObj, num } from './util.js';
import { MOTIONS, periodMs } from './animation.js';
import { startPattern } from './pattern.js';
import { startShape } from './shape-frames.js';

export const LIMITS = Object.freeze({
  duration: [100, 20000], pause: [0, 10000], tracks: 8, colors: 8, runs: [0.1, 50], size: [0.02, 2], softness: [0, 1],
});

/** The fields a track can use besides motion, colours and area, and their defaults. */
const DEFAULTS = Object.freeze({
  fit: 'device', start_ms: 0, runs: 1, fade_in_ms: 0, fade_out_ms: 0, angle: 0, opacity: 1, blend: 'normal',
});

/**
 * A motion as `GET /api/effects` lists it; `defaults`, the colours it comes in, when known.
 * @typedef {{ id: string, group: string, uses: string[], colors: number, size: number, softness: number, seconds: number, goes_on: boolean,
 *   defaults?: string[] }} Motion
 */

/** The motions the drawing knows (js/lib/animation.js), as the service lists them. @type {Motion[]} */
export const KNOWN_MOTIONS = Object.entries(MOTIONS).map(([id, m]) => ({
  id, group: m.group, uses: m.uses, colors: m.colors.length, size: m.size, softness: m.softness, seconds: m.seconds, goes_on: m.goesOn, defaults: m.colors,
}));

/** The motions the service tells of, else those the drawing knows. @param {any} catalogue  `GET /api/effects`. @returns {Motion[]} */
export function motionsOf(catalogue) {
  const list = Array.isArray(catalogue?.motions) ? catalogue.motions.filter((m) => isObj(m) && typeof m.id === 'string') : [];
  return list.length ? list.map((m) => ({ ...m, defaults: m.defaults ?? MOTIONS[m.id]?.colors })) : KNOWN_MOTIONS;
}

/** One round and the rest after it, as the drawing repeats it. @param {any} a */
export const roundOf = (a) => periodMs({ duration_ms: 1200, ...a, tracks: Array.isArray(a?.tracks) ? a.tracks : [] });

/** A motion by id, or a plain one. @param {Motion[]} motions @param {string} id @returns {Motion} */
export function motionOf(motions, id) {
  return motions.find((m) => m.id === id) ?? { id, group: 'other', uses: [], colors: 1, size: 0.3, softness: 0.5, seconds: 1, goes_on: false };
}

/** Colours to start a motion with. */
const START_COLOURS = ['#ff4614', '#ffae00', '#2b7bff', '#1fd18a', '#ffffff', '#a040ff', '#ff2a6d', '#00c8ff'];

/** A new track of a motion, as long as the round. @param {Motion} m @param {string[]} [colours] */
export function newTrack(m, colours) {
  const n = Math.max(1, m.colors || 1);
  return { motion: m.id, colors: (colours?.length ? colours : m.defaults?.length ? m.defaults : START_COLOURS).slice(0, n),
    ...(m.id === 'pattern' ? { pattern: startPattern() } : {}), ...(m.id === 'shape' ? { shape: startShape() } : {}) };
}

/** A new animation: one track of the first motion that goes on, or of `motion`. @param {Motion[]} motions @param {string} [motion] */
export function newAnimation(motions, motion = 'still') {
  return { duration_ms: 1200, tracks: [newTrack(motionOf(motions, motion))] };
}

/** When a track starts and ends within a round, in ms. @param {any} t @param {number} duration */
export function spanOf(t, duration) {
  const start = clamp(num(t?.start_ms, 0), 0, duration);
  const length = clamp(num(t?.length_ms, duration - start), 0, duration - start);
  return [start, start + length];
}

/** The track with `[start, end]` written in, leaving `length_ms` out when it reaches the end. @param {any} t @param {number} start @param {number} end @param {number} duration */
export function withSpan(t, start, end, duration) {
  const s = Math.round(clamp(start, 0, duration - 10));
  const e = Math.round(clamp(end, s + 10, duration));
  const next = { ...t };
  if (s > 0) next.start_ms = s; else delete next.start_ms;
  if (e < duration) next.length_ms = e - s; else delete next.length_ms;
  return next;
}

/**
 * The time nearest `ms` among `targets` (other bars' ends) within `reach`, else on
 * the grid of `grid` ms when within `reach`, else `ms` itself.
 * @param {number} ms @param {number[]} targets @param {number} grid @param {number} reach
 */
export function snap(ms, targets, grid, reach) {
  let best = ms, bd = reach;
  for (const t of targets) { const d = Math.abs(t - ms); if (d <= bd) { bd = d; best = t; } }
  if (best !== ms) return best;
  if (grid > 0) { const g = Math.round(ms / grid) * grid; if (Math.abs(g - ms) <= reach) return g; }
  return ms;
}

/** The ends of every bar but one, to snap to. @param {any} a @param {number} skip */
export function barEnds(a, skip) {
  const d = durationOf(a);
  return (a?.tracks ?? []).flatMap((/** @type {any} */ t, /** @type {number} */ i) => (i === skip ? [] : spanOf(t, d))).concat([0, d]);
}

/** A nice step for the ruler and the grid of a round of `ms`. @param {number} ms */
export function gridOf(ms) {
  const steps = [10, 20, 50, 100, 200, 250, 500, 1000, 2000, 5000];
  return steps.find((s) => ms / s <= 12) ?? 5000;
}

/** The round's length. @param {any} a */
export const durationOf = (a) => clamp(num(a?.duration_ms, 1200), LIMITS.duration[0], LIMITS.duration[1]);

/**
 * The animation with a new round length: bars that reached the end still do, the
 * others are cut to it.
 * @param {any} a @param {number} ms
 */
export function withDuration(a, ms) {
  const was = durationOf(a), d = clamp(Math.round(ms), LIMITS.duration[0], LIMITS.duration[1]);
  return {
    ...a, duration_ms: d,
    tracks: (a.tracks ?? []).map((/** @type {any} */ t) => {
      const [s, e] = spanOf(t, was);
      return withSpan(t, Math.min(s, d - 10), e >= was ? d : Math.min(e, d), d);
    }),
  };
}

/** The tracks moved: `from` goes to `to`. @param {any} a @param {number} from @param {number} to */
export function moveTrack(a, from, to) {
  const tracks = [...(a.tracks ?? [])];
  const [t] = tracks.splice(from, 1);
  tracks.splice(clamp(to, 0, tracks.length), 0, t);
  return { ...a, tracks };
}

/** A copy of track `i` right above it (when there is room). @param {any} a @param {number} i */
export function duplicateTrack(a, i) {
  if ((a.tracks ?? []).length >= LIMITS.tracks) return a;
  const tracks = [...a.tracks];
  tracks.splice(i + 1, 0, clone(tracks[i]));
  return { ...a, tracks };
}

/** Without track `i`; the last one stays. @param {any} a @param {number} i */
export function removeTrack(a, i) {
  if ((a.tracks ?? []).length <= 1) return a;
  return { ...a, tracks: a.tracks.filter((/** @type {any} */ _, /** @type {number} */ k) => k !== i) };
}

/** Track `i` changed by `fields` (null: back to the default). @param {any} a @param {number} i @param {Record<string, any>} fields */
export function setTrack(a, i, fields) {
  return {
    ...a,
    tracks: a.tracks.map((/** @type {any} */ t, /** @type {number} */ k) => {
      if (k !== i) return t;
      const next = { ...t };
      for (const [key, v] of Object.entries(fields)) { if (v === null || v === undefined) delete next[key]; else next[key] = v; }
      return next;
    }),
  };
}

/** The track with another motion: its colours kept as far as they go, fields the new one doesn't use left out. @param {any} t @param {Motion} m */
export function withMotion(t, m) {
  const keep = new Set(['motion', 'colors', 'area', 'fit', 'start_ms', 'length_ms', 'runs', 'fade_in_ms', 'fade_out_ms', 'opacity', 'blend', ...m.uses]);
  const next = Object.fromEntries(Object.entries(t).filter(([k]) => keep.has(k)));
  next.motion = m.id;
  const n = Math.max(1, m.colors || 1);
  const colors = Array.isArray(t.colors) ? t.colors : [];
  next.colors = colors.length >= n ? colors.slice(0, Math.max(n, Math.min(colors.length, LIMITS.colors))) : [...colors, ...START_COLOURS.filter((c) => !colors.includes(c))].slice(0, n);
  // A pattern has its frames from the start: a heart the user draws over, as large as the
  // device. What another motion's size, edge, way and middle meant doesn't carry over.
  if (m.id === 'pattern' && t.motion !== 'pattern') for (const k of ['size', 'softness', 'angle', 'origin']) delete next[k];
  if (m.id === 'pattern' && !isObj(next.pattern)) next.pattern = startPattern();
  // A shape starts as a circle of one key that grows as it crosses; what the size meant doesn't carry over.
  if (m.id === 'shape' && t.motion !== 'shape') for (const k of ['size', 'angle', 'origin']) delete next[k];
  if (m.id === 'shape' && !isObj(next.shape)) next.shape = startShape();
  return next;
}

/**
 * The animation as it is kept: fields with their default left out, the times
 * whole numbers, the limits kept.
 * @param {any} a @param {Motion[]} [motions]
 */
export function cleanAnimation(a, motions = KNOWN_MOTIONS) {
  const d = durationOf(a);
  const out = /** @type {any} */ ({ duration_ms: d });
  const pause = clamp(Math.round(num(a?.pause_ms, 0)), LIMITS.pause[0], LIMITS.pause[1]);
  if (pause) out.pause_ms = pause;
  out.tracks = (Array.isArray(a?.tracks) ? a.tracks : []).slice(0, LIMITS.tracks).filter(isObj).map((t) => {
    const m = motionOf(motions, t.motion);
    const next = /** @type {any} */ ({ motion: t.motion });
    if (Array.isArray(t.colors) && t.colors.length) next.colors = t.colors.slice(0, LIMITS.colors);
    if (Array.isArray(t.area) && t.area.length && !t.area.some((p) => isObj(p) && !Object.keys(p).length)) next.area = t.area;
    for (const [k, v] of Object.entries(t)) {
      if (['motion', 'colors', 'area', 'hidden'].includes(k) || v === undefined || v === null) continue;
      if (k in DEFAULTS && /** @type {any} */ (DEFAULTS)[k] === v) continue;
      if (k === 'size' && Math.abs(num(v) - m.size) < 1e-6) continue;
      if (k === 'softness' && Math.abs(num(v) - m.softness) < 1e-6) continue;
      if (k === 'origin' && Array.isArray(v) && v[0] === 0.5 && v[1] === 0.5) continue;
      next[k] = v;
    }
    return next;
  });
  if (!out.tracks.length) out.tracks = [{ motion: 'still' }];
  return out;
}

/** The colours an animation shows, for a small strip in a list: the tracks' first ones, at most four. @param {any} a */
export function stripOf(a) {
  const tracks = Array.isArray(a?.tracks) ? a.tracks : [];
  return [...new Set(tracks.flatMap((/** @type {any} */ t) => (Array.isArray(t.colors) ? t.colors.slice(0, 2) : [])))].slice(0, 4);
}

/** How long reactions of each kind play when they don't say, in ms (as the service has them). */
const LENGTHS = { flash: 450, ripple: 900, strobe: 600, sweep: 700, solid: 1000 };

/**
 * A reaction's look as an animation that looks the same: the six kinds of
 * reaction turned into tracks, an animation reaction as it is.
 * @param {any} r  A reaction rule, or its `effect`.
 * @returns {{ duration_ms: number, pause_ms?: number, tracks: any[] }}
 */
export function animationOf(r) {
  const e = isObj(r?.effect) ? r.effect : isObj(r) ? r : {};
  const color = typeof e.color === 'string' ? e.color : '#ffffff';
  const len = (/** @type {number} */ other) => clamp(Math.round(num(e.duration_ms, other)), LIMITS.duration[0], LIMITS.duration[1]);
  switch (e.type) {
    case 'animation':
      return { duration_ms: len(1200), ...(num(e.pause_ms, 0) ? { pause_ms: num(e.pause_ms, 0) } : {}), tracks: Array.isArray(e.tracks) && e.tracks.length ? clone(e.tracks) : [{ motion: 'still', colors: [color] }] };
    case 'ripple': {
      const origin = Array.isArray(e.origin) ? e.origin : [0.5, 0.5];
      return { duration_ms: len(LENGTHS.ripple), tracks: [{ motion: 'ring', colors: [color], size: clamp(num(e.width, 0.12) * 2, 0.02, 2), ...(origin[0] !== 0.5 || origin[1] !== 0.5 ? { origin } : {}) }] };
    }
    case 'pulse': {
      const period = Math.max(100, num(e.period_ms, 300)), count = Math.max(1, Math.round(num(e.count, 3)));
      return { duration_ms: clamp(period * count, 100, 20000), tracks: [{ motion: 'breathe', colors: [color], ...(count !== 1 ? { runs: count } : {}) }] };
    }
    case 'strobe': {
      const d = len(LENGTHS.strobe), runs = Math.max(0.1, Math.min(50, Math.round(num(e.hz, 3) * (d / 1000) * 10) / 10));
      return { duration_ms: d, tracks: [{ motion: 'blink', colors: [color], ...(runs !== 1 ? { runs } : {}) }] };
    }
    case 'sweep': {
      const angle = num(e.angle, 0);
      return { duration_ms: len(LENGTHS.sweep), tracks: [{ motion: 'chase', colors: [color], size: clamp(num(e.width, 0.2), 0.02, 2), ...(angle ? { angle } : {}) }] };
    }
    case 'solid': {
      const fade = Math.max(0, Math.round(num(e.fade_ms, 150)));
      return { duration_ms: len(LENGTHS.solid), tracks: [{ motion: 'still', colors: [color], ...(fade ? { fade_in_ms: fade, fade_out_ms: fade } : {}) }] };
    }
    default:
      return { duration_ms: len(LENGTHS.flash), tracks: [{ motion: 'flash', colors: [color] }] };
  }
}

/** A reaction's effect with an animation in it. @param {any} animation */
export const animationEffect = (animation) => ({ type: 'animation', ...animation });

/** The animation of an effect, if it is one. @param {any} e */
export const isAnimation = (e) => isObj(e) && e.type === 'animation' && Array.isArray(e.tracks);

/** Seconds as the timeline says them ("1.2 s"). @param {number} ms */
export const secondsText = (ms) => `${(Math.round(ms / 10) / 100).toFixed(ms % 1000 === 0 ? 1 : 2).replace(/0$/, '')}`;
