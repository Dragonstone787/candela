// @ts-check
// <cd-sensor-card>: a device's readings in a card: for each, its value now,
// its minimum and maximum and a line of its recent values. Monitor's Sensors
// tab shows one per device, packed in a grid.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { watchView } from './clock.js';
import { sensorText, sensorHue, sensorIcon, sensorNumber, sensorSpark, sensorState } from './sensor-row.js';
import './card.js';
import { unitText } from '../lib/format.js';

/**
 * A card (a <cd-card> with the device's name as its `heading` and `hint` after
 * it) holding a table of `readings` (SensorReading, sensor-row.js): each
 * reading's name, its value now, its minimum and maximum, and the last `span`
 * ms of its values (10 min), whose column is named `trend-label`. It builds on
 * the value table's look (kit.css): on a narrow card the line goes first, then
 * the minimum.
 *
 * High and stopped readings show it in colour, with an icon and in words; a
 * stale one is dimmed. The readings' names are one tab stop: the arrow keys,
 * Home and End move between them; Enter (or a click) asks to open one (`open`,
 * { key }), G to add it to the graphs (`graph`, { key }).
 *
 * Nothing is read out when values change; screen readers read the table when
 * they come to it.
 */
export class CdSensorCard extends CdElement {
  static properties = {
    heading: {},
    hint: {},
    readings: { attribute: false },
    span: { type: Number },
    trendLabel: { attribute: 'trend-label' },
  };

  #visible = false;
  /** The reading whose name has the tab stop. */
  #stop = 0;

  constructor() {
    super();
    this.heading = '';
    this.hint = '';
    /** @type {import('./sensor-row.js').SensorReading[]} */
    this.readings = [];
    this.span = 10 * 60 * 1000;
    this.trendLabel = sensorText('trend');
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'sensor-card';
    // The lines of recent values are worked out only while the card is in view.
    watchView(this, (v) => {
      this.#visible = v;
      if (v) this.requestUpdate();
    }, this.life);
  }

  /** @param {string} type @param {string} key */
  #emit(type, key) {
    this.dispatchEvent(new CustomEvent(type, { detail: { key } }));
  }

  /** @param {KeyboardEvent} e */
  #onKey(e) {
    const names = [...this.querySelectorAll('.kit-sensor-open')];
    const at = names.indexOf(/** @type {Element} */ (e.target));
    if (at < 0) return;
    const key = this.readings[at]?.key;
    if ((e.key === 'g' || e.key === 'G') && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      if (key) this.#emit('graph', key);
      return;
    }
    /** @type {Record<string, number>} */
    const moves = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: names.length - 1 };
    if (!(e.key in moves)) return;
    e.preventDefault();
    const to = Math.min(names.length - 1, Math.max(0, moves[e.key]));
    this.#stop = to;
    for (const [k, n] of names.entries()) n.setAttribute('tabindex', k === to ? '0' : '-1');
    /** @type {HTMLElement} */ (names[to]).focus();
  }

  render() {
    if (this.#stop >= this.readings.length) this.#stop = 0;
    const visible = this.#visible;
    return html`<cd-card flush heading=${this.heading} hint=${this.hint}>
      <table class="kit-vt kit-sensor-table">
        <caption class="vh">${this.heading}</caption>
        <thead><tr><th scope="col">${sensorText('reading')}</th><th scope="col" class="num">${sensorText('now')}</th><th scope="col" class="num kit-vt-min">${sensorText('min')}</th><th scope="col" class="num">${sensorText('max')}</th><th scope="col" class="kit-vt-trend">${this.trendLabel}</th></tr></thead>
        <tbody @keydown=${(/** @type {KeyboardEvent} */ e) => this.#onKey(e)}>${repeat(this.readings, (r) => r.key, (r, i) => {
          const s = sensorState(r);
          const p = visible ? sensorSpark(r.trend, this.span) : null;
          return html`<tr class="kit-sensor-tr" data-tone=${s.tone || nothing} data-kind=${sensorHue(r)} ?data-stale=${s.stale}>
            <th scope="row"><button type="button" class="kit-sensor-open" tabindex=${i === this.#stop ? '0' : '-1'} title=${r.title || nothing}
              aria-keyshortcuts="G" @click=${() => this.#emit('open', r.key)}>${icon(sensorIcon(r), 'kit-sensor-icon')}<span class="kit-sensor-label">${r.label}</span>${s.stopped
                ? html`<span class="kit-sensor-badge">${sensorText('stopped')}</span>` : s.tone ? icon('warn', 'kit-sensor-flag') : nothing}</button></th>
            <td class="num val">${r.text || sensorNumber(r, r.value)}${r.unit ? html`<span class="unit">${unitText(r.unit)}</span>` : nothing}${s.words && !s.stopped
              ? html`<span class="vh">, ${s.words}</span>` : nothing}</td>
            <td class="num mm kit-vt-min">${sensorNumber(r, r.min)}</td>
            <td class="num mm">${sensorNumber(r, r.max)}</td>
            <td class="kit-vt-trend">${r.trend ? html`<svg class="spark" viewBox="0 0 100 24" preserveAspectRatio="none" aria-hidden="true"><path class="area" d=${p?.area ?? ''}></path><path d=${p?.line ?? ''}></path></svg>` : nothing}</td>
          </tr>`;
        })}</tbody>
      </table>
    </cd-card>`;
  }
}
customElements.define('cd-sensor-card', CdSensorCard);
