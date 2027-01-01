// @ts-check
// Where a shape track lies on one of the user's devices, for the shape editor: the track's
// lights as the drawing lays them (placeLights, stageOf), how long a key is there, where a
// place of the picture is on the device in its millimetres and back, the rows of its keys
// to snap to, a key's standard place in the picture, and which lights a shape lights. Worked
// out once for the same devices, fit, area and device.

import { MOTIONS, placeLights } from '../../lib/animation.js';
import { KEYS_HIGH, drawShape, poseAt, readShape, stageOf } from '../../lib/shape-draw.js';
import { isLetter, keyMiddle, keyPlace } from '../../lib/shape-forms.js';
import { cellsOf } from '../../lib/anim-cells.js';
import { framesOf, keyRows, lineThrough, snapMiddle } from '../../lib/shape-frames.js';
import { rgbOf } from './draw.js';

/** @typedef {import('../../lib/anim-cells.js').Piece} Piece */
/** @typedef {import('../../lib/shape-draw.js').Stage} Stage */
/** @typedef {[number, number, number, number]} Rect */

/**
 * @typedef {{
 *   piece: Piece, start: number, cells: any[], placed: [number, any][], stage: Stage,
 *   keyIs: [number, number], mine: [number, number][], rects: (Rect | null)[], rows: ReturnType<typeof keyRows>,
 *   toMm: (x: number, y: number) => [number, number], toKeys: (mx: number, my: number) => [number, number],
 *   toPicture: ((s: [number, number]) => [number, number]) | null, mmPerKey: number,
 * }} Place
 */

/** @type {WeakMap<Piece[], Map<string, Place | null>>} */
const kept = new WeakMap();

/** The device a shape is placed on: the one asked for, else the first keyboard the track shows on, else the first it shows on.
 * @param {Piece[]} all @param {any} track @param {string} [id] */
export function pieceFor(all, track, id) {
  const { cells, starts } = cellsOf(all);
  const shows = new Set(placeLights(cells, track?.fit, track?.area).map(([i]) => i));
  const lit = all.filter((p, n) => p.cells.some((_, i) => shows.has(starts[n] + i)));
  return lit.find((p) => p.id === id) ?? lit.find((p) => p.kind === 'keyboard') ?? lit[0] ?? all[0] ?? null;
}

/**
 * A straight line through pairs, or one with the slope of `other` through their middle
 * when they don't spread (a row of lights has no height).
 * @param {[number, number][]} pairs @param {number} other @returns {[number, number]}
 */
function axis(pairs, other) {
  const line = lineThrough(pairs);
  if (line && Math.abs(line[1]) > 1e-9) return line;
  const mp = pairs.length ? pairs.reduce((a, [, p]) => a + p, 0) / pairs.length : 0;
  const ms = pairs.length ? pairs.reduce((a, [s]) => a + s, 0) / pairs.length : 0.5;
  return [mp - other * ms, other];
}

/**
 * Where a track with its fit and area lies on device `pieceId` of `all`; null when it
 * doesn't show there.
 * @param {Piece[]} all @param {any} track @param {string} pieceId @returns {Place | null}
 */
export function placeOn(all, track, pieceId) {
  let byKey = kept.get(all);
  if (!byKey) { byKey = new Map(); kept.set(all, byKey); }
  const key = `${track?.fit || 'device'}|${track?.area ? JSON.stringify(track.area) : ''}|${pieceId}`;
  if (byKey.has(key)) return /** @type {Place | null} */ (byKey.get(key));
  const got = work(all, track, pieceId);
  if (byKey.size > 64) byKey.clear();
  byKey.set(key, got);
  return got;
}

/** @param {Piece[]} all @param {any} track @param {string} pieceId @returns {Place | null} */
function work(all, track, pieceId) {
  const n = all.findIndex((p) => p.id === pieceId);
  if (n < 0) return null;
  const piece = all[n];
  const { cells, starts } = cellsOf(all);
  const start = starts[n];
  const placed = placeLights(cells, track?.fit, track?.area);
  /** @type {[number, number][]} */
  const mine = [];
  placed.forEach(([i], j) => { if (i >= start && i < start + piece.cells.length) mine.push([j, i - start]); });
  if (!mine.length) return null;
  const stage = stageOf(cells, placed, track?.fit);
  const ofMine = new Set(mine.map(([j]) => j));
  const group = stage.groups.find((g) => g.feet.some((f) => ofMine.has(f.j))) ?? stage.groups[0];
  const keyIs = /** @type {[number, number]} */ (group ? group.k : [1 / KEYS_HIGH, 1 / KEYS_HIGH]);
  // The picture in the device's millimetres, each way a straight line through its lights.
  const px = mine.map(([j, i]) => /** @type {[number, number]} */ ([placed[j][1].x, piece.lights[i].x]));
  const py = mine.map(([j, i]) => /** @type {[number, number]} */ ([placed[j][1].y, piece.lights[i].y]));
  const ly = lineThrough(py);
  const fx = axis(px, ly ? ly[1] * keyIs[1] / keyIs[0] : 19.05 / keyIs[0]);
  const fy = axis(py, fx[1] * keyIs[0] / keyIs[1]);
  const toMm = (/** @type {number} */ x, /** @type {number} */ y) => /** @type {[number, number]} */ ([fx[0] + fx[1] * x * keyIs[0], fy[0] + fy[1] * y * keyIs[1]]);
  const toKeys = (/** @type {number} */ mx, /** @type {number} */ my) => /** @type {[number, number]} */ ([(mx - fx[0]) / fx[1] / keyIs[0], (my - fy[0]) / fy[1] / keyIs[1]]);
  // Each of the device's lights as the drawing counts it, in keys; keys alone to snap to.
  const feet = new Map(group ? group.feet.map((f) => [f.j, f]) : []);
  /** @type {(Rect | null)[]} */
  const rects = new Array(piece.lights.length).fill(null);
  /** @type {Rect[]} */
  const keyed = [];
  for (const [j, i] of mine) {
    const f = feet.get(j);
    if (!f?.rects) continue;
    rects[i] = /** @type {Rect} */ (f.bounds.slice(0, 4));
    if (piece.lights[i].key && f.rects.length) keyed.push(/** @type {Rect} */ (f.rects[0].slice(0, 4)));
  }
  // A key's standard place in the picture: from the keys the device has, letters first.
  /** @type {[number[], any][]} */
  const std = [];
  /** @type {[number[], any][]} */
  const letters = [];
  for (const [j, i] of mine) {
    const code = piece.lights[i].key;
    const mid = code ? keyMiddle(code) : null;
    if (!mid) continue;
    std.push([mid, placed[j][1]]);
    if (isLetter(/** @type {string} */ (code))) letters.push([mid, placed[j][1]]);
  }
  const from = letters.length >= 4 ? letters : std;
  const sx = lineThrough(from.map(([s, c]) => /** @type {[number, number]} */ ([s[0], c.x])));
  const sy = lineThrough(from.map(([s, c]) => /** @type {[number, number]} */ ([s[1], c.y])));
  /** @type {((s: [number, number]) => [number, number]) | null} */
  const toPicture = sx && sy ? (s) => [sx[0] + sx[1] * s[0], sy[0] + sy[1] * s[1]] : null;
  return {
    piece, start, cells, placed, stage, keyIs, mine, rects, rows: keyRows(keyed), toMm, toKeys, toPicture,
    mmPerKey: Math.abs(fx[1] * keyIs[0]),
  };
}

/** A track's colours as numbers, as many as the motion has at least. @param {any} track @returns {[number, number, number][]} */
export function coloursOf(track) {
  const own = MOTIONS.shape.colors;
  const given = Array.isArray(track?.colors) && track.colors.length ? track.colors.slice(0, 8) : own;
  const n = Math.min(Math.max(given.length, own.length), 8);
  return Array.from({ length: n }, (_, i) => rgbOf(String(given[Math.min(i, given.length - 1)])));
}

/** @type {WeakMap<object, any>} */
const figures = new WeakMap();

/** A shape read once for the same object, its end made one that a moment of a run can be shown in. @param {any} shape */
export function figureOf(shape) {
  let fig = figures.get(shape);
  if (!fig) { fig = readShape({ ...shape, end: shape?.end === 'round' ? 'round' : 'again' }); figures.set(shape, fig); }
  return fig;
}

/**
 * What the device's lights show of a shape at moment `k` of a run (no trail: the shape
 * itself): for each light `[r, g, b, cover]`.
 * @param {Place} place @param {any} track @param {any} shape @param {number} k
 * @returns {[number, number, number, number][]}
 */
export function litOn(place, track, shape, k) {
  const out = place.piece.lights.map(() => /** @type {[number, number, number, number]} */ ([0, 0, 0, 0]));
  const fig = figureOf(shape);
  if (!fig) return out;
  const index = new Map(place.mine);
  const softness = Number.isFinite(track?.softness) ? track.softness : MOTIONS.shape.softness;
  drawShape(place.stage, fig, coloursOf(track), softness, k >= 1 ? 1 - 1e-12 : k, () => null, place.placed.length, (j, color, cover) => {
    const i = index.get(j);
    if (i !== undefined) out[i] = [color[0], color[1], color[2], cover];
  });
  return out;
}

/** The shape with its keyframes on whole keys of the device, as they snap when they are dragged. @param {Place} place @param {any} shape */
export function onKeys(place, shape) {
  const [kx, ky] = place.keyIs, round = (/** @type {number} */ v) => Math.round(v * 1e5) / 1e5;
  return { ...shape, keyframes: framesOf(shape).map((f) => {
    const [x, y] = snapMiddle([f.x / kx, f.y / ky], f.w, f.h, f.turn ?? 0, place.rows);
    return { ...f, x: round(x * kx), y: round(y * ky) };
  }) };
}

/** The pose of a shape at moment `k` of a run. @param {any} shape @param {number} k @param {any} track */
export function poseOn(shape, k, track) {
  const fig = figureOf(shape);
  return fig ? { fig, pose: poseAt(fig, k >= 1 ? 1 - 1e-12 : k, coloursOf(track)) } : null;
}

/** The light of the device whose key or place the middle `m` (in keys) lies on, else the nearest within a key; -1 further off.
 * @param {Place} place @param {[number, number]} m */
export function lightUnder(place, m) {
  let best = -1, bd = 1;
  place.rects.forEach((r, i) => {
    if (!r) return;
    const dx = Math.max(r[0] - m[0], 0, m[0] - r[2]), dy = Math.max(r[1] - m[1], 0, m[1] - r[3]);
    const d = Math.hypot(dx, dy);
    if (d < bd) { bd = d; best = i; }
  });
  return best;
}

/** The keyframe copied last, to put in at another moment. @type {any} */
let copied = null;
/** Keeps a keyframe to put in again. @param {any} frame */
export const copyFrame = (frame) => { copied = frame ? { ...frame } : null; };
/** The keyframe copied last, or null. */
export const copiedFrame = () => copied;

/** Whether a key has a standard place, so that it can be part of the form keys. @param {string | null | undefined} code */
export const hasPlace = (code) => !!code && !!keyPlace(code, false);
