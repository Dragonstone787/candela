// @ts-check
// <cd-button>: every button of the kit (docs/develop/website-kit.md, "The kit").

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';

/**
 * A button with a label, an icon before the label, or only an icon (then `label`
 * names it for screen readers and the tooltip). `full-label` names it for
 * screen readers when the label needs what it is for ("Effects of Speakers" for
 * one of several "Effects"); it starts with the label, which still shows.
 *
 * Looks: plain, `primary`, `ghost` and `danger` (red text; with `primary` a red
 * button, for confirming a deletion), each also `small`. `type="submit"` submits
 * the form around it. With `href` it is a link that looks like a button (it goes
 * to another page, such as Settings).
 *
 * States: `disabled`; `busy` while what it started runs (see run()): it keeps the
 * keyboard focus, tells screen readers it is busy, shows a turning ring where
 * its icon was (still, with reduced motion) and `busy-label` if it has one, and
 * ignores clicks; `pressed` ("true" or "false") makes it a toggle.
 *
 * Clicks reach `@click` listeners on the element, except while it is disabled or
 * busy. On a touch screen every button is a 44 px target, `small` ones too
 * (css/kit/button.css).
 */
export class CdButton extends CdElement {
  static properties = {
    label: {},
    icon: {},
    primary: { type: Boolean },
    ghost: { type: Boolean },
    danger: { type: Boolean },
    small: { type: Boolean },
    iconOnly: { type: Boolean, attribute: 'icon-only' },
    fullLabel: { attribute: 'full-label' },
    disabled: { type: Boolean, reflect: true },
    busy: { type: Boolean, reflect: true },
    busyLabel: { attribute: 'busy-label' },
    type: {},
    href: {},
    pressed: { converter: { fromAttribute: (/** @type {string | null} */ v) => (v === null ? undefined : v !== 'false') } },
  };

  constructor() {
    super();
    this.label = '';
    this.icon = '';
    this.primary = false;
    this.ghost = false;
    this.danger = false;
    this.small = false;
    this.iconOnly = false;
    this.fullLabel = '';
    this.disabled = false;
    this.busy = false;
    /** @type {string} */
    this.busyLabel = '';
    /** @type {'button' | 'submit'} */
    this.type = 'button';
    this.href = '';
    /** @type {boolean | undefined} */
    this.pressed = undefined;
    // Clicks while disabled or busy end here, before any listener on the element
    // (and before a submit button submits).
    this.addEventListener('click', (e) => {
      if (!this.disabled && !this.busy) return;
      e.preventDefault();
      e.stopImmediatePropagation();
    }, { capture: true });
  }

  /** The inner button (or link), for focus. */
  get button() {
    return /** @type {HTMLButtonElement | null} */ (this.querySelector(':scope > :is(button, a)'));
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    this.button?.focus(opts);
  }

  /**
   * Shows the busy state while `fn` runs, and returns what it returns.
   * @template T
   * @param {() => Promise<T> | T} fn
   * @returns {Promise<T>}
   */
  async run(fn) {
    this.busy = true;
    try {
      return await fn();
    } finally {
      this.busy = false;
    }
  }

  render() {
    const only = this.iconOnly;
    const cls = only
      ? ['icon-btn', this.small && 'sm', this.danger && 'danger']
      : ['btn', this.primary && 'primary', this.ghost && 'ghost', this.danger && 'danger', this.small && 'sm'];
    if (this.busy) cls.push('busy');
    const text = this.busy && this.busyLabel ? this.busyLabel : this.label;
    const mark = this.busy ? html`<span class="kit-spin" aria-hidden="true"></span>` : this.icon ? icon(this.icon) : nothing;
    // An icon alone is named by its long name where it has one ("Remove Spotify").
    const name = only ? this.fullLabel || this.label : this.fullLabel || nothing;
    if (this.href) {
      return html`<a class=${cls.filter(Boolean).join(' ')} href=${this.href} aria-label=${name}
        title=${only ? name : nothing}>${mark}${only ? nothing : html`<span>${text}</span>`}</a>`;
    }
    return html`<button type=${this.type === 'submit' ? 'submit' : 'button'} class=${cls.filter(Boolean).join(' ')}
      ?disabled=${this.disabled}
      aria-disabled=${this.busy ? 'true' : nothing}
      aria-busy=${this.busy ? 'true' : nothing}
      aria-label=${name}
      title=${only ? name : nothing}
      aria-pressed=${this.pressed === undefined ? nothing : String(this.pressed)}
    >${mark}${only ? nothing : html`<span>${text}</span>`}</button>`;
  }
}
customElements.define('cd-button', CdButton);
