// @ts-check
// <cd-segmented>: a few choices side by side, one of them chosen.

import { CdControl, revealSideways } from './control.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { icon } from '../base/element.js';

/**
 * Radio buttons drawn as one segmented control: Tab reaches the chosen one, the
 * arrow keys choose another, and screen readers read a group of radio buttons
 * named by `label`. Options: `{ value, label, title, icon, disabled }`. `change`
 * tells listeners on the element; `value` is the choice.
 *
 * In one line that scrolls sideways when it doesn't fit, the chosen one kept
 * in view; 44 px targets on a touch screen (css/kit/segmented.css).
 */
export class CdSegmented extends CdControl {
  static properties = {
    options: { attribute: false },
    value: {},
    small: { type: Boolean },
  };

  constructor() {
    super();
    /** @type {{ value: string, label: string, title?: string, icon?: string, disabled?: boolean }[]} */
    this.options = [];
    /** @type {string} */
    this.value = '';
    this.small = false;
  }

  /** @param {string} value @param {Event} e */
  #pick(value, e) {
    e.stopPropagation();
    if (!(/** @type {HTMLInputElement} */ (e.target).checked)) return;
    this.value = value;
    this.emit('change');
  }

  render() {
    return this.frame(html`<div class=${this.small ? 'seg sm' : 'seg'} role="radiogroup" id=${this.controlId}
      aria-label=${this.label || nothing} aria-describedby=${this.describedBy()}>
      ${repeat(this.options, (o) => o.value, (o) => html`<label title=${o.title || nothing}>
        <input type="radio" name=${this.controlId} value=${o.value} .checked=${live(String(o.value) === String(this.value))}
          ?disabled=${this.disabled || !!o.disabled} @change=${(/** @type {Event} */ e) => this.#pick(o.value, e)}>
        <span>${o.icon ? icon(o.icon) : nothing}<span class="seg-text">${o.label}</span></span>
      </label>`)}
    </div>`);
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    if (changed.has('value') || changed.has('options')) {
      revealSideways(this.querySelector('.seg'), this.querySelector('.seg input:checked')?.parentElement);
    }
  }

  /** A group has no single field to point a <label> at: the label names the group. */
  frame(/** @type {unknown} */ control) {
    return super.frame(control, { labelFor: false });
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    /** @type {HTMLInputElement | null} */ (this.querySelector('input:checked') || this.querySelector('input:not(:disabled)'))?.focus(opts);
  }
}
customElements.define('cd-segmented', CdSegmented);
