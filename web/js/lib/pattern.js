// @ts-check
// What the animation editor does to the cells of a pattern the user draws (contract
// section 9): paint, a line without gaps, fill, push the picture round, mirror it, make
// the grid larger or smaller, put a shape down, and add, copy, remove and move frames.
// Shapes drawn by us in cells and letters of 3 × 5 of our own. No DOM.
//
// A sheet is the pattern as the editor works on it: its size and each frame as numbers,
// 0 nothing, 1 to 8 a colour of the track. Every change gives a new frame or sheet; the
// old one stays as it was (the page's undo keeps it).

import { PATTERN_LIMITS, cellOf } from './pattern-draw.js';
import { shortestRunMs } from './animation.js';

/** @typedef {{ w: number, h: number, frames: Uint8Array[] }} Sheet */
/** @typedef {{ w: number, h: number, cells: Uint8Array }} Shape */

export { PATTERN_LIMITS };

/** The grids the editor offers, as columns and rows. */
export const GRIDS = Object.freeze({ keyboard: [24, 6], square: [12, 12], strip: [30, 1] });

/** The pattern's frames as numbers; a pattern without frames is one empty keyboard frame. @param {any} pattern @returns {Sheet} */
export function sheetOf(pattern) {
  const frames = Array.isArray(pattern?.frames) ? pattern.frames.filter(Array.isArray) : [];
  const first = frames[0] ?? [];
  const h = Math.min(PATTERN_LIMITS.rows, Math.max(1, first.length));
  const w = Math.min(PATTERN_LIMITS.columns, Math.max(1, typeof first[0] === 'string' ? [...first[0]].length : 0));
  if (!frames.length) return { w: GRIDS.keyboard[0], h: GRIDS.keyboard[1], frames: [new Uint8Array(GRIDS.keyboard[0] * GRIDS.keyboard[1])] };
  const most = Math.max(1, Math.min(PATTERN_LIMITS.frames, Math.floor(PATTERN_LIMITS.cells / (w * h))));
  return {
    w, h,
    frames: frames.slice(0, most).map((rows) => {
      const f = new Uint8Array(w * h);
      rows.slice(0, h).forEach((/** @type {unknown} */ row, /** @type {number} */ r) => {
        [...String(row)].slice(0, w).forEach((ch, c) => { f[r * w + c] = Math.max(0, cellOf(ch)); });
      });
      return f;
    }),
  };
}

/** A frame as rows of letters. @param {Uint8Array} f @param {number} w @param {number} h */
export function rowsOf(f, w, h) {
  return Array.from({ length: h }, (_, r) => Array.from(f.subarray(r * w, r * w + w), (v) => (v ? String(v) : '.')).join(''));
}

/** The pattern of a sheet, with the other fields of `was` (order, fade, move, repeat) kept. @param {Sheet} s @param {any} [was] */
export function patternOf(s, was = {}) {
  return { ...was, frames: s.frames.map((f) => rowsOf(f, s.w, s.h)) };
}

/** The cell at column `c`, row `r`, or -1 outside. @param {Uint8Array} f @param {number} w @param {number} h @param {number} c @param {number} r */
export const cellAt = (f, w, h, c, r) => (c >= 0 && c < w && r >= 0 && r < h ? f[r * w + c] : -1);

/** A copy of the frame with `cells` ([column, row]) set to `value`; those outside left out. @param {Uint8Array} f @param {number} w @param {number} h @param {[number, number][]} cells @param {number} value */
export function paint(f, w, h, cells, value) {
  const out = f.slice();
  for (const [c, r] of cells) if (c >= 0 && c < w && r >= 0 && r < h) out[r * w + c] = value;
  return out;
}

/** The cells on a straight line from one to another, both ends in, without gaps. @param {number} c0 @param {number} r0 @param {number} c1 @param {number} r1 @returns {[number, number][]} */
export function lineCells(c0, r0, c1, r1) {
  /** @type {[number, number][]} */
  const out = [];
  const dc = Math.abs(c1 - c0), dr = -Math.abs(r1 - r0);
  const sc = c0 < c1 ? 1 : -1, sr = r0 < r1 ? 1 : -1;
  let err = dc + dr, c = c0, r = r0;
  for (let guard = 0; guard < 4096; guard++) {
    out.push([c, r]);
    if (c === c1 && r === r1) break;
    const e2 = 2 * err;
    if (e2 >= dr) { err += dr; c += sc; }
    if (e2 <= dc) { err += dc; r += sr; }
  }
  return out;
}

/** The frame with the same-coloured cells joined to one (side by side) filled with `value`. @param {Uint8Array} f @param {number} w @param {number} h @param {number} c @param {number} r @param {number} value */
export function fill(f, w, h, c, r, value) {
  const from = cellAt(f, w, h, c, r);
  if (from < 0 || from === value) return f.slice();
  const out = f.slice();
  const todo = [r * w + c];
  while (todo.length) {
    const i = /** @type {number} */ (todo.pop());
    if (out[i] !== from) continue;
    out[i] = value;
    const x = i % w, y = (i - x) / w;
    if (x > 0) todo.push(i - 1);
    if (x < w - 1) todo.push(i + 1);
    if (y > 0) todo.push(i - w);
    if (y < h - 1) todo.push(i + w);
  }
  return out;
}

/** The frame pushed by `dc` columns and `dr` rows, what goes out on one side coming in on the other. @param {Uint8Array} f @param {number} w @param {number} h @param {number} dc @param {number} dr */
export function shift(f, w, h, dc, dr) {
  const out = new Uint8Array(w * h);
  for (let r = 0; r < h; r++) {
    for (let c = 0; c < w; c++) out[(((r + dr) % h + h) % h) * w + (((c + dc) % w + w) % w)] = f[r * w + c];
  }
  return out;
}

/** The frame mirrored left to right (`x`) or top to bottom (`y`). @param {Uint8Array} f @param {number} w @param {number} h @param {'x' | 'y'} axis */
export function mirror(f, w, h, axis) {
  const out = new Uint8Array(w * h);
  for (let r = 0; r < h; r++) {
    for (let c = 0; c < w; c++) out[r * w + c] = axis === 'x' ? f[r * w + (w - 1 - c)] : f[(h - 1 - r) * w + c];
  }
  return out;
}

/**
 * The sheet on a grid of `w` × `h`: each picture kept in the middle, cut where the grid
 * is smaller, with room round it where it is larger. Frames that would go past the
 * limit of cells are left out.
 * @param {Sheet} s @param {number} w @param {number} h @returns {Sheet}
 */
export function resize(s, w, h) {
  const W = Math.max(1, Math.min(PATTERN_LIMITS.columns, Math.round(w))), H = Math.max(1, Math.min(PATTERN_LIMITS.rows, Math.round(h)));
  const dc = Math.floor((W - s.w) / 2), dr = Math.floor((H - s.h) / 2);
  const most = Math.max(1, Math.floor(PATTERN_LIMITS.cells / (W * H)));
  const frames = s.frames.slice(0, most).map((f) => {
    const out = new Uint8Array(W * H);
    for (let r = 0; r < s.h; r++) {
      for (let c = 0; c < s.w; c++) {
        const x = c + dc, y = r + dr;
        if (x >= 0 && x < W && y >= 0 && y < H) out[y * W + x] = f[r * s.w + c];
      }
    }
    return out;
  });
  return { w: W, h: H, frames };
}

/**
 * A copy of the frame with `shape` put down in `value` with its middle at column `c`,
 * row `r`; only its drawn cells change.
 * @param {Uint8Array} f @param {number} w @param {number} h @param {Shape} shape @param {number} c @param {number} r @param {number} value
 */
export function stamp(f, w, h, shape, c, r, value) {
  return paint(f, w, h, stampCells(shape, c, r), value);
}

/** The cells a shape takes with its middle at column `c`, row `r`. @param {Shape} shape @param {number} c @param {number} r @returns {[number, number][]} */
export function stampCells(shape, c, r) {
  const c0 = c - Math.floor((shape.w - 1) / 2), r0 = r - Math.floor((shape.h - 1) / 2);
  /** @type {[number, number][]} */
  const out = [];
  for (let y = 0; y < shape.h; y++) for (let x = 0; x < shape.w; x++) if (shape.cells[y * shape.w + x]) out.push([c0 + x, r0 + y]);
  return out;
}

/** A shape from rows of `#` and `.`. @param {string[]} rows @returns {Shape} */
export function shapeOf(rows) {
  const w = Math.max(1, ...rows.map((r) => r.length)), h = Math.max(1, rows.length);
  const cells = new Uint8Array(w * h);
  rows.forEach((row, y) => [...row].forEach((ch, x) => { if (ch !== '.' && ch !== ' ') cells[y * w + x] = 1; }));
  return { w, h, cells };
}

/** The shapes the editor offers, drawn in cells, at most six rows high for a keyboard. */
export const SHAPES = Object.freeze({
  heart: ['.##.##.', '#######', '#######', '.#####.', '..###..', '...#...'],
  star: ['...#...', '..###..', '#######', '.#####.', '.##.##.', '##...##'],
  arrow: ['...#...', '...##..', '#######', '...##..', '...#...'],
  up: ['..#..', '.###.', '#####', '..#..', '..#..', '..#..'],
  chevron: ['##..', '.##.', '..##', '..##', '.##.', '##..'],
  cross: ['#...#', '.#.#.', '..#..', '.#.#.', '#...#'],
  tick: ['......#', '.....##', '#...##.', '##.##..', '.###...', '..#....'],
  skull: ['.#####.', '#######', '#..#..#', '#######', '.#####.', '.#.#.#.'],
  bolt: ['...##', '..##.', '.####', '..##.', '.##..', '##...'],
  crosshair: ['...#...', '.##.##.', '#..#..#', '.##.##.', '...#...'],
  flag: ['##....', '####..', '######', '#.....', '#.....', '#.....'],
  circle: ['.####.', '#....#', '#....#', '#....#', '#....#', '.####.'],
  diamond: ['..#..', '.###.', '#####', '.###.', '..#..'],
  drop: ['..#..', '.###.', '.###.', '#####', '#####', '.###.'],
  note: ['..###', '..#.#', '..#.#', '..#..', '###..', '###..'],
  crown: ['#..#..#', '##.#.##', '#######', '#######'],
  smile: ['.#####.', '#.....#', '#.#.#.#', '##...##', '#.###.#', '.#####.'],
});

/** Letters and digits of 3 × 5 cells, our own, row by row. */
const LETTERS = /** @type {Record<string, string>} */ ({
  A: '.#./#.#/###/#.#/#.#', B: '##./#.#/##./#.#/##.', C: '.##/#../#../#../.##', D: '##./#.#/#.#/#.#/##.', E: '###/#../##./#../###',
  F: '###/#../##./#../#..', G: '.##/#../#.#/#.#/.##', H: '#.#/#.#/###/#.#/#.#', I: '###/.#./.#./.#./###', J: '..#/..#/..#/#.#/.#.',
  K: '#.#/#.#/##./#.#/#.#', L: '#../#../#../#../###', M: '#.#/###/###/#.#/#.#', N: '##./#.#/#.#/#.#/#.#', O: '###/#.#/#.#/#.#/###',
  P: '##./#.#/##./#../#..', Q: '###/#.#/#.#/###/..#', R: '##./#.#/##./#.#/#.#', S: '.##/#../.#./..#/##.', T: '###/.#./.#./.#./.#.',
  U: '#.#/#.#/#.#/#.#/###', V: '#.#/#.#/#.#/#.#/.#.', W: '#.#/#.#/###/###/#.#', X: '#.#/#.#/.#./#.#/#.#', Y: '#.#/#.#/.#./.#./.#.',
  Z: '###/..#/.#./#../###', 0: '.#./#.#/#.#/#.#/.#.', 1: '.#./##./.#./.#./###', 2: '##./..#/.#./#../###', 3: '##./..#/.#./..#/##.',
  4: '#.#/#.#/###/..#/..#', 5: '###/#../##./..#/##.', 6: '.##/#../###/#.#/###', 7: '###/..#/.#./.#./.#.', 8: '###/#.#/###/#.#/###',
  9: '###/#.#/###/..#/##.', '!': '.#./.#./.#./.../.#.', '?': '##./..#/.#./.../.#.', '-': '.../.../###/.../...', '+': '.../.#./###/.#./...',
  ' ': '.../.../.../.../...',
});

/** A letter's five rows, or null for one there is none of. @param {string} ch */
const glyph = (ch) => (LETTERS[ch] ? LETTERS[ch].split('/') : null);

/** Up to six letters or digits as one shape, a column between them; what can't be written is left out. @param {string} text @returns {Shape | null} */
export function textShape(text) {
  const glyphs = [...String(text).toUpperCase()].map(glyph).filter((g) => g !== null).slice(0, 6);
  if (!glyphs.length) return null;
  return shapeOf([0, 1, 2, 3, 4].map((r) => glyphs.map((g) => /** @type {string[]} */ (g)[r]).join('.')));
}

/** Whether a sheet can take one more frame. @param {Sheet} s */
export const roomForFrame = (s) => s.frames.length < PATTERN_LIMITS.frames && s.w * s.h * (s.frames.length + 1) <= PATTERN_LIMITS.cells;

/** The sheet with a copy of frame `i` (or `frame`) right after it, if there is room. @param {Sheet} s @param {number} i @param {Uint8Array} [frame] */
export function addFrame(s, i, frame) {
  if (!roomForFrame(s)) return s;
  const frames = [...s.frames];
  frames.splice(i + 1, 0, (frame ?? s.frames[i] ?? new Uint8Array(s.w * s.h)).slice());
  return { ...s, frames };
}

/** The sheet without frame `i`; the last one stays. @param {Sheet} s @param {number} i */
export function removeFrame(s, i) {
  if (s.frames.length <= 1) return s;
  return { ...s, frames: s.frames.filter((_, k) => k !== i) };
}

/** The sheet with frame `from` moved to `to`. @param {Sheet} s @param {number} from @param {number} to */
export function moveFrame(s, from, to) {
  const frames = [...s.frames];
  const [f] = frames.splice(from, 1);
  frames.splice(Math.max(0, Math.min(to, frames.length)), 0, f);
  return { ...s, frames };
}

/** The sheet with frame `i` replaced. @param {Sheet} s @param {number} i @param {Uint8Array} f */
export const withFrame = (s, i, f) => ({ ...s, frames: s.frames.map((x, k) => (k === i ? f : x)) });

/**
 * The sheet without colour `n`: its cells empty, those of the colours after it one lower,
 * so that each keeps its colour when the palette loses one.
 * @param {Sheet} s @param {number} n
 */
export function withoutColour(s, n) {
  return { ...s, frames: s.frames.map((f) => f.map((v) => (v === n ? 0 : v > n ? v - 1 : v))) };
}

/** A frame of another size, in the middle of a `w` × `h` one. @param {{ w: number, h: number, cells: Uint8Array }} got @param {number} w @param {number} h */
export const fitted = (got, w, h) => resize({ w: got.w, h: got.h, frames: [got.cells] }, w, h).frames[0];

/** A picture of rows (`.` nothing, a digit a colour) put on an empty frame of the sheet's size, in its middle. @param {number} w @param {number} h @param {string[]} rows */
function centred(w, h, rows) {
  const s = resize(sheetOf({ frames: [rows] }), w, h);
  return s.frames[0];
}

/**
 * What a new pattern starts with: a heart in two frames, small and large, in the track's
 * first colour with a glint in its second, on a keyboard's 24 × 6.
 */
export function startPattern() {
  const [w, h] = GRIDS.keyboard;
  const small = ['.......', '.......', '..1.1..', '.11111.', '..111..', '...1...'];
  const large = ['.11.11.', '1221111', '1111111', '.11111.', '..111..', '...1...'];
  return patternOf({ w, h, frames: [centred(w, h, small), centred(w, h, large)] }, { fade: 0.3 });
}

/**
 * Where a pattern track's frames change within its bar of `span` ms, as parts of the bar
 * from 0 to 1 (the start left out): a run shows every frame once, in equal steps, and lasts
 * the track's length over its runs, or longer when the pattern would flash too fast. None
 * when they would come closer together than `closest` (a part of the bar).
 * @param {any} track @param {number} span @param {number} [closest]
 * @returns {number[]}
 */
export function frameMarks(track, span, closest = 0) {
  const n = Array.isArray(track?.pattern?.frames) ? track.pattern.frames.length : 0;
  if (track?.motion !== 'pattern' || n < 2 || !(span > 0)) return [];
  const runs = Math.max(Number(track.runs) || 1, 0.01);
  const fastest = Math.min(1000 / Math.max(shortestRunMs(track), 1), 4);
  const step = Math.max(span / runs, 1000 / fastest) / n / span;
  if (!(step > closest) || 1 / step > 400) return [];
  const out = [];
  for (let k = 1; k * step < 1 - 1e-6; k++) out.push(k * step);
  return out;
}
