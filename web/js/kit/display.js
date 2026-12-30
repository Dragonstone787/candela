// @ts-check
// Things that show a state: <cd-badge>, <cd-note>, <cd-empty>.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { privateText } from './secret.js';

/** @typedef {'' | 'ok' | 'warn' | 'bad'} Tone */

const TONE_ICON = { '': 'info', ok: 'check', warn: 'warn', bad: 'warn' };

/**
 * A short state in a small frame: "Running", "3 readings". The text is its
 * children; `tone` colours it ("ok", "warn", "bad"), `icon` puts an icon first.
 */
export class CdBadge extends CdElement {
  static properties = {
    tone: { reflect: true },
    icon: {},
  };

  constructor() {
    super();
    /** @type {Tone} */
    this.tone = '';
    this.icon = '';
  }

  render() {
    return this.icon ? icon(this.icon) : nothing;
  }
}
customElements.define('cd-badge', CdBadge);

/**
 * A message in the flow of the page: what to know, what went wrong. `heading`
 * comes first in bold, `text` (or the children) after it. `tone`: "" (a hint),
 * "ok", "warn" or "bad". Shown when the page loads, it is not read out on its
 * own; `live` makes it a status that screen readers read when it appears.
 */
export class CdNote extends CdElement {
  static properties = {
    tone: { reflect: true },
    heading: {},
    text: {},
    icon: {},
    live: { type: Boolean },
  };

  constructor() {
    super();
    /** @type {Tone} */
    this.tone = '';
    this.heading = '';
    this.text = '';
    this.icon = '';
    this.live = false;
  }

  willUpdate() {
    if (this.live) this.setAttribute('role', this.tone === 'bad' ? 'alert' : 'status');
    else this.removeAttribute('role');
  }

  render() {
    return html`${icon(this.icon || TONE_ICON[this.tone] || 'info')}${this.heading || this.text
      ? html`<p class="kit-note-text">${this.heading ? html`<strong>${this.heading}</strong> ` : nothing}${privateText(this.text)}</p>` : nothing}`;
  }
}
customElements.define('cd-note', CdNote);

/**
 * What a list shows when it has nothing: `heading` says what is missing, `text`
 * why or what to do, and `actions` (a template) the way there.
 */
export class CdEmpty extends CdElement {
  static properties = {
    heading: {},
    text: {},
    actions: { attribute: false },
  };

  constructor() {
    super();
    this.heading = '';
    this.text = '';
    /** @type {unknown} */
    this.actions = null;
  }

  render() {
    return html`<p class="kit-empty-title">${this.heading}</p>${this.text ? html`<p class="kit-empty-text">${this.text}</p>` : nothing}${this.actions
      ? html`<div class="kit-empty-actions">${this.actions}</div>` : nothing}`;
  }
}
customElements.define('cd-empty', CdEmpty);
