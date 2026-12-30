import { test } from 'node:test';
import assert from 'node:assert/strict';
import { TIME_VALUES, availability, bindDefaults, dataCategory, dataItems, gpuPowerLimit, niceMax, remember, toggleIn } from '../js/lib/lcd-data.js';
import { signalTitle } from '../js/lib/signals.js';

const SIGNALS = {
  signals: { 'cpu.temp': 55, 'gpu.power': 300, 'gpu.power_load': 50, 'sensor:nvml/0/power': 300, 'sensor:hwmon/nct/fan1': 900, 'cs2.health': 80 },
  catalog: [
    { name: 'cpu.temp', description: 'CPU temperature', unit: '°C', range: [30, 95] },
    { name: 'gpu.power', description: 'GPU power draw', unit: 'W', range: [0, 600] },
    { name: 'gpu.hotspot', description: 'GPU hot spot temperature', unit: '°C', range: [30, 105] },
    { name: 'audio.level', description: 'Sound level', unit: '', range: [0, 1] },
  ],
  sensors: [
    { name: 'sensor:nvml/0/power', hardware: 'NVIDIA GeForce RTX 5090', label: 'Board power', kind: 'power', unit: 'W', max: 420 },
    { name: 'sensor:nvml/1/temp', hardware: 'NVIDIA GeForce RTX 4060', label: 'GPU core', kind: 'temperature', unit: '°C', max: 60 },
    { name: 'sensor:hwmon/nct/fan1', hardware: 'Nuvoton NCT6799D', label: 'CPU fan', kind: 'fan', unit: 'RPM', max: 1430 },
    { name: 'sensor:hwmon/nvme/temp', hardware: 'Samsung 990 PRO', label: 'Composite', kind: 'temperature', unit: '°C', max: 48 },
    { name: 'sensor:kraken/coolant', hardware: 'NZXT Kraken Elite', label: 'Coolant', kind: 'temperature', unit: '°C' },
  ],
};
const GAMES = { games: [{ id: 'cs2', name: 'Counter-Strike 2' }] };

test('values are sorted by hardware, one heading per graphics card', () => {
  assert.deepEqual(dataCategory({ name: 'cpu.temp' }), { cat: 'cpu', sub: '' });
  assert.deepEqual(dataCategory({ name: 'sensor:x', hardware: 'AMD Radeon RX 9070 XT', sensor: true }), { cat: 'gpu', sub: 'AMD Radeon RX 9070 XT' });
  assert.equal(dataCategory({ name: 'sensor:x', hardware: 'AMD Ryzen 9 9950X3D', sensor: true }).cat, 'cpu');
  assert.equal(dataCategory({ name: 'sensor:x', hardware: 'Corsair Commander Core', sensor: true }).cat, 'cooling');
  assert.equal(dataCategory({ name: 'sensor:x', hardware: 'MSI MEG Coreliquid S360', sensor: true }).cat, 'aio');
  assert.equal(dataCategory({ name: 'time.second' }).cat, 'time');
  const items = dataItems(SIGNALS, GAMES);
  assert.deepEqual([...new Set(items.map((i) => i.cat))], ['cpu', 'gpu', 'board', 'storage', 'aio', 'game', 'media', 'time']);
  assert.deepEqual([...new Set(items.filter((i) => i.cat === 'gpu').map((i) => i.sub))], ['', 'NVIDIA GeForce RTX 4060', 'NVIDIA GeForce RTX 5090']);
  assert.equal(items.find((i) => i.name === 'cs2.health')?.sub, 'Counter-Strike 2');
  assert.equal(items.find((i) => i.name === 'cpu.temp')?.value, 55);
  assert.equal(items.find((i) => i.name === 'gpu.hotspot')?.value, null, 'listed without a value');
});

test('binding a value suits the range, unit and decimals to its kind', () => {
  const items = dataItems(SIGNALS, GAMES);
  const by = (/** @type {string} */ n) => items.find((i) => i.name === n);
  assert.deepEqual(bindDefaults(by('cpu.temp')), { unit: '°C', decimals: 0, min: 0, max: 100 });
  assert.deepEqual(bindDefaults(by('gpu.hotspot')), { unit: '°C', decimals: 0, min: 0, max: 105 });
  // A card's power up to its limit: 300 W is half of it.
  assert.equal(gpuPowerLimit(by('gpu.power'), SIGNALS.signals), 600);
  assert.equal(bindDefaults(by('sensor:nvml/0/power'), SIGNALS.signals).max, 600);
  assert.equal(bindDefaults(by('sensor:nvml/0/power'), {}).max, 500, 'unknown limit: above the highest seen');
  // A fan up to (a round number above) the fastest seen.
  assert.deepEqual(bindDefaults(by('sensor:hwmon/nct/fan1')), { unit: 'RPM', decimals: 0, min: 0, max: 1600 });
  assert.deepEqual(bindDefaults(by('audio.level')), { unit: '', decimals: 2, min: 0, max: 1 });
  assert.deepEqual(bindDefaults({ unit: 'V', max: 1.35 }), { unit: 'V', decimals: 2, min: 0, max: 1.5 });
  assert.equal(niceMax(1430 * 1.1), 1600);
  assert.equal(niceMax(0), 1);
});

test('what this PC has, what comes later and what it lacks', () => {
  assert.equal(availability('cpu.temp', SIGNALS, GAMES), 'ok');
  assert.equal(availability('time.second', SIGNALS, GAMES), 'ok');
  assert.equal(availability('cs2.kills', SIGNALS, GAMES), 'waiting', 'while the game runs');
  assert.equal(availability('media.playing', SIGNALS, GAMES), 'waiting');
  assert.equal(availability('sensor:kraken/coolant', SIGNALS, GAMES), 'waiting', 'listed, no reading yet');
  assert.equal(availability('gpu.hotspot', SIGNALS, GAMES), 'missing');
  assert.equal(availability('sensor:gone', SIGNALS, GAMES), 'missing');
});

test('favourites and recent picks', () => {
  assert.deepEqual(remember(['a', 'b'], 'b'), ['b', 'a']);
  assert.equal(remember(Array.from({ length: 20 }, (_, i) => `s${i}`), 'x').length, 12);
  assert.deepEqual(toggleIn(['a'], 'b'), ['a', 'b']);
  assert.deepEqual(toggleIn(['a', 'b'], 'a'), ['b']);
  assert.deepEqual(toggleIn(null, 'a'), ['a']);
});

test('the clock’s values have names of their own, never time.second', () => {
  assert.equal(signalTitle([], 'time.second'), 'Second');
  assert.equal(signalTitle([], 'date.year'), 'Year');
  assert.equal(signalTitle([], 'my.own'), 'my.own');
  const clock = dataItems({}, null).filter((x) => x.cat === 'time');
  assert.equal(clock.length, TIME_VALUES.length);
  assert.ok(clock.every((x) => x.title && !x.title.includes('.')), JSON.stringify(clock));
});
