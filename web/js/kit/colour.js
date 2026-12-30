// @ts-check
// <cd-colour>: a colour control (its swatch and hex; the picker opens in a
// popover), and <cd-colour-picker>, the picker itself, to put in a page as it is
// (the two-colour theme editor) or in a popover (<cd-swatches> uses it too).
//
//   <cd-colour label="Accent" .value=${'#5b9bff'} .palette=${harvested}
//     contrast-with="#17181b" contrast-label="on cards"
//     @input=${(e) => preview(e.target.value)} @change=${(e) => save(e.target.value)}></cd-colour>
//
// API (both)
// - `value`: "#rrggbb", or with `alpha` "#rrggbbaa" when it is see-through; "" for
//   none (the control then says "Not set").
// - `palette`: colours to pick from first, as <cd-swatches> takes them (hex, or
//   `{ hex, name, group }`; a group is a family: "Neutrals", "Blue"…).
// - `alpha`: an opacity slider too.
// - The contrast hint: `contrast-with` (a hex colour, or a role such as
//   "--surface-1"), `contrast-need` (4.5 by default; 3 for lines and focus),
//   `contrast-label` ("on cards") and `contrast-as` ("text", the default: the
//   colour is the text on `contrast-with`; "background": it is under it). It shows
//   the ratio, a sample and whether it is enough; the control marks a colour that
//   isn't. Nothing is ever refused.
// - `original`: the colour before any change (the theme's), offered to go back to
//   (the button stays, unavailable, while the colour is the original).
// - Events: `input` (bubbling) while the colour moves, `change` once it counts
//   (a swatch, the end of a drag, Enter in the hex field, each arrow step).
// cd-colour also takes what every kit control does (control.js): label,
// hide-label, help, status, error, disabled, layout="row"; `compact` shows only
// the swatch; `placement` places the popover.
//
// Keys: the colour area is two sliders, saturation (Left/Right) and brightness
// (Up/Down, also on the first), as screen readers read them; Shift takes bigger
// steps. Hue and opacity are sliders; the hex field takes #rgb, #rrggbb or
// #rrggbbaa, with or without "#".

import { CdElement, icon } from '../base/element.js';
import { CdControl } from './control.js';
import { html, live, nothing } from '../base/lit.js';
import { clamp, uid } from '../lib/util.js';
import { contrastRatio, hsvToRgb, parseCssColour, parseHex, rgbToHsv, toHex } from '../lib/color.js';
import { holdFingerInput } from '../lib/finger-slider.js';
import './popover.js';
import './swatches.js';
import './button.js';
import { fmtFixed } from '../lib/format.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const tr = messages('shell.kit.colour', {
  picker: 'Colour',
  palette: 'Palette',
  saturation: 'Saturation',
  brightness: 'Brightness',
  hue: 'Hue',
  opacity: 'Opacity',
  hex: 'Hex',
  notSet: 'Not set',
  badHex: 'Use a hex colour, such as #5b9bff.',
  original: 'Original',
  backTo: 'Back to {hex}',
  areaText: '{s} % saturation, {v} % brightness',
  ratio: '{r} : 1',
  ratioOn: '{r} : 1 {on}',
  // The contrast line: the ratio, then whether it is enough.
  contrast: '{ratio}: {verdict}',
  enough: 'easy to read',
  tooLow: 'needs {need} : 1',
  low: 'Low contrast',
});

/** The hue track: every hue, left to right. */
const HUES = `linear-gradient(to right, ${[0, 60, 120, 180, 240, 300, 360].map((h) => `hsl(${h} 100% 50%)`).join(', ')})`;
/** What shows through a see-through colour: a check pattern in the theme's lines. */
const CHECKS = 'repeating-conic-gradient(var(--line-strong) 0 25%, var(--surface-1) 0 50%) 0 0 / 10px 10px';

/**
 * A colour as the browser computes it here (a hex colour, any CSS colour, or a
 * role "--surface-1"), or null.
 * @param {Element} where  Where the role is read (its theme).
 * @param {string} text
 * @returns {import('../lib/color.js').Rgba | null}
 */
function resolve(where, text) {
  const t = String(text || '').trim();
  if (!t) return null;
  const hex = parseHex(t);
  if (hex) return hex;
  const probe = document.createElement('span');
  probe.hidden = true;
  probe.style.color = t.startsWith('--') ? `var(${t})` : t;
  where.append(probe);
  const c = parseCssColour(getComputedStyle(probe).color);
  probe.remove();
  return c;
}

/**
 * The contrast of `value` against `contrast-with`, or null without one.
 * @param {Element} where
 * @param {{ value: string, contrastWith: string, contrastAs: string }} o
 */
function contrastOf(where, { value, contrastWith, contrastAs }) {
  const c = parseHex(value);
  const other = contrastWith ? resolve(where, contrastWith) : null;
  if (!c || !other) return null;
  const [fg, bg] = contrastAs === 'background' ? [other, c] : [c, other];
  return { ratio: contrastRatio(fg, bg), fg: toHex(fg, true), bg: toHex(bg) };
}

/** The picker: palette, colour area, hue (and opacity), hex, contrast. */
export class CdColourPicker extends CdElement {
  static properties = {
    value: {},
    alpha: { type: Boolean },
    palette: { attribute: false },
    label: {},
    disabled: { type: Boolean, reflect: true },
    original: {},
    contrastWith: { attribute: 'contrast-with' },
    contrastNeed: { type: Number, attribute: 'contrast-need' },
    contrastLabel: { attribute: 'contrast-label' },
    contrastAs: { attribute: 'contrast-as' },
    hexError: { state: true },
  };

  /** Hue, saturation, value: kept apart from `value`, so grey keeps its hue while dragging. */
  #hsv = { h: 210, s: 0, v: 0 };
  #a = 1;
  /** The hex the HSV state was taken from (a new `value` from outside resets it). */
  #from = '';
  #id = uid('pick');
  /** @type {number | null} */
  #dragging = null;
  /** Text typed in the hex field that isn't a colour yet (kept while it is fixed). @type {string | null} */
  #typed = null;

  constructor() {
    super();
    this.value = '';
    this.alpha = false;
    /** @type {import('./swatches.js').SwatchColour[]} */
    this.palette = [];
    this.label = tr('picker');
    this.disabled = false;
    this.original = '';
    this.contrastWith = '';
    this.contrastNeed = 4.5;
    this.contrastLabel = '';
    /** @type {'text' | 'background'} */
    this.contrastAs = 'text';
    this.hexError = '';
    holdFingerInput(this);
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (!changed.has('value') || this.value === this.#from) return;
    const c = parseHex(this.value);
    if (!c) return;
    const hsv = rgbToHsv(c);
    // Grey has no hue of its own, black no saturation: keep the ones before.
    this.#hsv = { h: hsv.s && hsv.v ? hsv.h : this.#hsv.h, s: hsv.v ? hsv.s : this.#hsv.s, v: hsv.v };
    this.#a = this.alpha ? c.a : 1;
    this.#from = this.value;
  }

  /** The colour of the HSV state, as hex. */
  get #hex() {
    return toHex(hsvToRgb(this.#hsv, this.#a), this.alpha);
  }

  /** @param {boolean} done */
  #moved(done) {
    const hex = this.#hex;
    this.#from = hex;
    this.#typed = null;
    const changed = hex !== this.value;
    this.value = hex;
    this.hexError = '';
    if (changed || done) this.dispatchEvent(new Event('input', { bubbles: true }));
    if (done) this.dispatchEvent(new Event('change', { bubbles: true }));
  }

  /** @param {string} hex @param {boolean} [done] */
  #set(hex, done = true) {
    const c = parseHex(hex);
    if (!c) return;
    this.value = toHex(c, this.alpha);
    // willUpdate takes the HSV state from the new value.
    this.hexError = '';
    this.#typed = null;
    this.dispatchEvent(new Event('input', { bubbles: true }));
    if (done) this.dispatchEvent(new Event('change', { bubbles: true }));
  }

  /* ─── The colour area ─── */

  /** @param {PointerEvent} e */
  #areaDown(e) {
    if (this.disabled || e.button !== 0) return;
    const area = /** @type {HTMLElement} */ (e.currentTarget);
    area.setPointerCapture(e.pointerId);
    this.#dragging = e.pointerId;
    this.#areaAt(e, area);
    // The keyboard goes on from the saturation slider.
    /** @type {HTMLElement | null} */ (area.querySelector('input'))?.focus({ preventScroll: true });
    e.preventDefault();
  }

  /** @param {PointerEvent} e */
  #areaMove(e) {
    if (this.#dragging !== e.pointerId) return;
    this.#areaAt(e, /** @type {HTMLElement} */ (e.currentTarget));
  }

  /** @param {PointerEvent} e */
  #areaUp(e) {
    if (this.#dragging !== e.pointerId) return;
    this.#dragging = null;
    this.#moved(true);
  }

  /** @param {PointerEvent} e @param {HTMLElement} area */
  #areaAt(e, area) {
    const r = area.getBoundingClientRect();
    this.#hsv = { ...this.#hsv, s: clamp((e.clientX - r.left) / r.width, 0, 1), v: clamp(1 - (e.clientY - r.top) / r.height, 0, 1) };
    this.#moved(false);
  }

  /** Saturation's slider takes Up and Down for brightness, so one Tab stop moves both. @param {KeyboardEvent} e */
  #areaKey(e) {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown' && e.key !== 'PageUp' && e.key !== 'PageDown') return;
    e.preventDefault();
    const step = (e.shiftKey || e.key.startsWith('Page') ? 0.1 : 0.01) * (e.key.endsWith('Up') ? 1 : -1);
    this.#hsv = { ...this.#hsv, v: clamp(Math.round((this.#hsv.v + step) * 100) / 100, 0, 1) };
    this.#moved(true);
  }

  /** @param {'s' | 'v' | 'h' | 'a'} what @param {Event} e @param {boolean} done */
  #range(what, e, done) {
    e.stopPropagation();
    const n = Number(/** @type {HTMLInputElement} */ (e.target).value);
    if (what === 'a') this.#a = n / 100;
    else this.#hsv = { ...this.#hsv, [what]: what === 'h' ? n : n / 100 };
    this.#moved(done);
  }

  /* ─── Hex ─── */

  /** @param {Event} e */
  #hexInput(e) {
    e.stopPropagation();
    const text = /** @type {HTMLInputElement} */ (e.target).value;
    this.#typed = text;
    // Live only once it is whole: "#5b9" would count as #5599bb while typing on.
    const c = /^#?([0-9a-f]{6}|[0-9a-f]{8})$/i.test(text.trim()) ? parseHex(text) : null;
    if (c) this.#set(toHex(c, this.alpha), false);
  }

  /** @param {Event} e */
  #hexChange(e) {
    e.stopPropagation();
    const field = /** @type {HTMLInputElement} */ (e.target);
    const c = parseHex(field.value);
    if (!c) {
      this.hexError = tr('badHex');
      return;
    }
    field.value = toHex(c, this.alpha);
    this.#set(field.value);
  }

  /** Escape puts back the text that counted, before it closes anything. @param {KeyboardEvent} e */
  #hexKey(e) {
    const field = /** @type {HTMLInputElement} */ (e.target);
    if (e.key === 'Enter') {
      field.dispatchEvent(new Event('change', { bubbles: true }));
      e.preventDefault();
    } else if (e.key === 'Escape' && field.value !== this.value) {
      e.preventDefault();
      e.stopPropagation();
      this.#typed = null;
      field.value = this.value;
      this.hexError = '';
    }
  }

  render() {
    const { h, s, v } = this.#hsv;
    const hex = parseHex(this.value) ? this.value : this.#hex;
    const rgb = hsvToRgb(this.#hsv);
    const solid = toHex(rgb);
    const pure = toHex(hsvToRgb({ h, s: 1, v: 1 }));
    const pct = (/** @type {number} */ x) => Math.round(x * 100);
    const c = contrastOf(this, this);
    const enough = c ? c.ratio >= this.contrastNeed - 0.005 : true;
    const id = this.#id;
    const palette = this.palette?.length ? html`<cd-swatches mode="pick" hide-label label=${tr('palette')} .colours=${this.palette} .value=${hex}
      ?disabled=${this.disabled}
      @change=${(/** @type {Event} */ e) => { e.stopPropagation(); this.#set(/** @type {any} */ (e.target).value); }}></cd-swatches>` : nothing;
    return html`<div class="kit-colour-picker" role="group" aria-label=${this.label || tr('picker')}>
      ${palette}
      <div class="kit-colour-area" data-part="colour-area" .style=${`background: linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, ${pure})`}
        @pointerdown=${(/** @type {PointerEvent} */ e) => this.#areaDown(e)} @pointermove=${(/** @type {PointerEvent} */ e) => this.#areaMove(e)}
        @pointerup=${(/** @type {PointerEvent} */ e) => this.#areaUp(e)} @pointercancel=${() => { this.#dragging = null; }}>
        <span class="kit-colour-thumb" aria-hidden="true" .style=${`left: ${s * 100}%; top: ${(1 - v) * 100}%; --thumb: ${solid}`}></span>
        <input type="range" class="vh" min="0" max="100" step="1" .value=${live(String(pct(s)))} ?disabled=${this.disabled}
          aria-label=${tr('saturation')} aria-valuetext=${tr('areaText', { s: pct(s), v: pct(v) })}
          @keydown=${(/** @type {KeyboardEvent} */ e) => this.#areaKey(e)}
          @input=${(/** @type {Event} */ e) => this.#range('s', e, false)} @change=${(/** @type {Event} */ e) => this.#range('s', e, true)}>
        <input type="range" class="vh" min="0" max="100" step="1" tabindex="-1" .value=${live(String(pct(v)))} ?disabled=${this.disabled}
          aria-label=${tr('brightness')} aria-valuetext=${`${pct(v)} %`}
          @input=${(/** @type {Event} */ e) => this.#range('v', e, false)} @change=${(/** @type {Event} */ e) => this.#range('v', e, true)}>
      </div>
      <input type="range" class="kit-colour-range" min="0" max="359" step="1" .value=${live(String(Math.round(h) % 360))} ?disabled=${this.disabled}
        aria-label=${tr('hue')} aria-valuetext=${`${Math.round(h)}°`} .style=${`--kit-track: ${HUES}; --thumb: ${pure}`}
        @input=${(/** @type {Event} */ e) => this.#range('h', e, false)} @change=${(/** @type {Event} */ e) => this.#range('h', e, true)}>
      ${this.alpha ? html`<input type="range" class="kit-colour-range" min="0" max="100" step="1" .value=${live(String(pct(this.#a)))} ?disabled=${this.disabled}
        aria-label=${tr('opacity')} aria-valuetext=${`${pct(this.#a)} %`} .style=${`--kit-track: linear-gradient(to right, transparent, ${solid}), ${CHECKS}; --thumb: ${solid}`}
        @input=${(/** @type {Event} */ e) => this.#range('a', e, false)} @change=${(/** @type {Event} */ e) => this.#range('a', e, true)}>` : nothing}
      <div class="kit-colour-row">
        <span class="kit-colour-chip" aria-hidden="true" .style=${`--swatch: ${hex}; --checks: ${CHECKS}`}></span>
        <input type="text" class="kit-colour-hex-field" id=${`${id}-hex`} .value=${live(this.#typed ?? hex)} ?disabled=${this.disabled}
          spellcheck="false" autocomplete="off" maxlength="9" aria-label=${tr('hex')}
          aria-invalid=${this.hexError ? 'true' : nothing} aria-describedby=${this.hexError ? `${id}-err` : nothing}
          @input=${(/** @type {Event} */ e) => this.#hexInput(e)} @change=${(/** @type {Event} */ e) => this.#hexChange(e)}
          @keydown=${(/** @type {KeyboardEvent} */ e) => this.#hexKey(e)}>
        ${this.original && parseHex(this.original) ? html`<button type="button" class="kit-colour-original"
          title=${tr('backTo', { hex: this.original })} aria-label=${tr('backTo', { hex: this.original })} ?disabled=${this.disabled}
          aria-disabled=${this.original === hex ? 'true' : nothing}
          @click=${() => { if (this.original !== hex) this.#set(this.original); }}><span class="kit-colour-chip" aria-hidden="true" .style=${`--swatch: ${this.original}; --checks: ${CHECKS}`}></span>${tr('original')}</button>` : nothing}
      </div>
      ${this.hexError ? html`<p class="field-error" id=${`${id}-err`}>${this.hexError}</p>` : nothing}
      ${c ? /* i18n-ignore: “Aa” is a sample */ html`<p class=${enough ? 'kit-colour-contrast' : 'kit-colour-contrast low'}>
        <span class="kit-colour-sample" aria-hidden="true" .style=${`--fg: ${c.fg}; --bg: ${c.bg}`}>Aa</span>
        <span>${tr('contrast', {
          ratio: this.contrastLabel ? tr('ratioOn', { r: fmtFixed(c.ratio, 2), on: this.contrastLabel }) : tr('ratio', { r: fmtFixed(c.ratio, 2) }),
          verdict: enough ? tr('enough') : tr('tooLow', { need: this.contrastNeed }),
        })}</span>
      </p>` : nothing}
    </div>`;
  }
}
customElements.define('cd-colour-picker', CdColourPicker);

/** The control: a swatch and the hex in a button that opens the picker. */
export class CdColour extends CdControl {
  static properties = {
    value: {},
    alpha: { type: Boolean },
    palette: { attribute: false },
    original: {},
    compact: { type: Boolean },
    placement: {},
    contrastWith: { attribute: 'contrast-with' },
    contrastNeed: { type: Number, attribute: 'contrast-need' },
    contrastLabel: { attribute: 'contrast-label' },
    contrastAs: { attribute: 'contrast-as' },
  };

  constructor() {
    super();
    this.value = '';
    this.alpha = false;
    /** @type {import('./swatches.js').SwatchColour[]} */
    this.palette = [];
    this.original = '';
    this.compact = false;
    /** @type {import('../lib/place.js').Placement} */
    this.placement = 'bottom-start';
    this.contrastWith = '';
    this.contrastNeed = 4.5;
    this.contrastLabel = '';
    /** @type {'text' | 'background'} */
    this.contrastAs = 'text';
  }

  /** @param {Event} e @param {'input' | 'change'} type */
  #picked(e, type) {
    e.stopPropagation();
    this.value = /** @type {CdColourPicker} */ (e.target).value;
    this.emit(type);
  }

  /** The picker's own events stop here; the control sends its own. */
  #picker() {
    return html`<cd-colour-picker .value=${this.value} ?alpha=${this.alpha} .palette=${this.palette} label=${this.label}
      original=${this.original} contrast-with=${this.contrastWith} contrast-need=${this.contrastNeed}
      contrast-label=${this.contrastLabel} contrast-as=${this.contrastAs}
      @input=${(/** @type {Event} */ e) => this.#picked(e, 'input')} @change=${(/** @type {Event} */ e) => this.#picked(e, 'change')}></cd-colour-picker>`;
  }

  /** Ids of what describes the button: its colour first. */
  describedBy() {
    const more = super.describedBy();
    return [`${this.controlId}-value`, more === nothing ? '' : more].filter(Boolean).join(' ');
  }

  render() {
    const set = !!parseHex(this.value);
    const c = set ? contrastOf(this, this) : null;
    const low = !!c && c.ratio < this.contrastNeed - 0.005;
    const text = set ? this.value : tr('notSet');
    const valueId = `${this.controlId}-value`;
    const button = html`<cd-popover label=${this.label || tr('picker')} placement=${this.placement} .content=${() => this.#picker()}>
      <button type="button" class=${set ? 'kit-colour-btn' : 'kit-colour-btn unset'} id=${this.controlId} data-part="swatch"
        ?disabled=${this.disabled} aria-label=${this.nameAttr()} aria-describedby=${this.describedBy()}
        aria-invalid=${this.error ? 'true' : nothing}>
        <span class="kit-colour-chip" aria-hidden="true" .style=${set ? `--swatch: ${this.value}; --checks: ${CHECKS}` : ''}></span>
        <span class=${this.compact ? 'vh' : 'kit-colour-text'} id=${valueId}>${text}${low ? html`<span class="vh">, ${tr('low')}</span>` : nothing}</span>
        ${low ? html`<span class="kit-colour-low" title=${tr('low')}>${icon('warn')}</span>` : nothing}
      </button>
    </cd-popover>`;
    return this.frame(button);
  }
}
customElements.define('cd-colour', CdColour);
