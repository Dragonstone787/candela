// The Cooling page's sums (js/lib/fans.js): what a mode chosen on a channel's
// row sends, the cooling profile the channels show, the counts under it, the
// temperatures it shows, the names of a shared curve's followers, and what a
// channel does when Candela stops.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  coolingProfile, slowestFirst, dutyAt, exitOf, followedCurves, followerNames, keySensors, leadingCurve, measuredOf, modeCounts, modePatch, newSkip, presetsOf, roundRpm, rpmAt,
} from '../js/lib/fans.js';

const PRESETS = ['quiet', 'balanced', 'performance', 'full_speed'].flatMap((id) => ['fan', 'pump'].map((kind) => ({
  id, kind, name: id === 'full_speed' ? 'Full speed' : id[0].toUpperCase() + id.slice(1), points: [[30, kind === 'pump' ? 50 : 20], [80, 100]],
})));

test('a mode chosen on a row sends what it needs and the channel lacks', () => {
  const fans = presetsOf(PRESETS, 'fan');
  assert.deepEqual(modePatch({}, 'unmanaged', { presets: fans, sensor: 'cpu.temp' }), { mode: 'unmanaged' });
  assert.deepEqual(modePatch({}, 'preset', { presets: fans, sensor: 'cpu.temp' }), { mode: 'preset', preset: 'balanced', sensor: 'cpu.temp' });
  assert.deepEqual(modePatch({ preset: 'quiet', sensor: 'gpu.temp' }, 'preset', { presets: fans, sensor: 'cpu.temp' }), { mode: 'preset' }, 'its own preset and sensor stay');
  assert.deepEqual(modePatch({ preset: 'gone' }, 'preset', { presets: fans, sensor: null }).preset, 'balanced', 'a preset the service no longer has is replaced');
  assert.deepEqual(modePatch({}, 'fixed', { presets: fans, sensor: null, duty: 5, floor: 20 }), { mode: 'fixed', duty: 20 }, 'never below the lowest speed');
  assert.deepEqual(modePatch({}, 'fixed', { presets: fans, sensor: null }), { mode: 'fixed', duty: 60 });
  assert.deepEqual(modePatch({ duty: 40 }, 'fixed', { presets: fans, sensor: null, duty: 70 }), { mode: 'fixed' }, 'its saved speed stays');
  const curve = modePatch({ preset: 'quiet' }, 'curve', { presets: fans, sensor: 'cpu.temp' });
  assert.deepEqual(curve, { mode: 'curve', sensor: 'cpu.temp', points: [[30, 20], [80, 100]], smooth: true });
  assert.notEqual(curve.points, fans[0].points, 'a copy of the preset’s points');
  assert.deepEqual(modePatch({ sensor: 'x', points: [[1, 2], [3, 4]], smooth: false }, 'curve', { presets: fans, sensor: 'y' }), { mode: 'curve' });
  assert.deepEqual(modePatch({}, 'curve', { presets: [], sensor: null }).points, [[30, 30], [60, 55], [80, 100]], 'without presets, a curve of its own');
});

test('the cooling profile: a name when every channel runs that preset, else Custom', () => {
  const on = (/** @type {string} */ preset, kind = 'fan') => ({ kind, config: { mode: 'preset', preset } });
  assert.deepEqual(coolingProfile([on('quiet'), on('quiet', 'pump')], PRESETS).value, 'quiet', 'a pump runs its own preset of the name');
  assert.deepEqual(coolingProfile([on('quiet'), on('balanced')], PRESETS).value, 'custom');
  assert.deepEqual(coolingProfile([on('quiet'), { kind: 'fan', config: { mode: 'unmanaged' } }], PRESETS).value, 'custom');
  assert.deepEqual(coolingProfile([on('full_speed')], PRESETS).value, 'custom', 'a preset that isn’t a profile');
  assert.deepEqual(coolingProfile([], PRESETS).value, 'custom');
  assert.deepEqual(coolingProfile([on('quiet')], PRESETS).offered.map((p) => p.id), ['quiet', 'balanced', 'performance']);
  assert.deepEqual(coolingProfile([on('quiet')], []).offered, []);
});

test('the modes counted, an unknown one as left alone', () => {
  assert.deepEqual(modeCounts(['curve', 'curve', 'preset', undefined, 'later', 'hardware', 'fixed']), { preset: 1, curve: 2, fixed: 1, hardware: 1, unmanaged: 2 });
});

test('the temperatures cooling answers to, found among the sensors', () => {
  const sensors = [
    { id: 'gpu.load', name: 'GPU load', unit: '%' },
    { id: 'sensor:nvml/x/temp', name: 'RTX 3090 · GPU core', unit: '°C' },
    { id: 'gpu.temp', name: 'GPU', unit: '°C' },
    { id: 'aio.coolant_temp', name: 'AIO coolant', unit: '°C' },
    { id: 'cpu.temp', name: 'CPU package', unit: '°C' },
  ];
  const k = keySensors(sensors);
  assert.equal(k.cpu?.id, 'cpu.temp');
  assert.equal(k.gpu?.id, 'gpu.temp');
  assert.equal(k.coolant?.id, 'aio.coolant_temp');
  assert.deepEqual(keySensors([{ id: 'cpu.load', name: 'CPU load', unit: '%' }]), { cpu: null, gpu: null, coolant: null });
});

test('a shared curve’s followers by name, with the device where two have the same', () => {
  const channels = [
    { device: 'hub', channel: 'port1', name: 'Port 1' },
    { device: 'aio', channel: 'fans', name: 'Fans' },
    { device: 'wireless', channel: 'fans', name: 'Fans' },
  ];
  const names = { hub: 'UNI HUB SL-INF', aio: 'Galahad II LCD', wireless: 'SL-INF Wireless', gone: 'Old hub' };
  const out = followerNames([{ device: 'hub', channel: 'port1' }, { device: 'aio', channel: 'fans' }, { device: 'gone', channel: 'port4' }], channels, (d) => names[/** @type {keyof typeof names} */ (d)] || d);
  assert.deepEqual(out.map((f) => [f.name, f.here]), [['Port 1', true], ['Fans (Galahad II LCD)', true], ['Old hub, port4', false]]);
});

test('the curves a channel follows: the first, then the others, each once', () => {
  assert.deepEqual(followedCurves({ mode: 'fixed', curve: 'c1' }), []);
  assert.deepEqual(followedCurves({ mode: 'curve', curve: null }), [null], 'its own');
  assert.deepEqual(followedCurves({ mode: 'curve', curve: 'c1', curves: ['c2', 'c1', 'c2', 'c3'] }), ['c1', 'c2', 'c3']);
  assert.deepEqual(followedCurves({ mode: 'curve', curve: null, curves: ['c2'] }), [null, 'c2']);
});

test('the curve that leads: the one that asks for most, of two alike the one with a reading', () => {
  assert.equal(leadingCurve(undefined), 0);
  assert.equal(leadingCurve([{ duty: 40 }, { duty: 62 }, { duty: 50 }]), 1);
  assert.equal(leadingCurve([{ duty: 50, lost: true }, { duty: 50, lost: false }]), 1);
  assert.equal(leadingCurve([{ duty: 50, lost: false }, { duty: 50, lost: false }]), 0);
});

/** A fan that stops below 24 % and starts at 30 %, and a pump measured from its floor. */
const FAN = { at: 1, fits: true, stops_below: 24, starts_at: 30, points: [[24, 500], [30, 640], [50, 1060], [100, 2100]] };
const PUMP = { at: 1, fits: true, stops_below: null, starts_at: null, points: [[50, 2200], [70, 2200], [100, 3600]] };

test('a duty in rpm and back, through the measured speeds', () => {
  assert.equal(rpmAt(FAN, 24), 500);
  assert.equal(rpmAt(FAN, 23.9), 0, 'it stands');
  assert.equal(rpmAt(FAN, 40), 850);
  assert.equal(rpmAt(FAN, 100), 2100);
  assert.equal(rpmAt(PUMP, 40), 2200, 'one that never stops: its slowest');
  for (const duty of [24, 27, 40, 62.5, 100]) assert.equal(dutyAt(FAN, rpmAt(FAN, duty)), duty);
  assert.equal(dutyAt(FAN, 0), 0);
  assert.equal(dutyAt(FAN, 200), 0, 'nearer to standing than to its slowest speed');
  assert.equal(dutyAt(FAN, 300), 24);
  assert.equal(dutyAt(FAN, 9999), 100);
  assert.equal(dutyAt(PUMP, 0), 50, 'a pump’s floor');
  assert.equal(dutyAt(PUMP, 2200), 50, 'the lowest duty of several with the same speed');
  assert.equal(dutyAt(PUMP, 2900), 85);
  assert.equal(roundRpm(1234.5), 1230);
});

test('a measurement counts for the controller and the fans it was made with', () => {
  assert.equal(measuredOf({ measured: FAN }), FAN);
  assert.equal(measuredOf({ measured: { ...FAN, fits: false } }), null);
  assert.equal(measuredOf({ measured: { ...FAN, points: [[50, 900]] } }), null);
  assert.equal(measuredOf({ measured: null }), null);
  assert.equal(measuredOf({}), null, 'an older service');
});

test('a new range of speeds to skip: around the speed now, else beside the others', () => {
  assert.deepEqual(newSkip([], 47), [44, 50]);
  assert.deepEqual(newSkip([], null), [47, 53]);
  assert.deepEqual(newSkip([], 100), [94, 100]);
  assert.deepEqual(newSkip([], 0), [0, 6]);
  assert.deepEqual(newSkip([[40, 50]], 45), [51, 57]);
  assert.deepEqual(newSkip([[4, 100]], 45), null, 'no room');
  assert.deepEqual(newSkip([[1, 2], [4, 5], [7, 8], [10, 11]], 60), null, 'four at most');
});

test('when Candela stops: as saved, else by the kind; at full speed and nothing to choose where the driver leaves it so', () => {
  const fan = { kind: 'fan', limits: { can_hand_back: true } };
  const pump = { kind: 'pump', limits: { can_hand_back: true } };
  assert.deepEqual(exitOf(fan, {}), { on: 'hardware', duty: 100, fixed: false }, 'a fan is handed back');
  assert.deepEqual(exitOf(pump, {}), { on: 'duty', duty: 100, fixed: false }, 'a pump is set to 100 %');
  assert.deepEqual(exitOf(fan, { on_exit: 'keep', exit_duty: 40 }), { on: 'keep', duty: 40, fixed: false });
  assert.deepEqual(exitOf(fan, { on_exit: 'duty', exit_duty: 55 }), { on: 'duty', duty: 55, fixed: false });
  assert.deepEqual(exitOf({ kind: 'fan', limits: { can_hand_back: false } }, { on_exit: 'hardware' }), { on: 'duty', duty: 100, fixed: false }, 'nothing would take it back');
  // A made-up cooler's pump that its driver always leaves at full speed: what is saved doesn't count.
  const left = { kind: 'pump', limits: { can_hand_back: true, left_at_full: true } };
  assert.deepEqual(exitOf(left, {}), { on: 'duty', duty: 100, fixed: true });
  assert.deepEqual(exitOf(left, { on_exit: 'keep', exit_duty: 60 }), { on: 'duty', duty: 100, fixed: true });
  assert.deepEqual(exitOf({ ...left, kind: 'fan' }, { on_exit: 'hardware' }), { on: 'duty', duty: 100, fixed: true });
  assert.equal(exitOf({ kind: 'pump', limits: { left_at_full: false } }, { on_exit: 'keep' }).fixed, false, 'only true marks it');
});

test('pumps: the slowest against its own usual speed first, one that stands before all, one that reads nothing last', () => {
  const measured = (/** @type {number} */ at50) => ({ fits: true, points: [[20, at50 / 2], [50, at50], [100, at50 * 2]], stops_below: null, starts_at: null });
  const pumps = [
    { id: 'big', rpm: 2400, duty: 50, measured: measured(2500) }, // 96 % of its usual
    { id: 'small', rpm: 1500, duty: 50, measured: measured(2000) }, // 75 %: slower, though the big one is far faster
    { id: 'none', rpm: null, duty: 50, measured: null },
    { id: 'unmeasured', rpm: 1200, duty: 50, measured: null },
  ];
  const order = (/** @type {typeof pumps} */ list) => slowestFirst(list, (c) => c.rpm, (c) => c.duty).map((c) => c.id);
  assert.deepEqual(order(pumps), ['small', 'big', 'unmeasured', 'none']);
  assert.deepEqual(order([...pumps, { id: 'stopped', rpm: 0, duty: 50, measured: null }])[0], 'stopped');
});
