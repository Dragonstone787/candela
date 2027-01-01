// Home's dashboard without a browser: the automatic Overview from the hardware
// (only what this PC has), the overview grid's arithmetic (tracks, rows of
// sections, packed cards, even shares, tiles and lists) and what Home finds
// in the sensors (js/pages/home/model.js, js/pages/home/hardware.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { automatic, available, contentHigh, findCard, freeId, moveCard, overview, packRows, placeCards, sectionRows, sizesFor, slug, stepCard, tidyBoards, tracksFor, SUB, SIZES, TYPES } from '../js/pages/home/model.js';
import { FRIENDLY, MAX_QUICK, findHardware, quickNames, wholePcDraw } from '../js/pages/home/hardware.js';

/** @param {Partial<import('../js/pages/home/model.js').Hardware>} [o] */
const hw = (o = {}) => ({
  readings: new Set(), memory: false, wholePc: false, fans: 0, pumps: [], gpuFans: false,
  cooling: false, pins: false, gpuPreset: false, lighting: [], ...o,
});
const ids = (/** @type {import('../js/pages/home/model.js').Dashboard} */ d) => d.sections.map((s) => `${s.id}: ${s.cards.map((c) => c.id).join(' ')}`);

test('a PC with everything gets every section, in the mockup’s order, nothing twice (the profile, lights and brightness are the sidebar’s; the pump and the GPU fans are rows of Fans)', () => {
  const d = overview(hw({
    readings: new Set(['cpu.temp', 'cpu.load', 'gpu.temp', 'coolant', 'gpu.power', 'gpu.clock']),
    memory: true, wholePc: true, fans: 6, pumps: ['virtual:aio/pump'], gpuFans: true, cooling: true, pins: true, gpuPreset: true,
    lighting: [{ id: 'kb', kind: 'keyboard' }, { id: 'aio', kind: 'cooler' }],
  }));
  assert.deepEqual(ids(d), [
    'now: alerts',
    'system: cpu-temp cpu-load gpu-temp coolant memory whole-pc',
    'cooling: fans curve',
    'gpu: gpu-power gpu-clock pins gpu-preset',
    'lighting: effect device:kb device:aio',
  ]);
  const lighting = d.sections.find((s) => s.id === 'lighting');
  assert.deepEqual(lighting?.cards.slice(1).map((c) => [c.w, c.h]), [[2, 2], [2, 2]], 'device tiles are one size, a keyboard too');
  const system = d.sections.find((s) => s.id === 'system');
  assert.deepEqual(system?.cards.map((c) => [c.w, c.h]), Array(6).fill([1, 2]), 'System is a row of equal tiles');
  assert.equal(d.sections[0].cards[0].h, 1, 'the alerts are one line');
  assert.ok(contentHigh(d.sections[0].cards[0]) && !contentHigh(system.cards[4]), 'the alerts are as tall as what they show; Memory is a tile');
  assert.deepEqual(ids(overview(hw({ gpuFans: true }))), ['now: alerts', 'cooling: gpu-fans'], 'without a fan list the GPU fans are a tile');
});

test('nothing this PC lacks: an AMD graphics card without watts and no fan controller still makes a whole dashboard', () => {
  const d = overview(hw({ readings: new Set(['cpu.temp', 'cpu.load', 'gpu.temp', 'gpu.power_load', 'gpu.clock']), memory: true }));
  assert.deepEqual(ids(d), [
    'now: alerts',
    'system: cpu-temp cpu-load gpu-temp memory',
    'gpu: gpu-power gpu-clock',
  ]);
  assert.equal(d.sections[2].cards[0].reading, 'gpu.power_load');
});

test('with nothing read yet only Now shows; the dashboards have the format’s version', () => {
  const all = automatic(hw());
  assert.equal(all.version, 1);
  assert.deepEqual(ids(all.dashboards[0]), ['now: alerts']);
  assert.deepEqual(ids(overview(hw({ fans: 2 }))), ['now: alerts', 'cooling: fans'], 'no curve while Candela runs no fan');
});

test('at most six device cards', () => {
  const lighting = Array.from({ length: 9 }, (_, i) => ({ id: `d${i}`, kind: 'fan' }));
  assert.equal(overview(hw({ lighting })).sections[1].cards.length, 7);
});

test('the free columns are shared evenly: four tiles in six columns are one and a half each; device tiles keep their size', () => {
  const c = (/** @type {any} */ type = 'stat') => ({ id: Math.random().toString(), type, w: 1, h: 2 });
  const p = placeCards([c(), c(), c(), c()], 6, true, SUB).places;
  assert.deepEqual(p.map((x) => [x.col, x.w]), [[0, 9], [9, 9], [18, 9], [27, 9]]);
  const dev = (/** @type {string} */ id) => ({ id, type: /** @type {const} */ ('device'), w: 2, h: 2 });
  const g = placeCards([{ id: 'e', type: 'effect', w: 2, h: 2 }, dev('a'), dev('b'), dev('c')], 6, true, SUB).places;
  assert.deepEqual(g.map((x) => `${x.col / SUB},${x.row} ${x.w / SUB}×${x.h}`), ['0,0 2×2', '2,0 2×2', '4,0 2×2', '0,2 2×2'], 'the last tile stays one size');
});

test('six tiles in four columns are three and three, each as wide as the others; five stay as they were', () => {
  const c = (/** @type {any} */ type = 'stat') => ({ id: Math.random().toString(), type, w: 1, h: 2 });
  const six = placeCards([c('gauge'), c(), c('gauge'), c(), c('meter'), c()], 4, true, SUB);
  assert.deepEqual(six.places.map((x) => `${x.col},${x.row} ${x.w}`), ['0,0 8', '8,0 8', '16,0 8', '0,2 8', '8,2 8', '16,2 8']);
  assert.equal(six.rows, 4);
  const five = placeCards([c(), c(), c(), c(), c()], 4, true, SUB).places;
  assert.equal(five.length, 5);
  assert.notDeepEqual(five.map((x) => x.w), [8, 8, 8, 8, 8]);
});

test('tracks: one on a phone, two at 1280, four at 1920, twelve at 5120 (plan, 4.2)', () => {
  assert.deepEqual([358, 768, 976, 1616, 2256, 3136, 4816].map((w) => tracksFor(w, 16)), [1, 2, 2, 4, 6, 8, 12]);
});

test('cards pack as CSS grid packs them, densely', () => {
  const c = (/** @type {number | 'full'} */ w, /** @type {number} */ h) => ({ id: `${w}${h}`, type: /** @type {const} */ ('stat'), w, h });
  assert.equal(packRows([c(1, 2), c(1, 2), c(1, 2), c(1, 2), c(2, 1), c(2, 1)], 4), 3, 'System at two tracks');
  assert.equal(packRows([c(2, 3), c(2, 3)], 4), 3);
  assert.equal(packRows([c(2, 3), c(2, 3)], 2), 6, 'one track stacks them');
  assert.equal(packRows([c(2, 1), c(1, 2), c(1, 2), c('full', 1)], 4), 3, 'a 1×2 fills the hole beside a 2×1');
  assert.equal(packRows([c(4, 2), c(2, 2)], 2), 4, 'wider than the grid: as wide as it');
});

test('cards grow into the holes a missing reading leaves: side by side they share the free columns, and none gets higher', () => {
  const c = (/** @type {number | 'full'} */ w, /** @type {number} */ h) => ({ id: `${w}${h}`, type: /** @type {const} */ ('stat'), w, h });
  const at = (/** @type {ReturnType<typeof placeCards>} */ p) => p.places.map((x) => `${x.col},${x.row} ${x.w}×${x.h}`);
  // System without the CPU temperature: three small cards and the memory.
  assert.deepEqual(at(placeCards([c(1, 2), c(1, 2), c(1, 2), c(2, 1)], 4)), ['0,0 2×2', '2,0 1×2', '3,0 1×2', '0,2 4×1']);
  // The graphics card with power and clock only, and the preset.
  assert.deepEqual(at(placeCards([c(1, 2), c(1, 2), c('full', 1)], 4)), ['0,0 2×2', '2,0 2×2', '0,2 4×1']);
  // Cooling without the curve: the pump and the GPU fans keep their height beside the fans.
  assert.deepEqual(at(placeCards([c(2, 3), c(1, 2), c(1, 2)], 4)), ['0,0 2×3', '2,0 1×2', '3,0 1×2']);
  // A full grid stays as it is.
  assert.deepEqual(at(placeCards([c(2, 3), c(2, 3)], 4)), ['0,0 2×3', '2,0 2×3']);
});

test('a tile keeps its height beside a long list, and the next cards move up under it', () => {
  const c = (/** @type {string} */ id, /** @type {any} */ type, /** @type {number} */ h) => ({ id, type, w: 2, h });
  const high = /** @type {Record<string, number>} */ ({ fans: 431, alerts: 100, power: 264, memory: 264, clock: 264 });
  const cards = [c('memory', 'meter', 2), c('fans', 'fans', 1), c('alerts', 'alerts', 1), c('power', 'power', 2), c('clock', 'stat', 2)];
  const { places, rows } = placeCards(cards, 6, false, 1, (x) => high[x.id]);
  const at = Object.fromEntries(places.map((p, i) => [cards[i].id, [p.col, p.row, p.w, p.h]]));
  assert.deepEqual(at, { memory: [0, 0, 2, 264], fans: [2, 0, 2, 431], alerts: [4, 0, 2, 100], power: [4, 100, 2, 264], clock: [0, 264, 2, 264] });
  assert.equal(rows, 528);
  // No two cards on one place, at any width, growing or not.
  for (const cols of [2, 4, 6, 8, 24]) for (const grow of [true, false]) {
    const p = placeCards(cards, cols, grow, SUB, (x) => high[x.id]).places;
    p.forEach((a, i) => p.slice(i + 1).forEach((b) => assert.ok(
      a.col + a.w <= b.col || b.col + b.w <= a.col || a.row + a.h <= b.row || b.row + b.h <= a.row, `${cols} columns: apart`)));
    p.forEach((a, i) => assert.ok(a.h === high[cards[i].id] && a.col + a.w <= cols * SUB));
  }
});

test('sections fill rows in order; the last of a row stretches', () => {
  const sec = (/** @type {2 | 4} */ span, /** @type {number} */ rows) => ({ span, cards: [{ id: 'x', type: /** @type {const} */ ('stat'), w: 2, h: rows }] });
  const rows = sectionRows([sec(2, 3), sec(2, 2), sec(4, 2)], 9);
  assert.deepEqual(rows.map((r) => r.map((s) => [s.index, s.span, s.cols, s.rows])), [[[0, 2, 4, 3], [1, 2, 4, 2], [2, 5, 10, 2]]]);
  const two = sectionRows([sec(2, 3), sec(2, 2), sec(4, 2)], 4);
  assert.deepEqual(two.map((r) => r.map((s) => s.span)), [[2, 2], [4]]);
  const phone = sectionRows([sec(2, 3), sec(4, 2)], 1);
  assert.deepEqual(phone.map((r) => r.map((s) => [s.span, s.cols])), [[[1, 2]], [[1, 2]]]);
  const fine = sectionRows([sec(2, 3)], 2, true, SUB);
  assert.deepEqual([fine[0][0].cols, fine[0][0].places[0].w], [4, 4 * SUB], 'places in narrower columns, cols in whole ones');
});

/** The demo service's sensors, cut down. */
const SENSORS = [
  { name: 'sensor:hwmon/k10temp/temp1', hardware: 'AMD Ryzen 9 7950X3D', kind: 'temperature', label: 'Tctl', unit: '°C' },
  { name: 'sensor:hwmon/nvme/temp1', hardware: 'Samsung SSD', kind: 'temperature', label: 'Composite', unit: '°C' },
  { name: 'sensor:nvml/pci-0-27-0/temp', hardware: 'NVIDIA GeForce RTX 3090', kind: 'temperature', label: 'GPU core', unit: '°C' },
  { name: 'sensor:nvml/pci-0-28-0/temp', hardware: 'NVIDIA GeForce RTX 3090', kind: 'temperature', label: 'GPU core', unit: '°C' },
  { name: 'sensor:nvml/pci-0-28-0/clock_memory', hardware: 'NVIDIA GeForce RTX 3090', kind: 'clock', label: 'Memory', unit: 'MHz' },
  { name: 'sensor:nvml/pci-0-28-0/power_limit', hardware: 'NVIDIA GeForce RTX 3090', kind: 'power', label: 'Power limit', unit: 'W' },
  { name: 'sensor:nvml/pci-0-28-0/fan1_rpm', hardware: 'NVIDIA GeForce RTX 3090', kind: 'fan', label: 'Fan 1', unit: 'RPM' },
  { name: 'sensor:nvml/pci-0-28-0/fan2_rpm', hardware: 'NVIDIA GeForce RTX 3090', kind: 'fan', label: 'Fan 2', unit: 'RPM' },
  { name: 'sensor:system/mem/used', hardware: 'System memory', kind: 'data', label: 'Physical memory used', unit: 'GB' },
  { name: 'sensor:system/mem/available', hardware: 'System memory', kind: 'data', label: 'Physical memory available', unit: 'GB' },
  { name: 'sensor:system/swap/used', hardware: 'System memory', kind: 'data', label: 'Swap used', unit: 'GB' },
  ...[3, 1, 2, 4, 5, 6].map((n) => ({ name: `sensor:wireview/A1/pin${n}_current`, hardware: 'WireView Pro II', kind: 'current', label: `12V pin ${n} current`, unit: 'A' })),
  { name: 'sensor:wireview/A1/pin1_voltage', hardware: 'WireView Pro II', kind: 'voltage', label: '12V pin 1 voltage', unit: 'V' },
];

test('the sensors: the CPU temperature’s source, the graphics card gpu.temp reads, the memory and the pins', () => {
  const f = findHardware(SENSORS, {
    'cpu.temp': 54.2, 'sensor:hwmon/k10temp/temp1': 54.2, 'sensor:hwmon/nvme/temp1': 54.2,
    'gpu.temp': 45, 'sensor:nvml/pci-0-27-0/temp': 47, 'sensor:nvml/pci-0-28-0/temp': 45,
  });
  assert.deepEqual(f.cpuTemp, { name: 'sensor:hwmon/k10temp/temp1', label: 'Tctl' });
  assert.deepEqual(f.gpu, { hardware: 'NVIDIA GeForce RTX 3090', prefix: 'nvml/pci-0-28-0' }, 'the card whose value gpu.temp has');
  assert.equal(f.gpuMemClock, 'sensor:nvml/pci-0-28-0/clock_memory');
  assert.equal(f.gpuPowerLimit, 'sensor:nvml/pci-0-28-0/power_limit');
  assert.deepEqual(f.gpuFans, ['sensor:nvml/pci-0-28-0/fan1_rpm', 'sensor:nvml/pci-0-28-0/fan2_rpm']);
  assert.equal(f.memUsed, 'sensor:system/mem/used');
  assert.equal(f.memFree, 'sensor:system/mem/available');
  assert.deepEqual(f.pins?.currents, [1, 2, 3, 4, 5, 6].map((n) => `sensor:wireview/A1/pin${n}_current`), 'pin by pin');
  assert.equal(f.pins?.voltage, 'sensor:wireview/A1/pin1_voltage');
  assert.equal(f.pins?.hardware, 'WireView Pro II');
  const names = quickNames(f);
  assert.deepEqual(names.slice(0, FRIENDLY.length), [...FRIENDLY]);
  assert.ok(names.length <= MAX_QUICK && names.includes('sensor:wireview/A1/pin6_current'));
});

test('without those sensors Home finds nothing, and asks only for the friendly signals and the whole PC\'s power', () => {
  const f = findHardware([], {});
  assert.deepEqual(f, { cpuTemp: null, gpu: null, gpuMemClock: null, gpuPowerLimit: null, gpuFans: [], memUsed: null, memFree: null, pins: null });
  assert.deepEqual(quickNames(f), [...FRIENDLY, 'pc.power', 'pc.power_measured']);
});

test('the whole PC is the service\'s figure: with every card, the rest added only while no power supply measures it', () => {
  const of = (/** @type {Record<string, number>} */ v) => wholePcDraw((n) => v[n] ?? null, 50);
  // Two cards, counted from the parts: both, as Monitor counts them.
  assert.deepEqual(of({ 'cpu.power': 72, 'gpu.power': 473, 'pc.power': 745, 'pc.power_measured': 0 }),
    { total: 795, measured: false, cpu: 72, gpu: 673, rest: 50 });
  // No processor power on this PC: the parts are the cards, all of them.
  assert.deepEqual(of({ 'gpu.power': 444, 'pc.power': 713, 'pc.power_measured': 0 }),
    { total: 763, measured: false, cpu: null, gpu: 713, rest: 50 });
  // Only the processor reports its power: the graphics card's is unknown, not 0.
  assert.deepEqual(of({ 'cpu.power': 72, 'pc.power': 72, 'pc.power_measured': 0 }),
    { total: 122, measured: false, cpu: 72, gpu: null, rest: 50 });
  // A power supply measures it: nothing added.
  assert.deepEqual(of({ 'cpu.power': 72, 'gpu.power': 473, 'pc.power': 640, 'pc.power_measured': 1 }),
    { total: 640, measured: true, cpu: 72, gpu: 473, rest: 0 });
  // An older service: the processor and the first card.
  assert.deepEqual(of({ 'cpu.power': 72, 'gpu.power': 473 }), { total: 595, measured: false, cpu: 72, gpu: 473, rest: 50 });
  assert.equal(of({ 'cpu.power': 72 }), null);
});

test('saved dashboards are tidied: the Overview first, unknown card types left out, sizes the grid holds', () => {
  const list = tidyBoards([
    { id: 'desk', name: ' Desk ', sections: [{ id: 's', title: 'S', span: 3, show: 'later', cards: [
      { id: 'a', type: 'gauge', w: 1, h: 2, reading: 'cpu.temp' },
      { id: 'b', type: 'radar', w: 1, h: 1 },
      { id: 'a', type: 'stat', w: 1, h: 1 },
      { id: 'c', type: 'stat', w: 20, h: 0, reading: 'x' },
      { id: 'd', type: 'curve', w: 'full', h: 1 },
    ] }] },
    { id: 'desk', name: 'Twice', sections: [] },
  ]);
  assert.deepEqual(list.map((d) => d.id), ['overview', 'desk']);
  assert.equal(list[0].auto, true);
  assert.equal(list[1].name, 'Desk');
  assert.deepEqual(list[1].sections[0].cards.map((c) => [c.id, c.w, c.h]), [['a', 1, 2], ['c', 8, 2], ['d', 'full', 1]]);
  assert.deepEqual([list[1].sections[0].span, list[1].sections[0].show], [2, 'always']);
  assert.deepEqual(tidyBoards([{ id: 'x', name: 'X', sections: [] }, { id: 'overview', name: 'Mine', sections: [] }]).map((d) => d.id), ['overview', 'x']);
});

test('the old Now card (“quick”) of a saved dashboard is the Cooling preset card now, left out where the dashboard has one', () => {
  const card = (/** @type {string} */ id, /** @type {string} */ type) => ({ id, type, w: 2, h: 3 });
  const list = tidyBoards([
    { id: 'a', name: 'A', sections: [{ id: 's', title: 'S', span: 2, show: 'always', cards: [card('q', 'quick'), card('al', 'alerts')] }] },
    { id: 'b', name: 'B', sections: [{ id: 's', title: 'S', span: 2, show: 'always', cards: [card('q', 'quick')] }, { id: 't', title: 'T', span: 2, show: 'always', cards: [{ id: 'c', type: 'curve', w: 2, h: 1 }] }] },
  ]);
  assert.deepEqual(list[1].sections[0].cards.map((c) => [c.id, c.type, c.w, c.h]), [['q', 'curve', 2, 1], ['al', 'alerts', 2, 1]], 'the alerts’ old rows go: they are as tall as what they show');
  assert.deepEqual(list[2].sections.map((s) => s.cards.map((c) => c.type)), [[], ['curve']]);
});

test('a card shows only with what it needs; every type has sizes, its own first when it isn’t one of them', () => {
  const pc = hw({ readings: new Set(['cpu.temp', 'sensor:x']), lighting: [{ id: 'kb', kind: 'keyboard' }], pumps: ['aio/pump'] });
  const yes = (/** @type {any} */ c) => available({ id: 'i', w: 1, h: 1, ...c }, pc);
  assert.ok(yes({ type: 'alerts' }) && yes({ type: 'gauge', reading: 'cpu.temp' }) && yes({ type: 'stat', reading: 'sensor:x' }));
  assert.ok(yes({ type: 'device', reading: 'kb' }) && yes({ type: 'effect' }) && yes({ type: 'pump', reading: 'aio/pump' }) && yes({ type: 'fans' }));
  assert.ok(!yes({ type: 'device', reading: 'gone' }) && !yes({ type: 'stat', reading: 'sensor:y' }) && !yes({ type: 'gauge', reading: 'gpu.temp' }));
  assert.ok(!yes({ type: 'pins' }) && !yes({ type: 'meter', reading: 'memory' }) && !yes({ type: 'stat', reading: 'whole-pc' }) && !yes({ type: 'curve' }));
  assert.equal(TYPES.length, 13, 'the service’s 14 but the old Now card (“quick”), kept as the Cooling preset card');
  for (const type of TYPES) assert.ok(SIZES[type].length >= 1, type);
  assert.deepEqual(sizesFor({ type: 'effect', w: 2, h: 2 }), SIZES.effect);
  assert.deepEqual(sizesFor({ type: 'effect', w: 1, h: 1 })[0], [1, 1]);
});

test('cards move a step at a time, from one section into the next, and nowhere past the ends', () => {
  const d = { id: 'd', name: 'D', sections: [
    { id: 'a', title: '', span: /** @type {2} */ (2), show: /** @type {'always'} */ ('always'), cards: [{ id: '1', type: /** @type {'stat'} */ ('stat'), w: 1, h: 1 }, { id: '2', type: /** @type {'stat'} */ ('stat'), w: 1, h: 1 }] },
    { id: 'b', title: '', span: /** @type {2} */ (2), show: /** @type {'always'} */ ('always'), cards: [] },
  ] };
  const order = () => d.sections.map((s) => s.cards.map((c) => c.id).join('')).join('|');
  const step = (/** @type {string} */ id, /** @type {-1 | 1} */ dir) => {
    const at = /** @type {import('../js/pages/home/model.js').At} */ (findCard(d, id));
    const to = stepCard(d, at, dir);
    if (to) moveCard(d, at, to);
    return !!to;
  };
  assert.ok(step('1', 1));
  assert.equal(order(), '21|');
  assert.ok(step('1', 1), 'into the empty section after');
  assert.equal(order(), '2|1');
  assert.ok(!step('1', 1), 'the last card stays');
  assert.ok(step('1', -1));
  assert.equal(order(), '21|');
  assert.ok(step('2', -1) === false && order() === '21|');
});

test('ids: free ones from a base, a dashboard’s from its name; only the automatic Overview makes cards wider', () => {
  assert.equal(freeId('stat', new Set(['stat', 'stat-2'])), 'stat-3');
  assert.equal(slug('Gaming PC — Night!'), 'gaming-pc-night');
  assert.equal(slug('…'), 'dashboard');
  const cards = [{ id: 'a', type: /** @type {'stat'} */ ('stat'), w: 1, h: 2 }];
  assert.equal(placeCards(cards, 4).places[0].w, 4, 'on the automatic Overview a card fills its row');
  assert.equal(placeCards(cards, 4, false).places[0].w, 1, 'in edit mode and on a dashboard of the user’s it keeps its size');
});

test('an Overview saved in one of beta.2’s layouts shows the automatic one, never an empty page', () => {
  const saved = (/** @type {string[]} */ types) => [{ id: 'overview', name: 'Mine', layout: 'tiles', sections: [{ id: 's', title: '', cards: types.map((type, i) => ({ id: `c${i}`, type, w: 1, h: 1 })) }] }];
  assert.deepEqual(tidyBoards(saved(['temperatures', 'sound'])), [{ id: 'overview', name: 'Mine', auto: true, sections: [] }]);
  assert.equal(tidyBoards(saved(['temperatures', 'fans']))[0].sections[0].cards.length, 1);
});
