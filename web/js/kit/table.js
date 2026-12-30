// @ts-check
// <cd-table>: rows of values under column headings that sort, a header that
// stays while the rows scroll, and a picker of the columns to show. Monitor's
// Table view (every reading, as in HWiNFO) is its first use.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import './checkbox.js';
import { messages } from '../lib/i18n.js';

/** The table's words, in one place for translating. */
const t = messages('shell.kit.table', {
  columns: 'Columns',
  empty: 'Nothing to show',
  sortedDown: 'sorted by {name}, descending',
  sortedUp: 'sorted by {name}, ascending',
});

/**
 * A column. `value(row)` gives what it sorts by (the row's `key` field by
 * default), `cell(row)` what it shows (that value by default). `align: 'end'`
 * puts numbers at the right; `sortable: false` keeps its heading still;
 * `hidden` starts it hidden; `fixed` keeps it out of the picker (always shown).
 * @template T
 * @typedef {{
 *   key: string, label: string, align?: 'start' | 'end', sortable?: boolean, hidden?: boolean, fixed?: boolean,
 *   value?: (row: T) => unknown, cell?: (row: T) => unknown,
 * }} TableColumn
 */

let ids = 0;
const collator = new Intl.Collator('en-US', { numeric: true, sensitivity: 'base' });

/** @param {unknown} a @param {unknown} b */
function compare(a, b) {
  const na = a === null || a === undefined || (typeof a === 'number' && Number.isNaN(a));
  const nb = b === null || b === undefined || (typeof b === 'number' && Number.isNaN(b));
  // Rows without a value go last, whichever way it sorts.
  if (na || nb) return na === nb ? 0 : na ? 1 : -1;
  if (typeof a === 'number' && typeof b === 'number') return a - b;
  return collator.compare(String(a), String(b));
}

/**
 * A table of `rows` in `columns` (TableColumn), named `label`. A click on a
 * sortable heading sorts by it, a second the other way; `sort` and `dir`
 * ("asc", "desc") hold the order and `sort` (event, { key, dir }) says when the
 * heading changed it. `rowKey(row)` keeps each row's element (the `key` field
 * by default). The first column names the row (a row heading).
 *
 * The rows scroll under a header that stays (`height`, px, caps the table's
 * height; else the page scrolls); with `pin-first` the first column stays too
 * while it scrolls sideways. With `picker` a "Columns" button shows check boxes
 * for the columns that may be hidden; `columns` (event, { hidden }) says what
 * was picked, for the owner to keep. `empty` is said when there are no rows.
 * @template T
 */
export class CdTable extends CdElement {
  static properties = {
    columns: { attribute: false },
    rows: { attribute: false },
    rowKey: { attribute: false },
    label: {},
    sort: {},
    dir: {},
    picker: { type: Boolean },
    height: { type: Number },
    pinFirst: { type: Boolean, attribute: 'pin-first', reflect: true },
    empty: {},
    open: { state: true },
  };

  #id = `kit-table-${++ids}`;
  /** @type {Map<string, boolean>} What the picker hid or showed, by key. */
  #picked = new Map();

  constructor() {
    super();
    /** @type {TableColumn<T>[]} */
    this.columns = [];
    /** @type {T[]} */
    this.rows = [];
    /** @type {(row: T, i: number) => unknown} */
    this.rowKey = (row, i) => /** @type {{ key?: unknown }} */ (row)?.key ?? i;
    this.label = '';
    this.sort = '';
    /** @type {'asc' | 'desc'} */
    this.dir = 'asc';
    this.picker = false;
    this.height = 0;
    this.pinFirst = false;
    this.empty = t('empty');
    this.open = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'table';
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (changed.has('height')) {
      if (this.height > 0) this.style.setProperty('--kit-table-height', `${this.height}px`);
      else this.style.removeProperty('--kit-table-height');
    }
  }

  /** @param {TableColumn<T>} c */
  #hidden(c) {
    return !c.fixed && (this.#picked.get(c.key) ?? !!c.hidden);
  }

  /** @param {TableColumn<T>} c */
  #sortBy(c) {
    const dir = this.sort === c.key && this.dir === 'asc' ? 'desc' : 'asc';
    this.sort = c.key;
    this.dir = dir;
    this.dispatchEvent(new CustomEvent('sort', { detail: { key: c.key, dir } }));
  }

  /** @param {TableColumn<T>} c @param {boolean} shown */
  #pick(c, shown) {
    this.#picked.set(c.key, !shown);
    this.requestUpdate();
    this.dispatchEvent(new CustomEvent('columns', { detail: { hidden: this.columns.filter((x) => this.#hidden(x)).map((x) => x.key) } }));
  }

  /** @param {TableColumn<T>} c @param {T} row */
  #value(c, row) {
    return c.value ? c.value(row) : /** @type {Record<string, unknown>} */ (row)?.[c.key];
  }

  /** The rows in the order asked for (as given when unsorted), each with its key. */
  #sorted() {
    const c = this.columns.find((x) => x.key === this.sort && x.sortable !== false);
    const list = this.rows.map((row, i) => ({ row, key: this.rowKey(row, i), i, v: c ? this.#value(c, row) : null }));
    if (!c) return list;
    const sign = this.dir === 'desc' ? -1 : 1;
    // Sorted with the values taken once; equal rows keep their order.
    return list.sort((a, b) => {
      const r = compare(a.v, b.v);
      const nulls = a.v === null || a.v === undefined || b.v === null || b.v === undefined;
      return (nulls ? r : r * sign) || a.i - b.i;
    });
  }

  render() {
    const cols = this.columns.filter((c) => !this.#hidden(c));
    const rows = this.#sorted();
    const by = this.columns.find((c) => c.key === this.sort);
    const pick = this.columns.filter((c) => !c.fixed);
    return html`${this.picker ? html`<div class="kit-table-tools">
        <button type="button" class="kit-table-pick" aria-expanded=${this.open ? 'true' : 'false'} aria-controls=${`${this.#id}-cols`}
          @click=${() => { this.open = !this.open; }}>${icon('layers')}<span>${t('columns')}</span></button>
      </div>
      <fieldset class="kit-table-picker" id=${`${this.#id}-cols`} ?hidden=${!this.open}>
        <legend class="vh">${t('columns')}</legend>
        ${pick.map((c) => html`<cd-checkbox label=${c.label} ?checked=${!this.#hidden(c)}
          @change=${(/** @type {Event} */ e) => this.#pick(c, /** @type {HTMLInputElement} */ (e.currentTarget).checked)}></cd-checkbox>`)}
      </fieldset>` : nothing}
      <div class="kit-table-scroll" role="region" aria-label=${this.label || nothing} tabindex="0">
        <table class="kit-table">
          <caption class="vh">${this.label}${by ? `, ${t(this.dir === 'desc' ? 'sortedDown' : 'sortedUp', { name: by.label })}` : ''}</caption>
          <thead><tr>${cols.map((c) => {
            const on = c.key === this.sort;
            return html`<th scope="col" class=${c.align === 'end' ? 'num' : nothing} aria-sort=${on ? (this.dir === 'desc' ? 'descending' : 'ascending') : nothing}>${c.sortable === false
              ? c.label
              : html`<button type="button" class="kit-table-sort" @click=${() => this.#sortBy(c)}>${c.label}${icon(on && this.dir === 'desc' ? 'down' : 'up', on ? 'kit-table-dir' : 'kit-table-dir off')}</button>`}</th>`;
          })}</tr></thead>
          <tbody>${repeat(rows, (x) => x.key, ({ row }) => html`<tr data-part="table-row">${cols.map((c, i) => {
            const v = c.cell ? c.cell(row) : this.#value(c, row);
            const cls = c.align === 'end' ? 'num' : nothing;
            return i === 0 ? html`<th scope="row" class=${cls}>${v ?? ''}</th>` : html`<td class=${cls}>${v ?? ''}</td>`;
          })}</tr>`)}</tbody>
        </table>
        ${rows.length ? nothing : html`<p class="kit-table-empty">${this.empty}</p>`}
      </div>`;
  }
}
customElements.define('cd-table', CdTable);
