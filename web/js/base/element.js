// @ts-check
// The base of the website's Lit elements (docs/develop/website-kit.md, "Elements"):
//
// - Light DOM: an element renders into itself, not into a shadow root, so the one
//   stylesheet, its tokens, ids and ARIA references reach everything it shows. An
//   element that needs a shadow root says why.
// - Signals: an element renders again when a signal it read while it last updated
//   changes (the live connection, the status, sensors…). Reading `.value` in
//   render() or willUpdate() is all it takes; event handlers don't subscribe.
// - `life`: an AbortSignal for as long as the element is in the page, for the
//   listeners, polls and timers that end with it.

import { LitElement, effect, html } from './lit.js';

const ABORTED = AbortSignal.abort();

export class CdElement extends LitElement {
  /** Ends the watch on the signals the last update read. @type {(() => void) | null} */
  #unwatch = null;
  /** @type {AbortController | null} */
  #life = null;

  /**
   * Renders into the element itself, before any children it was given (a card's
   * content), which stay after what it renders.
   *
   * It renders before an empty comment of its own: Lit keeps its record of what it
   * rendered on the node it renders before, and a child element that renders
   * itself (a field as a form's first child) keeps its record on itself, so the
   * two would share one and the child would render into its parent.
   */
  createRenderRoot() {
    if (!this.renderOptions.renderBefore) {
      const anchor = document.createComment('');
      this.insertBefore(anchor, this.firstChild);
      this.renderOptions.renderBefore = anchor;
    }
    return this;
  }

  /**
   * Aborts when the element leaves the page. Taken from connectedCallback() on;
   * outside the page it is already aborted, so nothing started then lingers.
   */
  get life() {
    return this.#life?.signal ?? ABORTED;
  }

  /**
   * A view that only holds others (a page's tab): its children are laid out as
   * if they stood in its parent (`.boxless`, `display: contents`).
   */
  static boxless = false;

  connectedCallback() {
    this.#life = new AbortController();
    if (/** @type {typeof CdElement} */ (this.constructor).boxless) this.classList.add('boxless');
    super.connectedCallback();
    // Put back after it was taken out: render again, which watches again.
    if (this.hasUpdated) this.requestUpdate();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#unwatch?.();
    this.#unwatch = null;
    this.#life?.abort();
    this.#life = null;
  }

  /**
   * Runs Lit's update inside an effect, so every signal it reads is watched: when
   * one changes, the effect asks Lit for another update (in a microtask, together
   * with any property changes), and that update watches what it reads then. The
   * effect of the update before ends once the new one watches, and an element
   * outside the page watches nothing (it would keep it alive).
   *
   * Lit Labs' preact-signals package does the same in its SignalWatcher; this
   * copy of the idea saves vendoring a package with no stability promise that
   * imports both libraries by bare names.
   */
  performUpdate() {
    if (!this.isUpdatePending) return;
    const before = this.#unwatch;
    this.#unwatch = null;
    try {
      if (!this.isConnected) {
        super.performUpdate();
        return;
      }
      let first = true;
      this.#unwatch = effect(() => {
        if (first) {
          first = false;
          super.performUpdate();
        } else this.requestUpdate();
      });
    } finally {
      before?.();
    }
  }
}

/**
 * Sets an attribute, or takes it away (null), only where that changes something.
 * What runs at every update writes with this: pages of live readings update every
 * second, and a write has the browser look at the page again even when it puts
 * back what was there.
 * @param {Element} el @param {string} name @param {string | null} value
 */
export function setAttr(el, name, value) {
  if (el.getAttribute(name) === value) return;
  if (value === null) el.removeAttribute(name);
  else el.setAttribute(name, value);
}

/**
 * An icon from the sprite in index.html (`#i-<name>`).
 * @param {string} name
 * @param {string} [cls]
 */
export const icon = (name, cls = '') => html`<svg class=${cls ? `i ${cls}` : 'i'} aria-hidden="true"><use href=${`#i-${name}`}></use></svg>`;
