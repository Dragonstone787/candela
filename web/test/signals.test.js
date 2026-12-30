import { test } from 'node:test';
import assert from 'node:assert/strict';
import { RECENT_MAX, rememberSignal, signalOptions, signalTitle } from '../js/lib/signals.js';

test('signals for pickers: catalog first, then sensors under their hardware', () => {
  const items = signalOptions({
    signals: { 'cpu.temp': 52.3, 'sensor:gpu/hot': 70, 'war_thunder.speed': 300, 'misc.x': 1 },
    catalog: [{ name: 'cpu.temp', description: 'CPU temperature', unit: '°C' }],
    sensors: [{ name: 'sensor:gpu/hot', label: 'Hot spot', hardware: 'RTX 5090', kind: 'temperature', unit: '°C' }],
  }, { games: [{ id: 'war_thunder', name: 'War Thunder' }] });
  assert.deepEqual(items.map((i) => [i.value, i.group]), [
    ['cpu.temp', 'Hardware'], ['sensor:gpu/hot', 'RTX 5090'], ['war_thunder.speed', 'War Thunder'], ['misc.x', 'Other'],
  ]);
  assert.equal(items[0].detail, '52.3 °C');
  assert.equal(signalTitle(items, 'sensor:gpu/hot'), 'Hot spot (RTX 5090)');
  assert.equal(signalTitle(items, 'cpu.temp'), 'CPU temperature');
  assert.equal(signalTitle(items, 'unknown'), 'unknown');
});

test('an audio layer’s own sound isn’t offered for bindings', () => {
  const items = signalOptions({ signals: { 'audio.src.1a2b3c4d.level': 0.5, 'my.value': 1 }, catalog: [] }, null);
  assert.deepEqual(items.map((i) => i.value), ['my.value']);
});

test('the recently used signals: newest first, once each, a few', () => {
  assert.deepEqual(rememberSignal(['a', 'b'], 'b'), ['b', 'a']);
  assert.deepEqual(rememberSignal('junk', 'x'), ['x']);
  assert.equal(rememberSignal(Array.from({ length: 20 }, (_, i) => `s${i}`), 'new').length, RECENT_MAX);
});
