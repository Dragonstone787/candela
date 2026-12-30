// @ts-check
// <cd-keyboard>: a drawn keyboard whose keys can be changed over, two at a time.
//
//   <cd-keyboard label="Keys" shape="iso" .keys=${preview.keys}
//     @swap=${(e) => change(e.detail.a, e.detail.b)}></cd-keyboard>
//   <cd-keyboard picture label="US with German letters" .keys=${preview.keys}></cd-keyboard>
//
// API
// - `keys`: what each key types, as `POST /api/keyboard/preview` gives it
//   (lib/keyboard.js, Key). A key that `changed` types something else than in the
//   layout it is made from: it is marked. A place without a key in the list can't
//   be picked.
// - `shape`: "iso" (European, the default) or "ansi" (American).
// - `label` names the drawing for screen readers. `disabled`: it only shows.
// - `picture`: a small one to look at, as wide as its place, with one sign per key.
// - `swap` (bubbling) tells listeners which two were picked: `detail` is
//   `{ a, b }`, their places as browsers name them (`KeyY`). The owner changes
//   them over and gives the new `keys`.
//
// Two keys are picked with a click, or by pressing them on the real keyboard while
// the focus is in the drawing. That goes by where a key is, so it is right with any
// layout on. The arrow keys, Home and End move between the keys, Enter and Space
// pick, and Escape lets go of the first one. The keys that type no character are
// drawn for orientation only.
//
// Fifteen keys wide, as wide as there is room, up to a real key's size; where a key
// would get too small to hit it scrolls sideways.

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { keyName, keyboardRows, nextKey, onKey } from '../lib/keyboard.js';
import { messages } from '../lib/i18n.js';

/** The words it says, in one place for translations. */
const t = messages('shell.kit.keyboard', {
  changed: '{key}, changed',
  picked: '{key} is picked. Pick the key to change it over with.',
  swapped: '{a} and {b} have changed places.',
  noKey: 'No key',
});

/** The ways the keys of the keyboard move the focus. @type {Record<string, 'left' | 'right' | 'up' | 'down' | 'first' | 'last'>} */
const WAYS = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down', Home: 'first', End: 'last' };

export class CdKeyboard extends CdElement {
  static properties = {
    keys: { attribute: false },
    shape: {},
    label: {},
    disabled: { type: Boolean, reflect: true },
    picture: { type: Boolean, reflect: true },
    picked: { state: true },
    at: { state: true },
    said: { state: true },
  };

  constructor() {
    super();
    /** @type {import('../lib/keyboard.js').Key[]} */
    this.keys = [];
    /** @type {string} */
    this.shape = 'iso';
    this.label = '';
    this.disabled = false;
    this.picture = false;
    /** The place picked first, or ''. */
    this.picked = '';
    /** The place Tab leads to. */
    this.at = 'KeyQ';
    /** What screen readers hear about the last pick. */
    this.said = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'keyboard';
  }

  get #rows() {
    return keyboardRows(this.shape, { ro: this.keys.some((k) => k.code === 'IntlRo') });
  }

  /** @param {string} code */
  #name(code) {
    return keyName(this.keys.find((k) => k.code === code)) || t('noKey');
  }

  /** @param {string} code */
  async #focus(code) {
    this.at = code;
    await this.updateComplete;
    /** @type {HTMLElement | null} */ (this.querySelector(`[data-code="${code}"]`))?.focus();
  }

  /** @param {string} code */
  #pick(code) {
    if (this.disabled || !this.keys.some((k) => k.code === code)) return;
    this.at = code;
    if (!this.picked) {
      this.picked = code;
      this.said = t('picked', { key: this.#name(code) });
      return;
    }
    const a = this.picked;
    this.picked = '';
    this.said = '';
    if (a === code) return;
    this.said = t('swapped', { a: this.#name(a), b: this.#name(code) });
    this.dispatchEvent(new CustomEvent('swap', { detail: { a, b: code }, bubbles: true }));
  }

  /** @param {KeyboardEvent} e */
  #keydown(e) {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.key === 'Escape' && this.picked) {
      // The dialog around it stays open.
      e.preventDefault();
      e.stopPropagation();
      this.picked = '';
      this.said = '';
      return;
    }
    if (WAYS[e.key]) {
      e.preventDefault();
      this.#focus(nextKey(this.#rows, this.at, WAYS[e.key]));
      return;
    }
    // A key that types: the one at its place, whatever it types now. It is no shortcut
    // of the page's then.
    if (this.disabled || !this.#rows.flat().some((k) => k.code && k.code === e.code)) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.repeat) return;
    this.#pick(e.code);
    this.#focus(e.code);
  }

  /** @param {import('../lib/keyboard.js').Drawn} drawn */
  #key(drawn) {
    const w = `--w: ${drawn.w}`;
    if (!drawn.code) return html`<span class="kit-key other" aria-hidden="true" .style=${w}>${drawn.sign}</span>`;
    const key = this.keys.find((k) => k.code === drawn.code);
    const on = onKey(key);
    const name = this.#name(drawn.code);
    const at = (/** @type {string} */ cls, /** @type {string} */ text, /** @type {any} */ typed) => (text
      ? html`<span class=${typed?.accent ? `${cls} accent` : cls}>${text}</span>` : nothing);
    return html`<button type="button" class=${on.letter ? 'kit-key letter' : 'kit-key'} data-code=${drawn.code} .style=${w}
      tabindex=${this.at === drawn.code ? '0' : '-1'} ?disabled=${this.disabled || !key} ?data-changed=${!!key?.changed}
      aria-pressed=${this.picked === drawn.code ? 'true' : 'false'} aria-label=${key?.changed ? t('changed', { key: name }) : name}
      @click=${() => this.#pick(drawn.code)}>${at('s', on.shift, key?.shift)}${at('p', on.plain, key?.plain)}${at('g', on.altgr, key?.altgr)}${at('sg', on.shiftAltgr, key?.shift_altgr)}</button>`;
  }

  /** A key of the small picture. @param {import('../lib/keyboard.js').Drawn} drawn */
  #sign(drawn) {
    const key = this.keys.find((k) => k.code === drawn.code);
    const on = onKey(key);
    return html`<span class=${drawn.code ? 'kit-key' : 'kit-key other'} ?data-changed=${!!key?.changed} .style=${`--w: ${drawn.w}`}>${drawn.code ? on.plain || on.shift : ''}</span>`;
  }

  /** The key Tab leads to is one there is. */
  willUpdate() {
    const codes = this.#rows.flat().filter((k) => this.keys.some((x) => x.code === k.code)).map((k) => k.code);
    if (!codes.includes(this.at) && codes.length) this.at = codes.includes('KeyQ') ? 'KeyQ' : codes[0];
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    /** @type {HTMLElement | null} */ (this.querySelector('.kit-key[tabindex="0"]'))?.focus(opts);
  }

  render() {
    if (this.picture) {
      return html`<div class="kit-keyboard small" role="img" aria-label=${this.label || nothing}>
        ${this.#rows.map((row) => html`<div class="kit-keyboard-row">${row.map((k) => this.#sign(k))}</div>`)}
      </div>`;
    }
    return html`<div class="kit-keyboard-scroll">
        <div class="kit-keyboard" role="group" aria-label=${this.label || nothing} @keydown=${(/** @type {KeyboardEvent} */ e) => this.#keydown(e)}>
          ${this.#rows.map((row) => html`<div class="kit-keyboard-row">${row.map((k) => this.#key(k))}</div>`)}
        </div>
      </div>
      <span class="vh" role="status">${this.said}</span>`;
  }
}
customElements.define('cd-keyboard', CdKeyboard);
