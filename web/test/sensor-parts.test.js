// The Monitor page's parts (js/lib/sensor-parts.js): each reading's part, from
// the service or made from its hardware; a graphics card's power by its sources
// as words; what "Belongs to" offers; which history name keeps a reading; alike
// readings folded into summary rows.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  OWN, belongsToItems, isWireView, powerDraw, cardItems, cardPlace, cardWhere, deltaText, diffText, givesNoTemperature, graphicsCards, kindName, loggedNames, marginText, partTitle, partsOf,
  powerLine, readingSets, roleName, setLabel, severalCards, titleText,
} from '../js/lib/sensor-parts.js';

/** @param {string} id @param {string} label @param {Record<string, unknown>} [more] */
const reading = (id, label, more = {}) => /** @type {any} */ ({ id, label, hardware: 'NVIDIA GeForce RTX 3090', kind: 'current', unit: 'A', value: 5, ...more });

const POWER = {
  headline: 'wireview/X/power', value: 412, margin_w: 3, too_far: false,
  sources: [
    { id: 'wireview/X/power', source: 'WireView', measures: 'cable', value: 412, same: true, too_far: false },
    { id: 'asus_power/pci-1-0-0/power', source: 'Power Detector+', measures: 'connector', value: 409, same: true, too_far: false, delta_w: -3, delta_pct: -0.73, allowed_w: 20.6 },
    { id: 'nvml/pci-1-0-0/power', source: 'NVML', measures: 'board', value: 431.5, same: false, too_far: false, delta_w: 19.5, delta_pct: 4.73 },
  ],
};

test('a reading is in the part the service gives it, else in its hardware’s', () => {
  const part = { key: 'gpu:pci-1-0-0', name: 'ROG Astral RTX 5090 OC', kind: 'graphics_card', source: 'WireView', group: 'wireview/X' };
  const list = [
    reading('wireview/X/power', 'Power', { part }),
    reading('nvml/pci-0-27-0/temp', 'GPU core'),
    reading('nvml/pci-0-28-0/temp', 'GPU core'),
    reading('calc/dt', 'Loop delta-T', { hardware: 'Calculated' }),
  ];
  const parts = partsOf(list);
  assert.deepEqual(parts[0], part);
  // Two cards of one model, numbered by place (format.js, sensorHardware).
  assert.deepEqual(parts.slice(1, 3).map((p) => [p.name, p.group]), [['NVIDIA GeForce RTX 3090 #1', 'nvml/pci-0-27-0'], ['NVIDIA GeForce RTX 3090 #2', 'nvml/pci-0-28-0']]);
  assert.notEqual(parts[1].key, parts[2].key);
  assert.equal(parts[3].kind, 'calculated');
});

test('a graphics card’s power by its sources: the most direct first, the difference of the two that measure the same, the whole card after', () => {
  assert.equal(powerLine(/** @type {any} */ (POWER)), 'WireView 412.0 W · Power Detector+ 409.0 W · Δ 3.0 W (0.7 %) · NVML 431.5 W (whole card)');
  assert.equal(marginText(/** @type {any} */ (POWER)), '±3');
  assert.equal(marginText(/** @type {any} */ ({ ...POWER, margin_w: 0.42 })), '±0.4');
  assert.equal(marginText(/** @type {any} */ ({ ...POWER, margin_w: null })), '');
  assert.equal(powerLine(null), '');
  assert.equal(deltaText(-3, -0.73), 'Δ 3.0 W (0.7 %)');
  assert.equal(diffText(19.5, 4.73), '+19.5 W (4.7 %)');
  assert.equal(diffText(-3, -0.73), '−3.0 W (0.7 %)');
  assert.equal(diffText(undefined, undefined), '');
});

test('a drive that gives no temperature is told from one that does, and from what is no drive', () => {
  const list = [
    reading('drive/a/read', 'Read', { hardware: 'Disk A', kind: 'other' }),
    reading('drive/a/health', 'Health warning', { hardware: 'Disk A', kind: 'other' }),
    reading('drive/b/read', 'Read', { hardware: 'Disk B', kind: 'other' }),
    reading('drive/b/temperature', 'Temperature', { hardware: 'Disk B', kind: 'temperature' }),
    reading('nvml/x/power', 'Power', { hardware: 'Card', kind: 'power' }),
  ];
  const partOf = (/** @type {any} */ r) => /** @type {any} */ ({ key: r.hardware });
  assert.deepEqual([...givesNoTemperature(list, partOf)], ['Disk A']);
});

test('the names of the kinds of part and of the key figures', () => {
  assert.equal(kindName('graphics_card'), 'Graphics card');
  assert.equal(kindName('something new'), 'Other');
  assert.equal(roleName('temperature'), 'Temperature');
});

test('“Belongs to”: as Candela decides, on its own and every other part, the one chosen checked', () => {
  const parts = /** @type {any[]} */ ([
    { key: 'cpu', name: 'AMD Ryzen 9 9950X3D', kind: 'processor' },
    { key: 'gpu:pci-1-0-0', name: 'ROG Astral RTX 5090 OC', kind: 'graphics_card' },
    { key: 'src:hwmon/x', name: 'Corsair Commander Pro', kind: 'fans' },
    { key: 'calculated', name: 'Calculated', kind: 'calculated' },
  ]);
  /** @type {(string | null)[]} */
  const chosen = [];
  const group = { key: 'wireview/X', source: 'WireView', hardware: 'WireView Pro II', auto: 'gpu:pci-1-0-0', chosen: null, part: 'gpu:pci-1-0-0', movable: true };
  const items = /** @type {any[]} */ (belongsToItems(group, parts, (p) => chosen.push(p)));
  assert.deepEqual(items.map((i) => i.group ?? `${i.label} ${i.checked}`), [
    'Belongs to', 'As Candela decides (ROG Astral RTX 5090 OC) true', 'On its own false', 'AMD Ryzen 9 9950X3D false',
  ]);
  items[2].run();
  items[3].run();
  items[1].run();
  assert.deepEqual(chosen, [OWN, 'cpu', null]);
  const own = /** @type {any[]} */ (belongsToItems({ ...group, chosen: OWN }, parts, () => {}, true));
  assert.equal(own[0].group, 'WireView (WireView Pro II) belongs to');
  assert.deepEqual(own.filter((i) => i.checked).map((i) => i.label), ['On its own']);
  assert.ok(/** @type {any[]} */ (belongsToItems({ ...group, movable: false }, parts, () => {})).slice(1).every((i) => i.disabled));
});

/** Two RTX 3090 on 01:00.0 (in PCIEX16_1) and 02:00.0, an integrated GPU, the processor and a WireView waiting for its card. */
const CARDS = /** @type {any[]} */ ([
  { key: 'cpu', name: 'AMD Ryzen 9 9950X3D', kind: 'processor', groups: [] },
  { key: 'gpu:pci-1-0-0', name: 'NVIDIA GeForce RTX 3090', kind: 'graphics_card', pci: '01:00.0', slot: 'PCIEX16_1', groups: [] },
  { key: 'gpu:pci-2-0-0', name: 'NVIDIA GeForce RTX 3090', kind: 'graphics_card', pci: '02:00.0', groups: [] },
  { key: 'gpu:pci-0-2-0', name: 'AMD Radeon(TM) Graphics', kind: 'graphics_card', pci: '00:02.0', integrated: true, groups: [] },
  { key: 'src:wireview/S', name: 'WireView Pro II', kind: 'power', unplaced: true, groups: [] },
]);

test('two graphics cards of one model: each titled with where it sits, one alone by its name', () => {
  assert.equal(cardPlace(CARDS[1]), 'PCIEX16_1');
  assert.equal(cardPlace(CARDS[2]), '02:00.0');
  assert.equal(cardPlace({ slot: '27', pci: '00:1b.0' }), 'Slot 27', 'a slot named by its number');
  assert.equal(cardPlace(CARDS[0]), '');
  assert.equal(cardWhere(CARDS[1]), 'PCIEX16_1 · PCI 01:00.0');
  assert.equal(cardWhere(CARDS[2]), 'PCI 02:00.0');
  assert.ok(severalCards(CARDS));
  assert.deepEqual(graphicsCards(CARDS).map((p) => p.key), ['gpu:pci-1-0-0', 'gpu:pci-2-0-0'], 'not the integrated one');
  assert.deepEqual(partTitle(CARDS[2], CARDS), { name: 'NVIDIA GeForce RTX 3090', place: '02:00.0' });
  assert.equal(titleText(partTitle(CARDS[1], CARDS)), 'NVIDIA GeForce RTX 3090 · PCIEX16_1');
  assert.deepEqual(partTitle(CARDS[3], CARDS), { name: 'AMD Radeon(TM) Graphics', place: '' }, 'an integrated GPU by its name');
  assert.deepEqual(partTitle(CARDS[0], CARDS), { name: 'AMD Ryzen 9 9950X3D', place: '' });
  // One card: its name alone; its place only in its menu.
  const one = CARDS.filter((p) => p.key !== 'gpu:pci-2-0-0');
  assert.ok(!severalCards(one));
  assert.deepEqual(partTitle(one[1], one), { name: 'NVIDIA GeForce RTX 3090', place: '' });
  const ran = /** @type {string[]} */ ([]);
  const items = /** @type {any[]} */ (cardItems(one[1], one, { rename: () => ran.push('rename'), first: () => ran.push('first') }));
  assert.deepEqual(items.map((i) => i.group ?? i.label), ['PCIEX16_1 · PCI 01:00.0', 'Rename…']);
  items[1].run();
  // Two: First, checked on the first.
  const two = /** @type {any[]} */ (cardItems(CARDS[2], CARDS, { rename: () => {}, first: () => ran.push('first') }));
  assert.deepEqual(two.map((i) => i.group ?? `${i.label} ${!!i.checked}`), ['PCI 02:00.0', 'Rename… false', 'First false']);
  two[2].run();
  assert.deepEqual(ran, ['rename', 'first']);
  assert.ok(/** @type {any[]} */ (cardItems(CARDS[1], CARDS, { rename: () => {}, first: () => {} }))[2].checked);
  assert.deepEqual(cardItems(CARDS[0], CARDS, { rename: () => {}, first: () => {} }), [], 'not a graphics card');
});

test('“Belongs to” offers what the service lists for the source: the two cards, each with where it sits', () => {
  const group = /** @type {any} */ ({ key: 'wireview/S', source: 'WireView', hardware: 'WireView Pro II', auto: 'src:wireview/S', chosen: null, part: 'src:wireview/S', movable: true, pick: true, targets: ['gpu:pci-1-0-0', 'gpu:pci-2-0-0'] });
  const chosen = /** @type {(string | null)[]} */ ([]);
  const items = /** @type {any[]} */ (belongsToItems(group, CARDS, (p) => chosen.push(p)));
  assert.deepEqual(items.map((i) => i.group ?? i.label), [
    'Belongs to', 'As Candela decides (WireView Pro II)', 'On its own', 'NVIDIA GeForce RTX 3090 · PCIEX16_1', 'NVIDIA GeForce RTX 3090 · 02:00.0',
  ]);
  items[4].run();
  assert.deepEqual(chosen, ['gpu:pci-2-0-0']);
  // A part that isn't there now is left out.
  assert.equal(/** @type {any[]} */ (belongsToItems({ ...group, targets: ['gpu:pci-9-0-0'] }, CARDS, () => {})).length, 3);
});

test('the history name that keeps a reading: its own, else a friendly signal made of it alone, never a share of its limit', () => {
  const names = loggedNames([
    { name: 'gpu.temp', logged: true, from: ['nvml/pci-0-27-0/temp'] },
    { name: 'gpu.fan', logged: true, from: ['nvml/pci-0-27-0/fan1', 'nvml/pci-0-27-0/fan2'] },
    { name: 'cpu.clock', logged: false, from: ['system/cpu/clock'] },
    { name: 'sensor:wireview/X/power', logged: true },
    { name: 'wireview.power', logged: true, from: ['wireview/X/power'] },
    { name: 'disk.temp_load', logged: true, from: ['drive/x-1/temp'] },
  ]);
  assert.deepEqual([...names], [['wireview/X/power', 'sensor:wireview/X/power'], ['nvml/pci-0-27-0/temp', 'gpu.temp']]);
});

test('alike readings fold into a summary row: eight of one kind, four of a connector’s pins; per source', () => {
  assert.equal(setLabel('Core 1', 'Core 8'), 'Core 1–8');
  assert.equal(setLabel('12V pin 1 current', '12V pin 6 current'), '12V pin 1–6 current');
  assert.equal(setLabel('A1 B2', 'A3 B4'), 'A1 B2 – A3 B4');
  const part = (/** @type {string} */ group) => ({ key: 'gpu', name: 'Card', kind: 'graphics_card', source: group, group });
  const list = [
    ...[1, 2, 3, 4, 5, 6].map((k) => reading(`asus_power/p/pin${k}_current`, `Pin ${k} current`, { part: part('asus') })),
    ...[1, 2, 3].map((k) => reading(`wireview/X/pin${k}_current`, `Pin ${k} current`, { part: part('wireview') })),
    ...[1, 2, 3, 4, 5, 6, 7].map((k) => reading(`cpu/clock${k}`, `Core ${k}`, { kind: 'clock', unit: 'MHz', part: part('cpu') })),
  ];
  const { sets, setOf } = readingSets(list, (r) => /** @type {any} */ (r).part);
  assert.deepEqual([...sets.values()].map((s) => [s.label, s.ids.length]), [['Pin 1–6 current', 6]]);
  assert.equal(setOf.get('wireview/X/pin1_current'), undefined, 'three pins of another source stay rows');
  assert.equal(setOf.get('cpu/clock1'), undefined, 'seven cores stay rows');
});

test('a tight title drops the maker\'s words of an automatic name, never of the user\'s', async () => {
  const { shortCard, tightTitle } = await import('../js/lib/sensor-parts.js');
  const card = (/** @type {object} */ more) => /** @type {any} */ ({ key: 'gpu:pci-1-0-0', kind: 'graphics_card', pci: '01:00.0', name: 'NVIDIA GeForce RTX 3090', ...more });
  assert.equal(shortCard(card({})), 'RTX 3090');
  assert.equal(shortCard(card({ name: 'AMD Radeon(TM) RX 7900 XTX' })), 'RX 7900 XTX');
  assert.equal(shortCard(card({ name: 'Intel(R) Arc A770' })), 'Arc A770');
  assert.equal(shortCard(card({ name: 'NVIDIA', auto_name: 'NVIDIA' })), 'NVIDIA');
  assert.equal(shortCard(card({ name: 'NVIDIA top', auto_name: 'NVIDIA GeForce RTX 3090' })), 'NVIDIA top');
  const two = [card({}), card({ key: 'gpu:pci-2-0-0', pci: '02:00.0' })];
  assert.equal(tightTitle(two[0], two).name, 'RTX 3090');
  assert.equal(tightTitle(two[0], [two[0]]).name, 'NVIDIA GeForce RTX 3090');
});

test('what the PC draws: a power supply’s output when it reports one, else the processor and each card once, never a WireView on top', () => {
  /** @type {Map<string, any>} */
  const byId = new Map();
  /** @param {string} key @param {string} kind @param {[string, string, number | null][]} figs @param {Record<string, unknown>} [more] */
  const part = (key, kind, figs, more = {}) => {
    for (const [, id, value] of figs) byId.set(id, { id, value });
    return /** @type {any} */ ({ key, name: key, kind, readings: figs.length, sources: [], groups: [], figures: figs.map(([role, id]) => ({ role, id, history: `sensor:${id}` })), ...more });
  };
  const cpu = part('cpu', 'processor', [['temperature', 'cpu/t', 60], ['power', 'cpu/p', 90]]);
  // A card read by NVML and a WireView: its headline (the cable) once.
  const top = part('gpu:pci-1-0-0', 'graphics_card', [['temperature', 'nvml/1/t', 61], ['power', 'wireview/A/power', 320]]);
  byId.set('nvml/1/power', { id: 'nvml/1/power', value: 335 });
  const bottom = part('gpu:pci-2-0-0', 'graphics_card', [['power', 'nvml/2/power', 290]]);
  const igpu = part('gpu:pci-0-2-0', 'graphics_card', [['power', 'i915/power', 12]], { integrated: true });
  // A WireView on its own, measuring a card already counted.
  const wv = part('src:wireview/B', 'power', [['power', 'wireview/B/power', 300]], { sources: ['WireView'] });
  assert.ok(isWireView(wv));

  const cards = powerDraw([cpu, top, bottom, igpu, wv], byId);
  assert.equal(cards?.by, 'parts');
  assert.equal(cards?.total, 700);
  assert.deepEqual(cards?.cards.map((x) => [x.part, x.value]), [['gpu:pci-1-0-0', 320], ['gpu:pci-2-0-0', 290]]);
  assert.deepEqual(cards?.cpu.map((x) => x.history), ['sensor:cpu/p']);

  // Without the processor's power: the cards alone.
  const noCpu = part('cpu', 'processor', [['temperature', 'cpu/t', 60]]);
  assert.equal(powerDraw([noCpu, top, bottom], byId)?.total, 610);
  // A card whose power has no value now counts nothing.
  byId.set('nvml/2/power', { id: 'nvml/2/power', value: null });
  assert.equal(powerDraw([noCpu, top, bottom], byId)?.total, 320);
  byId.set('nvml/2/power', { id: 'nvml/2/power', value: 290 });

  // A power supply that reports its output: that is the total; its other figures come along.
  const psu = part('dev:corsair_psu:1', 'power', [['power', 'psu/out', 640], ['current', 'psu/a', 53], ['voltage', 'psu/v', 12.1]], { name: 'HX1500i' });
  assert.ok(!isWireView(psu));
  const whole = powerDraw([cpu, top, bottom, psu, wv], byId);
  assert.equal(whole?.by, 'psu');
  assert.equal(whole?.total, 640);
  assert.deepEqual(whole?.psus.map((p) => p.name), ['HX1500i']);
  assert.deepEqual(whole?.others.map((o) => [o.role, o.value]), [['current', 53], ['voltage', 12.1]]);
  assert.equal(whole?.cards.length, 2);
  // Its output without a value now: the parts again.
  byId.set('psu/out', { id: 'psu/out', value: null });
  assert.equal(powerDraw([cpu, top, bottom, psu], byId)?.by, 'parts');

  // Nothing reports power: nothing.
  assert.equal(powerDraw([noCpu, part('memory', 'memory', [['load', 'mem/l', 40]]), wv], byId), null);
});
