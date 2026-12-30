// @ts-check
// A long stretch of the history, followed (no DOM), for the Monitor's graphs: the
// last hour, day, week or month of some readings. The
// whole stretch is asked for once; from then on only its end is (the step still
// running and what came after), at most every quarter of a minute and at least
// every minute, and a reading added later on its own. Zoomed in, the stretch in
// view is asked for in finer steps, with some room beside it for panning.
//
//   const range = new HistoryRange({ changed: () => render() });
//   range.show(7 * DAY, ['cpu.temp', 'gpu.temp'], 320);  // again whenever it changes
//   range.follow();                                      // now and then: asks what is due
//   range.zoom({ from, to }, 320);                       // null: not zoomed

import { MAX_ASKED, getHistory, joinAnswers } from './history.js';

/** @typedef {import('./history.js').HistoryAnswer} HistoryAnswer */

const SECOND = 1000, MINUTE = 60 * SECOND;
/** How often the end is asked for: every step, within these. */
const OFTEN = 15 * SECOND, SELDOM = MINUTE;
/** How long a zoom stays still before its finer steps are asked for. */
const SETTLED = 250;

/** @param {string[]} names */
function inParts(names) {
  const parts = [];
  for (let k = 0; k < names.length; k += MAX_ASKED) parts.push(names.slice(k, k + MAX_ASKED));
  return parts;
}

/**
 * Asks for readings in as many questions as it takes.
 * @param {string[]} names @param {Omit<import('./history.js').HistoryAsk, 'readings'>} ask @param {AbortSignal} signal
 * @returns {Promise<HistoryAnswer | null>} null: the service gave nothing to use.
 */
async function askAll(names, ask, signal) {
  const [first, ...rest] = inParts(names);
  const one = await getHistory({ readings: first, ...ask }, { signal });
  if (!Array.isArray(one?.t) || !(one.step_s > 0)) return null;
  // The others in the first one's steps, so they line up.
  const others = await Promise.all(rest.map((p) => getHistory({ readings: p, from: ask.from, to: ask.to, step: one.step_s }, { signal })));
  return others.reduce((a, b) => (Array.isArray(b?.t) && b.step_s === a.step_s ? joinAnswers(a, b) : a), one);
}

export class HistoryRange {
  /** What is asked for now (one question at a time). @type {AbortController | null} */
  #asking = null;
  /** @type {AbortController | null} */
  #zooming = null;
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  #settling;
  /** When the end is due again. */
  #due = 0;
  /** The names asked for so far (the service may know nothing of one). @type {Set<string>} */
  #asked = new Set();
  #points = 0;
  /** @type {string[]} */
  #names = [];
  /** @type {{ from: number, to: number } | null} */
  #view = null;
  /** The step the detail was asked in, in seconds (it may be coarser: no finer one was kept). */
  #wanted = 0;
  /** How many steps the view has room for. */
  #room = 0;

  /** @param {{ changed: () => void, now?: () => number }} opts  `changed`: something new came. */
  constructor({ changed, now = Date.now }) {
    this.changed = changed;
    this.now = now;
    /** The stretch's length in ms; 0: none is followed. */
    this.span = 0;
    /** The time it reaches to. */
    this.end = NaN;
    /** What the history has of it (null: not known yet). @type {HistoryAnswer | null} */
    this.answer = null;
    /** The stretch in view in finer steps, while zoomed in. @type {HistoryAnswer | null} */
    this.detail = null;
    /** Whether the whole stretch is still on its way. */
    this.loading = false;
  }

  /**
   * Follows the last `span` ms of these readings, in about `points` steps; 0
   * stops. The same again changes nothing, another span starts over, another
   * reading is asked for on its own.
   * @param {number} span @param {string[]} names @param {number} points
   */
  show(span, names, points) {
    if (span !== this.span) {
      this.stop();
      this.span = span;
      this.#points = points;
    }
    if (names.join('\n') !== this.#names.join('\n')) {
      this.#names = names;
      if (names.some((n) => !this.#asked.has(n))) this.#due = 0;
    }
    this.follow();
  }

  /** Forgets everything and gives up what is being asked. */
  stop() {
    this.#asking?.abort();
    this.#asking = null;
    this.span = 0;
    this.end = NaN;
    this.answer = null;
    this.loading = false;
    this.#asked = new Set();
    this.#due = 0;
    this.zoom(null, 0);
  }

  /** Asks for what is due: the whole stretch at first, then its end, and new readings. */
  async follow() {
    if (!this.span || !this.#names.length || this.#asking || this.now() < this.#due) return;
    const ctl = new AbortController();
    const { signal } = ctl;
    this.#asking = ctl;
    const names = this.#names;
    const fresh = names.filter((n) => !this.#asked.has(n));
    const now = this.now(), from = now - this.span;
    const have = this.answer;
    this.loading = !have;
    this.#due = now + SELDOM;
    try {
      const known = have ? names.filter((n) => this.#asked.has(n)) : [];
      const step = have ? have.step_s : 0;
      const [whole, end] = await Promise.all([
        fresh.length ? askAll(fresh, have ? { from: have.t[0] ?? from, to: now, step } : { from, to: now, points: this.#points }, signal) : null,
        // The step that was still running counts again: it has more values now.
        have && known.length ? askAll(known, { from: have.t.at(-1) ?? from, to: now, step }, signal) : null,
      ]);
      if (signal.aborted) return;
      if (have && [whole, end].some((a) => a && a.step_s !== step)) {
        // The service took other steps (the seconds asked for are gone): all of it again.
        this.answer = null;
        this.#asked = new Set();
        this.#due = 0;
      } else {
        const oldest = from - (step || whole?.step_s || 0) * SECOND;
        for (const a of [end, whole]) if (a) this.answer = this.answer ? joinAnswers(this.answer, a, oldest) : a;
        for (const n of fresh) this.#asked.add(n);
        this.end = now;
        // A reading that was wanted meanwhile is asked for at once.
        this.#due = this.#names.some((n) => !this.#asked.has(n)) ? 0 : now + Math.min(SELDOM, Math.max(OFTEN, (this.answer?.step_s ?? 0) * SECOND));
      }
    } catch { /* no history now: asked again when it is due */ } finally {
      if (this.#asking === ctl) {
        this.#asking = null;
        this.loading = false;
        this.changed();
        if (this.#view && (fresh.length || !have)) this.zoom(this.#view, this.#room);
      }
    }
  }

  /**
   * The stretch in view (null: all of it), and how many steps it has room for.
   * Finer steps are asked for once it stays still.
   * @param {{ from: number, to: number } | null} view @param {number} points
   */
  zoom(view, points) {
    this.#view = view;
    this.#room = points;
    clearTimeout(this.#settling);
    if (!view) {
      this.#zooming?.abort();
      this.#zooming = null;
      this.detail = null;
      return;
    }
    this.#settling = setTimeout(() => this.#refine(points), SETTLED);
  }

  /** Asks for the view in steps for its width, unless what there is does. @param {number} points */
  async #refine(points) {
    const v = this.#view, a = this.answer, d = this.detail;
    if (!v || !a || !this.#names.length) return;
    const span = v.to - v.from;
    const want = span / Math.max(1, points) / SECOND;
    /** Half again as long as wanted still looks the same. @param {number} step */
    const fine = (step) => step <= Math.max(1, want * 1.5);
    if (fine(a.step_s)) {
      this.detail = null;
      if (d) this.changed();
      return;
    }
    if (d && (fine(d.step_s) || this.#wanted <= want) && d.from <= v.from && d.to >= Math.min(v.to, this.end)
      && this.#names.every((n) => d.readings.some((r) => r.name === n))) return;
    this.#zooming?.abort();
    const ctl = new AbortController();
    this.#zooming = ctl;
    try {
      const from = Math.max(v.from - span / 2, this.end - this.span), to = Math.min(v.to + span / 2, this.now());
      const got = await askAll(this.#names, { from, to, points: Math.round((points * (to - from)) / span) }, ctl.signal);
      if (ctl.signal.aborted || !got) return;
      this.#wanted = want;
      // Past the seconds kept there is nothing finer than the minutes.
      this.detail = got.step_s < a.step_s ? { ...got, from, to } : null;
      this.changed();
    } catch { /* the coarse steps stay */ } finally {
      if (this.#zooming === ctl) this.#zooming = null;
    }
  }
}
