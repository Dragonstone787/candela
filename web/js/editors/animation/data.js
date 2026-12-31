// @ts-check
// What the animation editor shows besides the animation itself, loaded once and
// shared by every editor on the page: the motions (`GET /api/effects`), the presets
// with the user's own animations and areas (`GET /api/lighting/animations`), and the
// user's devices as pieces to draw on (lib/anim-cells.js).

import { signal } from '../../base/lit.js';
import { api, apiMaybe, loadDevices, loadLayout, store } from '../../core.js';
import { getDrawing } from '../../drawings.js';
import { motionsOf } from '../../lib/animations.js';
import { piecesOf, plainPieces } from '../../lib/anim-cells.js';
import { saveMerged } from '../../lib/list-change.js';
import { isObj } from '../../lib/util.js';

/** @typedef {import('../../lib/animations.js').Motion} Motion */
/** @typedef {import('../../lib/anim-cells.js').Piece} Piece */
/** @typedef {{ id: string, group: string, name: string, animation: any }} Preset */
/** @typedef {{ id: string, name: string, animation: any }} Own */
/** @typedef {{ id: string, name: string, area: any[] }} OwnArea */

/** The motions; the drawing's own until the service answers. */
export const motions = signal(/** @type {Motion[]} */ (motionsOf(null)));
/** The library. */
export const library = signal(/** @type {{ presets: Preset[], own: Own[], areas: OwnArea[] }} */ ({ presets: [], own: [], areas: [] }));
/** The devices to draw on: plain ones until the user's are known. */
export const pieces = signal(/** @type {Piece[]} */ (plainPieces()));
/** Whether the pieces are the user's own. */
export const ownPieces = signal(false);

let loaded = /** @type {Promise<void> | null} */ (null);

/** Loads what isn't loaded yet; `again` reads it anew (another window may have changed the library). @param {boolean} [again] */
export function loadEditorData(again = false) {
  if (loaded && !again) return loaded;
  loaded = Promise.all([loadMotions(), loadLibrary(), loadPieces()]).then(() => {});
  return loaded;
}

async function loadMotions() {
  try { motions.value = motionsOf(await apiMaybe('/api/effects')); } catch { /* the drawing's own stay */ }
}

/** @param {any} d */
const libraryOf = (d) => ({
  presets: Array.isArray(d?.presets) ? d.presets.filter((/** @type {any} */ p) => isObj(p) && isObj(p.animation)) : [],
  own: Array.isArray(d?.own) ? d.own.filter((/** @type {any} */ p) => isObj(p) && isObj(p.animation)) : [],
  areas: Array.isArray(d?.areas) ? d.areas.filter((/** @type {any} */ p) => isObj(p) && Array.isArray(p.area)) : [],
});

export async function loadLibrary() {
  try { library.value = libraryOf(await apiMaybe('/api/lighting/animations')); } catch { /* none */ }
}

async function loadPieces() {
  try {
    const [devices, layout] = await Promise.all([loadDevices(), loadLayout()]);
    const placed = Array.isArray(layout?.devices) ? layout.devices.filter((/** @type {any} */ d) => (d?.led_count ?? 0) > 0) : [];
    if (!placed.length) return;
    const drawings = new Map();
    await Promise.all(placed.map(async (/** @type {any} */ d) => { drawings.set(d.id, await getDrawing(d.id).catch(() => null)); }));
    const got = piecesOf({ devices: devices || store.devices || [], layout, drawings });
    if (got.length) { pieces.value = got; ownPieces.value = true; }
  } catch { /* plain ones stay */ }
}

/** A new id for an own animation or area. @param {{ id: string }[]} taken @param {string} prefix */
export function freeId(taken, prefix) {
  for (let n = taken.length + 1; ; n++) { const id = `${prefix}${n.toString(36)}${Math.random().toString(36).slice(2, 5)}`; if (!taken.some((x) => x.id === id)) return id; }
}

/**
 * Changes the user's own animations or areas: reads them again first, so that a change
 * made meanwhile in another window stays (lib/list-change.js).
 * @param {(now: { own: Own[], areas: OwnArea[] }) => { own?: Own[], areas?: OwnArea[] }} change
 */
export async function changeLibrary(change) {
  const { next } = await saveMerged({
    read: () => api.get('/api/lighting/animations'),
    merge: (now) => { const lib = libraryOf(now); return { own: lib.own, areas: lib.areas, ...change(lib) }; },
    write: (body) => api.put('/api/lighting/animations', body),
  });
  library.value = libraryOf(next);
  return library.value;
}
