// @ts-check
// <cd-setting-row>: one setting of a settings card (docs/develop/website-kit.md, "Layout",
// "Settings form"): what it is on the left, its control on the right.
//
//   <cd-setting-row id="setting-fps" heading="Frame rate"
//     description="How often effects are drawn." .content=${html`<cd-number …>`}>
//   </cd-setting-row>
//
// API
// - `heading`: the setting's name; `description`: a line or two under it (the
//   text stays under 40rem); `help`: longer help behind a "?" beside the name.
// - `content` (a template): the control, with `hide-label` and the heading as its
//   label, so screen readers name it. Beside the text, or under it when the row
//   is narrower than 476 px, as Windows' SettingsCard does. `stack` puts it
//   under the text at any width (a list, a group of choices).
// - `below` (a template): more under the row, the whole row wide (a list of
//   servers, a log).
// - `state`: "saving", "saved" (shown for a moment by its owner), "failed" or
//   "note", with `message`: why it failed, or what the service said.
// - `pending`: a change waits for Apply; `restarts` says what Apply restarts.
//   The row shows Apply and Cancel, which send `apply` and `revert` (bubbling);
//   `applying` keeps Apply busy meanwhile.
// - `locked`: why it can't be changed here (on another computer); the owner
//   disables the control.
// - `dense`: one line of a board (Settings): the name in a column of its own, cut
//   with its title when it is long, the control right after it, the state at the
//   row's end, the lock as an icon that names its reason, and a dot while a change
//   waits (`pending`): Apply and Cancel are the card's then (its head), not the row's.
// - highlight(): scrolls to the row, marks it for a moment and takes the focus
//   (a link to the setting opened it).
//
// The row is a group named by its heading and described by its description,
// state and lock, so a screen reader says them when the focus comes into it.
// A theme's CSS can target it as [data-part="setting-row"].

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { uid } from '../lib/util.js';
import './button.js';
import './help.js';
import { privateText } from './secret.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.setting-row', {
  saving: 'Saving…',
  saved: 'Saved',
  failed: 'Not saved',
  failedWith: 'Not saved: {message}',
  apply: 'Apply',
  applying: 'Applying…',
  cancel: 'Cancel',
  about: 'About {name}',
});

/** How long highlight() marks the row, in ms. */
const MARK_MS = 2400;

export class CdSettingRow extends CdElement {
  static properties = {
    heading: {},
    description: {},
    help: {},
    content: { attribute: false },
    below: { attribute: false },
    stack: { type: Boolean, reflect: true },
    state: { reflect: true },
    message: {},
    pending: { type: Boolean, reflect: true },
    restarts: {},
    applying: { type: Boolean },
    locked: {},
    dense: { type: Boolean, reflect: true },
  };

  #id = uid('setrow');
  #mark = 0;

  constructor() {
    super();
    this.heading = '';
    this.description = '';
    this.help = '';
    /** @type {unknown} */
    this.content = null;
    /** @type {unknown} */
    this.below = null;
    this.stack = false;
    /** @type {'' | 'saving' | 'saved' | 'failed' | 'note'} */
    this.state = '';
    this.message = '';
    this.pending = false;
    this.restarts = '';
    this.applying = false;
    this.locked = '';
    this.dense = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'setting-row';
    this.setAttribute('role', 'group');
    this.setAttribute('aria-labelledby', `${this.#id}-t`);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    clearTimeout(this.#mark);
  }

  willUpdate() {
    const id = this.#id;
    const ids = [
      this.description && `${id}-d`,
      this.locked && `${id}-l`,
      this.#stateText() && `${id}-s`,
      this.pending && `${id}-p`,
    ].filter(Boolean);
    if (ids.length) this.setAttribute('aria-describedby', ids.join(' '));
    else this.removeAttribute('aria-describedby');
  }

  /** Scrolls to the row, marks it for a moment and puts the focus on it. */
  highlight() {
    const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
    this.tabIndex = -1;
    this.scrollIntoView({ block: 'center', behavior: still ? 'auto' : 'smooth' });
    this.focus({ preventScroll: true });
    this.removeAttribute('highlight');
    // A new animation each time, also when it is marked again.
    void this.offsetWidth;
    this.setAttribute('highlight', '');
    clearTimeout(this.#mark);
    this.#mark = window.setTimeout(() => this.removeAttribute('highlight'), MARK_MS);
  }

  /** @param {string} type */
  #send(type) {
    this.dispatchEvent(new Event(type, { bubbles: true }));
  }

  /** What the state line says. */
  #stateText() {
    switch (this.state) {
      case 'saving': return t('saving');
      case 'saved': return t('saved');
      case 'failed': return this.message ? t('failedWith', { message: this.message }) : t('failed');
      case 'note': return this.message;
      default: return '';
    }
  }

  render() {
    const id = this.#id;
    const text = this.#stateText();
    // Saving and saved sit on the heading's line; what fails or a note gets a line.
    const short = this.state === 'saving' || this.state === 'saved';
    const state = text ? html`<span class=${`kit-setrow-state ${this.state}`} id=${`${id}-s`}>${this.state === 'saved'
      ? icon('check') : this.state === 'failed' ? icon('warn') : nothing}<span>${privateText(text)}</span></span>` : nothing;
    const locked = this.locked ? html`<span class="kit-setrow-locked" id=${`${id}-l`} title=${this.dense ? this.locked : nothing}>${icon('system')}<span>${this.locked}</span></span>` : nothing;
    return html`<div class="kit-setrow-text">
        <span class="kit-setrow-title"><span id=${`${id}-t`} title=${this.dense ? this.heading : nothing}>${this.heading}</span>${this.help
          ? html`<cd-help label=${t('about', { name: this.heading })} .text=${this.help}></cd-help>` : nothing}${this.dense ? locked : nothing}${short ? state : nothing}</span>
        ${this.description ? html`<span class="kit-setrow-desc" id=${`${id}-d`}>${this.description}</span>` : nothing}
        ${this.dense ? nothing : locked}
        ${short ? nothing : state}
      </div>
      ${this.content == null || this.content === nothing ? nothing : html`<div class="kit-setrow-ctl">${this.content}</div>`}
      ${this.below ? html`<div class="kit-setrow-below">${this.below}</div>` : nothing}
      ${this.pending && this.dense ? html`<span class="kit-setrow-waits" id=${`${id}-p`} title=${this.restarts}><span class="vh">${this.restarts}</span></span>` : nothing}
      ${this.pending && !this.dense ? html`<div class="kit-setrow-apply">
        <p id=${`${id}-p`}>${this.restarts}</p>
        <span class="kit-setrow-btns">
          <cd-button small primary label=${t('apply')} busy-label=${t('applying')} ?busy=${this.applying}
            @click=${() => this.#send('apply')}></cd-button>
          <cd-button small ghost label=${t('cancel')} ?disabled=${this.applying} @click=${() => this.#send('revert')}></cd-button>
        </span>
      </div>` : nothing}`;
  }
}
customElements.define('cd-setting-row', CdSettingRow);
