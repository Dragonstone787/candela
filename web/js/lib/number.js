// @ts-check
// Numbers typed in a field (no DOM): what was typed, read with a point or a comma
// for decimals and the unit left out; a step up or down on the grid of the step;
// and a range in words. <cd-number> uses them.

import { decimalsFor, fmtNum, languageMark } from './format.js';
import { messages } from './i18n.js';

const t = messages('shell.range', {
  between: 'from {min} to {max}',
  least: 'at least {min}',
  most: 'at most {max}',
});

const said = messages('shell.typed', {
  readAs: 'Read as {value}',
});

/**
 * The number in typed text: null when it is empty, NaN when it is no number.
 * A point or a comma marks decimals ("21.5", "21,5"); with both, the later one
 * does and the other groups thousands ("1,234.5", "1.234,5"). One comma before
 * exactly three digits ("1,500") groups thousands unless the reader's decimal
 * mark is a comma. Spaces, a typed unit ("40 °C") and a "−" sign are fine.
 * @param {string} text
 * @param {{ unit?: string, decimal?: string }} [opts]  `decimal`: the reader's decimal mark ("." or ",").
 */
export function readNumber(text, { unit = '', decimal = '.' } = {}) {
  let t = String(text ?? '').trim().replace(/[−–]/g, '-');
  if (unit && t.toLowerCase().endsWith(unit.toLowerCase())) t = t.slice(0, -unit.length);
  t = t.replace(/[\s'’_]/g, '');
  if (t === '') return null;
  const commas = (t.match(/,/g) ?? []).length;
  const dots = (t.match(/\./g) ?? []).length;
  if (commas && dots) t = t.lastIndexOf('.') > t.lastIndexOf(',') ? t.replace(/,/g, '') : t.replace(/\./g, '').replace(',', '.');
  else if (commas > 1) t = t.replace(/,/g, '');
  else if (commas === 1) t = /\d,\d{3}$/.test(t) && decimal !== ',' ? t.replace(',', '') : t.replace(',', '.');
  else if (dots > 1) t = t.replace(/\./g, '');
  if (!/^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i.test(t)) return NaN;
  return Number(t);
}

/**
 * Whether typed text can be read two ways: one point or comma that isn't the
 * reader's decimal mark, before exactly three digits ("1,500" on an English
 * page is 1500, "1.500" on a German one 1.5). A field then says what it read.
 * @param {string} text
 * @param {{ unit?: string, decimal?: string }} [opts]
 */
export function twoWays(text, { unit = '', decimal = '.' } = {}) {
  let t = String(text ?? '').trim().replace(/[−–]/g, '-');
  if (unit && t.toLowerCase().endsWith(unit.toLowerCase())) t = t.slice(0, -unit.length);
  t = t.replace(/[\s'’_]/g, '');
  const m = /^[+-]?\d{1,3}([.,])\d{3}$/.exec(t);
  return !!m && m[1] !== decimal;
}

/**
 * Typed text read as the page reads it (the decimal mark of `decimalMark()`):
 * null when it is empty, NaN when it is no number.
 * @param {string} text
 * @param {string} [unit]
 */
export const readTyped = (text, unit = '') => readNumber(text, { unit, decimal: decimalMark() });

/**
 * What a field says under typed text that can be read two ways ("Read as
 * 1500 °C"), else "".
 * @param {string} text
 * @param {string} [unit]
 */
export function readAsText(text, unit = '') {
  if (!twoWays(text, { unit, decimal: decimalMark() })) return '';
  const n = readTyped(text, unit);
  return n == null || Number.isNaN(n) ? '' : said('readAs', { value: numberText(n, unit, 4) });
}

/**
 * The decimal mark ("." or ",") typed text is read with: that of the numbers beside
 * it, the language on show in the browser's region, so a number read back from a
 * field is the number written there.
 */
export const decimalMark = () => languageMark();

/**
 * Where `steps` steps (up when positive) from `v` go: to the grid of `step`
 * counted from `min` (or 0), so a value between two steps goes to the next one
 * first; kept in the range, with at most `decimals` decimals (else the step's).
 * @param {number} v
 * @param {number} steps
 * @param {{ step?: number, min?: number, max?: number, decimals?: number }} [opts]
 */
export function stepNumber(v, steps, { step = 1, min, max, decimals } = {}) {
  const base = Number.isFinite(min) ? /** @type {number} */ (min) : 0;
  const k = (v - base) / step;
  const n = steps > 0 ? Math.floor(k + 1e-9) + steps : Math.ceil(k - 1e-9) + steps;
  return keepNumber(base + n * step, { min, max, decimals: decimals ?? decimalsFor(step) });
}

/**
 * A value kept in the range and rounded to `decimals` (none given: as it is).
 * @param {number} v
 * @param {{ min?: number, max?: number, decimals?: number }} [opts]
 */
export function keepNumber(v, { min, max, decimals } = {}) {
  let out = v;
  if (Number.isFinite(min)) out = Math.max(/** @type {number} */ (min), out);
  if (Number.isFinite(max)) out = Math.min(/** @type {number} */ (max), out);
  return decimals == null ? out : Number(out.toFixed(decimals));
}

/** Whether a value is outside the range. @param {number} v @param {number} [min] @param {number} [max] */
export const outOfRange = (v, min, max) => (Number.isFinite(min) && v < /** @type {number} */ (min)) || (Number.isFinite(max) && v > /** @type {number} */ (max));

/**
 * A number with its unit, as the field shows it in words ("120 °C", "0.5").
 * @param {number} v
 * @param {string} [unit]
 * @param {number} [decimals]
 */
export const numberText = (v, unit = '', decimals = 4) => `${fmtNum(v, decimals)}${unit ? ` ${unit}` : ''}`;

/**
 * A range in words: "from 0 to 120 °C", "at least 0 °C", "at most 120 °C", or
 * "" for none.
 * @param {number | undefined} min
 * @param {number | undefined} max
 * @param {string} [unit]
 */
export function rangeText(min, max, unit = '') {
  const lo = Number.isFinite(min) ? numberText(/** @type {number} */ (min), unit) : '';
  const hi = Number.isFinite(max) ? numberText(/** @type {number} */ (max), unit) : '';
  if (lo && hi) return t('between', { min: fmtNum(/** @type {number} */ (min), 4), max: hi });
  if (lo) return t('least', { min: lo });
  if (hi) return t('most', { max: hi });
  return '';
}
