// @ts-check
// Areas (contract section 2): the ready-made ones the editor offers as chips, which
// of them fit the user's devices, several chosen at once as one area, and back from
// an area to the chips it is made of. No DOM.

import { isObj } from './util.js';
import { KEY_GROUPS } from './key-places.js';

/**
 * A ready-made area: its id, the parts it adds, and what it needs to make sense:
 * a device of one of `kinds` (`keys`: a keyboard whose keys have names).
 * @typedef {{ id: string, parts: any[], needs: string[], keys?: boolean }} Ready
 */

/** @type {Ready[]} */
export const READY = [
  { id: 'keyboard', parts: [{ kinds: ['keyboard'] }], needs: ['keyboard'] },
  { id: 'wasd', parts: [{ keys: KEY_GROUPS.wasd }], needs: ['keyboard'], keys: true },
  { id: 'arrows', parts: [{ keys: KEY_GROUPS.arrows }], needs: ['keyboard'], keys: true },
  { id: 'fkeys', parts: [{ keys: KEY_GROUPS.fkeys }], needs: ['keyboard'], keys: true },
  { id: 'numbers', parts: [{ keys: KEY_GROUPS.numbers }], needs: ['keyboard'], keys: true },
  { id: 'numpad', parts: [{ keys: KEY_GROUPS.numpad }], needs: ['keyboard'], keys: true },
  { id: 'letters', parts: [{ keys: KEY_GROUPS.letters }], needs: ['keyboard'], keys: true },
  { id: 'space', parts: [{ keys: KEY_GROUPS.space }], needs: ['keyboard'], keys: true },
  { id: 'left', parts: [{ kinds: ['keyboard'], box: [0, 0, 0.5, 1] }], needs: ['keyboard'] },
  { id: 'right', parts: [{ kinds: ['keyboard'], box: [0.5, 0, 1, 1] }], needs: ['keyboard'] },
  { id: 'mouse', parts: [{ kinds: ['mouse'] }], needs: ['mouse'] },
  { id: 'mousepad', parts: [{ kinds: ['mousepad'] }], needs: ['mousepad'] },
  { id: 'headset', parts: [{ kinds: ['headset'] }], needs: ['headset'] },
  { id: 'fans', parts: [{ kinds: ['fan', 'cooler'] }], needs: ['fan', 'cooler'] },
  { id: 'strips', parts: [{ kinds: ['led_strip'] }], needs: ['led_strip'] },
  { id: 'memory', parts: [{ kinds: ['memory'] }], needs: ['memory'] },
  { id: 'gpu', parts: [{ kinds: ['gpu'] }], needs: ['gpu'] },
  { id: 'motherboard', parts: [{ kinds: ['motherboard'] }], needs: ['motherboard'] },
];

/** The chips shown first; the others are behind "more". */
export const FIRST = ['keyboard', 'wasd', 'fkeys', 'mouse', 'fans', 'strips'];

const key = (/** @type {any} */ part) => JSON.stringify(Object.keys(part).sort().map((k) => [k, part[k]]));

/**
 * The ready-made areas that fit the devices: of a kind there is, key groups only with
 * a keyboard whose keys have names.
 * @param {{ kind: string, keys?: boolean }[]} devices
 * @returns {Ready[]}
 */
export function readyFor(devices) {
  const kinds = new Set(devices.map((d) => d.kind));
  const keys = devices.some((d) => d.kind === 'keyboard' && d.keys);
  return READY.filter((r) => r.needs.some((k) => kinds.has(k)) && (!r.keys || keys));
}

/** Whether an area is everything (none, or a part with nothing in it). @param {any} area */
export const isEverything = (area) => !Array.isArray(area) || !area.length || area.some((p) => isObj(p) && !Object.keys(p).length);

/**
 * Which ready-made areas an area is made of, and its parts that are none of them.
 * @param {any} area @returns {{ ids: string[], rest: any[] }}
 */
export function chipsOf(area) {
  if (isEverything(area)) return { ids: [], rest: [] };
  const parts = area.filter(isObj);
  const left = new Set(parts.map(key));
  const ids = [];
  for (const r of READY) {
    const ks = r.parts.map(key);
    if (ks.every((k) => left.has(k))) { ids.push(r.id); for (const k of ks) left.delete(k); }
  }
  return { ids, rest: parts.filter((p) => left.has(key(p))) };
}

/**
 * The area made of ready-made ones and other parts; none (everything) when empty.
 * At most 16 parts.
 * @param {string[]} ids @param {any[]} [rest] @returns {any[] | undefined}
 */
export function areaOf(ids, rest = []) {
  const parts = [...READY.filter((r) => ids.includes(r.id)).flatMap((r) => r.parts), ...rest];
  return parts.length ? parts.slice(0, 16) : undefined;
}

/** A chip switched on or off in an area. @param {any} area @param {string} id @param {boolean} on */
export function toggleChip(area, id, on) {
  const { ids, rest } = chipsOf(area);
  const next = on ? [...new Set([...ids, id])] : ids.filter((x) => x !== id);
  return areaOf(next, rest);
}

/** Whether two areas are the same. @param {any} a @param {any} b */
export const sameArea = (a, b) => (isEverything(a) && isEverything(b)) || (!isEverything(a) && !isEverything(b) && JSON.stringify(a.map(key).sort()) === JSON.stringify(b.map(key).sort()));

/**
 * Whether a light is in an area (contract section 2): in any of its parts, where all a
 * part gives holds. `box` is on the light's place in its device, 0 to 1.
 * @param {{ x: number, y: number, device?: string, kind?: string, key?: string | null, led?: number }} light @param {any} area
 */
export function inArea(light, area) {
  if (isEverything(area)) return true;
  return area.some((/** @type {any} */ p) => isObj(p)
    && (!Array.isArray(p.keys) || (!!light.key && p.keys.includes(light.key)))
    && (!Array.isArray(p.kinds) || p.kinds.includes(String(light.kind)))
    && (!Array.isArray(p.devices) || p.devices.includes(String(light.device)))
    && (!Array.isArray(p.leds) || p.leds.some((/** @type {any} */ r) => Array.isArray(r) && (light.led ?? -1) >= r[0] && (light.led ?? -1) <= r[1]))
    && (!Array.isArray(p.box) || (light.x >= p.box[0] && light.y >= p.box[1] && light.x <= p.box[2] && light.y <= p.box[3])));
}
