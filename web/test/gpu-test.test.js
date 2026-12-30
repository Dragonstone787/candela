// The GPU stability test's page in words (lib/gpu-test.js), with what `candela --demo` answered
// (test/fixtures/gpu-test-demo.json).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { chartOf } from '../js/lib/clock-chart.js';
import {
  cardHref, chosenCard, crashPoints, leftText, liveLine, matchedText, progressOf, readingLine, runWhat, secondsOf,
  stateText, stateTone, stepItems, traceOf,
} from '../js/lib/gpu-test.js';
import { mhzText, mvText, secondsText } from '../js/lib/gpu-words.js';

const DEMO = JSON.parse(readFileSync(new URL('./fixtures/gpu-test-demo.json', import.meta.url), 'utf8'));
test('the demo’s failed run on the chart: under load only, the wrong result in its place', () => {
  const c = chartOf({ cells: DEMO.run_failed.coverage });
  assert.equal(c.mode, 'volt');
  assert.ok(c.groups[0].marks.every((m) => m.mhz > 1800), 'idle isn’t part of it');
  assert.deepEqual(c.wrong, [{ mv: 906.25, mhz: 1912.5, errors: 1 }]);
});

test('a crash: the card’s last seconds as the chart takes them, where it crashed with them', () => {
  const crash = DEMO.crashes.crashes[0];
  const points = crashPoints(crash.readings);
  assert.equal(points.length, 12);
  assert.ok(points.every((p) => !('load_pct' in p)), 'without its load every second counts');
  const c = chartOf({ points, mark: { clock_mhz: crash.last.clock_mhz, volt_mv: crash.last.voltage_mv } });
  assert.deepEqual(c.mark, { mv: 875, mhz: 1783 });
  assert.equal(Math.round(c.groups[0].seconds), 12);
  assert.deepEqual(crashPoints([{ at_ms: 0, clock_mhz: 1800 }, { at_ms: 500, clock_mhz: null }]), [{ at: 0, clock_mhz: 1800, volt_mv: null, temp_c: null }]);
  assert.deepEqual(crashPoints(/** @type {any} */ (null)), []);
});

test('seconds, clocks and voltages in words', () => {
  assert.deepEqual([0.4, 12, 60, 286, 1650, 3600, 3720].map(secondsText), ['0.4 s', '12 s', '1 min', '4 min 46 s', '27 min 30 s', '1 h', '1 h 2 min']);
  assert.deepEqual([mhzText(1905.4), mvText(887.5), mvText(1045)], ['1,905 MHz', '887.5 mV', '1,045 mV']);
});

test('the steps for <cd-steps>: passed done, failed with why, the running one now, a stopped one says so', () => {
  const items = stepItems([
    { kind: 'warm_up', name: 'Warm-up', seconds: 20, state: 'pass' },
    { kind: 'frames_60', name: 'Game at 60 fps', seconds: 30, state: 'fail', reason: '1 wrong result' },
    { kind: 'heavy', seconds: 30, state: 'running' },
    { kind: 'memory', seconds: 20, state: 'no_verdict', reason: 'stopped' },
    { kind: 'ramp', seconds: 90, state: 'waiting' },
  ], { heavy: 'Heavy load', memory: 'Memory traffic' });
  assert.deepEqual(items.map((s) => [s.label, s.state, s.detail]), [
    ['Warm-up', 'done', '20 s'],
    ['Game at 60 fps', 'failed', 'Failed: 1 wrong result'],
    ['Heavy load', 'now', '30 s'],
    ['Memory traffic', 'next', 'No verdict: stopped'],
    ['ramp', 'next', '1 min 30 s'],
  ]);
  assert.deepEqual(['pass', 'fail', 'no_verdict', 'running'].map((s) => [stateText(s), stateTone(s)]),
    [['Passed', 'ok'], ['Failed', 'bad'], ['No verdict', 'warn'], ['Running', '']]);
  assert.equal(matchedText('pci_address'), 'by its PCI address');
});

test('a live run in words: where it is, how far, how long is left', () => {
  const live = DEMO.running.live;
  assert.equal(liveLine(live), 'Step 1 of 10: Warm-up, 12 s of 20 s');
  assert.ok(Math.abs(progressOf(live) - 11.93 / 286) < 0.001);
  assert.equal(leftText(live), 'About 4 min 35 s left');
  assert.equal(liveLine(DEMO.failed.live), 'Cooling down after: Game at 60 fps failed: 1 wrong result');
  assert.equal(liveLine({ ...DEMO.failed.live, state: 'done' }), 'Game at 60 fps failed: 1 wrong result');
  assert.equal(progressOf({ ...DEMO.failed.live, state: 'done' }), 1);
  assert.equal(leftText({ state: 'done' }), '');
});

test('the trace as times and values: the run’s seconds from its start, the test’s work every 100 ms', () => {
  const live = { run_elapsed_s: 10, trace: [{ t: 0, clock_mhz: 210, load_pct: 0 }, { t: 0.5, clock_mhz: null, load_pct: 100 }], busy: [0, 100, 100], busy_t: 9.7 };
  const tr = traceOf(live, 100_000);
  assert.deepEqual(tr.t, [90_000, 90_500]);
  assert.deepEqual(tr.clock, [210, NaN]);
  assert.deepEqual(tr.busyT, [99_700, 99_800, 99_900]);
  assert.deepEqual(tr.busy, [0, 100, 100]);
});

test('the card on show: the address’s, else the first that can be tested', () => {
  const cards = DEMO.status.cards;
  assert.equal(chosenCard(['demo:gpu1'], cards)?.id, 'demo:gpu1');
  assert.equal(chosenCard([], cards)?.id, 'demo:gpu0');
  assert.equal(chosenCard(['nvml:GPU-gone'], [{ id: 'x', testable: false }, { id: 'y', testable: true }])?.id, 'y');
  assert.equal(chosenCard([], []), null);
  assert.equal(cardHref('nvml:GPU-1'), '#/gpu-test/nvml%3AGPU-1');
});

test('what a run did, its readings, and the seconds a step takes', () => {
  const names = Object.fromEntries(DEMO.status.steps.map((s) => [s.kind, s.name]));
  assert.equal(runWhat(DEMO.runs.runs[0], DEMO.status.presets, names), 'Quick');
  assert.equal(runWhat({ preset: null, step: 'frames_144' }, DEMO.status.presets, names), 'Game at 144 fps');
  assert.equal(readingLine(DEMO.status.cards[0].reading), '2,407 MHz · 890 mV · 41 °C · 97 W · 3 % load');
  const step = { min_seconds: 5, max_seconds: 900 };
  assert.deepEqual(['45', '2', '1200', '30.6', '', 'abc'].map((t) => secondsOf(t, step)), [45, 5, 900, 31, null, null]);
});
