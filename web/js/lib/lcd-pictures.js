// @ts-check
// Pictures on LCD dashboards (no DOM): where a picture element sits, what a kept
// picture is, and how an upload is sent. The API is "Pictures for dashboards" in
// docs/develop/api/lcd-layouts.md.

import { isObj } from './util.js';
import { fmtFixed } from './format.js';
import { messages } from './i18n.js';

const tr = messages('screens.picture-lib', {
  'place.full': 'Whole screen',
  'place.middle': 'Middle',
  'place.top': 'Top half',
  'place.bottom': 'Bottom half',
  'place.left': 'Left half',
  'place.right': 'Right half',
  bytes: '{n} bytes',
  kb: '{n} KB',
  mb: '{n} MB',
  picture: 'Picture',
});

/** The picture name that stands for the cover of the song playing. */
export const ALBUM_ART = 'media.art';

/** Pictures the service reads as they are; others are turned into PNG first. */
const KEPT_TYPES = ['image/png', 'image/jpeg', 'image/gif'];
const KEPT_EXT = /\.(png|jpe?g|gif)$/i;
const PICTURE_EXT = /\.(png|jpe?g|jfif|gif|webp|avif|bmp|ico|svg|tiff?|heic|heif)$/i;

/**
 * Where a picture element can sit: `rect` is `[x, y, width, height]` in fractions
 * of the screen's width and height.
 * @type {{ id: string, label: string, rect: number[] }[]}
 */
export const PLACES = [
  { id: 'whole', get label() { return tr('place.full'); }, rect: [0, 0, 1, 1] },
  { id: 'middle', get label() { return tr('place.middle'); }, rect: [0.25, 0.25, 0.5, 0.5] },
  { id: 'top', get label() { return tr('place.top'); }, rect: [0, 0, 1, 0.5] },
  { id: 'bottom', get label() { return tr('place.bottom'); }, rect: [0, 0.5, 1, 0.5] },
  { id: 'left', get label() { return tr('place.left'); }, rect: [0, 0, 0.5, 1] },
  { id: 'right', get label() { return tr('place.right'); }, rect: [0.5, 0, 0.5, 1] },
];

/** The place a rect matches, or 'custom' (set in the layout's JSON). */
export function placeOf(rect) {
  if (!Array.isArray(rect) || rect.length !== 4) return 'custom';
  const p = PLACES.find((x) => x.rect.every((v, i) => Math.abs(v - Number(rect[i])) < 0.002));
  return p ? p.id : 'custom';
}

/** Whether a background or element shows a picture. */
export const isPicture = (v) => isObj(v) && v.type === 'image' && typeof v.image === 'string';

/** The pictures a layout draws, background first, each once. */
export function picturesOf(layout) {
  const out = [];
  if (!isObj(layout)) return out;
  if (isPicture(layout.background)) out.push(layout.background.image);
  for (const e of Array.isArray(layout.elements) ? layout.elements : []) {
    if (isPicture(e) && !out.includes(e.image)) out.push(e.image);
  }
  return out;
}

/**
 * Puts a picture behind the dashboard. Keeps the fit and darkening of a picture
 * already there.
 */
export function setBackground(layout, image) {
  const old = isPicture(layout.background) ? layout.background : {};
  layout.background = { type: 'image', image, fit: old.fit || 'cover', dim: typeof old.dim === 'number' ? old.dim : 0 };
}

/**
 * Adds a picture element under everything else (first in the list, so values
 * draw over it). Returns its index.
 */
export function addPicture(layout, image, place = 'middle') {
  const rect = (PLACES.find((p) => p.id === place) || PLACES[1]).rect;
  if (!Array.isArray(layout.elements)) layout.elements = [];
  layout.elements.unshift({ type: 'image', image, rect: [...rect], fit: 'contain', opacity: 1 });
  return 0;
}

/** "480×480, GIF, 2.4 s" for a kept picture. */
export function pictureText(p) {
  if (!isObj(p)) return '';
  const parts = [`${p.width}×${p.height}`, String(p.format || '').toUpperCase()];
  if (Number(p.frames) > 1) parts.push(`${Number(p.duration_ms) >= 10000 ? Math.round(p.duration_ms / 1000) : fmtFixed(Number(p.duration_ms) / 1000)} s`);
  return parts.filter(Boolean).join(', ');
}

/** A file size as Windows shows it (1 KB is 1024 bytes): "820 KB", "4.2 MB". */
export function fmtSize(bytes) {
  const b = Number(bytes) || 0;
  if (b < 1024) return tr('bytes', { n: b });
  if (b < 1024 * 1024) return tr('kb', { n: Math.round(b / 1024) });
  const mb = b / (1024 * 1024);
  return tr('mb', { n: mb < 10 ? fmtFixed(mb) : Math.round(mb) });
}

/** A picture's name from its file's: no folder, no picture extension. */
export function nameOf(fileName) {
  const base = String(fileName || '').split(/[\\/]/).pop() || '';
  return base.replace(PICTURE_EXT, '').trim().slice(0, 100) || tr('picture');
}

/**
 * How a chosen file goes to the service: `send` as it is (PNG, JPEG, GIF),
 * `convert` in the browser to PNG first (WebP, BMP and other pictures the
 * browser reads), or `refuse` (not a picture).
 * @param {{ type?: string, name?: string }} file
 * @returns {'send' | 'convert' | 'refuse'}
 */
export function uploadPlan(file) {
  const type = String(file?.type || '').toLowerCase();
  const name = String(file?.name || '');
  if (KEPT_TYPES.includes(type) || (!type && KEPT_EXT.test(name))) return 'send';
  if (type.startsWith('image/') || (!type && PICTURE_EXT.test(name))) return 'convert';
  return 'refuse';
}

/** The size to draw a picture at before it is sent as PNG: at most `max` on a side. */
export function convertSize(width, height, max = 2560) {
  const w = Math.max(1, Math.round(Number(width) || 1)), h = Math.max(1, Math.round(Number(height) || 1));
  const s = Math.min(1, max / Math.max(w, h));
  return [Math.max(1, Math.round(w * s)), Math.max(1, Math.round(h * s))];
}
