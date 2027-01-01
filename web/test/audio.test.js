import { test } from 'node:test';
import assert from 'node:assert/strict';
import { AUDIO_PANELS, audioHref, audioView, chosenDevice, deviceGroups, deviceHref, deviceRows, effectsState, findRow, isWaveMic, levelsQuery, overviewDevices } from '../js/lib/audio.js';
import { parseHash } from '../js/lib/route.js';
import { PLACES, SETTINGS, searchSettings } from '../js/pages/settings/search-index.js';

/** `GET /api/audio/devices` in the demo: three outputs and three inputs, the default of each not first. */
const devices = {
  outputs: [
    { id: 'demo-out-headset', name: 'Headset Earphone (USB Headset)', default: false },
    { id: 'demo-out-speakers', name: 'Speakers (High Definition Audio)', default: true },
    { id: 'demo-out-monitor', name: 'Monitor (HDMI Display Audio)', default: false },
  ],
  inputs: [
    { id: 'demo-in-headset', name: 'Headset Microphone (USB Headset)', default: false },
    { id: 'demo-in-mic', name: 'Microphone (USB Audio Device)', default: true },
  ],
  apps: [],
  levels: { 'output:demo-out-speakers': 0.4 },
};

const FLAT = { eq: { on: false, bands: [] }, compressor: { on: false }, limiter: { on: false }, gain: { on: false, db: 0 } };

/** `GET /api/micfx` in the demo: the speakers' effects on, a USB DAC remembered; the headset's microphone kept out. */
const fx = {
  installed: true,
  host: { available: true, why: null, busy: false, outputs: true, outputs_why: null, demo: true, status: 'Demo' },
  microphones: [
    { id: 'demo-in-headset', name: 'Headset Microphone (USB Headset)', connected: true, default: false, enabled: true, settings: {}, preset: 'clean_voice', plugin: { state: 'blocked', added: false } },
    { id: 'demo-in-mic', name: 'Microphone (USB Audio Device)', connected: true, default: true, enabled: false, settings: {}, preset: 'clean_voice', plugin: { state: 'not_added', added: false } },
  ],
  outputs: [
    { id: 'demo-out-speakers', name: 'Speakers (High Definition Audio)', connected: true, default: true, enabled: true, settings: FLAT, preset: null, plugin: { state: 'running', added: true } },
    { id: 'demo-out-headset', name: 'Headset Earphone (USB Headset)', connected: true, default: false, enabled: true, settings: FLAT, preset: 'flat', plugin: { state: 'not_added', added: false } },
    { id: 'usb-dac', name: 'USB DAC', connected: false, default: false, enabled: true, settings: FLAT, preset: 'flat', plugin: { state: 'running', added: true } },
    { id: 'demo-out-hdmi2', name: 'Second monitor', connected: true, default: false, enabled: false, settings: FLAT, preset: 'flat', plugin: { state: 'not_added', added: false } },
  ],
};

test('the rows: the default device first, each with its level and its effects’ chip, then those remembered', () => {
  const outs = deviceRows(devices, fx, 'output');
  assert.deepEqual(outs.map((r) => [r.id, r.default, r.connected, r.level, r.chip?.text ?? null]), [
    ['demo-out-speakers', true, true, 'output:demo-out-speakers', 'On'],
    ['demo-out-headset', false, true, 'output:demo-out-headset', 'Plugin not installed'],
    ['demo-out-monitor', false, true, 'output:demo-out-monitor', null],
    // Remembered, not connected: no level to show.
    ['usb-dac', false, false, null, 'On'],
    // Listed by the effects' own look at the devices, before the levels' list has it.
    ['demo-out-hdmi2', false, true, 'output:demo-out-hdmi2', 'Off'],
  ]);
  assert.equal(outs[0].fx?.preset, null);
  assert.equal(outs[2].fx, null, 'a device the effects haven’t listed yet: no chip, its window still opens');
  const ins = deviceRows(devices, fx, 'input');
  assert.deepEqual(ins.map((r) => [r.id, r.name, r.level, r.chip?.text ?? null]), [
    ['demo-in-mic', 'Microphone (USB Audio Device)', 'input:demo-in-mic', 'Off'],
    ['demo-in-headset', 'Headset Microphone (USB Headset)', 'input:demo-in-headset', 'Blocked by Windows'],
  ]);
});

test('without the effects module the devices still show, with no chip', () => {
  const without = { installed: false, host: fx.host, microphones: [], outputs: [] };
  for (const kind of /** @type {const} */ (['output', 'input'])) {
    const rows = deviceRows(devices, without, kind);
    assert.equal(rows.length, kind === 'output' ? 3 : 2);
    assert.ok(rows.every((r) => r.chip === null && r.fx === null), kind);
  }
  assert.deepEqual(deviceRows(null, null, 'output'), [], 'nothing listed yet');
  assert.deepEqual(deviceRows(devices, { missing: true }, 'input').map((r) => r.id), ['demo-in-mic', 'demo-in-headset'], 'an older service without /api/micfx');
});

test('one microphone is measured by its id, and a Bluetooth one is told apart', () => {
  assert.equal(levelsQuery(false, ''), '');
  assert.equal(levelsQuery(false, '{0.0.1}.{a b}'), '?input=%7B0.0.1%7D.%7Ba%20b%7D');
  assert.equal(levelsQuery(true, ''), '?inputs=true');
  assert.equal(levelsQuery(true, 'bt'), '?inputs=true&input=bt');
  const withBt = { ...devices, inputs: [...devices.inputs, { id: 'bt-mic', name: 'Headset (WH-1000XM5)', default: false, bluetooth: true }] };
  const rows = deviceRows(withBt, { missing: true }, 'input');
  assert.deepEqual(rows.map((r) => [r.id, r.bluetooth]), [['demo-in-mic', false], ['demo-in-headset', false], ['bt-mic', true]]);
});

test('the addresses: the overview, a device’s settings open in place, the two side panels and a row of Lighting and screens', () => {
  assert.deepEqual(AUDIO_PANELS, ['profiles', 'lighting']);
  assert.equal(audioHref(), '#/audio');
  assert.equal(audioHref('profiles'), '#/audio/profiles');
  assert.equal(audioHref('lighting', 'sound-sources'), '#/audio/lighting/sound-sources');
  assert.equal(deviceHref('wave3'), '#/audio/devices/wave3');
  const id = '{0.0.0.00000000}.{a/b#c?d}';
  assert.equal(deviceHref(id), `#/audio/devices/${encodeURIComponent(id)}`, 'the id encoded: one part of the address');
  assert.ok(!deviceHref(id).slice('#/audio/devices/'.length).match(/[/#?]/));

  // What an address shows (the router's parts after `#/audio`, decoded).
  const none = { panel: null, device: '', kind: null, row: '' };
  assert.deepEqual(audioView([]), none, '#/audio: the overview');
  assert.deepEqual(audioView(['devices']), none, 'no device: the overview');
  assert.deepEqual(audioView(['devices', 'wave3']), { ...none, device: 'wave3' });
  assert.deepEqual(audioView(['devices', id]), { ...none, device: id });
  // What the old tabs' addresses lead to: a kind, with a device or its default.
  assert.deepEqual(audioView(['devices', 'input']), { ...none, kind: 'input' });
  assert.deepEqual(audioView(['devices', 'output', 'spk']), { ...none, device: 'spk', kind: 'output' });
  assert.deepEqual(audioView(['profiles']), { ...none, panel: 'profiles' });
  assert.deepEqual(audioView(['lighting']), { ...none, panel: 'lighting' });
  assert.deepEqual(audioView(['lighting', 'sound-sources']), { ...none, panel: 'lighting', row: 'sound-sources' });
  assert.deepEqual(audioView(['mixer']), none, 'the old Mixer: the overview');
  assert.deepEqual(audioView(['sound-sources']), none, 'a part it doesn’t know: the overview');
});

test('the overview’s two facts: the output you hear on and your voice, the stream mix’s microphone before the default one; the others without them', () => {
  const g = deviceGroups(devices, fx);
  const o = overviewDevices(g);
  assert.deepEqual([o.heard?.id, o.voice?.id], ['demo-out-speakers', 'demo-in-mic'], 'the defaults');
  assert.deepEqual(o.playback.map((r) => r.id), ['demo-out-headset', 'demo-out-monitor', 'demo-out-hdmi2']);
  assert.deepEqual(o.recording.map((r) => r.id), ['demo-in-headset']);
  assert.deepEqual(o.gone.map((r) => r.id), ['usb-dac']);
  const stream = overviewDevices(g, 'demo-in-headset');
  assert.equal(stream.voice?.id, 'demo-in-headset', 'the microphone the stream mix goes out of');
  assert.deepEqual(stream.recording.map((r) => r.id), ['demo-in-mic']);
  assert.equal(overviewDevices(g, 'gone-mic').voice?.id, 'demo-in-mic', 'one not listed: the default');
  const none = overviewDevices(deviceGroups(null, null));
  assert.deepEqual([none.heard, none.voice, none.playback, none.recording, none.gone], [null, null, [], [], []]);
  // No default said: the first of each.
  const plain = overviewDevices(deviceGroups({ outputs: [{ id: 'a', name: 'A' }, { id: 'b', name: 'B' }], inputs: [{ id: 'c', name: 'C' }] }, null));
  assert.deepEqual([plain.heard?.id, plain.voice?.id, plain.playback.map((r) => r.id)], ['a', 'c', ['b']]);
});

test('how the effects stand on a device: the state its words are chosen by, the preset while they run, and whether a game profile set it', () => {
  const withPresets = { ...fx, presets: [{ id: 'clean_voice', name: 'Clean voice' }], output_presets: [{ id: 'flat', name: 'Flat' }, { id: 'night', name: 'Night' }] };
  const row = (/** @type {'input' | 'output'} */ kind, /** @type {string} */ id) => /** @type {any} */ (deviceRows(devices, withPresets, kind).find((r) => r.id === id));
  // The speakers run their own settings (no preset), on.
  assert.deepEqual(effectsState(withPresets, 'output', row('output', 'demo-out-speakers')), { state: 'on', preset: '', byProfile: false, tone: 'ok' });
  assert.deepEqual(effectsState(withPresets, 'output', row('output', 'demo-out-headset')), { state: 'no_plugin', preset: '', byProfile: false, tone: 'warn' }, 'no preset while they don’t run');
  assert.deepEqual(effectsState(withPresets, 'input', row('input', 'demo-in-headset')), { state: 'blocked', preset: '', byProfile: false, tone: 'warn' });
  assert.deepEqual(effectsState(withPresets, 'input', row('input', 'demo-in-mic')), { state: 'off', preset: '', byProfile: false, tone: '' });
  // A preset running, and one a game profile runs in its place.
  const running = { ...row('output', 'demo-out-speakers') };
  running.fx = { ...running.fx, preset: 'flat' };
  assert.deepEqual(effectsState(withPresets, 'output', running), { state: 'on', preset: 'Flat', byProfile: false, tone: 'ok' });
  running.fx = { ...running.fx, profile: 'night' };
  assert.deepEqual(effectsState(withPresets, 'output', running), { state: 'on', preset: 'Night', byProfile: true, tone: 'ok' });
  assert.equal(effectsState(null, 'output', row('output', 'demo-out-monitor')), null, 'a device the effects don’t know');
  assert.equal(effectsState({ installed: false }, 'output', deviceRows(devices, { installed: false }, 'output')[0]), null, 'no module');
});

test('Devices’ one list: Playback, Recording and Not connected; the device shown without an address is the default output, or the default of the kind asked', () => {
  const g = deviceGroups(devices, fx);
  assert.deepEqual(g.playback.map((r) => [r.kind, r.id]), [['output', 'demo-out-speakers'], ['output', 'demo-out-headset'], ['output', 'demo-out-monitor'], ['output', 'demo-out-hdmi2']]);
  assert.deepEqual(g.recording.map((r) => [r.kind, r.id]), [['input', 'demo-in-mic'], ['input', 'demo-in-headset']]);
  assert.deepEqual(g.gone.map((r) => [r.kind, r.id]), [['output', 'usb-dac']]);
  assert.equal(chosenDevice(devices, fx, '', null)?.id, 'demo-out-speakers');
  assert.equal(chosenDevice(devices, fx, '', 'input')?.id, 'demo-in-mic');
  assert.equal(chosenDevice(devices, fx, 'demo-in-headset', null)?.kind, 'input', 'by its id, of either kind');
  assert.equal(chosenDevice(devices, fx, 'usb-dac', null)?.connected, false);
  assert.equal(chosenDevice(devices, fx, 'nope', null), null);
  assert.equal(chosenDevice(null, null, '', null), null, 'nothing listed yet');
  assert.deepEqual(deviceGroups(null, null), { playback: [], recording: [], gone: [] });
  // Wave Link's card shows on an Elgato Wave microphone's page.
  assert.deepEqual(['Microphone (Wave:3)', 'Elgato Wave XLR', 'Wave Link Stream', 'Microphone (USB Audio Device)', 'Waveform mic'].map(isWaveMic), [true, true, true, false, false]);
});

test('a device by its id: under the kind the address says first, then the other kind; none while neither lists it', () => {
  assert.deepEqual(findRow(devices, fx, 'demo-in-mic', 'input') && [findRow(devices, fx, 'demo-in-mic', 'input')?.kind, findRow(devices, fx, 'demo-in-mic', 'input')?.row.name],
    ['input', 'Microphone (USB Audio Device)']);
  assert.equal(findRow(devices, fx, 'demo-in-mic', 'output')?.kind, 'input', 'a microphone under Outputs (an old link said no kind)');
  assert.equal(findRow(devices, fx, 'usb-dac')?.kind, 'output', 'remembered by the effects, not connected');
  assert.equal(findRow(devices, null, 'demo-out-monitor', 'input')?.kind, 'output', 'without the effects module too');
  assert.equal(findRow(devices, fx, 'nope'), null);
  assert.equal(findRow(null, null, 'demo-in-mic'), null, 'nothing listed yet');
});

test('the old addresses lead to the Audio page: Settings › Sound’s rows to Lighting and screens, the effects’ and Wave Link’s to the default microphone, the old tabs to a device’s settings or the overview', () => {
  const known = (/** @type {string} */ name) => ['home', 'audio', 'modules', 'settings'].includes(name);
  assert.deepEqual(parseHash('#/settings/sound', known), { name: 'audio', rest: ['lighting'], canonical: '#/audio/lighting' });
  assert.deepEqual(parseHash('#/settings/sound/sound-sources', known), { name: 'audio', rest: ['lighting', 'sound-sources'], canonical: '#/audio/lighting/sound-sources' });
  // The Microphone effects card's rows, and their ids alone: the default microphone under Devices.
  const mic = { name: 'audio', rest: ['devices', 'input'], canonical: '#/audio/devices/input' };
  for (const id of ['micfx', 'micfx-microphone', 'micfx-plugin', 'micfx-enabled', 'micfx-preset', 'micfx-low-cut', 'micfx-noise', 'micfx-gate', 'micfx-eq', 'micfx-compressor', 'micfx-limiter', 'micfx-gain']) {
    assert.deepEqual(parseHash(`#/settings/sound/${id}`, known), mic, id);
    assert.deepEqual(parseHash(`#/settings/${id}`, known), mic, id);
  }
  // The Wave Link card's rows: the default microphone too (a Wave one's page has the card).
  for (const id of ['wavelink-status', 'wavelink-rearm', 'wavelink-auto', 'wavelink-effects']) {
    assert.deepEqual(parseHash(`#/settings/sound/${id}`, known), mic, id);
  }
  // Modules › Effects, for a while: Devices, a device chosen by its id (decoded).
  assert.deepEqual(parseHash('#/modules/effects', known), { name: 'audio', rest: ['devices'], canonical: '#/audio/devices' });
  assert.deepEqual(parseHash('#/modules/effects/%7B0.0.1.00000000%7D.%7Babc%7D', known),
    { name: 'audio', rest: ['devices', '{0.0.1.00000000}.{abc}'], canonical: '#/audio/devices/%7B0.0.1.00000000%7D.%7Babc%7D' });
  assert.deepEqual(parseHash('#/modules/devices/effects/wave3', known), { name: 'audio', rest: ['devices', 'wave3'], canonical: '#/audio/devices/wave3' });
  // The tabs before: Outputs and Inputs to a device's settings, by their kind; Mixes and the Mixer to the overview.
  assert.deepEqual(parseHash('#/audio/inputs/wave3', known), { name: 'audio', rest: ['devices', 'input', 'wave3'], canonical: '#/audio/devices/input/wave3' });
  assert.deepEqual(parseHash('#/audio/outputs', known), { name: 'audio', rest: ['devices', 'output'], canonical: '#/audio/devices/output' });
  assert.deepEqual(parseHash('#/audio/mixes', known), { name: 'audio', rest: [], canonical: '#/audio' });
  assert.deepEqual(parseHash('#/audio/mixer', known), { name: 'audio', rest: [], canonical: '#/audio' });
  // The Audio page's own addresses stay its own.
  assert.deepEqual(parseHash('#/audio/devices/wave3', known), { name: 'audio', rest: ['devices', 'wave3'], canonical: null });
  assert.deepEqual(parseHash('#/audio/lighting/sound-sources', known), { name: 'audio', rest: ['lighting', 'sound-sources'], canonical: null });
  assert.deepEqual(parseHash('#/audio/profiles', known), { name: 'audio', rest: ['profiles'], canonical: null });
  assert.deepEqual(parseHash('#/modules/micfx', known), { name: 'modules', rest: ['micfx'], canonical: null }, 'the module’s own page stays');
  // A setting's id alone under Settings (`#/settings/sound-sources`) is the
  // Audio page's now: Settings leads it to its link (pages/settings.js).
  assert.equal(SETTINGS.find((e) => e.id === 'sound-sources')?.link, '#/audio/lighting/sound-sources');
});

test('the settings search finds the Audio page’s parts and the effects, under the Audio page, each leading to its place', () => {
  assert.deepEqual(PLACES.map((p) => [p.id, p.title, p.link]), [['audio', 'Audio', '#/audio'], ['profiles', 'Profiles', '#/profiles'], ['keyboard', 'Keybinds', '#/keyboard'], ['monitor', 'Monitor', '#/monitor'], ['modules', 'Modules', '#/modules'], ['games-page', 'Games', '#/games']]);
  const audio = SETTINGS.filter((e) => e.category === 'audio');
  assert.deepEqual(audio.map((e) => [e.id, e.title, e.link]), [
    ['audio-programs', 'Programs and stream', '#/audio'],
    ['audio-devices', 'Devices', '#/audio'],
    ['output-effects', 'Output effects', '#/audio/devices/output'],
    ['input-effects', 'Microphone effects', '#/audio/devices/input'],
    ['audio-profiles', 'Game profiles', '#/audio/profiles'],
    ...['sound', 'sound-auto-gain', 'sound-layer-inputs', 'sound-now-playing', 'sound-listening', 'sound-sources', 'sound-inputs', 'sound-app']
      .map((id) => [id, audio.find((e) => e.id === id)?.title, `#/audio/lighting/${id}`]),
  ]);
  // (The experimental drivers' switch, no part of Audio, is on the Modules page.)
  assert.ok(!SETTINGS.filter((e) => e.id !== 'experimental').some((e) => e.category === 'sound' || e.category === 'modules' || e.link.startsWith('#/settings/sound') || e.link.startsWith('#/modules')),
    'nothing under Settings › Sound or the Modules page');
  // The effects lead to the default output's and the default microphone's settings.
  for (const q of ['equaliser', 'eq', 'compressor', 'limiter', 'effects']) {
    assert.deepEqual(searchSettings(q).map((h) => [h.title, h.link]), [['Output effects', '#/audio/devices/output'], ['Microphone effects', '#/audio/devices/input']], q);
  }
  assert.deepEqual(searchSettings('noise removal').map((h) => h.link), ['#/audio/devices/input'], 'a microphone’s');
  assert.deepEqual(searchSettings('bass').map((h) => h.link), ['#/audio/devices/output'], 'an output’s');
  assert.ok(searchSettings('microphone').some((h) => h.category === 'audio'));
  assert.deepEqual(searchSettings('mixer').map((h) => h.id).slice(0, 1), ['audio-programs'], 'the old Mixer’s name finds its programs');
});

test('the search leads what was on Settings › Games to its page: automatic profiles to Profiles › Automatic, each game’s settings and Game lighting to Games', () => {
  assert.equal(searchSettings('automatic profiles')[0]?.link, '#/profiles/automatic');
  for (const q of ['chroma', 'game lighting', 'lightfx', 'lightsync']) assert.deepEqual([searchSettings(q)[0]?.title, searchSettings(q)[0]?.link], ['Game lighting', '#/games'], q);
  assert.equal(searchSettings('settings of each game')[0]?.link, '#/games');
  assert.ok(!SETTINGS.some((e) => e.category === 'games' && e.id !== 'adapters'), 'Settings › Games keeps only the adapters');
});
