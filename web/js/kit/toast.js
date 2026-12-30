// @ts-check
// <cd-toast> and toast(): a short message in the corner of the window. core.js's
// toast() is this one, so pages built with h() show the same toasts. While a
// modal dialog is open they stand in a corner of the dialog's own, above it:
// the page behind it is inert, and an Undo there couldn't be used.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { isRoute, parseHash } from '../lib/route.js';
import './button.js';
import { privateText } from './secret.js';
import { messages } from '../lib/i18n.js';

/** The words it says, in one place for translations. */
const tr = messages('shell.kit.toast', {
  undo: 'Undo',
  dismiss: 'Dismiss',
  region: 'Notifications',
});

/** @typedef {'info' | 'ok' | 'warn' | 'error'} ToastKind */
/** @typedef {{ label: string, run: () => void }} ToastAction */

/** The page an address shows: "monitor" for `#/monitor/alerts`. @param {string} hash */
const pageOf = (hash) => parseHash(hash, () => true).name;

/**
 * One toast: an icon for its kind, the message, an action if it has one (Undo),
 * and ×. Warnings and errors are alerts, which screen readers read at once; the
 * others are read by the polite live region they stand in (`#toasts` in
 * index.html).
 *
 * It closes by itself after `timeout` ms (0: it stays), but not while the
 * pointer is over it or the focus in it. With `page` (the page its action is
 * about; toast() sets it), it closes when another page opens, where its Undo
 * would mean nothing. Escape closes it while the focus is in it, and the focus
 * goes back to where it came from. `close` tells listeners on the element once
 * it is gone.
 */
export class CdToast extends CdElement {
  static properties = {
    kind: { reflect: true },
    message: { attribute: false },
    action: { attribute: false },
    timeout: { type: Number },
    page: {},
  };

  #timer = 0;
  #closing = false;
  /** @type {HTMLElement | null} Where the focus was before it came into the toast. */
  #from = null;

  constructor() {
    super();
    /** @type {ToastKind} */
    this.kind = 'info';
    /** @type {unknown} */
    this.message = '';
    /** @type {ToastAction | null} */
    this.action = null;
    /** 0: stays until closed. */
    this.timeout = 0;
    /** The page it is about, which it closes on leaving; '' for none. */
    this.page = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.classList.add('toast');
    this.setAttribute('aria-atomic', 'true');
    const life = this.life;
    this.addEventListener('pointerenter', () => this.#hold(), { signal: life });
    this.addEventListener('pointerleave', () => this.#resume(), { signal: life });
    this.addEventListener('focusin', (e) => {
      this.#hold();
      const from = /** @type {HTMLElement | null} */ (e.relatedTarget);
      if (from && !this.contains(from)) this.#from = from;
    }, { signal: life });
    this.addEventListener('focusout', (e) => {
      if (!this.contains(/** @type {Node | null} */ (e.relatedTarget))) this.#resume();
    }, { signal: life });
    this.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      this.close();
    }, { signal: life });
    window.addEventListener('hashchange', () => {
      if (this.page && isRoute(location.hash) && pageOf(location.hash) !== this.page) this.close();
    }, { signal: life });
    this.#wait(this.timeout);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    clearTimeout(this.#timer);
  }

  #hold() {
    clearTimeout(this.#timer);
  }

  /** @param {number} ms */
  #wait(ms) {
    clearTimeout(this.#timer);
    if (ms > 0) this.#timer = setTimeout(() => this.close(), ms);
  }

  /** The pointer or the focus has left: a toast that goes by itself goes soon. */
  #resume() {
    if (this.timeout > 0) this.#wait(2500);
  }

  /** Runs its action once, after closing it (the action may move the focus). */
  #act() {
    const action = this.action;
    this.close();
    action?.run();
  }

  /** Fades it out and takes it away; the focus, if it was in it, goes back. */
  close() {
    if (this.#closing) return;
    this.#closing = true;
    clearTimeout(this.#timer);
    if (this.contains(document.activeElement)) {
      const back = this.#from?.isConnected ? this.#from : document.getElementById('main');
      back?.focus({ preventScroll: true });
    }
    this.classList.add('out');
    setTimeout(() => {
      this.remove();
      this.dispatchEvent(new Event('close'));
    }, 160);
  }

  willUpdate() {
    this.classList.toggle('ok', this.kind === 'ok');
    this.classList.toggle('warn', this.kind === 'warn');
    this.classList.toggle('error', this.kind === 'error');
    if (this.kind === 'error' || this.kind === 'warn') this.setAttribute('role', 'alert');
    else this.removeAttribute('role');
    this.toggleAttribute('data-action', !!this.action);
  }

  render() {
    const urgent = this.kind === 'error' || this.kind === 'warn';
    return html`${icon(urgent ? 'warn' : this.kind === 'ok' ? 'check' : 'info')}<div class="toast-msg">${privateText(this.message)}</div>
      ${this.action ? html`<cd-button small label=${this.action.label} @click=${() => this.#act()}></cd-button>` : nothing}
      <cd-button small icon-only icon="x" label=${tr('dismiss')} @click=${() => this.close()}></cd-button>`;
  }
}
customElements.define('cd-toast', CdToast);

/**
 * Where toasts stand now: the window's corner (`#toasts` in index.html), or,
 * while a modal dialog is open, a corner region in the topmost one, made the
 * first time and taken away when the dialog closes (the toasts still there go
 * back to the window's corner, an Undo with them).
 * @returns {HTMLElement | null}
 */
function boxNow() {
  const main = document.getElementById('toasts');
  const modal = [...document.querySelectorAll('dialog')].filter((d) => d.matches(':modal')).at(-1);
  if (!main || !modal) return main;
  let box = /** @type {HTMLElement | null} */ (modal.querySelector(':scope > .toasts'));
  if (box) return box;
  box = document.createElement('div');
  box.className = 'toasts';
  box.setAttribute('role', 'region');
  box.setAttribute('aria-label', tr('region'));
  box.setAttribute('aria-live', 'polite');
  modal.append(box);
  const own = box;
  modal.addEventListener('close', () => {
    for (const t of [...own.children]) main.append(t);
    own.remove();
  }, { once: true });
  return box;
}

/**
 * Shows a toast and returns a function that closes it. Kinds: info, ok, warn and
 * error.
 *
 * A message goes by itself: after 3.2 s, a warning 6 s, an error 9 s. One with
 * an action stays until the action is used or the toast closed, or another page
 * opens (its action is about this one); `undo` is the action "Undo". A newer
 * toast with the same action takes the older one's place. `timeout` sets the
 * time either way, and such a toast stays on other pages ("Reload now").
 *
 * At most four stand at once, the oldest plain message going first. While a
 * modal dialog is open it stands in the dialog (boxNow()).
 * @param {unknown} message  Text, a template or nodes.
 * @param {{ kind?: ToastKind, timeout?: number, action?: ToastAction, undo?: () => void }} [opts]
 * @returns {() => void}
 */
export function toast(message, { kind = 'info', timeout, action, undo } = {}) {
  const box = boxNow();
  const t = /** @type {CdToast} */ (document.createElement('cd-toast'));
  const act = action || (undo ? { label: tr('undo'), run: undo } : null);
  t.kind = kind;
  t.message = message;
  t.action = act;
  t.timeout = timeout ?? (act ? 0 : kind === 'error' ? 9000 : kind === 'warn' ? 6000 : 3200);
  if (act && timeout === undefined && isRoute(location.hash)) t.page = pageOf(location.hash);
  if (!box) return () => {};
  // The class and the action mark are there before the first render, for the count below.
  t.classList.add('toast');
  t.toggleAttribute('data-action', !!act);
  if (act) {
    // In the window's corner or a dialog's.
    for (const old of /** @type {NodeListOf<CdToast>} */ (document.querySelectorAll('.toasts > cd-toast[data-action]'))) {
      if (old.action?.label === act.label) old.close();
    }
  }
  box.append(t);
  const standing = () => box.querySelectorAll(':scope > .toast:not(.out)');
  while (standing().length > 4) (box.querySelector(':scope > .toast:not(.out):not([data-action])') || standing()[0])?.remove();
  return () => t.close();
}
