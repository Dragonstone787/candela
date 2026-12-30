// @ts-check
// <cd-clock-chart>: where a graphics card worked under load, clock up and
// voltage across on true, even axes, as a curve editor has them: what was on the
// card at stock in grey, the value on it now in the accent, values that held as
// rings and those that didn't as crosses. An undervolt shows at a glance: the
// same clock further left. The automatic tuning, the stability test, its saved
// runs and the crash records show their runs with it.
//
//   <cd-clock-chart label="Voltage and clock" run=${s.run} .points=${s.points} .groups=${s.groups}></cd-clock-chart>
//   <cd-clock-chart label="Voltage and clock" .cells=${run.coverage}></cd-clock-chart>
//
// API
// - `points` and `groups`: a run's readings and what was on the card
//   (`GET /api/gpu-test/samples`). `cells`: a run's coverage, for a saved run or a
//   service without readings; with both, the cells say where wrong results came.
// - `run`: the run's id. While it stays the same the axes only grow.
// - `mark` ({ clock_mhz, volt_mv }) points at one place (where a card crashed).
// - `notes`: more about a group in the list, by its id (why a value didn't hold).
// - After more than MANY values the older ones are only their curves; pointing at
//   one in the list shows its marks.
// - Each mark is as large as the time spent there, under load only
//   (lib/clock-chart.js). Without voltage readings it is the clock over time, or
//   for a saved run the time at each clock.
//
// For screen readers it is one control whose name is a sentence of what it shows;
// the arrow keys read each place, as the pointer does.

import { CdElement } from '../base/element.js';
import { html, nothing, svg } from '../base/lit.js';
import { CELL_MHZ, CELL_MV, chartOf, clockAxis, elapsedTicks, fitOf, voltAxis } from '../lib/clock-chart.js';
import { gpuSaid, mhzText, mvText, secondsText } from '../lib/gpu-words.js';
import { formatList, formatNumber, messages } from '../lib/i18n.js';
import { watchSize } from './clock.js';
import './button.js';

/** Its words, in one place for translating. */
const t = messages('shell.kit.clock-chart', {
  label: 'Voltage and clock',
  empty: 'Nothing under load yet',
  volts: 'Voltage (mV)',
  clock: 'Clock (MHz)',
  minutes: 'Time (min)',
  underLoad: 'Time under load',
  'look.stock': 'Stock',
  'look.now': 'Now',
  'look.held': 'Held',
  'look.failed': 'Didn’t hold',
  'look.result': 'Result',
  'look.stopped': 'Stopped',
  'look.wrong': 'Wrong result',
  // {clock}: "2,745 MHz"; {volt}: "955 mV".
  at: '{clock} at {volt}',
  time: '{time} under load',
  hottest: 'up to {c} °C',
  // How much less (or more) voltage a value needed than stock at the same clock, short and in full.
  // In words: "+15 mV" beside "+30 MHz" would read as a voltage that was set.
  less: '{mv} mV less',
  more: '{mv} mV more',
  same: 'same voltage',
  lessTitle: '{mv} mV less than stock at the same clock',
  moreTitle: '{mv} mV more than stock at the same clock',
  wrong: { one: '{count} wrong result', other: '{count} wrong results' },
  crashed: 'Crashed here',
  larger: 'Larger: longer there',
  mostly: '{name} mostly {place}',
  sameClock: '{name} mostly {place}, {saves}',
  values: 'What was on the card',
  // Values tried before the ones in the list.
  earlier: { one: '{count} earlier value', other: '{count} earlier values' },
});

/** A number stays with its unit where a name takes two lines. @param {string} text */
const tight = (text) => text.replace(/(\d) (?=\p{L}|%|°)/gu, '$1\u00a0');

/** @typedef {import('../lib/clock-chart.js').ChartGroup} ChartGroup */
/** @typedef {import('../lib/clock-chart.js').Axis} Axis */
/** One place the pointer or the arrow keys can read. @typedef {{ x: number, y: number, group: number, head: string, lines: string[] }} Spot */

/** The space around the plot: the clocks at its left, the voltages under it, the axes' names. */
const PAD = { left: 46, right: 18, top: 24, bottom: 38 };
/** The smallest and the largest mark's radius. */
const R0 = 2.5;
const R1 = 8;
/** How far from a place the pointer still reads it. */
const REACH = 28;
/** From this many values tried on, only the latest few keep their marks. */
const MANY = 5;
const LATEST = 2;
/** The list shows this many of the newest, the others on a button. */
const LISTED = 5;
/** The order the groups are drawn in: what matters most on top. */
const LAYER = { stock: 0, stopped: 1, held: 2, failed: 3, result: 4, now: 5 };

export class CdClockChart extends CdElement {
  static properties = {
    points: { attribute: false },
    groups: { attribute: false },
    cells: { attribute: false },
    mark: { attribute: false },
    notes: { attribute: false },
    label: {},
    run: {},
    small: { type: Boolean, reflect: true },
    width: { state: true },
    height: { state: true },
    at: { state: true },
    only: { state: true },
    whole: { state: true },
  };

  constructor() {
    super();
    /** @type {import('../lib/clock-chart.js').Point[]} */
    this.points = [];
    /** @type {import('../lib/clock-chart.js').PointGroup[]} */
    this.groups = [];
    /** @type {import('../lib/clock-chart.js').CoverageCell[]} */
    this.cells = [];
    /** @type {{ clock_mhz?: number | null, volt_mv?: number | null } | null} */
    this.mark = null;
    /** @type {Record<number, string>} */
    this.notes = {};
    this.label = t('label');
    this.run = '';
    this.small = false;
    this.width = 0;
    this.height = 0;
    /** The place being read, by its number; -1 for none. */
    this.at = -1;
    /** The group pointed at in the list, or null. @type {number | null} */
    this.only = null;
    /** The list shows every value. */
    this.whole = false;
  }

  /** @type {Spot[]} */
  #spots = [];
  /** What the axes show of this run. @type {{ run: string, mode: string, fit: import('../lib/clock-chart.js').Fit } | null} */
  #shown = null;

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'clock-chart';
  }

  /** The chart, made again only when what it shows changed. */
  #chart = chartOf({});

  /** @param {Map<string, unknown>} changed */
  willUpdate(changed) {
    super.willUpdate?.(changed);
    if (['points', 'groups', 'cells', 'mark'].some((k) => changed.has(k))) this.#chart = chartOf({ points: this.points, groups: this.groups, cells: this.cells, mark: this.mark });
  }

  firstUpdated() {
    const plot = this.querySelector('.kit-cc-plot');
    if (plot) watchSize(plot, (e) => { this.width = Math.round(e.contentRect.width); this.height = Math.round(e.contentRect.height); }, this.life);
  }

  /** What the axes must show, no less than before while the run is the same. */
  #fit() {
    const chart = this.#chart;
    const was = this.#shown && this.run && this.#shown.run === this.run && this.#shown.mode === chart.mode ? this.#shown.fit : null;
    const fit = fitOf(chart, was);
    this.#shown = { run: this.run, mode: chart.mode, fit };
    return fit;
  }

  /** A group's name: what the service calls it, else how it went. @param {ChartGroup} g */
  #name(g) {
    return g.text ? tight(gpuSaid(g.text)) : t(/** @type {const} */ (`look.${g.look}`));
  }

  /** A place in words; of a coverage cell from its one edge to the other. @param {number | null} mv @param {number} mhz @param {boolean} [cell] */
  #place(mv, mhz, cell = false) {
    const clock = cell ? `${formatNumber(mhz - CELL_MHZ / 2)}–${mhzText(mhz + CELL_MHZ / 2)}` : mhzText(mhz);
    if (mv === null) return clock;
    return t('at', { clock, volt: cell ? `${formatNumber(mv - CELL_MV / 2)}–${mvText(mv + CELL_MV / 2)}` : mvText(mv) });
  }

  /** How much voltage a group saves, short and in full; null when that isn't known. @param {ChartGroup} g */
  #saves(g) {
    if (g.saves === null) return null;
    const mv = Math.round(g.saves / 5) * 5;
    const n = formatNumber(Math.abs(mv));
    return mv < 0 ? { short: t('more', { mv: n }), long: t('moreTitle', { mv: n }) } : { short: mv ? t('less', { mv: n }) : t('same'), long: t('lessTitle', { mv: n }) };
  }

  /** What a screen reader hears: where stock and the value on the card were mostly, and how the others went. */
  #sentence() {
    const { groups, wrong, mark, mode } = this.#chart;
    if (mode === 'none') return t('empty');
    const mostly = groups.filter((g) => groups.length === 1 || g.look === 'stock' || g.look === 'now' || g.look === 'result').flatMap((g) => {
      const top = g.marks.reduce((/** @type {import('../lib/clock-chart.js').Mark | null} */ a, m) => (!a || m.seconds > a.seconds ? m : a), null);
      const saves = this.#saves(g);
      if (!top) return [];
      const said = { name: this.#name(g), place: this.#place(top.mv, top.mhz, this.#chart.cells) };
      return [saves ? t('sameClock', { ...said, saves: saves.long }) : t('mostly', said)];
    });
    const went = /** @type {const} */ (['held', 'failed']).flatMap((look) => {
      const names = groups.filter((g) => g.look === look).map((g) => this.#name(g));
      return names.length ? [`${t(`look.${look}`)}: ${formatList(names)}`] : [];
    });
    const errors = wrong.reduce((n, w) => n + w.errors, 0);
    return [...mostly, ...went, errors ? t('wrong', { n: errors, count: formatNumber(errors) }) : '', mark ? `${t('crashed')}: ${this.#place(mark.mv, mark.mhz)}` : ''].filter(Boolean).join('; ');
  }

  render() {
    const chart = this.#chart;
    const w = this.width;
    const h = this.height;
    const drawn = w > 80 && h > 80 && chart.mode !== 'none' ? this.#draw(w, h) : nothing;
    const spot = this.at >= 0 ? this.#spots[this.at] : null;
    const words = `${this.label}: ${this.#sentence()}`;
    return html`<figure class="kit-cc" data-mode=${chart.mode} data-list=${chart.groups.length > 1 ? '' : nothing}>
      <div class="kit-cc-main">
        <div class="kit-cc-plot" role=${chart.mode === 'none' ? 'img' : 'slider'} tabindex=${chart.mode === 'none' ? nothing : 0} aria-label=${words} aria-valuemin="0" aria-valuemax=${Math.max(0, this.#spots.length - 1)}
          aria-valuenow=${Math.max(0, this.at)} aria-valuetext=${spot ? [spot.head, ...spot.lines].filter(Boolean).join(', ') : this.label}
          @pointermove=${this.#move} @pointerdown=${this.#move} @pointerleave=${this.#leave} @blur=${this.#leave} @keydown=${this.#press}>
          ${chart.mode === 'none' ? html`<p class="kit-cc-none">${t('empty')}</p>` : drawn}
          ${spot ? html`<div class="kit-cc-tip" data-left=${spot.x > w / 2 ? '' : nothing} data-up=${spot.y > h / 2 ? '' : nothing} .style=${`--x: ${spot.x}px; --y: ${spot.y}px`} aria-hidden="true">
            ${spot.head ? html`<strong>${spot.head}</strong>` : nothing}${spot.lines.map((x) => html`<span>${x}</span>`)}</div>` : nothing}
        </div>
        ${this.#keys()}
      </div>
      ${chart.groups.length > 1 ? this.#list() : nothing}
    </figure>`;
  }

  /** Under the plot, for a chart without a list: what a mark's size, a cross and the bolt mean. */
  #keys() {
    const { mode, wrong, mark } = this.#chart;
    if (mode === 'none') return nothing;
    const keys = [
      mode === 'volt' ? html`<span class="kit-cc-key">${this.#swatch('size')}${t('larger')}</span>` : nothing,
      wrong.length ? html`<span class="kit-cc-key">${this.#swatch('wrong')}${t('look.wrong')}</span>` : nothing,
      mark ? html`<span class="kit-cc-key">${this.#swatch('crash')}${t('crashed')}</span>` : nothing,
    ].filter((x) => x !== nothing);
    return keys.length ? html`<figcaption class="kit-cc-keys" aria-hidden="true">${keys}</figcaption>` : nothing;
  }

  /** A mark as the list and the key show it. @param {string} look */
  #swatch(look) {
    const cross = 'M4 4L12 12M12 4L4 12';
    return html`<svg class="kit-cc-swatch" data-look=${look} viewBox="0 0 16 16" aria-hidden="true">${look === 'size'
      ? svg`<circle class="kit-cc-m" cx="3" cy="8" r="2"></circle><circle class="kit-cc-m" cx="11" cy="8" r="4.5"></circle>`
      : look === 'failed' ? svg`<path class="kit-cc-x" d=${cross}></path>`
        : look === 'wrong' ? svg`<circle class="kit-cc-wrong-back" cx="8" cy="8" r="7"></circle><path class="kit-cc-wrong" d=${cross}></path>`
          : look === 'crash' ? svg`<circle class="kit-cc-crash" cx="8" cy="8" r="5"></circle><circle class="kit-cc-crash-dot" cx="8" cy="8" r="1.6"></circle>`
            : svg`<circle class="kit-cc-m" cx="8" cy="8" r="4.5"></circle>`}</svg>`;
  }

  /** The values tried whose marks are left out: too many at once hide each other. @returns {Set<number>} */
  #quiet() {
    const tried = this.#chart.groups.filter((g) => g.look === 'held' || g.look === 'failed' || g.look === 'stopped');
    return new Set(tried.length > MANY ? tried.slice(0, -LATEST).map((g) => g.id) : []);
  }

  /** What was on the card: stock, then the newest first: its mark, its name, how it went and what it saves. */
  #list() {
    const all = this.#chart.groups;
    const tried = all.filter((g) => g.look !== 'stock').reverse();
    // One more than listed is shown at once: a button for one value saves nothing.
    const rest = this.whole || tried.length <= LISTED + 1 ? 0 : tried.length - LISTED;
    const list = [...all.filter((g) => g.look === 'stock'), ...tried.slice(0, tried.length - rest)];
    return html`<ul class="kit-cc-list" aria-label=${t('values')} @pointerleave=${() => { this.only = null; }}>${list.map((g) => {
      const saves = this.#saves(g);
      const note = this.notes?.[g.id] ?? '';
      // The value searched for is the name, the others with it stand under it.
      const [name, ...others] = this.#name(g).split(' · ');
      return html`<li data-look=${g.look} data-id=${g.id} @pointerenter=${() => { this.only = g.id; }}>
        ${this.#swatch(g.look)}<span class="kit-cc-name">${name}${g.look === 'stock' ? nothing : html` <small>${others.length ? `${others.join(' · ')} · ` : ''}<em>${note || t(/** @type {const} */ (`look.${g.look}`))}</em></small>`}</span>
        <span class="kit-cc-saves" title=${saves?.long ?? nothing}>${saves?.short ?? ''}</span></li>`;
    })}${rest ? html`<li class="kit-cc-rest"><cd-button small ghost label=${t('earlier', { n: rest, count: formatNumber(rest) })} @click=${() => { this.whole = true; }}></cd-button></li>` : nothing}</ul>`;
  }

  /** The plot. @param {number} w @param {number} h */
  #draw(w, h) {
    const chart = this.#chart;
    const pw = w - PAD.left - PAD.right;
    const ph = h - PAD.top - PAD.bottom;
    const fit = this.#fit();
    const clocks = clockAxis(fit, Math.max(3, Math.round(ph / 48)));
    const Y = (/** @type {number} */ mhz) => PAD.top + ph - ((mhz - clocks.lo) / (clocks.hi - clocks.lo)) * ph;
    const inY = (/** @type {number} */ mhz) => mhz >= clocks.lo && mhz <= clocks.hi;
    this.#spots = [];
    const across = chart.mode === 'volt' ? this.#byVolt(chart, voltAxis(fit, Math.max(3, Math.round(pw / 58))), pw, Y, inY)
      : chart.mode === 'time' ? this.#overTime(chart, pw, Y, clocks) : this.#bars(chart, pw, Y, inY);
    const spot = this.at >= 0 ? this.#spots[this.at] : null;
    return svg`<svg class="kit-cc-svg" width=${w} height=${h} viewBox=${`0 0 ${w} ${h}`} aria-hidden="true">
      <g class="kit-cc-grid">
        ${clocks.ticks.map((v) => svg`<line x1=${PAD.left} x2=${w - PAD.right} y1=${Y(v)} y2=${Y(v)}></line><text x=${PAD.left - 8} y=${Y(v) + 4} data-anchor="end">${formatNumber(v)}</text>`)}
        ${across.ticks.map(([x, text]) => svg`<line x1=${x} x2=${x} y1=${PAD.top} y2=${h - PAD.bottom}></line><text x=${x} y=${h - PAD.bottom + 15}>${text}</text>`)}
        <text class="kit-cc-axis" x=${PAD.left - 8} y="12" data-anchor="start-edge">${t('clock')}</text>
        <text class="kit-cc-axis" x=${w - PAD.right} y=${h - 4} data-anchor="end">${across.name}</text>
      </g>
      ${across.body}
      ${spot ? svg`<circle class="kit-cc-at" cx=${spot.x} cy=${spot.y} r=${R1 + 3}></circle>` : nothing}
    </svg>`;
  }

  /** @param {ChartGroup} g */
  #dim(g) {
    return this.only !== null && this.only !== g.id ? '' : nothing;
  }

  /**
   * Clock at each voltage: every group's marks, its curve, then wrong results and a crash.
   * @param {import('../lib/clock-chart.js').Chart} chart @param {Axis} volts @param {number} pw
   * @param {(mhz: number) => number} Y @param {(mhz: number) => boolean} inY
   */
  #byVolt(chart, volts, pw, Y, inY) {
    const X = (/** @type {number} */ mv) => PAD.left + ((mv - volts.lo) / (volts.hi - volts.lo)) * pw;
    const inX = (/** @type {number} */ mv) => mv >= volts.lo && mv <= volts.hi;
    const most = Math.max(1, ...chart.groups.map((g) => Math.max(0, ...g.marks.map((m) => m.seconds))));
    const R = (/** @type {number} */ s) => R0 + (R1 - R0) * Math.sqrt(s / most);
    const layers = [...chart.groups].sort((a, b) => LAYER[a.look] - LAYER[b.look] || a.id - b.id);
    const quiet = this.#quiet();
    const body = layers.map((g) => {
      const name = chart.groups.length > 1 ? this.#name(g) : '';
      const still = quiet.has(g.id) && this.only !== g.id;
      const marks = still ? nothing : g.marks.filter((m) => m.mv !== null && inX(m.mv) && inY(m.mhz)).map((m) => {
        const [x, y, r] = [X(/** @type {number} */ (m.mv)), Y(m.mhz), R(m.seconds)];
        this.#spots.push({ x, y, group: g.id, head: name, lines: [this.#place(m.mv, m.mhz, chart.cells), [t('time', { time: secondsText(m.seconds) }), m.temp === null ? '' : t('hottest', { c: Math.round(m.temp) })].filter(Boolean).join(' · ')] });
        if (g.look !== 'failed') return svg`<circle class="kit-cc-m" cx=${x} cy=${y} r=${r}></circle>`;
        const d = Math.max(2.2, r * 0.72);
        return svg`<path class="kit-cc-x" d=${`M${x - d} ${y - d}L${x + d} ${y + d}M${x + d} ${y - d}L${x - d} ${y + d}`}></path>`;
      });
      const parts = g.curve.filter((part) => part.length > 1);
      const line = parts.length ? svg`<path class="kit-cc-curve" d=${parts.map((part) => `M${part.map(([mv, mhz]) => `${X(mv).toFixed(1)} ${Y(mhz).toFixed(1)}`).join('L')}`).join('')}></path>` : nothing;
      return svg`<g class="kit-cc-group" data-look=${g.look} data-id=${g.id} data-dim=${this.#dim(g)} data-quiet=${still ? '' : nothing}>${marks}${line}</g>`;
    });
    // From one end of the voltages to the other, for the arrow keys.
    this.#spots.sort((a, b) => a.group - b.group || a.x - b.x || b.y - a.y);
    return { name: t('volts'), ticks: volts.ticks.map((v) => /** @type {[number, string]} */ ([X(v), formatNumber(v)])), body: [...body, ...this.#pins(chart, X, Y)] };
  }

  /** Wrong results and the place of a crash, over everything else. @param {import('../lib/clock-chart.js').Chart} chart @param {(mv: number) => number} X @param {(mhz: number) => number} Y */
  #pins(chart, X, Y) {
    const wrong = chart.wrong.map((e) => {
      const [x, y] = [X(e.mv ?? 0), Y(e.mhz)];
      this.#spots.push({ x, y, group: -1, head: t('wrong', { n: e.errors, count: formatNumber(e.errors) }), lines: [this.#place(e.mv, e.mhz, true)] });
      return svg`<g class="kit-cc-pin" data-wrong=${e.errors}><circle class="kit-cc-wrong-back" cx=${x} cy=${y} r="8"></circle><path class="kit-cc-wrong" d=${`M${x - 3.5} ${y - 3.5}L${x + 3.5} ${y + 3.5}M${x + 3.5} ${y - 3.5}L${x - 3.5} ${y + 3.5}`}></path></g>`;
    });
    const k = chart.mark;
    if (!k) return wrong;
    const [x, y] = [X(k.mv ?? 0), Y(k.mhz)];
    this.#spots.push({ x, y, group: -1, head: t('crashed'), lines: [this.#place(k.mv, k.mhz)] });
    return [...wrong, svg`<g class="kit-cc-pin" data-crash><circle class="kit-cc-crash" cx=${x} cy=${y} r="10"></circle><circle class="kit-cc-crash-dot" cx=${x} cy=${y} r="2.5"></circle></g>`];
  }

  /** A card without voltage readings: each group's clock over the run's time. @param {import('../lib/clock-chart.js').Chart} chart @param {number} pw @param {(mhz: number) => number} Y @param {Axis} clocks */
  #overTime(chart, pw, Y, clocks) {
    const span = Math.max(60, (chart.to - chart.from) / 1000);
    const X = (/** @type {number} */ s) => PAD.left + (s / span) * pw;
    const clamp = (/** @type {number} */ mhz) => Math.min(clocks.hi, Math.max(clocks.lo, mhz));
    const every = Math.max(1, Math.floor(chart.seconds / pw));
    const body = [...chart.groups].map((g) => {
      const name = chart.groups.length > 1 ? this.#name(g) : '';
      let d = '';
      let pen = false;
      g.track.forEach(([at, mhz], i) => {
        if (Number.isNaN(mhz)) { pen = false; return; }
        const s = (at - chart.from) / 1000;
        const [x, y] = [X(s), Y(clamp(mhz))];
        d += `${pen ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`;
        pen = true;
        if (i % every === 0) this.#spots.push({ x, y, group: g.id, head: name, lines: [mhzText(mhz), secondsText(s)] });
      });
      const end = g.look === 'failed' && g.last ? [X((g.last.at - chart.from) / 1000), Y(clamp(g.last.mhz))] : null;
      return svg`<g class="kit-cc-group" data-look=${g.look} data-id=${g.id} data-dim=${this.#dim(g)}><path class="kit-cc-curve" d=${d}></path>
        ${end ? svg`<path class="kit-cc-x" d=${`M${end[0] - 5} ${end[1] - 5}L${end[0] + 5} ${end[1] + 5}M${end[0] + 5} ${end[1] - 5}L${end[0] - 5} ${end[1] + 5}`}></path>` : nothing}</g>`;
    });
    const ticks = elapsedTicks(span, Math.max(3, Math.round(pw / 80)));
    return { name: t('minutes'), ticks: ticks.map((s) => /** @type {[number, string]} */ ([X(s), formatNumber(s / 60, { maximumFractionDigits: 1 })])), body };
  }

  /** A saved run without voltage readings: the time under load at each clock, as bars. @param {import('../lib/clock-chart.js').Chart} chart @param {number} pw @param {(mhz: number) => number} Y @param {(mhz: number) => boolean} inY */
  #bars(chart, pw, Y, inY) {
    const g = chart.groups[0];
    const marks = (g?.marks ?? []).filter((m) => inY(m.mhz));
    const most = Math.max(1, ...marks.map((m) => m.seconds));
    const span = Math.max(10, most * 1.05);
    const X = (/** @type {number} */ s) => PAD.left + (s / span) * pw;
    const high = Math.max(2, Math.min(18, Math.abs(Y(0) - Y(15)) - 2));
    const bars = marks.map((m) => {
      this.#spots.push({ x: X(m.seconds), y: Y(m.mhz), group: 0, head: '', lines: [this.#place(null, m.mhz, true), t('time', { time: secondsText(m.seconds) })] });
      return svg`<rect class="kit-cc-bar" x=${PAD.left} y=${Y(m.mhz) - high / 2} width=${Math.max(1, X(m.seconds) - PAD.left)} height=${high} rx=${Math.min(4, high / 2)}></rect>`;
    });
    this.#spots.sort((a, b) => b.y - a.y);
    const at = (/** @type {number} */ mhz) => X(marks.filter((m) => Math.abs(m.mhz - mhz) < 8).reduce((n, m) => n + m.seconds, 0)) + 14;
    const pins = [
      ...chart.wrong.map((e) => {
        const [x, y] = [at(e.mhz), Y(e.mhz)];
        this.#spots.push({ x, y, group: -1, head: t('wrong', { n: e.errors, count: formatNumber(e.errors) }), lines: [this.#place(null, e.mhz, true)] });
        return svg`<g class="kit-cc-pin" data-wrong=${e.errors}><circle class="kit-cc-wrong-back" cx=${x} cy=${y} r="8"></circle><path class="kit-cc-wrong" d=${`M${x - 3.5} ${y - 3.5}L${x + 3.5} ${y + 3.5}M${x + 3.5} ${y - 3.5}L${x - 3.5} ${y + 3.5}`}></path></g>`;
      }),
      chart.mark ? svg`<line class="kit-cc-crash-line" x1=${PAD.left} x2=${PAD.left + pw} y1=${Y(chart.mark.mhz)} y2=${Y(chart.mark.mhz)}></line>` : nothing,
    ];
    return { name: t('underLoad'), ticks: elapsedTicks(span, Math.max(2, Math.round(pw / 90))).map((s) => /** @type {[number, string]} */ ([X(s), secondsText(s)])),
      body: [svg`<g class="kit-cc-group" data-look="now">${bars}</g>`, ...pins] };
  }

  /** The place nearest the pointer. */
  #move = (/** @type {PointerEvent} */ e) => {
    const box = /** @type {Element} */ (e.currentTarget).getBoundingClientRect();
    const [px, py] = [e.clientX - box.left, e.clientY - box.top];
    // Over time the line is read at the pointer's time, wherever its clock is.
    const flat = this.#chart.mode === 'time' ? 0.05 : 1;
    let best = -1, d2 = REACH * REACH;
    this.#spots.forEach((s, i) => {
      if (this.only !== null && s.group !== this.only) return;
      const d = (s.x - px) ** 2 + ((s.y - py) * flat) ** 2 - (s.group < 0 ? 60 : 0);
      if (d < d2) { best = i; d2 = d; }
    });
    this.at = best;
  };

  #leave = () => { this.at = -1; };

  /** Left and right read the places of a group, up and down go to the next group. */
  #press = (/** @type {KeyboardEvent} */ e) => {
    const n = this.#spots.length;
    if (!n || e.ctrlKey || e.metaKey || e.altKey) return;
    const now = this.#spots[this.at];
    /** @param {number} dir */
    const other = (dir) => {
      const ids = [...new Set(this.#spots.map((s) => s.group))];
      const to = ids[(ids.indexOf(now.group) + dir + ids.length) % ids.length];
      let best = -1, near = Infinity;
      this.#spots.forEach((s, i) => { if (s.group === to && Math.abs(s.x - now.x) < near) { near = Math.abs(s.x - now.x); best = i; } });
      return best;
    };
    /** @type {Record<string, () => number>} */
    const go = {
      ArrowRight: () => Math.min(n - 1, this.at + 1), ArrowLeft: () => Math.max(0, now ? this.at - 1 : n - 1),
      ArrowDown: () => (now ? other(1) : 0), ArrowUp: () => (now ? other(-1) : 0),
      Home: () => 0, End: () => n - 1, Escape: () => -1,
    };
    const to = go[e.key];
    if (!to || (e.key === 'Escape' && !now)) return;
    e.preventDefault();
    this.at = to();
  };
}
customElements.define('cd-clock-chart', CdClockChart);
