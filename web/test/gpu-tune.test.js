// The automatic tuning in words (lib/gpu-tune.js) and a search's runs on the
// stability test's page (lib/gpu-test.js), with what `candela --demo` answered
// (test/fixtures/gpu-tune-demo.json).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  aboutMinutes, applyMode, goalTimeText, busyElsewhere, canApply, failedRows, gameMinutesOf, latestOf, liveOn, madeLine, resultFigures, resultLine, stageText,
  passedText, resultNotes, savedLeft, unconfirmedWhy,
  triedRows, tuneStateText, tuneStateTone, voltageLine, voltageNote, heatNote, whyFailed,
} from '../js/lib/gpu-tune.js';
import { runWhat, stepItems } from '../js/lib/gpu-test.js';

const DEMO = JSON.parse(readFileSync(new URL('./fixtures/gpu-tune-demo.json', import.meta.url), 'utf8'));
const card = DEMO.found.cards[0];

test('a goal’s latest result: its values and gain in a line, Apply only for values that held', () => {
  const rec = latestOf(card, 'efficient');
  assert.equal(rec.state, 'found');
  assert.equal(resultLine(rec), 'core clock offset +90 MHz, core clock limit 1950 MHz · Full load: the same speed, 21 W less; a game at 60 fps: 21 W less.');
  assert.equal(canApply(rec), true);
  assert.equal(latestOf(card, 'faster'), null);
  // Nothing better: the gain says so; a failed or stopped search has no values to apply.
  assert.equal(resultLine({ state: 'nothing', gain: { text: '"Efficient" gains nothing measurable on this card.' } }), '"Efficient" gains nothing measurable on this card.');
  assert.equal(resultLine({ state: 'failed', reason: 'the card isn’t stable at stock' }), 'the card isn’t stable at stock');
  assert.equal(canApply({ state: 'failed', apply: { core_offset_mhz: 90 } }), false);
  assert.equal(canApply({ state: 'unconfirmed', apply: { core_offset_mhz: 90 } }), true);
  assert.equal(canApply({ state: 'found', apply: {} }), false);
  assert.deepEqual([tuneStateText('found'), tuneStateTone('found'), tuneStateTone('failed'), tuneStateTone('unconfirmed')], ['Found', 'ok', 'bad', 'warn']);
});

test('a result as figures for the goal’s card: the values that aren’t zero and the gain, with real minus signs; the line itself when there are none', () => {
  assert.equal(resultFigures(latestOf(card, 'efficient')), 'core +90 MHz · limit 1950 MHz · −21 W');
  assert.equal(resultFigures({ state: 'unconfirmed', apply: { core_offset_mhz: 120, mem_offset_mhz: 500, core_clock_max_mhz: null }, gain: { speed_pct: 4.4, memory_pct: 0, power_w: 12.2 } }),
    'core +120 MHz · memory +500 MHz · speed +4 % · +12 W');
  // At the power limit both draw the same: the watts are the game's.
  assert.equal(resultFigures({ state: 'found', apply: { core_offset_mhz: 300, core_clock_max_mhz: 2895 }, gain: { at_limit: true, speed_pct: 5.1, power_w: -1.6, light_power_w: -65, game_power_w: -71.2 } }),
    'core +300 MHz · limit 2895 MHz · speed +5 % · −71 W at 60 fps');
  assert.equal(resultFigures({ state: 'found', apply: { core_offset_mhz: -45 }, gain: { speed_pct: -0.2 } }), 'core −45 MHz');
  assert.equal(resultFigures({ state: 'found', apply: {}, result: 'stock', gain: { text: 'Nothing measurable.' } }), 'stock · Nothing measurable.');
  assert.equal(resultFigures({ state: 'nothing', gain: { text: '"Efficient" gains nothing measurable on this card.' } }), '"Efficient" gains nothing measurable on this card.');
  assert.equal(resultFigures(null), '');
});

test('Apply hands the Performance page the fields of PUT /api/gpu/{id}, nothing else', () => {
  assert.deepEqual(applyMode(latestOf(card, 'efficient'), 'Efficient'), {
    name: 'Efficient', values: { core_clock_max_mhz: 1950, core_offset_mhz: 90, mem_offset_mhz: 0 },
  });
  assert.deepEqual(applyMode({ apply: { core_offset_mhz: 60, x: 'no', y: Number.NaN } }).values, { core_offset_mhz: 60 });
  assert.deepEqual(applyMode(DEMO.proposal, 'After the crash').values.core_offset_mhz, 60);
});

test('the run going on: on this card or another, its stage and the values tried', () => {
  const live = DEMO.running.live;
  assert.equal(liveOn(live, 'demo:gpu0'), live);
  assert.equal(liveOn(live, 'demo:gpu1'), null);
  assert.equal(busyElsewhere(live, 'demo:gpu1'), true);
  assert.equal(busyElsewhere(DEMO.found.live, 'demo:gpu1'), false, 'a run that ended holds nothing');
  assert.equal(liveOn(DEMO.found.live, 'demo:gpu0'), null);
  assert.equal(stageText(live.tune.stage), 'Searching');
  assert.deepEqual(triedRows(DEMO.found.live.tune.tried).map((r) => [r.heading, r.status, r.tone]).slice(0, 2), [
    ['core clock offset +105 MHz, core clock limit 1950 MHz', 'Held', 'ok'],
    ['core clock offset +120 MHz, core clock limit 1950 MHz', 'Didn’t hold: 1 wrong result', 'bad'],
  ]);
});

test('a search’s run on the stability test’s page: its goal, its steps with the values checked', () => {
  assert.equal(runWhat(DEMO.running.live), 'Tuning: Faster');
  assert.equal(runWhat({ tuning: 'balanced', steps: [] }), 'Tuning: Balanced');
  assert.deepEqual(stepItems(DEMO.running.live.steps).map((s) => s.label), [
    'Warm-up, stock', 'Heavy load, stock', 'Game at 144 fps, core clock offset +90 MHz',
  ]);
});

test('the game’s minutes and a test’s length in words', () => {
  assert.deepEqual(['5', ' 12.4 ', '0', '99', '', 'x'].map((t) => gameMinutesOf(t, 30)), [5, 12, 1, 30, null, null]);
  assert.deepEqual([45, 286, 1650, 0].map(aboutMinutes), ['About 45 s', 'About 5 min', 'About 28 min', '']);
});

test('the voltage: the card’s note, the stock ceiling a result held, or where it stopped the search', () => {
  assert.match(voltageNote(card), /^The clock offsets Candela uses don't change voltages/);
  assert.equal(voltageNote({ voltage: { readable: false, note: 'This card’s voltage can’t be read.' } }), 'This card’s voltage can’t be read.');
  assert.equal(voltageNote({}), '', 'an older service');
  assert.deepEqual(voltageLine(latestOf(card, 'efficient')), { text: 'Every reading was held against 923 mV, the most this card used at stock.', tone: '' });
  const stop = 'The core can’t be faster at stock voltage: 1,093 mV at 2,480 MHz; at stock this card used at most 1,076 mV.';
  assert.deepEqual(voltageLine({ state: 'found', ceiling_mv: 1075.5, volt_stop: stop }), { text: stop, tone: 'warn' });
  assert.equal(voltageLine({ state: 'found', ceiling_mv: null, volt_stop: null }), null, 'no voltage read');
  assert.equal(voltageLine(null), null);
});

test('the heat stops a card or a result has, in words', () => {
  const text = 'Heat stops: the GPU at 84 °C, the hot spot at 95 °C. This card doesn’t report its memory temperature, so that stop can’t fire.';
  assert.equal(heatNote({ heat: text }), text);
  assert.equal(heatNote({ state: 'found', heat_note: text }), text);
  assert.equal(heatNote({}), '', 'an older service');
  assert.equal(heatNote(null), '');
});

test('values that failed on the card, and results made with another driver', () => {
  const rows = failedRows({ failed_values: [
    { text: 'core clock offset +90 MHz', why: 'the card stopped answering', at_ms: 2 },
    { text: 'core clock offset +120 MHz', why: '', at_ms: 1 },
    { why: 'no text' },
  ] });
  assert.deepEqual(rows, [
    { key: '0', heading: 'core clock offset +90 MHz', status: 'the card stopped answering' },
    { key: '1', heading: 'core clock offset +120 MHz', status: 'failed' },
  ]);
  assert.deepEqual(failedRows({}), []);
  // Failed since: not offered (the service sends nothing to apply).
  const blocked = { state: 'found', apply: {}, failed_before: 'core clock offset +90 MHz failed on this card before (wrong results)' };
  assert.equal(madeLine(blocked)?.tone, 'bad');
  assert.equal(canApply(blocked), false);
  const moved = { state: 'found', made_with: 'driver 560.94', made_differs: 'driver 560.94 → 566.03' };
  const line = madeLine(moved);
  assert.equal(line?.tone, 'warn');
  assert.ok(line?.text.startsWith('Found with driver 560.94; since then: driver 560.94 → 566.03.'), line?.text);
  assert.equal(madeLine({ state: 'found', made_differs: null }), null);
});

test('a goal’s search time for a length: minutes rounded up, seconds otherwise, nothing unknown', () => {
  const goal = { lengths: [{ id: 'quick', seconds: 470, minutes: 8 }, { id: 'thorough', seconds: 2090 }] };
  assert.equal(goalTimeText(goal, 'quick'), 'About 8 min');
  assert.equal(goalTimeText(goal, 'thorough'), 'About 35 min');
  assert.equal(goalTimeText(goal, 'standard'), '');
  assert.equal(goalTimeText({}, 'quick'), '');
});

test('a result that isn’t confirmed says why; one that failed three confirmations offers nothing', () => {
  const rec = { state: 'unconfirmed', reason: 'stopped', result: 'core clock offset +75 MHz', apply: { core_offset_mhz: 75 } };
  assert.equal(unconfirmedWhy(rec), 'Not confirmed: Stopped.');
  assert.equal(unconfirmedWhy({ state: 'unconfirmed' }), 'Not confirmed: The confirmation didn’t finish.');
  assert.equal(unconfirmedWhy({ state: 'found', reason: 'x' }), '');
  assert.equal(unconfirmedWhy(null), '');
  // Confirmations that failed every time: failed, no values, its reason as the line.
  const thrice = { state: 'failed', result: null, apply: {}, reason: 'the confirmation failed 5 times, each further back (…): no result' };
  assert.equal(canApply(thrice), false);
  assert.equal(resultLine(thrice), thrice.reason);
  assert.equal(unconfirmedWhy(thrice), '');
});

test('what a search noted, what its result passed, and the saved values it left off the card', () => {
  const note = 'The search stopped at core clock offset +1000 MHz, the end of the driver’s range, with nothing failed: this card’s edge wasn’t reached, so it may have more room than the result uses.';
  assert.deepEqual(resultNotes({ notes: [note, '', 3] }), [note]);
  assert.deepEqual(resultNotes({}), []);
  assert.equal(passedText({ state: 'found', passed: 'Passed 6 minutes of tests' }), 'Passed 6 minutes of tests');
  assert.equal(passedText({ state: 'unconfirmed', passed: 'Passed 6 minutes of tests' }), '');
  assert.equal(passedText({ state: 'found', passed: null }), '');
  assert.deepEqual(savedLeft({ saved_left: { core_offset_mhz: 45, core_clock_max_mhz: 1950 } }), { name: 'Saved values', values: { core_offset_mhz: 45, core_clock_max_mhz: 1950 } });
  assert.equal(savedLeft({ saved_left: null }), null);
  assert.equal(savedLeft({}), null);
  assert.equal(stageText('measure'), 'Measuring stock again');
  // Never "stable": what passed with one driver.
  assert.ok(!/stable/.test(madeLine({ state: 'found', made_differs: 'driver 1 → 2' })?.text ?? 'stable'));
});

test('why a value didn’t hold, beside its readings: only while the two lists tell the same story', () => {
  const groups = [{ id: 0, kind: 'stock', state: 'held' }, { id: 1, kind: 'try', state: 'held' }, { id: 2, kind: 'try', state: 'failed' }, { id: 3, kind: 'try', state: 'now' }];
  const tried = [{ held: true }, { held: false, why: '1 wrong result' }];
  assert.deepEqual(whyFailed(groups, tried), { 2: '1 wrong result' });
  assert.deepEqual(whyFailed(groups, [{ held: true }]), {}, 'the list is behind');
  assert.deepEqual(whyFailed(groups, [{ held: false, why: 'x' }, { held: true }]), {}, 'another order');
  assert.deepEqual(whyFailed(groups, null), {});
});
