// @ts-check
// <cd-checkbox>: one of several things to tick.

import { CdControl } from './control.js';
import { icon } from '../base/element.js';
import { html, live, nothing } from '../base/lit.js';

/**
 * A check box with its label beside it (and an icon before the label, if
 * `icon`). Several in a <cd-stack> make a list to tick. `change` tells listeners
 * on the element; `checked` is the new state.
 */
export class CdCheckbox extends CdControl {
  static properties = {
    checked: { type: Boolean, reflect: true },
    icon: {},
  };

  constructor() {
    super();
    this.checked = false;
    this.icon = '';
  }

  /** @param {Event} e */
  #changed(e) {
    e.stopPropagation();
    this.checked = /** @type {HTMLInputElement} */ (e.target).checked;
    this.emit('change');
  }

  render() {
    return html`<label class="kit-check"><input type="checkbox" id=${this.controlId} .checked=${live(this.checked)} ?disabled=${this.disabled}
      aria-label=${this.nameAttr()} aria-describedby=${this.describedBy()} @change=${(/** @type {Event} */ e) => this.#changed(e)}>${this.icon
      ? icon(this.icon) : nothing}${this.hideLabel ? nothing : html`<span>${this.label}</span>`}</label>${this.under()}`;
  }
}
customElements.define('cd-checkbox', CdCheckbox);
