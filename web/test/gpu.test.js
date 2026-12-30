import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  blockedBy, changeBody, CONFIRM_S, fmtLive, fmtSetting, fmtValue, fromSlider, nowOf, pendingChanges, raiseKinds, resultLines, riskOf,
  revertFailure, savedText, secondsLeft, settingsOf, shortName, startBlocked, startGuard, stockBack, trialBody,
} from '../js/lib/gpu.js';
import { modeDraft } from '../js/lib/gpu-live.js';

const control = (over) => ({ field: 'core_offset_mhz', supported: true, unit: 'MHz', current: 0, default: 0, min: -1000, max: 1000, step: 1, changed: false, saved: null, writable: true, needs_admin: false, reason: null, ...over });
const nvidia = () => ({
  id: 'demo:gpu0', name: 'Demo NVIDIA GPU', experimental: false,
  power_limit: control({ field: 'power_limit_w', unit: 'W', current: 575, default: 575, min: 400, max: 600 }),
  core_offset: control({}),
  mem_offset: control({ field: 'mem_offset_mhz', min: -2000, max: 3000 }),
});

test('values read with their units, offsets with a sign', () => {
  assert.equal(fmtSetting(350, 'W'), '350 W');
  assert.equal(fmtSetting(337.5, 'W'), '337.5 W');
  assert.equal(fmtSetting(150, 'MHz'), '+150 MHz');
  assert.equal(fmtSetting(-50, 'MHz'), '−50 MHz');
  assert.equal(fmtSetting(0, 'MHz'), '0 MHz');
  assert.equal(fmtSetting(-0.2, 'MHz'), '0 MHz', 'no minus zero');
  assert.equal(fmtSetting(10, '%'), '+10 %', 'AMD power counts from stock');
  assert.equal(fmtSetting(1500, 'MHz'), '+1,500 MHz');
  assert.equal(fmtSetting(null, 'W'), '–');
  assert.equal(fmtLive(2407, 'MHz'), '2,407 MHz');
  assert.equal(fmtLive(96.54, 'W'), '96.5 W');
  assert.equal(fmtLive(41, '°C'), '41 °C');
  assert.equal(fmtLive(undefined, 'rpm'), '–');
});

test('a draft becomes the changes the card doesn’t have, with raises marked', () => {
  const gpu = nvidia();
  assert.deepEqual(pendingChanges(gpu, {}), []);
  assert.deepEqual(pendingChanges(gpu, { power_limit: 575, core_offset: 0.2 }), [], 'what the card has already');
  const ch = pendingChanges(gpu, { power_limit: 600, core_offset: -100, mem_offset: 500 });
  assert.deepEqual(ch.map((c) => [c.key, c.field, c.to, c.raise]), [
    ['power_limit', 'power_limit_w', 600, true],
    ['core_offset', 'core_offset_mhz', -100, false],
    ['mem_offset', 'mem_offset_mhz', 500, true],
  ]);
  assert.deepEqual(raiseKinds(ch), ['power', 'clocks']);
  assert.deepEqual(changeBody(ch), { power_limit_w: 600, core_offset_mhz: -100, mem_offset_mhz: 500 });
  // Back towards stock is no raise, even when it goes up.
  gpu.core_offset.current = -200;
  assert.equal(pendingChanges(gpu, { core_offset: -100 })[0].raise, false);
  gpu.power_limit.current = 450;
  assert.equal(pendingChanges(gpu, { power_limit: 500 })[0].raise, false);
  assert.deepEqual(raiseKinds(pendingChanges(gpu, { power_limit: 500, core_offset: -100 })), []);
  // Values Candela may not change are never part of a change.
  gpu.mem_offset.writable = false;
  assert.deepEqual(pendingChanges(gpu, { mem_offset: 300 }), []);
});

test('why a control is greyed out', () => {
  const gpu = nvidia();
  assert.equal(blockedBy(gpu.core_offset, gpu, { experimental: false }), null);
  assert.equal(blockedBy(control({ writable: false, needs_admin: true }), gpu, {}), 'admin');
  assert.equal(blockedBy(control({ supported: false, writable: false }), gpu, {}), 'unsupported');
  assert.equal(blockedBy(control({ writable: false, needs_admin: true }), { experimental: true }, { experimental: false }), 'experimental', 'experimental drivers come first');
  assert.equal(blockedBy(control({ writable: false }), gpu, {}), 'other');
});

test('the service’s answer in words: set, rounded, refused, unchanged', () => {
  const answer = {
    results: [
      { setting: 'power_limit', field: 'power_limit_w', requested: 600, applied: 600, written: true, ok: true, error: null },
      { setting: 'core_offset', field: 'core_offset_mhz', requested: 100, applied: 90, written: true, ok: true, error: null },
      { setting: 'mem_offset', field: 'mem_offset_mhz', requested: 500, applied: 0, written: false, ok: false, error: 'Not supported by the driver' },
    ],
    skipped: ['Memory clock offset: this card doesn’t offer it'],
    gpu: nvidia(),
  };
  assert.deepEqual(resultLines(answer), [
    { kind: 'ok', text: 'Power limit set to 600 W' },
    { kind: 'warn', text: 'Core clock offset: the card took +90 MHz (asked for +100 MHz)' },
    { kind: 'bad', text: 'Memory clock offset: Not supported by the driver. It still has 0 MHz.' },
    { kind: 'warn', text: 'Memory clock offset: this card doesn’t offer it' },
  ]);
  assert.deepEqual(resultLines({ results: [{ setting: 'power_limit', field: 'power_limit_w', requested: 575, applied: 575, written: false, ok: true }] }),
    [{ kind: 'ok', text: 'Power limit: the card has 575 W already' }]);
  assert.deepEqual(resultLines({ results: [], factory: { ok: false, error: 'busy' } }), [{ kind: 'bad', text: 'AMD’s reset failed: busy' }]);
});

test('apply at start: saved values in words, and those admin mode keeps back', () => {
  const gpu = nvidia();
  gpu.power_limit.saved = 600;
  gpu.core_offset.saved = 100;
  assert.equal(savedText(gpu), '600 W, +100 MHz core');
  const data = { apply_at_start: true, admin: false, gpus: [gpu] };
  assert.deepEqual(startBlocked(data), []);
  gpu.core_offset.needs_admin = true;
  assert.deepEqual(startBlocked(data), ['Demo NVIDIA GPU']);
  assert.deepEqual(startBlocked({ ...data, admin: true }), []);
  assert.deepEqual(startBlocked({ ...data, apply_at_start: false }), []);
});

test('the other settings: absolute clocks, voltages, toggles, and no limit', () => {
  const limit = control({ field: 'core_clock_max_mhz', current: 3090, default: 3090, min: 600, max: 3090, unreported: true });
  assert.equal(fmtValue(3090, 'core_clock_max', limit), 'no limit');
  assert.equal(fmtValue(2400, 'core_clock_max', limit), '2,400 MHz', 'a limit is no offset: no sign');
  assert.equal(fmtValue(150, 'core_offset', control({})), '+150 MHz');
  assert.equal(fmtValue(1080, 'voltage', control({ unit: 'mV', min: 700, max: 1150 })), '1,080 mV');
  assert.equal(fmtValue(-30, 'voltage', control({ unit: 'mV', min: -200, max: 0 })), '−30 mV', 'RDNA 4 voltage is an offset');
  assert.equal(fmtValue(5, 'tdc_limit', control({ unit: '%' })), '+5 %');
  assert.equal(fmtValue(83, 'temp_target', control({ unit: '°C' })), '83 °C');
  assert.equal(fmtSetting(1, 'toggle'), 'On');
  assert.equal(fmtSetting(0, 'toggle'), 'Off');
  const gpu = { ...nvidia(), core_clock_max: limit, voltage: undefined };
  assert.deepEqual(settingsOf(gpu), ['power_limit', 'core_offset', 'core_clock_max', 'mem_offset']);
  assert.deepEqual(settingsOf({}), ['power_limit', 'core_offset', 'mem_offset']);
});

test('NVIDIA’s clock limit: "no limit" is its own value, the slider’s top, sent as null; a number is a limit', () => {
  // At +15 MHz the span is 255..2145: no limit set, shown at the top.
  const limit = control({ field: 'core_clock_max_mhz', current: 2145, default: 2130, min: 255, max: 2145, unreported: true, takes_no_limit: true, no_limit: true });
  const gpu = { ...nvidia(), core_clock_max: limit };
  assert.equal(nowOf(limit), null);
  assert.equal(fmtValue(null, 'core_clock_max', limit), 'no limit');
  assert.equal(fmtValue(2145, 'core_clock_max', limit), '2,145 MHz', 'a number is a limit, also at the top');
  assert.equal(fromSlider('core_clock_max', limit, 2145), null, 'the top position is no limit');
  assert.equal(fromSlider('core_clock_max', limit, 2130), 2130);
  assert.equal(fromSlider('core_offset', control({}), 1000), 1000, 'only where the setting takes no limit');
  assert.deepEqual(pendingChanges(gpu, { core_clock_max: null }), [], 'no limit already');
  const lock = pendingChanges(gpu, { core_clock_max: 2130 });
  assert.equal(lock.length, 1);
  assert.equal(lock[0].from, null);
  assert.equal(lock[0].raise, false);
  assert.deepEqual(changeBody(lock), { core_clock_max_mhz: 2130 });
  // A limit at the top: moving the slider to the top removes it.
  const atTop = { ...gpu, core_clock_max: { ...limit, no_limit: false, changed: true } };
  const off = pendingChanges(atTop, { core_clock_max: null });
  assert.deepEqual(changeBody(off), { core_clock_max_mhz: null });
  assert.deepEqual(trialBody(off, { trials: {} }), { core_clock_max_mhz: null, confirm_s: CONFIRM_S });
  assert.deepEqual(pendingChanges(atTop, { core_clock_max: 2145 }), []);
  // No limit where the setting doesn't take one is dropped.
  assert.deepEqual(pendingChanges(gpu, { core_offset: null }), []);
  // A preset's or a result's values: null stays no limit.
  assert.deepEqual(modeDraft(gpu, { values: { core_offset_mhz: 15, core_clock_max_mhz: null } }, settingsOf(gpu)), { core_offset: 15, core_clock_max: null });
  assert.deepEqual(modeDraft(nvidia(), { values: { core_clock_max_mhz: null } }, settingsOf(nvidia())), {});
  // Saved, stock back and answers.
  assert.equal(savedText({ core_clock_max: { ...limit, saved: null, saved_no_limit: true } }), 'no core limit');
  const back = stockBack({ stock_back: { g: { values: { core_offset_mhz: 15, core_clock_max_mhz: null } } } }, 'g');
  assert.deepEqual(back?.values, { core_offset_mhz: 15, core_clock_max_mhz: null });
  const lines = resultLines({ gpu, results: [{ setting: 'core_clock_max', field: 'core_clock_max_mhz', ok: true, written: true, requested: null, applied: null }] });
  assert.deepEqual(lines, [{ kind: 'ok', text: 'Core clock limit removed: no limit' }]);
});

test('what each change risks', () => {
  // Lowering a clock limit or a power limit is safe; undervolting is not.
  assert.equal(riskOf('core_clock_max', 3090, 2400, 3090), null);
  assert.equal(riskOf('power_limit', 575, 500, 575), null);
  assert.equal(riskOf('tdc_limit', 0, 5, 0), 'power');
  assert.equal(riskOf('core_clock_min', 500, 1500, 500), 'clocks');
  assert.equal(riskOf('voltage', 1150, 1080, 1150), 'voltage');
  assert.equal(riskOf('voltage', 1080, 1150, 1150), null, 'back to stock');
  assert.equal(riskOf('temp_target', 83, 87, null), 'cooling');
  assert.equal(riskOf('temp_target', 83, 75, null), null);
  assert.equal(riskOf('fan_min', 1000, 600, 1000), 'cooling');
  assert.equal(riskOf('zero_rpm', 1, 0, 1), null);
  const gpu = {
    ...nvidia(),
    voltage: control({ field: 'voltage_mv', unit: 'mV', current: 1150, default: 1150, min: 700, max: 1150, step: 5 }),
    temp_target: control({ field: 'temp_target_c', unit: '°C', current: 83, default: null, min: 65, max: 88 }),
    zero_rpm: control({ field: 'zero_rpm', unit: 'toggle', current: 1, default: 1, min: 0, max: 1 }),
  };
  const ch = pendingChanges(gpu, { voltage: 1100, temp_target: 85, zero_rpm: 0, power_limit: 600 });
  assert.deepEqual(ch.map((c) => [c.key, c.risk]), [['power_limit', 'power'], ['voltage', 'voltage'], ['temp_target', 'cooling'], ['zero_rpm', null]]);
  assert.deepEqual(raiseKinds(ch), ['power', 'voltage', 'cooling']);
  assert.deepEqual(changeBody(ch), { power_limit_w: 600, voltage_mv: 1100, temp_target_c: 85, zero_rpm: 0 });
  gpu.voltage.saved = 1100;
  gpu.zero_rpm.saved = 0;
  assert.equal(savedText(gpu), '1,100 mV, zero RPM off');
  assert.deepEqual(resultLines({ results: [{ setting: 'core_clock_max', field: 'core_clock_max_mhz', requested: 2400, applied: 2400, written: true, ok: true }] }),
    [{ kind: 'ok', text: 'Core clock limit set to 2,400 MHz' }]);
});

test('a change goes on trial only where the service offers trials', () => {
  const ch = pendingChanges(nvidia(), { core_offset: 100 });
  assert.deepEqual(trialBody(ch, { gpus: [], trials: {} }), { core_offset_mhz: 100, confirm_s: CONFIRM_S });
  // An older service has no trials and refuses the field.
  assert.deepEqual(trialBody(ch, { gpus: [] }), { core_offset_mhz: 100 });
  assert.deepEqual(trialBody(ch, null), { core_offset_mhz: 100 });
  assert.equal(secondsLeft({ seconds_left: 9.6 }), 9.6);
  assert.equal(secondsLeft({ seconds_left: -0.1 }), 0);
  assert.equal(secondsLeft(null), null);
  assert.equal(secondsLeft({ seconds_left: 'soon' }), null);
});

test('stock put back by the service is read with the values to apply again', () => {
  const data = { stock_back: {
    a: { heading: 'Stock clocks are back after a driver reset; apply again?', detail: 'NVIDIA Xid 13', restored: true, values: { core_offset_mhz: 150, core_clock_max_mhz: 1905, bad: 'x' } },
    b: { heading: 'Stock clocks couldn’t be put back after the card was lost', restored: false, error: 'Core clock offset: refused', values: {} },
    c: { restored: true },
    v: { cause: 'voltage_above', heading: 'Stock clocks are back: the voltage went above what this card uses at stock', detail: '1,093 mV at 2,480 MHz; at stock this card used at most 1,076 mV', restored: true, values: { voltage_mv: -40 } },
  } };
  assert.deepEqual(stockBack(data, 'a'), {
    heading: 'Stock clocks are back after a driver reset; apply again?', detail: 'NVIDIA Xid 13', cause: '', restored: true, error: '',
    values: { core_offset_mhz: 150, core_clock_max_mhz: 1905 }, preset: '', confirm: null,
  });
  assert.deepEqual(stockBack(data, 'b'), {
    heading: 'Stock clocks couldn’t be put back after the card was lost', detail: '', cause: '', restored: false, error: 'Core clock offset: refused', values: {},
    preset: '', confirm: null,
  });

  assert.equal(stockBack(data, 'c')?.heading, 'Stock clocks are back; apply again?');
  assert.equal(stockBack(data, 'v')?.cause, 'voltage_above');
  assert.equal(stockBack(data, 'v')?.detail, '1,093 mV at 2,480 MHz; at stock this card used at most 1,076 mV');
  assert.equal(stockBack(data, 'd'), null);
  // A service without the field.
  assert.equal(stockBack({ trials: {} }, 'a'), null);
});

test('a failed write-back is read with its tries and the next try', () => {
  const data = { revert_failed: { a: { error: 'Core clock offset: refused', tries: 2, retry_in_s: 29.5 }, b: { tries: 4, retry_in_s: null } } };
  assert.deepEqual(revertFailure(data, 'a'), { error: 'Core clock offset: refused', tries: 2, retryIn: 29.5 });
  assert.deepEqual(revertFailure(data, 'b'), { error: 'the driver didn’t take them', tries: 4, retryIn: null });
  assert.equal(revertFailure(data, 'c'), null);
  // A service without the field.
  assert.equal(revertFailure({ trials: {} }, 'a'), null);
});

test('values made with another driver: the preset and the confirmation the note offers', () => {
  const data = { stock_back: { g: {
    cause: 'driver_changed', heading: 'Preset OC was made with another driver or card (driver 560.94 → 566.03): apply them anyway?',
    restored: true, values: { core_offset_mhz: 100 }, preset: 'OC', confirm: { record_id: '20261218-100000-000', goal: 'efficient' },
  } } };
  const n = stockBack(data, 'g');
  assert.equal(n?.cause, 'driver_changed');
  assert.equal(n?.preset, 'OC');
  assert.deepEqual(n?.confirm, { record_id: '20261218-100000-000', goal: 'efficient' });
  // An older service, or a note without them.
  const old = stockBack({ stock_back: { g: { cause: 'driver_reset', values: {}, confirm: { goal: 1 } } } }, 'g');
  assert.equal(old?.preset, '');
  assert.equal(old?.confirm, null);
});

test('the start guard: why Apply at start went off, the counts, the start switch', () => {
  const g = startGuard({
    start_off: { reason: 'the PC went down within 60 s after Candela applied your GPU values at start', at_ms: 1, cards: ['g', 3] },
    start_unclean: { g: 1, h: 0 }, start_switch: 'the file C:\\x\\no-gpu-apply is there', start_switch_file: 'C:\\x\\no-gpu-apply',
    start_delay_s: 20, start_window_s: 60,
  });
  assert.deepEqual(g.off, { reason: 'the PC went down within 60 s after Candela applied your GPU values at start', cards: ['g'] });
  assert.equal(g.unclean, 1);
  assert.ok(g.switchOn.includes('no-gpu-apply'));
  assert.equal(g.switchFile, 'C:\\x\\no-gpu-apply');
  assert.equal(g.delayS, 20);
  assert.equal(g.windowS, 60);
  // An older service: nothing.
  assert.deepEqual(startGuard({}), { off: null, unclean: 0, switchOn: '', switchFile: '', delayS: null, windowS: null });
});

test('a card in the list is named by its model, the maker’s brand left out', () => {
  assert.equal(shortName('NVIDIA GeForce RTX 3090 #1'), 'RTX 3090 #1');
  assert.equal(shortName('AMD Radeon RX 7900 XTX'), 'RX 7900 XTX');
  assert.equal(shortName('ASUS ROG Astral GeForce RTX 5090'), 'ASUS ROG Astral GeForce RTX 5090', 'only the maker’s brand pair');
  assert.equal(shortName('NVIDIA RTX A6000'), 'NVIDIA RTX A6000');
  assert.equal(shortName('Demo NVIDIA GPU'), 'Demo NVIDIA GPU', 'a real card keeps “Demo”');
  assert.equal(shortName('Simulated NVIDIA GeForce RTX 3090', true), 'RTX 3090');
  assert.equal(shortName('Demo AMD GPU (overdrive)', true), 'AMD GPU (overdrive)');
  assert.equal(shortName('NVIDIA GeForce'), 'NVIDIA GeForce', 'nothing after the brand: the name');
  assert.equal(shortName(''), '');
});
