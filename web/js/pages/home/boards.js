// @ts-check
// Home's saved dashboards (docs/develop/website.md, "Home"): `GET /api/dashboards`
// once Home opens, again when another page or phone saved them (the live
// `dashboards` message, and when the live connection opens again), and `PUT` to
// save them all at once: read again right before, with only the page's change put
// in, so a dashboard made meanwhile on the phone stays. An older service without
// them leaves only the automatic Overview, which can't be edited.

import { api, on } from '../../core.js';
import { signal } from '../../base/lit.js';
import { isObj } from '../../lib/util.js';
import { mergeList, saveMerged } from '../../lib/list-change.js';
import { DASHBOARD_VERSION, tidyBoards } from './model.js';

/** @typedef {import('./model.js').Dashboard} Dashboard */

/**
 * The dashboards as the service keeps them (the Overview first), whether they
 * have loaded, and whether this service keeps them at all.
 * @type {import('../../base/lit.js').Signal<{ list: Dashboard[], loaded: boolean, supported: boolean }>}
 */
export const boards = signal({ list: [], loaded: false, supported: false });

/** @type {Promise<void> | null} */
let loading = null;
let following = false;

/** Takes the service's answer. @param {any} d */
function take(d) {
  const list = tidyBoards(Array.isArray(d?.dashboards) ? d.dashboards : []);
  boards.value = { list, loaded: true, supported: true };
}

/** Reads the dashboards (one request at a time); follows changes from then on. */
export function loadBoards() {
  if (!following) {
    following = true;
    on('live-dashboards', () => { loadBoards(); });
    on('reconnected', () => { loadBoards(); });
  }
  loading ??= api.get('/api/dashboards').then(take, () => {
    if (!boards.value.loaded) boards.value = { list: [], loaded: true, supported: false };
  }).finally(() => { loading = null; });
  return loading;
}

/** A dashboard's key: its id. @param {any} d */
const byId = (d) => String(d?.id ?? '');

/**
 * Saves the change from `from` (the dashboards as the page had them) to `list`
 * into the dashboards as the service has them now; the others stay as they are
 * there. The page shows `list` at once, and as the service answered once it
 * has. Rejects (and shows the ones before again) when the service refuses them.
 * @param {Dashboard[]} list @param {Dashboard[]} from
 */
export async function saveBoards(list, from) {
  const before = boards.value;
  boards.value = { ...before, list: tidyBoards(list) };
  try {
    const { next, answer: d } = await saveMerged({
      read: () => api.get('/api/dashboards'),
      merge: (now) => mergeList(from, list, tidyBoards(Array.isArray(now?.dashboards) ? now.dashboards : []), byId),
      write: (dashboards) => api.put('/api/dashboards', { version: DASHBOARD_VERSION, dashboards }),
    });
    if (isObj(d)) take(d);
    else boards.value = { ...boards.value, list: tidyBoards(next) };
  } catch (e) {
    boards.value = before;
    throw e;
  }
}
