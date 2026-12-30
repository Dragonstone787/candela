import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  boardOf, boostWith, CardHistory, changeRows, compareHint, pcieHealth, effectiveMemMhz, fanTexts, fmtAmps, fmtVolts, gpuMapOf, HISTORY_MS, isStock,
  memLayoutOf, memText, modeDraft, modeIsOn, modeText, onCardRows, partTemps, pcieText, pinLevel, pinView, plugOf, powerPct, spanUnits, stockDiff, trendRange, trendScale,
  videoText, vramSensorsOf, vramText,
} from '../js/lib/gpu-live.js';
import { pendingChanges } from '../js/lib/gpu.js';

const control = (over) => ({ supported: true, writable: true, step: 1, changed: false, ...over });
/** Like an ASUS ROG Astral RTX 5090 OC on Windows, as `GET /api/gpu` has it. */
const astral = (over = {}) => ({
  id: 'nvml:GPU-1', name: 'NVIDIA GeForce RTX 5090', vendor: 'nvidia',
  live: {
    core_clock_mhz: 1372, mem_clock_mhz: 14001, power_w: 69, temp_c: 37, hotspot_c: null, vram_temp_c: 46,
    fans: [{ percent: 30, rpm: 573 }, { percent: 30, rpm: 590 }], fan_percent: 30, fan_rpm: 573,
    boost_clock_mhz: 2580, base_clock_mhz: 2017, core_voltage_mv: 890, load_pct: 3, mem_load_pct: 1,
    vram_used_mb: 2150, vram_total_mb: 32607, encoder_pct: 0, decoder_pct: 4,
    pcie: { generation: 1, width: 16, max_generation: 5, max_width: 16 },
  },
  power_limit: control({ field: 'power_limit_w', unit: 'W', current: 600, default: 600, min: 400, max: 600 }),
  core_offset: control({ field: 'core_offset_mhz', unit: 'MHz', current: 0, default: 0, min: -1000, max: 1000 }),
  mem_offset: control({ field: 'mem_offset_mhz', unit: 'MHz', current: 0, default: 0, min: -2000, max: 6000 }),
  ...over,
});
const KEYS = ['power_limit', 'core_offset', 'mem_offset'];

test('NVIDIA’s memory clock at the effective rate GPU Tweak III shows; AMD’s as it is', () => {
  assert.equal(effectiveMemMhz(astral()), 28002);
  assert.equal(effectiveMemMhz({ vendor: 'amd', live: { mem_clock_mhz: 2518 } }), null);
  assert.equal(effectiveMemMhz({ vendor: 'nvidia', live: {} }), null);
});

test('the power limit in percent of the default, as GPU Tweak III’s power target', () => {
  const c = astral().power_limit;
  assert.equal(powerPct(600, c), 100);
  assert.equal(powerPct(400, c), 67);
  assert.equal(powerPct(600, { ...c, default: null }), null, 'no default stated');
  assert.equal(powerPct(10, { unit: '%', default: 0 }), null, 'AMD counts in percent already');
});

test('every fan, or the one an older service reports', () => {
  assert.deepEqual(fanTexts(astral().live), [{ label: 'Fan 1', text: '30 % · 573 rpm' }, { label: 'Fan 2', text: '30 % · 590 rpm' }]);
  assert.deepEqual(fanTexts({ fan_percent: 30, fan_rpm: 1100 }), [{ label: 'Fan', text: '30 % · 1,100 rpm' }]);
  assert.deepEqual(fanTexts({ fans: [], fan_rpm: 0 }), [{ label: 'Fan', text: '0 rpm' }], 'AMD: rpm only');
  assert.deepEqual(fanTexts(undefined), [{ label: 'Fan', text: '–' }]);
});

test('the boost clock follows the core offset from the one the card has now', () => {
  assert.equal(boostWith(astral(), 30), 2610);
  const oc = astral();
  oc.core_offset.current = 30;
  oc.live.boost_clock_mhz = 2610;
  assert.equal(boostWith(oc, 0), 2580);
  assert.equal(boostWith(astral({ live: {} }), 30), null, 'Linux: no boost clock');
});

test('the thermal map: an RTX 50 card without a hot spot shows its memory once, never one value per chip', () => {
  const m = gpuMapOf(astral());
  assert.equal(m.core, 37);
  assert.equal(m.hotspot, null, 'RTX 50: no hot spot, nothing made up');
  assert.equal(m.memory, 46);
  assert.deepEqual([m.cache, m.vrm, m.board, m.connector], [null, null, null, null]);
  assert.equal(m.fanRpm, 590, 'the fastest fan');
  // No memory value either: nothing beyond the GPU's own temperature, no map.
  assert.equal(gpuMapOf(astral({ live: { ...astral().live, vram_temp_c: null } })), null);
});

test('the thermal map: an RTX 50 card that does report a hot spot shows it on the die', () => {
  const g = astral({ live: { ...astral().live, hotspot_c: 51.5, vram_temp_c: null } });
  const m = gpuMapOf(g);
  assert.deepEqual([m.core, m.hotspot, m.memory], [37, 51.5, null]);
});

test('the thermal map: an RX 7900 XTX with the memory, cache dies and voltage regulators ADL reports', () => {
  const amd = {
    vendor: 'amd', name: 'AMD Radeon RX 7900 XTX',
    live: { temp_c: 63, hotspot_c: 86, vram_temp_c: 74, mcd_hotspot_c: 71, vr_core_c: 68, vr_soc_c: null, vr_mem_c: 64, fans: [], fan_rpm: 1712 },
  };
  const m = gpuMapOf(amd);
  assert.deepEqual([m.core, m.hotspot, m.memory, m.cache], [63, 86, 74, 71]);
  assert.deepEqual(m.vrm, { core: 68, soc: null, memory: 64 });
  assert.equal(m.fanRpm, 1712);
  // An older service without the new fields: the hot spot and memory still map.
  const older = gpuMapOf({ vendor: 'amd', live: { temp_c: 50, hotspot_c: 60, vram_temp_c: null } });
  assert.deepEqual([older.vrm, older.cache, older.memory], [null, null, null]);
  // A fan standing still gives no fan line.
  assert.equal(gpuMapOf({ live: { temp_c: 40, hotspot_c: 45, fan_rpm: 0 } }).fanRpm, null);
});

test('the thermal map: Power Detector+ adds the board’s spots and the connector', () => {
  const pd = {
    state: 'ok', total_w: 583, pins: [1, 2, 3, 4, 5, 6].map((pin) => ({ pin, amps: 8.2 })),
    thermal_map: { top: 40.2, left: null, right: null, bottom: 41, centre: 37, fan_rpm: 1240 },
  };
  const m = gpuMapOf(astral({ power_detector: pd }));
  assert.deepEqual(m.board, { top: 40.2, left: null, right: null, bottom: 41 });
  assert.deepEqual(m.connector, { watts: 583, level: 'normal' });
  assert.equal(m.fanRpm, 1240, 'the map’s fastest fan');
  // Power Detector+ off: neither spots nor connector.
  const off = gpuMapOf(astral({ power_detector: { state: 'off' } }));
  assert.deepEqual([off.board, off.connector], [null, null]);
});

test('the memory’s single sensors: the hottest is the one value for the chips, the single ones a list', () => {
  const live = { ...astral().live, vram_temp_c: null, vram_sensors: [{ id: 0, c: 56 }, { id: 1, c: 62 }, { id: 2, c: null }, 'x'] };
  assert.deepEqual(vramSensorsOf(live), { each: [{ id: 0, c: 56 }, { id: 1, c: 62 }], lo: 56, hi: 62 });
  const m = gpuMapOf(astral({ live }));
  assert.equal(m?.memory, 62, 'the hottest, when the service gives no single value');
  assert.deepEqual(m?.vram, { each: [{ id: 0, c: 56 }, { id: 1, c: 62 }], lo: 56, hi: 62 });
  assert.equal(gpuMapOf(astral({ live: { ...live, vram_temp_c: 63 } }))?.memory, 63, 'the service’s own value first');
  for (const v of [undefined, null, [], [{ id: 0, c: null }]]) assert.equal(vramSensorsOf({ vram_sensors: v }), null);
});

test('the parts beside the GPU that a card reports: a Radeon’s regulators and cache dies, an older service’s four sides', () => {
  assert.deepEqual(partTemps({ live: { vr_core_c: 68, vr_soc_c: null, vr_mem_c: 64, mcd_hotspot_c: 71 } }), [{ key: 'core', c: 68 }, { key: 'memory', c: 64 }, { key: 'cache', c: 71 }]);
  const pd = { state: 'ok', pins: [{ pin: 1, amps: 8 }], thermal_map: { top: 40, left: 39, right: null, bottom: 41 } };
  assert.deepEqual(partTemps(astral({ power_detector: pd })), [{ key: 'top', c: 40 }, { key: 'left', c: 39 }, { key: 'bottom', c: 41 }]);
  const words = { words: [{ word: 0, name: 'Left VRM', c: 40 }] };
  assert.deepEqual(partTemps(astral({ power_detector: { ...pd, board: words } })), [], 'with each sensor known, the sides made of them aren’t listed again');
  assert.deepEqual(partTemps({}), []);
});

test('the power plug’s pins: Power Detector+’s, else a WireView’s at this card, else none', () => {
  const pins = [8.1, 8.2, 8.3, 8.4, 8.5, 8.6].map((amps, i) => ({ pin: i + 1, amps }));
  const own = plugOf(astral({ power_detector: { state: 'ok', total_w: 601.2, pins } }), []);
  assert.equal(own?.from, 'Power Detector+');
  assert.deepEqual(own?.amps, [8.1, 8.2, 8.3, 8.4, 8.5, 8.6]);
  assert.ok(Math.abs(/** @type {number} */ (own?.volts) * 50.1 - 601.2) < 1e-6, 'the pins together give the watts the map shows');
  const at = (/** @type {string} */ id, /** @type {number | null} */ value, key = 'gpu:pci-1') => /** @type {any} */ ({ id: `wv/1/${id}`, value, hardware: 'WireView Pro II', part: { source: 'WireView', key } });
  const readings = [at('pin2_current', 7.2), at('pin1_current', 7.1), at('voltage', 12.05), at('pin3_current', null), at('pin1_current', 1, 'gpu:pci-2')];
  assert.deepEqual(plugOf({ ...astral(), part: 'gpu:pci-1' }, readings), { from: 'WireView Pro II', amps: [7.1, 7.2], volts: 12.05, warnA: 9.5, alertA: 12.5 });
  assert.equal(plugOf(astral(), readings), null, 'a service that doesn’t say which plug is this card’s');
  assert.equal(plugOf(astral(), []), null);
});

test('the memory chips as the service counts them: an RTX 3090 on both sides, a 4090 on one', () => {
  const rtx3090 = { bus_width_bits: 384, bus_width_from: 'driver', vram_mb: 24576, type: 'GDDR6X', chip: 'GA102', chips: 24, chip_gb: 1, per_side: 12, clamshell: true, front: { top: 3, left: 4, right: 4, bottom: 1 }, front_from: 'table' };
  const l = memLayoutOf(rtx3090);
  assert.deepEqual(l, { front: { top: 3, left: 4, right: 4, bottom: 1 }, perSide: 12, clamshell: true, chips: 24, chipGb: 1, type: 'GDDR6X', bus: 384, chip: 'GA102', reference: true });
  assert.equal(memText(l), '24 × 1 GB GDDR6X · 384-bit · both sides');
  const rtx4090 = memLayoutOf({ ...rtx3090, chip: 'AD102', chips: 12, chip_gb: 2, clamshell: false });
  assert.equal(memText(rtx4090), '12 × 2 GB GDDR6X · 384-bit');
  // A bus width alone (no memory size): positions, no telling the back.
  const bare = memLayoutOf({ bus_width_bits: 192, per_side: 6, chips: null, clamshell: null, front: { top: 1, left: 2, right: 2, bottom: 1 }, front_from: 'count' });
  assert.deepEqual([bare?.clamshell, bare?.reference, memText(bare)], [null, false, '6 chips · 192-bit']);
  // Nothing to place: no layout.
  for (const m of [null, {}, { per_side: 0, front: {} }, { per_side: 4 }, { per_side: 4, front: { top: 0, left: 0, right: 0, bottom: 0 } }, { type: 'HBM', per_side: null }]) {
    assert.equal(memLayoutOf(m), null, JSON.stringify(m));
  }
  assert.equal(memText(null), '');
});

test('the thermal map: a card whose chips are counted has a map even with its temperature alone', () => {
  const linux5090 = {
    vendor: 'nvidia', live: { temp_c: 55, hotspot_c: null, vram_temp_c: null },
    memory: { bus_width_bits: 512, per_side: 16, chips: 16, chip_gb: 2, clamshell: false, front: { top: 4, left: 5, right: 5, bottom: 2 }, front_from: 'table' },
  };
  const m = gpuMapOf(linux5090);
  assert.equal(m?.core, 55);
  assert.equal(m?.memory, null, 'no memory value is made up');
  assert.equal(m?.layout?.perSide, 16);
  // Without the count: as before, nothing beyond the temperature, no map.
  assert.equal(gpuMapOf({ ...linux5090, memory: null }), null);
});

test('the smaller readings in words', () => {
  assert.deepEqual(pcieText(astral().live.pcie), { now: '1.1 x16', max: '5.0 x16' });
  assert.deepEqual(pcieText({ generation: 4, width: 8 }), { now: '4.0 x8', max: null });
  assert.equal(pcieText(null), null);
  assert.equal(vramText(astral().live), '2,150 / 32,607 MB');
  assert.equal(vramText({ vram_used_mb: 1800 }), '1,800 MB');
  assert.equal(vramText({}), null);
  assert.equal(videoText(astral().live), 'encoder 0 % · decoder 4 %');
  assert.equal(videoText({}), null);
});

test('how the settings count next to GPU Tweak III and MSI Afterburner', () => {
  const g = astral();
  assert.match(compareHint('power_limit', g, 600), /percent of the default/);
  assert.match(compareHint('core_offset', g, 30), /boost clock with this offset is 2,610 MHz/);
  assert.doesNotMatch(compareHint('core_offset', astral({ live: {} }), 30), /boost clock/);
  // NVIDIA's memory offset counts the effective rate: Afterburner's is half.
  assert.match(compareHint('mem_offset', g, 2000), /\(\+1,000 MHz there\)/);
  assert.match(compareHint('mem_offset', g, -500), /\(−250 MHz there\)/);
  assert.equal(compareHint('mem_offset', { ...g, vendor: 'amd' }, 100), null, 'AMD counts alike');
  assert.equal(compareHint('temp_target', g, 83), null);
});

test('a card maker’s mode becomes a draft and is on when the card has its values', () => {
  const g = astral();
  const oc = { id: 'oc', name: 'OC mode', values: { power_limit_w: 600, core_offset_mhz: 30, mem_offset_mhz: 0 } };
  const def = { id: 'default', name: 'Default mode', values: { power_limit_w: 600, core_offset_mhz: 0, mem_offset_mhz: 0 } };
  assert.deepEqual(modeDraft(g, oc, KEYS), { power_limit: 600, core_offset: 30, mem_offset: 0 });
  assert.deepEqual(modeDraft(g, { values: { fan_speed_pct: 50 } }, KEYS), {}, 'fields the card lacks are left out');
  assert.equal(modeIsOn(g, def, KEYS), true);
  assert.equal(modeIsOn(g, oc, KEYS), false);
  assert.equal(modeIsOn(g, { values: {} }, KEYS), false, 'a mode without values is never on');
  assert.equal(modeText(g, oc, KEYS), 'Boost 2,610 MHz · 600 W (100 %)');
  assert.equal(modeText(astral({ live: {} }), { values: { core_offset_mhz: 30, mem_offset_mhz: 500 } }, KEYS), '+30 MHz core · +500 MHz memory');
});

test('Power Detector+ pins against ASUS’s levels, as GPU Tweak III has them', () => {
  assert.equal(pinLevel(0), 'warning', 'a pin that carries nothing: a bad contact');
  assert.equal(pinLevel(0.01), 'normal');
  assert.equal(pinLevel(9.19), 'normal');
  assert.equal(pinLevel(9.2), 'warning');
  assert.equal(pinLevel(12.5), 'alert');
  assert.equal(pinLevel(17), 'critical');
  const amps = [8.12, 8.2, 8.29, 8.38, 0, 9.3];
  const pd = {
    state: 'ok', levels: { low_a: 0.01, warn_a: 9.2, alert_a: 12.5, critical_a: 17 }, rating_a: 9.5,
    watts: 586.2, total_w: 593.3, amps: 42.29, imbalance_pct: 31.9, input_v: 11.92,
    pins: amps.map((a, i) => ({ pin: i + 1, amps: a, max_amps: a + 0.5, volts: 11.94, watts: a * 11.94 })),
    thermal_map: { top: 40.2, left: 39.4, right: null, bottom: 41, centre: 37, fan_rpm: 573 },
  };
  const v = pinView(pd);
  assert.equal(v.pins.length, 6);
  assert.deepEqual(v.pins.map((p) => p.level), ['normal', 'normal', 'normal', 'normal', 'warning', 'warning']);
  assert.equal(v.level, 'warning');
  assert.deepEqual(v.dead, [5]);
  assert.deepEqual([v.highest.pin, v.highest.amps], [6, 9.3]);
  assert.equal(v.sessionMax, 9.8);
  assert.equal(v.watts, 593.3, 'GPU Tweak III’s total first');
  assert.equal(v.pinWatts, 586.2);
  assert.equal(v.inputV, 11.92);
  assert.deepEqual(v.marks.map((m) => [m.amps, m.level]), [[9.2, 'warning'], [12.5, 'alert']]);
  assert.ok(Math.abs(v.marks[0].at - 9.2 / 13) < 1e-9);
  assert.ok(Math.abs(v.pins[0].fill - 8.12 / 13) < 1e-9);
  assert.deepEqual(v.map, { top: 40.2, left: 39.4, right: null, bottom: 41, centre: 37, fanRpm: 573 });
  // The service's level wins; past the scale, a bar is full.
  const hot = pinView({ ...pd, pins: [{ pin: 1, amps: 14, level: 'alert' }, { pin: 2, amps: 17.5, level: 'critical' }] });
  assert.deepEqual(hot.pins.map((p) => [p.level, p.fill]), [['alert', 1], ['critical', 1]]);
  assert.equal(hot.level, 'critical');
  // An older answer without levels or map still reads.
  const plain = pinView({ state: 'ok', pins: [{ pin: 1, amps: 9.4 }] });
  assert.equal(plain.pins[0].level, 'warning');
  assert.equal(plain.map, null);
  assert.equal(plain.watts, null);
  for (const state of ['off', 'error', 'waiting']) assert.equal(pinView({ state }), null);
  assert.equal(pinView({ state: 'ok', pins: [] }), null);
  assert.equal(fmtAmps(8.1234), '8.1 A');
  assert.equal(fmtVolts(12.0), '12.00 V');
  assert.equal(fmtAmps(null), '–');
});

test('PCIe link health: clean, steady, rising against the first counts', () => {
  const at = (/** @type {Record<string, number>} */ c) => Object.entries(c).map(([id, count]) => ({ id, count }));
  assert.equal(pcieHealth(undefined), null);
  assert.equal(pcieHealth([]), null, 'no counters: nothing to say');
  const clean = pcieHealth(at({ replay: 0, recovery: 9, fatal: 0 }));
  assert.deepEqual([clean?.state, clean?.errors, clean?.recoveries, clean?.tone], ['clean', 0, 9, null], 'retraining is no error');
  const steady = pcieHealth(at({ replay: 0, bad_tlp: 52211, recovery: 10464 }), { bad_tlp: 52211, recovery: 10000 });
  assert.deepEqual([steady?.state, steady?.errors, steady?.rose], ['steady', 52211, 0], 'a retraining link alone doesn’t warn');
  const rising = pcieHealth(at({ replay: 2, bad_tlp: 10 }), { replay: 0, bad_tlp: 4 });
  assert.deepEqual([rising?.state, rising?.rose, rising?.tone], ['rising', 8, 'warn']);
  assert.equal(pcieHealth(at({ fatal: 1 }), { fatal: 0 })?.tone, 'bad');
  // A counter below its first count: the driver restarted, counting from there.
  assert.equal(pcieHealth(at({ replay: 1 }), { replay: 50 })?.state, 'steady');
});

test('Power Detector+’s board words by name', () => {
  assert.equal(boardOf(null), null);
  assert.equal(boardOf({ words: [] }), null);
  const b = boardOf({ confirmed: false, words: [{ word: 0, id: 'w0', name: 'Left VRM', part: 'vrm', side: 'left', c: 40.5, raw: '0x0195' }, { word: 6, part: 'nonsense', side: 'middle', c: 36.3 }, { word: 7, c: null }] });
  assert.equal(b?.confirmed, false);
  assert.deepEqual(b?.sensors.map((x) => [x.name, x.part, x.side, x.raw]), [['Left VRM', 'vrm', 'left', '0x0195'], ['Word 6', 'board', null, null]]);
  assert.deepEqual([b?.layout, b?.placed, b?.model], [null, {}, null], 'an older service: no board, no placing');
  // An older service's "Core" is no longer drawn on the die: it's a board sensor.
  const m = gpuMapOf({ live: { temp_c: 40 }, power_detector: { state: 'ok', pins: [{ pin: 1, amps: 1 }], board: { confirmed: true, words: [{ word: 1, name: 'Core', part: 'core', side: 'top', c: 43.1 }] } } });
  assert.equal(m?.sensors?.[0].part, 'board');
  assert.equal(m?.namesConfirmed, true);
  assert.equal(m?.boardLayout, null);
});

test('Power Detector+ on a board Candela knows: its sensor chips and the owner’s placing', () => {
  const spots = [
    { name: 'SU317', x: 0.11, y: 0.16, place: 'top of the left VRM column', words: [0, 7] },
    { name: 'SU310', x: 0.09, y: 1.4, place: 'bottom of the left VRM column', words: [0, 7] },
    { name: 'bad', x: 'left' },
  ];
  const b = boardOf({
    confirmed: false, model: '1043:89E3', layout: { id: 'astral-5090', name: 'ROG Astral RTX 5090', spots },
    // A word that isn't one, and a spot the board doesn't have, are left out.
    placed: { w0: 'SU310', w9: 'SU317', w7: 'SU999' },
    words: [{ word: 0, name: 'Left VRM', part: 'vrm', side: 'left', c: 40.5 }],
  });
  assert.equal(b?.model, '1043:89E3');
  assert.equal(b?.layout?.id, 'astral-5090');
  assert.deepEqual(b?.layout?.spots.map((s) => [s.name, s.y]), [['SU317', 0.16], ['SU310', 1]], 'fractions kept on the board');
  assert.deepEqual(b?.placed, { w0: 'SU310' });
  const m = gpuMapOf({ live: { temp_c: 40 }, power_detector: { state: 'ok', pins: [{ pin: 1, amps: 1 }], board: { model: '1043:89E3', layout: { id: 'astral-5090', name: 'x', spots }, placed: { w0: 'SU317' }, words: [{ word: 0, name: 'Left VRM', c: 40 }] } } });
  assert.equal(m?.boardLayout?.spots.length, 2);
  assert.deepEqual(m?.placed, { w0: 'SU317' });
  assert.equal(m?.model, '1043:89E3');
});

test('the history of the main readings: a gap for a reading the card lacks, ten seconds at least, five minutes at most', () => {
  const h = new CardHistory(240);
  const t0 = 1_000_000;
  h.push({ temp_c: 60, power_w: 120.5, core_clock_mhz: 1900 }, t0);
  h.push({ temp_c: 62, power_w: null, core_clock_mhz: 1950 }, t0 + 1500);
  assert.equal(h.series.temp.count, 2);
  assert.ok(Number.isNaN(h.series.power.at(1)), 'no power reading: a gap');
  assert.deepEqual(h.series.temp.stats(), { min: 60, avg: 61, max: 62, n: 2 });
  assert.equal(h.span(t0 + 1500), 10_000, 'at least ten seconds, so the line isn’t a dot in an empty box');
  assert.equal(h.span(t0 + 24_000), 24_000);
  assert.equal(h.span(t0 + 120_000), 120_000, 'all it holds');
  assert.equal(h.span(t0 + 3_600_000), HISTORY_MS, 'five minutes at most');
  assert.equal(new CardHistory().span(t0), 10_000, 'empty');
  // It keeps its size: 240 values, the oldest dropped.
  for (let k = 0; k < 300; k++) h.push({ temp_c: 50 + (k % 3) }, t0 + 3000 + k * 1500);
  assert.equal(h.series.temp.count, 240);
});

test('the highest temperatures since the page opened: the GPU’s own, the board’s sensors and the other parts', () => {
  const h = new CardHistory();
  const at = (/** @type {number} */ c) => /** @type {any} */ ([{ word: 3, c }]);
  h.push({ temp_c: 60, hotspot_c: 71, vram_temp_c: null }, 0, at(50), [{ key: 'core', c: 66 }]);
  h.push({ temp_c: 64, hotspot_c: 70 }, 1000, at(48.5), [{ key: 'core', c: 67 }]);
  h.push({ temp_c: 55 }, 2000);
  assert.deepEqual(h.highest, { temp: 64, hotspot: 71, w3: 50, 'part.core': 67 }, 'none for a reading the card doesn’t have');
  assert.equal(h.series.hotspot.count, 3);
  assert.ok(Number.isNaN(h.series.vram.at(0)));
});

test('a reading’s line keeps its least range, so a steady value stays a calm line', () => {
  // A steady 62 °C: 15 °C around it (and a tenth more), never below 0.
  const [lo, hi] = trendScale('temp', { min: 61, max: 63, n: 40 });
  assert.ok(Math.abs(hi - lo - 16.5) < 1e-9, `${lo}–${hi}`);
  assert.ok(Math.abs((lo + hi) / 2 - 62) < 1e-9, 'centred on the values');
  // Power: a quarter of the limit at least, 40 W when there is no limit.
  const [plo, phi] = trendScale('power', { min: 30, max: 31, n: 10 }, 400);
  assert.ok(Math.abs(phi - plo - 110) < 1e-9 && plo === 0, `${plo}–${phi}: never below 0`);
  const [nlo, nhi] = trendScale('power', { min: 100, max: 101, n: 10 }, null);
  assert.ok(Math.abs(nhi - nlo - 44) < 1e-9);
  // A reading that moves more than its least range: its own range, a tenth wider.
  const [clo, chi] = trendScale('clock', { min: 210, max: 1950, n: 10 });
  assert.ok(Math.abs(chi - clo - 1740 * 1.1) < 1e-6, `${clo}–${chi}`);
  assert.deepEqual(trendScale('temp', { min: NaN, max: NaN, n: 0 }), [NaN, NaN], 'no values: the line fits what it has');
  assert.deepEqual(trendScale('temp', null), [NaN, NaN]);
});

test('a reading’s lowest and highest, and the span shown in words', () => {
  assert.equal(trendRange({ min: 61.4, max: 63.2, n: 30 }), '61–63');
  assert.equal(trendRange({ min: 210, max: 210.3, n: 30 }), '210', 'the same: one number');
  assert.equal(trendRange({ min: 1905, max: 2010, n: 3 }), '1,905–2,010');
  assert.equal(trendRange({ min: 60, max: 60, n: 1 }), '', 'one value: no range');
  assert.equal(trendRange(null), '');
  assert.deepEqual(spanUnits(30_000), { n: 30, unit: 's' });
  assert.deepEqual(spanUnits(44_000), { n: 40, unit: 's' });
  assert.deepEqual(spanUnits(59_999), { n: 60, unit: 's' });
  assert.deepEqual(spanUnits(150_000), { n: 2, unit: 'min' });
  assert.deepEqual(spanUnits(HISTORY_MS), { n: 5, unit: 'min' });
});

test('how far a value is from stock: in watts and percent for the power limit, signed for offsets, nothing at stock', () => {
  const g = astral({ power_limit: control({ field: 'power_limit_w', unit: 'W', current: 350, default: 350, min: 100, max: 400, step: 1 }) });
  assert.deepEqual(stockDiff('power_limit', g.power_limit, 300), { text: '−50 W (−14 %)', pct: -14 });
  assert.deepEqual(stockDiff('power_limit', g.power_limit, 400), { text: '+50 W (+14 %)', pct: 14 });
  assert.equal(stockDiff('power_limit', g.power_limit, 350), null, 'stock');
  assert.equal(stockDiff('power_limit', g.power_limit, 350.4), null, 'within half a step');
  assert.deepEqual(stockDiff('core_offset', g.core_offset, 60), { text: '+60 MHz', pct: null });
  assert.deepEqual(stockDiff('mem_offset', g.mem_offset, -250), { text: '−250 MHz', pct: null });
  assert.deepEqual(stockDiff('power_limit', { unit: '%', default: 0, step: 1 }, -10), { text: '−10 %', pct: null }, 'AMD counts in percent already');
  assert.deepEqual(stockDiff('voltage', { unit: 'mV', default: 1100, step: 5 }, 1050), { text: '−50 mV', pct: null });
  assert.equal(stockDiff('core_clock_max', { unit: 'MHz', default: 3090, max: 3090 }, 1950), null, 'a limit, not a difference');
  assert.equal(stockDiff('zero_rpm', { unit: 'toggle', default: 1 }, 0), null);
  assert.equal(stockDiff('temp_target', { unit: '°C', default: null }, 80), null, 'no default stated');
  assert.equal(stockDiff('power_limit', g.power_limit, null), null);
  // Stock or not, also for "no limit".
  const lim = { unit: 'MHz', default: 3090, max: 3090, step: 15, takes_no_limit: true };
  assert.equal(isStock('core_clock_max', lim, null), true, 'no limit is stock');
  assert.equal(isStock('core_clock_max', lim, 1950), false);
  assert.equal(isStock('core_clock_max', { unit: 'MHz', max: 3090 }, 3090), true, 'an older service: the top is no limit');
  assert.equal(isStock('power_limit', g.power_limit, 350), true);
  assert.equal(isStock('power_limit', g.power_limit, 300), false);
  assert.equal(isStock('temp_target', { unit: '°C', default: null }, 80), null, 'no default: not known');
});

test('on the card: each value that isn’t stock with its stock value and the difference; what Apply would change, raises marked', () => {
  const g = astral({
    power_limit: control({ field: 'power_limit_w', unit: 'W', current: 500, default: 600, min: 400, max: 600, changed: true }),
    core_offset: control({ field: 'core_offset_mhz', unit: 'MHz', current: 90, default: 0, min: -1000, max: 1000, changed: true }),
    core_clock_max: control({ field: 'core_clock_max_mhz', unit: 'MHz', current: 2400, default: 3090, min: 210, max: 3090, changed: true, takes_no_limit: true }),
  });
  assert.deepEqual(onCardRows(g), [
    { key: 'power_limit', label: 'Power limit', now: '500 W', stock: '600 W', diff: '−100 W (−17 %)' },
    { key: 'core_offset', label: 'Core clock offset', now: '+90 MHz', stock: '0 MHz', diff: '+90 MHz' },
    { key: 'core_clock_max', label: 'Core clock limit', now: '2,400 MHz', stock: '3,090 MHz', diff: '' },
  ]);
  assert.deepEqual(onCardRows(astral()), [], 'stock: nothing');
  const changes = pendingChanges(g, { power_limit: 600, core_offset: 60, mem_offset: 500, core_clock_max: null });
  assert.deepEqual(changeRows(g, changes), [
    { key: 'power_limit', label: 'Power limit', from: '500 W', to: '600 W', raise: false },
    { key: 'core_offset', label: 'Core clock offset', from: '+90 MHz', to: '+60 MHz', raise: false },
    { key: 'core_clock_max', label: 'Core clock limit', from: '2,400 MHz', to: 'no limit', raise: false },
    { key: 'mem_offset', label: 'Memory clock offset', from: '0 MHz', to: '+500 MHz', raise: true },
  ], 'back towards stock is no raise; a memory offset above stock is');
});
