// @ts-check
// What the Settings page reads from the service besides /api/settings (store.js):
// each answer once, as a signal, however many rows show it, and only while a row
// or a sheet that shows it is in the page (board.js). The board asks once
// when it opens; a source asks again and again only where it says so (`every`)
// and, for one only a sheet watches as it changes, while that sheet is open
// (`.live`).

import { computed, signal } from '../../base/lit.js';

/**
 * @template T
 * @typedef {object} SourceOptions
 * @property {(value: T) => number} [every]  When to ask again, in ms after an answer; 0 for never.
 * @property {number | ((failures: number) => number)} [retry]  When to ask again after a failure (the first, second… in a row from 0), in ms; 0 for never. A service without the route isn't asked again.
 * @property {boolean} [liveOnly]  Asked again only while something that watches it live shows.
 * @property {() => boolean} [when]  Whether to ask at all (not on another computer).
 * @property {(value: T) => void} [seen]  Told about each answer.
 */

/** @template T */
export class Source {
  #load;
  #o;
  #users = 0;
  #live = 0;
  #timer = 0;
  /** Counts the answers asked for and set, so an older one never replaces a newer. */
  #turn = 0;
  /** Failures in a row. */
  #failures = 0;

  /** The last answer; undefined until there is one. */
  #value = signal(/** @type {T | undefined} */ (undefined));
  /** Why the last ask failed; null once it works. */
  #error = signal(/** @type {{ message: string, missing: boolean, status: number, demo?: boolean } | null} */ (null));

  /** @param {() => Promise<T>} load @param {SourceOptions<T>} [o] */
  constructor(load, o = {}) {
    this.#load = load;
    this.#o = o;
    /** Watched as it changes: what a sheet uses. */
    this.live = /** @type {{ source: Source<T>, live: true }} */ ({ source: this, live: true });
    /** "missing" from a service too old for it, else the error's words, '' without one. */
    this.failed = computed(() => (!this.#error.value ? '' : this.#error.value.missing ? 'missing' : this.#error.value.message));
    /** The failure is the demo's own refusal (`demo` in the answer): said calmly, in its own words. */
    this.refused = computed(() => !!this.#error.value?.demo);
  }

  get value() { return this.#value.value; }

  /** The last answer without watching it. */
  peek() { return this.#value.peek(); }

  /** A newer answer than one still on its way (what a change gave back). @param {T} v */
  set(v) {
    this.#turn++;
    this.#value.value = v;
    this.#error.value = null;
    if (this.#users) this.#again(v);
  }

  /** Asks now, and again as the source says. */
  async refresh() {
    clearTimeout(this.#timer);
    if (this.#o.when && !this.#o.when()) return;
    const turn = ++this.#turn;
    try {
      const v = await this.#load();
      if (turn !== this.#turn) return;
      this.#value.value = v;
      this.#error.value = null;
      this.#failures = 0;
      this.#o.seen?.(v);
      this.#again(v);
    } catch (e) {
      if (turn !== this.#turn) return;
      const err = /** @type {any} */ (e);
      this.#error.value = { message: String(err?.message ?? err), missing: !!err?.missing, status: Number(err?.status) || 0, demo: err?.data?.demo === true };
      const { retry: again = 0 } = this.#o;
      const retry = typeof again === 'function' ? again(this.#failures++) : again;
      if (retry && !err?.missing && err?.status !== 403 && this.#users) this.#later(retry);
    }
  }

  /** @param {T} v */
  #again(v) {
    clearTimeout(this.#timer);
    if (!this.#users || (this.#o.liveOnly && !this.#live)) return;
    const ms = this.#o.every?.(v) ?? 0;
    if (ms) this.#later(ms);
  }

  /** @param {number} ms */
  #later(ms) {
    clearTimeout(this.#timer);
    this.#timer = window.setTimeout(() => {
      // A hidden window asks for nothing; it asks once it shows again.
      if (document.hidden) document.addEventListener('visibilitychange', () => { if (this.#users) this.refresh(); }, { once: true });
      else this.refresh();
    }, ms);
  }

  /**
   * Something that shows it is in the page, until `life` ends.
   * @param {AbortSignal} life @param {boolean} [live]
   */
  use(life, live = false) {
    if (life.aborted) return;
    this.#users++;
    if (live) this.#live++;
    if (this.#users === 1 || (live && this.#live === 1)) this.refresh();
    life.addEventListener('abort', () => {
      this.#users--;
      if (live) this.#live--;
      if (!this.#users) {
        clearTimeout(this.#timer);
        // What is on its way comes too late.
        this.#turn++;
      }
    }, { once: true });
  }
}
