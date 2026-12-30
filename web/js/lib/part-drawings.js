// @ts-check
// Small line drawings of the parts of a PC that readings come from, for
// <cd-device-art> (kit/device-art.js): plain ones, for parts that Candela has no
// drawing of their own for. They read at 40 px, so their lines all show at the
// lowest level of detail.

import { P } from './drawing.js';

/** @typedef {import('../kit/device-art.js').Drawing} Drawing */

const body = (/** @type {string} */ d) => ({ role: 'body', d, lod: 1 });
const line = (/** @type {string} */ d) => ({ role: 'outline', d, lod: 1 });
const fine = (/** @type {string} */ d) => ({ role: 'detail', d, lod: 1 });
const screen = (/** @type {string} */ d) => ({ role: 'screen', d, lod: 1 });
/** Short lines side by side. @param {number} n @param {(i: number) => string} f */
const row = (n, f) => Array.from({ length: n }, (_, i) => f(i)).join('');
/** A line through points. @param {number[][]} pts */
const path = (pts) => pts.map(([x, y], i) => `${i ? 'L' : 'M'}${x} ${y}`).join('');

/** The paths of each drawing, in a box of 60 by 44. @type {Record<string, () => { role: string, d: string, lod: number }[]>} */
const DRAW = {
  graphics_card: () => [body(P.rect(3, 11, 54, 23, 3)), line(P.circle(17, 22.5, 8)), line(P.circle(43, 22.5, 8)),
    fine(P.circle(17, 22.5, 2.5) + P.circle(43, 22.5, 2.5) + P.line(30, 15, 30, 30)), fine(P.line(10, 37, 34, 37))],
  processor: () => [fine(row(4, (i) => P.line(20 + i * 6.7, 3, 20 + i * 6.7, 41) + P.line(11, 12 + i * 6.7, 49, 12 + i * 6.7))),
    body(P.rect(14, 6, 32, 32, 3)), line(P.rect(21, 13, 18, 18, 2))],
  power: () => [body(P.rect(5, 7, 50, 30, 3)), line(P.circle(21, 22, 10)), fine(P.circle(21, 22, 4)), line(P.rect(38, 14, 11, 7, 1)), fine(P.line(38, 28, 49, 28))],
  cooling: () => [body(P.rect(3, 4, 54, 15, 2)), fine(row(8, (i) => P.line(9 + i * 6, 7, 9 + i * 6, 16))), line('M23 19V26M37 19V26'), body(P.circle(30, 32, 9)), line(P.circle(30, 32, 5))],
  fans: () => [body(P.rect(12, 4, 36, 36, 4)), line(P.circle(30, 22, 15)), fine(P.blades(30, 22, 4, 14, 7)), line(P.circle(30, 22, 4))],
  board: () => [body(P.rect(12, 3, 36, 38, 2)), line(P.rect(18, 9, 11, 11, 1)), line(P.line(36, 8, 36, 22) + P.line(40, 8, 40, 22)), line(P.line(18, 28, 40, 28) + P.line(18, 34, 40, 34))],
  memory: () => [body(P.rect(3, 13, 54, 17, 2)), line(row(5, (i) => P.rect(7.5 + i * 9.3, 17, 7, 8, 0.5))), fine(row(9, (i) => P.line(8 + i * 5.5, 30, 8 + i * 5.5, 33)))],
  storage: () => [body(P.rect(4, 14, 52, 16, 2)), line(P.rect(10, 18, 12, 8, 1) + P.rect(26, 18, 12, 8, 1)), fine(P.line(44, 18, 44, 26) + P.line(48, 18, 48, 26))],
  network: () => [body(P.rect(10, 18, 40, 20, 3)), line(P.rect(17, 25, 10, 8, 1)), fine(P.circle(36, 29, 1.5) + P.circle(43, 29, 1.5)), line('M18 18V6M42 18V6')],
  calculated: () => [body(P.rect(15, 3, 30, 38, 3)), screen(P.rect(20, 8, 20, 8, 1)), line(row(3, (i) => P.circle(22.5 + i * 7.5, 24, 1.8) + P.circle(22.5 + i * 7.5, 33, 1.8)))],
  sound: () => [body('M12 17H20L31 8V36L20 27H12Z'), line('M37 16Q42 22 37 28M43 11Q51 22 43 33')],
  frames: () => [body(P.rect(5, 4, 50, 30, 3)), line(path([[10, 26], [18, 18], [25, 22], [33, 12], [41, 17], [50, 10]])), line(P.line(22, 40, 38, 40))],
  game: () => [body('M17 11H43Q52 11 54 24T50 36Q46 38 41 30H19Q14 38 10 36T6 24T17 11Z'), line('M19 17V25M15 21H23'), line(P.circle(39, 18, 2) + P.circle(44, 23, 2))],
  device: () => [body(P.rect(8, 10, 44, 24, 4)), line(P.line(15, 22, 33, 22)), line(P.circle(43, 22, 3))],
  builtin: () => [body(P.rect(5, 4, 50, 30, 3)), line(P.line(11, 11, 25, 11) + P.line(11, 17, 21, 17) + P.line(11, 23, 25, 23)), line(P.line(22, 40, 38, 40))],
  other: () => [body(P.rect(8, 6, 44, 32, 3)), line(row(3, (i) => P.line(15, 14 + i * 8, 34, 14 + i * 8) + P.line(41, 14 + i * 8, 45, 14 + i * 8)))],
  rates: () => [body(P.circle(30, 22, 18)), line('M30 11V22L38 27')],
};
/** A power meter on a cable, where a power supply isn't meant. */
const METER = () => [line('M3 15H14M3 22H14M3 29H14M46 15H57M46 22H57M46 29H57'), body(P.rect(14, 6, 32, 32, 3)), screen(P.rect(19, 12, 22, 13, 1)), fine(P.line(21, 32, 39, 32))];

/** @type {Map<string, Drawing>} */
const made = new Map();

/**
 * The drawing of a kind of part (lib/reading-devices.js, DeviceKind); "meter" is a
 * power meter such as the WireView. The same object each time.
 * @param {string} kind @returns {Drawing}
 */
export function partDrawing(kind) {
  let d = made.get(kind);
  if (!d) {
    const draw = kind === 'meter' ? METER : DRAW[kind] ?? DRAW.other;
    made.set(kind, (d = { size_mm: [60, 44], paths: draw(), leds: [], screen: null }));
  }
  return d;
}
