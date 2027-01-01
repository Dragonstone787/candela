// The editor's handling of shapes with keyframes (js/lib/shape-frames.js): a keyframe put in
// between two changes nothing of the motion, keyframes move, copy and go, moments of a run
// become times of the round and back, snapping follows the keys, and the outline of a form
// lies on its edge.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  atOfMs, cellsLike, changeAt, frameAt, frameMs, framesMs, frameThere, keyRows, keysBox, keysFrame, lineThrough, moveFrame, pasteFrame,
  phaseAt, removeFrame, snapMiddle, splitEase, startShape, stateAt, withoutColour, barColours,
} from '../js/lib/shape-frames.js';
import { outlineOf, pathOf, stepFor } from '../js/lib/shape-outline.js';
import { easeAt, poseAt, poseDistance, poseMiddle, readShape } from '../js/lib/shape-draw.js';
import { keyPlace, keyCodes } from '../js/lib/shape-forms.js';

const KEY = /** @type {[number, number]} */ ([1 / 22.5, 1 / 6.25]);
const BLACK = [[0, 0, 0]];

/** Where a shape is at moment `k` of a run: its middle in keys, its size and turn. @param {any} shape @param {number} k */
function where(shape, k) {
  const fig = /** @type {any} */ (readShape({ ...shape }));
  const pose = poseAt(fig, k, /** @type {any} */ (BLACK));
  return [...poseMiddle(pose, KEY), pose.half[0], pose.half[1], pose.degrees];
}

/** @param {any} a @param {any} b @param {number} [within] */
function near(a, b, within = 1e-6) {
  assert.equal(a.length, b.length);
  a.forEach((/** @type {number} */ v, /** @type {number} */ i) => assert.ok(Math.abs(v - b[i]) <= within, `${i}: ${v} and ${b[i]}`));
}

test('a new shape is a circle of one key that grows to three on the other side, there and back', () => {
  const s = startShape();
  assert.equal(s.end, 'back');
  assert.equal(s.keyframes.length, 2);
  const [a, b] = s.keyframes;
  assert.deepEqual([a.form, a.w, a.h, b.form, b.w, b.h], ['circle', 1, 1, 'circle', 3, 3]);
  assert.ok(a.x < 0.5 && b.x > 0.5);
});

test('a keyframe put in between changes nothing of the way, the size or the turn', () => {
  const shape = {
    keyframes: [
      { at: 0, form: 'circle', x: 0.1, y: 0.4, w: 1, h: 1, ease: [0.3, -0.3, 0.3, 1.3], bend: [0, -1.5] },
      { at: 0.8, form: 'heart', x: 0.7, y: 0.5, w: 5, h: 4, turn: 90, ease: [0.4, 0, 0.6, 1] },
      { at: 1, form: 'square', x: 0.9, y: 0.6, w: 2, h: 2 },
    ],
  };
  for (const k of [0.05, 0.3, 0.79, 0.9]) {
    const got = frameThere(shape, k, KEY);
    assert.ok(got.added, `a keyframe at ${k}`);
    assert.equal(got.shape.keyframes.length, 4);
    assert.equal(got.shape.keyframes[got.index].at, k);
    for (let t = 0; t <= 1; t += 0.01) near(where(got.shape, t), where(shape, t), 1e-3);
  }
  // Put in where it swings over and turns back, no curve within the limits goes on as it
  // did: it goes on softly, no further off than it swung over.
  const over = frameThere(shape, 0.55, KEY).shape;
  for (let t = 0.55; t <= 0.8; t += 0.01) {
    const [x, y, , , turn] = where(over, t), [x0, y0, , , turn0] = where(shape, t);
    assert.ok(Math.hypot(x - x0, y - y0) < 1.5 && Math.abs(turn - turn0) < 10, `${t}`);
  }
});

test('a keyframe put in between a round goes on past the last into the first', () => {
  const shape = {
    keyframes: [
      { at: 0.2, form: 'circle', x: 0.2, y: 0.5, w: 1, h: 1, ease: [0, 0, 1, 1] },
      { at: 0.7, form: 'circle', x: 0.8, y: 0.5, w: 3, h: 3, ease: [0.5, 0, 0.5, 1] },
    ],
    end: 'round',
  };
  for (const k of [0.9, 0.1]) {
    const got = frameThere(shape, k, KEY);
    assert.ok(got.added);
    for (let t = 0; t < 1; t += 0.01) near(where(got.shape, t), where(shape, t), 1e-3);
  }
});

test('a curve split in two moves on both halves as on the whole', () => {
  const ease = [0.42, 0, 0.58, 1];
  const [first, second] = /** @type {any} */ (splitEase(ease, 0.3));
  const whole = (/** @type {number} */ s) => easeAt({ kind: 'curve', c: /** @type {any} */ (ease) }, s);
  const m = whole(0.3);
  for (let s = 0; s <= 1; s += 0.05) {
    const part = s <= 0.3 ? m * easeAt({ kind: 'curve', c: first }, s / 0.3) : m + (1 - m) * easeAt({ kind: 'curve', c: second }, (s - 0.3) / 0.7);
    assert.ok(Math.abs(part - whole(s)) < 1e-6, `${s}`);
  }
  assert.deepEqual(splitEase('hold', 0.5), ['hold', 'hold']);
  assert.equal(splitEase('bounce', 0.5), null);
  // Split where nothing has moved yet, the first half is soft.
  assert.deepEqual(splitEase([0.3, -0.5, 0.3, 1], 0.2)?.[0], [0.4, 0, 0.2, 1]);
});

test('the state between two keyframes takes the nearer form and colour', () => {
  const shape = { keyframes: [{ at: 0, form: 'circle', x: 0.2, y: 0.5, w: 1, h: 1, ease: [0, 0, 1, 1] }, { at: 1, form: 'star', x: 0.8, y: 0.5, w: 3, h: 3, color: 2 }] };
  const early = stateAt(shape, 0.25, KEY).frame, late = stateAt(shape, 0.75, KEY).frame;
  assert.equal(early.form, 'circle');
  assert.equal(late.form, 'star');
  assert.equal(late.color, 2);
  assert.equal(early.w, 1.5);
  assert.ok(Math.abs(early.x - 0.35) < 1e-9);
});

test('a change on a keyframe changes it, between two it adds one there', () => {
  const s = startShape();
  const on = changeAt(s, 0, { w: 2 });
  assert.equal(on.added, false);
  assert.equal(on.shape.keyframes[0].w, 2);
  assert.equal(on.shape.keyframes.length, 2);
  const between = changeAt(s, 0.5, { form: 'heart' }, KEY);
  assert.equal(between.added, true);
  assert.equal(between.index, 1);
  assert.equal(between.shape.keyframes[1].form, 'heart');
  assert.equal(between.shape.keyframes.length, 3);
  assert.equal(frameAt(between.shape, 0.501), 1);
  assert.equal(frameAt(between.shape, 0.3), -1);
});

test('a keyframe moved in time passes others and keeps the curve it leaves with', () => {
  const shape = { keyframes: [{ at: 0, form: 'circle', x: 0.1, y: 0.5, w: 1, h: 1, ease: 'hold' }, { at: 0.5, form: 'square', x: 0.5, y: 0.5, w: 1, h: 1 }, { at: 1, form: 'star', x: 0.9, y: 0.5, w: 1, h: 1 }] };
  const moved = moveFrame(shape, 0, 0.7);
  assert.equal(moved.index, 1);
  assert.deepEqual(moved.shape.keyframes.map((k) => k.form), ['square', 'circle', 'star']);
  assert.equal(moved.shape.keyframes[1].ease, 'hold');
  assert.equal(removeFrame({ keyframes: [shape.keyframes[0]] }, 0).keyframes.length, 1);
  assert.equal(removeFrame(shape, 1).keyframes.length, 2);
});

test('a colour taken out: its keyframes go back to the first, those after it keep theirs', () => {
  const shape = { keyframes: [1, 2, 3, undefined].map((color, i) => ({ at: i / 4, form: 'circle', x: 0.5, y: 0.5, w: 1, h: 1, ...(color ? { color } : {}) })) };
  assert.deepEqual(withoutColour(shape, 2).keyframes.map((/** @type {any} */ f) => f.color), [undefined, undefined, 2, undefined]);
  assert.deepEqual(withoutColour(shape, 3).keyframes.map((/** @type {any} */ f) => f.color), [undefined, 2, undefined, undefined]);
});

test('the bar has each keyframe’s colour where it comes, there and back, run after run', () => {
  const at = (/** @type {number} */ at, /** @type {number} */ color) => ({ at, form: 'circle', x: 0.5, y: 0.5, w: 1, h: 1, color });
  const track = { motion: 'shape', shape: { keyframes: [at(0, 1), at(0.25, 2), at(1, 1)] } };
  assert.equal(barColours(track, 1000, ['#f00', '#00f']), 'linear-gradient(to right, #f00 0%, #00f 25%, #f00 100%)');
  assert.equal(barColours({ ...track, runs: 2, shape: { keyframes: [at(0, 1), at(1, 2)] } }, 1000, ['#f00', '#00f']),
    'linear-gradient(to right, #f00 0%, #00f 50%, #f00 50%, #00f 100%)');
  assert.equal(barColours({ ...track, shape: { ...track.shape, end: 'back' } }, 1000, ['#f00', '#00f']),
    'linear-gradient(to right, #f00 0%, #00f 12.5%, #f00 50%, #00f 87.5%, #f00 100%)');
});

test('a keyframe pasted at a moment goes over the one there, else in its place in time', () => {
  const s = startShape();
  const copy = { ...s.keyframes[1] };
  const over = pasteFrame(s, copy, 0);
  assert.equal(over.shape.keyframes.length, 2);
  assert.equal(over.shape.keyframes[0].w, 3);
  const added = pasteFrame(s, copy, 0.4);
  assert.equal(added.shape.keyframes.length, 3);
  assert.equal(added.index, 1);
});

test('a keyframe comes once a run, there and back twice, and its time leads back to it', () => {
  const track = { motion: 'shape', runs: 2, shape: startShape() };
  const duration = 2000;
  assert.deepEqual(framesMs(track, duration, 0.5).map(Math.round), [250, 750, 1250, 1750]);
  assert.equal(Math.round(frameMs(track, duration, 1)), 500);
  assert.ok(Math.abs(phaseAt(track, duration, 250) - 0.5) < 1e-9);
  assert.ok(Math.abs(phaseAt(track, duration, 500) - 1) < 1e-9);
  assert.ok(Math.abs(atOfMs(track, duration, 250) - 0.5) < 1e-9);
  const again = { motion: 'shape', start_ms: 200, length_ms: 1000, shape: { ...startShape(), end: 'again' } };
  assert.deepEqual(framesMs(again, duration, 0.25).map(Math.round), [450]);
  assert.ok(Math.abs(atOfMs(again, duration, 700) - 0.5) < 1e-9);
});

/** The standard keyboard's keys as rectangles in keys. */
const board = () => keyCodes().map((c) => /** @type {any} */ (keyPlace(c, false))[0]);

test('snapping puts an odd size on the middle of a key and an even one on a border, in the row of its middle', () => {
  const rows = keyRows(board());
  // KeyS is 2.75 to 3.75 across, 3.25 to 4.25 down.
  assert.deepEqual(snapMiddle([3.1, 3.9], 1, 1, 0, rows), [3.25, 3.75]);
  assert.deepEqual(snapMiddle([3.1, 3.9], 3, 3, 0, rows), [3.25, 3.75]);
  assert.deepEqual(snapMiddle([3.1, 3.9], 2, 2, 0, rows), [2.75, 4.25]);
  // Turned a quarter, a shape two wide and one high stands as one wide and two high.
  assert.deepEqual(snapMiddle([3.1, 3.9], 2, 1, 90, rows), [3.25, 4.25]);
  // Without keys, whole keys.
  assert.deepEqual(snapMiddle([3.1, 3.9], 1, 2, 0, []), [3.5, 4]);
});

test('keys as a form take the box they have on a keyboard', () => {
  assert.deepEqual(keysBox(['KeyW', 'KeyA', 'KeyS', 'KeyD']), [1.75, 2.25, 4.75, 4.25]);
  const k = keysFrame({ at: 0, form: 'circle', x: 0, y: 0, w: 1, h: 1 }, ['KeyW', 'KeyA', 'KeyS', 'KeyD'], ([x, y]) => [x / 22.5, y / 6.25]);
  assert.equal(k.form, 'keys');
  assert.deepEqual([k.w, k.h], [3, 2]);
  assert.ok(Math.abs(k.x - 3.25 / 22.5) < 1e-12 && Math.abs(k.y - 3.25 / 6.25) < 1e-12);
  assert.deepEqual(lineThrough([[0, 1], [1, 3], [2, 5]]), [1, 2]);
});

test('a drawing made from a form looks like it', () => {
  const cells = cellsLike(3, 2, (u, v) => (u / 1.5) ** 2 + (v / 1) ** 2 < 1);
  assert.deepEqual(cells, ['.1111.', '111111', '111111', '.1111.']);
  assert.deepEqual(cellsLike(1, 1, () => false).length, 2);
});

test('the outline of a form lies on its edge, a ring has two', () => {
  const fig = /** @type {any} */ (readShape({ keyframes: [{ at: 0, form: 'circle', x: 0.5, y: 0.5, w: 4, h: 2 }] }));
  const pose = poseAt(fig, 0, /** @type {any} */ (BLACK));
  const d = poseDistance(fig, pose);
  const lines = outlineOf(d, 2, 1, stepFor(2, 1));
  assert.equal(lines.length, 1);
  for (let i = 0; i < lines[0].length; i += 2) assert.ok(Math.abs((lines[0][i] / 2) ** 2 + (lines[0][i + 1] / 1) ** 2 - 1) < 0.03);
  const ring = /** @type {any} */ (readShape({ keyframes: [{ at: 0, form: 'square', x: 0.5, y: 0.5, w: 4, h: 4, line: 1 }] }));
  assert.equal(outlineOf(poseDistance(ring, poseAt(ring, 0, /** @type {any} */ (BLACK))), 2, 2, 0.1).length, 2);
  assert.match(pathOf(lines, 2, 1, 24), /^M[\d.]+ [\d.]+L.*Z$/);
});
