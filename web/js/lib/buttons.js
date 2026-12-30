// @ts-check
// The numbered buttons of a stick, a gamepad, pedals or a Stream Deck (`GET /api/keyboards`,
// `controllers`) as keys to draw with <cd-keymap> (no DOM). Where a stick has its buttons
// no device tells, so they stand in rows by their numbers; a Stream Deck's stand as they do
// on it, its knobs under them. A hat's four directions stand around its middle.

import { framed } from './board.js';
import { deviceOf, keyWord } from './hotkey.js';

/** @typedef {import('./board.js').Board} Board @typedef {import('./board.js').BoardKey} BoardKey */
/**
 * One of them. `id`: the tag its buttons have in a hotkey; `kind`: `stick`, `gamepad`,
 * `controller`, `pedals` or `deck`; `columns`: a Stream Deck's keys side by side.
 * @typedef {{ id: string, name: string, kind: string, keys: string[], columns?: number }} Controller
 */

/** Room between the buttons and what stands under them, in keys. */
const GAP = 0.4;
/** A hat's directions around its middle. @type {Record<string, [number, number]>} */
const AROUND = { Up: [1, 0], Left: [0, 1], Right: [2, 1], Down: [1, 2] };

/**
 * The drawing of its buttons. Its keys have the names hotkeys have for them as `own`.
 * @param {Controller} device @param {number} most  As many buttons stand side by side at most, where the device doesn't say.
 * @returns {Board}
 */
export function buttonBoard(device, most) {
  /** @param {string} id @param {number} x @param {number} y @param {Partial<BoardKey>} [more] @returns {BoardKey} */
  const key = (id, x, y, more) => ({ id, code: '', name: keyWord(id), label: '', own: `${id}@${device.id}`, x, y, w: 1, h: 1, ...more });
  const numbers = device.keys.map((k) => /^Button(\d+)$/.exec(k)?.[1]).filter((n) => n != null).map(Number);
  const columns = device.columns || most;
  const whole = Math.floor(numbers.length / columns) * columns;
  /** The Neo's two touch points, one at each end under its keys. */
  const ends = device.kind === 'deck' && numbers.length - whole === 2 && columns > 2;
  const keys = numbers.map((n, i) => key(`Button${n}`, ends && i === whole + 1 ? columns - 1 : i % columns, Math.floor(i / columns), { label: String(n) }));
  let y = numbers.length ? Math.ceil(numbers.length / columns) + GAP : 0;

  const dials = [...new Set(device.keys.map((k) => /^Dial(\d+)/.exec(k)?.[1]).filter((n) => n != null))];
  dials.forEach((n, i) => {
    const own = (/** @type {string} */ what) => `Dial${n}${what}@${device.id}`;
    keys.push(key(`Dial${n}Press`, i, y, { id: `Dial${n}`, label: String(n), round: true, turns: [own('Left'), own('Right')] }));
  });
  if (dials.length) y += 1 + GAP;

  const hats = [...new Set(device.keys.map((k) => /^Hat(\d+)/.exec(k)?.[1]).filter((n) => n != null))];
  const inRow = Math.max(1, Math.floor((most + GAP) / (3 + GAP)));
  hats.forEach((n, i) => {
    const [x0, y0] = [(i % inRow) * (3 + GAP), y + Math.floor(i / inRow) * (3 + GAP)];
    for (const [way, [x, dy]] of Object.entries(AROUND)) keys.push(key(`Hat${n}${way}`, x0 + x, y0 + dy, { label: keyWord(way) }));
  });
  return framed(keys);
}

/**
 * The keys of the drawing that are held, by the names the service has for them.
 * @param {string[]} down @param {string} device  Its tag.
 */
export const heldOn = (down, device) => down.filter((k) => deviceOf(k) === device).map((k) => k.split('@')[0].replace(/^(Dial\d+).*/, '$1'));
