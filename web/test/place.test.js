import { test } from 'node:test';
import assert from 'node:assert/strict';
import { placeAtPoint, placeBox } from '../js/lib/place.js';

const view = { width: 1280, height: 800 };
const button = (left, top, width = 100, height = 32) => ({ left, top, width, height });

test('a box goes where it is asked when it fits', () => {
  assert.deepEqual(placeBox(button(100, 100), { width: 200, height: 150 }, view),
    { left: 100, top: 136, placement: 'bottom-start', maxWidth: 1264, maxHeight: 656 });
  assert.equal(placeBox(button(100, 100), { width: 200, height: 150 }, view, { placement: 'bottom-end' }).left, 0 + 8, 'end aligned, then shifted into the window');
  assert.equal(placeBox(button(500, 100), { width: 200, height: 150 }, view, { placement: 'bottom-end' }).left, 400);
  assert.equal(placeBox(button(500, 100), { width: 200, height: 150 }, view, { placement: 'bottom' }).left, 450, 'centred');
  const above = placeBox(button(500, 400), { width: 200, height: 150 }, view, { placement: 'top-start' });
  assert.deepEqual([above.top, above.placement], [400 - 4 - 150, 'top-start']);
  const beside = placeBox(button(500, 400), { width: 200, height: 150 }, view, { placement: 'right-start', gap: 8 });
  assert.deepEqual([beside.left, beside.top, beside.placement], [608, 400, 'right-start']);
});

test('it flips to the other side when its own has no room and the other has more', () => {
  const low = placeBox(button(100, 700), { width: 200, height: 150 }, view);
  assert.deepEqual([low.top, low.placement], [700 - 4 - 150, 'top-start']);
  const high = placeBox(button(100, 20), { width: 200, height: 150 }, view, { placement: 'top' });
  assert.deepEqual([high.top, high.placement], [56, 'bottom']);
  const edge = placeBox(button(1200, 300), { width: 200, height: 150 }, view, { placement: 'right-start' });
  assert.deepEqual([edge.left, edge.placement], [1200 - 4 - 200, 'left-start']);
  // Neither side has room: it stays on the side with more, and gets a maximum height.
  const tall = placeBox(button(100, 300), { width: 200, height: 900 }, view);
  assert.deepEqual([tall.top, tall.placement, tall.maxHeight], [336, 'bottom-start', 800 - 332 - 4 - 8]);
  const tallLow = placeBox(button(100, 600), { width: 200, height: 900 }, view);
  assert.deepEqual([tallLow.top, tallLow.placement, tallLow.maxHeight], [8, 'top-start', 600 - 4 - 8]);
});

test('it shifts along its side to stay in the window, keeping the pad free', () => {
  assert.equal(placeBox(button(1250, 100, 30), { width: 200, height: 100 }, view).left, 1280 - 8 - 200);
  assert.equal(placeBox(button(-50, 100, 30), { width: 200, height: 100 }, view, { placement: 'bottom-end' }).left, 8);
  // Wider than the window: from the pad, as wide as the window lets it be.
  const wide = placeBox(button(10, 100), { width: 2000, height: 100 }, view);
  assert.deepEqual([wide.left, wide.maxWidth], [8, 1264]);
  // A phone.
  const phone = placeBox(button(300, 60, 44, 44), { width: 280, height: 200 }, { width: 360, height: 640 }, { placement: 'bottom-end' });
  assert.deepEqual([phone.left, phone.top], [344 - 280, 108], 'its end lines up with the button’s end');
});

test('a box at a point (a context menu) opens right of and below it, to its left and above it at the window’s edges', () => {
  const menu = { width: 220, height: 300 };
  assert.deepEqual(placeAtPoint({ x: 100, y: 100 }, menu, view), { left: 100, top: 100, placement: 'bottom-start', maxHeight: 784 });
  // At the right edge: its right side at the point.
  assert.deepEqual(placeAtPoint({ x: 1200, y: 100 }, menu, view), { left: 980, top: 100, placement: 'bottom-end', maxHeight: 784 });
  // At the foot: its bottom at the point.
  assert.deepEqual(placeAtPoint({ x: 100, y: 700 }, menu, view), { left: 100, top: 400, placement: 'top-start', maxHeight: 784 });
  // The bottom right corner: both.
  assert.deepEqual(placeAtPoint({ x: 1270, y: 790 }, menu, view), { left: 1050, top: 490, placement: 'top-end', maxHeight: 784 });
});

test('a box at a point that fits on neither side shifts into the window, and one too tall scrolls', () => {
  const narrow = { width: 1000, height: 200 };
  const small = { width: 1100, height: 500 };
  // Too wide for either side of the point: shifted, kept 8 px from the edge.
  assert.equal(placeAtPoint({ x: 600, y: 100 }, narrow, small).left, 92);
  // Too high for either side: from the top, as high as the window allows.
  const tall = placeAtPoint({ x: 100, y: 250 }, { width: 200, height: 900 }, { width: 1280, height: 500 });
  assert.deepEqual([tall.top, tall.maxHeight], [8, 484]);
  const short = placeAtPoint({ x: 100, y: 250 }, { width: 200, height: 300 }, { width: 1280, height: 500 });
  assert.deepEqual([short.top, short.placement], [192, 'bottom-start'], 'fits neither below nor above: up as far as it must');
});
