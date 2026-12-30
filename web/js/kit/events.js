// @ts-check
// <cd-event-list>: what happened, newest first.

import { CdElement } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { fmtClock } from '../lib/format.js';
import './display.js';
import './button.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.events', {
  fewer: 'Show fewer',
  all: 'Show all {n}',
});

/**
 * @typedef {object} EventEntry
 * @property {string} key
 * @property {number} at When, in ms since 1970.
 * @property {string} what A word or two in a badge: "Started", "Ended".
 * @property {import('./display.js').Tone} [tone]
 * @property {string} heading What it was about, in bold.
 * @property {string} text What happened.
 */

/**
 * A log: each entry its time, a badge and a line. The first `short` show, and a
 * button shows the rest. `label` names the list for screen readers.
 */
export class CdEventList extends CdElement {
  static properties = {
    events: { attribute: false },
    short: { type: Number },
    label: {},
    all: { state: true },
  };

  constructor() {
    super();
    /** @type {EventEntry[]} */
    this.events = [];
    this.short = 8;
    this.label = '';
    this.all = false;
  }

  render() {
    const shown = this.all ? this.events : this.events.slice(0, this.short);
    return html`<ol class="kit-events" aria-label=${this.label || nothing}>${repeat(shown, (e) => e.key, (e) => {
      const at = new Date(e.at);
      // The spaces between the parts (which the grid doesn't show) keep them apart for screen readers.
      return html`<li><time class="kit-events-time" datetime=${Number.isFinite(e.at) ? at.toISOString() : nothing}>${fmtClock(at)}</time> <cd-badge
        tone=${e.tone || ''}>${e.what}</cd-badge> <span class="kit-events-text"><strong>${e.heading}</strong> ${e.text}</span></li>`;
    })}</ol>${this.events.length > this.short ? html`<cd-button small ghost label=${this.all ? t('fewer') : t('all', { n: this.events.length })}
      @click=${() => { this.all = !this.all; }}></cd-button>` : nothing}`;
  }
}
customElements.define('cd-event-list', CdEventList);
