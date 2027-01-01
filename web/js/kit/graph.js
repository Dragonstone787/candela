// @ts-check
// <cd-graph>: several readings over time on a canvas, with events on the
// timeline, a cursor that reads every value at a time (shared with the graphs
// of the same `sync` group), zoom and pan, and the minimum, average and maximum
// of what it shows.
//
// Drawing: two canvases, one for the readings and one for the cursor, so moving
// the pointer redraws only the cursor. Each reading is drawn from at most four
// points per pixel column (lib/series.js, decimate()), so the cost follows the
// width, not the number of values. Where a reading has over twice as many values
// as the plot has columns, each column is a bar from its lowest to its highest
// value, joined to the column before: it looks like the line, and without a GPU
// it costs a small part of stroking a thick zigzag (or filling a band), which
// took most of a second for a day of 8 readings. It draws on the kit's clock
// (clock.js): once per frame however many readings changed, never while out of
// view or while the window is hidden, and without reading the layout. Its
// colours are the theme's roles (graph.css), read again when the theme changes.

import { CdElement } from '../base/element.js';
import { html, nothing, render } from '../base/lit.js';
import { columnBars, decimate, emptyStretches, markLabel, niceTicks, pace, timeLabel, timeTicks } from '../lib/series.js';
import { cancelFrame, entrySize, fitCanvas, frame, onColors, themeColors, watchSize, watchView } from './clock.js';
import { joinGroup } from './sync.js';
import { fmtNumber } from './tile.js';
import { unitText } from '../lib/format.js';
import { DASHES, swatch } from './legend.js';
import { messages } from '../lib/i18n.js';

const SECOND = 1000, MINUTE = 60 * SECOND, DAY = 24 * 60 * MINUTE;

/** The graph's words, in one place for translating. */
const tr = messages('shell.kit.graph', {
  noData: 'No data',
  loading: 'Loading',
  label: 'Graph',
  keys: 'Arrow keys move the cursor and read the values, Home and End go to the first and the last, plus and minus zoom, Page Up and Page Down move through time, 0 shows everything again, Escape hides the cursor.',
  noCursor: 'Press an arrow key to read the values.',
  noValue: 'no value',
  reset: 'Show everything',
  // Where nothing was recorded, and before the first record.
  notRecorded: 'Not recorded',
  recordedSince: 'Recorded since {when}',
  gaps: { one: 'not recorded for {n} stretch', other: 'not recorded for {n} stretches' },
  range: '{from} to {to}',
});

/**
 * A reading the graph draws. `data` holds its values over time; `color` is its
 * series colour, 1 to 8 (by its place when not given); `axis: 'right'` puts it
 * on a second scale at the right (another unit), which reaches at least over
 * `range` ([low, high]) when given, so a steady reading looks steady; `hidden`
 * starts it hidden; `dash` (1 to 3) is its line's style, for telling several
 * readings apart by more than their colour; `removable` gives it a button in the
 * legend's table that takes it out.
 *
 * Values that are averages of longer steps can bring each step's lowest and
 * highest (`low`, `high`, at the same times): the minimum and maximum count
 * them, and a reading on its own shows them as a band behind its line. `detail`
 * is a part of it in finer steps, drawn when all in view is within it.
 * @typedef {import('../lib/series.js').Series} Series
 * @typedef {{ data: Series, low?: Series | null, high?: Series | null }} Values
 * @typedef {{
 *   key: string, label: string, data: Series | null, low?: Series | null, high?: Series | null,
 *   detail?: (Values & { from: number, to: number }) | null,
 *   unit?: string, digits?: number | null, kind?: string,
 *   color?: number, dash?: number, axis?: 'left' | 'right', range?: [number, number], hidden?: boolean, removable?: boolean,
 * }} GraphSeries
 */

/** Something that happened, on the timeline: a line at `t` with its label. @typedef {{ t: number, label: string, tone?: '' | 'warn' | 'bad' }} GraphEvent */


/** The stretch of time shown, and whether it follows the time. @typedef {{ from: number, to: number, live: boolean }} Shown */

/**
 * Where everything sits after the last drawing, for the cursor and the pointer.
 * @typedef {{
 *   x0: number, y0: number, w: number, h: number, from: number, to: number,
 *   left: { lo: number, hi: number }, right: { lo: number, hi: number } | null,
 * }} Geometry
 */

/** The custom properties the canvases take their colours from (graph.css). */
const COLOURS = {
  s1: '--kit-series-1', s2: '--kit-series-2', s3: '--kit-series-3', s4: '--kit-series-4',
  s5: '--kit-series-5', s6: '--kit-series-6', s7: '--kit-series-7', s8: '--kit-series-8',
  grid: '--kit-graph-grid', axis: '--kit-graph-axis', label: '--kit-graph-label',
  cursor: '--kit-graph-cursor', ring: '--kit-graph-ring', warn: '--kit-graph-warn', bad: '--kit-graph-bad',
  empty: '--kit-graph-empty',
};
/** @typedef {keyof typeof COLOURS} ColourKey */

/** One buffer of points for every graph: they draw one after the other. */
let points = new Float64Array(8 * 1026);
/** @param {number} columns */
function buffer(columns) {
  const need = 8 * (Math.ceil(columns) + 2);
  if (points.length < need) points = new Float64Array(need);
  return points;
}

/** The space around the plot: above, under (the time), beside the scales. */
const PAD_TOP = 8, PAD_BOTTOM = 20, PAD_SIDE = 8, LABEL_GAP = 6;

let ids = 0;

/** A reading's value with its unit. @param {GraphSeries} s @param {number} val */
const textOf = (s, val) => `${fmtNumber(val, { digits: s.digits ?? null, unit: s.unit ?? '', kind: s.kind ?? '' })}${s.unit ? ` ${unitText(s.unit)}` : ''}`;

/**
 * Several readings over time. Give it `series` (GraphSeries) and, for things
 * that happened, `events` (GraphEvent). It shows the last `span` ms (10 min)
 * and follows the time, or, with `from` and `to`, that stretch.
 *
 * - `min` and `max` fix the left scale (0 to 100 for a load); else it fits
 *   what it shows. A reading with `axis: 'right'` gets a scale on the right.
 * - Zoom: Ctrl and the wheel (or pinching), plus and minus; pan: dragging,
 *   sideways scrolling, Page Up and Page Down; a double click, 0 or the button
 *   that shows while zoomed show everything again. Zooming out all the way
 *   follows the time again.
 * - The cursor: the pointer, or the arrow keys; it reads every value at its
 *   time, and graphs with the same `sync` name show it too, and zoom and pan
 *   together.
 * - The legend (`legend="none"` leaves it out) hides and shows readings; with
 *   `stats` it gives the minimum, average and maximum of what is shown; with
 *   `legend="table"` under each other, or for one reading alone just that line.
 * - `empty` says where nothing was recorded; `since` is when recording began.
 * - `end` is the time it follows, when that isn't its newest value's; `least`
 *   the shortest stretch zooming goes down to (ten values otherwise).
 * - `loading` says the values are on their way; a reading without values
 *   leaves a gap, as does one that skipped values.
 *
 * For screen readers it is a slider named `label`: the arrow keys move the
 * cursor, and its value is what the cursor reads. Nothing is read out when new
 * values arrive.
 *
 * Its height: `rows` dashboard rows (3 by default), or its parent's with `fill`.
 * @fires toggle  A reading was hidden or shown from the legend: { key, hidden }.
 * @fires remove  A removable reading's button in the legend: { key }.
 * @fires view  Zoomed or panned, or back to everything: { view: { from, to } | null, width } (the plot's pixels).
 */
export class CdGraph extends CdElement {
  static properties = {
    series: { attribute: false },
    events: { attribute: false },
    span: { type: Number },
    from: { type: Number },
    to: { type: Number },
    min: { type: Number },
    max: { type: Number },
    label: {},
    sync: {},
    loading: { type: Boolean, reflect: true },
    legend: {},
    stats: { type: Boolean },
    empty: { type: Boolean },
    since: { type: Number },
    end: { type: Number },
    least: { type: Number },
    rows: { type: Number, reflect: true },
    fill: { type: Boolean, reflect: true },
  };

  /** @type {import('./sync.js').Group | null} */
  #group = null;
  /** @type {AbortController | null} */
  #joined = null;
  /** @type {AbortSignal | null} The life the observers were set up for. */
  #wired = null;
  #visible = false;
  /** @type {{ w: number, h: number, dpr: number } | null} */
  #size = null;
  /** @type {{ version: number, values: Record<ColourKey, string> } | null} */
  #colors = null;
  #font = '12px sans-serif';
  #drawnColors = -1;
  #dirtyBase = true;
  #dirtyOver = true;
  /** @type {Geometry | null} */
  #geo = null;
  /** @type {Map<string, boolean>} What the legend hid or showed, by key. */
  #toggled = new Map();
  /** @type {Map<string, { min: number, avg: number, max: number }>} */
  #stats = new Map();
  #statsKey = '';
  /** Where nothing was recorded, in view. @type {import('../lib/series.js').Stretch[]} */
  #gaps = [];
  /** What it shows besides the readings, in words for screen readers. */
  #summary = '';
  /** The fingers on it, for pinching: where each is, and the times under two of them. @type {Map<number, number>} */
  #fingers = new Map();
  /** @type {{ a: number, b: number } | null} */
  #pinch = null;
  /** @type {(() => void)[]} */
  #unwatch = [];
  /** Who placed the cursor: the pointer takes it away when it leaves. */
  #cursorBy = '';
  /** @type {{ x: number, from: number, to: number, moved: boolean } | null} */
  #drag = null;
  #id = `kit-graph-${++ids}`;
  /** @type {HTMLCanvasElement | null} */
  #base = null;
  /** @type {HTMLCanvasElement | null} */
  #over = null;
  /** @type {HTMLElement | null} */
  #plot = null;
  /** @type {HTMLElement | null} */
  #tip = null;
  /** @type {HTMLElement | null} */
  #note = null;
  /** @type {HTMLButtonElement | null} */
  #reset = null;
  #noteText = '';

  constructor() {
    super();
    /** @type {GraphSeries[]} */
    this.series = [];
    /** @type {GraphEvent[]} */
    this.events = [];
    this.span = 10 * MINUTE;
    this.from = NaN;
    this.to = NaN;
    this.min = NaN;
    this.max = NaN;
    this.label = '';
    this.sync = '';
    this.loading = false;
    this.legend = '';
    this.stats = false;
    this.empty = false;
    this.since = NaN;
    this.end = NaN;
    this.least = NaN;
    /** @type {number | null} */
    this.rows = null;
    this.fill = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'graph';
    this.#join();
    this.#watchData();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#joined?.abort();
    this.#joined = null;
    for (const off of this.#unwatch) off();
    this.#unwatch = [];
    cancelFrame(this);
  }

  /** Joins the `sync` group (or a group of its own) and follows its cursor and view. */
  #join() {
    this.#joined?.abort();
    if (!this.isConnected) return;
    const ctl = new AbortController();
    this.#joined = ctl;
    const g = joinGroup(this.sync, ctl.signal);
    this.#group = g;
    const offCursor = g.cursor.subscribe(() => {
      this.#dirtyOver = true;
      this.#speak();
      frame(this);
    });
    let first = true;
    const offView = g.view.subscribe((v) => {
      this.#dirtyBase = this.#dirtyOver = true;
      if (this.#reset) this.#reset.hidden = !v;
      frame(this);
      if (!first) this.dispatchEvent(new CustomEvent('view', { detail: { view: v, width: this.#geo?.w ?? 0 } }));
      first = false;
    });
    ctl.signal.addEventListener('abort', () => { offCursor(); offView(); }, { once: true });
  }

  /** Draws again whenever a reading takes a value. */
  #watchData() {
    for (const off of this.#unwatch) off();
    this.#unwatch = [];
    if (!this.isConnected) return;
    const again = () => {
      this.#dirtyBase = this.#dirtyOver = true;
      frame(this);
    };
    for (const s of this.series) for (const d of [s.data, s.low, s.high]) if (d) this.#unwatch.push(d.watch(again));
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (changed.has('sync') && changed.get('sync') !== undefined) this.#join();
    if (changed.has('series')) this.#watchData();
    if (changed.has('series') || changed.has('events') || changed.has('span') || changed.has('from') || changed.has('to')
      || changed.has('min') || changed.has('max') || changed.has('loading') || changed.has('empty') || changed.has('since') || changed.has('end')) {
      this.#dirtyBase = this.#dirtyOver = true;
    }
  }

  updated() {
    this.#wire();
    frame(this);
  }

  /** Finds its canvases and starts watching its size and view (again after it was moved). */
  #wire() {
    if (this.#wired === this.life) return;
    this.#wired = this.life;
    this.#plot = this.querySelector('.kit-graph-plot');
    this.#base = this.querySelector('.kit-graph-base');
    this.#over = this.querySelector('.kit-graph-over');
    this.#tip = this.querySelector('.kit-graph-tip');
    this.#note = this.querySelector('.kit-graph-note');
    this.#reset = this.querySelector('.kit-graph-reset');
    if (this.#reset) this.#reset.hidden = !this.#group?.view.peek();
    if (!this.#plot) return;
    watchSize(this.#plot, (e) => {
      this.#size = entrySize(e);
      this.#dirtyBase = this.#dirtyOver = true;
      frame(this);
    }, this.life, { devicePixels: true });
    watchView(this, (v) => {
      this.#visible = v;
      if (v) frame(this);
    }, this.life);
    onColors(this, this.life);
    document.addEventListener('pointerdown', (e) => this.#onPointerElsewhere(e), { capture: true, passive: true, signal: this.life });
    this.#speak();
  }

  /* ─── Time ─── */

  /** The readings shown. */
  #shownSeries() {
    return this.series.filter((s) => s.data && !this.#hidden(s));
  }

  /** @param {GraphSeries} s */
  #hidden(s) {
    return this.#toggled.get(s.key) ?? !!s.hidden;
  }

  /** The newest time any reading has (now, when none has any). */
  #newest() {
    let t = -Infinity;
    for (const s of this.series) if (s.data?.count) t = Math.max(t, s.data.lastTime);
    return Number.isFinite(t) ? t : Date.now();
  }

  /** The oldest time any reading has. */
  #oldest() {
    let t = Infinity;
    for (const s of this.series) if (s.data?.count) t = Math.min(t, s.data.time(0));
    return t;
  }

  /** What it shows without zooming: `from`–`to`, or the last `span` ms. @returns {Shown} */
  #home() {
    if (Number.isFinite(this.from) && Number.isFinite(this.to) && this.to > this.from) return { from: this.from, to: this.to, live: false };
    const end = Number.isFinite(this.end) ? this.end : this.#newest();
    return { from: end - Math.max(SECOND, this.span || 10 * MINUTE), to: end, live: true };
  }

  /** What it shows now: the group's zoom, or its own. @returns {Shown} */
  #shown() {
    const v = this.#group?.view.peek();
    return v ? { from: v.from, to: v.to, live: false } : this.#home();
  }

  /** How far zooming out and panning may go: what it shows by itself and every value it holds. */
  #bounds() {
    const home = this.#home();
    return { from: Math.min(home.from, this.#oldest()), to: Math.max(home.to, this.#newest()) };
  }

  /** The time between two values of the first reading shown, for the smallest zoom and the keys. */
  #pace() {
    const s = this.#shownSeries()[0];
    return s ? pace(this.#values(s).data) : SECOND;
  }

  /** A reading's values as they show now: the finer ones where they cover the view. @param {GraphSeries} s @param {{ from: number, to: number }} [v] @returns {Values} */
  #values(s, v = this.#shown()) {
    const d = s.detail;
    return d && d.from <= v.from && d.to >= v.to ? d : /** @type {Values} */ (s);
  }

  /** Shows `from`–`to` (in the whole group), within the bounds; all of it follows the time again. @param {number} from @param {number} to */
  #setView(from, to) {
    const g = this.#group;
    if (!g) return;
    const b = this.#bounds();
    const most = b.to - b.from;
    // No closer than ten values (or ten seconds), no further than everything.
    const least = Math.min(most, Number.isFinite(this.least) ? this.least : Math.max(10 * this.#pace(), 10 * SECOND));
    const span = Math.min(most, Math.max(least, to - from));
    if (span >= most - 1) {
      g.view.value = null;
      return;
    }
    let a = from;
    if (a < b.from) a = b.from;
    if (a + span > b.to) a = b.to - span;
    g.view.value = { from: a, to: a + span };
  }

  /** Zooms by `factor` (under 1: in) around the time `at`. @param {number} factor @param {number} [at] */
  #zoom(factor, at) {
    const v = this.#shown();
    const cur = this.#group?.cursor.peek() ?? null;
    const t = at ?? (cur !== null && cur >= v.from && cur <= v.to ? cur : (v.from + v.to) / 2);
    const span = (v.to - v.from) * factor;
    const k = (t - v.from) / (v.to - v.from || 1);
    this.#setView(t - k * span, t - k * span + span);
  }

  /** Moves the view by `dt` ms (later when positive). @param {number} dt */
  #pan(dt) {
    const v = this.#shown();
    this.#setView(v.from + dt, v.to + dt);
  }

  /** The time under a point of the plot (CSS pixels from its left). @param {number} x */
  #timeAt(x) {
    const g = this.#geo;
    if (!g) return null;
    const k = Math.min(1, Math.max(0, (x - g.x0) / (g.w || 1)));
    return g.from + k * (g.to - g.from);
  }

  /** The time of the value of the first reading shown nearest to `t`. @param {number} t */
  #snap(t) {
    const d = this.#lead();
    const k = d ? d.nearest(t) : -1;
    // In an empty stretch it stays where it points.
    return !d || k < 0 || Math.abs(d.time(k) - t) > pace(d) * 1.5 ? t : d.time(k);
  }

  /** The values of the first reading shown that has any: what the cursor steps along. */
  #lead() {
    const s = this.#shownSeries().find((x) => this.#values(x).data.count);
    return s ? this.#values(s).data : null;
  }

  /** Where the pointer puts the cursor: on the nearest values. @param {PointerEvent} e */
  #pointAt(e) {
    const t = this.#timeAt(e.offsetX);
    return t === null ? null : this.#snap(t);
  }

  /** @param {number | null} t @param {string} by */
  #setCursor(t, by) {
    if (!this.#group) return;
    this.#cursorBy = t === null ? '' : by;
    this.#group.cursor.value = t;
  }

  /* ─── Input ─── */

  /** @param {PointerEvent} e */
  #onPointerMove(e) {
    if (this.#fingers.has(e.pointerId)) this.#fingers.set(e.pointerId, e.clientX);
    if (this.#pinch) {
      this.#pinched(this.#pinch);
      return;
    }
    const d = this.#drag;
    if (d) {
      const g = this.#geo;
      if (!g || !g.w) return;
      const dx = e.clientX - d.x;
      if (Math.abs(dx) > 2) d.moved = true;
      if (!d.moved) return;
      const dt = (-dx / g.w) * (d.to - d.from);
      this.#setView(d.from + dt, d.to + dt);
      return;
    }
    if (e.pointerType === 'touch') return;
    this.#setCursor(this.#pointAt(e), 'pointer');
  }

  /** Two fingers: the times that were under them stay under them. @param {{ a: number, b: number }} times */
  #pinched({ a, b }) {
    const g = this.#geo, box = this.#plot?.getBoundingClientRect();
    const [p, q] = [...this.#fingers.values()].sort((x, y) => x - y);
    if (!g?.w || !box || q - p < 12) return;
    const per = (b - a) / (q - p);
    const from = a - (p - box.left - g.x0) * per;
    this.#setView(from, from + g.w * per);
  }

  /** @param {PointerEvent} e */
  #onPointerDown(e) {
    if (e.button !== 0 || !this.#geo) return;
    const v = this.#shown();
    if (e.pointerType === 'touch') {
      this.#fingers.set(e.pointerId, e.clientX);
      const box = this.#plot?.getBoundingClientRect();
      if (this.#fingers.size === 2 && box) {
        const [a, b] = [...this.#fingers.values()].sort((x, y) => x - y).map((x) => this.#timeAt(x - box.left) ?? v.from);
        this.#pinch = { a, b };
        this.#drag = null;
        /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
        return;
      }
    }
    this.#drag = { x: e.clientX, from: v.from, to: v.to, moved: false };
    /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
  }

  /** @param {PointerEvent} e */
  #onPointerUp(e) {
    const d = this.#drag;
    this.#drag = null;
    this.#lift(e);
    // A tap (touch) places the cursor; a drag moved the view.
    if (d && !d.moved && e.pointerType === 'touch') this.#setCursor(this.#pointAt(e), 'touch');
  }

  /** A tap elsewhere takes away the cursor a tap placed. @param {PointerEvent} e */
  #onPointerElsewhere(e) {
    if (this.#cursorBy === 'touch' && !(e.target instanceof Node && this.contains(e.target))) this.#setCursor(null, '');
  }

  /** A finger left, or the browser took it over. @param {PointerEvent} e */
  #lift(e) {
    this.#fingers.delete(e.pointerId);
    this.#pinch = null;
  }

  #onPointerLeave() {
    if (!this.#drag && this.#cursorBy === 'pointer') this.#setCursor(null, '');
  }

  /** Ctrl and the wheel (a pinch) zooms; scrolling sideways pans; the rest scrolls the page. */
  #wheel = {
    passive: false,
    handleEvent: (/** @type {WheelEvent} */ e) => {
      const v = this.#shown();
      if (e.ctrlKey || e.metaKey) {
        e.preventDefault();
        const at = this.#timeAt(e.offsetX) ?? undefined;
        this.#zoom(Math.exp(Math.max(-1, Math.min(1, e.deltaY * (e.deltaMode ? 0.05 : 0.002)))), at);
      } else if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
        e.preventDefault();
        const g = this.#geo;
        const px = e.deltaX * (e.deltaMode ? 16 : 1);
        if (g?.w) this.#pan((px / g.w) * (v.to - v.from));
      }
    },
  };

  /** @param {KeyboardEvent} e */
  #onKey(e) {
    const v = this.#shown();
    const g = this.#group;
    if (!g || e.altKey || e.ctrlKey || e.metaKey) return;
    const cur = g.cursor.peek();
    const ref = this.#lead();
    /** The k of the first and the last value in view. */
    const ends = () => {
      if (!ref) return null;
      const a = Math.min(ref.count - 1, ref.lower(v.from));
      let b = ref.lower(v.to);
      if (b >= ref.count || ref.time(b) > v.to) b--;
      return [a, Math.max(a, b)];
    };
    switch (e.key) {
      case 'ArrowLeft': case 'ArrowRight': case 'ArrowUp': case 'ArrowDown': {
        const r = ends();
        if (!r || !ref) break;
        const dir = e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? -1 : 1;
        if (cur === null || cur < v.from || cur > v.to) {
          this.#setCursor(ref.time(dir < 0 ? r[1] : r[0]), 'key');
          break;
        }
        const k = Math.min(r[1], Math.max(r[0], ref.nearest(cur) + dir * (e.shiftKey ? 10 : 1)));
        this.#setCursor(ref.time(k), 'key');
        break;
      }
      case 'Home': case 'End': {
        const r = ends();
        if (r && ref) this.#setCursor(ref.time(e.key === 'Home' ? r[0] : r[1]), 'key');
        break;
      }
      case '+': case '=': this.#zoom(0.5); break;
      case '-': case '_': this.#zoom(2); break;
      case 'PageUp': case 'PageDown': {
        const dt = ((v.to - v.from) / 2) * (e.key === 'PageUp' ? 1 : -1);
        this.#pan(dt);
        if (cur !== null) this.#setCursor(this.#snap(cur + dt), 'key');
        break;
      }
      case '0': g.view.value = null; break;
      case 'Escape':
        if (cur === null) return;
        this.#setCursor(null, '');
        break;
      default: return;
    }
    e.preventDefault();
  }

  /** @param {CustomEvent<{ key: string, hidden: boolean }>} e */
  #onToggle(e) {
    this.#toggled.set(e.detail.key, e.detail.hidden);
    this.#dirtyBase = this.#dirtyOver = true;
    this.requestUpdate();
    this.dispatchEvent(new CustomEvent('toggle', { detail: e.detail }));
  }

  /* ─── What screen readers get ─── */

  /** The values at the cursor, as words; written when the cursor moves, never on new values. */
  #speak() {
    const plot = this.#plot;
    if (!plot) return;
    const t = this.#group?.cursor.peek() ?? null;
    const v = this.#shown();
    if (t === null) {
      plot.setAttribute('aria-valuenow', '1000');
      plot.setAttribute('aria-valuetext', tr('noCursor'));
      return;
    }
    const parts = this.#gapAt(t) ? [tr('notRecorded')] : this.#shownSeries().map((s) => {
      const val = this.#valueAt(s, t);
      return `${s.label} ${val === null ? tr('noValue') : textOf(s, val)}`;
    });
    const k = Math.round(((t - v.from) / (v.to - v.from || 1)) * 1000);
    plot.setAttribute('aria-valuenow', String(Math.min(1000, Math.max(0, k))));
    plot.setAttribute('aria-valuetext', `${this.#timeText(t)}: ${parts.join(', ')}`);
  }

  /** A reading's value at `t`: its nearest value, if one is that close. @param {GraphSeries} s @param {number} t @param {'data' | 'low' | 'high'} [which] */
  #valueAt(s, t, which = 'data') {
    const d = s.data ? this.#values(s)[which] : null;
    if (!d?.count) return null;
    const k = d.nearest(t);
    if (k < 0 || Math.abs(d.time(k) - t) > pace(d) * 1.5) return null;
    const val = d.at(k);
    return Number.isNaN(val) ? null : val;
  }

  /** A time as the cursor reads it: the clock with seconds, and the date where all of the graph is days, also zoomed in. @param {number} t @param {number} [step]  Without the seconds from a minute on. */
  #timeText(t, step = this.#pace()) {
    const all = this.#home();
    const clock = timeLabel(t, { step: step >= MINUTE ? MINUTE : SECOND });
    return all.to - all.from > 2 * DAY ? `${timeLabel(t, { step: DAY })} ${clock}` : clock;
  }

  /** Whether `t` is where nothing was recorded. @param {number} t */
  #gapAt(t) {
    return this.#gaps.some((g) => t > g.from && t < g.to);
  }

  /* ─── Drawing ─── */

  /** Draws what changed, when it is in view. Called by the clock. */
  draw() {
    if (!this.#visible || !this.#size || !this.#base || !this.#over) return;
    this.#colors = themeColors(this, COLOURS, this.#colors);
    if (this.#colors.version !== this.#drawnColors) {
      this.#drawnColors = this.#colors.version;
      const f = getComputedStyle(this).getPropertyValue('--type-caption').trim();
      this.#font = f || '12px sans-serif';
      this.#dirtyBase = this.#dirtyOver = true;
    }
    if (this.#dirtyBase) {
      this.#dirtyBase = false;
      this.#drawBase();
    }
    if (this.#dirtyOver) {
      this.#dirtyOver = false;
      this.#drawOver();
    }
  }

  /** @param {GraphSeries} s @param {number} i */
  #colourOf(s, i) {
    const n = s.color && s.color >= 1 && s.color <= 8 ? s.color : (i % 8) + 1;
    return n;
  }

  #drawBase() {
    const { w, h, dpr } = /** @type {{ w: number, h: number, dpr: number }} */ (this.#size);
    const ctx = fitCanvas(/** @type {HTMLCanvasElement} */ (this.#base), w, h, dpr);
    ctx.clearRect(0, 0, w, h);
    const c = /** @type {Record<ColourKey, string>} */ (this.#colors?.values);
    const v = this.#shown();
    const span = v.to - v.from || 1;
    const shown = this.loading ? [] : this.#shownSeries();

    // The scales: what the readings on each side reach in view, or min and max.
    this.#stats.clear();
    // One reading on its own shows its lowest and highest as a band; several would hide each other.
    const band = shown.length === 1;
    let llo = Infinity, lhi = -Infinity, rlo = Infinity, rhi = -Infinity, right = false, any = false;
    for (const s of shown) {
      const vals = this.#values(s, v);
      const line = vals.data.stats(v.from, v.to);
      if (!line.n) continue;
      any = true;
      const most = { min: vals.low?.stats(v.from, v.to).min ?? NaN, max: vals.high?.stats(v.from, v.to).max ?? NaN };
      const full = { min: Number.isNaN(most.min) ? line.min : most.min, avg: line.avg, max: Number.isNaN(most.max) ? line.max : most.max };
      this.#stats.set(s.key, full);
      const st = band ? full : line;
      if (s.axis === 'right') {
        right = true;
        rlo = Math.min(rlo, st.min, s.range?.[0] ?? Infinity);
        rhi = Math.max(rhi, st.max, s.range?.[1] ?? -Infinity);
      } else {
        llo = Math.min(llo, st.min);
        lhi = Math.max(lhi, st.max);
      }
    }
    if (Number.isFinite(this.min)) llo = this.min;
    if (Number.isFinite(this.max)) lhi = this.max;
    const rows = Math.max(2, Math.min(8, Math.floor((h - PAD_TOP - PAD_BOTTOM) / 36)));
    const left = niceTicks(Number.isFinite(llo) ? llo : 0, Number.isFinite(lhi) ? lhi : 100, rows);
    const rs = right ? niceTicks(rlo, rhi, rows) : null;
    const leftUnit = shown.find((s) => s.axis !== 'right')?.unit ?? this.series.find((s) => s.axis !== 'right')?.unit ?? '';
    const rightUnit = shown.find((s) => s.axis === 'right')?.unit ?? '';
    const tickText = (/** @type {number} */ t, /** @type {number} */ step, /** @type {string} */ unit) => {
      const digits = Math.max(0, Math.min(3, -Math.floor(Math.log10(step) + 1e-9) + (String(step).includes('25') ? 1 : 0)));
      return `${fmtNumber(t, { digits })}${unit ? ` ${unitText(unit)}` : ''}`;
    };

    ctx.font = this.#font;
    ctx.textBaseline = 'middle';
    const lText = any || Number.isFinite(this.min) || Number.isFinite(this.max) ? left.ticks.map((t) => tickText(t, left.step, leftUnit)) : [];
    const rText = rs ? rs.ticks.map((t) => tickText(t, rs.step, rightUnit)) : [];
    const widest = (/** @type {string[]} */ list) => list.reduce((m, s) => Math.max(m, ctx.measureText(s).width), 0);
    const x0 = lText.length ? Math.ceil(widest(lText) + LABEL_GAP + 2) : PAD_SIDE;
    const x1 = w - (rs ? Math.ceil(widest(rText) + LABEL_GAP + 2) : PAD_SIDE);
    const y0 = PAD_TOP, y1 = h - PAD_BOTTOM;
    const pw = Math.max(1, x1 - x0), ph = Math.max(1, y1 - y0);
    const X = (/** @type {number} */ t) => x0 + ((t - v.from) / span) * pw;
    const Y = (/** @type {number} */ val, /** @type {{ lo: number, hi: number }} */ sc) => y1 - ((val - sc.lo) / (sc.hi - sc.lo || 1)) * ph;
    this.#geo = { x0, y0, w: pw, h: ph, from: v.from, to: v.to, left: { lo: left.lo, hi: left.hi }, right: rs ? { lo: rs.lo, hi: rs.hi } : null };

    // Where nothing was recorded: shaded, and said where it fits.
    this.#gaps = this.empty && !this.loading && shown.length
      ? emptyStretches(shown.map((s) => this.#values(s, v).data), v.from, v.to) : [];
    ctx.fillStyle = c.empty;
    for (const g of this.#gaps) {
      const a = Math.max(x0, X(g.from)), b = Math.min(x1, X(g.to));
      if (b - a >= 3) ctx.fillRect(a, y0, b - a, ph);
    }

    // The grid and the scales.
    ctx.lineWidth = 1;
    ctx.strokeStyle = c.grid;
    ctx.beginPath();
    for (const t of left.ticks) {
      const y = Math.round(Y(t, left)) + 0.5;
      ctx.moveTo(x0, y);
      ctx.lineTo(x1, y);
    }
    ctx.stroke();
    ctx.fillStyle = c.axis;
    ctx.textAlign = 'right';
    if (any || Number.isFinite(this.min) || Number.isFinite(this.max)) left.ticks.forEach((t, k) => ctx.fillText(lText[k], x0 - LABEL_GAP, Y(t, left)));
    if (rs) {
      ctx.textAlign = 'left';
      rs.ticks.forEach((t, k) => ctx.fillText(rText[k], x1 + LABEL_GAP, Y(t, rs)));
    }

    // The time.
    // Counting back from now up to two days, then dates.
    const live = v.live && span <= 2 * DAY;
    const tt = timeTicks(v.from, v.to, Math.max(2, Math.floor(pw / (span > 2 * DAY ? 60 : 90))), { end: live });
    ctx.textBaseline = 'alphabetic';
    for (const t of tt.ticks) {
      const text = markLabel(t, tt.step, live ? v.to : undefined);
      const x = X(t);
      const half = ctx.measureText(text).width / 2;
      ctx.textAlign = x - half < x0 ? 'left' : x + half > x1 ? 'right' : 'center';
      ctx.fillText(text, ctx.textAlign === 'left' ? Math.max(x0, x - half) : ctx.textAlign === 'right' ? Math.min(x1, x + half) : x, h - 5);
    }

    // Events: a dashed line each, and its label where there is room: right of
    // the line, else left of it, in one of two rows; a label that fits nowhere
    // is left out (the timeline and the cursor still tell).
    ctx.save();
    ctx.setLineDash([3, 3]);
    ctx.textBaseline = 'top';
    /** @type {[number, number][][]} */
    const taken = [[], []];
    const free = (/** @type {number} */ row, /** @type {number} */ a, /** @type {number} */ b) => taken[row].every(([p, q]) => b < p - 6 || a > q + 6);
    const events = this.events.filter((ev) => ev.t >= v.from && ev.t <= v.to).sort((a, b) => a.t - b.t);
    for (const ev of events) {
      const x = Math.round(X(ev.t)) + 0.5;
      ctx.strokeStyle = ev.tone === 'bad' ? c.bad : ev.tone === 'warn' ? c.warn : c.axis;
      ctx.beginPath();
      ctx.moveTo(x, y0);
      ctx.lineTo(x, y1);
      ctx.stroke();
      const room = Math.max(x - x0, x1 - x) - 8;
      let text = ev.label;
      while (text.length > 4 && ctx.measureText(text).width > room) text = `${text.slice(0, -2).trimEnd()}…`;
      const tw = ctx.measureText(text).width;
      const spots = [[x + 4, x + 4 + tw], [x - 4 - tw, x - 4]].filter(([a, b]) => a >= x0 && b <= x1);
      let placed = false;
      for (let row = 0; row < 2 && !placed && ph > 60 + row * 40; row++) {
        for (const [a, b] of spots) {
          if (!free(row, a, b)) continue;
          taken[row].push([a, b]);
          ctx.fillStyle = c.label;
          ctx.textAlign = 'left';
          ctx.fillText(text, a, y0 + 2 + row * 15);
          placed = true;
          break;
        }
      }
    }
    ctx.restore();

    // The readings, inside the plot.
    ctx.save();
    ctx.beginPath();
    ctx.rect(x0, y0 - 2, pw, ph + 4);
    ctx.clip();
    const LINE = 1.75;
    ctx.lineWidth = LINE;
    ctx.lineJoin = 'round';
    ctx.lineCap = 'round';
    const buf = buffer(pw);
    this.series.forEach((s, i) => {
      if (!s.data || this.loading || this.#hidden(s)) return;
      const sc = s.axis === 'right' && rs ? rs : left;
      const { data, low, high } = this.#values(s, v);
      const n = decimate(data, v.from, v.to, pw, pace(data) * 3, buf);
      const colour = c[/** @type {ColourKey} */ (`s${this.#colourOf(s, i)}`)];
      const dash = DASHES[s.dash ?? 0] ?? [];
      if (data.lower(v.to) - data.lower(v.from) > pw * 2) {
        // Many more values than columns: a bar per column.
        ctx.fillStyle = colour;
        columnBars(ctx, buf, n, X, (val) => Y(val, sc), LINE, dpr, dash);
        return;
      }
      if (band && low && high) {
        ctx.fillStyle = colour;
        this.#drawBand(ctx, low, high, v, X, (val) => Y(val, sc));
      }
      ctx.beginPath();
      ctx.setLineDash(dash);
      ctx.lineCap = dash.length ? 'butt' : 'round';
      ctx.strokeStyle = colour;
      let run = 0, sx = 0, sy = 0;
      for (let k = 0; k < n; k += 2) {
        const val = buf[k + 1];
        if (Number.isNaN(val)) {
          // A value on its own between two gaps: a dot.
          if (run === 1) ctx.lineTo(sx + 0.01, sy);
          run = 0;
          continue;
        }
        const x = X(buf[k]), y = Y(val, sc);
        if (run) ctx.lineTo(x, y);
        else {
          ctx.moveTo(x, y);
          sx = x;
          sy = y;
        }
        run++;
      }
      if (run === 1) ctx.lineTo(sx + 0.01, sy);
      ctx.stroke();
    });
    ctx.restore();
    this.#nameGaps(ctx, c, v, X);

    // A note when there is nothing to draw (an empty stretch that is named says it already).
    const note = this.loading ? tr('loading') : !any && shown.length ? (this.empty ? '' : tr('noData')) : !this.series.length ? tr('noData') : '';
    if (note !== this.#noteText && this.#note) {
      this.#noteText = note;
      this.#note.textContent = note;
      this.#note.hidden = !note;
    }

    // The words for screen readers, and the legend's minimum, average and maximum, when they read differently.
    const words = this.#inWords(v);
    if (words !== this.#summary) {
      this.#summary = words;
      this.requestUpdate();
    }
    if (this.stats) {
      let key = '';
      for (const [k, st] of this.#stats) key += `${k}:${st.min.toPrecision(4)}/${st.avg.toPrecision(4)}/${st.max.toPrecision(4)};`;
      if (key !== this.#statsKey) {
        this.#statsKey = key;
        this.requestUpdate();
      }
    }
  }

  /** The room between a reading's lowest and highest, light. @param {CanvasRenderingContext2D} ctx @param {Series} low @param {Series} high @param {{ from: number, to: number }} v @param {(t: number) => number} X @param {(v: number) => number} Y */
  #drawBand(ctx, low, high, v, X, Y) {
    const end = Math.min(high.count, high.lower(v.to) + 1);
    ctx.save();
    ctx.globalAlpha = 0.16;
    ctx.beginPath();
    for (let k = Math.max(0, high.lower(v.from) - 1), start = k; k <= end; k++) {
      if (k < end && !Number.isNaN(high.at(k)) && !Number.isNaN(low.at(k))) continue;
      // The run so far: along the highest, and back along the lowest.
      for (let i = start; i < k; i++) ctx.lineTo(X(high.time(i)), Y(high.at(i)));
      for (let i = k - 1; i >= start; i--) ctx.lineTo(X(low.time(i)), Y(low.at(i)));
      ctx.closePath();
      if (k + 1 < end) ctx.moveTo(X(high.time(k + 1)), Y(high.at(k + 1)));
      start = k + 1;
    }
    ctx.fill();
    ctx.restore();
  }

  /** Names the empty stretches that have the room. @param {CanvasRenderingContext2D} ctx @param {Record<ColourKey, string>} c @param {Shown} v @param {(t: number) => number} X */
  #nameGaps(ctx, c, v, X) {
    const g = this.#geo;
    if (!g) return;
    ctx.fillStyle = c.axis;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    for (const gap of this.#gaps) {
      const a = Math.max(g.x0, X(gap.from)), b = Math.min(g.x0 + g.w, X(gap.to));
      const text = [...(this.#began(gap) ? [this.#sinceText(gap.to, v)] : []), tr('notRecorded')].find((x) => ctx.measureText(x).width + 8 <= b - a);
      if (text) ctx.fillText(text, (a + b) / 2, g.y0 + g.h / 2);
    }
  }

  /** Whether recording began in this empty stretch, so nothing older is there. @param {import('../lib/series.js').Stretch} gap */
  #began(gap) {
    return Number.isFinite(this.since) && this.since > gap.from && gap.to < this.#home().to;
  }

  /** @param {number} t @param {Shown} v */
  #sinceText(t, v) {
    return tr('recordedSince', { when: timeLabel(t, { step: v.to - v.from > 2 * DAY ? DAY : MINUTE }) });
  }

  /** What it shows besides the readings' numbers, in words: a zoom's stretch and the empty ones. @param {Shown} v */
  #inWords(v) {
    const parts = [];
    if (this.#group?.view.peek()) parts.push(tr('range', { from: this.#timeText(v.from, MINUTE), to: this.#timeText(v.to, MINUTE) }));
    const first = this.#gaps[0];
    const began = !!first && this.#began(first);
    if (began) parts.push(this.#sinceText(first.to, v));
    const gaps = this.#gaps.length - (began ? 1 : 0);
    if (gaps) parts.push(tr('gaps', { n: gaps }));
    return parts.join(', ');
  }

  #drawOver() {
    const { w, h, dpr } = /** @type {{ w: number, h: number, dpr: number }} */ (this.#size);
    const ctx = fitCanvas(/** @type {HTMLCanvasElement} */ (this.#over), w, h, dpr);
    ctx.clearRect(0, 0, w, h);
    const tip = this.#tip;
    const g = this.#geo;
    const t = this.#group?.cursor.peek() ?? null;
    if (t === null || !g || t < g.from || t > g.to || this.loading) {
      if (tip && !tip.hidden) tip.hidden = true;
      return;
    }
    const c = /** @type {Record<ColourKey, string>} */ (this.#colors?.values);
    const span = g.to - g.from || 1;
    const X = (/** @type {number} */ tt) => g.x0 + ((tt - g.from) / span) * g.w;
    const x = Math.round(X(t)) + 0.5;
    ctx.strokeStyle = c.cursor;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(x, g.y0);
    ctx.lineTo(x, g.y0 + g.h);
    ctx.stroke();
    /** @type {{ color: number, dash: number, label: string, value: string, range: string }[]} */
    const rows = [];
    const empty = this.#gapAt(t);
    const alone = this.#shownSeries().length === 1;
    this.series.forEach((s, i) => {
      if (!s.data || this.#hidden(s) || empty) return;
      const color = this.#colourOf(s, i);
      const val = this.#valueAt(s, t);
      const lo = alone ? this.#valueAt(s, t, 'low') : null, hi = alone ? this.#valueAt(s, t, 'high') : null;
      const range = lo === null || hi === null ? ['', ''] : [lo, hi].map((x) => textOf({ ...s, unit: '' }, x));
      rows.push({ color, dash: s.dash ?? 0, label: s.label, value: val === null ? '–' : textOf(s, val), range: range[0] === range[1] ? '' : range.join('–') });
      if (val === null) return;
      const sc = s.axis === 'right' && g.right ? g.right : g.left;
      const d = this.#values(s).data;
      const px = X(d.time(d.nearest(t)));
      const py = g.y0 + g.h - ((val - sc.lo) / (sc.hi - sc.lo || 1)) * g.h;
      ctx.beginPath();
      ctx.arc(px, py, 3.5, 0, Math.PI * 2);
      ctx.fillStyle = c[/** @type {ColourKey} */ (`s${color}`)];
      ctx.fill();
      ctx.lineWidth = 2;
      ctx.strokeStyle = c.ring;
      ctx.stroke();
    });
    if (!tip) return;
    render(html`<p class="kit-graph-tip-time">${this.#timeText(t)}</p>${empty ? html`<p class="kit-graph-tip-none">${tr('notRecorded')}</p>` : nothing}${
      rows.map((r) => html`<p class="kit-graph-tip-row">${swatch(r.color, r.dash)}<span>${r.label}</span><b>${r.value}</b>${r.range ? html`<small>${r.range}</small>` : nothing}</p>`)}`, tip);
    // Beside the cursor, on the side with room, but never past the graph's edges (a phone's page
    // would get wider); its own width (100 %) needs no measuring. A tip that says much would hide a
    // narrow graph (graph.css has its most width): it goes under the plot.
    const below = rows.length > 1 && Math.max(x, w - x) < Math.min(280, w * 0.8);
    tip.toggleAttribute('data-below', below);
    tip.style.translate = `${below ? `clamp(-8px, ${x}px - 50%, ${Math.round(w) + 8}px - 100%)` : x > g.x0 + g.w / 2 ? `max(-8px, ${x - 10}px - 100%)` : `min(${x + 10}px, ${Math.round(w) + 8}px - 100%)`} 0`;
    if (tip.hidden) tip.hidden = false;
  }

  render() {
    const items = this.series.map((s, i) => ({
      key: s.key, label: s.label, color: this.#colourOf(s, i), dash: s.dash, hidden: this.#hidden(s), removable: s.removable,
      unit: s.unit, digits: s.digits ?? null, kind: s.kind, stats: this.#stats.get(s.key) ?? null,
    }));
    const name = this.label || this.series.map((s) => s.label).join(', ') || tr('label');
    // The slider's value is written when the cursor moves (#speak), not here.
    return html`<div class="kit-graph-plot" tabindex="0" role="slider" aria-label=${name} aria-describedby=${`${this.#id}-shows ${this.legend === 'table' ? `${this.#id}-legend ` : ''}${this.#id}-keys`}
        aria-valuemin="0" aria-valuemax="1000" aria-valuenow="1000" aria-valuetext=${tr('noCursor')}
        @pointermove=${(/** @type {PointerEvent} */ e) => this.#onPointerMove(e)} @pointerdown=${(/** @type {PointerEvent} */ e) => this.#onPointerDown(e)}
        @pointerup=${(/** @type {PointerEvent} */ e) => this.#onPointerUp(e)} @pointercancel=${(/** @type {PointerEvent} */ e) => { this.#drag = null; this.#lift(e); }}
        @pointerleave=${() => this.#onPointerLeave()} @wheel=${this.#wheel} @dblclick=${() => { if (this.#group) this.#group.view.value = null; }}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.#onKey(e)}>
        <canvas class="kit-graph-base" aria-hidden="true"></canvas>
        <canvas class="kit-graph-over" aria-hidden="true"></canvas>
        <div class="kit-graph-tip" aria-hidden="true" hidden></div>
        <p class="kit-graph-note" hidden></p>
      </div>
      <span class="vh" id=${`${this.#id}-shows`}>${this.#summary}</span>
      <span class="vh" id=${`${this.#id}-keys`}>${tr('keys')}</span>
      <button type="button" class="kit-graph-reset" hidden @click=${() => { if (this.#group) this.#group.view.value = null; }}>${tr('reset')}</button>
      ${this.legend === 'none' ? nothing : html`<cd-legend class="kit-graph-legend" id=${`${this.#id}-legend`} toggles ?stats=${this.stats} ?table=${this.legend === 'table'} .items=${items}
        label=${name} @toggle=${(/** @type {CustomEvent<{ key: string, hidden: boolean }>} */ e) => this.#onToggle(e)}
        @remove=${(/** @type {CustomEvent<{ key: string }>} */ e) => this.dispatchEvent(new CustomEvent('remove', { detail: e.detail }))}></cd-legend>`}`;
  }
}
customElements.define('cd-graph', CdGraph);
