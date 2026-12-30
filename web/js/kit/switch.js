// @ts-check
// <cd-switch>: an on/off switch with its text beside it.

import { CdControl } from './control.js';
import { html, live, nothing } from '../base/lit.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.switch', {
  about: 'About {name}',
});

/**
 * A checkbox that screen readers call a switch ("on" or "off"); Space toggles it,
 * and so does a click on its text. The text beside it is `text`, else the label.
 * In a <cd-form> row (`layout="row"`) the label stands in the first column and
 * only `text` beside the switch. `change` tells listeners on the element;
 * `checked` is the new state.
 */
export class CdSwitch extends CdControl {
  static properties = {
    checked: { type: Boolean, reflect: true },
    text: {},
  };

  constructor() {
    super();
    this.checked = false;
    this.text = '';
  }

  /** @param {Event} e */
  #changed(e) {
    e.stopPropagation();
    this.checked = /** @type {HTMLInputElement} */ (e.target).checked;
    this.emit('change');
  }

  render() {
    const row = this.layout === 'row';
    const beside = this.text || (row || this.hideLabel ? '' : this.label);
    // Beside the switch, the label is the switch's own; aria-label only when nothing names it.
    // With the label hidden, the text beside it ("On") doesn't name it.
    const named = !this.hideLabel && (beside || (row && this.label));
    const input = html`<input type="checkbox" class="switch" role="switch" id=${this.controlId}
      .checked=${live(this.checked)} ?disabled=${this.disabled}
      aria-label=${named ? nothing : this.label || nothing} aria-describedby=${this.describedBy()}
      @change=${(/** @type {Event} */ e) => this.#changed(e)}>`;
    const tip = !row && this.longHelp ? html`<cd-help label=${t('about', { name: this.label })} .text=${this.help}></cd-help>` : nothing;
    const line = html`<span class="switch-line"><label class="switch-row">${input}${beside ? html`<span>${beside}</span>` : nothing}</label>${tip}</span>`;
    return row ? this.frame(line) : html`${line}${this.under()}`;
  }
}
customElements.define('cd-switch', CdSwitch);
