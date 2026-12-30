// @ts-check
// <cd-timeline>: what happened, as marks on a strip of time: a game started,
// a profile changed, a fan stopped. Pointing at a mark (or reaching it with the
// keys) puts the cursor of the graphs in its `sync` group at its time.

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { timeLabel } from '../lib/series.js';
import { now } from './clock.js';
import { joinGroup } from './sync.js';
import { messages } from '../lib/i18n.js';

const SECOND = 1000, MINUTE = 60 * SECOND, DAY = 24 * 60 * MINUTE;

/** The timeline's words, in one place for translating. */
const tr = messages('shell.kit.timeline', {
  label: 'Events',
  none: 'Nothing happened in this time',
  now: 'now',
  ago: 'the last {span}',
});

/** Something that happened. @typedef {import('./graph.js').GraphEvent} TimelineEvent */

/** How a time reads on the timeline: the clock, with the date over days. @param {number} t @param {number} span */
function when(t, span) {
  const clock = timeLabel(t, { step: span > 10 * MINUTE ? MINUTE : SECOND });
  return span >= DAY ? `${timeLabel(t, { step: DAY })} ${clock}` : clock;
}

/**
 * Marks for `events` ({ t, label, tone }) on a strip of the last `span` ms
 * (following the time), or of `from`–`to`; in a `sync` group it shows the
 * stretch the group's graphs show after zooming, and their cursor.
 *
 * The marks are a toolbar: Tab reaches it, the arrow keys, Home and End move
 * between the marks, and each says what happened and when. Pointing at one or
 * reaching it puts the group's cursor at its time; choosing it (a click,
 * Enter, Space) says so in a `select` event ({ event }).
 */
export class CdTimeline extends CdElement {
  static properties = {
    events: { attribute: false },
    span: { type: Number },
    from: { type: Number },
    to: { type: Number },
    sync: {},
    label: {},
  };

  /** @type {import('./sync.js').Group | null} */
  #group = null;
  /** @type {AbortController | null} */
  #joined = null;
  /** The mark that has the tab stop. */
  #stop = 0;
  /** The mark pointed at or focused (-1: none), whose label shows. */
  #active = -1;
  /** Whether this timeline put the group's cursor where it is. */
  #placed = false;

  constructor() {
    super();
    /** @type {TimelineEvent[]} */
    this.events = [];
    this.span = 10 * MINUTE;
    this.from = NaN;
    this.to = NaN;
    this.sync = '';
    this.label = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'timeline';
    this.#join();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#joined?.abort();
    this.#joined = null;
  }

  #join() {
    this.#joined?.abort();
    if (!this.isConnected) return;
    const ctl = new AbortController();
    this.#joined = ctl;
    this.#group = joinGroup(this.sync, ctl.signal);
    // The cursor moves with the pointer over a graph: it is drawn by a custom
    // property, not by rendering again.
    const off = this.#group.cursor.subscribe((t) => this.#showCursor(t));
    ctl.signal.addEventListener('abort', off, { once: true });
    this.requestUpdate();
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (changed.has('sync') && changed.get('sync') !== undefined) this.#join();
  }

  /** The stretch shown: the group's zoom, `from`–`to`, or the last `span` ms. */
  #range() {
    const v = this.#group?.view.value;
    if (v) return { from: v.from, to: v.to, live: false };
    if (Number.isFinite(this.from) && Number.isFinite(this.to) && this.to > this.from) return { from: this.from, to: this.to, live: false };
    const end = now.value;
    return { from: end - Math.max(SECOND, this.span || 10 * MINUTE), to: end, live: true };
  }

  /** @param {number | null} t */
  #showCursor(t) {
    const r = this.#lastRange;
    const k = t === null || !r ? NaN : (t - r.from) / (r.to - r.from || 1);
    if (Number.isFinite(k) && k >= 0 && k <= 1) {
      this.style.setProperty('--kit-tl-cursor', String(k));
      this.toggleAttribute('data-cursor', true);
    } else this.toggleAttribute('data-cursor', false);
  }

  /** @type {{ from: number, to: number } | null} */
  #lastRange = null;

  /** The marks in view, oldest first. */
  #shown() {
    const r = this.#range();
    this.#lastRange = r;
    return { r, list: this.events.filter((e) => e.t >= r.from && e.t <= r.to).sort((a, b) => a.t - b.t) };
  }

  /** @param {number} i @param {TimelineEvent} ev */
  #activate(i, ev) {
    this.#active = i;
    this.#placed = true;
    if (this.#group) this.#group.cursor.value = ev.t;
    this.requestUpdate();
  }

  #deactivate() {
    this.#active = -1;
    if (this.#placed && this.#group) this.#group.cursor.value = null;
    this.#placed = false;
    this.requestUpdate();
  }

  /** @param {KeyboardEvent} e @param {number} count */
  #onKey(e, count) {
    const marks = [...this.querySelectorAll('.kit-tl-mark')];
    const at = marks.indexOf(/** @type {Element} */ (document.activeElement));
    /** @type {Record<string, number>} */
    const moves = { ArrowRight: at + 1, ArrowDown: at + 1, ArrowLeft: at - 1, ArrowUp: at - 1, Home: 0, End: count - 1 };
    if (!(e.key in moves)) return;
    const to = Math.min(count - 1, Math.max(0, moves[e.key]));
    e.preventDefault();
    if (to < 0 || to === at) return;
    this.#stop = to;
    for (const [k, m] of marks.entries()) m.setAttribute('tabindex', k === to ? '0' : '-1');
    /** @type {HTMLElement} */ (marks[to]).focus();
  }

  render() {
    const { r, list } = this.#shown();
    const span = r.to - r.from || 1;
    if (this.#stop >= list.length) this.#stop = Math.max(0, list.length - 1);
    const name = this.label || tr('label');
    const active = list[this.#active];
    const edge = (/** @type {number} */ t) => (r.live ? (t >= r.to ? tr('now') : timeLabel(t, { end: r.to, step: span / 4 })) : when(t, span));
    return html`<div class="kit-tl-track" role=${list.length ? 'toolbar' : 'group'} aria-label=${name}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.#onKey(e, list.length)}>
        <span class="kit-tl-line" aria-hidden="true"></span>
        <span class="kit-tl-cursor" aria-hidden="true"></span>
        ${list.length ? list.map((ev, i) => html`<button type="button" class="kit-tl-mark" data-tone=${ev.tone || nothing}
          .style=${`--x: ${((ev.t - r.from) / span).toFixed(4)}`} tabindex=${i === this.#stop ? '0' : '-1'}
          aria-label=${`${ev.label}, ${when(ev.t, span)}`}
          @pointerenter=${() => this.#activate(i, ev)} @pointerleave=${() => this.#deactivate()}
          @focus=${() => this.#activate(i, ev)} @blur=${() => this.#deactivate()}
          @click=${() => this.dispatchEvent(new CustomEvent('select', { detail: { event: ev } }))}></button>`)
        : html`<span class="kit-tl-none">${tr('none')}</span>`}
        ${active ? html`<span class="kit-tl-label" aria-hidden="true" .style=${`--x: ${((active.t - r.from) / span).toFixed(4)}`}>${active.label} · ${when(active.t, span)}</span>` : nothing}
      </div>
      <p class="kit-tl-axis" aria-hidden="true"><span>${edge(r.from)}</span><span>${edge(r.to)}</span></p>`;
  }

  updated() {
    // The range may have moved (it follows the time): the cursor with it.
    this.#showCursor(this.#group?.cursor.peek() ?? null);
  }
}
customElements.define('cd-timeline', CdTimeline);
