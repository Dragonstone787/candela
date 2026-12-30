// The Audio page's Mixes tab's helpers (lib/mixes.js): the channels as the tab
// shows them, the stream mix's line, the microphones to choose from, what can be
// added as a channel and why not (the echo rules), the meters' levels, and where
// the stream mix goes out of (the microphone, or a virtual cable).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  MIX_KEY, addBody, addables, cableOf, cablesOf, channelKey, channelsOf, faderOf, microphoneChoices, microphoneOf, mixLevelOf, mixesInstalled,
  outputBody, outputChoice, outputChoices, outputOf, recordedName, streamLine,
} from '../js/lib/mixes.js';

/** `GET /api/mixes` as the service answers in the demo, with a game, Discord, the speakers and a second microphone. */
const MIXES = {
  installed: true,
  backend: 'demo',
  app_capture: true,
  microphone: { id: 'wave3', name: 'Microphone (Wave:3)', connected: true },
  channels: [
    { id: 'war-thunder', name: 'War Thunder', source: { kind: 'app', exe: 'aces.exe' }, kind: 'app', stream: { level: 0.6, muted: false }, monitor: { level: 0.8, muted: false }, state: 'running', why: null },
    { id: 'discord', name: 'Discord', source: { kind: 'app', exe: 'discord.exe' }, kind: 'app', stream: { level: 1, muted: false }, monitor: { level: 1, muted: true }, state: 'held_back', why: 'Discord records Microphone (Wave:3), so it stays out of the stream mix' },
    { id: 'speakers', name: 'Speakers', source: { kind: 'output', id: 'spk' }, kind: 'output', stream: { level: 0.5, muted: true }, monitor: null, state: 'running' },
    { id: 'line', name: 'Line In', source: { kind: 'input', id: 'line' }, kind: 'input', stream: { level: 2, muted: 'no' }, monitor: null, state: 'something new' },
  ],
  stream_mix: { state: 'added', text: 'Stream mix is added to Microphone (Wave:3).' },
  inputs: [{ id: 'wave3', name: 'Microphone (Wave:3)', default: true }, { id: 'line', name: 'Line In (Realtek)', default: false }],
  outputs: [{ id: 'spk', name: 'Speakers', default: true }, { id: 'headset', name: 'Headset Earphone', default: false }],
  max_channels: 16,
};

test('the channels as the tab shows them: what they are, their faders and their state', () => {
  const cs = channelsOf(MIXES);
  assert.deepEqual(cs.map((c) => [c.id, c.kind, c.detail, c.chip.text, c.chip.tone]), [
    ['war-thunder', 'app', 'Program · aces.exe', 'In the mix', 'ok'],
    ['discord', 'app', 'Program · discord.exe', 'Held back', 'warn'],
    ['speakers', 'output', 'Output', 'In the mix', 'ok'],
    ['line', 'input', 'Input · Line In (Realtek)', 'Waiting', ''],
  ]);
  assert.deepEqual(cs[0].monitor, { level: 0.8, muted: false });
  assert.equal(cs[2].monitor, null, 'an output’s channel has no monitor level of its own');
  assert.deepEqual(cs[3].stream, { level: 1, muted: false }, 'a level out of range is clamped, a mute that isn’t true is off');
  assert.match(cs[1].why, /records Microphone/);
  assert.deepEqual(channelsOf({ channels: [null, { id: 'x' }, 'y'] }), [], 'what makes no sense is left out');
  assert.deepEqual(faderOf(undefined), { level: 1, muted: false });
  assert.deepEqual(faderOf({ level: Number.NaN, muted: true }), { level: 1, muted: true });
});

test('the stream mix’s line: added, or why not, in its colour', () => {
  assert.deepEqual(streamLine(MIXES), { text: 'Stream mix is added to Microphone (Wave:3).', kind: 'ok' });
  assert.equal(streamLine({ stream_mix: { state: 'no_plugin', text: 'Candela’s audio plugin isn’t on it.' } }).kind, 'warn');
  assert.equal(streamLine({ stream_mix: { state: 'unreachable', text: 'Candela can’t reach it.' } }).kind, 'bad');
  assert.equal(streamLine({ stream_mix: { state: 'no_microphone', text: 'Choose the microphone.' } }).kind, '');
  assert.deepEqual(streamLine({}), { text: 'The stream mix’s state isn’t known yet.', kind: '' });
  assert.ok(mixesInstalled(MIXES) && !mixesInstalled({ installed: false }) && !mixesInstalled(null));
});

test('the microphones to choose from: none, those listed, and the chosen one while it isn’t connected', () => {
  assert.deepEqual(microphoneChoices(MIXES).map((d) => d.id), ['', 'wave3', 'line']);
  assert.equal(microphoneOf(MIXES), 'wave3');
  const gone = { ...MIXES, microphone: { id: 'usb', name: 'USB Microphone', connected: false } };
  assert.deepEqual(microphoneChoices(gone).at(-1), { id: 'usb', name: 'USB Microphone (not connected)' });
  assert.equal(microphoneOf({}), '');
});

test('what can be added: a program that records the microphone can’t, nor a channel twice, nor the microphone itself', () => {
  const programs = { programs: [
    { exe: 'firefox.exe', name: 'Firefox', playing: false, records_microphone: false },
    { exe: 'aces.exe', name: 'War Thunder', playing: true, records_microphone: false },
    { exe: 'spotify.exe', name: 'Spotify', playing: true, records_microphone: false },
    { exe: 'obs64.exe', name: 'OBS Studio', playing: true, records_microphone: true },
  ] };
  const { apps, outputs, inputs } = addables(MIXES, programs);
  assert.deepEqual(apps.map((a) => [a.name, a.why]), [
    ['OBS Studio', 'Records Microphone (Wave:3): it would hear itself back'],
    ['Spotify', ''],
    ['War Thunder', 'A channel already'],
    ['Firefox', ''],
  ], 'the playing ones first');
  assert.deepEqual(outputs.map((a) => [a.id, a.why]), [['spk', 'A channel already'], ['headset', '']]);
  assert.deepEqual(inputs.map((a) => [a.id, a.why]), [['wave3', 'The microphone the stream mix goes out of'], ['line', 'A channel already']]);
  // Where Windows can't capture one program, no program can be added (and says why).
  const old = addables({ ...MIXES, channels: [], app_capture: false, app_capture_why: 'one program’s sound can be captured from Windows 10 version 2004 on' }, programs);
  assert.ok(old.apps.every((a) => a.why.startsWith('Records') || a.why.startsWith('One program’s sound')), JSON.stringify(old.apps));
  assert.deepEqual(addBody(apps[1]), { source: { kind: 'app', exe: 'spotify.exe' } });
  assert.deepEqual(addBody(outputs[1]), { source: { kind: 'output', id: 'headset' } });
  assert.deepEqual(addables(null, null), { apps: [], outputs: [], inputs: [] });
});

test('the meters: a channel’s by its key, the mix’s, 0 for what isn’t there', () => {
  const levels = { channels: { 'war-thunder': 0.7, discord: 2 }, mix: 0.5 };
  assert.equal(mixLevelOf(levels, channelKey('war-thunder')), 0.7);
  assert.equal(mixLevelOf(levels, channelKey('discord')), 1, 'clamped');
  assert.equal(mixLevelOf(levels, MIX_KEY), 0.5);
  assert.equal(mixLevelOf(levels, channelKey('nothing')), 0);
  assert.equal(mixLevelOf(null, MIX_KEY), 0);
});

/** VB-CABLE as `GET /api/mixes` lists it. */
const VB = {
  id: 'cable-in', name: 'VB-CABLE', family: 'vb_cable',
  playback: { id: 'cable-in', name: 'CABLE Input (VB-Audio Virtual Cable)' },
  recording: { id: 'cable-out', name: 'CABLE Output (VB-Audio Virtual Cable)' },
};

test('where the stream mix goes out of: no choice without a cable; the microphone or each cable found once there is one', () => {
  assert.deepEqual(outputChoices(MIXES), [], 'nothing to choose');
  assert.equal(outputOf(MIXES), 'microphone');
  const found = { ...MIXES, cables: [VB, { bad: true }] };
  assert.deepEqual(cablesOf(found).map((c) => c.name), ['VB-CABLE']);
  assert.deepEqual(outputChoices(found).map((c) => c.value), ['microphone', 'cable:cable-in']);
  assert.equal(outputChoice(found), 'microphone');
  assert.deepEqual(outputBody('cable:cable-in'), { output: 'cable', cable: 'cable-in' });
  assert.deepEqual(outputBody('microphone'), { output: 'microphone' });
  // Into the cable: programs record it from its other end.
  const into = { ...found, output: 'cable', cable: { ...VB, connected: true }, stream_mix: { state: 'cable', text: 'Stream mix plays into VB-CABLE' } };
  assert.equal(outputChoice(into), 'cable:cable-in');
  assert.equal(recordedName(into), 'CABLE Output (VB-Audio Virtual Cable)');
  assert.equal(recordedName(found), 'Microphone (Wave:3)');
  assert.equal(cableOf(into)?.playback, 'CABLE Input (VB-Audio Virtual Cable)');
  assert.deepEqual(streamLine(into), { text: 'Stream mix plays into VB-CABLE', kind: 'ok' });
  assert.equal(streamLine({ stream_mix: { state: 'no_cable', text: 'x' } }).kind, 'warn');
  // The chosen cable while it isn't there (uninstalled).
  const gone = { ...into, cables: [] };
  assert.deepEqual(outputChoices(gone).map((c) => c.label), ['The microphone (Candela’s audio plugin adds it)', 'VB-CABLE (not found)']);
});

test('into a cable, neither of its ends can be a channel, and the microphone is your voice', () => {
  const into = {
    ...MIXES,
    outputs: [{ id: 'spk', name: 'Speakers' }, { id: 'cable-in', name: 'CABLE Input (VB-Audio Virtual Cable)' }],
    inputs: [{ id: 'wave3', name: 'Microphone (Wave:3)' }, { id: 'cable-out', name: 'CABLE Output (VB-Audio Virtual Cable)' }],
    output: 'cable', cable: VB, cables: [VB],
  };
  const { outputs, inputs, apps } = addables(into, { programs: [{ exe: 'obs64.exe', name: 'OBS', records_microphone: true }] });
  assert.equal(outputs.find((o) => o.id === 'cable-in')?.why, 'The virtual cable the stream mix goes into');
  assert.equal(inputs.find((o) => o.id === 'cable-out')?.why, 'The virtual cable the stream mix goes into');
  assert.equal(inputs.find((o) => o.id === 'wave3')?.why, 'Your voice: in the mix already');
  assert.equal(apps[0].why, 'Records CABLE Output (VB-Audio Virtual Cable): it would hear itself back');
  // Out of the microphone the cable is a device like any other.
  const out = addables({ ...into, output: 'microphone' }, { programs: [] });
  assert.equal(out.outputs.find((o) => o.id === 'cable-in')?.why, '');
});
