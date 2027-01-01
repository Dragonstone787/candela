// @ts-check
// <cd-field>: a text, number or search field.

import { CdControl } from './control.js';
import { html, live, nothing } from '../base/lit.js';
import { icon } from '../base/element.js';
import { fmtNum } from '../lib/format.js';
import { readAsText, readTyped, stepNumber } from '../lib/number.js';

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
 * before back. It is read with a point or a comma for decimals (lib/number.js
 * readNumber), and text that reads two ways ("1,500") says under the field how
 * it is read before it counts. The arrow keys step by `step` (else 1). `value`
 * is a number, or null when `nullable` and it is empty. `unit` names the unit
 * after the field.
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
    typed: { state: true },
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
    /** Number text typed that hasn't counted yet. @type {string | null} */
    this.typed = null;
  }

  /** @param {Event} e */
  #input(e) {
    e.stopPropagation();
    if (this.type === 'number') {
      this.typed = /** @type {HTMLInputElement} */ (e.target).value;
      return;
    }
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
    this.typed = null;
    const n = readTyped(input.value, this.unit);
    if (n == null && this.nullable) {
      this.value = null;
    } else {
      if (n == null || !Number.isFinite(n)) {
        input.value = this.#shown();
        return;
      }
      this.#count(n, input);
    }
    this.emit('input');
    this.emit('change');
  }

  /** A number counts: kept in the range, and shown as it counted, also when that equals the value before. @param {number} n @param {HTMLInputElement} input */
  #count(n, input) {
    let v = n;
    if (this.min != null) v = Math.max(this.min, v);
    if (this.max != null) v = Math.min(this.max, v);
    if (this.integer) v = Math.round(v);
    this.value = v;
    input.value = this.#shown();
  }

  /** The value as the field shows it, with the decimal mark of the language on show. */
  #shown() {
    if (this.value == null) return '';
    return this.type === 'number' && typeof this.value === 'number' ? fmtNum(this.value, 6) : String(this.value);
  }

  /** @param {KeyboardEvent} e */
  #key(e) {
    const steps = { ArrowUp: 1, ArrowDown: -1 }[e.key];
    if (steps && this.type === 'number' && !this.disabled && !e.altKey && !e.ctrlKey && !e.metaKey) {
      // Up and Down step, as in the browser's own number fields.
      e.preventDefault();
      const input = /** @type {HTMLInputElement} */ (e.target);
      const now = readTyped(input.value, this.unit);
      const step = Number(this.step) > 0 ? Number(this.step) : 1;
      const from = now != null && Number.isFinite(now) ? now : this.min ?? 0;
      this.typed = null;
      this.#count(stepNumber(from, steps, { step, min: this.min, max: this.max }), input);
      this.emit('input');
      this.emit('change');
      return;
    }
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

  /** What describes the field: how typed text that reads two ways is read, first, then the control's own. @param {string} read */
  #describedBy(read) {
    const ids = this.describedBy();
    if (!read) return ids;
    return ids === nothing ? `${this.controlId}-read` : `${this.controlId}-read ${ids}`;
  }

  render() {
    const number = this.type === 'number';
    const shown = this.#shown();
    // A number is typed as text, so a comma for decimals is read and not dropped.
    const mode = !number ? nothing : this.integer && (this.min ?? -1) >= 0 ? 'numeric' : (this.min ?? -1) >= 0 ? 'decimal' : 'text';
    const read = number && this.typed != null ? readAsText(this.typed, this.unit) : '';
    const input = html`<input id=${this.controlId} type=${number ? 'text' : this.type} .value=${live(this.typed ?? shown)}
      class=${this.size ? `w-${this.size}` : nothing}
      inputmode=${mode} data-number=${number ? '' : nothing} role=${number ? 'spinbutton' : nothing}
      aria-valuenow=${number && typeof this.value === 'number' ? this.value : nothing}
      aria-valuemin=${number && this.min != null ? this.min : nothing} aria-valuemax=${number && this.max != null ? this.max : nothing}
      placeholder=${this.placeholder || nothing}
      maxlength=${!number && this.maxlength ? this.maxlength : nothing}
      ?required=${this.required}
      ?disabled=${this.disabled}
      spellcheck="false" autocomplete="off"
      aria-label=${this.nameAttr()} aria-describedby=${this.#describedBy(read)}
      aria-invalid=${this.error ? 'true' : nothing}
      @input=${(/** @type {Event} */ e) => this.#input(e)}
      @change=${(/** @type {Event} */ e) => this.#change(e)}
      @keydown=${(/** @type {KeyboardEvent} */ e) => this.#key(e)}>`;
    const control = this.type === 'search'
      ? html`<span class="search">${icon('search')}${input}</span>`
      : this.unit ? html`<span class="inline field-unit">${input}<span class="unit">${this.unit}</span></span>` : input;
    return this.frame(number ? html`${control}<div class="num-read-at" role="status">${read ? html`<p class="num-read" id=${`${this.controlId}-read`}>${read}</p>` : nothing}</div>` : control);
  }
}
customElements.define('cd-field', CdField);
