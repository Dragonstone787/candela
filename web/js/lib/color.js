// @ts-check
// Colours and palettes (no DOM; CSS.supports is used where it exists).

import { clamp, isObj, num } from './util.js';

/* ─── Colours and palettes ─── */

export function normHex(s, loose = true) {
  if (typeof s !== 'string') return null;
  let t = s.trim().toLowerCase();
  if (!t.startsWith('#')) t = `#${t}`;
  if (loose && /^#[0-9a-f]{3}$/.test(t)) t = `#${t[1]}${t[1]}${t[2]}${t[2]}${t[3]}${t[3]}`;
  return /^#[0-9a-f]{6}$/.test(t) ? t : null;
}
export function hexToRgb(hex) {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}
export const rgbToHex = (r, g, b) => `#${[r, g, b].map((v) => clamp(Math.round(v), 0, 255).toString(16).padStart(2, '0')).join('')}`;

const evenStops = (colors) => colors.map((c, i) => [i / Math.max(1, colors.length - 1), c]);
/** Client copy of the service's palette presets, for previews only. */
export const PRESET_STOPS = {
  rainbow: evenStops(['#ff0000', '#ffff00', '#00ff00', '#00ffff', '#0000ff', '#ff00ff', '#ff0000']),
  fire: [[0, '#000000'], [0.3, '#5c0000'], [0.55, '#e02800'], [0.8, '#ff9a00'], [1, '#fff3b0']],
  heat: evenStops(['#0033ff', '#00c8ff', '#00ff6a', '#ffe600', '#ff7300', '#ff0000']),
  ocean: evenStops(['#000a3d', '#0040ff', '#00b3ff', '#40ffd9']),
  forest: evenStops(['#002b07', '#0a7a12', '#5bd62a', '#c5ff63']),
  lava: evenStops(['#000000', '#600000', '#ff2a00', '#ff8c00', '#ffd000']),
  sunset: evenStops(['#2b0057', '#b0007a', '#ff3d3d', '#ff9a3c', '#ffd36b']),
  ice: evenStops(['#ffffff', '#a8f0ff', '#2ea8ff', '#0026ff']),
  neon: evenStops(['#00fff0', '#7a00ff', '#ff00c8', '#00fff0']),
  party: evenStops(['#5500ab', '#ff0080', '#ff7000', '#ffd000', '#00c8ff', '#5500ab']),
  toxic: evenStops(['#001a00', '#33ff00', '#d4ff00', '#33ff00', '#001a00']),
  gold: evenStops(['#3d2200', '#b07800', '#ffd700', '#fff6c2', '#b07800']),
  watercolour: evenStops(['#2f6bff', '#8f5bff', '#ff4f9a', '#ffb13b', '#5fe07a', '#1fc8d1', '#2f6bff']),
  pastel: evenStops(['#ff9ec4', '#c7a4ff', '#8ec8ff', '#8ef0d0', '#fff0a0', '#ffb894', '#ff9ec4']),
};
/** Calm palettes first; the loud ones stay available further down. */
const PALETTE_ORDER = ['ocean', 'sunset', 'forest', 'ice', 'pastel', 'warm', 'warm_white', 'rainbow', 'gold', 'heat', 'fire', 'lava', 'neon', 'party', 'toxic', 'watercolour'];
export function orderPalettes(names) {
  const rank = (n) => { const i = PALETTE_ORDER.indexOf(String(n).toLowerCase()); return i < 0 ? 50 : i; };
  return [...names].sort((a, b) => rank(a) - rank(b));
}
const OKLAB = (() => {
  try { return CSS.supports('background-image', 'linear-gradient(to right in oklab, red, blue)'); } catch { return false; }
})();
export function gradientCss(stops, dir = 'to right') {
  if (!stops || !stops.length) return 'linear-gradient(135deg, #3a3d44, #15171a)';
  const sorted = [...stops].sort((a, b) => a[0] - b[0]);
  const parts = sorted.map(([p, c]) => `${c} ${(clamp(num(p), 0, 1) * 100).toFixed(1)}%`);
  if (parts.length === 1) parts.push(parts[0]);
  return `linear-gradient(${dir}${OKLAB ? ' in oklab' : ''}, ${parts.join(', ')})`;
}
export function paletteStops(spec) {
  if (typeof spec === 'string') return PRESET_STOPS[spec.toLowerCase()] || null;
  if (Array.isArray(spec)) return spec.filter(isObj).map((s) => [num(Number(s.pos)), normHex(s.color) || '#000000']);
  return null;
}
/* OKLab, as the engine mixes palettes (crates/candela-core/src/color.rs). */
const toLinear = (/** @type {number} */ v) => { const c = v / 255; return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; };
const toByte = (/** @type {number} */ c) => { const x = clamp(c, 0, 1); return Math.floor((x <= 0.0031308 ? x * 12.92 : 1.055 * x ** (1 / 2.4) - 0.055) * 255 + 0.5); };
/** @param {string} hex @returns {number[]} */
function hexToOklab(hex) {
  const [r, g, b] = hexToRgb(hex).map(toLinear);
  const l = Math.cbrt(0.41222146 * r + 0.53633255 * g + 0.051445995 * b);
  const m = Math.cbrt(0.2119035 * r + 0.6806995 * g + 0.10739696 * b);
  const s = Math.cbrt(0.08830246 * r + 0.28171885 * g + 0.6299787 * b);
  return [0.21045426 * l + 0.7936178 * m - 0.004072047 * s, 1.9779985 * l - 2.4285922 * m + 0.4505937 * s, 0.025904037 * l + 0.78277177 * m - 0.80867577 * s];
}
/** @param {number[]} lab */
function oklabToHex([L, A, B]) {
  const l = (L + 0.39633778 * A + 0.21580376 * B) ** 3, m = (L - 0.105561346 * A - 0.06385417 * B) ** 3, s = (L - 0.08948418 * A - 1.2914855 * B) ** 3;
  const lin = [4.0767417 * l - 3.3077116 * m + 0.23096994 * s, -1.268438 * l + 2.6097574 * m - 0.34131938 * s, -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s];
  return `#${lin.map((c) => toByte(Math.max(0, c)).toString(16).padStart(2, '0')).join('')}`;
}
/** The colour at `pos` of a gradient's stops, mixed in OKLab as the bar and the LEDs show it. */
export function sampleStops(stops, pos) {
  const s = [...stops].sort((a, b) => a[0] - b[0]);
  if (!s.length) return '#ffffff';
  if (pos <= s[0][0]) return s[0][1];
  for (let i = 1; i < s.length; i++) {
    if (pos <= s[i][0]) {
      const [p0, c0] = s[i - 1], [p1, c1] = s[i];
      const t = clamp(p1 - p0 > 1e-6 ? (pos - p0) / (p1 - p0) : (pos - p0) / 1e-6, 0, 1);
      const a = hexToOklab(c0), b = hexToOklab(c1);
      return oklabToHex(a.map((v, k) => v + (b[k] - v) * t));
    }
  }
  return s[s.length - 1][1];
}
/** A small CSS background that hints at an effect's colours. */
export function effectSwatch(effect) {
  if (!isObj(effect)) return gradientCss(null);
  const t = effect.type;
  if (t === 'spectrum_cycle' || (t === 'rainbow_wave' && !paletteStops(effect.palette))) return gradientCss(PRESET_STOPS.rainbow);
  if (effect.palette !== undefined) {
    const p = paletteStops(effect.palette);
    if (p) return gradientCss(p);
  }
  const cols = [];
  for (const [k, v] of Object.entries(effect)) {
    if (k === 'type' || k === 'background') continue;
    if (typeof v === 'string' && normHex(v, false)) cols.push(normHex(v));
    else if (Array.isArray(v) && v.length && v.every((x) => typeof x === 'string' && normHex(x, false))) cols.push(...v.map((x) => normHex(x)));
  }
  if (!cols.length) return t === 'twinkle' ? gradientCss(PRESET_STOPS.party) : gradientCss(null);
  if (cols.length === 1) {
    const bg = normHex(effect.background || '', false);
    return bg && bg !== cols[0] ? gradientCss([[0, cols[0]], [1, bg]]) : cols[0];
  }
  return gradientCss(cols.map((c, i) => [i / (cols.length - 1), c]));
}
export const EDGE_COLORS = ['#e5484d', '#3e9bff', '#30a46c', '#f5a524', '#a970ff', '#12b5b0', '#ff7ab2', '#b0b4ba'];

/* ─── Picking colours: hex with alpha, HSV, contrast (kit/colour.js) ─── */

/** @typedef {{ r: number, g: number, b: number, a: number }} Rgba  0–255 each, alpha 0–1. */

/**
 * A hex colour with or without `#`: #rgb, #rgba, #rrggbb or #rrggbbaa; null if it isn't one.
 * @param {unknown} s
 * @returns {Rgba | null}
 */
export function parseHex(s) {
  if (typeof s !== 'string') return null;
  let t = s.trim().toLowerCase().replace(/^#/, '');
  if (!/^([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/.test(t)) return null;
  if (t.length <= 4) t = [...t].map((c) => c + c).join('');
  const n = (/** @type {number} */ i) => parseInt(t.slice(i, i + 2), 16);
  return { r: n(0), g: n(2), b: n(4), a: t.length === 8 ? n(6) / 255 : 1 };
}

/**
 * #rrggbb, or #rrggbbaa when `alpha` and it isn't opaque.
 * @param {Rgba} c
 * @param {boolean} [alpha]
 */
export function toHex({ r, g, b, a = 1 }, alpha = false) {
  const two = (/** @type {number} */ v) => clamp(Math.round(v), 0, 255).toString(16).padStart(2, '0');
  return `#${two(r)}${two(g)}${two(b)}${alpha && a < 1 ? two(a * 255) : ''}`;
}

/**
 * A colour the browser computed (`rgb(…)`, `rgba(…)`, `color(srgb …)`) or a hex colour, as Rgba; null otherwise.
 * @param {string} s
 * @returns {Rgba | null}
 */
export function parseCssColour(s) {
  const hex = parseHex(s);
  if (hex) return hex;
  const t = String(s).trim();
  let m = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)(?:\s*[,/]\s*([\d.]+%?))?\s*\)$/i.exec(t);
  if (m) {
    const a = m[4] === undefined ? 1 : m[4].endsWith('%') ? parseFloat(m[4]) / 100 : parseFloat(m[4]);
    return { r: Number(m[1]), g: Number(m[2]), b: Number(m[3]), a };
  }
  m = /^color\(srgb\s+([\d.e-]+)\s+([\d.e-]+)\s+([\d.e-]+)(?:\s*\/\s*([\d.]+%?))?\s*\)$/i.exec(t);
  if (m) {
    const a = m[4] === undefined ? 1 : m[4].endsWith('%') ? parseFloat(m[4]) / 100 : parseFloat(m[4]);
    return { r: Number(m[1]) * 255, g: Number(m[2]) * 255, b: Number(m[3]) * 255, a };
  }
  return null;
}

/**
 * Hue (0–360), saturation and value (0–1) of a colour.
 * @param {Rgba} c
 * @returns {{ h: number, s: number, v: number }}
 */
export function rgbToHsv({ r, g, b }) {
  const [R, G, B] = [r / 255, g / 255, b / 255];
  const max = Math.max(R, G, B), min = Math.min(R, G, B), d = max - min;
  let h = 0;
  if (d) {
    if (max === R) h = ((G - B) / d) % 6;
    else if (max === G) h = (B - R) / d + 2;
    else h = (R - G) / d + 4;
    h = (h * 60 + 360) % 360;
  }
  return { h, s: max ? d / max : 0, v: max };
}

/**
 * @param {{ h: number, s: number, v: number }} hsv
 * @param {number} [a]
 * @returns {Rgba}
 */
export function hsvToRgb({ h, s, v }, a = 1) {
  const f = (/** @type {number} */ n) => {
    const k = (n + h / 60) % 6;
    return (v - v * s * Math.max(0, Math.min(k, 4 - k, 1))) * 255;
  };
  return { r: f(5), g: f(3), b: f(1), a };
}

/** The colour seen when `top` (perhaps see-through) lies over `under`. @param {Rgba} top @param {Rgba} under @returns {Rgba} */
export function over(top, under) {
  const a = top.a ?? 1;
  return { r: top.r * a + under.r * (1 - a), g: top.g * a + under.g * (1 - a), b: top.b * a + under.b * (1 - a), a: 1 };
}

/** Relative luminance (WCAG 2). @param {Rgba} c */
export function luminance({ r, g, b }) {
  const lin = (/** @type {number} */ v) => {
    const x = v / 255;
    return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

/**
 * The contrast ratio (WCAG 2, 1 to 21) of `fg` on `bg`; a see-through `fg` is
 * taken as it shows over `bg`.
 * @param {Rgba} fg
 * @param {Rgba} bg
 */
export function contrastRatio(fg, bg) {
  const a = luminance(over(fg, bg)), b = luminance(bg);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}
