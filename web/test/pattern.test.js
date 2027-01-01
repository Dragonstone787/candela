// What the animation editor does to a pattern's cells (js/lib/pattern.js): paint, lines
// without gaps, fill, push round, mirror, grids larger and smaller, shapes and letters
// put down, frames added, removed and moved.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  GRIDS, PATTERN_LIMITS, SHAPES, addFrame, fill, lineCells, mirror, moveFrame, paint, patternOf, removeFrame, resize, roomForFrame,
  rowsOf, shapeOf, sheetOf, shift, stamp, startPattern, textShape, withFrame, withoutColour, fitted, frameMarks,
} from '../js/lib/pattern.js';
import { drawAnimation } from '../js/lib/animation.js';

/** A frame from rows. @param {string[]} rows */
const frame = (rows) => sheetOf({ frames: [rows] }).frames[0];

test('a pattern reads into numbers and back into the same rows', () => {
  const p = { frames: [['..12..', '.3..8.'], ['......', '111111']], order: 'back', fade: 0.3, move: 'slide', repeat: true };
  const s = sheetOf(p);
  assert.deepEqual([s.w, s.h, s.frames.length], [6, 2, 2]);
  assert.deepEqual(patternOf(s, p), p);
  assert.deepEqual(sheetOf({ frames: [['1x9.']] }).frames[0], Uint8Array.from([1, 0, 0, 0]), 'what is not a cell is nothing');
  const none = sheetOf(null);
  assert.deepEqual([none.w, none.h, none.frames.length], [...GRIDS.keyboard, 1]);
});

test('painting changes only the cells given, inside the frame, in a copy', () => {
  const f = frame(['....', '....']);
  const g = paint(f, 4, 2, [[0, 0], [3, 1], [9, 9], [-1, 0]], 2);
  assert.deepEqual(rowsOf(g, 4, 2), ['2...', '...2']);
  assert.deepEqual(rowsOf(f, 4, 2), ['....', '....'], 'the old frame stays');
});

test('a line between two places has no gaps, whichever way it goes', () => {
  for (const [c0, r0, c1, r1] of [[0, 0, 7, 3], [7, 3, 0, 0], [2, 5, 2, 0], [0, 0, 0, 0], [5, 1, 0, 2]]) {
    const cells = lineCells(c0, r0, c1, r1);
    assert.deepEqual(cells[0], [c0, r0]);
    assert.deepEqual(cells.at(-1), [c1, r1]);
    for (let i = 1; i < cells.length; i++) {
      const [a, b] = [cells[i - 1], cells[i]];
      assert.ok(Math.abs(a[0] - b[0]) <= 1 && Math.abs(a[1] - b[1]) <= 1, `${JSON.stringify(cells)}`);
    }
    assert.equal(cells.length, Math.max(Math.abs(c1 - c0), Math.abs(r1 - r0)) + 1);
  }
});

test('fill takes the joined cells of one colour and stops at others', () => {
  const f = frame(['..1..', '.1.1.', '..1..']);
  assert.deepEqual(rowsOf(fill(f, 5, 3, 2, 1, 2), 5, 3), ['..1..', '.121.', '..1..']);
  assert.deepEqual(rowsOf(fill(f, 5, 3, 0, 0, 3), 5, 3), ['331..', '31.1.', '331..'], 'the cell inside the ring and the right side stay');
  assert.deepEqual(fill(f, 5, 3, 2, 0, 1), f, 'the same colour changes nothing');
});

test('the picture is pushed round and mirrored', () => {
  const f = frame(['1..2', '....', '3...']);
  assert.deepEqual(rowsOf(shift(f, 4, 3, 1, 0), 4, 3), ['21..', '....', '.3..']);
  assert.deepEqual(rowsOf(shift(f, 4, 3, 0, -1), 4, 3), ['....', '3...', '1..2']);
  assert.deepEqual(rowsOf(mirror(f, 4, 3, 'x'), 4, 3), ['2..1', '....', '...3']);
  assert.deepEqual(rowsOf(mirror(f, 4, 3, 'y'), 4, 3), ['3...', '....', '1..2']);
});

test('another grid keeps the picture in its middle, cut or with room round it', () => {
  const s = sheetOf({ frames: [['.11.', '1221', '.11.']] });
  const larger = resize(s, 8, 5);
  assert.deepEqual(rowsOf(larger.frames[0], 8, 5), ['........', '...11...', '..1221..', '...11...', '........']);
  const smaller = resize(s, 2, 1);
  assert.deepEqual(rowsOf(smaller.frames[0], 2, 1), ['22']);
  assert.deepEqual(resize(larger, 4, 3).frames[0], s.frames[0], 'and back');
  const many = { w: 24, h: 6, frames: Array.from({ length: 32 }, () => new Uint8Array(144)) };
  assert.equal(resize(many, 48, 24).frames.length, Math.floor(PATTERN_LIMITS.cells / (48 * 24)), 'frames past the limit are left out');
});

test('a shape is put down round its middle in the colour chosen', () => {
  const f = new Uint8Array(9 * 6);
  const got = stamp(f, 9, 6, shapeOf(SHAPES.heart), 4, 2, 3);
  assert.deepEqual(rowsOf(got, 9, 6), ['..33.33..', '.3333333.', '.3333333.', '..33333..', '...333...', '....3....']);
  assert.ok(Object.values(SHAPES).every((rows) => rows.length <= 6 && rows.every((r) => r.length === rows[0].length)), 'every shape fits a keyboard');
  assert.ok(Object.keys(SHAPES).length >= 16);
});

test('up to six letters or digits are written in cells of 3 × 5', () => {
  const gg = textShape('gg');
  assert.ok(gg);
  assert.deepEqual([gg.w, gg.h], [7, 5]);
  const six = textShape('ABC123XYZ');
  assert.equal(six?.w, 6 * 4 - 1, 'six of them, a column between');
  assert.equal(textShape('§§'), null);
  assert.ok(six && six.w <= GRIDS.keyboard[0]);
});

test('frames are added as copies, removed down to one and moved', () => {
  let s = sheetOf({ frames: [['1.'], ['.2']] });
  s = addFrame(s, 0);
  assert.deepEqual(patternOf(s).frames, [['1.'], ['1.'], ['.2']]);
  s = moveFrame(s, 2, 0);
  assert.deepEqual(patternOf(s).frames, [['.2'], ['1.'], ['1.']]);
  s = withFrame(s, 1, frame(['22']));
  s = removeFrame(removeFrame(removeFrame(s, 0), 0), 0);
  assert.deepEqual(patternOf(s).frames, [['1.']], 'the last one stays');
  const full = { w: 48, h: 24, frames: Array.from({ length: 10 }, () => new Uint8Array(48 * 24)) };
  assert.equal(roomForFrame(full), false, 'eleven such frames would be more cells than a pattern has');
  assert.equal(addFrame(full, 0), full);
  assert.equal(roomForFrame({ ...full, frames: full.frames.slice(1) }), true);
});

test('a new pattern is a heart in two frames that the drawing shows', () => {
  const p = startPattern();
  assert.equal(p.frames.length, 2);
  assert.deepEqual([p.frames[0].length, p.frames[0][0].length], [6, 24]);
  const lights = Array.from({ length: 24 * 6 }, (_, i) => ({ x: i % 24, y: Math.floor(i / 24), device: 'kb', kind: 'keyboard' }));
  const animation = { duration_ms: 1200, tracks: [{ motion: 'pattern', colors: ['#ff2a6d', '#ffe9d0'], pattern: p }] };
  const lit = (/** @type {number} */ ms) => drawAnimation(animation, lights, ms).filter((c) => c[3] > 0.5).length;
  assert.ok(lit(100) > 5 && lit(900) > lit(100), `${lit(100)} then ${lit(900)}`);
});

test('a colour taken away empties its cells and moves those after it down one', () => {
  const s = sheetOf({ frames: [['1234', '.2.4']] });
  assert.deepEqual(rowsOf(withoutColour(s, 2).frames[0], 4, 2), ['1.23', '...3']);
});

test('a frame of another size is put in the middle, cut where it is too large', () => {
  const got = { w: 2, h: 1, cells: Uint8Array.from([1, 2]) };
  assert.deepEqual(rowsOf(fitted(got, 6, 3), 6, 3), ['......', '..12..', '......']);
  assert.deepEqual(rowsOf(fitted({ w: 4, h: 1, cells: Uint8Array.from([1, 2, 3, 4]) }, 2, 1), 2, 1), ['23']);
});

test('a pattern bar marks where its frames change, when there is room', () => {
  const track = { motion: 'pattern', colors: ['#ff0000'], pattern: { frames: [['1..........'], ['.1.........'], ['..1........'], ['...1.......']] } };
  assert.deepEqual(frameMarks(track, 1200).map((x) => Math.round(x * 100)), [25, 50, 75], 'four frames in one run');
  assert.equal(frameMarks({ ...track, runs: 2 }, 1200).length, 7, 'two runs: seven borders');
  assert.deepEqual(frameMarks(track, 1200, 0.3), [], 'too close for the bar');
  assert.deepEqual(frameMarks({ ...track, pattern: { frames: [['1']] } }, 1200), [], 'one frame: nothing changes');
});
