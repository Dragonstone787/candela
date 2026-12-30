// @ts-check
// <cd-dialog>: a dialog over the page, and openDialog() and confirmDialog() to
// open one from code.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { uid } from '../lib/util.js';
import { guardUnsaved } from '../core.js';
import { messages } from '../lib/i18n.js';
import './button.js';

const t = messages('shell.kit.dialog', {
  discardHeading: 'Discard your changes?',
  notSaved: 'Not saved yet: {what}.',
  discard: 'Discard',
  keepEditing: 'Keep editing',
  close: 'Close',
  delete: 'Delete',
  cancel: 'Cancel',
});

/**
 * A modal dialog: the browser keeps the focus inside it and the page behind it
 * inert while it is open. `body` and `footer` are templates, or functions that
 * return one (called at every render, so a body that reads signals follows them).
 *
 * Escape, the × button and tryClose() (for a Cancel button) close it the same way:
 * while `unsaved()` names unsaved work ("the changes to “Coolant”") the user is
 * asked first, and that work also keeps the page from being left without asking.
 * When it opens, the element in it with `autofocus` gets the focus (a kit control
 * passes it on to its field), else the browser's choice; when it closes, the
 * focus goes back where it was. `close` tells listeners on the element.
 *
 * With `submit` the box is a form: Enter in a field and a footer button of
 * `type="submit"` call it. `onCancel` hears Escape, the × button and tryClose()
 * first, and keeps the dialog open by returning false. `tall` gives the box one
 * height whatever is in it (a list that loads, steps that follow each other).
 *
 * `inline` shows the box in the page instead of over it, without taking the
 * focus (the kit page's samples).
 */
export class CdDialog extends CdElement {
  static properties = {
    heading: {},
    open: { type: Boolean, reflect: true },
    wide: { type: Boolean },
    size: {},
    inline: { type: Boolean },
    cls: {},
    body: { attribute: false },
    footer: { attribute: false },
    unsaved: { attribute: false },
    submit: { attribute: false },
    onCancel: { attribute: false },
    tall: { type: Boolean },
  };

  #titleId = uid('dlg');
  #asking = false;
  /** @type {Element | null} */
  #returnFocus = null;
  /** @type {AbortController | null} */
  #guard = null;

  constructor() {
    super();
    this.heading = '';
    this.open = false;
    this.wide = false;
    /** @type {'' | 'm'} "m": a little wider than the default, for an editor with a form. */
    this.size = '';
    this.inline = false;
    this.cls = '';
    /** @type {unknown} */
    this.body = null;
    /** @type {unknown} */
    this.footer = null;
    /** @type {(() => string | null | undefined | false) | null} */
    this.unsaved = null;
    /** @type {(() => unknown) | null} */
    this.submit = null;
    /** @type {(() => unknown) | null} */
    this.onCancel = null;
    this.tall = false;
  }

  /** @returns {HTMLDialogElement | null} */
  get dialog() {
    return this.querySelector(':scope > dialog');
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#guard?.abort();
    this.#guard = null;
  }

  /** Closes it, asking first while there is unsaved work. */
  async tryClose() {
    if (this.#asking || this.onCancel?.() === false) return;
    const what = this.unsaved?.();
    if (what) {
      this.#asking = true;
      const discard = await confirmDialog({ heading: t('discardHeading'), message: t('notSaved', { what }), confirm: t('discard'), cancel: t('keepEditing') });
      this.#asking = false;
      if (!discard) return;
    }
    this.close();
  }

  /** Closes it without asking. */
  close() {
    const d = this.dialog;
    if (d?.open) d.close();
    else this.open = false;
  }

  /** @param {Event} e  Escape. */
  #cancel(e) {
    if (!this.unsaved && !this.onCancel) return;
    e.preventDefault();
    this.tryClose();
  }

  #closed() {
    this.open = false;
    this.#guard?.abort();
    this.#guard = null;
    const back = /** @type {HTMLElement | null} */ (this.#returnFocus);
    this.#returnFocus = null;
    if (back?.isConnected && (!document.activeElement || document.activeElement === document.body)) back.focus({ preventScroll: true });
    this.dispatchEvent(new Event('close', { bubbles: true }));
  }

  /** @param {import('../base/lit.js').PropertyValues} changed */
  updated(changed) {
    if (!changed.has('open')) return;
    const d = this.dialog;
    if (!d) return;
    if (this.open && !d.open && this.inline) {
      // A sample in the page: shown as it is, without taking the focus.
      d.setAttribute('open', '');
    } else if (this.open && !d.open) {
      this.#returnFocus = document.activeElement;
      this.#show(d);
    } else if (!this.open && d.open) d.close();
  }

  /**
   * Opens the box once the controls inside have rendered (each renders in a
   * microtask after this element), so the focus goes straight to the one with
   * `autofocus` and screen readers don't first hear the × button.
   * @param {HTMLDialogElement} d
   */
  async #show(d) {
    for (let round = 0; round < 4; round++) {
      const pending = /** @type {import('../base/lit.js').ReactiveElement[]} */ ([...this.querySelectorAll('*')].filter((el) => /** @type {any} */ (el).isUpdatePending));
      if (!pending.length) break;
      await Promise.all(pending.map((el) => el.updateComplete));
    }
    if (!this.open || d.open || !this.isConnected) return;
    d.showModal();
    if (this.unsaved) {
      this.#guard = new AbortController();
      guardUnsaved(() => this.unsaved?.(), this.#guard.signal);
    }
    /** @type {HTMLElement | null} */ (this.querySelector('[autofocus]'))?.focus();
    // A name to change is typed over, as after Tab.
    const field = document.activeElement;
    if (field instanceof HTMLInputElement && field.type === 'text' && this.contains(field)) field.select();
  }

  /** @param {Event} e */
  #submitted(e) {
    e.preventDefault();
    this.submit?.();
  }

  render() {
    const body = typeof this.body === 'function' ? this.body() : this.body;
    const footer = typeof this.footer === 'function' ? this.footer() : this.footer;
    const cls = [this.wide && 'wide', this.size === 'm' && 'dlg-m', this.tall && 'dlg-tall', this.inline && 'kit-inline', this.cls].filter(Boolean).join(' ');
    const box = html`<div class="dlg-head">
          <h2 id=${this.#titleId}>${this.heading}</h2>
          <button type="button" class="icon-btn" aria-label=${t('close')} title=${t('close')} @click=${() => this.tryClose()}>${icon('x')}</button>
        </div>
        <div class="dlg-body">${body}</div>
        ${footer ? html`<div class="dlg-foot">${footer}</div>` : nothing}`;
    return html`<dialog class=${cls || nothing} aria-labelledby=${this.#titleId}
      @cancel=${(/** @type {Event} */ e) => this.#cancel(e)} @close=${() => this.#closed()}>
      ${this.submit ? html`<form class="dlg" novalidate @submit=${(/** @type {Event} */ e) => this.#submitted(e)}>${box}</form>` : html`<div class="dlg">${box}</div>`}
    </dialog>`;
  }
}
customElements.define('cd-dialog', CdDialog);

/**
 * Opens a dialog over the page and returns it; it leaves the page once closed.
 * `body` and `footer` may be functions: the dialog calls them again whenever it
 * renders, and `requestUpdate()` on it renders it again (after a change in a form).
 * A footer button with the class `left` stands apart at the left (Delete).
 * @param {{ heading: string, body: unknown, footer?: unknown, unsaved?: () => string | null | undefined | false,
 *   wide?: boolean, size?: '' | 'm', tall?: boolean, cls?: string, submit?: (() => unknown) | null, onCancel?: (() => unknown) | null, onClose?: () => void }} opts
 * @returns {CdDialog}
 */
export function openDialog({ heading, body, footer = null, unsaved = null, wide = false, size = '', tall = false, cls = '', submit = null, onCancel = null, onClose }) {
  const d = /** @type {CdDialog} */ (document.createElement('cd-dialog'));
  Object.assign(d, { heading, body, footer, unsaved, wide, size, tall, cls, submit, onCancel });
  d.addEventListener('close', () => {
    d.remove();
    onClose?.();
  }, { once: true });
  document.body.append(d);
  d.open = true;
  return d;
}

/**
 * Asks a question with two answers; resolves true for `confirm`. The safe answer
 * (`cancel`) has the focus, and Escape gives it too.
 * `details`, when given, follows the question (a list of what it changes).
 * @param {{ heading: string, message: unknown, details?: unknown, confirm?: string, cancel?: string, danger?: boolean }} opts
 * @returns {Promise<boolean>}
 */
export function confirmDialog({ heading, message, details = nothing, confirm = t('delete'), cancel = t('cancel'), danger = true }) {
  return new Promise((resolve) => {
    let answer = false;
    const textId = uid('dlgt');
    const d = openDialog({
      heading,
      body: html`<p class="dlg-text" id=${textId}>${message}</p>${details}`,
      footer: html`<cd-button label=${cancel} autofocus @click=${() => d.close()}></cd-button>
        <cd-button label=${confirm} primary ?danger=${danger} @click=${() => { answer = true; d.close(); }}></cd-button>`,
      onClose: () => resolve(answer),
    });
    d.updateComplete.then(() => d.dialog?.setAttribute('aria-describedby', textId));
  });
}
