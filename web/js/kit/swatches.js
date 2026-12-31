// @ts-check
// <cd-swatches>: a palette of colours, to pick one from or to edit; and
// <cd-reaction-swatch>, a reaction's look (its colour, played as a flash, ripple,
// pulse, strobe, sweep or steady colour) in a small LED plate (at the end).
//
//   <cd-swatches label="Effect colours" .colours=${['#ff3355', '#33aaff']} max="8"
//     @change=${(e) => save(e.target.colours)}></cd-swatches>
//   <cd-swatches mode="pick" label="Palette" .colours=${palette} value="#5b9bff"
//     @change=${(e) => use(e.target.value)}></cd-swatches>
//
// API
// - `colours`: hex strings, or `{ hex, name?, group? }` (a name for screen readers
//   and the tooltip; colours of the same group stand together under its name).
// - `mode`: "edit" (the default) or "pick".
//   - edit: one row of swatches and a "+" in a toolbar. A swatch opens the colour
//     picker to change it (in a popover, with a Remove button); "+" adds one.
//     Delete removes the focused swatch, Alt+Left/Right moves it, and it can be
//     dragged. `min` and `max` bound how many there are. `change` (bubbling)
//     tells listeners on the element; `colours` is the new list (hex strings).
//   - pick: a group of radio buttons, one per swatch; the arrow keys move and
//     choose; `value` is the chosen hex, `change` tells.
// - `alpha` lets the picker set see-through colours (#rrggbbaa).
// - `label` shows above the swatches, as on other controls (`hide-label`: for
//   screen readers only); `disabled` and `readonly` (edit mode: shown, not
//   changed) as usual.
// - The swatches' own colours go through the CSSOM (`--swatch`), which the content
//   security policy allows.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { normHex, parseHex, toHex } from '../lib/color.js';
import { isObj, uid } from '../lib/util.js';
import './popover.js';
import './colour.js';
import './button.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const tr = messages('shell.kit.swatches', {
  palette: 'Palette',
  add: 'Add a colour',
  remove: 'Remove',
  edit: 'Change {name}',
  colour: 'Colour {n}',
  moved: '{name} moved to place {n} of {of}',
  removed: '{name} removed',
  keys: 'Enter changes a colour, Delete removes it, Alt with the arrow keys moves it.',
});

/** @typedef {string | { hex: string, name?: string, group?: string }} SwatchColour */

/** @param {SwatchColour} c */
const hexOf = (c) => (typeof c === 'string' ? c : c?.hex ?? '');
/** A colour as one spelling ("#rrggbbaa"), to compare; "" for none. @param {string} hex */
const same = (hex) => { const c = parseHex(hex); return c ? toHex(c, true) : ''; };

export class CdSwatches extends CdElement {
  static properties = {
    colours: { attribute: false },
    value: {},
    mode: { reflect: true },
    label: {},
    hideLabel: { type: Boolean, attribute: 'hide-label' },
    min: { type: Number },
    max: { type: Number },
    alpha: { type: Boolean },
    disabled: { type: Boolean, reflect: true },
    readonly: { type: Boolean, reflect: true },
    told: { state: true },
  };

  /** The swatch the picker is open for (edit mode). */
  #editing = -1;
  /** The swatch with the keyboard focus in the toolbar. */
  #at = 0;
  /** @type {{ from: number, pointer: number, x: number, moved: boolean } | null} */
  #drag = null;
  #labelId = uid('swl');

  constructor() {
    super();
    /** @type {SwatchColour[]} */
    this.colours = [];
    /** @type {string} */
    this.value = '';
    /** @type {'edit' | 'pick'} */
    this.mode = 'edit';
    this.label = tr('palette');
    this.hideLabel = false;
    this.min = 0;
    this.max = 16;
    this.alpha = false;
    this.disabled = false;
    this.readonly = false;
    /** What screen readers are told after a move or a removal. */
    this.told = '';
  }

  /** The colours as hex strings. */
  get hexes() {
    return this.colours.map(hexOf);
  }

  /** @param {SwatchColour} c @param {number} i */
  #name(c, i) {
    const hex = hexOf(c);
    const name = typeof c === 'object' && c.name ? c.name : '';
    return name ? `${name}, ${hex}` : this.mode === 'pick' ? hex : `${tr('colour', { n: i + 1 })}, ${hex}`;
  }

  /** @param {string[]} next */
  #set(next) {
    this.colours = next;
    this.dispatchEvent(new Event('change', { bubbles: true }));
  }

  /* ─── Pick ─── */

  /** @param {string} hex */
  #pick(hex) {
    if (this.disabled) return;
    const changed = same(hex) !== same(this.value);
    this.value = hex;
    if (changed) this.dispatchEvent(new Event('change', { bubbles: true }));
  }

  /** Arrow keys in a radio group: move and choose. @param {KeyboardEvent} e */
  #pickKey(e) {
    const all = /** @type {HTMLButtonElement[]} */ ([...this.querySelectorAll('.kit-sw[role="radio"]:not(:disabled)')]);
    const at = all.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
    if (at < 0) return;
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    let next = step === undefined ? { Home: 0, End: all.length - 1 }[e.key] : at + step;
    if (next === undefined) return;
    e.preventDefault();
    next = (next + all.length) % all.length;
    all[next].focus();
    this.#pick(/** @type {string} */ (all[next].dataset.hex));
  }

  #pickView() {
    const key = same(this.value);
    /** @type {{ group: string, items: { c: SwatchColour, i: number }[] }[]} */
    const groups = [];
    this.colours.forEach((c, i) => {
      const g = typeof c === 'object' ? c.group ?? '' : '';
      const last = groups.at(-1);
      if (last && last.group === g) last.items.push({ c, i });
      else groups.push({ group: g, items: [{ c, i }] });
    });
    const hexes = this.colours.map((c) => same(hexOf(c)));
    // The chosen swatch takes the Tab stop; without one, the first.
    const tabAt = Math.max(0, hexes.indexOf(key));
    const swatch = (/** @type {SwatchColour} */ c, /** @type {number} */ i) => {
      const on = hexes[i] === key;
      const name = this.#name(c, i);
      return html`<button type="button" class="kit-sw" role="radio" data-part="swatch" data-hex=${hexOf(c)}
        aria-checked=${String(on)} aria-label=${name} title=${name} tabindex=${i === tabAt ? '0' : '-1'}
        ?disabled=${this.disabled} .style=${`--swatch: ${hexOf(c)}`}
        @click=${() => this.#pick(hexOf(c))}></button>`;
    };
    return html`${this.#labelView()}<div class="kit-sw-pick" role="radiogroup" aria-label=${this.#shownLabel ? nothing : this.label || nothing} aria-labelledby=${this.#shownLabel ? this.#labelId : nothing}
      @keydown=${(/** @type {KeyboardEvent} */ e) => this.#pickKey(e)}>
      ${groups.map((g) => (g.group
        ? html`<div class="kit-sw-group"><span class="kit-sw-group-name" aria-hidden="true">${g.group}</span><div class="kit-sw-row">${g.items.map(({ c, i }) => swatch(c, i))}</div></div>`
        : html`<div class="kit-sw-row">${g.items.map(({ c, i }) => swatch(c, i))}</div>`))}
    </div>`;
  }

  /* ─── Edit ─── */

  /** The buttons of the toolbar: the swatches, then "+". @returns {HTMLButtonElement[]} */
  #tools() {
    return /** @type {HTMLButtonElement[]} */ ([...this.querySelectorAll('.kit-sw-tools > button')]);
  }

  /** @param {number} i */
  #focusTool(i) {
    const tools = this.#tools();
    if (!tools.length) return;
    this.#at = Math.min(Math.max(0, i), tools.length - 1);
    this.requestUpdate();
    this.updateComplete.then(() => this.#tools()[this.#at]?.focus());
  }

  /** @param {number} i  The swatch, or the length to add one. @param {HTMLElement} anchor */
  #open(i, anchor) {
    if (this.disabled || this.readonly) return;
    const list = this.hexes;
    if (i >= list.length) {
      if (list.length >= this.max) return;
      // A new swatch starts as the last colour (or white), and can be changed at once.
      this.#set([...list, list.at(-1) || '#ffffff']);
    }
    this.#editing = i;
    this.#at = i;
    this.requestUpdate();
    this.updateComplete.then(() => {
      const pop = /** @type {import('./popover.js').CdPopover | null} */ (this.querySelector(':scope > cd-popover'));
      const swatch = this.#tools()[i] ?? anchor;
      pop?.show(swatch);
    });
  }

  /** @param {number} i */
  #remove(i) {
    const list = this.hexes;
    if (this.disabled || this.readonly || list.length <= this.min || i < 0 || i >= list.length) return;
    const name = this.#name(this.colours[i], i);
    this.#set(list.filter((_, k) => k !== i));
    this.told = tr('removed', { name });
    this.#focusTool(Math.min(i, list.length - 2));
  }

  /** @param {number} from @param {number} to */
  #move(from, to) {
    const list = this.hexes;
    if (to < 0 || to >= list.length || from === to) return;
    const next = [...list];
    const [c] = next.splice(from, 1);
    next.splice(to, 0, c);
    this.#set(next);
    this.told = tr('moved', { name: c, n: to + 1, of: next.length });
  }

  /** @param {KeyboardEvent} e */
  #editKey(e) {
    const tools = this.#tools();
    const at = tools.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
    if (at < 0) return;
    const swatches = this.hexes.length;
    const onSwatch = at < swatches;
    if (e.altKey && onSwatch && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
      if (this.readonly || this.disabled) return;
      e.preventDefault();
      const to = at + (e.key === 'ArrowLeft' ? -1 : 1);
      if (to < 0 || to >= swatches) return;
      this.#move(at, to);
      this.#focusTool(to);
      return;
    }
    if ((e.key === 'Delete' || e.key === 'Backspace') && onSwatch) {
      e.preventDefault();
      this.#remove(at);
      return;
    }
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    const next = step === undefined ? { Home: 0, End: tools.length - 1 }[e.key] : (at + step + tools.length) % tools.length;
    if (next === undefined) return;
    e.preventDefault();
    this.#focusTool(next);
  }

  /** Dragging a swatch along the row moves it. @param {PointerEvent} e @param {number} i */
  #down(e, i) {
    if (this.disabled || this.readonly || e.button !== 0) return;
    this.#drag = { from: i, pointer: e.pointerId, x: e.clientX, moved: false };
  }

  /** @param {PointerEvent} e */
  #moveDrag(e) {
    const d = this.#drag;
    if (!d || e.pointerId !== d.pointer) return;
    if (!d.moved && Math.abs(e.clientX - d.x) < 6) return;
    if (!d.moved) {
      d.moved = true;
      /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
    }
    const tools = this.#tools().slice(0, this.hexes.length);
    const over = tools.findIndex((b) => { const r = b.getBoundingClientRect(); return e.clientX >= r.left && e.clientX < r.right; });
    if (over >= 0 && over !== d.from) {
      this.#move(d.from, over);
      d.from = over;
      this.#at = over;
    }
  }

  /** @param {PointerEvent} e */
  #up(e) {
    const d = this.#drag;
    if (!d || e.pointerId !== d.pointer) return;
    this.#drag = null;
    if (d.moved) {
      // The drag ends here: no click opens the picker.
      e.preventDefault();
      const stop = (/** @type {Event} */ c) => { c.stopPropagation(); c.preventDefault(); };
      this.addEventListener('click', stop, { capture: true, once: true });
      setTimeout(() => this.removeEventListener('click', stop, { capture: true }), 0);
      this.#focusTool(d.from);
    }
  }

  /** The picker in the popover, for the swatch being changed. */
  #editor() {
    const i = this.#editing;
    const hex = this.hexes[i];
    if (hex === undefined) return nothing;
    return html`<cd-colour-picker .value=${hex} ?alpha=${this.alpha} label=${this.#name(this.colours[i], i)}
        @input=${(/** @type {Event} */ e) => { e.stopPropagation(); this.#edited(i, /** @type {any} */ (e.target).value, false); }}
        @change=${(/** @type {Event} */ e) => { e.stopPropagation(); this.#edited(i, /** @type {any} */ (e.target).value, true); }}></cd-colour-picker>
      ${this.hexes.length > this.min ? html`<div class="kit-sw-foot"><cd-button small ghost danger icon="trash" label=${tr('remove')}
        @click=${() => { this.#closeEditor(); this.#remove(i); }}></cd-button></div>` : nothing}`;
  }

  /** @param {number} i @param {string} hex @param {boolean} done */
  #edited(i, hex, done) {
    const list = [...this.hexes];
    if (list[i] === hex && !done) return;
    list[i] = hex;
    this.colours = list;
    // Live while the picker moves; `change` only when a colour counts.
    if (done) this.dispatchEvent(new Event('change', { bubbles: true }));
    else this.dispatchEvent(new Event('input', { bubbles: true }));
  }

  #closeEditor() {
    /** @type {import('./popover.js').CdPopover | null} */ (this.querySelector(':scope > cd-popover'))?.hide();
  }

  #editView() {
    const list = this.hexes;
    const changeable = !this.disabled && !this.readonly;
    const tabAt = Math.min(this.#at, list.length + (changeable && list.length < this.max ? 0 : -1));
    return html`${this.#labelView()}<div class="kit-sw-tools" role="toolbar" aria-label=${this.#shownLabel ? nothing : this.label || nothing}
      aria-labelledby=${this.#shownLabel ? this.#labelId : nothing} aria-description=${changeable ? tr('keys') : nothing}
      @keydown=${(/** @type {KeyboardEvent} */ e) => this.#editKey(e)}
      @pointermove=${(/** @type {PointerEvent} */ e) => this.#moveDrag(e)}
      @pointerup=${(/** @type {PointerEvent} */ e) => this.#up(e)} @pointercancel=${() => { this.#drag = null; }}>
      ${repeat(list.map((hex, i) => ({ hex, i })), ({ i }) => i, ({ hex, i }) => {
        const name = this.#name(this.colours[i], i);
        return html`<button type="button" class="kit-sw" data-part="swatch" aria-label=${changeable ? tr('edit', { name }) : name} title=${name}
          tabindex=${i === tabAt ? '0' : '-1'} ?disabled=${this.disabled} .style=${`--swatch: ${hex}`}
          @pointerdown=${(/** @type {PointerEvent} */ e) => this.#down(e, i)}
          @click=${(/** @type {Event} */ e) => this.#open(i, /** @type {HTMLElement} */ (e.currentTarget))}></button>`;
      })}
      ${changeable && list.length < this.max ? html`<button type="button" class="kit-sw kit-sw-add" aria-label=${tr('add')} title=${tr('add')}
        tabindex=${tabAt === list.length ? '0' : '-1'} @click=${(/** @type {Event} */ e) => this.#open(list.length, /** @type {HTMLElement} */ (e.currentTarget))}>${icon('plus')}</button>` : nothing}
    </div>
    <cd-popover label=${this.label} .content=${() => this.#editor()}
      @close=${(/** @type {Event} */ e) => { if (!/** @type {any} */ (e.currentTarget).open) this.#editing = -1; }}></cd-popover>
    <span class="vh" role="status">${this.told}</span>`;
  }

  /** Whether the label shows (and names the group). */
  get #shownLabel() {
    return !this.hideLabel && !!this.label;
  }

  #labelView() {
    return this.#shownLabel ? html`<span class="kit-label" id=${this.#labelId}>${this.label}</span>` : nothing;
  }

  render() {
    return this.mode === 'pick' ? this.#pickView() : this.#editView();
  }
}
customElements.define('cd-swatches', CdSwatches);

/* ─── <cd-reaction-swatch>: a reaction's look in a small LED plate ─── */

/** How long a reaction's animation takes, in ms: a pulse's rounds, the others their duration (the service's defaults when left out). @param {any} e */
function playMs(e) {
  if (e?.type === 'pulse') return (Number(e.count) || 3) * (Number(e.period_ms) || 300);
  return Number(e?.duration_ms) || ({ flash: 450, ripple: 900, strobe: 600, sweep: 700, solid: 1000 })[/** @type {'flash'} */ (e?.type)] || 600;
}

const KINDS = new Set(['flash', 'ripple', 'pulse', 'strobe', 'sweep', 'solid']);

/**
 * A reaction's look in a small LED plate: its colour, drawn as the kind of
 * animation it is (a flash fills the plate, a ripple is a ring, a pulse a dot, a
 * strobe bars, a sweep a band, a steady colour fills it and stays), still until
 * play() plays it once.
 *
 * `effect` is a reaction's effect (`{ type, color, duration_ms, count, period_ms,
 * hz, angle }`, docs/develop/api/scene.md, "Scene"); without one the plate is empty (nothing
 * happens). `off` dims it (a reaction that is off). The picture is decoration:
 * the words beside it say what it is, so it is hidden from screen readers.
 *
 * play() runs the animation once, as long as the effect takes (a pulse its
 * rounds, a strobe its flashes at its rate, never more than 3 a second); with
 * reduced motion it doesn't move (css/kit/reaction-swatch.css).
 */
export class CdReactionSwatch extends CdElement {
  static properties = {
    effect: { attribute: false },
    off: { type: Boolean, reflect: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.effect = null;
    this.off = false;
  }

  /** The kind drawn, or '' for none. */
  get kind() {
    const t = isObj(this.effect) ? this.effect.type : '';
    // An animation plays as a flash of its first colour: the plate is too small for more.
    if (t === 'animation') return 'flash';
    return KINDS.has(t) ? t : '';
  }

  willUpdate() {
    this.setAttribute('aria-hidden', 'true');
    this.dataset.part = 'swatch';
  }

  /** The colour and timings go through the CSSOM (the content security policy allows it). */
  updated() {
    const e = isObj(this.effect) ? this.effect : {};
    const colour = normHex(String(e.color || (e.type === 'animation' ? e.tracks?.find((/** @type {any} */ x) => x?.colors?.length)?.colors[0] : '') || ''));
    if (colour) this.style.setProperty('--rx-c', colour); else this.style.removeProperty('--rx-c');
    const ms = Math.max(200, Math.min(4000, playMs(e)));
    this.style.setProperty('--rx-d', `${ms}ms`);
    if (e.type === 'pulse') {
      const n = Math.max(1, Math.min(8, Math.round(Number(e.count) || 3)));
      this.style.setProperty('--rx-n', String(n));
      this.style.setProperty('--rx-d', `${Math.round(ms / n)}ms`);
    } else if (e.type === 'strobe') {
      const hz = Math.max(0.5, Math.min(3, Number(e.hz) || 3));
      const period = Math.round(1000 / hz);
      this.style.setProperty('--rx-d', `${period}ms`);
      this.style.setProperty('--rx-n', String(Math.max(1, Math.round(ms / period))));
    } else this.style.setProperty('--rx-n', '1');
    const a = ((Number(e.angle) || 0) % 360 + 360) % 360;
    this.dataset.dir = a > 135 && a < 225 ? 'back' : a >= 45 && a <= 135 ? 'down' : a > 225 && a < 315 ? 'up' : 'on';
  }

  /** Plays the look once. */
  play() {
    const plate = this.querySelector('.rx-plate');
    if (!plate || !this.kind) return;
    plate.classList.remove('play');
    void (/** @type {HTMLElement} */ (plate).offsetWidth);
    plate.classList.add('play');
  }

  render() {
    const kind = this.kind;
    return html`<span class="rx-plate" data-kind=${kind || 'none'}
      @animationend=${(/** @type {AnimationEvent} */ e) => /** @type {HTMLElement} */ (e.currentTarget).classList.remove('play')}>${kind
      ? html`<i class="rx-light"></i>` : nothing}</span>`;
  }
}
customElements.define('cd-reaction-swatch', CdReactionSwatch);
