// @ts-check
// <cd-status-chips>: the row of status chips on top of the overview: the alert
// that is on, then the CPU and GPU temperatures, the cooling preset, the
// lighting profile, the game running. Each chip opens its page.
//
//   <cd-status-chips label="Status" .chips=${[
//     { key: 'alert', icon: 'warn', label: 'Coolant', value: '41 °C', tone: 'bad', href: '#/monitor/alerts' },
//     { key: 'cpu', icon: 's-temperature', label: 'CPU', value: '54 °C', href: '#/monitor' },
//   ]}></cd-status-chips>
//
// API
// - `chips`: `{ key, label, value?, icon?, tone?, href?, run? }`. `href` makes the
//   chip a link, `run` a button, neither a plain chip. `tone` ("ok", "warn",
//   "bad") colours it, and screen readers hear "Alert" or "Warning" first.
// - Chips that warn come first, "bad" before "warn"; the others keep their order.
// - `label`: what the row is, for screen readers ("Status").
// - A row narrower than its chips scrolls sideways; it never wraps.
//
// The row is a list; each chip carries data-part="status-chip". The values
// change every second, so the row is no live region: alerts are told elsewhere
// (a banner, a notification).

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { messages } from '../lib/i18n.js';

/** The words it says, in one place for translations. */
const t = messages('shell.kit.status-chips', {
  label: 'Status',
  toneBad: 'Alert',
  toneWarn: 'Warning',
});

/** @typedef {{ key: string, label: string, value?: string, icon?: string, tone?: '' | 'ok' | 'warn' | 'bad', href?: string, run?: () => void }} Chip */

const RANK = /** @type {Record<string, number>} */ ({ bad: 0, warn: 1 });

/**
 * Chips that warn first ("bad", then "warn"), the others in the order given.
 * @param {Chip[]} chips
 */
export const alertFirst = (chips) => chips.map((c, i) => ({ c, i }))
  .sort((a, b) => (RANK[a.c.tone ?? ''] ?? 2) - (RANK[b.c.tone ?? ''] ?? 2) || a.i - b.i)
  .map(({ c }) => c);

export class CdStatusChips extends CdElement {
  static properties = {
    chips: { attribute: false },
    label: {},
  };

  constructor() {
    super();
    /** @type {Chip[]} */
    this.chips = [];
    this.label = t('label');
  }

  /** @param {Chip} c */
  #chip(c) {
    const tone = c.tone || nothing;
    const said = c.tone === 'bad' ? t('toneBad') : c.tone === 'warn' ? t('toneWarn') : '';
    // The space between label and value is for screen readers ("CPU 54 °C"); the gap draws it.
    const inside = html`${said ? html`<span class="vh">${said}: </span>` : nothing}${c.icon ? icon(c.icon) : nothing}<span class="kit-chip-label">${c.label}</span>${c.value
      ? html` <span class="kit-chip-value">${c.value}</span>` : nothing}`;
    if (c.href) return html`<a class="kit-chip" data-part="status-chip" data-tone=${tone} href=${c.href}>${inside}</a>`;
    if (c.run) return html`<button type="button" class="kit-chip" data-part="status-chip" data-tone=${tone} @click=${() => c.run?.()}>${inside}</button>`;
    return html`<span class="kit-chip" data-part="status-chip" data-tone=${tone}>${inside}</span>`;
  }

  render() {
    return html`<ul class="kit-chips" role="list" aria-label=${this.label || t('label')}>${repeat(alertFirst(this.chips ?? []), (c) => c.key,
      (c) => html`<li>${this.#chip(c)}</li>`)}</ul>`;
  }
}
customElements.define('cd-status-chips', CdStatusChips);
