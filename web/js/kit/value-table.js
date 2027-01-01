// @ts-check
// <cd-value-table>: live values in groups, each with its minimum, average and
// maximum and a line of its recent history; alike values can fold into one
// summary row, and each row can have a pin. Sensors are its first use.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { messages } from '../lib/i18n.js';
import { unitText } from '../lib/format.js';
import { copyName, copyValue, setActions } from './menu.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.value-table', {
  name: 'Name',
  trend: 'Last minute',
  value: 'Value',
  min: 'Min',
  avg: 'Avg',
  max: 'Max',
  // A row's pin button: it keeps the value at the top.
  pin: 'Pin',
  pinRow: 'Pin {label}',
  // The context menu of a row.
  pinIt: 'Pin to the top',
  unpin: 'Unpin',
  showAll: 'Show its readings',
  hideAll: 'Hide its readings',
  fold: 'Fold',
  unfold: 'Unfold',
});

/** The last `size` values of something, oldest first. */
export class Trend {
  /**
   * @param {number} [size]
   * @param {number} [floor] The least span its line shows, so noise stays small
   *   (a wobble of a degree is no mountain); 0: the values' own span.
   */
  constructor(size = 60, floor = 0) {
    this.buf = new Float32Array(size);
    this.size = size;
    this.floor = floor;
    /** How many values it holds. */
    this.count = 0;
    this.next = 0;
    /** Changes with every value, so a drawing of it knows when it is stale. */
    this.version = 0;
  }

  /** @param {number} v */
  push(v) {
    this.buf[this.next] = v;
    this.next = (this.next + 1) % this.size;
    this.count = Math.min(this.size, this.count + 1);
    this.version++;
  }

  /** The k-th oldest value. @param {number} k */
  at(k) {
    return this.buf[(this.next - this.count + k + this.size) % this.size];
  }
}

/** @typedef {{ version: number, line: string, area: string }} TrendPaths */
const NO_PATHS = { version: -1, line: '', area: '' };
/** @type {WeakMap<Trend, TrendPaths>} */
const drawn = new WeakMap();

/**
 * The least span of a trend's line by the unit of its values (Trend's `floor`).
 * @type {Readonly<Record<string, number>>}
 */
export const TREND_FLOOR = Object.freeze({ '°C': 4, RPM: 200, '%': 10, W: 20, MHz: 200, V: 0.1, A: 1, GB: 1, fps: 10 });

/**
 * The line (and the area under it) of a trend in a 100 × 22 box, newest at the
 * right edge, from eight values on; at least the trend's `floor` tall around
 * its values (not below 0 for values that never are). Drawn again only when
 * the trend took a value.
 * @param {Trend | null | undefined} t
 */
export function trendPaths(t) {
  if (!t || t.count < 8) return NO_PATHS;
  const hit = drawn.get(t);
  if (hit && hit.version === t.version) return hit;
  let lo = Infinity, hi = -Infinity;
  for (let k = 0; k < t.count; k++) { const v = t.at(k); if (v < lo) lo = v; if (v > hi) hi = v; }
  if (t.floor && hi - lo < t.floor) {
    const positive = lo >= 0;
    lo = (lo + hi) / 2 - t.floor / 2;
    if (positive && lo < 0) lo = 0;
    hi = lo + t.floor;
  }
  const span = hi - lo || Math.max(1, Math.abs(hi) * 0.1);
  const flat = hi === lo;
  const x0 = 100 - ((t.count - 1) / (t.size - 1)) * 100;
  let d = '';
  for (let k = 0; k < t.count; k++) {
    const x = x0 + (k / (t.size - 1)) * 100;
    const y = flat ? 11 : 20 - ((t.at(k) - lo) / span) * 18;
    d += `${k ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`;
  }
  const out = { version: t.version, line: d, area: `${d}L100 22L${x0.toFixed(1)} 22Z` };
  drawn.set(t, out);
  return out;
}

/** A row's class: indented as a summary row's member, marked. @param {ValueRow} r */
const rowClass = (r) => `${r.member ? 'kit-vt-member' : ''}${r.mark ? ' kit-vt-mark' : ''}`;

/**
 * @typedef {object} ValueRow
 * @property {string} key
 * @property {string} label
 * @property {string} [title] Shown on hover over the label.
 * @property {string} [source] Where the value comes from, quiet after the label ("NVML").
 * @property {string} value Formatted, without the unit.
 * @property {string} [unit]
 * @property {string} [min]
 * @property {string} [avg]
 * @property {string} [max]
 * @property {Trend | null} [trend]
 * @property {boolean} [pinned] With `pinnable`: the row has a pin, pressed or not.
 * @property {{ open: boolean, count: number }} [set] A summary row of `count`
 *   alike values: its label is a button that sends `set-toggle`.
 * @property {boolean} [member] A row of an open summary row's values (indented).
 * @property {boolean} [mark] Marked for a moment: the row a search result opened.
 *
 * @typedef {object} ValueGroup
 * @property {string} key
 * @property {string} heading
 * @property {string} [icon]
 * @property {number} [count] Shown after the heading (the rows by default).
 * @property {boolean} [collapsed] Shows the heading only.
 * @property {ValueRow[]} rows
 */

/**
 * A table: the name of each value, the value now with its unit, its minimum,
 * average and maximum, and its trend. Groups start with a heading row; with
 * `collapsible` the heading is a button that sends `group-toggle` (detail:
 * `{ key, collapsed }`, the state asked for); the owner keeps the state and
 * passes it back in `groups`. On a narrow table the trend goes first, then the
 * minimum and average (container queries on the element's container).
 *
 * A row with `set` sums up alike values: its label is a button that sends
 * `set-toggle` (detail: `{ key, open }`, the state asked for); the owner puts
 * the values after it (`member`) while it is open. With `pinnable`, a row with
 * `pinned` has a pin button at its end that sends `pin` (detail:
 * `{ key, pinned }`, the state asked for). Both are 44 px targets on a touch
 * screen.
 *
 * A right click on a row (kit/menu.js) shows its menu: pin or unpin it, copy
 * its name or value; a summary row shows or hides its readings; a group's
 * heading folds it. One menu for the whole table, which finds the row by
 * where it stands, so the rows carry nothing more (the Monitor's bench).
 */
export class CdValueTable extends CdElement {
  static properties = {
    groups: { attribute: false },
    caption: {},
    nameLabel: { attribute: 'name-label' },
    trendLabel: { attribute: 'trend-label' },
    collapsible: { type: Boolean },
    pinnable: { type: Boolean },
    more: { attribute: false },
  };

  constructor() {
    super();
    /** @type {ValueGroup[]} */
    this.groups = [];
    /** Names the table for screen readers. */
    this.caption = '';
    this.nameLabel = t('name');
    this.trendLabel = t('trend');
    this.collapsible = false;
    this.pinnable = false;
    /**
     * More items for a row's menu, after its own (its key): the Monitor's
     * "Belongs to" of the row's source.
     * @type {((key: string) => import('./menu.js').MenuItem[]) | null}
     */
    this.more = null;
    setActions(this, {
      name: (target) => {
        const at = this.#at(target);
        return (at?.row ? at.row.label : at?.group.heading) ?? '';
      },
      items: (target) => this.#menu(target),
    });
  }

  /**
   * The group and row a right-clicked element is in: the n-th <tbody> is the
   * n-th group, and its rows after the heading are the group's rows in order.
   * @param {Element | undefined} target
   * @returns {{ group: ValueGroup, row: ValueRow | null } | null}
   */
  #at(target) {
    const tr = target?.closest('tr');
    const body = tr?.parentElement;
    if (!tr || !body || body.localName !== 'tbody' || !this.contains(body)) return null;
    const group = this.groups[[...this.querySelectorAll(':scope > table > tbody')].indexOf(/** @type {HTMLTableSectionElement} */ (body))];
    if (!group) return null;
    if (tr.matches('.kit-vt-group')) return { group, row: null };
    const rows = [.../** @type {HTMLTableSectionElement} */ (body).rows].filter((r) => !r.matches('.kit-vt-group'));
    return { group, row: group.rows[rows.indexOf(/** @type {HTMLTableRowElement} */ (tr))] ?? null };
  }

  /** A row's menu, or a group heading's. @param {Element | undefined} target @returns {import('./menu.js').MenuItem[]} */
  #menu(target) {
    const at = this.#at(target);
    if (!at) return [];
    const { group: g, row: r } = at;
    if (!r) {
      return this.collapsible ? [{ label: g.collapsed ? t('unfold') : t('fold'), icon: g.collapsed ? 'down' : 'up', run: () => this.#toggle(g) }] : [];
    }
    const value = `${r.value}${r.unit ? ` ${unitText(r.unit)}` : ''}`;
    /** @type {import('./menu.js').MenuItem[]} */
    const items = [];
    if (r.set) items.push({ label: r.set.open ? t('hideAll') : t('showAll'), icon: 'chev', run: () => this.#emit('set-toggle', { key: r.key, open: !r.set?.open }) });
    if (this.pinnable && r.pinned !== undefined) items.push({ label: r.pinned ? t('unpin') : t('pinIt'), icon: 'pin', run: () => this.#emit('pin', { key: r.key, pinned: !r.pinned }) });
    items.push(copyName(r.label), copyValue(value));
    const more = this.more?.(r.key) ?? [];
    if (more.length) items.push({ separator: true }, ...more);
    return items;
  }

  /** @param {ValueGroup} g */
  #toggle(g) {
    this.dispatchEvent(new CustomEvent('group-toggle', { detail: { key: g.key, collapsed: !g.collapsed } }));
  }

  /** @param {string} type @param {Record<string, unknown>} detail */
  #emit(type, detail) {
    this.dispatchEvent(new CustomEvent(type, { detail }));
  }

  /** @param {ValueGroup} g */
  #head(g) {
    if (!g.heading) return nothing;
    const count = g.count ?? g.rows.length;
    // A space between the name and the count (the flex box doesn't show it): "Temperatures 4", not "Temperatures4".
    const inner = html`${g.icon ? icon(g.icon) : nothing}<span>${g.heading}</span> <span class="count">${count}</span>`;
    return html`<tr class="kit-vt-group"><th scope="rowgroup" colspan=${this.pinnable ? '7' : '6'}>${this.collapsible
      ? html`<button type="button" class="kit-vt-toggle" aria-expanded=${g.collapsed ? 'false' : 'true'} @click=${() => this.#toggle(g)}>${icon('chev', 'chev')}${inner}</button>`
      : html`<span class="kit-vt-heading">${inner}</span>`}</th></tr>`;
  }

  /** @param {ValueRow} r */
  #row(r) {
    const p = trendPaths(r.trend);
    // One template per kind of row, with no parts inside the cells but the values: a
    // part costs each row its markers and an update (the Monitor's bench). The pin
    // is drawn by CSS (kit.css): an icon's <use> in each of 400 rows took 50 ms more
    // to open the page.
    const unit = r.unit ? html`<span class="unit">${unitText(r.unit)}</span>` : nothing;
    if (r.set) {
      return html`<tr class="kit-vt-sum"><th scope="row" title=${r.title || nothing}><button type="button" class="kit-vt-set" aria-expanded=${r.set.open ? 'true' : 'false'}
        @click=${() => this.#emit('set-toggle', { key: r.key, open: !r.set?.open })}><svg class="i chev" aria-hidden="true"><use href="#i-chev"></use></svg><span class="kit-vt-set-label">${r.label}</span>${r.source ? html`<span class="kit-vt-src">${r.source}</span>` : nothing} <span class="count">${r.set.count}</span></button></th><td class="num val">${r.value}${unit}</td><td class="num mm kit-vt-min">${r.min ?? ''}</td><td class="num mm kit-vt-avg">${r.avg ?? ''}</td><td class="num mm">${r.max ?? ''}</td><td class="kit-vt-trend"><svg class="spark" viewBox="0 0 100 22" preserveAspectRatio="none" aria-hidden="true"><path class="area" d=${p.area}></path><path d=${p.line}></path></svg></td>${this.pinnable ? html`<td class="kit-vt-pin-cell"></td>` : nothing}</tr>`;
    }
    if (this.pinnable && r.pinned !== undefined) {
      return html`<tr class=${rowClass(r)}><th scope="row" title=${r.title || nothing}>${r.label}${r.source ? html`<span class="kit-vt-src">${r.source}</span>` : nothing}</th><td class="num val">${r.value}${unit}</td><td class="num mm kit-vt-min">${r.min ?? ''}</td><td class="num mm kit-vt-avg">${r.avg ?? ''}</td><td class="num mm">${r.max ?? ''}</td><td class="kit-vt-trend"><svg class="spark" viewBox="0 0 100 22" preserveAspectRatio="none" aria-hidden="true"><path class="area" d=${p.area}></path><path d=${p.line}></path></svg></td><td class="kit-vt-pin-cell"><button type="button" class="kit-vt-pin" title=${t('pin')} aria-label=${t('pinRow', { label: r.label })} aria-pressed=${r.pinned ? 'true' : 'false'}
        @click=${() => this.#emit('pin', { key: r.key, pinned: !r.pinned })}></button></td></tr>`;
    }
    return html`<tr class=${rowClass(r)}><th scope="row" title=${r.title || nothing}>${r.label}${r.source ? html`<span class="kit-vt-src">${r.source}</span>` : nothing}</th><td class="num val">${r.value}${unit}</td><td class="num mm kit-vt-min">${r.min ?? ''}</td><td class="num mm kit-vt-avg">${r.avg ?? ''}</td><td class="num mm">${r.max ?? ''}</td><td class="kit-vt-trend"><svg class="spark" viewBox="0 0 100 22" preserveAspectRatio="none" aria-hidden="true"><path class="area" d=${p.area}></path><path d=${p.line}></path></svg></td>${this.pinnable ? html`<td class="kit-vt-pin-cell"></td>` : nothing}</tr>`;
  }

  render() {
    return html`<table class="kit-vt">
      ${this.caption ? html`<caption class="vh">${this.caption}</caption>` : nothing}
      <thead><tr><th scope="col">${this.nameLabel}</th><th scope="col" class="num">${t('value')}</th><th scope="col" class="num kit-vt-min">${t('min')}</th><th scope="col" class="num kit-vt-avg">${t('avg')}</th><th scope="col" class="num">${t('max')}</th><th scope="col" class="kit-vt-trend">${this.trendLabel}</th>${this.pinnable ? html`<th scope="col" class="kit-vt-pin-cell"><span class="vh">${t('pin')}</span></th>` : nothing}</tr></thead>
      ${repeat(this.groups, (g) => g.key, (g) => html`<tbody>${this.#head(g)}${g.collapsed ? nothing : repeat(g.rows, (r) => r.key, (r) => this.#row(r))}</tbody>`)}
    </table>`;
  }
}
customElements.define('cd-value-table', CdValueTable);
