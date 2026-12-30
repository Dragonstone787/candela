// @ts-check
// <cd-sparkline>: a reading's recent values as one line, at any size.

import { CdElement } from '../base/element.js';
import { html, nothing, svg } from '../base/lit.js';
import { decimate, pace } from '../lib/series.js';
import { cancelFrame, frame, watchView } from './clock.js';

/** The height of the line's box; it stretches to the element's size. */
const H = 24;
/** At most this many columns of points, however many values there are. */
const COLUMNS = 64;

/**
 * Recent values: a Trend (one value per poll) or a Series (with times).
 * @typedef {{ count: number, size: number, version: number, at(k: number): number }} TrendLike
 * @typedef {import('../lib/series.js').Series} Series
 */

/** @type {Float64Array} */
const POINTS = new Float64Array(8 * (COLUMNS + 2));

/**
 * The line (and the area under it) of `data` in a 100 × 24 box, the newest
 * value at the right edge. A Series is placed by its times over `span` ms (all
 * it holds by default) and breaks where it has gaps; a Trend by its order.
 * `lo` and `hi` fix the scale; else it fits the values.
 * @param {TrendLike | Series} data @param {{ span?: number, lo?: number, hi?: number }} [opts]
 */
export function sparkPaths(data, { span = 0, lo = NaN, hi = NaN } = {}) {
  const pts = [];
  if ('time' in data && typeof data.time === 'function') {
    const s = /** @type {Series} */ (data);
    if (s.count < 2) return { line: '', area: '' };
    const to = s.lastTime;
    const from = span > 0 ? to - span : s.time(0);
    const width = Math.max(1, to - from);
    const n = decimate(s, from, to, COLUMNS, pace(s) * 3, POINTS);
    for (let k = 0; k < n; k += 2) pts.push(Math.max(0, ((POINTS[k] - from) / width) * 100), POINTS[k + 1]);
  } else {
    if (data.count < 2) return { line: '', area: '' };
    const x0 = 100 - ((data.count - 1) / (data.size - 1)) * 100;
    for (let k = 0; k < data.count; k++) pts.push(x0 + (k / (data.size - 1)) * 100, data.at(k));
  }
  let a = lo, b = hi;
  if (!Number.isFinite(a) || !Number.isFinite(b)) {
    let mn = Infinity, mx = -Infinity;
    for (let k = 1; k < pts.length; k += 2) {
      const v = pts[k];
      if (v < mn) mn = v;
      if (v > mx) mx = v;
    }
    if (!Number.isFinite(a)) a = mn;
    if (!Number.isFinite(b)) b = mx;
  }
  const flat = !(b > a);
  const y = (/** @type {number} */ v) => (flat ? H / 2 : H - 2 - ((Math.min(b, Math.max(a, v)) - a) / (b - a)) * (H - 4)).toFixed(1);
  let line = '', area = '', run = '', first = '', last = '';
  const close = () => {
    if (run) area += `M${first} ${H}${run}L${last} ${H}Z`;
    run = '';
  };
  for (let k = 0; k < pts.length; k += 2) {
    const v = pts[k + 1];
    if (Number.isNaN(v)) { close(); continue; }
    const x = pts[k].toFixed(1);
    const yy = y(v);
    line += `${run ? 'L' : 'M'}${x} ${yy}`;
    if (!run) first = x;
    run += `L${x} ${yy}`;
    last = x;
  }
  close();
  return { line, area };
}

/**
 * A small line of a reading's recent values, stretched to the element's size.
 * `data` is a Trend (from value-table.js) or a Series (lib/series.js); a Series
 * draws itself again when it takes a value, a Trend when the element updates.
 * `span` (ms) is how much of a Series it shows, `min` and `max` fix the scale,
 * `area` fills under the line. `kind` gives it its kind's hue, `tone` ("warn",
 * "bad") the colour of trouble. Without a `label` it is hidden from screen
 * readers (the numbers beside it say what it shows); with one it is an image.
 *
 * It draws on the kit's clock, and only while it is in view.
 */
export class CdSparkline extends CdElement {
  static properties = {
    data: { attribute: false },
    span: { type: Number },
    min: { type: Number },
    max: { type: Number },
    area: { type: Boolean, reflect: true },
    kind: { reflect: true },
    tone: { reflect: true },
    label: {},
  };

  /** Whether it is near the view. */
  #visible = false;
  /** The data version (and settings) it last drew. */
  #drawn = '';
  /** @type {(() => void) | null} */
  #unwatch = null;
  /** @type {SVGPathElement | null} */
  #line = null;
  /** @type {SVGPathElement | null} */
  #fill = null;

  constructor() {
    super();
    /** @type {TrendLike | Series | null} */
    this.data = null;
    this.span = 0;
    this.min = NaN;
    this.max = NaN;
    this.area = false;
    this.kind = '';
    this.tone = '';
    this.label = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'sparkline';
    watchView(this, (v) => {
      this.#visible = v;
      if (v) frame(this);
    }, this.life);
    this.#follow();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#unwatch?.();
    this.#unwatch = null;
    cancelFrame(this);
  }

  /** Listens to a Series, which says when it takes a value. */
  #follow() {
    this.#unwatch?.();
    this.#unwatch = null;
    const d = this.data;
    if (d && 'watch' in d && typeof d.watch === 'function' && this.isConnected) this.#unwatch = d.watch(() => frame(this));
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (changed.has('label')) {
      if (this.label) {
        this.setAttribute('role', 'img');
        this.setAttribute('aria-label', this.label);
      } else {
        this.removeAttribute('role');
        this.removeAttribute('aria-label');
      }
    }
    if (changed.has('data')) this.#follow();
  }

  updated() {
    frame(this);
  }

  /** Draws again if its data took values (a Trend says nothing when it does). */
  refresh() {
    frame(this);
  }

  render() {
    return html`<svg viewBox=${`0 0 100 ${H}`} preserveAspectRatio="none" aria-hidden="true">${this.area
      ? svg`<path class="kit-spark-area"></path>` : nothing}<path class="kit-spark-line"></path></svg>`;
  }

  /** Draws the line, when it is in view and something changed. */
  draw() {
    if (!this.#visible || !this.hasUpdated) return;
    const d = this.data;
    const key = d ? `${d.version}/${d.count}/${this.span}/${this.min}/${this.max}/${this.area}` : '';
    if (key === this.#drawn) return;
    this.#drawn = key;
    this.#line ||= this.querySelector('.kit-spark-line');
    this.#fill = this.area ? this.querySelector('.kit-spark-area') : null;
    const p = d ? sparkPaths(d, { span: this.span, lo: this.min, hi: this.max }) : { line: '', area: '' };
    this.#line?.setAttribute('d', p.line);
    this.#fill?.setAttribute('d', p.area);
  }
}
customElements.define('cd-sparkline', CdSparkline);
