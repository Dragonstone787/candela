// @ts-check
// Where a graphics card worked while a test, a search or a benchmark ran, for
// <cd-clock-chart> (no DOM, no words): the clock it held at each voltage under
// load, what was on the card then (stock, a value tried), and how much voltage a
// value saves at the same clock. Made of the service's readings
// (`GET /api/gpu-test/samples`: a point a second with its group), or, for a saved
// run and a service without them, of its coverage cells
// (crates/candela-gputest/src/coverage.rs: seconds per 15 MHz × 12.5 mV).
//
// Only time under load counts: idle clocks say nothing about a value, and they
// would stretch the axes until the part that matters is a dot.

import { niceTicks } from './series.js';

/** Load from which a second counts, in percent (as the service counts `busy_seconds`). */
export const BUSY_PCT = 50;
/** A coverage cell's size: it is listed by its lower edges, drawn in its middle. */
export const CELL_MHZ = 15;
export const CELL_MV = 12.5;
/** Voltages closer than this are one mark (the card's own steps are 5 or 6.25 mV). */
const MARK_MV = 5;
/**
 * Between two clocks stock held, at most this far apart, its voltage is known.
 * Across a wider gap it isn't: a card's voltage doesn't rise in a straight line,
 * and a guess would make a value look worse (or better) than it is.
 */
const GAP_MHZ = 90;
/** The least time at clocks stock held too before the two are held against each other, in seconds. */
const LEAST_S = 5;

/** @param {unknown} v @returns {v is number} */
const num = (v) => typeof v === 'number' && Number.isFinite(v);

/**
 * One reading of a run, `points` of `GET /api/gpu-test/samples`: what's missing is null.
 * @typedef {{
 *   at: number, clock_mhz?: number | null, volt_mv?: number | null, power_w?: number | null, temp_c?: number | null,
 *   hotspot_c?: number | null, vram_c?: number | null, pin_a?: number | null, load_pct?: number | null, step?: string | null, group?: number | null,
 * }} Point
 */
/** What was on the card, `groups` of the same answer. @typedef {{ id: number, kind: string, text: string, state: string }} PointGroup */
/**
 * A coverage cell as the service lists it: its lower edges, and what happened there.
 * @typedef {{
 *   clock_mhz: number, volt_mv?: number | null, seconds: number, busy_seconds?: number,
 *   samples?: number, errors?: number, max_temp_c?: number | null,
 * }} CoverageCell
 */
/** A place where the card worked: at `mv` (null: not read) and `mhz` for `seconds`. @typedef {{ mv: number | null, mhz: number, seconds: number, temp: number | null }} Mark */
/** How a group is drawn: what it is, and how it went. @typedef {'stock' | 'now' | 'held' | 'failed' | 'result' | 'stopped'} Look */
/**
 * What one group did. `curve`: its clock at each voltage as lines, low to high,
 * one for each stretch of clocks it held (none for seconds nobody named, as a
 * crash's last ones).
 * `track`: its clock over time (NaN: a break). `last`: where it was last, under load.
 * `saves`: mV less than stock at the same clock (negative: more), null when that can't be told.
 * @typedef {{
 *   id: number, look: Look, text: string, seconds: number, marks: Mark[], curve: [number, number][][],
 *   track: [number, number][], last: { at: number, mhz: number, mv: number | null } | null, saves: number | null,
 * }} ChartGroup
 */
/** Wrong results at a place. @typedef {{ mv: number | null, mhz: number, errors: number }} Wrong */
/**
 * The chart. `mode`: `volt` (clock at each voltage), `time` (no voltage is read:
 * clock over time), `bars` (neither: seconds at each clock), `none`. `cells`: its
 * marks are the middles of coverage cells, not readings.
 * @typedef {{
 *   mode: 'volt' | 'time' | 'bars' | 'none', groups: ChartGroup[], wrong: Wrong[],
 *   mark: { mv: number | null, mhz: number } | null, from: number, to: number, seconds: number, cells: boolean,
 * }} Chart
 */

/** How a group is drawn. @param {string} kind @param {string} state @returns {Look} */
export function lookOf(kind, state) {
  if (kind === 'stock') return 'stock';
  if (state === 'now') return 'now';
  if (state === 'failed') return 'failed';
  if (kind === 'result') return 'result';
  return state === 'held' ? 'held' : 'stopped';
}

/** A point's seconds: until the next one, at most 2 (a pause between two parts isn't the last value's). @param {Point[]} points @param {number} i */
function lasts(points, i) {
  const next = points[i + 1];
  return next && num(next.at) && num(points[i].at) ? Math.min(2, Math.max(0, (next.at - points[i].at) / 1000)) : 1;
}

/** The points taken under load, by their place in `points`: all of them on a card that doesn't say its load. @param {Point[]} points */
function busyPlaces(points) {
  const says = points.some((p) => num(p.load_pct));
  return points.flatMap((p, i) => (num(p.clock_mhz) && (!says || (num(p.load_pct) && p.load_pct >= BUSY_PCT)) ? [i] : []));
}

/** Marks added up by place. */
class Marks {
  /** @type {Map<string, Mark>} */
  #at = new Map();

  /** @param {number | null} mv @param {number} mhz @param {number} seconds @param {number | null} temp */
  add(mv, mhz, seconds, temp) {
    const key = `${mv}/${mhz}`;
    const m = this.#at.get(key);
    if (!m) { this.#at.set(key, { mv, mhz, seconds, temp }); return; }
    m.seconds += seconds;
    if (temp !== null) m.temp = Math.max(m.temp ?? -Infinity, temp);
  }

  /** Low to high voltage, then clock. */
  list() {
    return [...this.#at.values()].sort((a, b) => (a.mv ?? 0) - (b.mv ?? 0) || a.mhz - b.mhz);
  }
}

/**
 * A group's clock at each voltage as a line: the time's middle voltage at each
 * stretch of clocks, low to high, without places it only passed through. At most
 * `most` points, so the card's own steps don't show as a zigzag.
 * @param {Mark[]} marks @param {number} [most]
 * @returns {[number, number][]}  [mV, MHz]
 */
export function curveOf(marks, most = 8) {
  return linesOf(marks, most).flat();
}

/**
 * The same as one line for each stretch of clocks the group held: no line runs
 * through clocks it never had.
 * @param {Mark[]} marks @param {number} [most]
 * @returns {[number, number][][]}
 */
export function linesOf(marks, most = 8) {
  const list = marks.filter((m) => m.mv !== null);
  const total = list.reduce((n, m) => n + m.seconds, 0);
  if (!total) return [];
  const mhz = list.map((m) => m.mhz);
  const lo = Math.min(...mhz);
  const step = Math.max(CELL_MHZ, Math.ceil((Math.max(...mhz) - lo + 1) / most / CELL_MHZ) * CELL_MHZ);
  /** @type {Map<number, { s: number, v: number, c: number }>} */
  const bins = new Map();
  for (const m of list) {
    const k = Math.floor((m.mhz - lo) / step);
    const b = bins.get(k) ?? { s: 0, v: 0, c: 0 };
    b.s += m.seconds;
    b.v += /** @type {number} */ (m.mv) * m.seconds;
    b.c += m.mhz * m.seconds;
    bins.set(k, b);
  }
  /** @type {[number, number][][]} */
  const lines = [];
  let before = -Infinity;
  for (const [k, b] of [...bins.entries()].sort((a, c) => a[0] - c[0])) {
    if (b.s < total * 0.03) continue;
    if (k - before > 2) lines.push([]);
    lines[lines.length - 1].push([b.v / b.s, b.c / b.s]);
    before = k;
  }
  return lines;
}

/** The voltage a curve has at a clock: null outside its ends and in a gap of it. @param {[number, number][]} curve @param {number} mhz */
export function voltAt(curve, mhz) {
  if (!curve.length || mhz < curve[0][1] || mhz > curve[curve.length - 1][1]) return null;
  for (let i = 1; i < curve.length; i++) {
    const [v0, c0] = curve[i - 1];
    const [v1, c1] = curve[i];
    if (mhz === c0) return v0;
    if (mhz > c1) continue;
    if (mhz === c1) return v1;
    return c1 - c0 > GAP_MHZ ? null : v0 + ((mhz - c0) / (c1 - c0)) * (v1 - v0);
  }
  return curve[0][0];
}

/**
 * How many mV less than `stock` a group used at the same clock: over the time it
 * spent at clocks stock held too, at least a fifth of its time and a few seconds, else null.
 * @param {Mark[]} marks @param {[number, number][]} stock
 */
export function savesOf(marks, stock) {
  let s = 0, sum = 0, all = 0;
  for (const m of marks) {
    if (m.mv === null) continue;
    all += m.seconds;
    const v = voltAt(stock, m.mhz);
    if (v === null) continue;
    s += m.seconds;
    sum += (v - m.mv) * m.seconds;
  }
  return s >= LEAST_S && s >= all * 0.2 ? sum / s : null;
}

/** @param {Partial<ChartGroup> & { id: number, look: Look, text: string }} g @returns {ChartGroup} */
const group = (g) => ({ seconds: 0, marks: [], curve: [], track: [], last: null, saves: null, ...g });

/**
 * The chart of a run: from its readings when there are any under load, else from
 * its coverage cells. Cells always say where wrong results came. `mark` is a
 * place to point at (where a card crashed).
 * @param {{ points?: Point[] | null, groups?: PointGroup[] | null, cells?: CoverageCell[] | null, mark?: { clock_mhz?: number | null, volt_mv?: number | null } | null }} from
 * @returns {Chart}
 */
export function chartOf({ points, groups, cells, mark }) {
  const pts = Array.isArray(points) ? points.filter((p) => p && num(p.at)) : [];
  const list = (Array.isArray(cells) ? cells : []).filter((c) => c && num(c.clock_mhz) && num(c.seconds));
  const wrong = list.filter((c) => num(c.errors) && c.errors > 0)
    .map((c) => ({ mv: num(c.volt_mv) ? c.volt_mv + CELL_MV / 2 : null, mhz: c.clock_mhz + CELL_MHZ / 2, errors: /** @type {number} */ (c.errors) }));
  const at = num(mark?.clock_mhz) ? { mv: num(mark?.volt_mv) ? mark.volt_mv : null, mhz: mark.clock_mhz } : null;
  const busy = busyPlaces(pts);
  if (busy.length) return fromPoints(pts, busy, Array.isArray(groups) ? groups : [], wrong, at);
  return fromCells(list, wrong, at);
}

/** @param {Point[]} pts @param {number[]} busy @param {PointGroup[]} groups @param {Wrong[]} wrong @param {{ mv: number | null, mhz: number } | null} mark @returns {Chart} */
function fromPoints(pts, busy, groups, wrong, mark) {
  const volts = busy.some((i) => num(pts[i].volt_mv));
  /** @type {Map<number, number[]>} */
  const by = new Map();
  // Without a group nothing is known of what was on the card (while other values are written): it counts only where no point has one.
  const named = busy.some((i) => num(pts[i].group));
  for (const i of busy) {
    const id = pts[i].group ?? (named ? null : 0);
    if (id === null) continue;
    const l = by.get(id);
    if (l) l.push(i); else by.set(id, [i]);
  }
  const known = new Map(groups.map((g) => [g.id, g]));
  const out = [...by.entries()].sort((a, b) => a[0] - b[0]).map(([id, places]) => {
    const g = known.get(id);
    const marks = new Marks();
    /** @type {[number, number][]} */
    const track = [];
    let seconds = 0;
    places.forEach((i, k) => {
      const p = pts[i];
      const mhz = /** @type {number} */ (p.clock_mhz);
      const s = lasts(pts, i);
      seconds += s;
      const mv = num(p.volt_mv) ? Math.round(p.volt_mv / MARK_MV) * MARK_MV : null;
      if (!volts || mv !== null) marks.add(mv, Math.round(mhz / CELL_MHZ) * CELL_MHZ, s, num(p.temp_c) ? p.temp_c : null);
      if (k && places[k - 1] !== i - 1) track.push([p.at, NaN]);
      track.push([p.at, mhz]);
    });
    const end = pts[places[places.length - 1]];
    const all = marks.list();
    return group({
      id, look: g ? lookOf(g.kind, g.state) : 'now', text: g?.text ?? '', seconds, marks: all, curve: volts && g ? linesOf(all) : [], track,
      last: { at: end.at, mhz: /** @type {number} */ (end.clock_mhz), mv: num(end.volt_mv) ? end.volt_mv : null },
    });
  });
  const stock = out.find((g) => g.look === 'stock');
  // Held against stock clock by clock: the drawn curve ends short of its highest one.
  const each = stock && volts ? curveOf(stock.marks, Infinity) : [];
  if (each.length) for (const g of out) if (g !== stock) g.saves = savesOf(g.marks, each);
  return {
    mode: volts ? 'volt' : 'time', groups: out, wrong: wrong.filter((w) => !volts || w.mv !== null), mark: mark && (!volts || mark.mv !== null) ? mark : null,
    from: pts[0].at, to: pts[pts.length - 1].at, seconds: out.reduce((n, g) => n + g.seconds, 0), cells: false,
  };
}

/** @param {CoverageCell[]} cells @param {Wrong[]} wrong @param {{ mv: number | null, mhz: number } | null} mark @returns {Chart} */
function fromCells(cells, wrong, mark) {
  // A service that doesn't count load, or a run without any: all its time.
  const byLoad = cells.some((c) => num(c.busy_seconds) && c.busy_seconds > 0);
  const time = (/** @type {CoverageCell} */ c) => (byLoad ? c.busy_seconds ?? 0 : c.seconds);
  const used = cells.filter((c) => time(c) > 0);
  const volts = used.some((c) => num(c.volt_mv));
  const marks = new Marks();
  for (const c of used) {
    if (volts && !num(c.volt_mv)) continue;
    marks.add(volts ? /** @type {number} */ (c.volt_mv) + CELL_MV / 2 : null, c.clock_mhz + CELL_MHZ / 2, time(c), num(c.max_temp_c) ? c.max_temp_c : null);
  }
  const all = marks.list();
  const seconds = all.reduce((n, m) => n + m.seconds, 0);
  const only = group({ id: 0, look: 'now', text: '', seconds, marks: all, curve: [] });
  const at = mark && (!volts || mark.mv !== null) ? mark : null;
  return {
    mode: all.length || at ? (volts || (!all.length && at?.mv != null) ? 'volt' : 'bars') : 'none',
    groups: all.length ? [only] : [], wrong: wrong.filter((w) => !volts || w.mv !== null), mark: at, from: 0, to: 0, seconds, cells: true,
  };
}

/** An axis: from `lo` to `hi` in even steps. @typedef {{ lo: number, hi: number, step: number, ticks: number[] }} Axis */
/** The stretch the chart shows, before its axes are rounded. @typedef {{ mv: [number, number] | null, mhz: [number, number] | null }} Fit */

/** The least an axis spans, so a steady clock isn't blown up into noise. */
const LEAST_MV = 100;
const LEAST_MHZ = 200;

/** The values between which `share` of the time was, with a little left out at both ends. @param {[number, number][]} list  [value, seconds] @param {number} share @returns {[number, number]} */
function between(list, share) {
  const sorted = [...list].sort((a, b) => a[0] - b[0]);
  const out = ((1 - share) / 2) * sorted.reduce((n, x) => n + x[1], 0);
  let i = 0, j = sorted.length - 1;
  for (let left = out; i < j && sorted[i][1] <= left; i++) left -= sorted[i][1];
  for (let left = out; j > i && sorted[j][1] <= left; j--) left -= sorted[j][1];
  return [sorted[i][0], sorted[j][0]];
}

/**
 * What the axes must show: for each group the stretch where nearly all its time
 * was (a second on the way up to its clock doesn't stretch them), and every
 * wrong result and crash. `was` is what they showed before: they only grow while
 * a run goes on, so nothing jumps.
 * @param {Chart} chart @param {Fit | null} [was] @returns {Fit}
 */
export function fitOf(chart, was = null) {
  /** @type {(a: [number, number] | null, b: [number, number] | null) => [number, number] | null} */
  const both = (a, b) => (a && b ? [Math.min(a[0], b[0]), Math.max(a[1], b[1])] : a ?? b);
  let mv = was?.mv ?? null;
  let mhz = was?.mhz ?? null;
  for (const g of chart.groups) {
    if (!g.marks.length) continue;
    if (chart.mode === 'volt') mv = both(mv, between(g.marks.map((m) => [/** @type {number} */ (m.mv), m.seconds]), 0.96));
    mhz = both(mhz, between(g.marks.map((m) => [m.mhz, m.seconds]), 0.96));
  }
  for (const p of [...chart.wrong, ...(chart.mark ? [chart.mark] : [])]) {
    if (chart.mode === 'volt' && p.mv !== null) mv = both(mv, [p.mv, p.mv]);
    mhz = both(mhz, [p.mhz, p.mhz]);
  }
  return { mv, mhz };
}

/** An axis around a stretch, in about `count` even steps, at least `least` wide. @param {[number, number] | null} fit @param {number} least @param {number} count @returns {Axis} */
export function axisOf(fit, least, count) {
  if (!fit) return { lo: 0, hi: 1, step: 1, ticks: [] };
  const pad = Math.max((least - (fit[1] - fit[0])) / 2, (fit[1] - fit[0]) * 0.04);
  return niceTicks(Math.max(0, fit[0] - pad), fit[1] + pad, count);
}

/** The voltage axis. @param {Fit} fit @param {number} count */
export const voltAxis = (fit, count) => axisOf(fit.mv, LEAST_MV, count);
/** The clock axis. @param {Fit} fit @param {number} count */
export const clockAxis = (fit, count) => axisOf(fit.mhz, LEAST_MHZ, count);

/** Even steps for a time axis from 0: seconds up to a minute, then minutes, then hours. @param {number} seconds @param {number} count @returns {number[]} */
export function elapsedTicks(seconds, count) {
  const step = [10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200].find((s) => seconds / s <= count) ?? 14400;
  return Array.from({ length: Math.floor(seconds / step + 1e-6) + 1 }, (_, i) => i * step);
}

/**
 * The readings of the run going on, gathered over its time: each answer of
 * `GET /api/gpu-test/samples` brings only what is new since the last one.
 */
export class RunReadings {
  constructor() {
    /** The run they are of, '' before the first answer. */
    this.run = '';
    this.card = '';
    /** @type {Point[]} */
    this.points = [];
    /** @type {PointGroup[]} */
    this.groups = [];
    /** @type {number | null} */
    this.powerLimit = null;
    /** @type {number | null} */
    this.pinRating = null;
    this.next = 0;
    /** The service has no readings of a run (an older one): not asked again. */
    this.missing = false;
  }

  /** What to ask for next. */
  get path() {
    return `/api/gpu-test/samples${this.next ? `?since=${this.next}` : ''}`;
  }

  /** Whether they are of this run, and enough of them to draw. @param {string | null | undefined} run */
  of(run) {
    return !!run && this.run === run && this.points.length > 1;
  }

  /** Asks the service for what is new; whether something came. @param {(path: string) => Promise<any>} get */
  async ask(get) {
    if (this.missing) return false;
    try { return this.take(await get(this.path)); } catch (e) {
      const why = /** @type {any} */ (e);
      if (why?.status === 404 || why?.missing) this.missing = true;
      return false; // Any other failure: the next poll asks again.
    }
  }

  /** Takes an answer; whether it has something new. @param {any} a */
  take(a) {
    if (!a || typeof a !== 'object' || !Array.isArray(a.points)) return false;
    const run = String(a.run ?? '');
    const other = run !== this.run;
    if (other) { this.run = run; this.points = []; }
    this.card = String(a.card ?? '');
    const last = this.points.length ? this.points[this.points.length - 1].at : -Infinity;
    // A new array only when something came: what draws them compares by it.
    const fresh = a.points.filter((/** @type {Point} */ p) => p && num(p.at) && p.at > last);
    if (fresh.length) this.points = [...this.points, ...fresh];
    const groups = Array.isArray(a.groups) ? a.groups : [];
    const moved = JSON.stringify(groups) !== JSON.stringify(this.groups);
    if (moved) this.groups = groups;
    this.powerLimit = num(a.power_limit_w) ? a.power_limit_w : null;
    this.pinRating = num(a.pin_rating_a) ? a.pin_rating_a : null;
    this.next = num(a.next) ? a.next : this.points.length ? this.points[this.points.length - 1].at + 1 : 0;
    return other || moved || fresh.length > 0;
  }
}
