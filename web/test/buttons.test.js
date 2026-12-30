// The buttons of a stick, a gamepad or a Stream Deck as keys to draw (lib/buttons.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buttonBoard, heldOn } from '../js/lib/buttons.js';

const numbered = (/** @type {number} */ n) => Array.from({ length: n }, (_, i) => `Button${i + 1}`);
const hat = (/** @type {number} */ n) => ['Up', 'Right', 'Down', 'Left'].map((way) => `Hat${n}${way}`);
const dial = (/** @type {number} */ n) => ['Left', 'Press', 'Right'].map((way) => `Dial${n}${way}`);
/** Where each key is: `{ Button1: [0, 0] }`. @param {import('../js/lib/buttons.js').Board} board */
const places = (board) => Object.fromEntries(board.keys.map((k) => [k.id, [k.x, k.y].map((v) => Math.round(v * 10) / 10)]));

test('a stick’s buttons stand in rows by their numbers, its hats around their middles', () => {
  const stick = { id: '3344-0194', name: 'Stick', kind: 'stick', keys: [...numbered(20), ...hat(1), ...hat(2)] };
  const board = buttonBoard(stick, 16);
  const at = places(board);
  assert.deepEqual([at.Button1, at.Button16, at.Button17, at.Button20], [[0, 0], [15, 0], [0, 1], [3, 1]]);
  assert.deepEqual([at.Hat1Up, at.Hat1Left, at.Hat1Right, at.Hat1Down], [[1, 2.4], [0, 3.4], [2, 3.4], [1, 4.4]]);
  assert.deepEqual(at.Hat2Left, [3.4, 3.4], 'the second one beside the first');
  assert.deepEqual([board.w, board.h], [16, 5.4]);
  const five = board.keys.find((k) => k.id === 'Button5');
  assert.deepEqual([five?.label, five?.name, five?.own], ['5', 'Button 5', 'Button5@3344-0194']);
  assert.deepEqual(board.keys.filter((k) => k.id.startsWith('Hat1')).map((k) => k.label), ['↑', '←', '→', '↓']);
  assert.equal(board.keys.find((k) => k.id === 'Hat2Up')?.name, 'Hat 2 ↑');
  // On a phone fewer side by side, and the hats under each other.
  const narrow = places(buttonBoard(stick, 6));
  assert.deepEqual([narrow.Button7, narrow.Hat2Up], [[0, 1], [1, 7.8]]);
});

test('hats alone, and nothing at all', () => {
  assert.deepEqual(places(buttonBoard({ id: 'x', name: '', kind: 'gamepad', keys: hat(1) }, 16)).Hat1Up, [1, 0]);
  assert.deepEqual(buttonBoard({ id: 'x', name: '', kind: 'stick', keys: [] }, 16).keys, []);
});

test('a Stream Deck’s keys stand as they do on it, its knobs under them', () => {
  const plus = places(buttonBoard({ id: '0fd9-0084', name: 'Stream Deck +', kind: 'deck', columns: 4, keys: [...numbered(8), ...dial(1), ...dial(2), ...dial(3), ...dial(4)] }, 16));
  assert.deepEqual([plus.Button4, plus.Button5, plus.Dial1, plus.Dial4], [[3, 0], [0, 1], [0, 2.4], [3, 2.4]]);
  const knob = buttonBoard({ id: '0fd9-0084', name: '', kind: 'deck', columns: 4, keys: dial(1) }, 16).keys[0];
  assert.deepEqual([knob.own, knob.turns, knob.round, knob.name], ['Dial1Press@0fd9-0084', ['Dial1Left@0fd9-0084', 'Dial1Right@0fd9-0084'], true, 'Knob 1 pressed']);
  // The Neo's two touch points are at the ends of its bar.
  const neo = places(buttonBoard({ id: '0fd9-009a', name: '', kind: 'deck', columns: 4, keys: numbered(10) }, 16));
  assert.deepEqual([neo.Button8, neo.Button9, neo.Button10], [[3, 1], [0, 2], [3, 2]]);
});

test('what is held on the device lights its key, a knob whichever way', () => {
  const down = ['Button5@3344-0194', 'Hat1Up@3344-0194', 'Button5@3344-0195', 'Dial2Left@3344-0194'];
  assert.deepEqual(heldOn(down, '3344-0194'), ['Button5', 'Hat1Up', 'Dial2']);
  assert.deepEqual(heldOn(down, '3344-0194-0a0b0c0d'), []);
});
