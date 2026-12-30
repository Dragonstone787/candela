// @ts-check
// Readings over time, for the kit's graphs and sparklines (no DOM): a ring
// buffer of timed values, the minimum, average and maximum of a stretch of it,
// the points worth drawing at a given width, round numbers for axes and the empty
// stretches of a graph.

import { formatDate, formatNumber, language, messages } from './i18n.js';

/**
 * The last `size` values of a reading, each with its time (ms since 1970),
 * oldest first. NaN is a gap: the reading had no value then. It can stand
 * wherever a Trend can (`count`, `size`, `at(k)`, `version`), and adds the
 * times, statistics over a stretch of time, and listeners: a graph that shows
 * it draws again when it takes a value, without its page rendering again.
 */
export class Series {
  /** @param {number} [size] How many values it keeps. */
  constructor(size = 600) {
    this.size = Math.max(2, Math.floor(size));
    this.t = new Float64Array(this.size);
    this.v = new Float64Array(this.size);
    /** How many values it holds. */
    this.count = 0;
    this.next = 0;
    /** Changes with every value, so a drawing of it knows when it is stale. */
    this.version = 0;
    /** @type {Set<() => void>} */
    this.listeners = new Set();
  }

  /**
   * A series of these values at these times (oldest first), with room for
   * `size` (at least as many as there are values).
   * @param {ArrayLike<number>} times @param {ArrayLike<number>} values @param {number} [size]
   */
  static from(times, values, size = 0) {
    const n = Math.min(times.length, values.length);
    const s = new Series(Math.max(size, n, 2));
    for (let k = 0; k < n; k++) s.add(values[k], times[k]);
    s.version++;
    return s;
  }

  /**
   * Takes a value: null, undefined and NaN are a gap. A time before the last one
   * (the clock went back) counts as the last one, so the times never go back.
   * @param {number | null | undefined} v @param {number} [t]
   */
  push(v, t = Date.now()) {
    this.add(v, t);
    this.version++;
    for (const fn of this.listeners) fn();
  }

  /** @param {number | null | undefined} v @param {number} t */
  add(v, t) {
    const last = this.count ? this.time(this.count - 1) : -Infinity;
    this.t[this.next] = t < last ? last : t;
    this.v[this.next] = typeof v === 'number' ? v : NaN;
    this.next = (this.next + 1) % this.size;
    this.count = Math.min(this.size, this.count + 1);
  }

  /**
   * Takes these values at these times (oldest first) in place of the ones it has,
   * with room for all of them; listeners hear it once.
   * @param {ArrayLike<number>} times @param {ArrayLike<number | null>} values
   */
  replace(times, values) {
    const n = Math.min(times.length, values.length);
    if (n > this.size) {
      this.size = n;
      this.t = new Float64Array(n);
      this.v = new Float64Array(n);
    }
    this.count = 0;
    this.next = 0;
    for (let k = 0; k < n; k++) this.add(values[k], times[k]);
    this.version++;
    for (const fn of this.listeners) fn();
  }

  /** Forgets every value. */
  clear() {
    this.count = 0;
    this.next = 0;
    this.version++;
    for (const fn of this.listeners) fn();
  }

  /**
   * Calls `fn` after every new value, until the returned function is called.
   * @param {() => void} fn
   */
  watch(fn) {
    this.listeners.add(fn);
    return () => { this.listeners.delete(fn); };
  }

  /** The k-th oldest value. @param {number} k */
  at(k) {
    return this.v[(this.next - this.count + k + this.size) % this.size];
  }

  /** The time of the k-th oldest value. @param {number} k */
  time(k) {
    return this.t[(this.next - this.count + k + this.size) % this.size];
  }

  /** The newest value (NaN when there is none, or it was a gap). */
  get last() {
    return this.count ? this.at(this.count - 1) : NaN;
  }

  /** The time of the newest value (NaN when there is none). */
  get lastTime() {
    return this.count ? this.time(this.count - 1) : NaN;
  }

  /** The first k whose time is at or after `t` (`count` when none is). @param {number} t */
  lower(t) {
    let lo = 0, hi = this.count;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (this.time(mid) < t) lo = mid + 1; else hi = mid;
    }
    return lo;
  }

  /** The k whose time is nearest to `t` (-1 when it holds nothing). @param {number} t */
  nearest(t) {
    if (!this.count) return -1;
    const k = this.lower(t);
    if (k >= this.count) return this.count - 1;
    if (k === 0) return 0;
    return t - this.time(k - 1) <= this.time(k) - t ? k - 1 : k;
  }

  /**
   * The smallest, average and largest value from `from` to `to` (ms, both
   * included), gaps left out; NaN for each when there is no value then.
   * @param {number} [from] @param {number} [to]
   */
  stats(from = -Infinity, to = Infinity) {
    let min = Infinity, max = -Infinity, sum = 0, n = 0;
    for (let k = this.lower(from); k < this.count; k++) {
      if (this.time(k) > to) break;
      const v = this.at(k);
      if (Number.isNaN(v)) continue;
      if (v < min) min = v;
      if (v > max) max = v;
      sum += v;
      n++;
    }
    return n ? { min, avg: sum / n, max, n } : { min: NaN, avg: NaN, max: NaN, n: 0 };
  }
}

/**
 * The points of `s` worth drawing between `from` and `to` in `columns` columns
 * (a graph's width in pixels): in each column the first, the smallest, the
 * largest and the last value, in their order, so the drawing looks exactly as if
 * every value were drawn, at a cost that depends on the width only. The value
 * just outside each end is kept too, so the line reaches the edges.
 *
 * The points go into `out` as time, value pairs; a pair whose value is NaN
 * breaks the line: a gap in the values, or two values further apart than `gap`
 * ms. Returns how many numbers it wrote (twice the points).
 *
 * @param {{ count: number, at(k: number): number, time(k: number): number, lower(t: number): number }} s
 * @param {number} from @param {number} to @param {number} columns
 * @param {number} gap @param {Float64Array} out  At least 8 × (columns + 2) long.
 */
export function decimate(s, from, to, columns, gap, out) {
  const cols = Math.max(1, Math.floor(columns));
  const width = (to - from) / cols || 1;
  const start = Math.max(0, s.lower(from) - 1);
  let end = s.lower(to);
  if (end < s.count) end++;
  let w = 0;
  // The column being gathered: its first, smallest, largest and last value.
  let col = NaN, n = 0;
  let ft = 0, fv = 0, mint = 0, minv = 0, maxt = 0, maxv = 0, lt = 0, lv = 0;
  let prevT = NaN;
  const put = (/** @type {number} */ t, /** @type {number} */ v) => {
    if (w + 2 > out.length) return;
    out[w++] = t;
    out[w++] = v;
  };
  const flush = () => {
    if (!n) return;
    put(ft, fv);
    if (n > 1) {
      // The extremes in the order they came, each once.
      const lowFirst = mint <= maxt;
      const a = lowFirst ? [mint, minv] : [maxt, maxv];
      const b = lowFirst ? [maxt, maxv] : [mint, minv];
      if (a[0] !== ft && a[0] !== lt) put(a[0], a[1]);
      if (b[0] !== ft && b[0] !== lt && b[0] !== a[0]) put(b[0], b[1]);
      put(lt, lv);
    }
    n = 0;
  };
  const brk = () => {
    flush();
    if (w >= 2 && !Number.isNaN(out[w - 1])) put(out[w - 2], NaN);
  };
  for (let k = start; k < end; k++) {
    const t = s.time(k), v = s.at(k);
    if (Number.isNaN(v)) { brk(); prevT = NaN; continue; }
    if (!Number.isNaN(prevT) && t - prevT > gap) brk();
    prevT = t;
    const c = Math.floor((t - from) / width);
    if (c !== col || !n) {
      flush();
      col = c;
      n = 1;
      ft = mint = maxt = lt = t;
      fv = minv = maxv = lv = v;
      continue;
    }
    n++;
    if (v < minv) { minv = v; mint = t; }
    if (v > maxv) { maxv = v; maxt = t; }
    lt = t;
    lv = v;
  }
  flush();
  return w;
}

/**
 * Draws a reading's values (decimated: time and value pairs, NaN where a gap
 * is) as one bar per pixel column, from the lowest value in it to the highest
 * and to the last value of the column before, so the bars join up as a line
 * does, at least `width` high. Columns the values skip (a reading that thins
 * out) get bars along the straight line between their neighbours. Each bar
 * covers whole device pixels, so bars side by side leave no seams at any
 * scale; filling rectangles costs what they cover, however much the values
 * jump, where a path's cost grows with its edges.
 * @param {{ fillRect(x: number, y: number, w: number, h: number): void }} ctx  A canvas's context.
 * @param {Float64Array} buf @param {number} n
 * @param {(t: number) => number} X @param {(v: number) => number} Y
 * @param {number} width @param {number} dpr
 * @param {readonly number[]} [dash]  Columns drawn and left out in turn, as a canvas's line dash.
 */
export function columnBars(ctx, buf, n, X, Y, width, dpr, dash = []) {
  const half = width / 2;
  const turn = dash.reduce((a, x) => a + x, 0);
  /** @param {number} c */
  const drawn = (c) => {
    if (!turn) return true;
    let at = ((c % turn) + turn) % turn;
    for (let k = 0; k < dash.length; k++) {
      if (at < dash[k]) return k % 2 === 0;
      at -= dash[k];
    }
    return true;
  };
  /** @param {number} c @param {number} a @param {number} b */
  const bar = (c, a, b) => {
    if (!drawn(c)) return;
    const x0 = Math.floor(c * dpr) / dpr, x1 = Math.floor((c + 1) * dpr) / dpr;
    ctx.fillRect(x0, a - half, x1 - x0, b - a + width);
  };
  let col = NaN, lo = 0, hi = 0, last = NaN, join = NaN;
  const done = () => {
    if (Number.isNaN(col)) return;
    let a = lo, b = hi;
    if (!Number.isNaN(join)) {
      if (join < a) a = join;
      if (join > b) b = join;
    }
    bar(col, a, b);
  };
  for (let k = 0; k < n; k += 2) {
    const val = buf[k + 1];
    if (Number.isNaN(val)) {
      done();
      col = join = last = NaN;
      continue;
    }
    const y = Y(val), c = Math.floor(X(buf[k]));
    if (c === col) {
      if (y < lo) lo = y;
      if (y > hi) hi = y;
    } else {
      done();
      join = last;
      if (!Number.isNaN(col) && c - col > 1) {
        // The line from the last value to this one, across the columns between.
        const at = (/** @type {number} */ x) => last + ((y - last) * (x - col)) / (c - col);
        for (let j = col + 1; j < c; j++) {
          const a = at(j - 0.5), b = at(j + 0.5);
          bar(j, Math.min(a, b), Math.max(a, b));
        }
        join = at(c - 0.5);
      }
      col = c;
      lo = hi = y;
    }
    last = y;
  }
  done();
}

/**
 * The usual time between two values of `s` (the median of the last few), for
 * telling a gap from the normal pace; `fallback` when it holds too few.
 * @param {{ count: number, time(k: number): number }} s @param {number} [fallback]
 */
export function pace(s, fallback = 1000) {
  const n = Math.min(s.count - 1, 15);
  if (n < 1) return fallback;
  const steps = [];
  for (let k = s.count - n; k < s.count; k++) steps.push(s.time(k) - s.time(k - 1));
  steps.sort((a, b) => a - b);
  return steps[steps.length >> 1] || fallback;
}

/**
 * Round steps for an axis from `lo` to `hi`, at most `count` of them: the
 * bounds widened to whole steps, the step, and each mark. A flat range is
 * widened around its value.
 * @param {number} lo @param {number} hi @param {number} [count]
 */
export function niceTicks(lo, hi, count = 5) {
  if (!Number.isFinite(lo) || !Number.isFinite(hi)) return { lo: 0, hi: 1, step: 0.25, ticks: [0, 0.25, 0.5, 0.75, 1] };
  if (hi < lo) [lo, hi] = [hi, lo];
  if (hi === lo) {
    const pad = Math.abs(lo) * 0.05 || 1;
    lo -= pad;
    hi += pad;
  }
  const raw = (hi - lo) / Math.max(1, count);
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * mag).find((x) => x >= raw) ?? 10 * mag;
  // Rounded to 12 digits: 0.8 + 3 × 0.2 is 1.4, not 1.4000000000000001.
  const round = (/** @type {number} */ v) => (Math.abs(v) < step * 1e-9 ? 0 : Number(v.toPrecision(12)));
  const a = round(Math.floor(lo / step + 1e-9) * step);
  const b = round(Math.ceil(hi / step - 1e-9) * step);
  const ticks = [];
  for (let k = 0; a + k * step <= b + step * 1e-6 && k < 100; k++) ticks.push(round(a + k * step));
  return { lo: a, hi: b, step, ticks };
}

/** A stretch of time without a value. @typedef {{ from: number, to: number }} Stretch */

/**
 * Where none of the series has a value between `from` and `to` (ms): a value
 * counts for half its series' usual pace on each side, and two values up to
 * three of them apart belong together (as the line does, decimate()). A series
 * that holds nothing counts as empty all along; without series there is nothing
 * to miss.
 * @param {{ count: number, at(k: number): number, time(k: number): number, lower(t: number): number }[]} list
 * @param {number} from @param {number} to
 * @returns {Stretch[]} Oldest first.
 */
export function emptyStretches(list, from, to) {
  /** @type {Stretch[] | null} */
  let all = null;
  for (const s of list) {
    const step = pace(s), half = step / 2, gap = step * 3;
    /** @type {Stretch[]} */
    const own = [];
    let last = NaN, broken = false;
    for (let k = Math.max(0, s.lower(from) - 1); k < s.count; k++) {
      const t = s.time(k);
      if (Number.isNaN(s.at(k))) { broken = true; continue; }
      // From here on nothing in view is missing.
      if (t - half > to) break;
      if (Number.isNaN(last)) { if (t - half > from) own.push({ from, to: t - half }); }
      else if ((broken || t - last > gap) && t - last > step * 1.5 && t - half > from) own.push({ from: Math.max(from, last + half), to: t - half });
      last = t;
      broken = false;
    }
    if (Number.isNaN(last)) own.push({ from, to });
    else if (to - last > (broken ? step * 1.5 : gap)) own.push({ from: Math.max(from, last + half), to });
    all = all ? overlap(all, own) : own;
    if (!all.length) break;
  }
  return all ?? [];
}

/** What two lists of stretches share. @param {Stretch[]} a @param {Stretch[]} b */
function overlap(a, b) {
  /** @type {Stretch[]} */
  const out = [];
  for (let i = 0, j = 0; i < a.length && j < b.length;) {
    const from = Math.max(a[i].from, b[j].from), to = Math.min(a[i].to, b[j].to);
    if (to > from) out.push({ from, to });
    if (a[i].to < b[j].to) i++; else j++;
  }
  return out;
}

/** The words of the time axis. */
const tr = messages('shell.time', {
  now: 'now',
  s: '−{n} s',
  min: '−{n} min',
  h: '−{n} h',
  d: '−{n} d',
});

const SECOND = 1000, MINUTE = 60 * SECOND, HOUR = 60 * MINUTE, DAY = 24 * HOUR;
const TIME_STEPS = [
  SECOND, 2 * SECOND, 5 * SECOND, 10 * SECOND, 15 * SECOND, 30 * SECOND,
  MINUTE, 2 * MINUTE, 5 * MINUTE, 10 * MINUTE, 15 * MINUTE, 30 * MINUTE,
  HOUR, 2 * HOUR, 3 * HOUR, 6 * HOUR, 12 * HOUR,
  DAY, 2 * DAY, 3 * DAY, 5 * DAY, 7 * DAY, 10 * DAY, 14 * DAY,
];

/**
 * Marks for a time axis from `from` to `to` (ms), at most `count`: a round step
 * (a minute, five, an hour…) and the marks on it. With `end` they count back
 * from `to`, the newest time ("now", "−5 min"); else they sit on whole steps of
 * the local clock (`offset`: the time zone's minutes east, for tests).
 * Counting back, a mark is read in minutes past two minutes, in hours past two
 * hours and in days past two days (timeLabel), so the step is at least a
 * minute, half an hour or half a day there: no two marks read the same. Marks
 * days apart sit on the local midnights, also where the clock was changed
 * between them.
 * @param {number} from @param {number} to @param {number} [count]
 * @param {{ end?: boolean, offset?: number }} [opts]
 */
export function timeTicks(from, to, count = 5, { end = false, offset } = {}) {
  const span = Math.max(1, to - from);
  const least = !end ? 0 : span > 2 * DAY ? DAY / 2 : span > 2 * HOUR ? HOUR / 2 : span > 2 * MINUTE ? MINUTE : 0;
  const step = TIME_STEPS.find((x) => x >= least && span / x <= Math.max(1, count)) ?? Math.ceil(span / count / DAY) * DAY;
  const ticks = [];
  if (end) {
    for (let t = to; t >= from - 1e-6 && ticks.length < 100; t -= step) ticks.unshift(t);
  } else {
    const shift = (offset ?? -new Date(to || 0).getTimezoneOffset()) * MINUTE;
    const midnights = step >= DAY && offset === undefined;
    let t = Math.ceil((from + shift) / step) * step - shift;
    for (; t <= to && ticks.length < 100; t += step) {
      const at = midnights ? new Date(t + DAY / 2).setHours(0, 0, 0, 0) : t;
      if (at >= from && at <= to) ticks.push(at);
    }
  }
  return { step, ticks };
}

/** The days written last, by language: an axis asks for the same few at every drawing. @type {Map<string, string>} */
const days = new Map();

/** A day as the language writes it, short: "13 Dec", "13. Dez.". @param {Date} d */
function dayLabel(d) {
  const key = `${language()} ${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
  let text = days.get(key);
  if (text === undefined) {
    if (days.size > 200) days.clear();
    text = formatDate(d, { day: 'numeric', month: 'short' });
    days.set(key, text);
  }
  return text;
}

/**
 * How a time on an axis reads: counting back from the newest ("now",
 * "−30 s", "−10 min", "−2 h") or as the clock showed it ("19:40", "19:40:30";
 * "13 Dec" for a step of a day or more).
 * @param {number} t @param {{ end?: number, step?: number }} [opts]  `end`: the
 *   newest time, to count back from; `step`: the axis's step, for the seconds.
 */
export function timeLabel(t, { end, step = MINUTE } = {}) {
  if (end !== undefined) {
    const back = Math.round((end - t) / SECOND);
    if (back <= 0) return tr('now');
    if (back < 120 && step < MINUTE) return tr('s', { n: back });
    if (back < 2 * 3600 && step < HOUR) return tr('min', { n: Math.round(back / 60) });
    if (back < 2 * 86400 && step < DAY) return tr('h', { n: formatNumber(+(back / 3600).toFixed(1)) });
    return tr('d', { n: formatNumber(+(back / 86400).toFixed(1)) });
  }
  const d = new Date(t);
  const two = (/** @type {number} */ x) => String(x).padStart(2, '0');
  if (step >= DAY) return dayLabel(d);
  return step < MINUTE ? `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}` : `${two(d.getHours())}:${two(d.getMinutes())}`;
}

/**
 * How a mark of a time axis reads (timeLabel): counting back from `end` when
 * given, else on the clock, where a new day's midnight reads as its date, so
 * marks a day apart are told apart.
 * @param {number} t @param {number} step @param {number} [end]
 */
export function markLabel(t, step, end) {
  if (end !== undefined) return timeLabel(t, { end, step });
  const d = new Date(t);
  const midnight = step >= MINUTE && d.getHours() === 0 && d.getMinutes() === 0;
  return timeLabel(t, { step: midnight ? DAY : step });
}
