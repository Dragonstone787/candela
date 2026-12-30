// @ts-check
// <cd-slider>: a slider with a number field beside it, for a value in a range.

import { CdControl } from './control.js';
import { html, nothing } from '../base/lit.js';
import { clamp, num } from '../lib/util.js';
import { decimalsFor, fieldNum, fmtNum } from '../lib/format.js';
import { messages } from '../lib/i18n.js';
import { holdFingerInput } from '../lib/finger-slider.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.slider', {
  inPercent: '{name} in percent',
  inUnit: '{name} in {unit}',
  value: 'Value',
});

/** The step when none is given: finer for small ranges. @param {number} min @param {number} max */
function autoStep(min, max) {
  const span = Math.abs(max - min);
  if (span <= 5) return 0.01;
  if (span <= 50) return 0.1;
  return 1;
}

/** How many steps a `log` slider has from end to end. */
const LOG_STEPS = 1000;

/**
 * The slider moves in steps (arrow keys, Page Up/Down, Home/End); the field
 * takes an exact number (typed, or with the arrow keys) and counts on Enter or
 * on leaving it, clamped to the range. `percent` shows 0…1 as 0…100 %, `unit`
 * names the unit beside the field. `log` spreads the range by ratios instead
 * (a frequency: 20 to 200 Hz takes as much of the slider as 2 to 20 kHz), with
 * the value it lands on rounded to three figures and to `step`, and said as
 * itself to screen readers. `top-text` names the slider's top end in words
 * ("No limit"): there the field is empty with those words in it, and screen
 * readers hear them. `vertical` stands the slider up, its top end at the top
 * and the number field under it (a mixer's fader). `input` tells listeners on
 * the element while the slider moves, `change` once a value counts; `value` is
 * the value.
 */
export class CdSlider extends CdControl {
  static properties = {
    value: { type: Number },
    min: { type: Number },
    max: { type: Number },
    step: { type: Number },
    percent: { type: Boolean },
    log: { type: Boolean },
    unit: {},
    topText: { attribute: 'top-text' },
    vertical: { type: Boolean, reflect: true },
  };

  constructor() {
    super();
    this.value = 0;
    this.min = 0;
    this.max = 1;
    /** @type {number} 0: chosen from the range. */
    this.step = 0;
    this.percent = false;
    this.log = false;
    this.unit = '';
    /** Words for the slider's top end, '' for its number. */
    this.topText = '';
    this.vertical = false;
    holdFingerInput(this);
  }

  /** Whether `v` is the top end named in words. @param {number} v */
  #atTop(v) { return !!this.topText && v >= this.max; }

  /** What the number field shows for `v`: '' at a top end named in words. @param {number} v */
  #fieldText(v) { return this.#atTop(v) ? '' : fieldNum(v * this.#scale, decimalsFor(this.#fieldStep)); }

  /** Whether the slider spreads the range by ratios: `log`, over a range above 0. */
  get #logScale() { return this.log && this.min > 0 && this.max > this.min; }

  /** Where `v` is along a `log` slider, 0 to LOG_STEPS. @param {number} v */
  #logPos(v) { return Math.round((LOG_STEPS * Math.log(v / this.min)) / Math.log(this.max / this.min)); }

  /** The value at `pos` along a `log` slider: three figures, on the step's grid, in the range. @param {number} pos */
  #logValue(pos) {
    const raw = this.min * (this.max / this.min) ** (pos / LOG_STEPS);
    let v = Number(raw.toPrecision(3));
    if (this.step > 0) v = Number((Math.round(v / this.step) * this.step).toFixed(decimalsFor(this.step)));
    return clamp(v, this.min, this.max);
  }

  get #scale() { return this.percent ? 100 : 1; }
  get #rangeStep() { return this.step || (this.percent ? 0.01 : autoStep(this.min, this.max)); }
  get #fieldStep() { return this.percent ? 1 : this.#rangeStep; }

  /** @param {Event} e */
  #slide(e) {
    e.stopPropagation();
    const at = Number(/** @type {HTMLInputElement} */ (e.target).value);
    this.value = this.#logScale ? this.#logValue(at) : at;
    this.emit('input');
  }

  /** @param {Event} e */
  #slid(e) {
    e.stopPropagation();
    this.emit('change');
  }

  /** @param {Event} e */
  #typed(e) {
    e.stopPropagation();
    const field = /** @type {HTMLInputElement} */ (e.target);
    const v = Number(field.value) / this.#scale;
    if (field.value === '' || !Number.isFinite(v)) {
      // Not a number: the value it had comes back.
      field.value = this.#fieldText(this.value);
      return;
    }
    this.value = clamp(v, this.min, this.max);
    // Clamped to the same value as before, the field still shows the clamped one.
    field.value = this.#fieldText(this.value);
    this.emit('input');
    this.emit('change');
  }

  render() {
    const { min, max } = this;
    const v = clamp(num(this.value, min), min, max);
    const span = max - min || 1;
    const logScale = this.#logScale;
    const p = logScale ? (this.#logPos(v) / LOG_STEPS) * 100 : ((v - min) / span) * 100;
    const z = logScale ? 0 : ((clamp(0, min, max) - min) / span) * 100;
    const fill = `--a: ${Math.min(p, z)}%; --b: ${Math.max(p, z)}%`;
    const d = decimalsFor(this.#fieldStep);
    const unit = this.percent ? '%' : this.unit;
    const name = this.label || t('value');
    const top = this.#atTop(v);
    return this.frame(html`<span class="fader">
      <input type="range" id=${this.controlId} min=${logScale ? 0 : min} max=${logScale ? LOG_STEPS : max} step=${logScale ? 1 : this.#rangeStep}
        .value=${String(logScale ? this.#logPos(v) : v)} aria-valuetext=${top ? this.topText : logScale ? `${fmtNum(v, d)}${unit ? ` ${unit}` : ''}` : nothing}
        .style=${fill} ?disabled=${this.disabled} aria-label=${this.nameAttr()} aria-describedby=${this.describedBy()}
        @input=${(/** @type {Event} */ e) => this.#slide(e)} @change=${(/** @type {Event} */ e) => this.#slid(e)}>
      <span class="num-wrap">
        <input type="number" class="num" min=${min * this.#scale} max=${max * this.#scale} step=${this.#fieldStep}
          .value=${top ? '' : fieldNum(v * this.#scale, d)} placeholder=${top ? this.topText : nothing} ?disabled=${this.disabled}
          aria-label=${this.percent ? t('inPercent', { name }) : unit ? t('inUnit', { name, unit }) : name}
          @input=${(/** @type {Event} */ e) => e.stopPropagation()} @change=${(/** @type {Event} */ e) => this.#typed(e)}>
        ${unit && !top ? html`<span class="unit" aria-hidden="true">${unit}</span>` : nothing}
      </span>
    </span>`);
  }
}
customElements.define('cd-slider', CdSlider);
