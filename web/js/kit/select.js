// @ts-check
// <cd-select>: a dropdown list.

import { CdControl } from './control.js';
import { html, nothing, repeat } from '../base/lit.js';
import { icon } from '../base/element.js';
import { humanize } from '../lib/format.js';
import { onSelectCommit } from '../ui.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.select', {
  // A value that isn't among the options.
  unknown: '{value} (unknown)',
});

/**
 * A choice in a list: `{ value, label, disabled, group }` (options with the same
 * group stand together under its name), or a plain value, shown humanised.
 * @typedef {{ value: string | number, label?: string, disabled?: boolean, group?: string } | string | number} SelectOption
 */

/**
 * The browser's own list, so it works with the keyboard, screen readers and touch
 * as every list does. A choice made with the mouse counts at once; arrow-key steps
 * through the closed list count on Enter, on leaving it, or `settle` ms after the
 * last step (`settle` < 0: only Enter or leaving), and Escape puts the last choice
 * back (ui.js, onSelectCommit: WebView2 fires `change` at every step). `change`
 * tells listeners on the element once a choice counts; `value` is the choice.
 *
 * A value that isn't among the options shows as "… (unknown)", so it isn't
 * replaced without the user choosing.
 */
export class CdSelect extends CdControl {
  static properties = {
    options: { attribute: false },
    value: {},
    settle: { type: Number },
    small: { type: Boolean },
  };

  constructor() {
    super();
    /** @type {SelectOption[]} */
    this.options = [];
    /** @type {string} */
    this.value = '';
    this.settle = 300;
    this.small = false;
  }

  firstUpdated() {
    const sel = /** @type {HTMLSelectElement} */ (this.control);
    onSelectCommit(sel, (v) => {
      this.value = v;
      this.emit('change');
    }, { settle: this.settle >= 0 ? this.settle : null });
    // Its own `change` events stay inside; the element sends one when a choice counts.
    sel.addEventListener('change', (e) => e.stopPropagation());
  }

  /**
   * The list shows `value` once its options are in. Lit sets the select's value
   * before it renders the options inside, so a value whose option changes in the
   * same update (a placeholder option that becomes the real one) would show none.
   * @param {Map<string, unknown>} changed
   */
  updated(changed) {
    const sel = /** @type {HTMLSelectElement | null} */ (this.control);
    const value = String(this.value ?? '');
    if (sel && (changed.has('options') || changed.has('value')) && sel.value !== value) sel.value = value;
  }

  render() {
    const value = String(this.value ?? '');
    const opts = this.options.map((o) => (typeof o === 'object' ? { ...o, value: String(o.value) } : { value: String(o), label: humanize(String(o)) }));
    const known = opts.some((o) => o.value === value);
    const option = (/** @type {{ value: string, label?: string, disabled?: boolean }} */ o) => html`<option value=${o.value} ?selected=${o.value === value} ?disabled=${!!o.disabled}>${o.label ?? o.value}</option>`;
    /** @type {{ group: string | undefined, list: typeof opts }[]} */
    const groups = [];
    for (const o of opts) {
      const last = groups.at(-1);
      if (last && last.group === o.group) last.list.push(o);
      else groups.push({ group: o.group, list: [o] });
    }
    return this.frame(html`<span class="kit-select"><select id=${this.controlId} class=${this.small ? 'compact' : nothing} ?disabled=${this.disabled}
      .value=${value} aria-label=${this.nameAttr()} aria-describedby=${this.describedBy()}
      aria-invalid=${this.error ? 'true' : nothing}>
      ${repeat(groups, (g, i) => `${i}:${g.group ?? ''}`, (g) => (g.group ? html`<optgroup label=${g.group}>${g.list.map(option)}</optgroup>` : g.list.map(option)))}
      ${known || value === '' ? nothing : html`<option value=${value} selected>${t('unknown', { value })}</option>`}
    </select>${icon('chev')}</span>`);
  }
}
customElements.define('cd-select', CdSelect);
