import test from 'node:test';
import assert from 'node:assert/strict';
import { MAX_RATE, MIN_RATE, SIZE_PRESETS, fetchEvery, fitSize, screenHref, screenRoute, sizeText } from '../js/lib/screen-window.js';

test('a dashboard window has a page of its own', () => {
  assert.equal(screenHref('window:1'), '#/screen/window%3A1');
  assert.equal(screenRoute('#/screen/window%3A1'), 'window:1');
  assert.equal(screenRoute('#/screen/window:2/'), 'window:2');
  assert.equal(screenRoute(screenHref('a b/c')), 'a b/c');
  for (const other of ['', '#/screens', '#/screen', '#/screen/', '#/screen/a/b', '#/devices/window%3A1/screen', '#/screen/%E0%A4%A']) {
    assert.equal(screenRoute(other), null, other);
  }
});

test('the picture is fetched at the frame rate, within limits', () => {
  assert.equal(fetchEvery(10), 100);
  assert.equal(fetchEvery(4), 250);
  assert.equal(fetchEvery(60), Math.round(1000 / MAX_RATE));
  assert.equal(fetchEvery(0.5), 1000 / MIN_RATE, 'often enough to keep the service drawing it');
  assert.equal(fetchEvery(undefined), 100);
  assert.ok(1000 / MIN_RATE < 4000, 'within the service’s 4 s');
});

test('big monitors get a smaller picture of their shape', () => {
  assert.deepEqual(fitSize(1920, 480), { width: 1920, height: 480 });
  assert.deepEqual(fitSize(2560, 1600), { width: 2560, height: 1600 });
  const uhd = fitSize(3840, 2160);
  assert.deepEqual(uhd, { width: 2698, height: 1517 }, 'the Candela app gives the same');
  assert.ok(uhd.width * uhd.height <= 2560 * 1600);
  assert.ok(Math.abs(uhd.width / uhd.height - 16 / 9) < 0.01);
  assert.deepEqual(fitSize(7680, 300, { max_pixels: 1e9, max_side: 7680, min_side: 64 }), { width: 7680, height: 300 });
  assert.deepEqual(fitSize(10000, 100, { max_pixels: 1e9, max_side: 7680, min_side: 64 }), { width: 7680, height: 76 });
  assert.deepEqual(fitSize(30, 20), { width: 64, height: 64 }, 'at least the smallest side');
  for (const p of SIZE_PRESETS) assert.ok(p.width * p.height <= 2560 * 1600 && p.label, sizeText(p.width, p.height));
  assert.equal(sizeText(1920, 480), '1920 × 480');
});
