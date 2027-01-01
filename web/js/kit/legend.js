// @ts-check
// <cd-legend>: the readings a graph shows, by colour, with buttons that hide
// and show them and, when asked, their minimum, average and maximum: after each
// name, or as a small table.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { fmtNumber } from './tile.js';
import { messages } from '../lib/i18n.js';
import { unitText } from '../lib/format.js';

/** The legend's words, in one place for translating. */
const tr = messages('shell.kit.legend', {
  min: 'min',
  avg: 'avg',
  max: 'max',
  /** The name of a legend that has none of its own. */
  label: 'Readings',
  reading: 'Reading',
  unit: 'Unit',
  remove: 'Remove {name}',
});

/**
 * One reading in a legend. `color` is its series colour, 1 to 8 (the theme's
 * series-1 … series-8), or 0 for the accent; `dash` its line's style (1 to 3: DASHES); `stats`
 * its minimum, average and maximum over what the graph shows; `removable` gives
 * it a button that takes it out (in a table).
 * @typedef {{
 *   key: string, label: string, color?: number, dash?: number, hidden?: boolean, removable?: boolean,
 *   unit?: string, digits?: number | null, kind?: string,
 *   stats?: { min: number, avg: number, max: number } | null,
 * }} LegendItem
 */

/** The line styles (`dash`), in pixels drawn and left out; the first is a line without gaps. */
export const DASHES = [[], [7, 4], [3, 3], [8, 3, 2, 3]];

/** The swatch of a reading's line: its colour, 1 to 8, and its style. @param {number} color @param {number} [dash] */
export const swatch = (color, dash = 0) => (dash
  ? html`<svg class="kit-legend-swatch" data-color=${color} data-dash=${dash} viewBox="0 0 18 4" aria-hidden="true"><path d="M0 2h18" stroke-dasharray=${(DASHES[dash] ?? []).join(' ')}></path></svg>`
  : html`<i class="kit-legend-swatch" data-color=${color} aria-hidden="true"></i>`);

/** A reading's number as the legend shows it. @param {number} v @param {LegendItem} it */
const num = (v, it) => fmtNumber(v, { digits: it.digits ?? null, unit: it.unit ?? '', kind: it.kind ?? '' });

/**
 * The readings of a graph: a swatch of each one's colour and its name. With
 * `toggles` each is a button that hides or shows it (pressed: shown) and says
 * so in a `toggle` event ({ key, hidden }); with `stats`, its minimum, average
 * and maximum follow its name. `label` names the list for screen readers.
 *
 * `table` puts the numbers under each other, a reading a row, and a removable
 * reading gets a button at the end (a `remove` event, { key }); one reading alone
 * is a line of its numbers, as the graph's name says what it is.
 */
export class CdLegend extends CdElement {
  static properties = {
    items: { attribute: false },
    toggles: { type: Boolean },
    stats: { type: Boolean },
    table: { type: Boolean, reflect: true },
    label: {},
  };

  constructor() {
    super();
    /** @type {LegendItem[]} */
    this.items = [];
    this.toggles = false;
    this.stats = false;
    this.table = false;
    this.label = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'legend';
  }

  /** @param {LegendItem} it */
  #toggle(it) {
    this.dispatchEvent(new CustomEvent('toggle', { detail: { key: it.key, hidden: !it.hidden } }));
  }

  /** @param {LegendItem} it @param {boolean} [always]  Also without a value (dashes keep the line's place). */
  #stats(it, always = false) {
    const s = it.stats;
    if (!always && (!this.stats || !s || !Number.isFinite(s.min))) return nothing;
    const has = !!s && Number.isFinite(s.min);
    const text = (/** @type {'min' | 'avg' | 'max'} */ k) => `${tr(k)} ${has ? num(s[k], it) : '–'}`;
    // Each part keeps together; the line may break between them.
    return html`<span class="kit-legend-stats"><span class="kit-legend-stat">${text('min')}</span> · <span class="kit-legend-stat">${text('avg')}</span> · <span class="kit-legend-stat">${text('max')}${has && it.unit ? ` ${unitText(it.unit)}` : ''}</span></span>`;
  }

  /** A reading's swatch and name, a button with `toggles`. @param {LegendItem} it */
  #name(it) {
    const line = swatch(it.color ?? 1, it.dash);
    const name = html`<span class="kit-legend-name" title=${this.table ? it.label : nothing}>${it.label}</span>`;
    return this.toggles
      ? html`<button type="button" class="kit-legend-toggle" aria-pressed=${it.hidden ? 'false' : 'true'} @click=${() => this.#toggle(it)}>${line}${name}</button>`
      : html`${line}${name}`;
  }

  /** The readings under each other, their numbers in columns. */
  #rows() {
    const cell = (/** @type {LegendItem} */ it, /** @type {'min' | 'avg' | 'max'} */ k) => html`<td>${!it.hidden && it.stats && Number.isFinite(it.stats[k]) ? num(it.stats[k], it) : '–'}</td>`;
    const remove = this.items.some((it) => it.removable);
    return html`<table class="kit-legend-table" aria-label=${this.label || tr('label')}>
      <thead><tr><th scope="col"><span class="vh">${tr('reading')}</span></th><th scope="col">${tr('min')}</th><th scope="col">${tr('avg')}</th><th scope="col">${tr('max')}</th><th scope="col"><span class="vh">${tr('unit')}</span></th>${remove ? html`<td></td>` : nothing}</tr></thead>
      <tbody>${this.items.map((it) => html`<tr>
        <th scope="row">${this.#name(it)}</th>${cell(it, 'min')}${cell(it, 'avg')}${cell(it, 'max')}<td class="kit-legend-unit">${unitText(it.unit)}</td>${remove ? html`<td class="kit-legend-end">${it.removable
          ? html`<button type="button" class="icon-btn sm kit-legend-remove" aria-label=${tr('remove', { name: it.label })} title=${tr('remove', { name: it.label })}
            @click=${() => this.dispatchEvent(new CustomEvent('remove', { detail: { key: it.key } }))}>${icon('x')}</button>` : nothing}</td>` : nothing}
      </tr>`)}</tbody>
    </table>`;
  }

  render() {
    if (this.table) return this.items.length === 1 ? html`<p class="kit-legend-line">${this.#stats(this.items[0], true)}</p>` : this.#rows();
    return html`<ul class="kit-legend-list" aria-label=${this.label || tr('label')}>${this.items.map((it) =>
      html`<li class="kit-legend-item">${this.#name(it)}${this.#stats(it)}</li>`)}</ul>`;
  }
}
customElements.define('cd-legend', CdLegend);
