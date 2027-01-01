// @ts-check
// What the kit's data components share (cd-stat, cd-gauge, cd-meter, cd-fans,
// cd-pins, the sensor rows): the head of a reading (the icon of its kind, its
// name, a note at the end), the kind of reading that gives it its hue, the tone
// of a value that is too high, and how numbers read.
//
// They are content, not frames: a dashboard card or a <cd-card> around them
// gives the border and the padding, and they fill what it gives them.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { fmtAgo, unitText } from '../lib/format.js';
import { now } from './clock.js';
import { messages, regional } from '../lib/i18n.js';

/**
 * The kinds of reading, each with a hue of its own (the theme's `tile-…` roles,
 * plan section 6.4). Readings of other kinds take the hue of the nearest.
 * @typedef {'temperature' | 'load' | 'fan' | 'power' | 'clock' | 'game' | ''} Kind
 */
const KIND_OF = /** @type {Record<string, Kind>} */ ({
  temperature: 'temperature', load: 'load', fan: 'fan', pump: 'fan', power: 'power', voltage: 'power', current: 'power',
  energy: 'power', clock: 'clock', data: 'clock', throughput: 'clock', game: 'game',
});
/** The hue a reading of this kind (a sensor's `kind`) takes. @param {string | undefined} kind @returns {Kind} */
export const hueOf = (kind) => KIND_OF[kind || ''] || '';

/** The icon of a kind of reading (from the sprite in index.html). */
const KIND_ICON = /** @type {Record<string, string>} */ ({
  temperature: 's-temperature', load: 's-load', fan: 'fan', pump: 'pump', power: 's-power', voltage: 's-voltage',
  current: 's-current', energy: 's-energy', clock: 's-clock', data: 's-data', throughput: 's-throughput', game: 'games',
});
/** @param {string | undefined} kind */
export const iconOf = (kind) => KIND_ICON[kind || ''] || 's-other';

/**
 * A value's tone: '' when all is well, 'warn' from the warning, 'bad' from the
 * limit. An explicit tone wins; else the thresholds decide (higher is worse).
 * @typedef {'' | 'warn' | 'bad'} Tone
 * @param {Tone | string} tone @param {number | null | undefined} v
 * @param {number | null | undefined} warn @param {number | null | undefined} limit
 * @returns {Tone}
 */
export function toneOf(tone, v, warn, limit) {
  if (tone === 'warn' || tone === 'bad') return tone;
  if (typeof v !== 'number' || !Number.isFinite(v)) return '';
  if (typeof limit === 'number' && Number.isFinite(limit) && v >= limit) return 'bad';
  if (typeof warn === 'number' && Number.isFinite(warn) && v >= warn) return 'warn';
  return '';
}

/** The components' words, in one place for translating. */
export const tileText = messages('shell.kit.tile', {
  noValue: '–',
  warn: 'Warning',
  bad: 'Too high',
  stale: 'Not updating',
  loading: 'Loading',
  lastSeen: 'last seen {ago}',
  of: '{used} of {total}',
});

/** How numbers are written (grouping and decimal point), in one place: as the language on show writes them. @type {Map<string, Intl.NumberFormat>} */
const formats = new Map();

/**
 * The decimals a reading deserves: none for rpm, MHz and big numbers, one for
 * temperatures, power and percentages, more for small values.
 * @param {number} v @param {string} [unit] @param {string} [kind]
 */
export function digitsFor(v, unit = '', kind = '') {
  const a = Math.abs(v);
  const u = unit.toLowerCase();
  if (a >= 1000 || u === 'rpm' || u === 'mhz' || u === '%') return 0;
  if (u === 'v') return a >= 10 ? 2 : 3;
  if (u === '°c' || u === 'a' || u === 'gb') return 1;
  if (u === 'w') return a >= 100 ? 0 : 1;
  if (!u && (kind === 'fan' || kind === 'clock')) return 0;
  return a >= 100 ? 0 : a >= 10 ? 1 : 2;
}

/**
 * A number as the components show it: grouped ("1,240"), with `digits`
 * decimals (or as many as `digitsFor` gives); "–" when there is none.
 * @param {number | null | undefined} v @param {{ digits?: number | null, unit?: string, kind?: string }} [opts]
 */
export function fmtNumber(v, { digits = null, unit = '', kind = '' } = {}) {
  if (typeof v !== 'number' || !Number.isFinite(v)) return tileText('noValue');
  const d = digits ?? digitsFor(v, unit, kind);
  const key = `${regional()}:${d}`;
  let f = formats.get(key);
  if (!f) formats.set(key, (f = new Intl.NumberFormat(regional(), { minimumFractionDigits: d, maximumFractionDigits: d })));
  return f.format(v);
}

/** A number with its unit ("34.2 °C", "1,240 rpm", "46 %"). @param {number | null | undefined} v @param {string} [unit] @param {{ digits?: number | null, kind?: string }} [opts] */
export const fmtReading = (v, unit = '', opts = {}) => `${fmtNumber(v, { ...opts, unit })}${unit ? ` ${unitText(unit)}` : ''}`;

/**
 * The head of a reading: the icon of its kind, its name (a link to its history
 * with `href`), an icon and a word when its value is too high (`word`, or
 * "Warning" and "Too high" by the tone), and `end` (a note: "6 fans · 1 pump",
 * "every 2 s").
 * @param {{ label: string, icon?: string, href?: string, end?: unknown, tone?: Tone, word?: string }} o
 */
export function tileHead({ label, icon: name = '', href = '', end = null, tone = '', word = '' }) {
  if (!label && !name && !end) return nothing;
  return html`<div class="kit-tile-head">${name ? icon(name, 'kit-tile-icon') : nothing}${href
    ? html`<a class="kit-tile-label" href=${href}>${label}</a>`
    : html`<span class="kit-tile-label">${label}</span>`}${tone
    ? html`<span class="kit-tile-tone" data-tone=${tone}>${icon('warn')}<span>${word || (tone === 'bad' ? tileText('bad') : tileText('warn'))}</span></span>` : nothing}${end
    ? html`<span class="kit-tile-end">${end}</span>` : nothing}</div>`;
}

/**
 * The base of the components that show one reading (cd-stat, cd-gauge,
 * cd-meter): its name and kind, its value with the unit, the thresholds and
 * tone, a line under it, and the states every reading has:
 *
 * - `loading`: no value yet (a placeholder where the number goes);
 * - `stale`: the value stopped updating (dimmed, and "last seen 2 min ago"
 *   when `seen`, the time of the last value in ms, is known);
 * - a tone: `tone` ("warn", "bad"), or from `warn` and `limit` (higher is
 *   worse); the number takes its colour and the head says it in words.
 *
 * `value` is a number, formatted with `digits` decimals (or as many as the
 * unit deserves); `text` is a formatted value that wins over it. `href` makes
 * the name a link (to the reading's history).
 *
 * Its height: `rows` dashboard rows (1 to 6; each one 84 px and a 16 px gap,
 * less a card's padding), or with `fill` its parent's height, which must be
 * definite (a dashboard card). The number and what shows under it follow that
 * height and the width (container queries).
 */
export class CdReading extends CdElement {
  /** @type {import('../base/lit.js').PropertyDeclarations} */
  static properties = {
    label: {},
    icon: {},
    kind: { reflect: true },
    value: { type: Number },
    text: {},
    unit: {},
    digits: { type: Number },
    sub: {},
    warn: { type: Number },
    limit: { type: Number },
    tone: {},
    stale: { type: Boolean, reflect: true },
    seen: { type: Number },
    loading: { type: Boolean, reflect: true },
    href: {},
    rows: { type: Number, reflect: true },
    fill: { type: Boolean, reflect: true },
  };

  constructor() {
    super();
    this.label = '';
    this.icon = '';
    /** @type {string} */
    this.kind = '';
    /** @type {number | null} */
    this.value = null;
    this.text = '';
    this.unit = '';
    /** @type {number | null} */
    this.digits = null;
    this.sub = '';
    /** @type {number | null} */
    this.warn = null;
    /** @type {number | null} */
    this.limit = null;
    /** @type {Tone} */
    this.tone = '';
    this.stale = false;
    this.seen = 0;
    this.loading = false;
    this.href = '';
    /** @type {number | null} */
    this.rows = null;
    this.fill = false;
  }

  /** The tone the value has now. */
  get state() {
    return this.loading || this.stale ? '' : toneOf(this.tone, this.value, this.warn, this.limit);
  }

  /** The value as text, without the unit. */
  get shown() {
    return this.text || fmtNumber(this.value, { digits: this.digits, unit: this.unit, kind: this.kind });
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    super.willUpdate(changed);
    const tone = this.state;
    if (tone) this.dataset.tone = tone; else delete this.dataset.tone;
  }

  /** The line under the value: "last seen 2 min ago" while stale, else `sub`. */
  subLine() {
    if (this.stale) {
      const ago = this.seen ? fmtAgo((now.value - this.seen) / 1000) : '';
      return ago ? tileText('lastSeen', { ago }) : tileText('stale');
    }
    return this.sub;
  }

  /** What screen readers hear for the value: the number, the unit and the state. */
  spoken() {
    if (this.loading) return tileText('loading');
    const tone = this.state;
    return `${this.shown}${this.unit ? ` ${unitText(this.unit)}` : ''}${tone ? `, ${tone === 'bad' ? tileText('bad') : tileText('warn')}` : ''}${this.stale ? `, ${tileText('stale')}` : ''}`;
  }
}
