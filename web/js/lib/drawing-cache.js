// @ts-check
// The drawing cache: one drawing per device and shape, asked of the service once
// (no DOM; drawings.js gives it the service and the drawing makers).

/**
 * @typedef {object} DrawingSource
 * @property {(id: string) => { dev: any, lcd: any }} lookup  The device (or, for
 *   screens without a lighting device, the LCD) with this id, or nulls.
 * @property {(dev: any, lcd: any) => string} signature  What the drawing depends
 *   on: a new signature means a new drawing.
 * @property {{ get(): boolean | null, set(v: boolean): void }} feature  Whether
 *   this service build has drawings: true or false once known, null before.
 * @property {(id: string, dev: any) => Promise<any>} fetch  Asks the service for
 *   the drawing (null when its answer is unusable); rejects with `missing` set
 *   when the endpoint doesn't exist.
 * @property {(dev: any) => any} generic  A drawing made from the zones.
 * @property {(lcd: any) => any} screen  The drawing of a screen.
 */

/**
 * Drawings by device id. `get` never rejects: without the service's drawing it
 * gives the generic one.
 *
 * Whether the service has drawings at all (older builds don't) is found out by
 * the first request; requests for other devices that come meanwhile wait for its
 * answer instead of asking too. They wait once: when the first request settles
 * nothing (an error other than "missing", such as a lost connection) they ask on
 * their own, so a request never ends up waiting for itself.
 *
 * @param {DrawingSource} src
 */
export function createDrawingCache(src) {
  /** @type {Map<string, { sig: string, promise: Promise<any>, data: any }>} */
  const cache = new Map();
  /** The request finding out whether drawings exist, until it settles. */
  /** @type {{ id: string, settled: Promise<void> } | null} */
  let probe = null;

  /**
   * @param {string} id
   * @param {{ force?: boolean, waited?: boolean }} [opts]
   * @returns {Promise<any>}
   */
  function get(id, { force = false, waited = false } = {}) {
    const { dev, lcd } = src.lookup(id);
    const sig = src.signature(dev, lcd);
    const c = cache.get(id);
    if (c && !force && c.sig === sig) return c.promise;
    // Unknown yet (the device list hasn't arrived): don't remember anything.
    if (!dev && !lcd) return Promise.resolve(null);
    let promise;
    // A request that failed for another reason than "missing" (the service restarting):
    // its plain drawing is shown, and forgotten so the next look asks again.
    let failed = false;
    const known = src.feature.get();
    if (lcd) promise = Promise.resolve(src.screen(lcd));
    else if (known === false) promise = Promise.resolve(src.generic(dev));
    else if (known === null && probe && probe.id !== id && !waited) {
      promise = probe.settled.then(() => get(id, { force: true, waited: true }));
    } else {
      promise = src.fetch(id, dev).then((d) => {
        if (src.feature.get() !== true) src.feature.set(true);
        return d || src.generic(dev);
      }, (e) => {
        if (e?.missing) src.feature.set(false);
        else failed = true;
        return src.generic(dev);
      });
      if (known === null && !probe) {
        const mine = { id, settled: promise.then(() => { if (probe === mine) probe = null; }) };
        probe = mine;
      }
    }
    const entry = { sig, promise, data: null };
    promise.then((d) => {
      if (!failed) entry.data = d;
      else if (cache.get(id) === entry) cache.delete(id);
    });
    cache.set(id, entry);
    return promise;
  }

  return {
    get,
    /** The drawing if it has arrived, else null. @param {string} id */
    cached: (id) => cache.get(id)?.data || null,
    /** Forgets a drawing, so the next `get` asks again. @param {string} id */
    forget: (id) => { cache.delete(id); },
  };
}
