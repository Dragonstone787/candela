// @ts-check
// <cd-sheet>: a panel at the side of the window on a desktop, and up from the
// bottom on a phone: the dashboard's card catalogue and card settings, an
// editor's inspector or layers, "More" on a phone.
//
//   <cd-sheet heading="Add a card" ?open=${open} .body=${html`…`}
//     .footer=${html`<cd-button primary label="Add"></cd-button>`}
//     @close=${() => { open = false; }}></cd-sheet>
//
// API
// - `heading`, `body` and `footer` as on <cd-dialog>: templates, or functions that
//   return one (called at every render).
// - `open` (reflected); show() and hide() do it from code. `open` and `close`
//   (not bubbling) tell listeners on the element.
// - `size`: "peek" (the default) or "full". On a phone (narrower than 600 px) a
//   peek takes about half the height and leaves the page above it; full takes the
//   height. On a desktop it is a drawer 360 px wide, or 720 px (at most the
//   window). Its button in the header, and on a phone its handle (a tap, Enter,
//   or a drag up), switch them; dragging the handle down goes back to a peek, and
//   from a peek closes it. A `size` event (not bubbling) tells when the user
//   switched.
// - `modal`: the page behind is dimmed and out of reach, and the focus stays in
//   the sheet (a <dialog> shown with showModal()). Without it the page stays in
//   use beside the sheet (a popover="manual" dialog): the dashboard's editor.
// - `side`: "end" (the default: the right in left-to-right) or "start".
// - `inline` shows it open in the flow of the page (the kit page's samples).
//
// It shows in the browser's top layer and stays where it is in the DOM, so it
// takes the theme of where it stands. Opening puts the focus on the element in
// it with `autofocus`, else its first control; Escape and × close it, and the
// focus goes back where it was.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { uid } from '../lib/util.js';
import { tabbables } from '../core.js';
import { settled } from './popover.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.sheet', {
  close: 'Close',
  fullHeight: 'Full height',
  halfHeight: 'Half height',
  wider: 'Wider',
  narrower: 'Narrower',
});

/** Below this width the sheet comes up from the bottom (as kit.css's dialogs fill the screen). */
const PHONE = '(max-width: 599px)';

export class CdSheet extends CdElement {
  static properties = {
    heading: {},
    open: { type: Boolean, reflect: true },
    size: { reflect: true },
    modal: { type: Boolean },
    side: { reflect: true },
    inline: { type: Boolean, reflect: true },
    body: { attribute: false },
    footer: { attribute: false },
    narrow: { state: true },
  };

  #titleId = uid('sheet');
  /** @type {Element | null} */
  #returnFocus = null;
  /** Whether it was shown and hasn't said it closed since: a modal dialog says so twice (close, then toggle). */
  #showing = false;
  /** The click that ends a drag of the handle does nothing more. */
  #dragged = false;

  constructor() {
    super();
    this.heading = '';
    this.open = false;
    /** @type {'peek' | 'full'} */
    this.size = 'peek';
    this.modal = false;
    /** @type {'end' | 'start'} */
    this.side = 'end';
    this.inline = false;
    /** @type {unknown} */
    this.body = null;
    /** @type {unknown} */
    this.footer = null;
    /** On a phone: a bottom sheet. */
    this.narrow = false;
  }

  /** @returns {HTMLDialogElement | null} */
  get dialog() {
    return this.querySelector(':scope > dialog');
  }

  /** Whether it shows now. */
  get shown() {
    const d = this.dialog;
    return !!d && !this.inline && (d.matches(':modal') || d.matches(':popover-open'));
  }

  show() {
    this.open = true;
  }

  /**
   * Closes it and says so at once. The browser's own event comes a moment later: a
   * page that draws itself in between still has it open and would open it again.
   */
  hide() {
    this.open = false;
    if (!this.shown) return;
    this.#leave();
    this.#closed();
  }

  #leave() {
    const d = this.dialog;
    if (d?.matches(':modal')) d.close();
    else d?.hidePopover();
  }

  connectedCallback() {
    super.connectedCallback();
    const phone = matchMedia(PHONE);
    this.narrow = phone.matches;
    phone.addEventListener('change', () => { this.narrow = phone.matches; }, { signal: this.life });
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.open = false;
  }

  /** @param {'peek' | 'full'} size */
  #resize(size) {
    if (this.size === size) return;
    this.size = size;
    this.dispatchEvent(new CustomEvent('size', { detail: { size } }));
  }

  #toggleSize() {
    if (this.#dragged) {
      this.#dragged = false;
      return;
    }
    this.#resize(this.size === 'full' ? 'peek' : 'full');
  }

  /** Dragging the handle: up for full, down for a peek or to close. @param {PointerEvent} e */
  #dragStart(e) {
    if (e.button !== 0) return;
    const handle = /** @type {HTMLElement} */ (e.currentTarget);
    const d = this.dialog;
    if (!d) return;
    handle.setPointerCapture(e.pointerId);
    const from = e.clientY;
    const high = d.getBoundingClientRect().height;
    let dy = 0;
    const done = new AbortController();
    handle.addEventListener('pointermove', (m) => {
      dy = m.clientY - from;
      if (Math.abs(dy) > 6) this.#dragged = true;
      // Down follows the finger; up grows it once it is let go.
      d.style.setProperty('--sheet-drag', `${Math.max(0, dy)}px`);
    }, { signal: done.signal });
    const end = () => {
      done.abort();
      d.style.removeProperty('--sheet-drag');
      if (!this.#dragged) return;
      if (dy > high * 0.25) {
        if (this.size === 'full' && dy < high * 0.6) this.#resize('peek');
        else this.hide();
      } else if (dy < -40) this.#resize('full');
      // A drag gives no click on a touch screen, a click with a mouse: forget it a moment later.
      setTimeout(() => { this.#dragged = false; }, 0);
    };
    handle.addEventListener('pointerup', end, { signal: done.signal });
    handle.addEventListener('pointercancel', end, { signal: done.signal });
  }

  /** Escape on a sheet that isn't modal (a modal one has the browser's). @param {KeyboardEvent} e */
  #key(e) {
    if (e.key !== 'Escape' || this.modal || e.defaultPrevented) return;
    // An open menu or picker in it closes first, by the browser's own Escape.
    if ([...this.querySelectorAll(':popover-open')].some((p) => p !== this.dialog)) return;
    e.preventDefault();
    this.hide();
  }

  /** @param {Event} e  A modal sheet's Escape. */
  #cancel(e) {
    e.preventDefault();
    this.hide();
  }

  /** It has closed, whatever closed it. */
  #closed() {
    if (this.shown || !this.#showing) return;
    this.#showing = false;
    if (this.open) this.open = false;
    const back = /** @type {HTMLElement | null} */ (this.#returnFocus);
    this.#returnFocus = null;
    const now = document.activeElement;
    if (back?.isConnected && (!now || now === document.body || this.contains(now))) back.focus({ preventScroll: true });
    this.dispatchEvent(new Event('close'));
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    if (!changed.has('open') || this.inline) return;
    const d = this.dialog;
    if (!d) return;
    if (this.open && !this.shown) this.#show(d);
    else if (!this.open && this.shown) this.#leave();
  }

  /** Shows it once its content has rendered, and puts the focus in it. @param {HTMLDialogElement} d */
  async #show(d) {
    await settled(d);
    if (!this.open || this.shown || !this.isConnected) return;
    this.#returnFocus = document.activeElement;
    try {
      if (this.modal) d.showModal();
      else d.showPopover();
      this.#showing = true;
    } catch {
      this.open = false;
      return;
    }
    const body = /** @type {HTMLElement} */ (d.querySelector('.kit-sheet-body'));
    const first = /** @type {HTMLElement | null} */ (d.querySelector('[autofocus]')) ?? tabbables(body)[0] ?? d;
    first.focus({ preventScroll: true });
    this.dispatchEvent(new Event('open'));
  }

  render() {
    const body = typeof this.body === 'function' ? this.body() : this.body;
    const footer = typeof this.footer === 'function' ? this.footer() : this.footer;
    const full = this.size === 'full';
    const sizeLabel = this.narrow ? (full ? t('halfHeight') : t('fullHeight')) : (full ? t('narrower') : t('wider'));
    // `kit-inline`, as on <cd-dialog>: a sample, not a dialog over the page.
    const cls = ['kit-sheet', this.inline && 'kit-sheet-inline kit-inline'].filter(Boolean).join(' ');
    return html`<dialog class=${cls} tabindex="-1" aria-labelledby=${this.#titleId} data-part="sheet"
      popover=${this.modal || this.inline ? nothing : 'manual'} ?open=${this.inline}
      @cancel=${(/** @type {Event} */ e) => this.#cancel(e)} @close=${() => this.#closed()}
      @toggle=${(/** @type {ToggleEvent} */ e) => { if (e.target === e.currentTarget && e.newState === 'closed') this.#closed(); }}
      @keydown=${(/** @type {KeyboardEvent} */ e) => this.#key(e)}>
      <button type="button" class="kit-sheet-handle" aria-label=${sizeLabel} title=${sizeLabel}
        @pointerdown=${(/** @type {PointerEvent} */ e) => this.#dragStart(e)} @click=${() => this.#toggleSize()}></button>
      <header class="kit-sheet-head">
        <h2 id=${this.#titleId}>${this.heading}</h2>
        <button type="button" class="icon-btn kit-sheet-size" aria-label=${sizeLabel} title=${sizeLabel} @click=${() => this.#toggleSize()}>${icon(full ? 'rejoin' : 'fit')}</button>
        <button type="button" class="icon-btn" aria-label=${t('close')} title=${t('close')} @click=${() => this.hide()}>${icon('x')}</button>
      </header>
      <div class="kit-sheet-body">${body}</div>
      ${footer ? html`<footer class="kit-sheet-foot">${footer}</footer>` : nothing}
    </dialog>`;
  }
}
customElements.define('cd-sheet', CdSheet);
