// @ts-check
// Small pure helpers (no DOM): numbers, objects, ids, debouncing.

export const TAU = Math.PI * 2;
/** @param {number} v @param {number} lo @param {number} hi */
export const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
/**
 * A plain object (not null, not a list).
 * @param {unknown} v
 * @returns {v is Record<string, any>}
 */
export const isObj = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
/**
 * A deep copy of JSON data.
 * @template T
 * @param {T} v
 * @returns {T}
 */
export const clone = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
export const enc = encodeURIComponent;
/**
 * `v` if it is a finite number, else `fallback`.
 * @param {unknown} v
 * @param {number} [fallback]
 * @returns {number}
 */
export const num = (v, fallback = 0) => (typeof v === 'number' && Number.isFinite(v) ? v : fallback);
/** The remainder of v / m with the sign of m. @param {number} v @param {number} m */
export const mod = (v, m) => ((v % m) + m) % m;
let uidCounter = 0;
/** A new id for this page (DOM ids, radio groups). @param {string} [prefix] */
export const uid = (prefix = 'u') => `${prefix}${++uidCounter}`;

/**
 * `fn` once `ms` have passed since the last call (with that call's arguments).
 * flush() runs a pending call now, cancel() drops it, pending() tells.
 * @template {any[]} A
 * @param {(...args: A) => void} fn
 * @param {number} ms
 */
export function debounce(fn, ms) {
  let timer = 0;
  /** @type {A | null} */
  let args = null;
  const run = () => { timer = 0; const a = args; args = null; fn(...a); };
  /** @param {A} a */
  const d = (...a) => { args = a; clearTimeout(timer); timer = setTimeout(run, ms); };
  d.flush = () => { if (timer) { clearTimeout(timer); run(); } };
  d.cancel = () => { clearTimeout(timer); timer = 0; args = null; };
  d.pending = () => timer !== 0;
  return d;
}

/** Rounded to hundredths, for SVG path data. @param {number} v */
export const r2 = (v) => Math.round(v * 100) / 100;

/**
 * The wait before retry `attempt` (0, 1, 2, …): `base` ms, doubling each time, at
 * most `max` ms.
 * @param {number} attempt
 * @param {number} [base]
 * @param {number} [max]
 */
export const backoff = (attempt, base = 1000, max = 15000) => Math.min(max, base * 2 ** Math.max(0, attempt));

/**
 * Calls `onQuiet()` once when `heard()` hasn't been called for `ms` (looked at
 * every `every` ms), unless `stop()` came first. Time is the wall clock by
 * default, so a computer that slept meanwhile counts the sleep as quiet too.
 * @param {number} ms
 * @param {() => void} onQuiet
 * @param {{ every?: number, now?: () => number }} [opts]
 */
export function watchdog(ms, onQuiet, { every = 1000, now = () => Date.now() } = {}) {
  let last = now();
  /** @type {any} */
  let timer = setInterval(() => {
    if (now() - last < ms) return;
    stop();
    onQuiet();
  }, every);
  function stop() { clearInterval(timer); timer = 0; }
  return { heard() { last = now(); }, stop, running: () => timer !== 0 };
}
