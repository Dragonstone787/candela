// @ts-check
// <cd-tooltip>: a short label that shows by the control inside it, for a
// pointer resting on it or the keyboard's focus.
//
//   <cd-tooltip text="Sync all lighting to this device">
//     <cd-button icon-only icon="link" label="Sync"></cd-button>
//   </cd-tooltip>
//
// API
// - The child is the control it belongs to. `text` is the tooltip: a few words
//   that add to the control's name (a shortcut, what a disabled control needs),
//   or the name itself for a control that shows only an icon.
// - `placement`: "top" (the default), "bottom", "right"… (lib/place.js); it flips
//   and shifts to stay in the window.
// - `delay`: milliseconds a pointer rests before it shows (400). The keyboard's
//   focus shows it at once.
//
// Behaviour (WCAG 1.4.13): it shows on hover after the delay and on focus from
// the keyboard; it stays while the pointer moves onto it; Escape hides it
// without moving the focus. A touch shows none (a long press is the system's).
// Screen readers hear `text` as the control's description (aria-describedby),
// unless it only repeats the control's name. It is a popover="manual" panel, in
// the browser's top layer, so nothing clips or covers it, and it never closes a
// menu or a picker that is open.

import { CdElement } from '../base/element.js';
import { html } from '../base/lit.js';
import { uid } from '../lib/util.js';
import { controlOf, place } from './popover.js';

export class CdTooltip extends CdElement {
  static properties = {
    text: {},
    placement: {},
    delay: { type: Number },
  };

  #id = uid('tip');
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  #timer;
  /** @type {Element | null} */
  #wired = null;
  /** @type {AbortController | null} */
  #wiring = null;
  /** @type {AbortController | null} */
  #showing = null;
  /** Pointer over the control or the tooltip. */
  #hovered = false;

  constructor() {
    super();
    this.text = '';
    /** @type {import('../lib/place.js').Placement} */
    this.placement = 'top';
    this.delay = 400;
  }

  /** The panel. @returns {HTMLElement | null} */
  get panel() {
    return this.querySelector(`:scope > #${CSS.escape(this.#id)}`);
  }

  /** The control it belongs to. @returns {HTMLElement | null} */
  get control() {
    const own = [...this.children].find((c) => c.id !== this.#id);
    return own ? controlOf(own) : null;
  }

  get shown() {
    return !!this.panel?.matches(':popover-open');
  }

  show() {
    clearTimeout(this.#timer);
    const panel = this.panel;
    const control = this.control;
    if (!panel || !control || !this.text || this.shown || !this.isConnected) return;
    try {
      panel.showPopover();
    } catch {
      return;
    }
    place(panel, control, { placement: this.placement, gap: 6 });
    // Escape hides it, before anything else hears the key (a dialog would close).
    this.#showing = new AbortController();
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || !this.shown) return;
      e.stopPropagation();
      e.preventDefault();
      this.hide();
    }, { capture: true, signal: this.#showing.signal });
    // The focus scrolls its control into view: the tooltip goes with it.
    window.addEventListener('scroll', () => {
      if (this.#focusShown()) place(panel, control, { placement: this.placement, gap: 6 });
      else this.hide();
    }, { capture: true, passive: true, signal: this.#showing.signal });
  }

  hide() {
    clearTimeout(this.#timer);
    this.#showing?.abort();
    this.#showing = null;
    if (this.shown) this.panel?.hidePopover();
  }

  /** @param {number} ms */
  #later(ms, /** @type {() => void} */ fn) {
    clearTimeout(this.#timer);
    this.#timer = setTimeout(fn, ms);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#wiring?.abort();
    this.#wiring = null;
    this.#wired = null;
    this.hide();
  }

  render() {
    return html`<div class="kit-pop kit-tip" id=${this.#id} popover="manual" role="tooltip" data-part="tooltip"
      @pointerenter=${() => { this.#hovered = true; clearTimeout(this.#timer); }}
      @pointerleave=${() => { this.#hovered = false; this.#later(100, () => this.hide()); }}>${this.text}</div>`;
  }

  updated() {
    this.#wire();
  }

  /** Listens to the control (once per child) and describes it with the text. */
  async #wire() {
    const child = [...this.children].find((c) => c.id !== this.#id) ?? null;
    if (child === this.#wired) {
      this.#describe();
      return;
    }
    this.#wiring?.abort();
    this.#wired = child;
    if (!child) return;
    const wiring = new AbortController();
    this.#wiring = wiring;
    const signal = AbortSignal.any([wiring.signal, this.life]);
    child.addEventListener('pointerenter', (e) => {
      if (/** @type {PointerEvent} */ (e).pointerType === 'touch') return;
      this.#hovered = true;
      this.#later(this.delay, () => this.show());
    }, { signal });
    child.addEventListener('pointerleave', () => {
      this.#hovered = false;
      // A moment to move onto the tooltip.
      this.#later(100, () => { if (!this.#hovered && !this.#focusShown()) this.hide(); });
    }, { signal });
    // A press or a click is the control at work: the tooltip steps aside.
    child.addEventListener('pointerdown', () => this.hide(), { signal });
    child.addEventListener('focusin', (e) => {
      if (/** @type {Element} */ (e.target).matches(':focus-visible')) this.show();
    }, { signal });
    child.addEventListener('focusout', () => { if (!this.#hovered) this.hide(); }, { signal });
    await /** @type {any} */ (child).updateComplete;
    if (!wiring.signal.aborted) this.#describe();
  }

  /** Whether the focus on the control shows it (from the keyboard). */
  #focusShown() {
    const c = this.control;
    return !!c && c === document.activeElement && c.matches(':focus-visible');
  }

  /** The control's description: the text, unless it only says the name again. */
  #describe() {
    const c = this.control;
    if (!c) return;
    const ids = (c.getAttribute('aria-describedby') ?? '').split(' ').filter((id) => id && id !== this.#id);
    const name = (c.getAttribute('aria-label') ?? c.textContent ?? '').trim().toLowerCase();
    if (this.text && this.text.trim().toLowerCase() !== name) ids.unshift(this.#id);
    if (ids.length) c.setAttribute('aria-describedby', ids.join(' '));
    else c.removeAttribute('aria-describedby');
  }
}
customElements.define('cd-tooltip', CdTooltip);
