// @ts-check
// Scenes of profiles (no DOM): putting an editor's part into a whole profile.

import { isObj } from './util.js';

/**
 * A profile's scene (`GET /api/profiles/{name}`) with one editor's part replaced:
 * the linked layers and reactions (`{}`), the effects of one device
 * (`{ device: id }`) or of a device group (`{ group: id }`). `part` is what that
 * editor sends to its own endpoint; null removes a device's or group's effects
 * (the device follows the linked layers again). The rest of the profile is kept as
 * it is, so effects edited elsewhere survive.
 * @param {any} spec  The profile's scene as the service has it.
 * @param {{ device?: string, group?: string }} where
 * @param {Record<string, unknown> | null} part
 * @returns {Record<string, any>}
 */
export function profileWithPart(spec, where, part) {
  const base = isObj(spec) ? spec : {};
  const devices = isObj(base.devices) ? { ...base.devices } : {};
  const groups = isObj(base.groups) ? { ...base.groups } : {};
  if (where.device || where.group) {
    const map = where.device ? devices : groups;
    const id = /** @type {string} */ (where.device || where.group);
    if (part) map[id] = part; else delete map[id];
    return { ...base, devices, groups };
  }
  // The linked part never carries per-device or group scenes (see sceneBody()).
  const { devices: _d, groups: _g, ...linked } = isObj(part) ? part : {};
  return { ...linked, devices, groups };
}

/**
 * Where the Undo of a change to an editor's scene acts: on the scene the editor
 * shows while it edits the profile the change was made in (the same scene, or
 * that profile loaded again), else on the scene the change was made in, saved
 * straight into its profile (another profile runs now and the editor shows it).
 * Without a known profile it acts on what the editor shows.
 * @template S
 * @param {{ scene: S, profile: string | null }} made  The scene and profile of the change.
 * @param {{ scene: S, profile: string | null }} now  What the editor shows and edits now.
 * @returns {{ scene: S, into: string | null }}  `into`: the profile to save into, or
 *   null when the editor saves as usual.
 */
export function undoTarget(made, now) {
  if (!made.profile || made.profile === now.profile) return { scene: now.scene, into: null };
  return { scene: made.scene, into: made.profile };
}

/**
 * Puts `item` back into `list` at `at`, or as near as the list now allows.
 * @template T
 * @param {T[]} list
 * @param {number} at
 * @param {T} item
 * @returns {number} Where it went.
 */
export function putBack(list, at, item) {
  const k = Math.min(Math.max(0, at), list.length);
  list.splice(k, 0, item);
  return k;
}

/**
 * Takes `items` (these very objects) out of `list`.
 * @template T
 * @param {T[]} list
 * @param {T[]} items
 * @returns {number} The lowest place one of them had, or -1 when none was there
 *   (the list was loaded again meanwhile).
 */
export function takeOut(list, items) {
  const found = items.map((x) => list.indexOf(x)).filter((k) => k >= 0).sort((a, b) => b - a);
  for (const k of found) list.splice(k, 1);
  return found.length ? found[found.length - 1] : -1;
}
