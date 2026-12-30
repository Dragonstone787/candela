// @ts-check
/**
 * Two windows, or the PC and the phone, that save the same list don't
 * overwrite each other. A page that writes a whole list (saved looks, the
 * automatic rules, screen layouts, dashboards, a game's reactions) reads it
 * again right before writing and puts only its own change into it: `saveMerged`
 * with `mergeList` (entries matched by their id or name) or `mergeMap` (an
 * object keyed by id, such as a profile's monitors). A window's writes go one
 * after the other, so each one reads what the one before wrote.
 *
 * The page's change is what differs between `before` (the list as the page had
 * it) and `after` (as the page wants it). For those entries the page wins, also
 * over a change made elsewhere meanwhile. Every other entry is taken as it is
 * now: one added elsewhere stays, one changed elsewhere keeps that change, one
 * deleted elsewhere stays deleted.
 *
 * Pure but for `saveMerged`, so it is tested without a service.
 */

/** @typedef {(entry: any) => string} KeyOf */

const same = (/** @type {unknown} */ a, /** @type {unknown} */ b) => JSON.stringify(a) === JSON.stringify(b);

/**
 * The entries with their keys; a key that comes again gets its count, so two
 * entries of one name are told apart by their order.
 * @param {any[] | null | undefined} list @param {KeyOf} key
 * @returns {[string, any][]}
 */
function keyed(list, key) {
  /** @type {Map<string, number>} */
  const seen = new Map();
  return (Array.isArray(list) ? list : []).map((x) => {
    const k = key(x);
    const n = seen.get(k) ?? 0;
    seen.set(k, n + 1);
    return [`${k}\u0000${n}`, x];
  });
}

/**
 * List `now` with the change from `before` to `after` put in. Entries keep the
 * order they have now; when the page moved entries, the page's order counts.
 * An entry the other list has besides goes before the entry it came before
 * there, or at the end.
 * @template T
 * @param {T[] | null | undefined} before @param {T[] | null | undefined} after @param {T[] | null | undefined} now
 * @param {KeyOf} key  An entry's id or name.
 * @returns {T[]}
 */
export function mergeList(before, after, now, key) {
  const B = keyed(before, key), A = keyed(after, key), N = keyed(now, key);
  const was = new Map(B), want = new Map(A), is = new Map(N);
  /** The entries the page added, changed or removed. */
  const mine = new Set();
  for (const [k, v] of A) if (!was.has(k) || !same(was.get(k), v)) mine.add(k);
  for (const [k] of B) if (!want.has(k)) mine.add(k);
  const kept = (/** @type {string} */ k) => (mine.has(k) ? want.has(k) : is.has(k));
  const ids = (/** @type {[string, any][]} */ list, /** @type {Map<string, any>} */ only) => list.map(([k]) => k).filter((k) => only.has(k));
  const moved = !same(ids(B, want), ids(A, was));
  const [lead, rest] = moved ? [A, N] : [N, A];
  const out = lead.map(([k]) => k).filter(kept);
  const placed = new Set(out);
  rest.forEach(([k], i) => {
    if (placed.has(k) || !kept(k)) return;
    let at = out.length;
    for (let j = i + 1; j < rest.length; j++) {
      const p = out.indexOf(rest[j][0]);
      if (p >= 0) { at = p; break; }
    }
    out.splice(at, 0, k);
    placed.add(k);
  });
  return out.map((k) => (mine.has(k) ? want.get(k) : is.get(k)));
}

/**
 * Object `now` (entries by id) with the change from `before` to `after` put in.
 * @template T
 * @param {Record<string, T> | null | undefined} before @param {Record<string, T> | null | undefined} after @param {Record<string, T> | null | undefined} now
 * @returns {Record<string, T>}
 */
export function mergeMap(before, after, now) {
  const was = before || {}, want = after || {};
  const out = { ...(now || {}) };
  for (const k of new Set([...Object.keys(was), ...Object.keys(want)])) {
    if (same(was[k], want[k])) continue;
    if (k in want) out[k] = want[k];
    else delete out[k];
  }
  return out;
}

/** The window's last write. @type {Promise<unknown>} */
let last = Promise.resolve();

/**
 * Reads what the service has now, puts the page's change into it (`merge`) and
 * writes that, after the window's writes before it. Resolves with what was
 * written and the service's answer; rejects when reading or writing failed.
 * `merge` and `write` must not wait for another `saveMerged`.
 * @template T, R
 * @param {{ read: () => Promise<T>, merge: (now: T) => T, write: (next: T) => Promise<R> }} o
 * @returns {Promise<{ next: T, answer: R }>}
 */
export function saveMerged({ read, merge, write }) {
  const run = async () => {
    const next = merge(await read());
    return { next, answer: await write(next) };
  };
  const p = last.then(run, run);
  last = p.catch(() => {});
  return p;
}

/** The key of an entry by its name. @param {any} x */
export const byName = (x) => String(x?.name ?? '');
