// @ts-check
// <cd-run-charts>: what a graphics card did over the time of a test, a search or
// a benchmark: its power with the card's limit as a line, and small charts for
// the core clock, the temperature and the highest current on a pin of its power
// plug with what the pin is rated for. What was on the card stands over the
// power as a band of its colours (as <cd-clock-chart> has them).
//
//   <cd-run-charts .points=${s.points} .groups=${s.groups} .powerLimit=${s.power_limit_w} .pinRating=${s.pin_rating_a}></cd-run-charts>
//
// API
// - `points`, `groups`: a run's readings (`GET /api/gpu-test/samples`,
//   lib/clock-chart.js). A reading the card doesn't have has no chart.
// - `powerLimit` (W) and `pinRating` (A): the lines; null for none.
// - `names`: the steps' names by their kind, for the line under the charts.
//
// The pointer reads every chart at one time; the arrow keys do too. Without them
// the numbers are the newest. For screen readers it is one control with the
// numbers in words.

import { CdElement } from '../base/element.js';
import { html, nothing, svg } from '../base/lit.js';
import { BUSY_PCT, elapsedTicks, lookOf } from '../lib/clock-chart.js';
import { gpuSaid, secondsText } from '../lib/gpu-words.js';
import { formatNumber, messages } from '../lib/i18n.js';
import { decimate, niceTicks, Series } from '../lib/series.js';
import { watchSize } from './clock.js';

/** Its words, in one place for translating. */
const t = messages('shell.kit.run-charts', {
  label: 'The run over time',
  power: 'Power',
  clock: 'Core clock',
  temperature: 'GPU temperature',
  pin: 'Highest pin',
  // {value}: "600 W", "9.5 A".
  limit: 'limit {value}',
  rated: 'rated {value}',
  hotspot: 'hot spot {c} °C',
  vram: 'VRAM {c} °C',
  empty: 'No readings yet',
});

/** @typedef {import('../lib/clock-chart.js').Point} Point */
/** A chart: its reading, how it is written, and the line it is held against. @typedef {{ key: string, field: 'power_w' | 'clock_mhz' | 'temp_c' | 'pin_a', kind: string, unit: string, digits: number, name: () => string }} Chart */

/** @type {Chart[]} */
const CHARTS = [
  { key: 'power', field: 'power_w', kind: 'power', unit: 'W', digits: 0, name: () => t('power') },
  { key: 'clock', field: 'clock_mhz', kind: 'clock', unit: 'MHz', digits: 0, name: () => t('clock') },
  { key: 'temp', field: 'temp_c', kind: 'temperature', unit: '°C', digits: 0, name: () => t('temperature') },
  { key: 'pin', field: 'pin_a', kind: '', unit: 'A', digits: 1, name: () => t('pin') },
];

/** The space around a plot: under the power as wide at the left as <cd-clock-chart>'s, so the two line up. */
const WIDE = { left: 46, right: 18, top: 22, bottom: 20 };
const SMALL = { left: 42, right: 6, top: 8, bottom: 8 };
/** The band of what was on the card: its height, over the power. */
const BAND = 4;
/** More parts than these are marked over the power only. */
const MOST_CUTS = 8;

/** @param {unknown} v @returns {v is number} */
const num = (v) => typeof v === 'number' && Number.isFinite(v);

/** One buffer for every line: they are made one after the other. */
let buffer = new Float64Array(8 * 1026);

/**
 * The stretches of `points` by group: from its first point to the next group's.
 * A point without a group (other values are being written) is still the last one's.
 * @param {Point[]} points
 * @returns {{ group: number, from: number, to: number }[]}  Times in ms.
 */
export function stretchesOf(points) {
  /** @type {{ group: number, from: number, to: number }[]} */
  const out = [];
  for (const p of points) {
    const last = out[out.length - 1];
    const g = p.group ?? last?.group ?? 0;
    if (last && last.group === g) { last.to = p.at; continue; }
    if (last) last.to = p.at;
    out.push({ group: g, from: p.at, to: p.at });
  }
  return out;
}

/**
 * A chart's scale. Power and a pin's current start at 0 and reach over their
 * line, so the room left to it shows; a clock and a temperature fit their values
 * under load, as an idle moment between two values would flatten the rest.
 * @param {string} key @param {Point[]} points @param {'power_w' | 'clock_mhz' | 'temp_c' | 'pin_a'} field @param {number | null} line
 */
export function scaleOf(key, points, field, line) {
  const all = points.filter((p) => num(p[field]));
  const busy = all.filter((p) => num(p.load_pct) && p.load_pct >= BUSY_PCT);
  const values = (key === 'clock' && busy.length ? busy : all).map((p) => /** @type {number} */ (p[field]));
  let lo = Infinity, hi = -Infinity;
  for (const v of values) { if (v < lo) lo = v; if (v > hi) hi = v; }
  if (!values.length) return { lo: 0, hi: 1, ticks: [] };
  if (key === 'power' || key === 'pin') {
    const top = Math.max(hi, line ?? 0) * 1.1;
    return { lo: 0, hi: top, ticks: niceTicks(0, top, key === 'power' ? 3 : 2).ticks.filter((x) => x <= top) };
  }
  const least = key === 'clock' ? 100 : 10;
  const pad = Math.max(0, (least - (hi - lo)) / 2);
  const n = niceTicks(lo - pad, hi + pad, 3);
  // A number for every line where there is room, else for every other.
  return { lo: n.lo, hi: n.hi, ticks: n.ticks.filter((_, i) => n.ticks.length <= 4 || i % 2 === 0) };
}

export class CdRunCharts extends CdElement {
  static properties = {
    points: { attribute: false },
    groups: { attribute: false },
    powerLimit: { attribute: false },
    pinRating: { attribute: false },
    names: { attribute: false },
    label: {},
    wide: { state: true },
    narrow: { state: true },
    at: { state: true },
  };

  constructor() {
    super();
    /** @type {Point[]} */
    this.points = [];
    /** @type {import('../lib/clock-chart.js').PointGroup[]} */
    this.groups = [];
    /** @type {number | null} */
    this.powerLimit = null;
    /** @type {number | null} */
    this.pinRating = null;
    /** @type {Record<string, string>} */
    this.names = {};
    this.label = t('label');
    /** The width of the power's plot, and of a small one (px). */
    this.wide = 0;
    this.narrow = 0;
    /** The time being read (ms), or 0 for the newest. */
    this.at = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'run-charts';
  }

  /** @type {Element | null} */
  #big = null;
  /** @type {Element | null} */
  #little = null;

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    super.updated?.(changed);
    // The plots come with the readings they show.
    const big = this.querySelector('.kit-rc-plot[data-k="power"]');
    if (big && big !== this.#big) { this.#big = big; watchSize(big, (e) => { this.wide = Math.round(e.contentRect.width); }, this.life); }
    const little = this.querySelector('.kit-rc-small .kit-rc-plot');
    if (little && little !== this.#little) { this.#little = little; watchSize(little, (e) => { this.narrow = Math.round(e.contentRect.width); }, this.life); }
  }

  /** The point being read, or the newest. */
  get #point() {
    const p = this.points;
    if (!this.at) return p[p.length - 1];
    let lo = 0, hi = p.length - 1;
    while (lo < hi) { const m = (lo + hi) >> 1; if (p[m].at < this.at) lo = m + 1; else hi = m; }
    return lo > 0 && this.at - p[lo - 1].at < p[lo].at - this.at ? p[lo - 1] : p[lo];
  }

  /** A value with its unit. @param {Chart} c @param {number} v */
  #text(c, v) {
    return `${formatNumber(v, { minimumFractionDigits: c.digits, maximumFractionDigits: c.digits })} ${c.unit}`;
  }

  /** The line a chart is held against. @param {string} key */
  #line(key) {
    const v = key === 'power' ? this.powerLimit : key === 'pin' ? this.pinRating : null;
    return num(v) && v > 0 ? v : null;
  }

  /** @param {number} id */
  #group(id) {
    return this.groups.find((g) => g.id === id) ?? null;
  }

  render() {
    const pts = Array.isArray(this.points) ? this.points : [];
    if (pts.length < 2) return html`<div class="kit-rc-none">${t('empty')}</div>`;
    const charts = CHARTS.filter((c) => pts.some((p) => num(p[c.field])));
    const p = this.#point;
    const sec = (p.at - pts[0].at) / 1000;
    const g = this.#group(p.group ?? 0);
    const step = p.step ? this.names?.[p.step] ?? '' : '';
    const where = [secondsText(sec), g?.text ? gpuSaid(g.text) : '', step ? gpuSaid(step) : '',
      num(p.hotspot_c) ? t('hotspot', { c: Math.round(p.hotspot_c) }) : '', num(p.vram_c) ? t('vram', { c: Math.round(p.vram_c) }) : ''].filter(Boolean).join(' · ');
    const words = [...charts.filter((c) => num(p[c.field])).map((c) => `${c.name()} ${this.#text(c, /** @type {number} */ (p[c.field]))}`), where].join(', ');
    const [power, ...rest] = charts[0]?.key === 'power' ? charts : [null, ...charts];
    return html`<div class="kit-rc" role="slider" tabindex="0" aria-label=${this.label} aria-valuemin="0" aria-valuemax=${pts.length - 1} aria-valuenow=${pts.indexOf(p)} aria-valuetext=${words}
      @pointermove=${this.#move} @pointerdown=${this.#move} @pointerleave=${this.#leave} @blur=${this.#leave} @keydown=${this.#press}>
      ${power ? this.#panel(power, p, this.wide, WIDE) : nothing}
      ${rest.length ? html`<div class="kit-rc-small" data-n=${rest.length}>${rest.map((c) => this.#panel(c, p, this.narrow, SMALL))}</div>` : nothing}
      <p class="kit-rc-where">${where}</p>
    </div>`;
  }

  /** One chart: its name, the number read, and its line. @param {Chart} c @param {Point} p @param {number} w @param {typeof WIDE} pad */
  #panel(c, p, w, pad) {
    const v = p[c.field];
    const line = this.#line(c.key);
    const over = num(v) && line !== null && c.key === 'pin' && v > line;
    return html`<div class="kit-rc-panel" data-k=${c.key}>
      <p class="kit-rc-head"><span>${c.name()}</span> <b data-tone=${over ? 'warn' : nothing}>${num(v) ? this.#text(c, v) : '–'}</b>${line === null ? nothing
        : html` <small>${t(c.key === 'power' ? 'limit' : 'rated', { value: `${formatNumber(line)} ${c.unit}` })}</small>`}</p>
      <div class="kit-rc-plot" data-k=${c.key} data-wide=${pad === WIDE ? '' : nothing}>${w > 60 ? this.#draw(c, w, pad === WIDE ? 132 : 72, pad, line) : nothing}</div>
    </div>`;
  }

  /** @param {Chart} c @param {number} w @param {number} h @param {typeof WIDE} pad @param {number | null} line */
  #draw(c, w, h, pad, line) {
    const pts = this.points;
    const from = pts[0].at;
    const span = Math.max(60_000, pts[pts.length - 1].at - from);
    const pw = w - pad.left - pad.right;
    const ph = h - pad.top - pad.bottom;
    const X = (/** @type {number} */ at) => pad.left + ((at - from) / span) * pw;
    const scale = scaleOf(c.key, pts, c.field, line);
    const Y = (/** @type {number} */ v) => pad.top + ph - ((Math.min(scale.hi, Math.max(scale.lo, v)) - scale.lo) / (scale.hi - scale.lo)) * ph;
    const columns = Math.max(1, Math.floor(pw / 2));
    if (buffer.length < 8 * (columns + 2)) buffer = new Float64Array(8 * (columns + 2));
    const n = decimate(Series.from(pts.map((x) => x.at), pts.map((x) => (num(x[c.field]) ? /** @type {number} */ (x[c.field]) : NaN))), from, from + span, columns, 6000, buffer);
    let d = '';
    for (let k = 0, pen = false; k < n; k += 2) {
      if (Number.isNaN(buffer[k + 1])) { pen = false; continue; }
      d += `${pen ? 'L' : 'M'}${X(buffer[k]).toFixed(1)} ${Y(buffer[k + 1]).toFixed(1)}`;
      pen = true;
    }
    const wide = pad === WIDE;
    const parts = stretchesOf(pts);
    const p = this.at ? this.#point : null;
    const v = p?.[c.field];
    return svg`<svg class="kit-rc-svg" data-kind=${c.kind || 'pin'} width=${w} height=${h} viewBox=${`0 0 ${w} ${h}`} aria-hidden="true">
      <g class="kit-rc-grid">${scale.ticks.map((x) => svg`<line x1=${pad.left} x2=${w - pad.right} y1=${Y(x)} y2=${Y(x)}></line><text x=${pad.left - 8} y=${Y(x) + 4} data-anchor="end">${formatNumber(x)}</text>`)}
        ${wide ? elapsedTicks(span / 1000, Math.max(3, Math.round(pw / 90))).map((s) => svg`<text x=${X(from + s * 1000)} y=${h - 4}>${secondsText(s)}</text>`) : nothing}</g>
      ${parts.length > 1 ? parts.map((s, i) => {
        const g = this.#group(s.group);
        const look = lookOf(g?.kind ?? 'try', g?.state ?? 'now');
        const [x0, x1] = [X(s.from), X(s.to)];
        // Its whole name where it fits, else the value searched for.
        const fits = (/** @type {string} */ x) => x.length * 7 < x1 - x0 - 4;
        const all = wide && g?.text ? gpuSaid(g.text) : '';
        const text = [all, all.split(' · ')[0]].find(fits) ?? '';
        return svg`${i && (wide || parts.length <= MOST_CUTS) ? svg`<line class="kit-rc-cut" x1=${x0} x2=${x0} y1=${pad.top - (wide ? 6 : 0)} y2=${h - pad.bottom}></line>` : nothing}
          ${wide ? svg`<rect class="kit-rc-band" data-look=${look} x=${x0 + (i ? 1.5 : 0)} y=${pad.top - 8} width=${Math.max(1, x1 - x0 - (i ? 3 : 1.5))} height=${BAND} rx="1.5"></rect>
            ${text ? svg`<text class="kit-rc-text" x=${x0 + (i ? 2 : 0)} y=${pad.top - 12}>${text}</text>` : nothing}` : nothing}`;
      }) : nothing}
      ${line !== null ? svg`<line class="kit-rc-limit" x1=${pad.left} x2=${w - pad.right} y1=${Y(line)} y2=${Y(line)}></line>` : nothing}
      <path class="kit-rc-line" d=${d}></path>
      ${p ? svg`<line class="kit-rc-cursor" x1=${X(p.at)} x2=${X(p.at)} y1=${pad.top} y2=${h - pad.bottom}></line>${num(v) ? svg`<circle class="kit-rc-dot" cx=${X(p.at)} cy=${Y(v)} r="4"></circle>` : nothing}` : nothing}
    </svg>`;
  }

  /** The time under the pointer, in whichever chart it is. */
  #move = (/** @type {PointerEvent} */ e) => {
    const plot = /** @type {Element | null} */ (/** @type {Element} */ (e.target).closest('.kit-rc-plot'));
    const pts = this.points;
    if (!plot || pts.length < 2) { this.at = 0; return; }
    const pad = plot.hasAttribute('data-wide') ? WIDE : SMALL;
    const box = plot.getBoundingClientRect();
    const share = (e.clientX - box.left - pad.left) / Math.max(1, box.width - pad.left - pad.right);
    const at = pts[0].at + share * Math.max(60_000, pts[pts.length - 1].at - pts[0].at);
    this.at = share < -0.02 || at > pts[pts.length - 1].at + 5000 ? 0 : Math.max(pts[0].at, Math.min(at, pts[pts.length - 1].at));
  };

  #leave = () => { this.at = 0; };

  #press = (/** @type {KeyboardEvent} */ e) => {
    const pts = this.points;
    if (pts.length < 2 || e.ctrlKey || e.metaKey || e.altKey) return;
    const i = pts.indexOf(this.#point);
    const page = Math.max(10, Math.round(pts.length / 20));
    /** @type {Record<string, number>} */
    const go = { ArrowLeft: i - 1, ArrowRight: i + 1, ArrowDown: i - 1, ArrowUp: i + 1, PageDown: i - page, PageUp: i + page, Home: 0, End: pts.length - 1 };
    if (e.key === 'Escape' && this.at) { e.preventDefault(); this.at = 0; return; }
    if (!(e.key in go)) return;
    e.preventDefault();
    this.at = pts[Math.min(pts.length - 1, Math.max(0, go[e.key]))].at;
  };
}
customElements.define('cd-run-charts', CdRunCharts);
