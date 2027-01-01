// The readings by device (js/lib/reading-devices.js), against a made-up PC with the
// service's own names and labels (fixtures/readings-pc.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { onlyReadings, readingDevices, readingIndex, searchReadings, withChosen } from '../js/lib/reading-devices.js';
import { signalOptions } from '../js/lib/signals.js';
import { partDrawing } from '../js/lib/part-drawings.js';
import { PC, PC_GAMES } from './fixtures/readings-pc.js';

const devices = readingDevices(PC, PC_GAMES);
const dev = (/** @type {string} */ key, list = devices) => {
  const d = list.find((x) => x.key === key);
  assert.ok(d, `there is ${key}`);
  return d;
};
const pairs = (/** @type {any[]} */ list) => list.map((it) => `${it.name}: ${it.value.replace('sensor:', '~')}`);

test('one device per part of the PC, in a fixed order, with its kind', () => {
  assert.deepEqual(devices.map((d) => `${d.kind} ${d.name}`), [
    'processor AMD Ryzen 9 9950X3D',
    'graphics_card ROG Astral RTX 5090 OC · PCIEX16_1',
    'graphics_card NVIDIA GeForce RTX 5090 · PCIEX16_2',
    'power Corsair HX1500i',
    'power WireView Pro II',
    'cooling Galahad II LCD',
    'board ROG STRIX X870E-E GAMING WIFI',
    'memory Memory',
    'storage Samsung SSD 990 PRO 4TB',
    'storage Storage',
    'storage Volumes',
    'storage WD_BLACK SN850X 2TB',
    'network Intel I226-V',
    'calculated Calculated sensors',
    'frames Frame rate',
    'game War Thunder',
    'sound Sound and media',
    'other Other values',
    'rates Update rates',
  ]);
  assert.deepEqual(readingDevices(null, null), []);
});

test('the main readings of each kind of device, in order, and only those there are', () => {
  assert.deepEqual(pairs(dev('cpu').main), ['Temperature: cpu.temp', 'Load: cpu.load', 'Power: cpu.power', 'Clock: cpu.clock']);
  // No hot spot: this driver reports none.
  assert.deepEqual(pairs(dev('gpu:pci-1-0-0').main), [
    'Temperature: gpu.temp', 'Memory temperature: gpu.vram_temp', 'Load: gpu.load', 'Memory used: gpu.vram_load', 'Clock: gpu.clock',
    'Memory clock: ~nvml/pci-1-0-0/clock_memory', 'Power: gpu.power', 'Fan speed: gpu.fan', 'Highest pin current: gpu.pin_current_max',
  ]);
  assert.deepEqual(pairs(dev('src:wireview/DEMO0WV2').main), [
    'Power: wireview.power', 'Voltage: wireview.voltage', 'Total current: wireview.current', 'Highest pin current: wireview.current_max',
    'Onboard temperature (in): ~wireview/DEMO0WV2/temp_in', 'Onboard temperature (out): ~wireview/DEMO0WV2/temp_out',
  ]);
  assert.deepEqual(pairs(dev('board').main), [
    'SYSTIN: ~superio/0290/systin', 'CPUTIN: ~superio/0290/cputin', 'Chipset die: ~superio/0290/pch_die',
    'CPU fan: ~superio/0290/fan1', 'Chassis fan 2: ~superio/0290/fan2', 'Chassis fan 3: ~superio/0290/fan3',
  ], 'temperatures with a name and fans that turn');
  assert.deepEqual(pairs(dev('dev:lianli_aio:1').main), ['Coolant temperature: aio.coolant_temp', 'Pump speed: aio.pump_rpm', 'Fan speed: aio.fan_rpm']);
  assert.deepEqual(pairs(dev('src:hwmon/nvme-pci-0000').main), ['Temperature: ~hwmon/nvme-pci-0000/temp1']);
  assert.deepEqual(pairs(dev('volumes').main), [
    'C: used: ~volume/c/used', 'D: used: ~volume/d/used', 'C: free: ~volume/c/free', 'D: free: ~volume/d/free',
  ]);
  assert.deepEqual(pairs(dev('net:i226').main), ['Download: net.down', 'Upload: net.up'], 'the one adapter’s are the common values');
  assert.deepEqual(pairs(dev('volumes').more), ['Fullest volume: disk.used']);
  assert.deepEqual(pairs(dev('game:wt').main), ['Speed: wt.speed', 'Altitude: wt.altitude', 'Engine speed: wt.rpm'], 'a game that isn’t running has its values listed');
  for (const d of devices) assert.ok(d.main.length <= 10, d.name);
});

test('the common graphics card signals are the first card’s, whatever the list’s order; the second card has its sensors', () => {
  const second = dev('gpu:pci-2-0-0');
  assert.equal(second.main[0].value, 'sensor:nvml/pci-2-0-0/temp');
  assert.ok([...second.main, ...second.more, ...second.detail].every((it) => it.value.startsWith('sensor:nvml/pci-2-0-0/')));
  assert.ok(pairs(second.main).includes('Fan 1 speed: ~nvml/pci-2-0-0/fan1'), 'one of two fans keeps its name');
});

test('the drives’ common values are the one drive’s, or on their own with several', () => {
  assert.deepEqual(pairs(dev('disk').main), ['Hottest temperature: disk.temp']);
  assert.deepEqual(pairs(dev('disk').more), ['Temperature, % of its limit: disk.temp_load']);
  const d = (/** @type {string} */ id, /** @type {string} */ label, /** @type {string} */ kind, /** @type {string} */ unit) => (
    { name: `sensor:drive/x-1/${id}`, hardware: 'X', part: 'X', part_key: 'drive:x-1', label, kind, unit });
  const list = readingDevices({
    signals: { 'disk.temp': 47, 'disk.temp_load': 58, 'disk.fault': 0 },
    catalog: ['disk.temp', 'disk.temp_load', 'disk.fault', 'disk.used'].map((name) => ({ name, description: name, unit: name === 'disk.temp' ? '°C' : '' })),
    sensors: [d('temp', 'Temperature', 'temperature', '°C'), d('temp_limit', 'Temperature limit', 'temperature', '°C'), d('life_used', 'Life used', 'load', '%'),
      d('spare', 'Spare left', 'load', '%'), d('warning', 'Health warning', 'other', '')],
  });
  assert.deepEqual(list.map((x) => `${x.kind} ${x.name}`), ['storage X']);
  assert.deepEqual(pairs(list[0].main), ['Temperature: disk.temp', 'Life used: ~drive/x-1/life_used', 'Spare left: ~drive/x-1/spare']);
  assert.deepEqual(pairs(list[0].detail), ['Temperature limit: ~drive/x-1/temp_limit']);

  // Two adapters: each has its own, what they do together is on its own.
  const n = (/** @type {string} */ k, /** @type {string} */ what) => ({ name: `sensor:net/${k}/${what}`, hardware: k, part: k, part_key: `net:${k}`, label: what === 'down' ? 'Download' : 'Upload', kind: 'throughput', unit: 'Mbit/s' });
  const two = readingDevices({
    signals: { 'net.down': 5, 'net.up': 1 }, catalog: ['net.down', 'net.up'].map((name) => ({ name, description: name, unit: 'Mbit/s' })),
    sensors: [n('a', 'down'), n('a', 'up'), n('b', 'down'), n('b', 'up')],
  });
  assert.deepEqual(two.map((x) => `${x.kind} ${x.name}: ${pairs(x.main).join(', ')}`), [
    'network a: Download: ~net/a/down, Upload: ~net/a/up', 'network b: Download: ~net/b/down, Upload: ~net/b/up', 'network Network: Download: net.down, Upload: net.up',
  ]);
});

test('a hot spot that another card gives stays with that card', () => {
  const g = (/** @type {string} */ id, /** @type {string} */ label, /** @type {string} */ part) => ({ name: `sensor:${id}`, hardware: part, part, part_key: part, label, kind: 'temperature', unit: '°C' });
  const list = readingDevices({
    signals: { 'gpu.temp': 60, 'gpu.hotspot': 70 },
    catalog: [{ name: 'gpu.temp', description: 'GPU temperature', unit: '°C' }, { name: 'gpu.hotspot', description: 'GPU hot spot temperature', unit: '°C' }],
    sensors: [g('nvml/pci-1-0-0/temp', 'GPU core', 'gpu:pci-1-0-0'), g('hwmon/amdgpu-pci-0300/temp2', 'Junction (hot spot)', 'gpu:pci-3-0-0')],
  });
  assert.deepEqual(list.map((d) => pairs(d.main)), [['Temperature: gpu.temp'], ['Hot spot: gpu.hotspot']]);
});

test('single pins, cores, rails, voltages, limits, raw words and update rates are details', () => {
  const names = (/** @type {string} */ key) => dev(key).detail.map((it) => it.value.replace('sensor:', ''));
  assert.equal(names('cpu').filter((n) => /^system\/cpu\/\d+\//.test(n)).length, 64);
  assert.ok(names('cpu').includes('pawnio/cpu/tccd1'));
  const gpu = names('gpu:pci-1-0-0');
  assert.equal(gpu.filter((n) => /\/pin\d_/.test(n)).length, 18);
  for (const n of ['nvml/pci-1-0-0/power_limit', 'nvml/pci-1-0-0/pcie_replays', 'asus_power/pci-1-0-0/board_w3', 'asus_power/pci-1-0-0/input_voltage']) assert.ok(gpu.includes(n), n);
  assert.equal(names('src:wireview/DEMO0WV2').filter((n) => /\/pin\d_/.test(n)).length, 18);
  assert.ok(names('src:wireview/DEMO0WV2').includes('wireview/DEMO0WV2/psu_cap'));
  assert.ok(names('dev:corsair_psu:1').includes('corsair_psu:1/12v_voltage'));
  assert.ok(names('board').includes('superio/0290/auxtin0') && names('board').includes('superio/0290/in0'));
  assert.deepEqual(names('dev:lianli_aio:1'), ['candela/lianli_aio:1/update_rate']);
  // Devices that report nothing else are one tile, not one each.
  assert.deepEqual(pairs(dev('rates').detail), ['Keychron Q6 HE 8K: ~candela/q6/update_rate', 'A mouse with a very long name that fits nowhere: ~candela/mouse/update_rate']);
});

test('nothing shows twice on a device, and nothing becomes unreachable', () => {
  const items = signalOptions(PC, PC_GAMES);
  const { all, devices: list } = readingIndex(items);
  assert.deepEqual(all.map((it) => it.value).sort(), items.map((it) => it.value).sort(), 'the search has every signal once');
  for (const d of list) {
    const shown = [...d.main, ...d.more, ...d.detail];
    assert.equal(new Set(shown.map((it) => it.name.toLowerCase())).size, shown.length, `${d.name}: each name once`);
    assert.ok(!shown.some((it) => it.value === 'sensor:nvml/pci-1-0-0/temp'), 'gpu.temp stands for it');
  }
  // Without a value and without a sensor: listed nowhere, found by its name.
  assert.ok(!list.some((d) => [...d.main, ...d.more, ...d.detail].some((it) => it.value === 'gpu.hotspot')));
  assert.equal(searchReadings(all, 'hot spot')[0].value, 'gpu.hotspot');
  assert.deepEqual(searchReadings(all, 'pin 3 current').map((it) => it.value).sort(), ['sensor:asus_power/pci-1-0-0/pin3_current', 'sensor:wireview/DEMO0WV2/pin3_current']);
  assert.equal(searchReadings(all, 'graphics temperature')[0].value, 'gpu.temp');
  assert.ok(searchReadings(all, 'sensor:nvml/pci-1-0-0/temp').some((it) => it.value === 'sensor:nvml/pci-1-0-0/temp'));
});

test('a sensor chosen before stands in the place of its common value', () => {
  const name = 'sensor:nvml/pci-1-0-0/temp';
  const d = dev('gpu:pci-1-0-0', withChosen(devices, [name]));
  assert.deepEqual([d.main[0].name, d.main[0].value], ['Temperature', name]);
  assert.equal(dev('gpu:pci-1-0-0', withChosen(devices, ['gpu.temp'])).main[0].value, 'gpu.temp');
});

test('the groups stay as they are while values change', () => {
  const later = structuredClone(PC);
  for (const k of Object.keys(later.signals)) later.signals[k] = later.signals[k] * 1.3;
  later.signals['sensor:superio/0290/fan2'] = 0;
  const shape = (/** @type {any[]} */ l) => l.map((d) => [d.key, ...['main', 'more', 'detail'].map((g) => d[g].map((/** @type {any} */ it) => it.value))]);
  assert.deepEqual(shape(readingDevices(later, PC_GAMES)), shape(devices));
});

test('only what measures something', () => {
  const temps = onlyReadings(devices, 'temperature');
  assert.ok(temps.every((d) => [...d.main, ...d.more, ...d.detail].every((it) => it.unit === '°C')));
  assert.ok(!temps.some((d) => d.key === 'game:wt'));
  assert.equal(onlyReadings(devices, ''), devices);
});

test('a page’s own items, an older service without parts', () => {
  const { devices: own } = readingIndex([
    { value: 'fps', title: 'Frame rate', category: 'FPS', section: 'On-screen display', builtin: 'fps' },
    { value: 'sensor:nvml/0/power', title: 'Board power', hardware: 'NVIDIA GeForce RTX 5090', group: 'NVIDIA GeForce RTX 5090', kind: 'power', unit: 'W', sensor: true, part: '' },
  ]);
  assert.deepEqual(own.map((d) => [d.key, d.kind, d.name, pairs(d.main)]), [
    ['x:On-screen display', 'builtin', 'On-screen display', ['Frame rate: fps']],
    ['hw:NVIDIA GeForce RTX 5090', 'graphics_card', 'NVIDIA GeForce RTX 5090', ['Power: ~nvml/0/power']],
  ]);
});

test('every kind of device has a drawing', () => {
  for (const k of [...new Set(devices.map((d) => d.kind)), 'meter', 'network', 'fans', 'device', 'builtin']) {
    const d = partDrawing(k);
    assert.ok(d.paths.length > 1 && d.paths.every((p) => /^M/.test(p.d) && !/NaN|undefined/.test(p.d)), k);
    assert.equal(partDrawing(k), d);
  }
});

test('a common value is the twin of the sensor the service says it is read from, in either order of the sources', () => {
  const sensor = (/** @type {string} */ id, /** @type {string} */ label) => ({ name: `sensor:${id}`, label, kind: 'clock', unit: 'MHz', hardware: 'AMD Ryzen 9 9950X3D', part: 'AMD Ryzen 9 9950X3D', part_key: 'cpu' });
  const pc = (/** @type {string} */ from) => ({
    signals: { 'cpu.clock': 5400, 'sensor:system/cpu/clock': 4300, 'sensor:hwinfo/1/clock': 5400 },
    catalog: [{ name: 'cpu.clock', description: 'CPU clock', unit: 'MHz' }],
    sensors: [sensor('system/cpu/clock', 'CPU clock'), sensor('hwinfo/1/clock', 'Core Clocks (avg)')],
    from: { 'cpu.clock': [from] },
  });
  const shown = (/** @type {string} */ from) => {
    const cpu = dev('cpu', readingDevices(pc(from), null));
    const all = [...cpu.main, ...cpu.more, ...cpu.detail];
    return { twins: (all.find((it) => it.value === 'cpu.clock')?.twins ?? []).map((it) => it.value), listed: all.map((it) => it.value).filter((v) => v.startsWith('sensor:')) };
  };
  // On Windows HWiNFO sees the boost, and the service takes it first: Windows' own reading is listed on its own.
  assert.deepEqual(shown('sensor:hwinfo/1/clock'), { twins: ['sensor:hwinfo/1/clock'], listed: ['sensor:system/cpu/clock'] });
  assert.deepEqual(shown('sensor:system/cpu/clock'), { twins: ['sensor:system/cpu/clock'], listed: ['sensor:hwinfo/1/clock'] });
});
