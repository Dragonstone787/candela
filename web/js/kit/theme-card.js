// @ts-check
// <cd-theme-card>: a theme in a gallery, as a miniature of Candela drawn in the
// theme's own colours (docs/develop/themes.md).

import { CdElement } from '../base/element.js';
import { html, live, nothing } from '../base/lit.js';
import { messages } from '../lib/i18n.js';
import { clearRoles, setRoles } from '../theme/apply.js';

const t = messages('shell.kit.theme-card', { preview: 'Preview: {name}' });

/**
 * A radio button: cards with the same `name` are one choice, which Tab reaches
 * and the arrow keys move; `change` tells listeners on the element that it was
 * picked. With `multiple` it is a check box, one of several to tick, and
 * `change` tells of ticking and unticking. `heading` is the theme's name, `tag`
 * where it comes from ("Candela", "VS Code", "Yours"), `note` a line under it
 * ("shows now"). `roles` are the theme's resolved roles (the engine's
 * `resolve().roles`), which the miniature takes; until they come it shows an
 * empty frame. With `preview` the card is only a picture of the theme, as an
 * editor shows what it makes: nothing to pick. With `pair` it is a light and a
 * dark theme that go together, as one choice: its miniature is cut from corner
 * to corner, the light theme (`roles`) above the cut and the dark one
 * (`darkRoles`) below it.
 */
export class CdThemeCard extends CdElement {
  static properties = {
    name: {},
    value: {},
    heading: {},
    tag: {},
    note: {},
    checked: { type: Boolean, reflect: true },
    disabled: { type: Boolean, reflect: true },
    multiple: { type: Boolean },
    preview: { type: Boolean },
    pair: { type: Boolean },
    roles: { attribute: false },
    darkRoles: { attribute: false },
  };

  constructor() {
    super();
    this.name = '';
    this.value = '';
    this.heading = '';
    this.tag = '';
    this.note = '';
    this.checked = false;
    this.disabled = false;
    this.multiple = false;
    this.preview = false;
    this.pair = false;
    /** @type {Record<string, string> | null} */
    this.roles = null;
    /** @type {Record<string, string> | null} */
    this.darkRoles = null;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'theme-card';
  }

  /** @param {Event} e */
  #pick(e) {
    e.stopPropagation();
    const on = /** @type {HTMLInputElement} */ (e.target).checked;
    // A radio button tells only of being picked; the one that lost says nothing.
    if (!on && !this.multiple) return;
    this.checked = on;
    this.dispatchEvent(new Event('change', { bubbles: true }));
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    /** @type {HTMLInputElement | null} */ (this.querySelector('input'))?.focus(opts);
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    if (!changed.has('roles') && !changed.has('darkRoles') && !changed.has('pair')) return;
    const [mini, dark] = /** @type {NodeListOf<HTMLElement>} */ (this.querySelectorAll('.kit-theme-mini'));
    paint(mini, this.roles);
    paint(dark, this.darkRoles);
  }

  render() {
    // The miniature is a picture; the button's name is the text under it, as one line.
    const name = [this.heading, this.tag, this.note].filter(Boolean).join(', ');
    if (this.preview) return html`<div class="kit-theme-card kit-theme-preview" role="img" aria-label=${t('preview', { name })}>${this.picture()}</div>`;
    return html`<label class="kit-theme-card">
      <input type=${this.multiple ? 'checkbox' : 'radio'} class="kit-theme-input" name=${this.name || nothing} value=${this.value} aria-label=${name}
        .checked=${live(this.checked)} ?disabled=${this.disabled} @change=${(/** @type {Event} */ e) => this.#pick(e)}>
      ${this.picture()}
    </label>`;
  }

  /** The miniature (a pair's two, one over the other) and the name under it. */
  picture() {
    return html`${this.pair ? html`<span class="kit-theme-pair">${mini()}${mini()}</span>` : mini()}
      <span class="kit-theme-text" aria-hidden="true"><span class="kit-theme-name">${this.heading}</span>${this.tag
        ? html`<span class="kit-theme-tag">${this.tag}</span>` : nothing}${this.note
        ? html`<span class="kit-theme-note">${this.note}</span>` : nothing}</span>`;
  }
}
customElements.define('cd-theme-card', CdThemeCard);

/** A miniature of Candela: the navigation, a heading, four cards in the series colours, OK, warning and problem as dots and a button; paint() gives it a theme's colours. */
function mini() {
  return html`<span class="kit-theme-mini kit-theme-empty" aria-hidden="true">
    <span class="kit-theme-nav"><i class="on"></i><i></i><i></i><i></i></span>
    <span class="kit-theme-main">
      <span class="kit-theme-head"><b></b><i></i></span>
      <span class="kit-theme-tiles">
        <span class="kit-theme-tile"><b class="s1"></b><i></i></span>
        <span class="kit-theme-tile"><b class="s2"></b><i></i></span>
        <span class="kit-theme-tile"><b class="s3"></b><i></i></span>
        <span class="kit-theme-tile"><b class="s4"></b><i></i></span>
      </span>
      <span class="kit-theme-foot"><span class="kit-theme-states"><i class="ok"></i><i class="warn"></i><i class="bad"></i></span><span class="kit-theme-button"></span></span>
    </span>
  </span>`;
}

/**
 * Draws a miniature in a theme's roles, or empty until they come.
 * @param {HTMLElement | undefined} el @param {Record<string, string> | null} roles
 */
export function paint(el, roles) {
  if (!el) return;
  if (roles) setRoles(roles, el);
  else clearRoles(el);
  el.classList.toggle('kit-theme-empty', !roles);
}
