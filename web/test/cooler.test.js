import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  choiceLabel, pairingText, PORT_COLORS, RING_CHECK_MS, RING_COLOR, ringCheck, ringCheckText, screenOptions, screenValue,
} from '../js/lib/cooler.js';

/** A COMMANDER CORE's zones: the pump head's ring, then a fan on each port given. @param {number} ring @param {number[]} ports */
const zones = (ring, ports) => [
  ...(ring ? [{ name: 'Pump · H150i ELITE LCD pump head', led_count: ring }] : []),
  ...ports.map((p) => ({ name: `Fan ${p} · ML120 RGB ELITE`, led_count: 8 })),
];

test('the ring check lights the ring red and each fan port in its own colour, the rest dark', () => {
  const check = ringCheck(zones(24, [1, 2, 3, 4, 5, 6]));
  assert.deepEqual(check, {
    ranges: [
      { start: 0, count: 24, color: '#ff0000' },
      { start: 24, count: 8, color: '#00ff00' },
      { start: 32, count: 8, color: '#0000ff' },
      { start: 40, count: 8, color: '#ffffff' },
      { start: 48, count: 8, color: '#ffff00' },
      { start: 56, count: 8, color: '#ff00ff' },
      { start: 64, count: 8, color: '#00ffff' },
    ],
    fill: '#000000',
    ms: RING_CHECK_MS,
  });
  assert.equal(RING_COLOR, '#ff0000');
  assert.ok(RING_CHECK_MS <= 10000, 'the longest highlight the service takes');
  // A fan's colour is its port's, also with a port left empty.
  assert.deepEqual(ringCheck(zones(29, [2, 5]))?.ranges, [
    { start: 0, count: 29, color: RING_COLOR },
    { start: 29, count: 8, color: PORT_COLORS[1] },
    { start: 37, count: 8, color: PORT_COLORS[4] },
  ]);
  // Other zones (a strip on an RGB port) stay dark but count.
  assert.deepEqual(ringCheck([{ name: 'Pump · ring', led_count: 24 }, { name: 'RGB port', led_count: 10 }, { name: 'Fan 2 · x', led_count: 8 }])?.ranges, [
    { start: 0, count: 24, color: RING_COLOR },
    { start: 34, count: 8, color: PORT_COLORS[1] },
  ]);
});

test('no ring check without a pump head ring', () => {
  assert.equal(ringCheck(zones(0, [1, 2])), null, 'the ring not lit');
  assert.equal(ringCheck([]), null);
  assert.equal(ringCheck(undefined), null);
});

test('the check says what to look for', () => {
  const text = ringCheckText(zones(24, [1, 2, 3, 4]));
  assert.match(text, /^For 10 seconds the ring lights red and each fan in its port’s colour \(port 1 green, port 2 blue, port 3 white, …\)\./);
  assert.match(text, /too large/);
  assert.match(text, /too small/);
  assert.match(ringCheckText(zones(24, [])), /the fans dark/);
});

test('the screen line says which cap and why, or why none', () => {
  const cap = { id: 'corsair_lcd:1b1c:0c33:A1', name: 'iCUE ELITE LCD', serial: 'A1' };
  assert.equal(pairingText(null), '');
  assert.equal(pairingText({ screen: cap.id, how: 'only', pick: null, choices: [cap] }), 'Its screen is iCUE ELITE LCD (serial …A1), the only LCD cap connected.');
  assert.equal(pairingText({ screen: cap.id, how: 'picked', pick: cap.id, choices: [cap] }), 'Its screen is iCUE ELITE LCD (serial …A1), as you picked.');
  assert.match(pairingText({ screen: cap.id, how: 'hub', pick: null, choices: [cap] }), /same USB hub/);
  assert.match(pairingText({ screen: null, how: null, pick: null, choices: [cap, { ...cap, id: 'x', serial: 'B2' }] }), /can’t tell which LCD cap/);
  assert.match(pairingText({ screen: null, how: null, pick: null, choices: [] }), /No LCD cap is connected/);
  assert.match(pairingText({ screen: null, how: null, pick: 'none', choices: [cap] }), /^No screen/);
  assert.match(pairingText({ screen: null, how: null, pick: 'missing', choices: [] }), /isn’t connected/);
});

test('the screen picker: Candela’s rule, each cap, none', () => {
  const cap = { id: 'corsair_lcd:1b1c:0c33:A1', name: 'iCUE ELITE LCD', serial: 'A1' };
  assert.deepEqual(screenOptions({ choices: [cap], pick: null }), [
    { value: 'auto', label: 'Let Candela pair it' },
    { value: cap.id, label: 'iCUE ELITE LCD (serial …A1)' },
    { value: 'none', label: 'No screen' },
  ]);
  assert.deepEqual(screenOptions({ choices: [], pick: 'missing' }).map((o) => o.value), ['auto', 'missing', 'none']);
  assert.equal(screenOptions({ choices: [], pick: 'missing' })[1].disabled, true);
  assert.equal(screenValue({ pick: null }), 'auto');
  assert.equal(screenValue({ pick: cap.id }), cap.id);
  assert.equal(screenValue({ pick: 'none' }), 'none');
  assert.equal(screenValue(undefined), 'auto');
  assert.equal(choiceLabel({ id: 'x' }), 'x');
});
