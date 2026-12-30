// @ts-check
// Dashboard windows (no DOM): the address of the page that shows one, how often
// it fetches the picture, and the sizes offered for a new window.

import { clamp, num } from './util.js';
import { messages } from './i18n.js';

const tr = messages('screens.sizes', {
  bar88: '8.8″ bar display',
  bar123: '12.3″ bar display',
  bar145: '14.5″ bar display',
  bar88tall: '8.8″ bar display, standing',
  small5: '5″ display',
  small7: '7″ display',
  small10: '10.1″ display',
  fullHd: 'Full HD monitor',
});

/**
 * The address of a dashboard window's page.
 * @param {string} id
 */
export const screenHref = (id) => `#/screen/${encodeURIComponent(id)}`;

/**
 * The screen a dashboard window's page shows, or `null` for any other address.
 * @param {string} hash  `location.hash`
 * @returns {string | null}
 */
export function screenRoute(hash) {
  const m = /^#\/screen\/([^/?#]+)\/?$/.exec(hash);
  if (!m) return null;
  try { return decodeURIComponent(m[1]); } catch { return null; }
}

/**
 * Pictures fetched per second, at least and at most. The service keeps drawing a
 * window that asks at least every 4 seconds.
 */
export const MIN_RATE = 2;
export const MAX_RATE = 30;

/**
 * Milliseconds between two fetches of the picture, at the screen's frame rate.
 * @param {unknown} fps
 */
export const fetchEvery = (fps) => Math.round(1000 / clamp(num(fps, 10), MIN_RATE, MAX_RATE));

/** Sizes offered for a new window: common small displays, then monitors. */
export const SIZE_PRESETS = [
  { width: 1920, height: 480, get label() { return tr('bar88'); } },
  { width: 1920, height: 720, get label() { return tr('bar123'); } },
  { width: 2560, height: 720, get label() { return tr('bar145'); } },
  { width: 480, height: 1920, get label() { return tr('bar88tall'); } },
  { width: 800, height: 480, get label() { return tr('small5'); } },
  { width: 1024, height: 600, get label() { return tr('small7'); } },
  { width: 1280, height: 800, get label() { return tr('small10'); } },
  { width: 1920, height: 1080, get label() { return tr('fullHd'); } },
];

/**
 * The picture for a monitor of `width` × `height` pixels: that size when the
 * service allows it, otherwise the largest of the same shape (the window
 * stretches it). The Candela app does the same (`model.rs`).
 * @param {number} width
 * @param {number} height
 * @param {{ max_pixels?: number, max_side?: number, min_side?: number }} [limits]
 * @returns {{ width: number, height: number }}
 */
export function fitSize(width, height, { max_pixels = 2560 * 1600, max_side = 7680, min_side = 64 } = {}) {
  let w = Math.max(1, Math.round(num(width, 1)));
  let h = Math.max(1, Math.round(num(height, 1)));
  const k = Math.min(1, Math.sqrt(max_pixels / (w * h)), max_side / Math.max(w, h));
  if (k < 1) {
    w = Math.floor(w * k);
    h = Math.floor(h * k);
  }
  return { width: clamp(w, min_side, max_side), height: clamp(h, min_side, max_side) };
}

/**
 * A size as text: "1920 × 480".
 * @param {number} width
 * @param {number} height
 */
export const sizeText = (width, height) => `${width} × ${height}`;
