// @ts-check
// Monitor › Events: what happened (games, alerts, devices, profiles…), in a panel of
// its own beside the readings' (sensors-overview.js) and under a game session's graphs
// (sensors-session.js). The graphs themselves show readings only.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { eventRows, getEvents } from '../lib/history.js';
import { messages } from '../lib/i18n.js';
import { timeOf, whenOf } from '../lib/sessions.js';
import { poll } from '../ui.js';

const t = messages('monitor.events', {
  title: 'Events',
  none: 'No events',
  times: '{n}×',
  between: '{from} to {to}',
});

const DAY = 86_400_000;
/** How often what is new is asked for, ms. */
const LOOK = 15_000;
/** The most events asked for, the newest. */
const MOST = 500;

/** The panel's name. */
export const eventsTitle = () => t('title');

/** @typedef {import('../lib/history.js').EventRow} EventRow */

/**
 * What happened, newest first; the same again and again is one row with how often.
 * It shows the last `span` ms, a day at least, or, with `from` and `to` (a game
 * session), what else happened in that stretch, under a heading of its own and
 * only when there is something. A long text shows whole when its row is pressed.
 */
export class MonEvents extends CdElement {
  static properties = {
    span: { type: Number },
    from: { type: Number },
    to: { type: Number },
    rows: { state: true },
    open: { state: true },
  };

  /** The question whose answer counts. */
  #asked = 0;

  constructor() {
    super();
    this.span = DAY;
    this.from = NaN;
    this.to = NaN;
    /** Null: not known yet. @type {EventRow[] | null} */
    this.rows = null;
    /** The rows that show their whole text, by their first event. @type {Set<string>} */
    this.open = new Set();
  }

  connectedCallback() {
    super.connectedCallback();
    poll(() => (this.hasUpdated && !this.#session ? this.#ask() : undefined), LOOK, this.life);
  }

  get #session() { return Number.isFinite(this.from) && Number.isFinite(this.to); }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    if (changed.has('span') || changed.has('from') || changed.has('to')) this.#ask();
  }

  async #ask() {
    const { life } = this;
    const session = this.#session;
    const mine = ++this.#asked;
    try {
      const d = await getEvents(session ? { from: this.from, to: this.to, limit: MOST } : { from: Date.now() - Math.max(DAY, this.span || 0), limit: MOST }, { signal: life });
      if (life.aborted || mine !== this.#asked) return;
      const events = Array.isArray(d?.events) ? d.events : [];
      // A session's own start and end are its heading's.
      this.rows = eventRows(session ? events.filter((e) => e.kind !== 'game') : events);
    } catch {
      if (!life.aborted && mine === this.#asked) this.rows ??= [];
    }
  }

  /** @param {string} key */
  #toggle(key) {
    const next = new Set(this.open);
    if (!next.delete(key)) next.add(key);
    this.open = next;
  }

  /** @param {EventRow} e */
  #row(e) {
    const key = `${e.first} ${e.text}`;
    const today = new Date(e.t).toDateString() === new Date().toDateString();
    return html`<li data-tone=${e.tone || nothing}><button type="button" aria-expanded=${this.open.has(key) ? 'true' : 'false'}
        title=${e.count > 1 ? t('between', { from: whenOf(e.first), to: whenOf(e.t) }) : whenOf(e.t)} @click=${() => this.#toggle(key)}>
      ${e.tone ? icon('warn') : html`<i class="mon-ev-dot"></i>`}<time datetime=${new Date(e.t).toISOString()}>${today || this.#session ? timeOf(e.t) : whenOf(e.t)}</time>
      <span class="mon-ev-text">${e.text}</span>${e.count > 1 ? html` <span class="mon-ev-n">${t('times', { n: e.count })}</span>` : nothing}</button></li>`;
  }

  render() {
    const { rows } = this;
    if (this.#session && !rows?.length) return nothing;
    return html`${this.#session ? html`<h3>${t('title')}</h3>` : nothing}${rows?.length ? html`<ol class="mon-ev" aria-label=${t('title')}>${rows.map((e) => this.#row(e))}</ol>`
      : rows ? html`<p class="mon-ev-none">${t('none')}</p>` : nothing}`;
  }
}
customElements.define('cd-mon-events', MonEvents);
