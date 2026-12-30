import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  activityLine, allState, allSwitches, cellName, effectGrid, effectGroups, excludedAfter, lastLine, stateLine, wavelinkConnected, wavelinkOffered,
  wavelinkShown, whenText,
} from '../js/lib/wavelink.js';

/** `GET /api/wavelink` while Wave Link 3.2.5 runs, with the Wave Link module installed. */
const connected = {
  installed: true, supported: true, state: 'connected', message: null, version: '3.2.5.3731', seen: true, auto_rearm: true,
  channels: [
    { id: 'mic', name: 'Microphone', effects: [
      { channel: 'mic', effect: 'vf', name: 'Voice Focus', on: true, wanted: true, supported: true },
      { channel: 'mic', effect: 'eq', name: 'EQ', on: false, wanted: true, supported: true },
      { channel: 'mic', effect: 'gpu', name: 'GPU noise removal', on: false, wanted: false, supported: false },
    ] },
    { id: 'music', name: 'Music', effects: [] },
  ],
  inputs: [
    { device: 'wave3', device_name: 'Wave:3', id: 'in1', name: 'Wave:3', wave: true, effects: [
      { device: 'wave3', input: 'in1', effect: 'nr', name: 'Noise removal', on: true, wanted: false, supported: true },
    ] },
    { device: 'usb', device_name: 'USB mixer', id: 'line', name: 'Line in', wave: false, effects: [
      { device: 'usb', input: 'line', effect: 'eq', name: 'EQ', on: false, wanted: false, supported: true },
    ] },
  ],
  mixes: [], busy: null, window: null, retry_in_s: null, last: null,
};

test('the card shows where Wave Link can run while its module is installed; without it, a line points to the module', () => {
  assert.equal(wavelinkShown(connected), true);
  assert.equal(wavelinkShown({ ...connected, supported: false }), false, 'Linux and macOS');
  assert.equal(wavelinkShown({ ...connected, seen: false, state: 'absent' }), true, 'installed: shown before Wave Link was ever seen');
  assert.equal(wavelinkShown(null), false);
  const without = { ...connected, installed: false, state: 'off', channels: [], inputs: [] };
  assert.equal(wavelinkShown(without), false, 'the module not installed');
  assert.equal(wavelinkOffered(without), true);
  assert.equal(wavelinkOffered(connected), false, 'installed: the card instead');
  assert.equal(wavelinkOffered({ ...without, supported: false }), false, 'nothing where Wave Link can’t run');
  assert.equal(wavelinkOffered(null), false);
  assert.equal(wavelinkConnected(connected), true);
  assert.equal(wavelinkConnected({ ...connected, state: 'absent' }), false);
});

test('the state line says whether Wave Link runs, its version, or why the feature is off', () => {
  assert.deepEqual(stateLine(connected), { text: 'Connected to Wave Link 3.2.5.3731.', kind: 'ok' });
  assert.equal(stateLine({ state: 'absent' }).text, 'Wave Link isn’t running.');
  assert.equal(stateLine({ state: 'absent' }).kind, '', 'quiet: not a warning');
  const old = stateLine({ state: 'incompatible', message: 'Wave Link 4.0 isn\'t supported: Candela knows Wave Link 3\'s interface.' });
  assert.equal(old.kind, 'warn');
  assert.match(old.text, /4\.0 isn't supported/);
  assert.match(old.detail ?? '', /ten minutes/);
  assert.match(stateLine({ state: 'off' }).text, /^Off/);
});

test('the re-arm says what it does now: waiting, re-arming, retrying', () => {
  assert.equal(activityLine(connected), null);
  assert.deepEqual(activityLine({ busy: 'rearming' }), { text: 'Re-arming…', kind: '' });
  assert.equal(activityLine({ busy: 'retrying', retry_in_s: 14 })?.text, 'Some effects came up off: switching them on again in 14 s.');
  assert.equal(activityLine({ busy: 'retrying', retry_in_s: 14 })?.kind, 'warn');
  assert.equal(activityLine({ busy: 'waiting', window: { cause: 'wake', left_s: 97 } })?.text, 'Waiting for Wave Link to be ready, after waking (97 s left).');
  assert.equal(activityLine({ busy: 'waiting', window: { cause: 'start', left_s: 5 } })?.text, 'Waiting for Wave Link to be ready, after sign-in (5 s left).');
});

test('the last re-arm: when, why and how it ended', () => {
  const now = Date.UTC(2026, 11, 13, 12, 0, 0);
  assert.deepEqual(lastLine(connected, now), { text: 'None since the service started.', kind: '' });
  const done = { at_ms: now - 120_000, cause: 'wake', outcome: 'done', rearmed: 3, stayed_off: [], missing: [], message: 'Re-armed 3 effects.' };
  assert.deepEqual(lastLine({ last: done }, now), { text: '2 min ago, after waking: Re-armed 3 effects.', kind: 'ok' });
  assert.equal(lastLine({ last: { ...done, cause: 'request' } }, now).text, '2 min ago, on request: Re-armed 3 effects.');
  for (const outcome of ['partly', 'failed', 'not_ready']) assert.equal(lastLine({ last: { ...done, outcome } }, now).kind, 'warn', outcome);
  assert.equal(lastLine({ last: { ...done, outcome: 'nothing', message: 'No effect to re-arm.' } }, now).kind, '');
  assert.equal(whenText(now - 1000, now), 'just now');
  assert.doesNotMatch(whenText(now - 2 * 86_400_000, now), /ago/, 'older: the date and time');
});

test('the effects come by channel and input, with notes where Wave Link and Candela differ', () => {
  const groups = effectGroups(connected);
  assert.deepEqual(groups.map((g) => [g.id, g.name, g.kind, g.effects.length]), [
    ['channel/mic', 'Microphone', 'Channel', 3],
    ['input/wave3/in1', 'Wave:3', 'Input', 1],
    ['input/usb/line', 'Line in', 'Input of USB mixer', 1],
  ], 'channels without effects are left out');
  const [vf, eq, gpu] = groups[0].effects;
  assert.deepEqual(vf, { key: { channel: 'mic', effect: 'vf' }, id: 'channel/mic/vf', name: 'Voice Focus', on: true, wanted: true, supported: true });
  assert.equal(eq.note, 'Off in Wave Link; a re-arm switches it on.');
  assert.equal(eq.keep, 'Keep it off');
  assert.equal(gpu.note, 'Wave Link says it can’t run on this PC.');
  assert.equal(gpu.keep, undefined);
  const nr = groups[1].effects[0];
  assert.deepEqual(nr.key, { device: 'wave3', input: 'in1', effect: 'nr' }, 'what PUT /api/wavelink/effect takes');
  assert.equal(nr.keep, 'Re-arm it too');
  assert.notEqual(groups[0].effects[1].id, groups[2].effects[0].id, 'two EQs, two ids');
  assert.deepEqual(effectGroups({ state: 'absent' }), []);
  assert.deepEqual(effectGroups({ channels: [{ id: 'x', effects: [{ name: 'no id' }, 7] }] }), [], 'malformed entries are skipped');
});

/** @param {any} grid  The grid as names: each row's name and its cells' effect ids ('' where empty). */
const names = (grid) => grid.rows.map((r) => [r.name, ...r.cells.map((c) => (c ? c.key.effect : ''))]);

test('the grid: effects as rows, the inputs under their devices and then the channels as columns', () => {
  const grid = effectGrid(connected);
  assert.deepEqual(grid.columns.map((c) => [c.id, c.name, c.label]), [
    ['input/wave3/in1', 'Wave:3', 'Wave:3'],
    ['input/usb/line', 'Line in', 'Line in (USB mixer)'],
    ['channel/mic', 'Microphone', 'Microphone'],
  ], 'inputs first; Music, without effects, left out');
  assert.deepEqual(grid.heads, [
    { name: 'Wave:3', span: 1, merged: true },
    { name: 'USB mixer', span: 1, merged: false },
    { name: 'Channels', span: 1, merged: false },
  ], 'a Wave:3 whose one input is named as it gets one heading');
  // The EQ of the USB mixer's input and the Microphone's share a row (same name).
  assert.deepEqual(names(grid), [
    ['Noise removal', 'nr', '', ''],
    ['EQ', '', 'eq', 'eq'],
    ['Voice Focus', '', '', 'vf'],
    ['GPU noise removal', '', '', 'gpu'],
  ]);
  assert.equal(grid.rows[1].cells[1]?.id, 'input/usb/line/eq');
  assert.equal(grid.rows[1].cells[2]?.id, 'channel/mic/eq', 'each cell is its own effect, switched by its own key');
  assert.deepEqual(grid.rows[1].cells[2]?.key, { channel: 'mic', effect: 'eq' });
  assert.equal(grid.rows[0].cells[2], null, 'empty where the effect isn’t');
  assert.equal(grid.choice, false, 'an older service without `excluded`: no Re-arm choice');
  assert.deepEqual(grid.columns.map((c) => c.rearm), [true, true, true], 'without `rearm`, every one is re-armed');
  assert.deepEqual(grid.columns.map((c) => c.owner), [{ device: 'wave3', input: 'in1' }, { device: 'usb', input: 'line' }, { channel: 'mic' }]);
  const empty = effectGrid({ state: 'absent' });
  assert.deepEqual([empty.heads, empty.columns, empty.rows], [[], [], []]);
});

test('the grid shares a row by name (any case), else by id, and never puts two effects of one column in a row', () => {
  const v = {
    excluded: [],
    inputs: [
      { device: 'd1', device_name: 'XLR Dock', id: 'a', name: 'Input A', effects: [{ device: 'd1', input: 'a', effect: '0', name: 'Noise Removal', on: true }] },
      { device: 'd1', device_name: 'XLR Dock', id: 'b', name: 'Input B', effects: [
        { device: 'd1', input: 'b', effect: 'vf', name: 'Voice Focus', on: true },
        { device: 'd1', input: 'b', effect: 'eqB', name: 'EQ', on: false },
      ] },
      { device: 'd2', device_name: 'Wave:3', id: 'w', name: 'Wave:3', effects: [{ device: 'd2', input: 'w', effect: 'x9', name: 'noise removal ', on: false }] },
    ],
    channels: [
      { id: 'mic', name: 'Mic', effects: [
        { channel: 'mic', effect: '0', name: 'EQ', on: true },
        { channel: 'mic', effect: '1', name: 'EQ', on: false },
        { channel: 'mic', effect: 'vf', name: 'Voice Focus (AI)', on: true },
      ] },
      { id: 'game', name: 'Game', effects: [{ channel: 'game', effect: '1', name: 'Reverb', on: true }] },
    ],
  };
  const grid = effectGrid(v);
  assert.deepEqual(grid.heads, [{ name: 'XLR Dock', span: 2, merged: false }, { name: 'Wave:3', span: 1, merged: true }, { name: 'Channels', span: 2, merged: false }]);
  assert.deepEqual(names(grid), [
    // The same name in another case: one row, though the ids differ.
    ['Noise Removal', '0', '', 'x9', '', ''],
    // The same id under another name: one row.
    ['Voice Focus', '', 'vf', '', 'vf', ''],
    // The name wins over the id: the Mic's EQ (id "0") goes with Input B's EQ, not
    // with Noise Removal.
    ['EQ', '', 'eqB', '', '0', ''],
    // A second EQ on the Mic gets a row of its own; the Game's Reverb shares its
    // id "1".
    ['EQ (2)', '', '', '', '1', '1'],
  ]);
  assert.equal(grid.choice, true);
  // A cell whose effect its row names otherwise says its own name.
  const [nr, vf, , eq2] = grid.rows;
  assert.equal(cellName(vf, /** @type {any} */ (vf.cells[3])), 'Voice Focus (AI)');
  assert.equal(cellName(vf, /** @type {any} */ (vf.cells[1])), '');
  assert.equal(cellName(eq2, /** @type {any} */ (eq2.cells[3])), '');
  assert.equal(cellName(eq2, /** @type {any} */ (eq2.cells[4])), 'Reverb');
  assert.equal(cellName(nr, /** @type {any} */ (nr.cells[2])), '', 'the same name in another case');
});

test('a channel or input left out of re-arms: its Re-arm choice, and no re-arm notes', () => {
  const v = {
    ...connected,
    excluded: [{ channel: 'mic' }, { device: 'gone', input: 'x' }],
    channels: connected.channels.map((c) => ({ ...c, rearm: c.id !== 'mic' })),
    inputs: connected.inputs.map((i) => ({ ...i, rearm: true })),
  };
  const grid = effectGrid(v);
  assert.equal(grid.choice, true);
  assert.deepEqual(grid.columns.map((c) => [c.id, c.rearm]), [['input/wave3/in1', true], ['input/usb/line', true], ['channel/mic', false]]);
  const mic = grid.columns[2];
  const [vf, eq, gpu] = mic.effects;
  assert.equal(eq.note, undefined, 'a re-arm doesn’t switch it on: nothing to keep off');
  assert.equal(eq.keep, undefined);
  assert.equal(gpu.note, 'Wave Link says it can’t run on this PC.', 'that one stays');
  assert.equal(vf.note, undefined);
  assert.equal(grid.columns[0].effects[0].keep, 'Re-arm it too', 'the input re-armed keeps its note');
  // The list's groups carry the same.
  assert.deepEqual(effectGroups(v).map((g) => [g.id, g.type, g.rearm]), [['channel/mic', 'channel', false], ['input/wave3/in1', 'input', true], ['input/usb/line', 'input', true]]);
});

test('Re-arm on or off sends the whole list, keeping those Wave Link doesn’t list now', () => {
  const v = { excluded: [{ channel: 'gone' }, { device: 'usb', input: 'line' }, { channel: 'gone' }, { device: 'usb' }, 'mic', null] };
  assert.deepEqual(excludedAfter(v, { channel: 'mic' }, false), [{ channel: 'gone' }, { device: 'usb', input: 'line' }, { channel: 'mic' }]);
  assert.deepEqual(excludedAfter(v, { device: 'usb', input: 'line' }, true), [{ channel: 'gone' }]);
  assert.deepEqual(excludedAfter(v, { channel: 'gone' }, false), [{ device: 'usb', input: 'line' }, { channel: 'gone' }], 'once');
  assert.deepEqual(excludedAfter(v, { device: 'usb', input: 'other' }, true), [{ channel: 'gone' }, { device: 'usb', input: 'line' }], 'another input of the device stays');
  assert.deepEqual(excludedAfter({}, { channel: 'mic' }, false), [{ channel: 'mic' }]);
  assert.deepEqual(excludedAfter(null, { channel: 'mic' }, true), []);
});

test('all on / all off: where the effects stand, and what it switches', () => {
  const [mic, wave3, usb] = effectGroups(connected);
  // Voice Focus on, EQ off; the GPU noise removal can't run and doesn't count.
  assert.equal(allState(mic), 'mixed');
  assert.deepEqual(allSwitches(mic, true).map((e) => e.key.effect), ['eq']);
  assert.deepEqual(allSwitches(mic, false).map((e) => e.key.effect), ['vf', 'eq'], 'EQ is off, but Candela keeps it on: switched off to keep it off');
  // On in Wave Link, but Candela keeps it off: all on still sends it, to keep it on.
  assert.equal(allState(wave3), 'on');
  assert.deepEqual(allSwitches(wave3, true).map((e) => e.key.effect), ['nr']);
  assert.deepEqual(allSwitches(wave3, false).map((e) => e.key.effect), ['nr']);
  // Off, and kept off: nothing to switch off.
  assert.equal(allState(usb), 'off');
  assert.deepEqual(allSwitches(usb, false), []);
  assert.deepEqual(allSwitches(usb, true).map((e) => e.key), [{ device: 'usb', input: 'line', effect: 'eq' }]);
  const cant = effectGroups({ channels: [{ id: 'x', name: 'X', effects: [{ channel: 'x', effect: 'gpu', name: 'GPU', on: false, supported: false }] }] })[0];
  assert.equal(allState(cant), 'none');
  assert.deepEqual(allSwitches(cant, true), []);
});
