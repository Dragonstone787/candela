// Device drawings without the DOM (js/lib/drawing.js): a drawing checked from
// the service's answer, the generic drawings made from a device's zones, the
// drawing of a screen, and the LED geometry the device pictures draw from. The
// device pages (drawings.js) and the kit's <cd-device-art> both draw from it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { genericDrawing, ledGeometry, medianPitch, nearestLed, normalizeDrawing, screenDrawing, zoneLeds } from '../js/lib/drawing.js';

/** @param {number} a @param {number} b */
const near = (a, b, eps = 1e-6) => Math.abs(a - b) < eps;
/** @param {any} d @param {string} role */
const roles = (d, role) => d.paths.filter((/** @type {any} */ p) => p.role === role);

test('a drawing from the service is checked: bad answers are refused, missing parts get defaults', () => {
  for (const bad of [null, 'x', [], {}, { size_mm: [10, 10] }, { size_mm: [0, 10], leds: [] }, { size_mm: ['120', 60], leds: [] }, { size_mm: [10, 10], leds: 'x' }]) {
    assert.equal(normalizeDrawing(bad), null, JSON.stringify(bad));
  }
  const d = normalizeDrawing({
    size_mm: [120, 60],
    leds: [{ x: 1, y: 2 }, 'junk', { x: 3, y: 4, w: 5, h: 6, shape: 'key', zone: 2, copies: [[1, 2], [3], 'x', [5, 6, 7]] }],
    paths: [{ role: 'body', d: 'M0 0h1' }, { d: 5 }, 'x'],
    zones: [{ name: 'Fan' }, 'x'],
    slots: [{ kind: 'fan', rect_mm: [0, 0, 1, 1] }, { kind: 'fan', rect_mm: [0, 0] }, { rect_mm: [0, 0, 1, 1] }],
    exact: false,
    screen: 'none',
  }, 7);
  assert.ok(d);
  assert.deepEqual(d.size_mm, [120, 60]);
  assert.deepEqual(d.leds, [
    { x: 1, y: 2, w: 0, h: 0, shape: 'dot', zone: 0, copies: [] },
    { x: 3, y: 4, w: 5, h: 6, shape: 'key', zone: 2, copies: [[1, 2], [5, 6]] },
  ]);
  assert.deepEqual(d.paths, [{ role: 'body', d: 'M0 0h1' }]);
  assert.deepEqual(d.zones, [{ name: 'Fan' }]);
  assert.deepEqual(d.slots, [{ kind: 'fan', rect_mm: [0, 0, 1, 1] }]);
  assert.equal(d.exact, false);
  assert.equal(d.screen, null);
  assert.equal(d.driverLeds, 7);
  assert.equal(normalizeDrawing({ size_mm: [1, 1], leds: [] })?.exact, true, 'exact unless the service says not');
});

test('a fan is drawn as a 120 mm frame with its LEDs on a ring inside it', () => {
  const d = genericDrawing({ info: { kind: 'fan', vendor: 'Pretend' }, zones: [{ name: 'Fan', led_count: 16, layout: { type: 'ring' } }] }, { kindLabel: 'Fan', driverLeds: 16 });
  assert.deepEqual(d.size_mm, [120, 120]);
  assert.equal(d.leds.length, 16);
  assert.equal(d.exact, false);
  assert.equal(d.client, true);
  assert.equal(d.driverLeds, 16);
  assert.deepEqual(d.product, { id: null, name: 'Generic fan', vendor: 'Pretend', variant: null });
  assert.equal(d.screen, null);
  assert.equal(roles(d, 'body').length, 1);
  // The first LED is at the top, the ring centred in the frame.
  assert.ok(near(d.leds[0].x, 60) && near(d.leds[0].y, 6, 1e-4), JSON.stringify(d.leds[0]));
  for (const l of d.leds) {
    assert.equal(l.shape, 'dot');
    assert.equal(l.w, 4.5);
    assert.ok(Math.hypot(l.x - 60, l.y - 60) < 60, 'inside the frame');
  }
  assert.deepEqual(d.zones.map((/** @type {any} */ z) => [z.name, z.start, z.count]), [['Fan', 0, 16]]);
  assert.equal(genericDrawing({ info: { kind: 'fan' }, zones: [] }).product.name, 'Generic device', 'without a kind name');
});

test('memory, a graphics card and a strip get their own shapes, the LEDs in a row along them', () => {
  const memory = genericDrawing({ info: { kind: 'memory' }, zones: [{ led_count: 10, layout: { type: 'linear' } }] });
  assert.deepEqual(memory.size_mm, [133.35, 42]);
  assert.equal(roles(memory, 'diffuser').length, 1);
  assert.equal(memory.zones[0].name, 'Zone 1');
  const xs = memory.leds.map((/** @type {any} */ l) => l.x);
  assert.ok(xs.every((/** @type {number} */ x, /** @type {number} */ i) => i === 0 || x > xs[i - 1]), 'left to right');
  assert.ok(xs[0] >= 7 && xs[9] <= 133.35 - 7);
  assert.ok(memory.leds.every((/** @type {any} */ l) => l.y === 7.5));

  const gpu = genericDrawing({ info: { kind: 'gpu' }, zones: [{ led_count: 22, layout: { type: 'linear' } }] });
  assert.deepEqual(gpu.size_mm, [304, 120]);
  assert.equal(gpu.leds.length, 22);

  const strip = genericDrawing({ info: { kind: 'strip' }, zones: [{ led_count: 60, layout: { type: 'linear' } }] });
  assert.ok(near(strip.size_mm[0], 1000) && strip.size_mm[1] === 12, '60 LEDs a metre');
  assert.ok(strip.leds.every((/** @type {any} */ l) => l.shape === 'rect' && near(l.h, l.w * 0.7)));
  const short = genericDrawing({ info: { kind: 'strip' }, zones: [{ led_count: 1, layout: { type: 'single' } }] });
  assert.equal(short.size_mm[0], 40, 'a short strip is still drawn');
});

test('a keyboard gets a key for every LED of its matrix, each LED on its key', () => {
  const map = [0, 1, null, 2, 3, 4, null, 5];
  const d = genericDrawing({ info: { kind: 'keyboard' }, zones: [{ name: 'Keys', led_count: 6, layout: { type: 'matrix', width: 4, height: 2, map } }] });
  assert.ok(near(d.size_mm[0], 4 * 19.05 + 16) && near(d.size_mm[1], 2 * 19.05 + 16));
  const keys = roles(d, 'detail');
  assert.equal(keys.length, 1);
  assert.equal(keys[0].d.match(/M/g).length, 6, 'one key per LED, none for the gaps');
  assert.equal(d.leds.length, 6);
  d.leds.forEach((/** @type {any} */ l, /** @type {number} */ k) => {
    const cell = map.indexOf(k);
    assert.equal(l.shape, 'key');
    assert.ok(near(l.x, 8 + ((cell % 4) + 0.5) * 19.05, 1e-3) && near(l.y, 8 + (Math.floor(cell / 4) + 0.5) * 19.05, 1e-3), `LED ${k}`);
  });
});

test('an AIO is drawn as fans above a pump head, whose screen is where the picture goes', () => {
  const zones = [
    { name: 'Fans', led_count: 24, layout: { type: 'ring' }, rect: [0, 0, 1, 0.42] },
    { name: 'Pump', led_count: 16, layout: { type: 'ring' }, rect: [0.3, 0.5, 0.4, 0.46] },
  ];
  const d = genericDrawing({ info: { kind: 'cooler' }, zones }, { lcd: { id: 'lcd' }, kindLabel: 'AIO cooler' });
  assert.deepEqual(d.size_mm, [360, 360]);
  assert.equal(d.product.name, 'Generic aio cooler');
  assert.equal(roles(d, 'body').length, 4, 'three fan frames and the pump head');
  assert.equal(roles(d, 'screen').length, 1);
  assert.deepEqual(d.zones.map((/** @type {any} */ z) => [z.name, z.start, z.count]), [['Fans', 0, 24], ['Pump', 24, 16]]);
  assert.equal(d.screen?.lcd, 'lcd');
  const [x, y, w, h] = d.screen.rect_mm;
  assert.ok(x > 0.3 * 360 && x + w < 0.7 * 360 && y > 0.5 * 360 && y + h < 0.96 * 360, 'the screen sits on the pump head');
  // The pump's LEDs ring its head.
  for (const l of d.leds.slice(24)) assert.ok(l.x >= 0.3 * 360 && l.x <= 0.7 * 360 && l.y >= 0.5 * 360, JSON.stringify(l));

  const plain = genericDrawing({ info: { kind: 'cooler' }, zones });
  assert.equal(plain.screen, null, 'no screen without one');
  assert.equal(roles(plain, 'screen').length, 0);
});

test('a device without zones is a plain body, and its LEDs (none) are fine', () => {
  const d = genericDrawing({ info: { kind: 'other' }, zones: [] });
  assert.deepEqual(d.size_mm, [160, 160]);
  assert.deepEqual(d.paths.map((/** @type {any} */ p) => p.role), ['body']);
  assert.deepEqual(d.leds, []);
  assert.deepEqual(ledGeometry(d).n, 0);
  assert.deepEqual(genericDrawing(null).size_mm, [160, 160]);
});

test('a screen of its own is drawn as its panel, about 120 mm on its long side, round or not', () => {
  const round = screenDrawing({ id: 'lcd1', name: 'Pump screen', info: { width: 480, height: 480, shape: 'round', vendor: 'Pretend' } });
  assert.deepEqual(round.size_mm, [132, 132]);
  assert.deepEqual(round.screen, { lcd: 'lcd1', rect_mm: [6, 6, 120, 120], round: true });
  assert.deepEqual(round.product, { id: null, name: 'Pump screen', vendor: 'Pretend', variant: '480×480 screen' });
  assert.match(roles(round, 'screen')[0].d, /a60 60/, 'a circle');
  const wide = screenDrawing({ id: 'lcd2', name: 'Case screen', info: { width: 320, height: 240 } });
  assert.deepEqual(wide.size_mm, [132, 102]);
  assert.deepEqual(wide.screen.rect_mm, [6, 6, 120, 90]);
  assert.equal(wide.screen.round, false);
  assert.deepEqual(screenDrawing({ id: 'x', name: 'Unknown' }).size_mm, [132, 132], 'size unknown: 480 × 480');
  const digits = screenDrawing({ id: 'd', name: 'Cooler display', info: { width: 0, height: 0 } });
  assert.deepEqual(digits.size_mm, [132, 52], 'no pixels: a 3:1 strip');
  assert.equal(digits.product.variant, 'digit display');
});

test('LED geometry: positions, shapes and copies flat for a frame loop, and the usual pitch', () => {
  const g = ledGeometry({
    size_mm: [100, 50],
    leds: [
      { x: 10, y: 10, w: 4, h: 4, shape: 'dot', copies: [[90, 10]] },
      { x: 15, y: 10, w: 4, h: 3, shape: 'rect' },
      { x: 20, y: 10, w: 13, h: 13, shape: 'key', copies: [[80, 40], [85, 40]] },
    ],
  });
  assert.equal(g.n, 3);
  assert.deepEqual([...g.lx], [10, 15, 20]);
  assert.deepEqual([...g.lh], [4, 3, 13]);
  assert.deepEqual([...g.shape], [0, 1, 2]);
  assert.deepEqual(g.copies, [0, 90, 10, 2, 80, 40, 2, 85, 40]);
  assert.equal(g.pitchMm, 5);
  assert.equal(ledGeometry({ size_mm: [100, 50], leds: [{ x: 1, y: 1, w: 2, h: 2 }] }).pitchMm, 10, 'one LED: a tenth of the drawing');
});

test('the pitch is the median distance to the nearest other LED, ignoring LEDs at the same spot', () => {
  assert.equal(medianPitch([0, 0, 3, 4], 1), 5);
  assert.equal(medianPitch([0, 0, 0, 0, 6, 8], 1), 10);
  assert.equal(medianPitch([0, 0], 7), 7);
  assert.equal(medianPitch([], 7), 7);
});

test('the LED under the pointer is the nearest one within reach, or none', () => {
  const lx = [0, 10, 20], ly = [0, 0, 0];
  assert.equal(nearestLed(lx, ly, 3, 9, 1, 5), 1);
  assert.equal(nearestLed(lx, ly, 3, 16, 0, 5), 2);
  assert.equal(nearestLed(lx, ly, 3, 5, 30, 5), -1, 'nothing within reach');
  assert.equal(nearestLed(lx, ly, 2, 20, 0, 5), -1, 'only the first n LEDs count');
  assert.equal(nearestLed([], [], 0, 0, 0, 5), -1);
});

test('a zone marks its own LEDs on the drawing, cut to the LEDs it has', () => {
  const dr = { zones: [{ start: 0, count: 20 }, { start: 20, count: 20 }, { start: 40, count: 0 }, { start: 35, count: 20 }], leds: new Array(50).fill({}) };
  assert.deepEqual(zoneLeds(dr, 0), [0, 20]);
  assert.deepEqual(zoneLeds(dr, 1), [20, 40]);
  assert.equal(zoneLeds(dr, 2), null, 'a zone without LEDs');
  assert.deepEqual(zoneLeds(dr, 3), [35, 50], 'cut to the drawing');
  assert.equal(zoneLeds(dr, 9), null);
  assert.equal(zoneLeds(dr, null), null);
  assert.equal(zoneLeds(null, 0), null);
});
