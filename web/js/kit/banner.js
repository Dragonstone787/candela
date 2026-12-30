// @ts-check
// <cd-banner>: a message about the whole app, under the page header: Candela
// isn't answering, an update is ready, settings can't be saved. And the safety
// banner (a fan stopped, a part too hot), which nothing on the page can cover.
//
//   <cd-banner tone="warn" heading="Settings can’t be saved" text="The disk is full."
//     .actions=${html`<cd-button small label="Try again" @click=${retry}></cd-button>`}
//     dismissible @close=${() => forget()}></cd-banner>
//
// API
// - `tone`: "info" (the default), "ok", "warn", "bad" or "safety".
// - `heading` (first, in bold) and `text`: a string, or a template with links.
// - `actions`: a template of buttons or links, after the text (under it when
//   the banner is narrow).
// - `dismissible`: a × that hides it (the `hidden` attribute); `close` (not
//   bubbling) tells the owner, who may remember it. The focus goes on to what
//   follows the banner.
// - Screen readers hear it when it appears: a status, an alert for "bad" and
//   "safety".
// - data-part="banner"; the safety banner's is "safety".
//
// The safety banner (tone "safety") shows in the browser's top layer, as a
// manual popover, while it is in the page: over everything the page and a theme
// draw, and over dialogs and popovers that open after it, as it is raised again
// when one does. The shell puts it in <body>; the rules of `@layer safety` keep it
// visible whatever a theme does. `inline` shows it in the flow instead (the kit
// page's sample).

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { tabbables } from '../core.js';
import { privateText } from './secret.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.banner', {
  dismiss: 'Dismiss',
});

const TONE_ICON = /** @type {Record<string, string>} */ ({ info: 'info', ok: 'check', warn: 'warn', bad: 'warn', safety: 'warn' });

export class CdBanner extends CdElement {
  static properties = {
    tone: { reflect: true },
    heading: {},
    text: {},
    actions: { attribute: false },
    dismissible: { type: Boolean },
    inline: { type: Boolean, reflect: true },
  };

  constructor() {
    super();
    /** @type {'info' | 'ok' | 'warn' | 'bad' | 'safety'} */
    this.tone = 'info';
    this.heading = '';
    /** @type {unknown} */
    this.text = '';
    /** @type {unknown} */
    this.actions = null;
    this.dismissible = false;
    this.inline = false;
  }

  /** A safety banner in the top layer (not the kit page's sample). */
  get #onTop() {
    return this.tone === 'safety' && !this.inline;
  }

  connectedCallback() {
    super.connectedCallback();
    const signal = this.life;
    // A popover or a dialog shown after the safety banner would sit over it.
    document.addEventListener('toggle', (e) => {
      if (/** @type {ToggleEvent} */ (e).newState === 'open') this.#raise(e.target);
    }, { capture: true, signal });
    const seen = new MutationObserver((records) => {
      for (const r of records) if (r.target instanceof HTMLDialogElement && r.target.open) this.#raise(r.target);
    });
    seen.observe(document.documentElement, { subtree: true, attributeFilter: ['open'] });
    signal.addEventListener('abort', () => seen.disconnect());
  }

  /** Shows the safety banner again, on top of `other`, just shown. @param {EventTarget | null} other */
  #raise(other) {
    if (!this.#onTop || other === this || !this.matches(':popover-open')) return;
    // Another safety banner raises itself; the two would raise each other for ever.
    if (other instanceof Element && other.matches('[data-part="safety"]')) return;
    const focused = this.contains(document.activeElement) ? /** @type {HTMLElement} */ (document.activeElement) : null;
    this.hidePopover();
    this.showPopover();
    focused?.focus({ preventScroll: true });
  }

  willUpdate() {
    this.dataset.part = this.tone === 'safety' ? 'safety' : 'banner';
    this.setAttribute('role', this.tone === 'bad' || this.tone === 'safety' ? 'alert' : 'status');
    if (this.#onTop) {
      this.setAttribute('popover', 'manual');
    } else if (this.hasAttribute('popover')) {
      if (this.matches(':popover-open')) this.hidePopover();
      this.removeAttribute('popover');
    }
  }

  updated() {
    if (this.#onTop && this.isConnected && !this.hidden && !this.matches(':popover-open')) this.showPopover();
  }

  /** × hides it; the focus goes on to what follows it, as × goes. */
  #dismiss() {
    const all = tabbables(document.body);
    const after = all.find((el) => !this.contains(el) && (this.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING));
    const before = all.filter((el) => !this.contains(el) && (this.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_PRECEDING)).at(-1);
    if (this.matches(':popover-open')) this.hidePopover();
    this.hidden = true;
    (after ?? before)?.focus();
    this.dispatchEvent(new Event('close'));
  }

  render() {
    // Private parts (an address, a user name) are blurred until a click; not a
    // safety banner's words: css/safety.css keeps those free of any blur.
    const words = this.tone === 'safety' ? (/** @type {unknown} */ x) => x : privateText;
    // The host is the box (and the popover); the grid inside follows its width.
    return html`<div class="kit-banner">${icon(TONE_ICON[this.tone] ?? 'info', 'kit-banner-icon')}<div class="kit-banner-body">${this.heading
      ? html`<strong class="kit-banner-heading">${words(this.heading)}</strong> ` : nothing}${this.text
      ? html`<span class="kit-banner-text">${words(this.text)}</span>` : nothing}</div>${this.actions
      ? html`<div class="kit-banner-actions">${this.actions}</div>` : nothing}${this.dismissible
      ? html`<button type="button" class="icon-btn kit-banner-close" aria-label=${t('dismiss')}
          @click=${() => this.#dismiss()}>${icon('x')}</button>` : nothing}</div>`;
  }
}
customElements.define('cd-banner', CdBanner);
