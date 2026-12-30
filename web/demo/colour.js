// @ts-check
// Colours in linear light, the palettes in OKLab and the noise the effects are made
// of, as the service has them (crates/candela-core/src/color.rs, palette.rs, noise.rs).

import { hexToRgb, normHex, paletteStops } from '../js/lib/color.js';

/** A colour in linear light, 0..1 each. @typedef {[number, number, number]} Rgb */

export const clamp01 = (/** @type {number} */ v) => (v > 0 ? (v < 1 ? v : 1) : 0);
/** `v` modulo 1, never negative. @param {number} v */
export const wrap = (v) => v - Math.floor(v);

/** One sRGB channel (0..1) to linear light. @param {number} c */
export const toLinear = (c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);

const ENCODE = Uint8Array.from({ length: 4097 }, (_, i) => {
  const c = i / 4096;
  return Math.round((c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055) * 255);
});
/** Linear light to an 8-bit sRGB channel. @param {number} c */
export const toByte = (c) => ENCODE[Math.round(clamp01(c) * 4096)];

/** `#rrggbb` in linear light; `other` for anything else. @param {unknown} hex @param {string} [other] @returns {Rgb} */
export const colour = (hex, other = '#000000') => /** @type {Rgb} */ (hexToRgb(normHex(hex) ?? other).map((v) => toLinear(v / 255)));

/** The hue wheel, mixed in sRGB as everybody does. @param {number} hue  In laps. @param {number} s @param {number} v @returns {Rgb} */
export function hsv(hue, s, v) {
  const h = wrap(hue) * 6, c = v * clamp01(s), x = c * (1 - Math.abs((h % 2) - 1)), m = v - c;
  const [r, g, b] = [[c, x, 0], [x, c, 0], [0, c, x], [0, x, c], [x, 0, c], [c, 0, x]][Math.floor(h) % 6];
  return [toLinear(r + m), toLinear(g + m), toLinear(b + m)];
}

/** @param {Rgb} a @param {Rgb} b @param {number} t @returns {Rgb} */
export const mix = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
/** @param {Rgb} c @param {number} k @returns {Rgb} */
export const scale = (c, k) => [c[0] * k, c[1] * k, c[2] * k];

/** Less colourful by `1 - s`, as bright. @param {Rgb} c @param {number} s @returns {Rgb} */
export function saturated(c, s) {
  if (s >= 1) return c;
  const v = Math.max(...c);
  return [v - (v - c[0]) * s, v - (v - c[1]) * s, v - (v - c[2]) * s];
}

/** @param {Rgb} c @returns {[number, number, number]} */
const toLab = ([r, g, b]) => {
  const l = Math.cbrt(0.41222146 * r + 0.53633255 * g + 0.051445995 * b);
  const m = Math.cbrt(0.2119035 * r + 0.6806995 * g + 0.10739696 * b);
  const s = Math.cbrt(0.08830246 * r + 0.28171885 * g + 0.6299787 * b);
  return [0.21045426 * l + 0.7936178 * m - 0.004072047 * s, 1.9779985 * l - 2.4285922 * m + 0.4505937 * s, 0.025904037 * l + 0.78277177 * m - 0.80867577 * s];
};
/** @param {[number, number, number]} lab @returns {Rgb} */
const fromLab = ([L, a, b]) => {
  const l = (L + 0.39633778 * a + 0.21580376 * b) ** 3, m = (L - 0.105561346 * a - 0.06385417 * b) ** 3, s = (L - 0.08948418 * a - 1.2914855 * b) ** 3;
  return [Math.max(0, 4.0767417 * l - 3.3077116 * m + 0.23096994 * s), Math.max(0, -1.268438 * l + 2.6097574 * m - 0.34131938 * s), Math.max(0, -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s)];
};

/** Steps a palette is worked out in: sampling it is then a look-up. */
const STEPS = 512;

/**
 * A palette ready to sample.
 * @typedef {object} Palette
 * @property {(t: number) => Rgb} at  Its colour at 0..1; the ends beyond.
 * @property {boolean} round  Its last colour is its first.
 * @property {number} bands  The colours it steps through, cut into bands.
 */

/** @type {Map<string, Palette>} */
const made = new Map();

/** @param {unknown} spec  A name or a list of `{pos, color}`. @returns {Palette} */
export function palette(spec) {
  const key = JSON.stringify(spec);
  const known = made.get(key);
  if (known) return known;
  const stops = [...(paletteStops(spec) ?? [])].sort((a, b) => a[0] - b[0]);
  if (!stops.length) stops.push([0, '#ffffff']);
  const labs = stops.map((s) => toLab(colour(s[1])));
  const table = Array.from({ length: STEPS + 1 }, (_, i) => {
    const t = i / STEPS, k = stops.findIndex((s) => t <= s[0]);
    if (k <= 0) return colour(stops[k < 0 ? stops.length - 1 : 0][1]);
    return fromLab(mix(labs[k - 1], labs[k], (t - stops[k - 1][0]) / Math.max(1e-6, stops[k][0] - stops[k - 1][0])));
  });
  const round = stops.length > 2 && stops[0][1] === stops[stops.length - 1][1];
  /** @type {Palette} */
  const p = { at: (t) => table[Math.round(clamp01(t) * STEPS)], round, bands: Math.max(2, stops.length - (round ? 1 : 0)) };
  if (made.size > 200) made.clear();
  made.set(key, p);
  return p;
}

const G = [[1, 1, 0], [-1, 1, 0], [1, -1, 0], [-1, -1, 0], [1, 0, 1], [-1, 0, 1], [1, 0, -1], [-1, 0, -1], [0, 1, 1], [0, -1, 1], [0, 1, -1], [0, -1, -1]];

/** A corner of the lattice, mixed up. @param {number} x @param {number} y @param {number} z */
export function hash(x, y, z) {
  let h = Math.imul(x, 0x8da6b343) ^ Math.imul(y, 0xd8163841) ^ Math.imul(z, 0xcb1ab31f);
  h ^= h >>> 13;
  h = Math.imul(h, 0x5bd1e995);
  return (h ^ (h >>> 15)) >>> 0;
}

/** Smooth noise, about -1..1. @param {number} x @param {number} y @param {number} z */
export function noise(x, y, z) {
  const X = Math.floor(x), Y = Math.floor(y), Z = Math.floor(z), fx = x - X, fy = y - Y, fz = z - Z;
  const fade = (/** @type {number} */ t) => t * t * t * (t * (t * 6 - 15) + 10);
  const u = fade(fx), v = fade(fy), w = fade(fz);
  const c = (/** @type {number} */ i, /** @type {number} */ j, /** @type {number} */ k) => {
    const g = G[hash(X + i, Y + j, Z + k) % 12];
    return g[0] * (fx - i) + g[1] * (fy - j) + g[2] * (fz - k);
  };
  const row = (/** @type {number} */ j, /** @type {number} */ k) => { const a = c(0, j, k); return a + (c(1, j, k) - a) * u; };
  const n0 = row(0, 0), n1 = row(1, 0), f0 = row(0, 1), f1 = row(1, 1);
  const near = n0 + (n1 - n0) * v;
  return near + (f0 + (f1 - f0) * v - near) * w;
}

/** Three layers of noise, each finer. @param {number} x @param {number} y @param {number} z */
export const cloud = (x, y, z) => (noise(x, y, z) * 4 + noise(x * 2, y * 2, z * 2) * 2 + noise(x * 4, y * 4, z * 4)) / 7;
