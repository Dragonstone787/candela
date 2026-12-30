// @ts-check
// Boards drawn as they are, for <cd-gpu-map> (kit/gpu-map.js): where a card's
// parts sit when Candela knows its board (`power_detector.board.layout.id`).
//
// The ROG Astral RTX 5090 (board CG14530BS), measured on TechPowerUp's photo of the
// ROG-ASTRAL-RTX5090-O32G-GAMING (docs/protocols/asus-astral-sensors.md §2.1):
// every place in ASTRAL is in that photo's pixels at 1500 wide, 5.28 to the
// millimetre by its PCI Express edge, so the board is 263 × 134 mm. The display
// connectors and the bracket at the left, the round cutout for the flow-through
// fan at the right end; the GPU with its 16 GDDR7 chips (4 above, 5 left, 5
// right, 2 below); the core's phases in a column at each side, the memory's at
// the corners of the chips' ring; the 12V-2x6 connector at the top right with the
// shunts below it. The eight sensor chips' places come from the service
// (`layout.spots`, board fractions).
//
// Any other card gets a board of the usual proportions (ANY_BOARD, 2.07 to 1,
// as ASUS's TUF RX 7900 XTX has it), with room for the values the card reports.

import { svg } from '../base/lit.js';
import { isGuess, shownWords, spotOf } from '../lib/board-sensors.js';
import { messages } from '../lib/i18n.js';

/** Short names of the places a board's sensor chips sit at, for a list. */
const t = messages('shell.kit.gpu-board', {
  leftTop: 'Left VRM, top',
  leftBottom: 'Left VRM, bottom',
  rightTop: 'Right VRM, top',
  rightBottom: 'Right VRM, bottom',
  aboveMemory: 'Above the memory',
  plug: 'Beside the power plug',
  belowMemory: 'Below the memory',
  edge: 'Bottom edge',
});

/** The Astral's board in the drawing: its left, top, width and height, without the PCI Express edge. */
export const PCB = { x: 40, y: 34, w: 591, h: 300.5 };

/**
 * A place on the board, from its fractions (0 at the bracket and the top edge).
 * @param {number} fx @param {number} fy
 * @returns {[number, number]}
 */
export const onBoard = (fx, fy) => [PCB.x + fx * PCB.w, PCB.y + fy * PCB.h];

/** @typedef {[number, number, number, number]} Box  A rectangle: left, top, width, height. */

/**
 * @typedef {object} BoardDrawing
 * @property {Box} pkg     The GPU's package.
 * @property {Box} window  Inside it, the substrate with the die on it: the GPU's values are written here.
 * @property {Box} die     The die.
 * @property {{ top: Box[], left: Box[], right: Box[], bottom: Box[] } | null} chips  The memory chips where they are; null: placed round the package.
 * @property {[number, number]} plug     The 12V-2x6 connector's left top.
 * @property {Record<string, 'left' | 'right' | 'above' | 'below'>} tags  Which side of each sensor chip its temperature is written, by the chip's designator; where the board has room.
 * @property {[number, number][]} vram  The middle of the memory's value: above the chips over the GPU, or where a board temperature is written there, beside them.
 * @property {() => Record<string, string>} names  Each sensor chip's place in a few words, by its designator, in the order of a list.
 * @property {Record<string, [number, number]>} sides   Where GPU Tweak III's four sides are written, the middle of each.
 * @property {BoardArt} art  The board and its other parts.
 */

/**
 * A board's drawing as path data, one path for each look, so that a board of two
 * hundred parts is a dozen elements. The page draws them in this order.
 * @typedef {object} BoardArt
 * @property {string} edge     The board's outline with its holes (even-odd).
 * @property {string} bracket  The display bracket along the left edge.
 * @property {string} fingers  The PCI Express contacts, as two strips.
 * @property {string} gaps     The gaps between them, thin lines.
 * @property {string} traces   The lanes and other copper, thin lines.
 * @property {string} pads     The rings round the screw holes.
 * @property {string} parts    Chokes, capacitors: the solid bodies.
 * @property {string} tops     Their lighter tops.
 * @property {string} metal    The display connectors' shells.
 * @property {string} chips    Power stages, controllers, sockets: the dark ones.
 * @property {string} small    The small parts around them.
 */

const n2 = (/** @type {number} */ v) => String(Math.round(v * 100) / 100);
/** A rectangle as path data, its corners rounded by `r`. @param {number} x @param {number} y @param {number} w @param {number} h @param {number} [r] */
export const box = (x, y, w, h, r = 0) => (r
  ? `M${n2(x + r)} ${n2(y)}h${n2(w - 2 * r)}a${r} ${r} 0 0 1 ${r} ${r}v${n2(h - 2 * r)}a${r} ${r} 0 0 1 ${-r} ${r}h${n2(2 * r - w)}a${r} ${r} 0 0 1 ${-r} ${-r}v${n2(2 * r - h)}a${r} ${r} 0 0 1 ${r} ${-r}z`
  : `M${n2(x)} ${n2(y)}h${n2(w)}v${n2(h)}h${n2(-w)}z`);
/** A circle as path data. @param {number} x @param {number} y @param {number} r */
export const disc = (x, y, r) => `M${n2(x - r)} ${n2(y)}a${n2(r)} ${n2(r)} 0 1 0 ${n2(2 * r)} 0a${n2(r)} ${n2(r)} 0 1 0 ${n2(-2 * r)} 0z`;
/** `n` pieces of path data joined. @param {number} n @param {(i: number) => string} f */
const many = (n, f) => Array.from({ length: n }, (_, i) => f(i)).join('');

/**
 * A board while it's drawn: each part adds to the look it has. Places are given
 * in the board's own measure (a photo's pixels, or the drawing's units) and
 * turned into the drawing's.
 */
class Art {
  /** @type {BoardArt} */
  art = { edge: '', bracket: '', fingers: '', gaps: '', traces: '', pads: '', parts: '', tops: '', metal: '', chips: '', small: '' };

  /** @param {number} k  Drawing units in one of the measure's. @param {[number, number]} from  The place drawn at `to`. @param {[number, number]} to */
  constructor(k, from, to) {
    this.k = k;
    this.dx = to[0] - from[0] * k;
    this.dy = to[1] - from[1] * k;
  }

  /** @param {number} x */
  x(x) { return this.dx + x * this.k; }
  /** @param {number} y */
  y(y) { return this.dy + y * this.k; }
  /** A rectangle between two corners. @param {number} x0 @param {number} y0 @param {number} x1 @param {number} y1 @returns {Box} */
  at(x0, y0, x1, y1) { return [this.x(x0), this.y(y0), (x1 - x0) * this.k, (y1 - y0) * this.k]; }

  /**
   * The PCI Express edge: eleven contacts, the key notch, 71 contacts, and the
   * hook the slot's latch holds. Gives the outline's part from the board's lower
   * edge right of the hook (where it ends) to its lower edge left of the
   * contacts, and draws the contacts.
   * @param {number} x0 The contacts' left. @param {number} x1 Their right. @param {number} b The board's lower edge. @param {number} deep How far the edge reaches below it.
   */
  slot(x0, x1, b, deep) {
    const mm = (x1 - x0) / 85.3;
    const [from, end, y] = [this.x(x0), this.x(x1), this.y(b)];
    const u = mm * this.k;
    const d = deep * this.k;
    const key = from + 11.7 * u;
    const long = key + 1.9 * u;
    const strip = d * 0.42;
    this.art.fingers += box(from + 1, y + d - strip - 1, key - from - 2, strip) + box(long + 1, y + d - strip - 1, end - long - 2, strip);
    // Every third gap, as fine as can be seen.
    const gaps = (/** @type {number} */ a, /** @type {number} */ z) => many(Math.floor((z - a - 1) / (3 * u)), (i) => `M${n2(a + (i + 1) * 3 * u)} ${n2(y + d - strip - 1)}v${n2(strip)}`);
    this.art.gaps += gaps(from, key) + gaps(long, end);
    this.lanes = [from, end];
    const [r1, r2] = [n2(1.2 * u), n2(0.95 * u)];
    return `H${n2(end + 12.4 * u)}a${r1} ${r1} 0 0 0 0 ${n2(2.4 * 1.2 * u)}h${n2(3 * u)}v${n2(d * 0.34)}l-2 2H${n2(end + 3 * u)}V${n2(y + d * 0.42)}a${r1} ${r1} 0 0 0 ${n2(-2.4 * u)} 0V${n2(y + d - 2)}l-2 2`
      + `H${n2(long + 2)}l-2 -2V${n2(y + d * 0.4)}a${r2} ${r2} 0 0 0 ${n2(key - long)} 0V${n2(y + d - 2)}l-2 2H${n2(from + 2)}l-2 -2V${n2(y)}`;
  }

  /** The lanes from the contacts to the GPU's lower side. @param {Box} pkg @param {number} b The board's lower edge, in the drawing. */
  trace([px, py, pw, ph], b) {
    const [from, to] = this.lanes ?? [0, 0];
    const n = 20;
    this.art.traces += many(n, (i) => {
      const x = from + 26 + (i * (to - from - 34)) / (n - 1);
      const end = px + 14 + (i * (pw - 28)) / (n - 1);
      const y = py + ph + 34;
      return `M${n2(x)} ${n2(b)}V${n2(Math.min(b - 2, y + Math.abs(end - x) * 0.5))}L${n2(end)} ${n2(y)}V${n2(py + ph - 4)}`;
    });
    return this;
  }

  /** Holes for screws, each with its ring. @param {[number, number][]} at @param {number} r */
  holes(at, r) {
    for (const [x, y] of at) {
      this.art.edge += disc(this.x(x), this.y(y), r * 0.62 * this.k);
      this.art.pads += disc(this.x(x), this.y(y), r * this.k);
    }
    return this;
  }

  /** Chokes: square blocks with their lighter tops. @param {...Box} at */
  chokes(...at) {
    for (const [x, y, w, h] of at) {
      this.art.parts += box(x, y, w, h, 1.5);
      this.art.tops += box(x + 2.2, y + 2.2, w - 4.4, h - 4.4, 1);
    }
    return this;
  }

  /** Dark chips. @param {...Box} at */
  ics(...at) {
    for (const [x, y, w, h] of at) this.art.chips += box(x, y, w, h, 1);
    return this;
  }

  /** Capacitors: cans seen from above, the negative side marked. @param {number} r @param {...[number, number]} at */
  cans(r, ...at) {
    const [q, c, h] = [r * this.k, r * this.k * 0.4, Math.sqrt(1 - 0.4 ** 2) * r * this.k];
    for (const [px, py] of at) {
      const [x, y] = [this.x(px), this.y(py)];
      this.art.parts += disc(x, y, q);
      this.art.tops += `M${n2(x + c)} ${n2(y - h)}A${n2(q)} ${n2(q)} 0 0 1 ${n2(x + c)} ${n2(y + h)}z`;
    }
    return this;
  }

  /** A display connector's shell, reaching over the board's edge. @param {...Box} at */
  ports(...at) {
    for (const [x, y, w, h] of at) {
      this.art.metal += box(x, y, w, h, 1.5);
      this.art.small += box(x + 4, y + h * 0.22, w * 0.42, 1.4) + box(x + 4, y + h * 0.72, w * 0.42, 1.4) + many(Math.floor((h - 6) / 2.6), (i) => box(x + w + 1, y + 3.4 + i * 2.6, 3, 1.1));
    }
    return this;
  }

  /** `n` small parts in a row (or a column) from (x, y), `step` apart. @param {number} n @param {number} x @param {number} y @param {number} step @param {boolean} [down] */
  smd(n, x, y, step, down = false) {
    const [px, py, s] = [this.x(x), this.y(y), step * this.k];
    this.art.small += many(n, (i) => (down ? box(px, py + i * s, 3.6, 2.2) : box(px + i * s, py, 2.2, 3.6)));
    return this;
  }
}

/** The ROG Astral RTX 5090's board, in the photo's pixels. @type {BoardDrawing} */
const ASTRAL_5090 = (() => {
  const a = new Art(PCB.w / 1390, [95, 15], [PCB.x, PCB.y]);
  const p = (/** @type {number} */ x, /** @type {number} */ y) => `${n2(a.x(x))} ${n2(a.y(y))}`;
  const pkg = a.at(500, 225, 862, 553);
  // Its outline, from the top left: the step where the power connector sits, the
  // round cutout, the PCI Express edge, the tab under the display connectors.
  const arc = n2(293 * a.k);
  a.art.edge = `M${p(95, 40)}L${p(118, 15)}L${p(1264, 20)}V${n2(a.y(45))}L${p(1434, 45)}L${p(1444, 52)}H${n2(a.x(1485))}V${n2(a.y(102))}`
    + `A${arc} ${arc} 0 0 0 ${p(1480, 605)}V${n2(a.y(712))}L${p(1470, 722)}${a.slot(345, 795, 722, 76)}`
    + `H${n2(a.x(329))}V${n2(a.y(766))}H${n2(a.x(285))}V${n2(a.y(722))}H${n2(a.x(185))}V${n2(a.y(770))}H${n2(a.x(112))}L${p(95, 752)}z`;
  a.art.bracket = `M${p(64, 218)}h7V${n2(a.y(806))}h-7z`;
  a.trace(pkg, a.y(722));
  a.holes([[134, 42], [134, 97], [134, 248], [144, 750], [512, 43], [941, 45], [1462, 73], [310, 691], [934, 688], [1302, 246], [1300, 526], [1298, 684], [1456, 631]], 17);
  a.holes([[510, 185], [848, 185], [512, 594], [848, 592]], 13);
  a.ports(a.at(68, 282, 160, 372), a.at(68, 396, 160, 486), a.at(68, 510, 160, 600), a.at(62, 642, 182, 744));
  // The core's phases: capacitors, power stages, chokes, and the capacitors
  // towards the GPU; at the right the same mirrored, with the memory's one on top.
  for (let i = 0; i < 12; i++) {
    const y = 161 + i * 44.6;
    a.ics(a.at(249, y - 19, 287, y + 17)).chokes(a.at(292, y - 20, 350, y + 20));
  }
  for (let i = 0; i < 13; i++) {
    const y = 131 + i * 43.9;
    a.chokes(a.at(1003, y - 20, 1061, y + 20)).ics(a.at(1066, y - 18, 1102, y + 18));
    a.ics(a.at(359, y - 16, 389, y + 17), a.at(960, y - 6, 994, y + 26));
    a.cans(19, [1152, 134 + i * 43.7]);
  }
  a.cans(19, ...Array.from({ length: 11 }, (_, i) => /** @type {[number, number]} */ ([208, 113 + i * 49.2])), [167, 212]);
  // The memory's phases and the small regulators.
  a.chokes(
    a.at(420, 122, 463, 184), a.at(893, 122, 936, 184), a.at(563, 90, 623, 133), a.at(710, 90, 770, 133), a.at(412, 584, 456, 646), a.at(873, 586, 916, 647),
    a.at(370, 30, 410, 68), a.at(672, 37, 714, 76), a.at(1021, 41, 1061, 82), a.at(588, 660, 628, 701), a.at(684, 660, 724, 701), a.at(249, 677, 288, 716), a.at(1178, 178, 1222, 224),
  );
  a.ics(a.at(452, 39, 490, 84), a.at(535, 39, 573, 84), a.at(818, 39, 856, 84), a.at(857, 39, 893, 84));
  a.ics(a.at(470, 112, 500, 146), a.at(778, 95, 808, 126), a.at(858, 116, 888, 148), a.at(460, 620, 494, 654), a.at(826, 640, 860, 674));
  // Right of the phases: the shunts, their three current sensors, the
  // controllers, Power Detector+'s chip and the sockets along the lower edge.
  a.art.parts += box(...a.at(1234, 176, 1270, 197), 1) + box(...a.at(1234, 222, 1270, 243), 1);
  a.ics(a.at(1217, 278, 1240, 301), a.at(1255, 278, 1278, 301), a.at(1292, 280, 1313, 301));
  a.ics(a.at(1243, 432, 1286, 476), a.at(1210, 517, 1244, 552), a.at(1221, 594, 1252, 628), a.at(1334, 624, 1362, 652), a.at(1348, 584, 1378, 616));
  a.ics(a.at(1167, 677, 1254, 707), a.at(1328, 672, 1398, 706), a.at(1410, 677, 1478, 707), a.at(112, 135, 146, 196));
  a.smd(6, 420, 212 - 150, 14).smd(9, 212, 28, 12).smd(9, 212, 42, 12).smd(7, 312, 32, 12, true).smd(5, 634, 42, 14, true).smd(4, 730, 42, 14, true);
  a.smd(8, 1240, 344, 12).smd(8, 1240, 360, 12).smd(6, 1252, 394, 12).smd(6, 1252, 408, 12).smd(8, 1192, 432, 12, true).smd(8, 1212, 432, 12, true).smd(6, 1298, 432, 12, true);
  a.smd(5, 1202, 594, 14, true).smd(5, 1264, 594, 14, true).smd(5, 1382, 624, 16, true).smd(5, 1400, 624, 16, true).smd(7, 1402, 66, 12, true).smd(7, 1420, 66, 12, true);
  a.smd(7, 300, 640 + 34, 14).smd(8, 372, 690, 13).smd(8, 372, 706, 13).smd(4, 642, 648, 14, true).smd(4, 664, 648, 14, true).smd(9, 636, 556, 11).smd(6, 880, 664, 13);
  const row = (/** @type {[number, number][]} */ xs, /** @type {number} */ y0, /** @type {number} */ y1) => xs.map(([x0, x1]) => a.at(x0, y0, x1, y1));
  const col = (/** @type {number} */ x0, /** @type {number} */ x1) => [207, 281, 355, 430, 505].map((y) => a.at(x0, y, x1, y + 68));
  return {
    pkg,
    window: a.at(585, 275, 777, 505),
    die: a.at(608, 299, 749, 482),
    chips: { top: row([[534, 600], [609, 675], [684, 750], [759, 825]], 150, 222), left: col(412, 490), right: col(870, 948), bottom: row([[536, 612], [748, 824]], 556, 618) },
    plug: [a.x(1278), a.y(42)],
    tags: { SU317: 'right', SU310: 'right', SU316: 'above', SU315: 'left', SU314: 'below', SU313: 'right', SU311: 'right', SU312: 'below' },
    vram: [[338, 74], [136, 98]],
    names: () => ({
      SU317: t('leftTop'), SU310: t('leftBottom'), SU314: t('rightTop'), SU313: t('rightBottom'),
      SU315: t('plug'), SU316: t('aboveMemory'), SU312: t('belowMemory'), SU311: t('edge'),
    }),
    sides: { left: [125, 199], top: [289, 62], right: [453, 199], bottom: [283, 311] },
    art: a.art,
  };
})();

/**
 * The board of any other card: a picture of how such boards are laid out, the
 * GPU between two columns of its voltage regulator, room for the values the
 * card reports, the power side at the right.
 * @type {BoardDrawing}
 */
export const ANY_BOARD = (() => {
  const a = new Art(1, [0, 0], [0, 0]);
  const [x, y, w, h] = [40, 36, 591, 285];
  const b = y + h;
  const [cx, cy] = [320, 179];
  /** @type {Box} */
  const pkg = [cx - 66, cy - 62, 132, 124];
  a.art.edge = `M${x} ${y + 10}l10 -10H${x + w - 6}a6 6 0 0 1 6 6V${b - 6}a6 6 0 0 1 -6 6${a.slot(136, 317, b, 28)}H${x + 26}v18H${x + 6}l-6 -6z`;
  a.art.bracket = `M27 ${y + 78}h7V${b + 38}h-7z`;
  a.trace(pkg, b);
  a.holes([[56, 52], [617, 52], [617, 306], [420, 306], [216, 306]], 7);
  a.holes([[cx - 106, cy - 92], [cx + 106, cy - 92], [cx - 106, cy + 92], [cx + 106, cy + 92]], 6);
  a.ports([28, 134, 34, 34], [28, 176, 34, 34], [28, 218, 34, 34], [28, 260, 34, 34]);
  for (let i = 0; i < 9; i++) a.chokes([84, 66 + i * 21.5, 23, 18]).ics([70, 68 + i * 21.5, 11, 14]).chokes([530, 66 + i * 21.5, 23, 18]).ics([556, 68 + i * 21.5, 11, 14]);
  a.cans(6.5, ...Array.from({ length: 9 }, (_, i) => /** @type {[number, number]} */ ([578, 75 + i * 21.5])));
  a.ics([543, 40, 50, 22]);
  a.chokes([594, 84, 18, 18], [594, 110, 18, 18]).ics([596, 142, 18, 18], [598, 180, 14, 14]);
  a.ics([452, 114, 18, 18], [478, 162, 14, 14], [446, 218, 14, 14]).smd(6, 446, 140, 5).smd(6, 446, 148, 5).smd(6, 480, 186, 5, true).smd(6, 488, 186, 5, true).smd(8, 470, 222, 5).smd(8, 470, 230, 5);
  a.smd(6, 596, 168, 5).smd(6, 594, 204, 5, true).smd(6, 602, 204, 5, true).smd(6, 610, 204, 5, true);
  a.chokes([238, 46, 20, 17], [376, 46, 20, 17]).ics([264, 47, 12, 15], [402, 47, 12, 15]).smd(8, 296, 48, 5).smd(8, 296, 56, 5).smd(6, 120, 48, 5).smd(6, 120, 56, 5).ics([156, 46, 16, 16]);
  a.smd(9, 170, 290, 5).smd(9, 170, 298, 5).smd(9, 436, 284, 5).smd(9, 436, 292, 5);
  return {
    pkg,
    window: [cx - 48, cy - 52, 96, 88],
    die: [cx - 37, cy - 43, 74, 70],
    chips: null,
    plug: [543, 40],
    tags: {},
    vram: [[cx, 68], [161, 106]],
    names: () => ({}),
    sides: { top: [cx, 61], left: [161, 179], right: [474, 179], bottom: [cx, 298] },
    art: a.art,
  };
})();

/** The same board from behind: its edge and holes, and the small parts behind the GPU's supply. @type {BoardArt} */
export const BACK_ART = {
  ...ANY_BOARD.art, parts: '', tops: '', metal: '', chips: '',
  small: many(9, (i) => box(88, 70 + i * 21.5, 6, 3.4) + box(98, 70 + i * 21.5, 6, 3.4) + box(534, 70 + i * 21.5, 6, 3.4) + box(544, 70 + i * 21.5, 6, 3.4)),
};

/** A board's drawing. @param {BoardArt} art */
export const drawBoard = (art) => svg`
  <path class="kit-gboard-bracket" d=${art.bracket}></path>
  <path class="kit-gmap-pcb" d=${art.edge}></path>
  <path class="kit-gboard-traces" d=${art.traces}></path>
  <path class="kit-gboard-pads" d=${art.pads}></path>
  <path class="kit-gboard-fingers" d=${art.fingers}></path>
  <path class="kit-gboard-gaps" d=${art.gaps}></path>
  <g class="kit-gmap-parts">
    <path class="kit-gboard-part" d=${art.parts}></path>
    <path class="kit-gboard-top" d=${art.tops}></path>
    <path class="kit-gboard-metal" d=${art.metal}></path>
    <path class="kit-gboard-chip" d=${art.chips}></path>
    <path class="kit-gboard-small" d=${art.small}></path>
  </g>`;

/** The boards Candela draws as they are, by `layout.id`. @type {Record<string, BoardDrawing>} */
export const BOARDS = { 'astral-5090': ASTRAL_5090 };

/**
 * A board's sensors for a list: each chip's place in a few words, the word shown
 * there, its temperature and whether the order inside its pair is a guess; in
 * the board's order. A board Candela doesn't know gives the words by their names.
 * @param {import('../lib/gpu-live.js').BoardSensor[]} sensors
 * @param {import('../lib/gpu-live.js').BoardLayout | null} layout
 * @param {Record<string, string>} placed
 * @returns {{ word: number, c: number, name: string, spot: import('../lib/gpu-live.js').BoardSpot | null, guess: boolean, mine: boolean }[]}
 */
export function boardList(sensors, layout, placed) {
  const names = layout ? BOARDS[layout.id]?.names() ?? {} : {};
  if (!layout) return sensors.map((x) => ({ word: x.word, c: x.c, name: x.name, spot: null, guess: false, mine: false }));
  const at = shownWords(layout, placed);
  const byWord = new Map(sensors.map((x) => [x.word, x]));
  const order = Object.keys(names);
  const rank = (/** @type {string} */ n) => (order.includes(n) ? order.indexOf(n) : order.length);
  return [...layout.spots].sort((a, b) => rank(a.name) - rank(b.name)).flatMap((spot) => {
    const x = byWord.get(at[spot.name]);
    return x ? [{ word: x.word, c: x.c, name: names[spot.name] ?? (spot.place || spot.name), spot, guess: isGuess(spot, placed), mine: spotOf(placed, x.word) === spot.name }] : [];
  });
}
