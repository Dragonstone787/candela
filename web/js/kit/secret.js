// @ts-check
// <cd-secret>: text that shouldn't be read off a shared or streamed screen: an
// address, a code, a token, a user name. A stand-in as long as the text, of random
// letters and digits (lib/private.js), is drawn blurred in its place; a click
// shows the text, another hides it. The text itself is in the page only while it
// shows.
//
//   <cd-secret label="Pairing code" .value=${code}></cd-secret>
//   <cd-secret parts .value=${'Can’t reach 192.168.1.20'}></cd-secret>
//
// API
// - `value`: the text, a property only (no attribute, which the page would show).
//   A new value is hidden again.
// - `label`: what it is, for screen readers: "Pairing code, hidden".
// - `parts`: only what is private in the text (splitPrivate()) is blurred, each
//   part by itself; the rest reads as it is. `secrets`: more that is private in it.
//
// Each blurred text is a <button> with data-part="secret". For text that may have
// something private in it:
// - privateText(text): the text, or a <cd-secret parts> when it has;
// - blurred(text): the same without buttons, for text in a link or a control;
// - hidePrivate(node): the same for nodes built with h().
// A field with private text is <cd-input private>.

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { hasPrivate, splitPrivate, standIn } from '../lib/private.js';
import { messages } from '../lib/i18n.js';

/** The words it says, in one place for translations. */
const t = messages('shell.kit.secret', {
  click: 'Click to show',
  hide: 'Click to hide',
  hidden: '{label}, hidden',
  shown: '{label}: {value}',
  private: 'Private text',
  address: 'Network address',
  user: 'User name',
  serial: 'Serial number',
});

/** The tooltip of something hidden, or shown. @param {boolean} shown */
export const secretTip = (shown) => (shown ? t('hide') : t('click'));
/** The name of something hidden, for screen readers. @param {string} label */
export const hiddenName = (label) => t('hidden', { label });

export class CdSecret extends CdElement {
  static properties = {
    label: {},
    value: { attribute: false },
    parts: { type: Boolean, reflect: true },
    secrets: { attribute: false },
    shown: { state: true },
  };

  constructor() {
    super();
    this.label = '';
    this.value = '';
    this.parts = false;
    /** @type {readonly unknown[]} */
    this.secrets = [];
    /** The parts shown, by their place in the text. @type {ReadonlySet<number>} */
    this.shown = new Set();
  }

  /** @param {Map<string, unknown>} changed */
  willUpdate(changed) {
    if (changed.has('value') && this.shown.size) this.shown = new Set();
  }

  /** @param {number} i @param {MouseEvent} e */
  #toggle(i, e) {
    // In a label or a link, showing it does nothing more.
    e.preventDefault();
    e.stopPropagation();
    const next = new Set(this.shown);
    if (!next.delete(i)) next.add(i);
    this.shown = next;
  }

  /** @param {string} text @param {string} label @param {number} i */
  #button(text, label, i) {
    const on = this.shown.has(i);
    return html`<button type="button" class="kit-secret" data-part="secret" title=${secretTip(on)}
      aria-label=${on ? t('shown', { label, value: text }) : hiddenName(label)}
      @click=${(/** @type {MouseEvent} */ e) => this.#toggle(i, e)}>${on ? text : html`<span class="kit-blur" aria-hidden="true">${standIn(text)}</span>`}</button>`;
  }

  render() {
    const text = String(this.value ?? '');
    if (!text) return nothing;
    if (!this.parts) return this.#button(text, this.label || t('private'), 0);
    return splitPrivate(text, this.secrets).map((p, i) => (p.kind
      ? this.#button(p.text, p.kind === 'secret' ? this.label || t('private') : t(p.kind), i) : p.text));
  }
}
customElements.define('cd-secret', CdSecret);

/**
 * Text as a page shows it: itself, or its private parts blurred until a click.
 * What isn't text (a template) stays as it is.
 * @param {unknown} text @param {readonly unknown[]} [secrets]  More that is private in it.
 */
export const privateText = (text, secrets = []) => (typeof text === 'string' && hasPrivate(text, secrets)
  ? html`<cd-secret parts .value=${text} .secrets=${secrets}></cd-secret>` : text);

/** Text in a link or a control, which can't have a button in it: its private parts stay blurred. @param {string} text @param {readonly unknown[]} [secrets] */
export const blurred = (text, secrets = []) => splitPrivate(text, secrets).map((p) => (p.kind ? html`<span class="kit-blur" aria-hidden="true">${standIn(p.text)}</span>` : p.text));

/**
 * Blurs what is private in the text of nodes built with h().
 * @template {Element} E
 * @param {E} node @param {readonly unknown[]} [secrets]
 * @returns {E}
 */
export function hidePrivate(node, secrets = []) {
  const walk = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
  /** @type {Text[]} */
  const found = [];
  while (walk.nextNode()) {
    const text = /** @type {Text} */ (walk.currentNode);
    if (hasPrivate(text.data, secrets) && !text.parentElement?.closest('cd-secret, textarea, option')) found.push(text);
  }
  for (const text of found) {
    const secret = new CdSecret();
    Object.assign(secret, { parts: true, value: text.data, secrets });
    text.replaceWith(secret);
  }
  return node;
}
