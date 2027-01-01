// @ts-check
// <cd-sensor-row>: one reading of a device, now, its minimum and maximum and a
// line of its recent values; and what it shares with <cd-sensor-card>, which
// shows a device's readings as rows of a table.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { sparkPaths } from './sparkline.js';
import { watchView } from './clock.js';
import { fmtNumber, hueOf, iconOf, tileText, toneOf } from './tile.js';
import { messages } from '../lib/i18n.js';
import { unitText } from '../lib/format.js';

/** The sensor rows' words, in one place for translating. */
export const sensorText = messages('shell.kit.sensor-row', {
  reading: 'Reading',
  now: 'Now',
  min: 'Min',
  max: 'Max',
  trend: '10 min',
  stopped: 'Stopped',
});

/**
 * A reading of a device. Numbers are formatted here (`digits` decimals, or as
 * many as the unit deserves); `text` is a value already formatted. `warn` and
 * `limit` (or `tone`) say when it is high; `stopped` flags a fan or pump that
 * stands while it is driven (rpm 0 with a duty above 0); `stale` one that
 * stopped updating. `trend` holds its recent values (a Series or a Trend).
 * @typedef {{
 *   key: string, label: string, kind?: string, icon?: string, unit?: string, digits?: number | null,
 *   value?: number | null, text?: string, min?: number | null, max?: number | null,
 *   warn?: number | null, limit?: number | null, tone?: import('./tile.js').Tone,
 *   stopped?: boolean, stale?: boolean, title?: string,
 *   trend?: import('../lib/series.js').Series | import('./sparkline.js').TrendLike | null,
 * }} SensorReading
 */

/** A number of a reading as its rows show it. @param {SensorReading} r @param {number | null | undefined} v */
export const sensorNumber = (r, v) => fmtNumber(v, { digits: r.digits ?? null, unit: r.unit ?? '', kind: r.kind ?? '' });

/**
 * What state a reading is in: its tone ('' | 'warn' | 'bad'), whether a fan
 * stands, whether it stopped updating, and those as words for screen readers.
 * @param {SensorReading} r
 */
export function sensorState(r) {
  const stale = !!r.stale;
  const stopped = !stale && !!r.stopped;
  const tone = stale ? '' : stopped ? 'bad' : toneOf(r.tone ?? '', r.value, r.warn, r.limit);
  const words = stopped ? sensorText('stopped') : tone === 'bad' ? tileText('bad') : tone === 'warn' ? tileText('warn') : stale ? tileText('stale') : '';
  return { tone, stopped, stale, words };
}

/** @type {WeakMap<object, { key: string, line: string, area: string }>} */
const sparks = new WeakMap();

/**
 * The line of a reading's recent values (and the area under it) in a 100 × 24
 * box, worked out again only when the values changed.
 * @param {SensorReading['trend']} trend @param {number} span
 */
export function sensorSpark(trend, span) {
  if (!trend) return { line: '', area: '' };
  const key = `${trend.version}/${trend.count}/${span}`;
  const hit = sparks.get(trend);
  if (hit && hit.key === key) return hit;
  const p = sparkPaths(trend, { span });
  const out = { key, line: p.line, area: p.area };
  sparks.set(trend, out);
  return out;
}

/** The icon of a reading: its own, or its kind's. @param {SensorReading} r */
export const sensorIcon = (r) => r.icon || iconOf(r.kind);

/** The hue of a reading (the kinds' tile roles, tile.css). @param {SensorReading} r */
export const sensorHue = (r) => hueOf(r.kind) || nothing;

/**
 * One reading on a line of its own: its icon and name, its value now, its
 * minimum and maximum under the name, and a line of the last `span` ms of its
 * values (10 min). High, stopped and stale readings say so in colour, with an
 * icon and in words. With `href` the name is a link (to its history).
 *
 * For screen readers it is a group named after the reading, whose numbers are
 * read when they come to it; nothing is read out when a value changes.
 */
export class CdSensorRow extends CdElement {
  static properties = {
    reading: { attribute: false },
    span: { type: Number },
    href: {},
  };

  #visible = false;

  constructor() {
    super();
    /** @type {SensorReading | null} */
    this.reading = null;
    this.span = 10 * 60 * 1000;
    this.href = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'sensor-row';
    // The line of recent values is worked out only while it is in view.
    watchView(this, (v) => {
      this.#visible = v;
      if (v) this.requestUpdate();
    }, this.life);
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    super.willUpdate(changed);
    const r = this.reading;
    const s = r ? sensorState(r) : null;
    if (s?.tone) this.dataset.tone = s.tone; else delete this.dataset.tone;
    this.toggleAttribute('data-stale', !!s?.stale);
    const hue = r ? hueOf(r.kind) : '';
    if (hue) this.setAttribute('kind', hue); else this.removeAttribute('kind');
  }

  render() {
    const r = this.reading;
    if (!r) return nothing;
    const s = sensorState(r);
    const unit = r.unit ? html`<span class="kit-sensor-unit">${unitText(r.unit)}</span>` : nothing;
    const p = this.#visible ? sensorSpark(r.trend, this.span) : { line: '', area: '' };
    const name = html`${icon(sensorIcon(r), 'kit-sensor-icon')}<span class="kit-sensor-label">${r.label}</span>`;
    const hasRange = (typeof r.min === 'number' && Number.isFinite(r.min)) || (typeof r.max === 'number' && Number.isFinite(r.max));
    return html`<div class="kit-sensor-line" role="group" aria-label=${r.label}>
      ${this.href ? html`<a class="kit-sensor-name" href=${this.href} title=${r.title || nothing}>${name}</a>`
        : html`<span class="kit-sensor-name" title=${r.title || nothing}>${name}</span>`}
      <span class="kit-sensor-now">${s.tone ? icon('warn', 'kit-sensor-flag') : nothing}<span class="kit-sensor-num">${r.text || sensorNumber(r, r.value)}</span>${unit}${s.stopped
        ? html`<span class="kit-sensor-badge">${sensorText('stopped')}</span>` : s.words ? html`<span class="vh">, ${s.words}</span>` : nothing}</span>
      ${hasRange ? html`<span class="kit-sensor-range">${sensorText('min')} ${sensorNumber(r, r.min)} · ${sensorText('max')} ${sensorNumber(r, r.max)}${r.unit ? ` ${unitText(r.unit)}` : ''}</span>` : nothing}
      ${r.trend ? html`<svg class="kit-sensor-spark" viewBox="0 0 100 24" preserveAspectRatio="none" aria-hidden="true"><path class="area" d=${p.area}></path><path class="line" d=${p.line}></path></svg>` : nothing}
    </div>`;
  }
}
customElements.define('cd-sensor-row', CdSensorRow);
