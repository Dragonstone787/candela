// @ts-check
// <cd-field>: a text, number or search field.

import { CdControl } from './control.js';
import { html, nothing } from '../base/lit.js';
import { icon } from '../base/element.js';

/**
 * `type`: "text" (the default), "number" or "search" (with a magnifier, and
 * Escape empties it).
 *
 * Text: `input` tells listeners on the element at every keystroke, `change` once
 * the text counts (Enter or leaving the field); `value` is the text, or null
 * when `nullable` and it is empty.
 *
 * Number: the value counts on Enter or on leaving the field, clamped to `min` and
 * `max` (and rounded with `integer`); text that isn't a number puts the value
 * before back. `value` is a number, or null when `nullable` and it is empty.
 * `unit` names the unit after the field.
 *
 * `size`: "s" (a short number), "m" or "l" (the width it takes), else the width
 * of the space it stands in.
 */
export class CdField extends CdControl {
  static properties = {
    type: {},
    value: {},
    placeholder: {},
    min: { type: Number },
    max: { type: Number },
    step: {},
    integer: { type: Boolean },
    nullable: { type: Boolean },
    maxlength: { type: Number },
    unit: {},
    size: {},
    required: { type: Boolean },
  };

  constructor() {
    super();
    /** @type {'text' | 'number' | 'search'} */
    this.type = 'text';
    /** @type {string | number | null} */
    this.value = '';
    this.placeholder = '';
    /** @type {number | undefined} */
    this.min = undefined;
    /** @type {number | undefined} */
    this.max = undefined;
    /** @type {string | number} */
    this.step = 'any';
    this.integer = false;
    this.nullable = false;
    /** @type {number | undefined} */
    this.maxlength = undefined;
    this.unit = '';
    /** @type {'' | 's' | 'm' | 'l'} */
    this.size = '';
    this.required = false;
  }

  /** @param {Event} e */
  #input(e) {
    e.stopPropagation();
    if (this.type === 'number') return;
    const text = /** @type {HTMLInputElement} */ (e.target).value;
    this.value = this.nullable && text.trim() === '' ? null : text;
    this.emit('input');
  }

  /** @param {Event} e */
  #change(e) {
    e.stopPropagation();
    const input = /** @type {HTMLInputElement} */ (e.target);
    if (this.type !== 'number') {
      this.value = this.nullable && input.value.trim() === '' ? null : input.value;
      this.emit('change');
      return;
    }
    if (input.value === '' && this.nullable) {
      this.value = null;
    } else {
      let v = Number(input.value);
      if (input.value === '' || !Number.isFinite(v)) {
        input.value = this.value == null ? '' : String(this.value);
        return;
      }
      if (this.min != null) v = Math.max(this.min, v);
      if (this.max != null) v = Math.min(this.max, v);
      if (this.integer) v = Math.round(v);
      this.value = v;
      // The field shows what counted, also when that equals the value before.
      input.value = String(v);
    }
    this.emit('input');
    this.emit('change');
  }

  /** @param {KeyboardEvent} e */
  #key(e) {
    if (e.key !== 'Escape' || this.type !== 'search') return;
    const input = /** @type {HTMLInputElement} */ (e.target);
    if (!input.value) return;
    // The search field empties; Escape doesn't also close the dialog around it.
    e.preventDefault();
    e.stopPropagation();
    input.value = '';
    this.value = this.nullable ? null : '';
    this.emit('input');
    this.emit('change');
  }

  render() {
    const number = this.type === 'number';
    const shown = this.value == null ? '' : String(this.value);
    const input = html`<input id=${this.controlId} type=${this.type} .value=${shown}
      class=${this.size ? `w-${this.size}` : nothing}
      placeholder=${this.placeholder || nothing}
      min=${number && this.min != null ? this.min : nothing}
      max=${number && this.max != null ? this.max : nothing}
      step=${number ? this.step : nothing}
      maxlength=${!number && this.maxlength ? this.maxlength : nothing}
      ?required=${this.required}
      ?disabled=${this.disabled}
      spellcheck="false" autocomplete="off"
      aria-label=${this.nameAttr()} aria-describedby=${this.describedBy()}
      aria-invalid=${this.error ? 'true' : nothing}
      @input=${(/** @type {Event} */ e) => this.#input(e)}
      @change=${(/** @type {Event} */ e) => this.#change(e)}
      @keydown=${(/** @type {KeyboardEvent} */ e) => this.#key(e)}>`;
    const control = this.type === 'search'
      ? html`<span class="search">${icon('search')}${input}</span>`
      : this.unit ? html`<span class="inline field-unit">${input}<span class="unit">${this.unit}</span></span>` : input;
    return this.frame(control);
  }
}
customElements.define('cd-field', CdField);
