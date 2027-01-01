import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  bindingInput, bindingSummary, combineValues, curveAt, curveFromLinear, eventMatches, eventNameFor,
  fallbackValue, holdInput, inputForReading, inputForTyped, mapBinding, rearmText, roundedAt, setSmoothingSeconds, smoothingSeconds,
  sortCurve, thresholdProblem, thresholdSide, thresholdState, thresholdText,
} from '../js/lib/bindings.js';
import { mapBinding as fromLayers } from '../js/lib/layers.js';

const near = (a, b, msg) => assert.ok(Math.abs(a - b) < 1e-9, `${msg || ''} ${a} is not ${b}`);

test('a curve joins its points with straight lines and stays flat beyond them', () => {
  const pts = [[30, 0], [60, 0.2], [80, 1]];
  assert.equal(curveAt(pts, 10), 0);
  assert.equal(curveAt(pts, 30), 0);
  near(curveAt(pts, 45), 0.1);
  near(curveAt(pts, 70), 0.6);
  assert.equal(curveAt(pts, 80), 1);
  assert.equal(curveAt(pts, 200), 1);
  // Two points at one input make a step: the later one applies from there on.
  const step = [[0, 0], [50, 0], [50, 1], [100, 1]];
  assert.equal(curveAt(step, 49.9), 0);
  assert.equal(curveAt(step, 50), 1);
  assert.equal(curveAt(step, 75), 1);
});

test('a binding maps through its curve, or linearly as before', () => {
  assert.equal(mapBinding({ input: [0, 100], output: [0, 1] }, 50), 0.5);
  assert.equal(mapBinding({ input: [0, 100], output: [0, 1] }, 150), 1);
  assert.equal(mapBinding({ input: [90, 30], output: [0, 1] }, 30), 1, 'a reversed range');
  near(mapBinding({ input: [0, 100], output: [0, 1], curve: [[30, 0], [60, 0.2], [80, 1]] }, 70), 0.6, 'the curve wins');
  assert.equal(mapBinding({ input: [0, 100], output: [0, 1], curve: [] }, 50), 0.5, 'an empty curve is none');
  assert.equal(fromLayers, mapBinding, 'lib/layers.js gives the same function');
});

test('two signals combine as the service combines them', () => {
  assert.equal(combineValues('max', 3, 5), 5);
  assert.equal(combineValues('min', 3, 5), 3);
  assert.equal(combineValues('avg', 3, 5), 4);
  assert.equal(combineValues('sum', 3, 5), 8);
  assert.equal(combineValues('diff', 3, 5), -2);
  const values = { 'cpu.temp': 60, 'gpu.temp': 70 };
  const b = (op, w = 'gpu.temp') => ({ signal: 'cpu.temp', combine: { op, with: w } });
  assert.equal(bindingInput({ signal: 'cpu.temp' }, values), 60);
  assert.equal(bindingInput(b('max'), values), 70);
  assert.equal(bindingInput(b('diff'), values), -10);
  // One of the two missing: the lower, the higher and the average take the other; a sum and a difference need both.
  for (const op of ['min', 'max', 'avg']) assert.equal(bindingInput(b(op, 'gone'), values), 60, op);
  assert.equal(bindingInput({ signal: 'gone', combine: { op: 'max', with: 'gpu.temp' } }, values), 70);
  for (const op of ['sum', 'diff']) assert.equal(bindingInput(b(op, 'gone'), values), null, op);
  assert.equal(bindingInput(b('max', ''), values), 60, 'no second signal yet: the first alone');
  assert.equal(bindingInput({ signal: 'gone' }, values), null);
  assert.equal(bindingInput({ signal: 'cpu.temp' }, { 'cpu.temp': NaN }), null);
});

test('a deadband holds the input until it moves by the band', () => {
  let held = null;
  held = holdInput(held, 50, 2);
  assert.equal(held, 50);
  held = holdInput(held, 51.5, 2);
  assert.equal(held, 50, 'within the band');
  held = holdInput(held, 52, 2);
  assert.equal(held, 52, 'moved by the band');
  held = holdInput(held, null, 2);
  assert.equal(held, null, 'nothing held while the signal is missing');
  assert.equal(holdInput(10, 10.5, 0), 10.5, 'no band');
});

test('the fallback is the bottom of the mapping unless given', () => {
  assert.equal(fallbackValue({ output: [0.2, 1] }), 0.2);
  assert.equal(fallbackValue({ output: [0.2, 1], curve: [[0, 0.7], [1, 0]] }), 0.7);
  assert.equal(fallbackValue({ output: [0.2, 1], fallback: 0.5 }), 0.5);
  assert.equal(fallbackValue({ output: [0.2, 1], fallback: null }), 0.2);
});

test('smoothing edits the field a binding uses, and smooth_ms wins', () => {
  assert.equal(smoothingSeconds({ smoothing: 0.5 }), 0.5);
  assert.equal(smoothingSeconds({ smoothing: 0.5, smooth_ms: 250 }), 0.25);
  assert.equal(smoothingSeconds({ smoothing: 0.5, smooth_ms: 0 }), 0, 'smooth_ms 0 turns smoothing off');
  const old = { signal: 'cpu.temp', input: [0, 1], output: [0, 1], smoothing: 0.5 };
  setSmoothingSeconds(old, 2);
  assert.deepEqual(old, { signal: 'cpu.temp', input: [0, 1], output: [0, 1], smoothing: 2 }, 'an old binding keeps its form');
  const neu = { signal: 'cpu.temp', smoothing: 0, smooth_ms: 500 };
  setSmoothingSeconds(neu, 1.5);
  assert.deepEqual(neu, { signal: 'cpu.temp', smoothing: 0, smooth_ms: 1500 });
  setSmoothingSeconds(neu, 9999);
  assert.equal(neu.smooth_ms, 600000, 'at most ten minutes');
});

test('a curve made from a straight line gives what the line gave', () => {
  const b = { input: [30, 90], output: [0, 1] };
  const pts = curveFromLinear(b);
  assert.deepEqual(pts, [[30, 0], [60, 0.5], [90, 1]]);
  for (const v of [0, 30, 45, 60, 77, 90, 120]) near(curveAt(pts, v), mapBinding(b, v), `at ${v}`);
  const reversed = curveFromLinear({ input: [90, 30], output: [0, 1] });
  assert.deepEqual(reversed, [[30, 1], [60, 0.5], [90, 0]], 'sorted by input');
  assert.equal(curveFromLinear({ input: [5, 5], output: [0, 1] }).length, 2);
  assert.deepEqual(sortCurve([[5, 1], [1, 0], [5, 0]]), [[1, 0], [5, 1], [5, 0]], 'equal inputs keep their order');
});

test('a binding reads as a few words', () => {
  assert.equal(bindingSummary({ signal: '' }), 'Choose a signal');
  assert.equal(bindingSummary({ signal: 'gpu.temp', input: [30, 90], output: [0, 1], smoothing: 0.5 }), 'gpu.temp 30–90 → 0–1, smoothing 0.5 s');
  assert.equal(bindingSummary({ signal: 'gpu.temp', input: [30, 90], output: [0, 1], smoothing: 0.5, smooth_ms: 0 }), 'gpu.temp 30–90 → 0–1');
  assert.equal(bindingSummary({ signal: 'cpu.temp', combine: { op: 'max', with: 'gpu.temp' }, curve: [[0, 0], [1, 1]], smoothing: 0 }), 'higher of cpu.temp and gpu.temp, on a curve');
  assert.equal(bindingSummary({ signal: 'a', combine: { op: 'diff', with: 'b' }, input: [0, 1], output: [0, 1] }), 'a minus b 0–1 → 0–1');
});

test('a threshold rule reads as what it watches for', () => {
  assert.equal(thresholdSide({ above: 80 }), 'above');
  assert.equal(thresholdSide({ below: 20, above: null }), 'below');
  assert.equal(thresholdSide({ above: 95, below: 20 }), 'both');
  assert.equal(thresholdSide({}), null);
  assert.equal(thresholdText({ above: 80 }, '°C'), 'rises above 80 °C');
  assert.equal(thresholdText({ below: 20 }, '%'), 'falls below 20 %');
  assert.equal(thresholdText({ above: 95, below: 20 }, '%'), 'leaves 20–95 %');
  assert.equal(thresholdText({ above: 20, below: 95 }, '%'), 'enters 20–95 %');
  assert.equal(thresholdText({ above: 80, below: 80 }), 'crosses 80');
  assert.equal(rearmText({ above: 80, hysteresis: 3 }, '°C'), 'drops below 77 °C');
  assert.equal(rearmText({ above: 95, below: 20, hysteresis: 2 }), 'drops below 93 or rises above 22');
});

test('a rule’s state from the service, in words', () => {
  const rule = { signal: 'gpu.temp', above: 80, hysteresis: 3, event: 'gpu_hot' };
  assert.deepEqual(thresholdState(rule, { value: 70, above: 'armed', below: null }, '°C'), { text: 'Ready', kind: 'ok' });
  assert.deepEqual(thresholdState(rule, { value: 83, above: 'tripped', below: null }, '°C'), { text: 'Waits to drop below 77 °C', kind: 'warn' });
  assert.deepEqual(thresholdState(rule, { value: null, above: null, below: null }), { text: 'No value right now', kind: '' });
  assert.deepEqual(thresholdState({ ...rule, enabled: false }, { value: 70 }), { text: 'Off', kind: '' });
  assert.equal(thresholdState({ ...rule, below: 20 }, { value: 10, above: 'armed', below: 'tripped' }).text, 'Waits to rise above 23');
});

test('a rule the service would refuse says why first', () => {
  const ok = { signal: 'gpu.temp', above: 80, hysteresis: 3, event: 'gpu_hot' };
  assert.equal(thresholdProblem(ok), '');
  assert.match(thresholdProblem({ ...ok, signal: ' ' }), /signal/);
  assert.match(thresholdProblem({ ...ok, above: undefined }), /value it fires at/);
  assert.match(thresholdProblem({ ...ok, hysteresis: -1 }), /negative/);
  assert.match(thresholdProblem({ ...ok, event: '' }), /event a name/);
  assert.match(thresholdProblem({ ...ok, event: 'x'.repeat(129) }), /event a name/);
  assert.equal(thresholdProblem({ ...ok, event: 'é'.repeat(128) }), '', '128 characters, more bytes');
});

test('reactions match events as the service does', () => {
  assert.ok(eventMatches('*', 'gpu_hot'));
  assert.ok(eventMatches('gpu_hot', 'gpu_hot'));
  assert.ok(eventMatches('wt.*', 'wt.kill'));
  assert.ok(!eventMatches('wt.*', 'wtf'));
  assert.ok(!eventMatches('gpu*', 'gpu_hot'), 'a prefix needs its dot');
  assert.ok(!eventMatches('', 'gpu_hot'));
});

test('new rules get a free event name and round values', () => {
  assert.equal(eventNameFor('cpu.temp', []), 'cpu_temp_high');
  assert.equal(eventNameFor('cpu.temp', ['cpu_temp_high']), 'cpu_temp_high_2');
  assert.equal(eventNameFor('sensor:system/cpu/0/load', []), 'system_cpu_0_load_high');
  assert.equal(roundedAt([30, 95], 0.8), 82);
  assert.equal(roundedAt([0, 1], 0.8), 0.8);
  assert.equal(roundedAt([0, 65], 0.05), 3, 'a margin for a range of 65 °C');
});

test('another reading brings its usual range, unless somebody chose one that still fits', () => {
  const cpu = { unit: '°C', range: [30, 90] }, coolant = { unit: '°C', range: [20, 50] }, speed = { unit: 'km/h', range: [0, 400] };
  assert.deepEqual(inputForReading([0, 1], null, cpu), [30, 90], 'a new binding');
  assert.deepEqual(inputForReading([30, 90], cpu, speed), [0, 400], 'the old reading’s usual range');
  assert.deepEqual(inputForReading([30, 90], cpu, coolant), [20, 50]);
  assert.deepEqual(inputForReading([40, 70], cpu, coolant), [40, 70], 'chosen, and the unit is the same');
  assert.deepEqual(inputForReading([40, 70], cpu, speed), [0, 400], 'chosen in °C says nothing about km/h');
  assert.deepEqual(inputForReading([40, 70], null, speed), [40, 70], 'nothing known about the old one');
  assert.deepEqual(inputForReading([30, 90], cpu, { unit: '' }), [30, 90], 'no usual range known');
});

test('a reading typed in full brings its range as a picked one does', () => {
  const cpu = { unit: '°C', range: [30, 90] }, revs = { unit: '', range: [0, 1] };
  assert.deepEqual(inputForTyped([30, 90], 'cpu.temp', 'race.revs', cpu, revs), [0, 1], 'the tutorial’s rev light');
  assert.deepEqual(inputForTyped([40, 70], 'cpu.temp', 'cpu.temp', cpu, cpu), [40, 70], 'the same reading again');
  assert.deepEqual(inputForTyped([30, 90], 'cpu.temp', 'race.rev', cpu, null), [30, 90], 'a name Candela doesn’t know');
});
