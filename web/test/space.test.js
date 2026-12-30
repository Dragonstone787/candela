import { test } from 'node:test';
import assert from 'node:assert/strict';
import { allInParts, deviceAspect, deviceSpace, isHeaderPart, isOnePart, isRowPart, offCanvas, rangesToSet, rowDevices, runsToSeq, seqToRuns, setToRanges, shownRects, zoneRect } from '../js/lib/space.js';

test('LED ranges round trip', () => {
  const set = rangesToSet([[0, 2], [5, 5], [9, 20]], 12);
  assert.deepEqual([...set].sort((a, b) => a - b), [0, 1, 2, 5, 9, 10, 11]);
  assert.deepEqual(setToRanges(set), [[0, 2], [5, 5], [9, 11]]);
  assert.deepEqual(setToRanges(new Set()), []);
});

test('device space stacks zones without a rect as bands', () => {
  const pts = deviceSpace([{ led_count: 2, layout: { type: 'linear' } }, { led_count: 1, layout: { type: 'single' } }]);
  assert.deepEqual([...pts].map((v) => Math.round(v * 100) / 100), [0.25, 0.25, 0.75, 0.25, 0.5, 0.75]);
  const ring = deviceSpace([{ led_count: 4, layout: { type: 'ring' }, rect: [0, 0, 0.5, 0.5] }]);
  assert.equal(ring.length, 8);
  assert.ok([...ring].every((v) => v >= 0 && v <= 0.5));
  assert.equal(zoneRect({ rect: [1, 2] }), null);
});

test('device space takes in what hangs below a board, as the engine does', () => {
  const pts = deviceSpace([
    { led_count: 1, layout: { type: 'single' }, rect: [0, 0, 1, 1] },
    { led_count: 2, layout: { type: 'linear' }, rect: [0, 1.2, 1, 0.8] },
    { led_count: 0, layout: { type: 'linear' }, rect: [0, 3, 1, 0.5] },
  ]);
  assert.deepEqual([...pts].map((v) => Math.round(v * 100) / 100), [0.5, 0.25, 0.25, 0.8, 0.75, 0.8]);
});

test('what is on a board’s headers has its own box; the board keeps its', () => {
  const placement = { x: 1, y: 1, w: 15, h: 19 };
  const strip = { zone: 1, header: 'ADD_GEN2_3', label: 'ADD_GEN2_3', x: 1, y: 21, w: 17, h: 1 };
  const own = { zone: 2, name: 'Mine', x: 40, y: 1, w: 5, h: 1 };
  const board = { kind: 'motherboard', placement, parts: [strip, own], led_start: 0, led_count: 2 };
  assert.ok(isHeaderPart(strip) && !isHeaderPart(own) && !isRowPart(strip));
  assert.deepEqual(shownRects(board, false), [placement, strip]);
  assert.deepEqual(shownRects(board, true), [strip, own]);
  assert.equal(rowDevices({ devices: [board], leds: [[0, 0, 0, 0, 0, 0], [0, 0, 0, 1, 0, 0]] }).size, 0, 'never placed as its rows');
});

test('devices that aren’t linked aren’t on the canvas, but a board under something shown is', () => {
  /** @type {Record<string, string | null>} */
  const modes = { board: 'own', ram: 'linked', gpu: 'linked', aio: 'linked', fan: 'off', keys: 'linked', dark: null };
  const board = { id: 'board', kind: 'motherboard', link: 'l' };
  const at = (...devices) => { const { hidden, bases } = offCanvas({ devices }, (id) => modes[id]); return [[...hidden], [...bases]]; };
  assert.deepEqual(at(board, { id: 'fan', kind: 'fan', link: 'l' }, { id: 'keys', kind: 'keyboard' }, { id: 'dark', kind: 'motherboard' }), [[0, 1], []]);
  assert.deepEqual(at(board, { id: 'ram', kind: 'memory', link: 'l' }), [[], [0]]);
  assert.deepEqual(at(board, { id: 'ram', kind: 'memory', link: 'other' }), [[0], []]);
  assert.deepEqual(at({ ...board, link: null }, { id: 'gpu', kind: 'gpu', mount: { board: 'board', slot: 'PCIEX16_1' } }), [[], [0]]);
  assert.deepEqual(at(board, { id: 'aio', kind: 'cooler', parts: [{ zone: 0, link: 'l' }] }), [[], [0]]);
  // What sits on it isn't linked either.
  modes.ram = 'builtin';
  assert.deepEqual(at(board, { id: 'ram', kind: 'memory', link: 'l' }), [[0, 1], []]);
  assert.deepEqual(offCanvas(null, () => 'own'), { hidden: new Set(), bases: new Set() });
});

test('aspect follows the zones', () => {
  assert.equal(deviceAspect(null, [{ layout: { type: 'linear' } }]), 6);
  assert.equal(deviceAspect(null, [{ layout: { type: 'matrix', width: 20, height: 5 } }]), 4);
  assert.equal(deviceAspect({ w: 100, h: 50 }, []), 2);
});

test('a fill order reads as runs, both ways', () => {
  assert.deepEqual(runsToSeq([[0, 3], [7, 5]], 10), [0, 1, 2, 3, 7, 6, 5]);
  assert.deepEqual(seqToRuns([0, 1, 2, 3, 7, 6, 5]), [[0, 3], [7, 5]]);
  assert.deepEqual(seqToRuns([3, 2, 1, 5, 6, 4]), [[3, 1], [5, 6], [4, 4]]);
  assert.deepEqual(seqToRuns([]), []);
  // Each LED once, the first time it comes; LEDs past the end and junk are left out.
  assert.deepEqual(runsToSeq([[0, 2], [1, 4]], 10), [0, 1, 2, 3, 4]);
  assert.deepEqual(runsToSeq([[8, 12], [-3, 0], 'x', null], 10), [8, 9, 0]);
  assert.deepEqual(runsToSeq([[12, 5]], 10), [9, 8, 7, 6, 5]);
  assert.deepEqual(runsToSeq(null, 10), []);
  assert.deepEqual(runsToSeq([[0, 3]], 0), []);
  // A huge run is cut to the device, not walked.
  assert.deepEqual(runsToSeq([[0, 1e12]], 3), [0, 1, 2]);
  assert.deepEqual(runsToSeq([[1e12, -1e12]], 3), [2, 1, 0]);
});

test('a fill order survives the round trip', () => {
  let seed = 7;
  const rand = (k) => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed % k; };
  for (let t = 0; t < 200; t++) {
    const n = 1 + rand(40);
    const pool = Array.from({ length: n }, (_, i) => i);
    const seq = [];
    while (pool.length && rand(5)) seq.push(...pool.splice(rand(pool.length), 1));
    assert.deepEqual(runsToSeq(seqToRuns(seq), n), seq);
  }
});

test('a hub whose every LED is in its rows is placed as its rows; other devices keep their box', () => {
  const row = (k, group) => ({ zone: k, start: 0, count: null, name: '', ...(group ? { group } : {}), x: 0, y: k * 8, w: 20, h: 7.5 });
  const leds = (dev, parts) => parts.map((part) => [0.1, 0.1, dev, part, 0.5, 0.5]);
  const layout = {
    canvas: [100, 100],
    devices: [
      // A hub, every LED in a row.
      { id: 'hub', led_start: 0, led_count: 3, parts: [row(0, 'Port 1'), row(1, 'Port 2'), row(2, 'Port 3')] },
      // A strip split into runs that hold all its LEDs: still a device of its own.
      { id: 'strip', led_start: 3, led_count: 2, parts: [row(0), row(0)] },
      // A hub with a row and LEDs of its own (a row still to come).
      { id: 'half', led_start: 5, led_count: 2, parts: [row(0, 'Port 1')] },
      { id: 'plain', led_start: 7, led_count: 1, parts: [] },
    ],
    leds: [...leds(0, [0, 1, 2]), ...leds(1, [0, 1]), ...leds(2, [0, -1]), ...leds(3, [-1])],
  };
  assert.deepEqual([...allInParts(layout)], [0, 1]);
  assert.deepEqual([...rowDevices(layout)], [0]);
  assert.equal(isRowPart(row(0, 'Port 1')), true);
  assert.equal(isRowPart(row(0)), false);
  // An older service sends no parts with its LEDs: every device keeps its box.
  assert.deepEqual([...rowDevices({ ...layout, leds: layout.leds.map((l) => l.slice(0, 3)) })], []);
});

test('a cooler that is only its pump head is one item once that is a part; one with fans of its own stays two', () => {
  const pump = { zone: 0, start: 0, count: null, name: '', x: 35, y: 22, w: 4.5, h: 4.5 };
  const zones = (/** @type {number} */ n) => Array.from({ length: n }, (_, i) => ({ name: `Zone ${i}`, led_count: 1 }));
  const cooler = { id: 'aio', kind: 'cooler', name: 'AIO', led_start: 0, led_count: 1, parts: [pump], zones: zones(1) };
  const layout = (/** @type {any} */ d, /** @type {number[]} */ parts) => ({ canvas: [100, 100], devices: [d], leds: parts.map((p) => [0.1, 0.1, 0, p, 0.5, 0.5]) });
  assert.deepEqual([...rowDevices(layout(cooler, [0]))], [0]);
  // Not placed on its own, or with fans still in the cooler's own box: that box stays.
  assert.deepEqual([...rowDevices(layout({ ...cooler, parts: [] }, [-1]))], []);
  assert.deepEqual([...rowDevices(layout({ ...cooler, zones: zones(2), led_count: 2 }, [0, -1]))], []);
  // Runs of the pump's LEDs, and a board with one header in use, keep theirs too.
  assert.equal(isOnePart({ ...cooler, parts: [{ ...pump, count: 1 }] }), false);
  assert.equal(isOnePart({ ...cooler, kind: 'motherboard' }), false);
});
