// @ts-check
// <cd-number>: a number with its unit, and − and + beside it: a limit, a speed,
// a delay, a size.
//
//   <cd-number label="Limit" unit="°C" min="0" max="120" .value=${limit}
//     @change=${(e) => save(e.target.value)}></cd-number>
//
// API
// - What every kit control takes (control.js): label, hide-label, help, status,
//   error, disabled, layout="row".
// - `value`: a number; null when `nullable` and empty (with a placeholder such
//   as "Auto").
// - `min`, `max`: the range. `step` (1): what − and +, the arrow keys and, ten
//   at a time, Page Up and Page Down (or Shift with an arrow) move by; Home and
//   End go to the least and the most. A step goes to the grid of the step first.
// - `decimals`: how many a value keeps (else the step's: none for 1, one for 0.1).
// - `unit`: after the number, and read with it ("40 °C").
// - `placeholder`, `required`, `readonly`; `size`: "s" (the default), "m" or "l",
//   or "xs" with `plain`: without − and + (typed, or moved with the arrow keys), for
//   a bar of small fields.
//
// Typed text counts on Enter or on leaving the field, read with a point or a
// comma for decimals (and the unit, if typed, left out); Escape puts back what
// was there. A number out of the range is said at once and, when it counts,
// becomes the nearest end of the range; text that is no number puts the value
// back and says so. A value given out of the range (an older setting, a file)
// shows as it is, marked out of range, until it is changed.
//
// Events (bubbling): `input` at each step and when typed text counts; `change`
// once a value counts: at once for a click and typed text, and when an arrow key
// or a button held down is let go.
//
// The field is a spin button (aria-valuenow, -min, -max, -text with the unit);
// − and + are out of the Tab order, as the arrow keys do what they do.

import { CdControl } from './control.js';
import { html, live, nothing } from '../base/lit.js';
import { decimalsFor, fmtNum } from '../lib/format.js';
import { decimalMark, keepNumber, numberText, outOfRange, rangeText, readAsText, readNumber, stepNumber } from '../lib/number.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.number', {
  less: 'Less',
  more: 'More',
  outOfRange: 'Out of range: {range}.',
  notANumber: '“{text}” isn’t a number.',
});

/** Keys that step, and by how many steps. */
const STEPS = /** @type {Record<string, number>} */ ({ ArrowUp: 1, ArrowDown: -1, PageUp: 10, PageDown: -10 });
/** A button held down steps again after this long, then this often. */
const HOLD_MS = 400;
const REPEAT_MS = 70;

export class CdNumber extends CdControl {
  static properties = {
    value: { type: Number },
    min: { type: Number },
    max: { type: Number },
    step: { type: Number },
    decimals: { type: Number },
    unit: {},
    placeholder: {},
    nullable: { type: Boolean },
    required: { type: Boolean },
    readonly: { type: Boolean },
    size: {},
    plain: { type: Boolean },
    typed: { state: true },
    note: { state: true },
  };

  /** A value moved by keys or a held button, whose `change` is still to come. */
  #moved = false;
  /** A held button stepped: the click that ends the hold steps no more. */
  #held = false;
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  #holdTimer;
  /** @type {ReturnType<typeof setInterval> | undefined} */
  #repeat;
  /** @type {AbortController | undefined} */
  #holdEnd;

  constructor() {
    super();
    /** @type {number | null} */
    this.value = null;
    /** @type {number | undefined} */
    this.min = undefined;
    /** @type {number | undefined} */
    this.max = undefined;
    this.step = 1;
    /** @type {number | undefined} */
    this.decimals = undefined;
    this.unit = '';
    this.placeholder = '';
    this.nullable = false;
    this.required = false;
    this.readonly = false;
    /** @type {'s' | 'm' | 'l'} */
    this.size = 's';
    this.plain = false;
    /** Text typed that hasn't counted yet. @type {string | null} */
    this.typed = null;
    /** What was wrong with the text typed last. */
    this.note = '';
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#stopHold();
  }

  get #decimals() { return this.decimals ?? decimalsFor(this.step); }
  get #range() { return { min: this.min, max: this.max }; }
  get #fixed() { return this.disabled || this.readonly; }

  /** The number now: what is typed, if it is one, else the value. */
  #now() {
    if (this.typed != null) {
      const n = readNumber(this.typed, { unit: this.unit, decimal: decimalMark() });
      if (n != null && !Number.isNaN(n)) return n;
    }
    return typeof this.value === 'number' && Number.isFinite(this.value) ? this.value : null;
  }

  /**
   * Steps from the number now (from the least, or the most going down, when
   * there is none); false when it can go no further.
   * @param {number} steps
   */
  #step(steps) {
    const from = this.#now();
    const v = from == null
      ? keepNumber(steps > 0 ? this.min ?? 0 : this.max ?? 0, this.#range)
      : stepNumber(from, steps, { step: this.step || 1, ...this.#range, decimals: this.#decimals });
    if (v === this.value && this.typed == null) return false;
    this.#set(v);
    return true;
  }

  /** @param {number | null} v */
  #set(v) {
    this.value = v;
    this.typed = null;
    this.note = '';
    this.emit('input');
  }

  /** The typed text counts: kept in the range, or the value back when it is no number. */
  #commit() {
    if (this.typed == null) return;
    const text = this.typed.trim();
    const n = readNumber(text, { unit: this.unit, decimal: decimalMark() });
    this.typed = null;
    if (n == null && this.nullable) {
      if (this.value != null) { this.#set(null); this.emit('change'); }
      return;
    }
    if (n == null || Number.isNaN(n)) {
      // The value comes back; the note says why.
      if (text) this.note = t('notANumber', { text });
      return;
    }
    const v = keepNumber(n, { ...this.#range, decimals: this.#decimals });
    this.note = '';
    if (v === this.value) return;
    this.#set(v);
    this.emit('change');
  }

  /** @param {KeyboardEvent} e */
  #keydown(e) {
    if (this.#fixed || e.altKey || e.ctrlKey || e.metaKey) return;
    let steps = STEPS[e.key];
    if (steps && e.shiftKey && Math.abs(steps) === 1) steps *= 10;
    if (steps) {
      e.preventDefault();
      if (this.#step(steps)) this.#moved = true;
      return;
    }
    const end = e.key === 'Home' ? this.min : e.key === 'End' ? this.max : undefined;
    if (end != null && !e.shiftKey) {
      e.preventDefault();
      if (end !== this.value || this.typed != null) { this.#set(end); this.#moved = true; }
      return;
    }
    if (e.key === 'Enter') this.#commit();
    if (e.key === 'Escape' && this.typed != null) {
      // What was typed goes; Escape doesn't also close the dialog around it.
      e.preventDefault();
      e.stopPropagation();
      this.typed = null;
      this.note = '';
    }
  }

  /** A key that stepped is let go: the value counts. */
  #keyup() {
    if (!this.#moved) return;
    this.#moved = false;
    this.emit('change');
  }

  /** @param {Event} e */
  #typing(e) {
    e.stopPropagation();
    this.typed = /** @type {HTMLInputElement} */ (e.target).value;
    this.note = '';
  }

  /** @param {Event} e */
  #changed(e) {
    e.stopPropagation();
    this.#commit();
    this.#keyup();
  }

  /**
   * A button pressed: after a moment held, it steps again and again until let go.
   * @param {PointerEvent} e
   * @param {number} dir
   */
  #press(e, dir) {
    if (e.button !== 0 || this.#fixed) return;
    this.#stopHold();
    this.#holdEnd = new AbortController();
    const end = () => this.#stopHold();
    for (const type of ['pointerup', 'pointercancel', 'blur']) window.addEventListener(type, end, { signal: this.#holdEnd.signal });
    this.#holdTimer = setTimeout(() => {
      this.#held = true;
      if (this.#step(dir)) this.#moved = true;
      this.#repeat = setInterval(() => {
        if (this.#step(dir)) this.#moved = true;
        else this.#stopHold();
      }, REPEAT_MS);
    }, HOLD_MS);
  }

  #stopHold() {
    clearTimeout(this.#holdTimer);
    clearInterval(this.#repeat);
    this.#holdEnd?.abort();
    this.#holdEnd = undefined;
    if (!this.#held) return;
    this.#keyup();
    // The click that ends the hold comes next, in this task: it steps no more.
    setTimeout(() => { this.#held = false; });
  }

  /** @param {number} dir */
  #click(dir) {
    if (this.#held || this.#fixed) return;
    if (this.#step(dir)) this.emit('change');
  }

  /** A click on the box beside the text (the unit, its padding) is a click in the field. @param {MouseEvent} e */
  #boxClick(e) {
    if (e.target instanceof Element && !e.target.closest('input, button')) this.control?.focus();
  }

  /** @param {string} cls @param {number} dir @param {string} label @param {string} glyph @param {boolean} end */
  #button(cls, dir, label, glyph, end) {
    return html`<button type="button" class=${`kit-box-btn kit-number-step ${cls}`} tabindex="-1"
      aria-label=${label} aria-controls=${this.controlId} ?disabled=${this.#fixed || end}
      @mousedown=${(/** @type {MouseEvent} */ e) => e.preventDefault()}
      @pointerdown=${(/** @type {PointerEvent} */ e) => this.#press(e, dir)}
      @click=${() => this.#click(dir)}><span aria-hidden="true">${glyph}</span></button>`;
  }

  /** The message under the field: a warning, or how text that reads two ways is read. */
  #told() {
    return this.#warned() || (this.typed != null ? readAsText(this.typed, this.unit) : '');
  }

  /** What was wrong with the text, or the range. */
  #warned() {
    if (this.note) return this.note;
    const now = this.typed != null ? readNumber(this.typed, { unit: this.unit, decimal: decimalMark() }) : this.value;
    if (typeof now === 'number' && Number.isFinite(now) && outOfRange(now, this.min, this.max)) {
      return t('outOfRange', { range: rangeText(this.min, this.max, this.unit) });
    }
    return '';
  }

  /** Ids of what describes the field: its own message first, as it shows, then the control's. */
  describedBy() {
    const ids = super.describedBy();
    if (!this.#told()) return ids;
    return ids === nothing ? `${this.controlId}-told` : `${this.controlId}-told ${ids}`;
  }

  render() {
    const d = this.#decimals;
    const has = typeof this.value === 'number' && Number.isFinite(this.value);
    const v = /** @type {number} */ (this.value);
    const shown = has ? fmtNum(v, d) : '';
    const told = this.#told();
    const warned = !!this.#warned();
    const now = this.#now();
    const atMin = now != null && this.min != null && now <= this.min;
    const atMax = now != null && this.max != null && now >= this.max;
    const integers = d === 0 && (this.min ?? -1) >= 0;
    const box = html`<span class=${`kit-box kit-number w-${this.size || 's'}`} data-part="input" ?data-warn=${warned && !this.error}
        @click=${(/** @type {MouseEvent} */ e) => this.#boxClick(e)}><input
        id=${this.controlId} type="text" role="spinbutton" .value=${live(this.typed ?? shown)}
        inputmode=${integers ? 'numeric' : (this.min ?? -1) >= 0 ? 'decimal' : 'text'}
        placeholder=${this.placeholder || nothing}
        autocomplete="off" spellcheck="false"
        aria-valuenow=${has ? v : nothing}
        aria-valuemin=${this.min ?? nothing} aria-valuemax=${this.max ?? nothing}
        aria-valuetext=${has ? numberText(v, this.unit, d) : nothing}
        ?required=${this.required} ?readonly=${this.readonly} ?disabled=${this.disabled}
        aria-label=${this.nameAttr()} aria-describedby=${this.describedBy()}
        aria-invalid=${this.error || warned ? 'true' : nothing}
        @input=${(/** @type {Event} */ e) => this.#typing(e)}
        @change=${(/** @type {Event} */ e) => this.#changed(e)}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.#keydown(e)}
        @keyup=${() => this.#keyup()}
        @blur=${() => this.#keyup()}>${this.unit && (has || this.typed || !this.placeholder)
          ? html`<span class="kit-number-unit" aria-hidden="true">${this.unit}</span>` : nothing}${this.plain ? nothing : html`${
          this.#button('kit-number-less', -1, t('less'), '−', atMin)}${this.#button('kit-number-more', 1, t('more'), '+', atMax)}`}</span>`;
    // The message stays in the cell of the control (layout="row"), under the box.
    return this.frame(html`${box}<div class="kit-number-told" role="status">${told
      ? html`<p class=${warned ? 'kit-number-note' : 'kit-number-note num-read'} id=${`${this.controlId}-told`}>${told}</p>` : nothing}</div>`);
  }
}
customElements.define('cd-number', CdNumber);
