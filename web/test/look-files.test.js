// @ts-check
// Files with saved looks and palettes: what stays out of them, and what a file brings.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { added, fileName, fileText, FORMAT, readFile, sceneForOthers } from '../js/lib/look-files.js';

const wave = { type: 'rainbow_wave', speed: 0.15 };
const SERIAL = 'corsair:0c10:SERIAL123';

test('nothing of this PC is in a file: devices, monitors, microphones, sensors', () => {
  const scene = {
    layers: [
      { id: 7, name: 'Base', effect: wave, devices: null, zones: [1], leds: [[0, 3]] },
      { name: 'Fans', effect: { type: 'solid', color: '#ff0000' }, devices: [SERIAL] },
      { name: 'Screen', effect: { type: 'screen_ambience', screen: 1, screen_id: '\\\\?\\DISPLAY#DEL41#5&SERIAL123', map: [{ device: SERIAL, edge: 'top' }], depth: 0.2 } },
      { name: 'Voice', effect: { type: 'audio', mode: 'level', source: { kind: 'input', id: 'SERIAL123', name: 'My microphone' } } },
      { name: 'Drive', effect: { type: 'gauge', mode: 'fill', value: { signal: 'sensor:drive/SERIAL123/temperature', input: [30, 70], output: [0, 1], combine: { op: 'max', with: 'cpu.temp' } } } },
      { name: 'Hotter', effect: { type: 'gauge', value: { signal: 'gpu.temp', input: [30, 90], output: [0, 1], combine: { op: 'max', with: 'sensor:SERIAL123' } } } },
    ],
    reactions: [
      { event: 'wt.kill', effect: { type: 'flash' }, devices: [SERIAL] },
      { event: 'gpu_hot', effect: { type: 'solid' }, devices: null, hold: 'sensor:SERIAL123' },
    ],
    devices: { [SERIAL]: { layers: [] } },
  };
  const before = JSON.stringify(scene);
  const { scene: out, devices, sensors } = sceneForOthers(scene);
  assert.equal(JSON.stringify(out).includes('SERIAL123'), false);
  assert.equal(JSON.stringify(out).includes('microphone'), false);
  assert.equal(JSON.stringify(scene), before, 'the look itself is as it was');
  assert.deepEqual([devices, sensors], [2, 2]);
  assert.deepEqual(out.layers[0], { name: 'Base', effect: wave });
  assert.equal(out.layers[1].enabled, false, 'a layer on certain devices waits for others to be chosen');
  assert.deepEqual(out.layers[2].effect, { type: 'screen_ambience', depth: 0.2 });
  assert.deepEqual(out.layers[4].effect.value, { signal: '', input: [30, 70], output: [0, 1], combine: { op: 'max', with: 'cpu.temp' } });
  assert.deepEqual(out.layers[5].effect.value, { signal: 'gpu.temp', input: [30, 90], output: [0, 1] });
  assert.equal(out.reactions[0].enabled, false);
  assert.deepEqual(out.reactions[1], { event: 'gpu_hot', effect: { type: 'solid' } });
});

test('a sensor with a common name travels under it, as a screen’s does; another one stays to be chosen', () => {
  const common = { 'nvml/pci-1-0-0/temperature': 'gpu.temp', 'lhm/amdcpu/0/temperature/2': 'cpu.temp' };
  const scene = {
    layers: [
      { name: 'Gauge', effect: { type: 'gauge', value: { signal: 'sensor:nvml/pci-1-0-0/temperature', input: [30, 90], output: [0, 1], combine: { op: 'max', with: 'sensor:lhm/amdcpu/0/temperature/2' } } } },
      { name: 'Drive', effect: { type: 'gauge', value: { signal: 'sensor:drive/SERIAL123/temperature', input: [30, 70], output: [0, 1] } } },
    ],
    reactions: [{ event: 'gpu_hot', effect: { type: 'solid' }, hold: 'sensor:nvml/pci-1-0-0/temperature' }],
  };
  const { scene: out, sensors } = sceneForOthers(scene, common);
  assert.deepEqual(out.layers[0].effect.value, { signal: 'gpu.temp', input: [30, 90], output: [0, 1], combine: { op: 'max', with: 'cpu.temp' } });
  assert.equal(out.layers[1].effect.value.signal, '', 'of this PC only: to be chosen');
  assert.equal(out.reactions[0].hold, 'gpu.temp');
  assert.equal(sensors, 1, 'only the one that can’t travel is told');
  assert.match(fileText({ looks: [{ name: 'L', scene }], palettes: [] }, common), /"gpu\.temp"/);
});

test('a look made of layers on certain devices only stays lit', () => {
  const only = { layers: [{ name: 'A', effect: wave, devices: ['x:1'] }, { name: 'Off', enabled: false, effect: wave }] };
  const { scene } = sceneForOthers(only);
  assert.deepEqual(scene.layers, [{ name: 'A', effect: wave }, { name: 'Off', enabled: false, effect: wave }]);
});

test('a file comes back as it was written, and other files are none', () => {
  const lib = { looks: [{ name: 'Evening', scene: { layers: [{ name: 'Base', effect: wave }], reactions: [] } }],
    palettes: [{ name: 'Sunrise', stops: [{ pos: 0, color: '#ff4400' }, { pos: 1, color: '#ffee00' }] }] };
  assert.deepEqual(readFile(fileText(lib)), lib);
  assert.deepEqual(readFile(`\uFEFF${fileText(lib)}`), lib);
  assert.equal(JSON.parse(fileText({ looks: lib.looks })).palettes, undefined);
  for (const text of ['', 'nonsense', '[]', '{}', JSON.stringify({ format: 'candela.component/1', id: 'x' }), JSON.stringify({ format: FORMAT }),
    JSON.stringify({ format: FORMAT, looks: [{ name: ' ', scene: { layers: [{ effect: wave }] } }, { name: 'Empty', scene: {} }, null, 3],
      palettes: [{ name: 'One', stops: [{ pos: 0, color: '#fff' }] }, { name: 'Odd', stops: [{ pos: 'a', color: 'red' }, { pos: 2, color: '#000' }] }] })]) {
    assert.equal(readFile(text), null, text);
  }
  const [long] = /** @type {any} */ (readFile(fileText({ looks: [{ ...lib.looks[0], name: 'x'.repeat(80) }] }))).looks;
  assert.equal(long.name.length, 64);
});

test('what a file brings is added under a free name, and never twice', () => {
  const look = (/** @type {string} */ name, /** @type {number} */ speed) => ({ name, scene: { layers: [{ name: 'Base', effect: { type: 'rainbow_wave', speed } }], reactions: [] } });
  const lib = { looks: [look('Evening', 1)], palettes: [] };
  const again = added(lib, { looks: [look('Evening', 1)], palettes: [] });
  assert.deepEqual([again.looks, again.library.looks.length], [[], 1]);
  const other = added(lib, { looks: [look('Evening', 2), look('Night', 1)], palettes: [{ name: 'Sunrise', stops: [] }] });
  assert.deepEqual([other.looks, other.palettes], [['Evening 2', 'Night'], ['Sunrise']]);
  assert.equal(other.library.looks[0], lib.looks[0], 'yours stays');
  const long = 'y'.repeat(64);
  const [name] = added({ looks: [look(long, 1)], palettes: [] }, { looks: [look(long, 2)], palettes: [] }).looks;
  assert.ok(name.length <= 64 && name !== long, name);
});

test('the name of a file', () => {
  assert.equal(fileName('Evening / red'), 'Evening-red.candela-lighting.json');
  assert.equal(fileName('…'), 'lighting.candela-lighting.json');
});
