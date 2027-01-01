// @ts-check
// <cd-pattern-colours>: a track's colours as a row to choose from, for a pattern's tools and
// a shape's keyframe: a click chooses one, a second click on the chosen one or + opens the
// colour picker, in which it can be taken away too.
//
//   <cd-pattern-colours .colours=${track.colors} .colour=${1} ?off=${false}
//     @colour=${(e) => choose(e.detail.n)} @colours=${(e) => keep(e.detail)}></cd-pattern-colours>
//
// `off`: none is chosen now (the eraser is). Events (bubbling), one for each thing done:
// `colour` { n } (1 to 8), `colours` { colours, added, removed, done } (`added`: the number
// of a new colour, which is then the chosen one; `removed`: of the one taken away, those
// after it count one lower; else 0).

import { CdElement } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { LIMITS } from '../../lib/animations.js';
import { messages } from '../../lib/i18n.js';
import '../../kit/button.js';
import '../../kit/popover.js';
import '../../kit/colour.js';

const t = messages('lighting.animation.pattern.colours', {
  colours: 'Colours',
  colour: 'Colour {n}',
  change: 'Change colour {n}',
  add: 'Add a colour',
  remove: 'Remove',
});

/** Colours added with +, the first the track doesn't have yet. */
const MORE = ['#ff2a6d', '#ffae00', '#fff3e0', '#7a1238', '#2b7bff', '#1fd18a', '#a040ff', '#ffffff'];

export class CdPatternColours extends CdElement {
  static properties = {
    colours: { attribute: false },
    colour: { type: Number },
    off: { type: Boolean },
    _editing: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} */
    this.colours = ['#ffffff'];
    this.colour = 1;
    this.off = false;
    /** The colour in the picker, from 1. */
    this._editing = 0;
    /** A colour just added, whose picker opens once its swatch is there. */
    this.fresh = 0;
  }

  /** @param {string} type @param {any} detail */
  tell(type, detail) { this.dispatchEvent(new CustomEvent(type, { bubbles: true, detail })); }

  get pop() { return /** @type {import('../../kit/popover.js').CdPopover | null} */ (this.querySelector('.pat-colour-pop')); }

  updated() {
    if (!this.fresh || this.colours.length < this.fresh) return;
    const at = /** @type {HTMLElement | null} */ (this.querySelector(`[data-colour="${this.fresh}"]`));
    this.fresh = 0;
    if (at) this.pop?.show(at);
  }

  /** A click on colour `n`: chosen, or its picker when it already was. @param {number} n @param {HTMLElement} at */
  choose(n, at) {
    if (n === this.colour && !this.off) { this._editing = n; this.pop?.show(at); return; }
    this.tell('colour', { n });
  }

  add() {
    if (this.colours.length >= LIMITS.colors) return;
    const next = MORE.find((c) => !this.colours.includes(c)) ?? '#ffffff';
    const n = this.colours.length + 1;
    this._editing = n;
    this.fresh = n;
    this.tell('colours', { colours: [...this.colours, next], added: n, removed: 0, done: true });
  }

  /** @param {Event} e @param {boolean} done */
  picked(e, done) {
    e.stopPropagation();
    const n = this._editing, hex = /** @type {any} */ (e.target).value;
    if (!n || typeof hex !== 'string' || !/^#[0-9a-f]{6}$/i.test(hex)) return;
    this.tell('colours', { colours: this.colours.map((c, i) => (i === n - 1 ? hex : c)), added: 0, removed: 0, done });
  }

  takeAway() {
    const n = this._editing;
    this.pop?.hide();
    if (!n || this.colours.length <= 1) return;
    this.tell('colours', { colours: this.colours.filter((_, i) => i !== n - 1), added: 0, removed: n, done: true });
  }

  picker() {
    const n = this._editing, hex = this.colours[n - 1];
    if (!hex) return nothing;
    return html`<cd-colour-picker .value=${hex} label=${t('colour', { n })}
        @input=${(/** @type {Event} */ e) => this.picked(e, false)} @change=${(/** @type {Event} */ e) => this.picked(e, true)}></cd-colour-picker>
      ${this.colours.length > 1 ? html`<div class="pat-colour-foot"><cd-button small ghost danger icon="trash" label=${t('remove')} data-role="remove-colour"
        @click=${() => this.takeAway()}></cd-button></div>` : nothing}`;
  }

  /** The arrow keys move along the colours and choose, as in a group of radio buttons. @param {KeyboardEvent} e @param {number} n */
  key(e, n) {
    const by = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
    if (!by) return;
    e.preventDefault();
    const next = ((n - 1 + by + this.colours.length) % this.colours.length) + 1;
    this.tell('colour', { n: next });
    /** @type {HTMLElement | null} */ (this.querySelector(`[data-colour="${next}"]`))?.focus();
  }

  render() {
    return html`<div class="pat-colours" role="radiogroup" aria-label=${t('colours')}>
        ${this.colours.map((hex, i) => {
          const n = i + 1, on = !this.off && n === this.colour;
          return html`<button type="button" role="radio" class=${`pat-colour${on ? ' is-on' : ''}`} data-colour=${n} aria-checked=${String(on)}
            title=${on ? t('change', { n }) : t('colour', { n })} aria-label=${t('colour', { n })} tabindex=${on || (this.off && n === 1) ? '0' : '-1'}
            .style=${`--swatch:${hex}`} @click=${(/** @type {Event} */ e) => this.choose(n, /** @type {HTMLElement} */ (e.currentTarget))}
            @keydown=${(/** @type {KeyboardEvent} */ e) => this.key(e, n)}></button>`;
        })}
        ${this.colours.length < LIMITS.colors ? html`<cd-button icon-only small ghost icon="plus" label=${t('add')} data-role="add-colour"
          @click=${() => this.add()}></cd-button>` : nothing}
      </div>
      <cd-popover class="pat-colour-pop" label=${t('colours')} .content=${() => this.picker()}
        @close=${(/** @type {any} */ e) => { if (!e.currentTarget.open) this._editing = 0; }}></cd-popover>`;
  }
}
customElements.define('cd-pattern-colours', CdPatternColours);
