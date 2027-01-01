// Several readings on one graph (js/lib/chart-readings.js): the places they take
// and keep, what can be added to a graph, and what each is called.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { MAX_ADDED, PLACES, STALE_MS, addedTo, keptName, liveOrNone, readingChoices, readingNames, scalesOf, withReading, withoutReading } from '../js/lib/chart-readings.js';

/** @param {string} name @param {string} unit @param {any} [more] */
const entry = (name, unit, more = {}) => ({ name, label: name, unit, group: '', default: false, logged: false, available: true, stored: false, ...more });
const catalogue = new Map([
  entry('gpu.temp', '°C', { logged: true, from: ['nvml/pci-1-0-0/temp'], part: 'gpu:pci-1-0-0' }),
  entry('cpu.load', '%', { logged: true, from: ['system/cpu/load'], part: 'cpu' }),
  entry('sensor:nvml/pci-1-0-0/temp', '°C', { from: ['nvml/pci-1-0-0/temp'], part: 'gpu:pci-1-0-0' }),
  entry('sensor:nvml/pci-2-0-0/temp', '°C', { from: ['nvml/pci-2-0-0/temp'], part: 'gpu:pci-2-0-0' }),
  entry('sensor:nvml/pci-1-0-0/power', 'W', { from: ['nvml/pci-1-0-0/power'], part: 'gpu:pci-1-0-0' }),
  entry('sensor:system/cpu/load', '%', { from: ['system/cpu/load'], part: 'cpu' }),
  entry('fan:hub/1', 'RPM', { logged: true, part: 'dev:hub' }),
].map((e) => [e.name, e]));
const gpu = (/** @type {number} */ n, /** @type {string} */ kind, /** @type {string} */ unit, label = 'Core') => ({
  name: `sensor:nvml/pci-${n}-0-0/${kind}`, label, unit, kind: kind === 'temp' ? 'temperature' : kind, hardware: 'NVIDIA GeForce RTX 5090',
  part: `NVIDIA GeForce RTX 5090 · PCIEX16_${n}`, part_key: `gpu:pci-${n}-0-0`,
});
const signals = {
  catalog: [{ name: 'gpu.temp', description: 'GPU temperature', unit: '°C' }, { name: 'cpu.load', description: 'CPU load', unit: '%' }, { name: 'audio.level', description: 'Sound: loudness', unit: '' }],
  sensors: [
    gpu(1, 'temp', '°C'), gpu(2, 'temp', '°C'), gpu(1, 'power', 'W', 'Board power'),
    { name: 'sensor:system/cpu/load', label: 'Load', unit: '%', kind: 'load', hardware: 'AMD Ryzen 9 7950X3D', part: 'AMD Ryzen 9 7950X3D', part_key: 'cpu' },
  ],
  signals: { 'gpu.temp': 50, 'cpu.load': 12, 'audio.level': 0.4, 'sensor:nvml/pci-1-0-0/temp': 50, 'sensor:nvml/pci-2-0-0/temp': 48, 'sensor:nvml/pci-1-0-0/power': 320, 'sensor:system/cpu/load': 12 },
};
const fans = [{ name: 'fan:hub/1', title: 'Rear', device: 'UNI HUB', rpm: 900 }, { name: 'fan:hub/2', title: 'Not kept', device: 'UNI HUB', rpm: 800 }];

test('a graph has a scale for the card’s own unit and the first other one', () => {
  assert.deepEqual(scalesOf(['°C', '°C', 'RPM', '°C']), ['°C', 'RPM']);
  assert.deepEqual(scalesOf(['%', '°C', 'RPM', '°C']), ['%', '°C']);
});

test('each reading keeps its place when another one goes; four at most with the card’s own', () => {
  assert.equal(PLACES.length, MAX_ADDED + 1);
  assert.equal(new Set(PLACES.map((p) => p.color)).size, PLACES.length);
  assert.equal(new Set(PLACES.map((p) => p.dash)).size, PLACES.length, 'told apart by more than the colour');
  let list = withReading(undefined, 'a');
  for (const n of ['b', 'b', 'c', 'd']) list = withReading(list, n);
  assert.deepEqual(list, ['a', 'b', 'c']);
  list = withoutReading(list, 'a');
  assert.deepEqual(list, [null, 'b', 'c']);
  assert.deepEqual(withReading(list, 'd'), ['d', 'b', 'c']);
  assert.deepEqual(withoutReading(withoutReading(list, 'c'), 'b'), []);
  // Whatever is stored.
  assert.deepEqual(addedTo('x'), []);
  assert.deepEqual(addedTo([1, 'a', '', null, 'b']), [null, 'a', null]);
});

test('what can be added: what the history can keep and isn’t on the graph under either of its names, in its two units', () => {
  const names = (/** @type {string[]} */ taken, /** @type {string[]} */ units) => readingChoices(signals, catalogue, fans, taken, units).map((it) => it.value);
  assert.deepEqual(names([], []).sort(), ['cpu.load', 'fan:hub/1', 'gpu.temp', 'sensor:nvml/pci-1-0-0/power', 'sensor:nvml/pci-1-0-0/temp', 'sensor:nvml/pci-2-0-0/temp', 'sensor:system/cpu/load']);
  assert.deepEqual(names(['gpu.temp'], ['°C']).sort(), ['cpu.load', 'fan:hub/1', 'sensor:nvml/pci-1-0-0/power', 'sensor:nvml/pci-2-0-0/temp', 'sensor:system/cpu/load']);
  assert.deepEqual(names(['gpu.temp', 'fan:hub/1'], ['°C', 'RPM']), ['sensor:nvml/pci-2-0-0/temp']);
  const fan = readingChoices(signals, catalogue, fans, [], []).find((it) => it.value === 'fan:hub/1');
  assert.deepEqual([fan?.title, fan?.group, fan?.part, fan?.now, fan?.detail], ['Rear', 'UNI HUB', 'dev:hub', 900, '900 rpm']);
});

test('each is called by what it reads and of which device, two cards of one model by their places', () => {
  const all = readingNames(signals, catalogue, fans);
  assert.equal(all.get('gpu.temp'), 'Temperature (RTX 5090 · PCIEX16_1)');
  assert.equal(all.get('sensor:nvml/pci-2-0-0/temp'), 'Temperature (RTX 5090 · PCIEX16_2)');
  assert.equal(all.get('cpu.load'), 'Load (Ryzen 9 7950X3D)');
  assert.equal(all.get('fan:hub/1'), 'Rear (UNI HUB)');
  const one = readingNames({ ...signals, sensors: signals.sensors.filter((s) => !s.name.includes('pci-2')) }, catalogue, fans);
  assert.equal(one.get('gpu.temp'), 'Temperature (RTX 5090)');
});

test('the history keeps a reading under the name that is logged', () => {
  const logged = new Map([['nvml/pci-1-0-0/temp', 'gpu.temp'], ['system/mem/load', 'sensor:system/mem/load']]);
  const more = new Map([...catalogue, ['mem.load', entry('mem.load', '%', { from: ['system/mem/load'] })], ['sensor:system/mem/load', entry('sensor:system/mem/load', '%', { logged: true })]]);
  assert.equal(keptName('gpu.temp', more, logged), 'gpu.temp');
  assert.equal(keptName('sensor:nvml/pci-1-0-0/temp', more, logged), 'gpu.temp');
  assert.equal(keptName('mem.load', more, logged), 'sensor:system/mem/load');
  assert.equal(keptName('sensor:nvml/pci-2-0-0/temp', more, logged), 'sensor:nvml/pci-2-0-0/temp');
  assert.equal(keptName('fan:hub/2', more, logged), 'fan:hub/2');
});

test('a graph takes no value from an old answer: a stopped service draws no flat line', () => {
  assert.equal(liveOrNone(54, 1000, 1000 + STALE_MS), 54);
  assert.equal(liveOrNone(54, 1000, 1001 + STALE_MS), null);
  assert.equal(liveOrNone(54, undefined, 1000), null, 'no answer yet');
});
