// @ts-check
// <cd-popover>: a panel over the page, next to the button that opens it (a filter,
// a short form, a colour picker). <cd-menu> (menu.js) is one with a list of
// actions, <cd-colour> (colour.js) one with a colour picker.
//
//   <cd-popover label="Filter" .content=${html`…`}>
//     <cd-button icon="sliders" label="Filter"></cd-button>
//   </cd-popover>
//
// API
// - The child is the trigger: a click on it opens and closes the panel. It gets
//   aria-haspopup, aria-expanded and aria-controls. Without a child, show(anchor)
//   opens the panel next to any element.
// - `content`: a template, or a function that returns one (called at every
//   render while open, so content that reads signals follows them). It renders
//   only while the panel is open.
// - `label` names the panel for screen readers (role "dialog").
// - `placement`: "bottom-start" (default), "bottom-end", "top-start", "right-start"…
//   (lib/place.js). The panel flips to the other side and shifts along it to stay
//   in the window, and scrolls what doesn't fit.
// - `initial-focus`: "first" (default) puts the focus on the first control inside,
//   else on the panel; "none" leaves it where it is (a panel that only shows
//   something).
// - `open` (reflected) opens it at its trigger; show(anchor?), hide() and
//   toggle(anchor?) do it from code. `open` and `close` (not bubbling) tell
//   listeners on the element; when it opens again at once (show() at another
//   anchor), `close` comes just before `open`, with the property already true.
// - `inline` shows the panel, open, in the flow of the page instead (the kit
//   page's samples); it opens nothing.
//
// Behaviour: the panel is a popover="auto" element (the Popover API), so it shows
// in the browser's top layer, over dialogs, cards that clip and anything a theme
// draws, and stays where it is in the DOM (it inherits the theme of where it
// stands, and works inside a modal dialog). Escape and a click outside close it;
// so does the focus leaving it. Closing gives the focus back to the anchor (the
// trigger, or what show() was given) when it was inside. A popover opened from
// inside another one keeps that one open.

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { uid } from '../lib/util.js';
import { placeBox } from '../lib/place.js';
import { tabbables } from '../core.js';

/** @typedef {import('../lib/place.js').Placement} Placement */

/**
 * Waits until the kit elements inside `root` have rendered (each renders in a
 * microtask after its parent), so a panel is measured and focused with its content.
 * @param {Element} root
 */
export async function settled(root) {
  for (let round = 0; round < 4; round++) {
    const pending = /** @type {import('../base/lit.js').ReactiveElement[]} */ ([...root.querySelectorAll('*')].filter((el) => /** @type {any} */ (el).isUpdatePending));
    if (!pending.length) return;
    await Promise.all(pending.map((el) => el.updateComplete));
  }
}

/**
 * Puts a top-layer `panel` next to `anchor`, in the window (lib/place.js), and sets
 * `data-placement` (where it went) and `--pop-max-h` (the most it may be high
 * there) on it. Sizes go through the CSSOM, which the content security policy allows.
 * @param {HTMLElement} panel
 * @param {Element} anchor
 * @param {{ placement?: Placement, gap?: number }} [opts]
 */
export function place(panel, anchor, { placement = 'bottom-start', gap = 4 } = {}) {
  const root = document.documentElement;
  panel.style.setProperty('--pop-max-h', 'none');
  const box = { width: panel.offsetWidth, height: panel.offsetHeight };
  const at = placeBox(anchor.getBoundingClientRect(), box, { width: root.clientWidth, height: root.clientHeight }, { placement, gap });
  panel.style.setProperty('--pop-max-h', `${at.maxHeight}px`);
  panel.style.left = `${at.left}px`;
  panel.style.top = `${at.top}px`;
  panel.dataset.placement = at.placement;
}

/** The control inside an element that takes the focus and the ARIA states (a kit button's <button>). @param {Element} el */
export function controlOf(el) {
  const own = /** @type {any} */ (el).button ?? /** @type {any} */ (el).control;
  return /** @type {HTMLElement} */ (own instanceof HTMLElement ? own : el);
}

export class CdPopover extends CdElement {
  /** @type {import('../base/lit.js').PropertyDeclarations} */
  static properties = {
    label: {},
    open: { type: Boolean, reflect: true },
    placement: {},
    initialFocus: { attribute: 'initial-focus' },
    content: { attribute: false },
    inline: { type: Boolean, reflect: true },
  };

  /** The panel's role and its `data-part` (a menu changes both). */
  static panelRole = 'dialog';
  static part = 'popover';

  /** @type {string} */
  panelId = uid('pop');
  /** What the panel stands next to while open. @type {HTMLElement | null} */
  #anchor = null;
  /** The trigger the listeners are on. @type {Element | null} */
  #wired = null;
  /** @type {AbortController | null} */
  #wiring = null;
  /** Listeners that follow the anchor while the panel is open. @type {AbortController | null} */
  #following = null;
  /** Whether the panel was open when the pointer went down on the trigger (light dismiss closes it before the click). */
  #downOpen = /** @type {boolean | null} */ (null);
  /** The focus was inside when it began to close. */
  #hadFocus = false;
  /** The focus has been inside since it opened. */
  #focusSeen = false;
  /** What had the focus when it opened (the browser gives the focus back there). @type {Element | null} */
  #openedFrom = null;
  #revealing = false;
  /**
   * Hiding, until the browser's `toggle` event says it has: `open` is false
   * already, the content stays (the browser gives the focus back from inside it).
   */
  #closing = false;

  constructor() {
    super();
    this.label = '';
    this.open = false;
    /** @type {Placement} */
    this.placement = 'bottom-start';
    /** @type {'first' | 'none'} */
    this.initialFocus = 'first';
    /** @type {unknown} */
    this.content = null;
    this.inline = false;
  }

  /** The panel element. @returns {HTMLElement | null} */
  get panel() {
    return this.querySelector(`:scope > #${CSS.escape(this.panelId)}`);
  }

  /** The child that opens it, if it has one. @returns {Element | null} */
  get trigger() {
    const panel = this.panel;
    return [...this.children].find((c) => c !== panel) ?? null;
  }

  /** Whether the panel shows now. */
  get shown() {
    return !!this.panel?.matches(':popover-open');
  }

  /**
   * Opens the panel next to `anchor` (its trigger when not given).
   * @param {Element} [anchor]
   */
  show(anchor) {
    const at = anchor ?? this.trigger;
    if (at) this.#anchor = controlOf(at);
    this.open = true;
  }

  hide() {
    this.open = false;
  }

  /** @param {Element} [anchor] */
  toggle(anchor) {
    if (this.open || this.shown) this.hide();
    else this.show(anchor);
  }

  /** Puts the panel next to its anchor again (after the anchor moved). */
  place() {
    const panel = this.panel;
    if (panel && this.#anchor && this.shown) place(panel, this.#anchor, { placement: this.placement });
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#wiring?.abort();
    this.#wiring = null;
    this.#wired = null;
    this.#stopFollowing();
    this.#closing = false;
    if (this.open) {
      this.open = false;
      this.#anchor?.setAttribute('aria-expanded', 'false');
    }
  }

  /** The aria-haspopup of the trigger. */
  get popupKind() {
    return 'dialog';
  }

  /** What the panel holds while open. */
  panelContent() {
    return typeof this.content === 'function' ? this.content() : this.content;
  }

  /** The panel's own keys (a menu's arrows). @param {KeyboardEvent} e */
  panelKey(e) {}

  /** Puts the focus inside once it shows. @param {HTMLElement} panel */
  focusIn(panel) {
    if (this.initialFocus === 'none') return;
    (tabbables(panel)[0] ?? panel).focus({ preventScroll: true });
  }

  /** The trigger's own keys (a menu opens with the arrow keys). @param {KeyboardEvent} e */
  triggerKey(e) {}

  render() {
    const ctor = /** @type {typeof CdPopover} */ (this.constructor);
    if (this.inline) {
      return html`<div class=${`kit-pop kit-pop-${ctor.part} kit-pop-inline`} id=${this.panelId} role=${ctor.panelRole}
        aria-label=${this.label || nothing} data-part=${ctor.part} @keydown=${(/** @type {KeyboardEvent} */ e) => this.panelKey(e)}>${this.panelContent()}</div>`;
    }
    return html`<div class=${`kit-pop kit-pop-${ctor.part}`} id=${this.panelId} popover="auto" role=${ctor.panelRole} tabindex="-1"
      aria-label=${this.label || nothing} data-part=${ctor.part}
      @beforetoggle=${(/** @type {ToggleEvent} */ e) => this.#beforeToggle(e)}
      @toggle=${(/** @type {ToggleEvent} */ e) => this.#toggled(e)}
      @keydown=${(/** @type {KeyboardEvent} */ e) => this.panelKey(e)}
      @focusin=${() => { this.#focusSeen = true; }}
      @focusout=${(/** @type {FocusEvent} */ e) => this.#focusOut(e)}>${this.open || this.#closing ? this.panelContent() : nothing}</div>`;
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    if (this.inline) return;
    this.#wire();
    if (changed.has('open')) {
      if (this.open) this.#reveal();
      else if (this.shown && !this.#closing) this.panel?.hidePopover();
    } else if (this.open && this.shown) {
      // New content may have another size.
      this.place();
    }
  }

  /** Listens to the trigger child (once per child) and tells screen readers what it opens. */
  async #wire() {
    const trigger = this.trigger;
    if (trigger === this.#wired) return;
    this.#wiring?.abort();
    this.#wired = trigger;
    if (!trigger) return;
    const wiring = new AbortController();
    this.#wiring = wiring;
    const signal = AbortSignal.any([wiring.signal, this.life]);
    trigger.addEventListener('pointerdown', () => { this.#downOpen = this.open || this.shown; }, { capture: true, signal });
    trigger.addEventListener('click', () => {
      const was = this.#downOpen ?? (this.open || this.shown);
      this.#downOpen = null;
      if (was) this.hide();
      else this.show(trigger);
    }, { signal });
    trigger.addEventListener('keydown', (e) => this.triggerKey(/** @type {KeyboardEvent} */ (e)), { signal });
    await /** @type {any} */ (trigger).updateComplete;
    if (wiring.signal.aborted) return;
    const control = controlOf(trigger);
    control.setAttribute('aria-haspopup', this.popupKind);
    control.setAttribute('aria-controls', this.panelId);
    control.setAttribute('aria-expanded', String(this.open));
  }

  /** Shows the panel once its content has rendered, puts it in place and the focus in it. */
  async #reveal() {
    if (this.#revealing) return;
    this.#revealing = true;
    try {
      const panel = this.panel;
      if (!panel) return;
      await settled(panel);
      if (!this.open || !this.isConnected || this.shown) return;
      // Opened again before the last close was through: that one ends here.
      if (this.#closing) this.#closed(false);
      const anchor = this.#anchor ?? (this.trigger ? controlOf(this.trigger) : null);
      this.#anchor = anchor;
      this.#focusSeen = false;
      this.#openedFrom = document.activeElement;
      try {
        // `source` makes the anchor the popover's invoker where the browser knows it.
        panel.showPopover(/** @type {any} */ ({ source: anchor ?? undefined }));
      } catch {
        this.open = false;
        return;
      }
      this.place();
      this.#follow();
      anchor?.setAttribute('aria-expanded', 'true');
      this.focusIn(panel);
      this.dispatchEvent(new Event('open'));
    } finally {
      this.#revealing = false;
    }
  }

  /** Closing (as the panel hides, whatever hides it). @param {ToggleEvent} e */
  #beforeToggle(e) {
    if (e.target !== e.currentTarget || e.newState !== 'closed') return;
    this.#hadFocus = !!this.panel?.contains(document.activeElement);
    this.#stopFollowing();
    this.#anchor?.setAttribute('aria-expanded', 'false');
    this.#closing = true;
    if (this.open) this.open = false;
  }

  /** Closed (a task later; when it opens again meanwhile, the browser sends none). @param {ToggleEvent} e */
  #toggled(e) {
    if (e.target !== e.currentTarget || e.newState !== 'closed' || !this.#closing) return;
    this.#closed(true);
  }

  /** @param {boolean} giveFocus  Whether the focus may go back to the anchor. */
  #closed(giveFocus) {
    this.#closing = false;
    const anchor = this.#anchor;
    // Back to the anchor when the focus was inside, unless the user put it
    // somewhere else: only when it is lost (on the body, or in the panel), or
    // where the browser put it back (what had it when the panel opened).
    const now = document.activeElement;
    const lost = !now || now === document.body || !!this.panel?.contains(now) || now === this.#openedFrom;
    if (giveFocus && (this.#hadFocus || this.#focusSeen) && lost && anchor?.isConnected) anchor.focus({ preventScroll: true });
    this.#hadFocus = false;
    this.#focusSeen = false;
    this.#openedFrom = null;
    // The content goes now.
    this.requestUpdate();
    this.dispatchEvent(new Event('close'));
  }

  /** The focus left the panel for something outside it: the panel closes. @param {FocusEvent} e */
  #focusOut(e) {
    const to = /** @type {Node | null} */ (e.relatedTarget);
    const panel = this.panel;
    if (!to || !panel || panel.contains(to) || this.#anchor?.contains(to)) return;
    // A popover of its own (a colour picker inside) counts as inside.
    if (to instanceof Element && to.closest('[popover]') && panel.contains(to.closest('[popover]'))) return;
    this.hide();
  }

  /** Keeps the panel next to its anchor while the window scrolls or changes size. */
  #follow() {
    this.#stopFollowing();
    const panel = this.panel;
    if (!panel) return;
    const following = new AbortController();
    this.#following = following;
    let frame = 0;
    const later = () => {
      if (!frame) frame = requestAnimationFrame(() => { frame = 0; this.place(); });
    };
    window.addEventListener('resize', later, { signal: following.signal });
    document.addEventListener('scroll', later, { capture: true, passive: true, signal: following.signal });
    // Between layout and paint: a panel whose content grows is never shown out of place.
    const sizes = new ResizeObserver(() => this.place());
    sizes.observe(panel);
    if (this.#anchor) sizes.observe(this.#anchor);
    following.signal.addEventListener('abort', () => { sizes.disconnect(); cancelAnimationFrame(frame); });
  }

  #stopFollowing() {
    this.#following?.abort();
    this.#following = null;
  }
}
customElements.define('cd-popover', CdPopover);
