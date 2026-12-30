// @ts-check
// <cd-card>: a surface that groups content, with a heading if it has one.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import './help.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.card', {
  about: 'About {name}',
  aboutThis: 'About this',
});

/**
 * Its content is its children; the heading row (`heading`, a quieter `sub`
 * after it in the same title ("RTX 3090 · 01:00.0"), a "?" with `help`, a
 * `hint` after the heading with its own quieter `hint-sub` ("Graphics card
 * RTX 3090 · PCIEX16_1") and `actions`, a template, at the end) comes before
 * them. `flush` drops the padding (a table that reaches the edges); `level` is
 * the heading's level (2 by default).
 *
 * `collapsible` makes the heading (with its hint) a button that shows or hides
 * the content; `collapsed` is the state, and `toggle` tells listeners on the
 * element when the button changed it. An owner that keeps the state (in storage)
 * may also leave the content out while it is collapsed.
 *
 * A card is a size container: what it holds adapts to the card's width.
 */
export class CdCard extends CdElement {
  static properties = {
    heading: {},
    sub: {},
    hint: {},
    hintSub: { attribute: 'hint-sub' },
    help: {},
    actions: { attribute: false },
    flush: { type: Boolean, reflect: true },
    level: { type: Number },
    collapsible: { type: Boolean },
    collapsed: { type: Boolean, reflect: true },
  };

  constructor() {
    super();
    this.heading = '';
    this.sub = '';
    this.hint = '';
    this.hintSub = '';
    this.help = '';
    /** @type {unknown} */
    this.actions = null;
    this.flush = false;
    this.level = 2;
    this.collapsible = false;
    this.collapsed = false;
  }

  #toggle() {
    this.collapsed = !this.collapsed;
    this.dispatchEvent(new Event('toggle'));
  }

  render() {
    if (!this.heading && !this.actions) return nothing;
    // With a second part, the first gives way (an ellipsis) and the second stays whole.
    const two = (/** @type {unknown} */ main, /** @type {string} */ second) => (second
      ? html`<span class="kit-card-two"><span class="kit-card-main">${main}</span><span class="kit-card-sub">${' · '}${second}</span></span>`
      : main);
    const hint = this.hint ? html`<span class="hint">${two(this.hint, this.hintSub)}</span>` : nothing;
    const text = this.collapsible
      ? html`<button type="button" class="kit-card-toggle" aria-expanded=${this.collapsed ? 'false' : 'true'} @click=${() => this.#toggle()}>${icon('chev', 'chev')}<span>${two(this.heading, this.sub)}</span>${this.hint
        ? html` ${hint}` : nothing}</button>`
      : two(this.heading, this.sub);
    const title = this.level === 3
      ? html`<h3 class="kit-card-title">${text}</h3>`
      : html`<h2 class="kit-card-title">${text}</h2>`;
    return html`<div class="kit-card-head">
      ${this.heading ? title : nothing}
      ${this.help ? html`<cd-help label=${this.heading ? t('about', { name: this.heading }) : t('aboutThis')} .text=${this.help}></cd-help>` : nothing}
      ${this.hint && !this.collapsible ? hint : nothing}
      ${this.actions ? html`<div class="kit-card-actions">${this.actions}</div>` : nothing}
    </div>`;
  }
}
customElements.define('cd-card', CdCard);
