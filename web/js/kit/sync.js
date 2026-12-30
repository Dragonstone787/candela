// @ts-check
// Graphs and timelines that show the same stretch of time share a cursor and a
// view: the time the pointer or the keys point at, and the stretch shown after
// zooming or panning. Elements with the same `sync` name share them; one
// without a name has a group of its own.

import { signal } from '../base/lit.js';

/** A stretch of time, in ms since 1970. @typedef {{ from: number, to: number }} View */

/**
 * What a group shares: `cursor`, the time pointed at (null: none), and `view`,
 * the stretch of time shown (null: each element's own default, which follows
 * the time when it is live).
 * @typedef {{
 *   cursor: import('../base/lit.js').Signal<number | null>,
 *   view: import('../base/lit.js').Signal<View | null>,
 *   members: number,
 * }} Group
 */

/** @type {Map<string, Group>} */
const groups = new Map();

const make = () => /** @type {Group} */ ({ cursor: signal(null), view: signal(null), members: 0 });

/**
 * The group of `name` (a new one of its own without a name), for as long as
 * `life` lasts; a named group is forgotten when its last member leaves.
 * @param {string} name @param {AbortSignal} life
 * @returns {Group}
 */
export function joinGroup(name, life) {
  if (!name) return make();
  let g = groups.get(name);
  if (!g) groups.set(name, (g = make()));
  g.members++;
  const group = g;
  life.addEventListener('abort', () => {
    group.members--;
    if (group.members <= 0 && groups.get(name) === group) groups.delete(name);
  }, { once: true });
  return group;
}
