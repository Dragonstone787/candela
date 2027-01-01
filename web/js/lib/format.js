// @ts-check
// Text formatting for numbers, times, units and errors (no DOM).

import { formatList, formatNumber, formatTime, language, messages, regional } from './i18n.js';
import { num } from './util.js';

/** The words around times, and where a text stopped being JSON. */
const t = messages('shell.format', {
  justNow: 'just now',
  'ago.s': '{n} s ago',
  'ago.min': '{n} min ago',
  'ago.h': '{n} h ago',
  days: '{d} d {h} h',
  jsonAt: 'Line {line}, column {col}: {what}',
});

/* ─── Formatting ─── */

/** Decimals a number input with this step shows. @param {number} step */
export function decimalsFor(step) {
  if (!step || step >= 1) return 0;
  const s = String(step);
  const i = s.indexOf('.');
  return i < 0 ? 0 : Math.min(4, s.length - i - 1);
}
/** The decimal marks of the languages and regions shown so far. @type {Record<string, string>} */
const marks = {};
/** The decimal mark of the language on show in the browser's region: "." or ",". */
export const languageMark = () => (marks[regional()] ??= formatNumber(1.5).replace(/\d/g, ''));
/** A number written with a point, with the decimal mark of the language on show. @param {string} text */
const marked = (text) => (languageMark() === '.' ? text : text.replace('.', languageMark()));

/** A reading the service wrote ("29.6 °C"), with the decimal mark of the language on show. @param {string} text */
export const servedValue = (text) => (/^[-−+]?\d+\.\d/.test(text) ? marked(text) : text);

/** Number without trailing zeros, for the value of an `<input type="number">`, which takes a point only. @param {unknown} v @param {number} [d] */
export function fieldNum(v, d = 3) {
  if (typeof v !== 'number' || !Number.isFinite(v)) return '';
  return String(Number(v.toFixed(d)));
}
/** Number without trailing zeros, to read: "1.5", in German "1,5". @param {unknown} v @param {number} [d] */
export const fmtNum = (v, d = 3) => marked(fieldNum(v, d));
/** Number with `d` decimals, to read. @param {unknown} v @param {number} [d] */
export function fmtFixed(v, d = 1) {
  return typeof v === 'number' && Number.isFinite(v) ? marked(v.toFixed(d)) : '–';
}
/** "fan_speed" → "Fan speed" @param {unknown} key */
export function humanize(key) {
  const s = String(key).replace(/[_\-.]+/g, ' ').trim();
  return s.charAt(0).toUpperCase() + s.slice(1);
}
/** "1 fan", "2 fans" @param {number} n @param {string} one @param {string} [many] */
export const plural = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
/**
 * "a", "a and b", "a, b and c", or with "or"; in English without a comma before "and".
 * @param {Iterable<string>} items @param {'conjunction' | 'disjunction'} [type]
 */
export function listText(items, type = 'conjunction') {
  const list = [...items];
  return language() === 'en' ? new Intl.ListFormat('en-GB', { type }).format(list) : formatList(list, type);
}

/**
 * Names that repeat in a list, numbered in the list's order, so two cards of the
 * same model can be told apart: ["RTX 3090", "RTX 3090", "Demo"] → ["RTX 3090 #1",
 * "RTX 3090 #2", "Demo"].
 * @param {string[]} names
 * @returns {string[]}
 */
export function numberSame(names) {
  /** @type {Map<string, number>} */
  const count = new Map();
  for (const n of names) count.set(n, (count.get(n) || 0) + 1);
  /** @type {Map<string, number>} */
  const seen = new Map();
  return names.map((n) => {
    if ((count.get(n) || 0) < 2) return n;
    const i = (seen.get(n) || 0) + 1;
    seen.set(n, i);
    return `${n} #${i}`;
  });
}

/**
 * The part of the PC each sensor reading belongs to. A reading that carries its
 * `part` (docs/develop/api/sensors.md, Parts) is in that part: the service merges a graphics
 * card's driver, its power sensor and a WireView on its cable into one, and
 * numbers two cards of one model. Without it (an older service, a list made
 * from names alone), its piece of hardware by name and place: the service names
 * hardware by model, so two cards of one model share a name; their readings'
 * ids still differ in where they come from (`nvml/pci-0-27-0/…` and
 * `nvml/pci-0-28-0/…`). When a name's readings come from more than one place
 * and a reading's label repeats between them, each place is its own piece,
 * numbered like `numberSame` ("NVIDIA GeForce RTX 3090 #1"). A name whose places
 * hold different readings (System memory: `system/mem` and `system/swap`) stays
 * one piece.
 * @param {{ hardware?: unknown, id?: unknown, name?: unknown, label?: unknown, kind?: unknown, unit?: unknown, part?: unknown }[]} readings
 *   Readings of `GET /api/sensors` (`hardware`, `id`), or choices of
 *   `GET /api/quick/sensors` (`group`, `name` as `sensor:<id>`) mapped to them.
 * @returns {{ key: string, name: string }[]}  For each reading, in order.
 */
export function sensorHardware(readings) {
  const nameOf = (/** @type {any} */ r) => String(r?.hardware ?? '');
  const placeOf = (/** @type {any} */ r) => String(r?.id ?? '').replace(/^sensor:/, '').split('/').slice(0, 2).join('/');
  /** Per name: its places in order, and whether a label repeats between them. @type {Map<string, { places: string[], labels: Map<string, string>, split: boolean }>} */
  const names = new Map();
  for (const r of readings) {
    const name = nameOf(r);
    const place = placeOf(r);
    let n = names.get(name);
    if (!n) names.set(name, (n = { places: [], labels: new Map(), split: false }));
    if (!n.places.includes(place)) n.places.push(place);
    const label = `${String(r?.kind ?? r?.unit ?? '')}\u0000${String(r?.label ?? '')}`;
    const at = n.labels.get(label);
    if (at === undefined) n.labels.set(label, place);
    else if (at !== place) n.split = true;
  }
  return readings.map((r) => {
    const part = /** @type {any} */ (r)?.part;
    if (part && typeof part === 'object' && typeof part.key === 'string' && part.key) return { key: part.key, name: String(part.name ?? part.key) };
    const name = nameOf(r);
    const n = names.get(name);
    if (!n?.split || n.places.length < 2) return { key: name, name };
    const place = placeOf(r);
    return { key: `${name}\u0000${place}`, name: `${name} #${n.places.indexOf(place) + 1}` };
  });
}
/** The text with its first letter in capitals. @param {string} s */
export const sentenceCase = (s) => (s ? s.charAt(0).toUpperCase() + s.slice(1) : s);
/** "just now", "12 s ago", "3 min ago" @param {unknown} seconds */
export function fmtAgo(seconds) {
  if (typeof seconds !== 'number' || !Number.isFinite(seconds)) return '–';
  if (seconds < 1.5) return t('justNow');
  if (seconds < 60) return t('ago.s', { n: Math.round(seconds) });
  if (seconds < 3600) return t('ago.min', { n: Math.round(seconds / 60) });
  return t('ago.h', { n: formatNumber(seconds / 3600, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) });
}
/** How old something is, in a column of times: "just now", "12 s", "3 min" @param {number} seconds */
export function fmtAge(seconds) {
  if (seconds < 1.5) return t('justNow');
  if (seconds < 60) return `${Math.round(seconds)} s`;
  if (seconds < 3600) return `${Math.round(seconds / 60)} min`;
  return `${formatNumber(seconds / 3600, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} h`;
}
/** "2 d 3 h", "4 min" @param {unknown} s */
export function fmtUptime(s) {
  const all = Math.max(0, Math.floor(num(s)));
  const d = Math.floor(all / 86400), hr = Math.floor((all % 86400) / 3600), m = Math.floor((all % 3600) / 60);
  if (d) return t('days', { d, h: hr });
  if (hr) return `${hr} h ${m} min`;
  if (m) return `${m} min`;
  return `${all} s`;
}
/** @param {Date} date */
export const fmtClock = (date) => formatTime(date, { seconds: true });
/** A reading with the decimals its unit deserves. @param {unknown} v @param {string} [unit] @param {string} [kind] */
export function fmtValue(v, unit = '', kind = '') {
  if (typeof v !== 'number' || !Number.isFinite(v)) return '–';
  // Counts and flags (a drive's health warning): 0, not 0.00.
  if (!unit && (!kind || kind === 'other') && Number.isInteger(v)) return String(v);
  const a = Math.abs(v);
  let d;
  if (unit === 'RPM' || unit === 'rpm' || unit === 'MHz' || kind === 'fan' || kind === 'clock') d = 0;
  else if (unit === 'V') d = 3;
  else if (unit === 'A' || unit === 'GB' || unit === 'Wh') d = 2;
  else if (a >= 1000) d = 0;
  else if (a >= 100 || unit === '°C' || unit === '%' || unit === 'W') d = 1;
  else if (a >= 10) d = 1;
  else d = 2;
  return formatNumber(v, { minimumFractionDigits: d, maximumFractionDigits: d });
}

/** A unit as the pages write it: "rpm" for a fan's speed, whichever way it came. @param {string | null | undefined} unit */
export const unitText = (unit) => (unit === 'RPM' ? 'rpm' : unit ?? '');

/** Formats rpm, °C and percentages the same way everywhere ("1,180 rpm", "52 °C", "46 %"). */
export const fmtRpm = (v) => (typeof v === 'number' && Number.isFinite(v) ? `${formatNumber(Math.round(v))} rpm` : '— rpm');
/** A percentage, the one way every text, axis and tooltip writes it: the number as in the reader's region, a space, "%". @param {unknown} v @param {number} [digits] at most so many decimals */
export const fmtPct = (v, digits = 0) => (typeof v === 'number' && Number.isFinite(v) ? `${formatNumber(v, { maximumFractionDigits: digits })} %` : '– %');
export const fmtTemp = (v, unit = '°C') => (typeof v === 'number' && Number.isFinite(v) ? `${Math.round(v)} ${unit}` : `– ${unit}`);
export const ledsText = (n) => `${formatNumber(Number(n))} ${n === 1 ? 'LED' : 'LEDs'}`;

export function jsonErrorText(err, text) {
  const msg = String(err?.message || err);
  let line, col;
  const lc = msg.match(/line (\d+) column (\d+)/i);
  if (lc) { line = Number(lc[1]); col = Number(lc[2]); }
  else {
    const p = msg.match(/position (\d+)/i);
    if (p) {
      const before = text.slice(0, Number(p[1]));
      line = before.split('\n').length;
      col = before.length - before.lastIndexOf('\n');
    }
  }
  // Chromium and Safari quote the text around the mistake, which may be a token or an address.
  const clean = msg.replace(/,? (?:\.\.\.)?"[^]*"(?:\.\.\.)?(?: is not valid JSON)?$/, '').replace(/^JSON Parse error: /, '').replace(/^JSON\.parse: /, '').replace(/ in JSON at position \d+.*$/, '').replace(/\s*\(line \d+ column \d+\)/, '');
  return { text: line ? t('jsonAt', { line, col, what: clean }) : clean, line };
}
