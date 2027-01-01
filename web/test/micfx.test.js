import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  GATE_MODES, INPUT_STAGES, NOISE_MODES, OUTPUT_STAGES, PLUGIN_ACTIONS, clipping, clippingText, deviceOf,
  devicesOf, effectsChip, eqLimits, hostLine, inputPeak, isInstalled, limitOf, moduleOffered, maxBands, pluginActions, pluginLines, pluginNotes, pluginShown,
  bluetoothText, inputPeakDb, needsPluginAgain, serviceAction, noiseChoices, outputNotes, presetName, presetsOf, settingsAt, stageOn, stageSummary, stagesOf, undoOf, unsignedText, volumeOf, withChange,
} from '../js/lib/micfx.js';
import { SETTINGS } from '../js/pages/settings/search-index.js';

/** The four flat bands every equaliser starts from, as the service writes them. */
const FOUR = [
  { type: 'low_shelf', on: true, hz: 120.0, gain_db: 0.0, q: 0.71 },
  { type: 'peak', on: true, hz: 400.0, gain_db: 0.0, q: 1.0 },
  { type: 'peak', on: true, hz: 3000.0, gain_db: 0.0, q: 1.0 },
  { type: 'high_shelf', on: true, hz: 10000.0, gain_db: 0.0, q: 0.71 },
];

/** Clean voice, as the service writes it. */
const CLEAN = {
  input_gain: { on: true, db: 0.0, auto: true, target_db: -20.0 },
  low_cut: { on: true, hz: 80 },
  declick: { on: true, strength: 50.0 },
  noise: { mode: 'strong', reduction_db: 24.0, pause_db: 24.0, expand_db: 25.0 },
  gate: { on: false, mode: 'voice', threshold_db: -50.0, attack_ms: 2.0, hold_ms: 300.0, release_ms: 250.0, range_db: 10.0 },
  eq: { on: true, bands: FOUR },
  compressor: { on: true, threshold_db: -20.0, ratio: 2.5, attack_ms: 10.0, release_ms: 150.0, knee_db: 6.0, makeup_db: 3.0 },
  limiter: { on: true, ceiling_db: -1.0 },
};

/** Night, an output's preset, as the service writes it. */
const NIGHT = {
  pre_gain: { on: false, db: 0.0 },
  eq: { on: false, bands: FOUR },
  compressor: { on: true, threshold_db: -38.0, ratio: 4.0, attack_ms: 3.0, release_ms: 250.0, knee_db: 10.0, makeup_db: 10.0 },
  limiter: { on: true, ceiling_db: -1.0 },
  gain: { on: false, db: 0.0 },
};

/**
 * `GET /api/micfx` with the module installed, in a build without the plugin: a
 * Wave:3 listed, a USB microphone remembered; speakers listed, a headset
 * remembered.
 */
const installed = {
  installed: true,
  host: { available: false, why: 'This build of Candela has no audio plugin (a development build)', busy: false, outputs: false,
    outputs_why: 'This build of Candela has no audio plugin (a development build)', demo: false, status: null },
  microphones: [
    { id: 'line', name: 'Line In', connected: true, default: false, enabled: false, settings: CLEAN, preset: 'clean_voice', plugin: null },
    { id: 'wave3', name: 'Microphone (Wave:3)', connected: true, default: true, enabled: true, settings: CLEAN, preset: 'clean_voice', plugin: null },
    { id: 'usb', name: '', connected: false, default: false, enabled: true, settings: { ...CLEAN, gate: { ...CLEAN.gate, on: true } }, preset: null, plugin: null },
  ],
  outputs: [
    { id: 'speakers', name: 'Speakers (Realtek)', connected: true, default: true, enabled: true, settings: NIGHT, preset: 'night', plugin: null },
    { id: 'headset', name: 'Headset', connected: false, default: false, enabled: false, settings: NIGHT, preset: 'night', plugin: null },
  ],
  devices_error: null,
  presets: [{ id: 'off', name: 'Off' }, { id: 'clean_voice', name: 'Clean voice' }, { id: 'broadcast', name: 'Broadcast' }],
  output_presets: [{ id: 'flat', name: 'Flat' }, { id: 'bass_boost', name: 'Bass boost' }, { id: 'clear_voices', name: 'Clear voices' }, { id: 'night', name: 'Night' }],
  limits: {
    'gate.threshold_db': { min: -80.0, max: 0.0, step: 1.0, unit: 'dB' },
    'eq.hz': { min: 20.0, max: 20000.0, step: 1.0, unit: 'Hz' },
    'eq.gain_db': { min: -18.0, max: 18.0, step: 0.5, unit: 'dB' },
    'eq.q': { min: 0.1, max: 10.0, step: 0.01, unit: '' },
    'compressor.ratio': { min: 1.0, max: 20.0, step: 0.1, unit: ':1' },
  },
  low_cut_hz: [80, 120],
  max_bands: 10,
};

test('the Audio page offers the module only where its effects can run, or while it is on', () => {
  const linux = { installed: false, host: { available: false, why: 'Not available on Linux yet' } };
  assert.equal(moduleOffered(linux, 'linux'), false);
  assert.equal(moduleOffered({ ...linux, installed: true }, 'linux'), true, 'on already: it can be turned off');
  assert.equal(moduleOffered(linux, 'windows'), true, 'a development build on Windows still offers it');
  assert.equal(moduleOffered({ installed: false, host: { available: true } }, 'linux'), true);
});

test('the windows show the effects while the module is installed, and the status line says why they don’t run yet', () => {
  assert.equal(isInstalled(installed), true);
  assert.equal(isInstalled({ ...installed, installed: false, microphones: [], outputs: [] }), false);
  assert.equal(isInstalled(null), false);
  assert.deepEqual(hostLine(installed), { text: 'This build of Candela has no audio plugin (a development build).', kind: 'warn' });
  assert.deepEqual(hostLine({ host: { available: false, why: 'Not available on Linux yet' } }), { text: 'Not available on Linux yet.', kind: 'warn' });
  assert.deepEqual(hostLine({ host: { available: true } }), { text: 'Runs in Candela’s audio plugin on each device you add it to. Experimental.', kind: 'ok' });
  assert.equal(hostLine({}).kind, 'warn', 'an answer without a host: nothing runs');
  // The demo says so in the page's own sentence, which is translated; the
  // service's English status is not shown there.
  const demo = { host: { available: true, demo: true, outputs: true, status: 'Demo: Candela’s audio plugin is only pretended here; nothing on this PC changes' } };
  assert.deepEqual(hostLine(demo), { text: 'Demo: the audio plugin is only pretended here.', kind: 'ok' });
});

/** The plugin's state as the service gives it, with `plugin` over it. @param {Record<string, any>} plugin */
const pluginOf = (plugin) => ({
  added: false, why: null, result: null, message: null, slot: null, processing: false, passthrough: false, bypassed: false, problem: null,
  format: null, rate: null, channels: null, latency_ms: null, blocks: 0, fallbacks: 0, noise: null, last_block_ms: null, outdated: false,
  offload: false, switched_off: false, input_peak_db: null, clipping: false, ...plugin,
});

/**
 * `GET /api/micfx` on Windows with the plugin: the Wave:3 with `plugin` as
 * given, the speakers with `output` (not added unless given).
 * @param {Record<string, any>} plugin @param {Record<string, any>} [output]
 */
const windows = (plugin, output = { state: 'not_added' }) => ({
  ...installed,
  host: { available: true, why: null, busy: false, outputs: true, outputs_why: null, demo: false, status: null },
  microphones: [{ ...installed.microphones[1], plugin: pluginOf(plugin) }],
  outputs: [{ ...installed.outputs[0], plugin: pluginOf(output) }],
});

/** What the window says and offers for the first device of a kind in `v`. @param {any} v @param {'input' | 'output'} [kind] */
const said = (v, kind = 'input') => {
  const p = devicesOf(v, kind)[0].plugin;
  return { lines: pluginLines(v, p, kind).map((l) => `${l.kind}: ${l.text}`), actions: pluginActions(v, p), notes: pluginNotes(v, p, kind) };
};

test('the plugin: only where the service can run it, and only for a device it says how it stands on', () => {
  for (const v of [installed, { ...windows({ state: 'running' }), host: { available: false, why: 'Not available on Linux yet' } }]) {
    assert.equal(pluginShown(v, devicesOf(v, 'input')[0].plugin), false);
    assert.deepEqual(said(v), { lines: [], actions: [], notes: [] });
  }
  assert.equal(devicesOf(installed, 'input')[0].plugin, null, 'none in the answer: none');
  const v = windows({ state: 'not_added' });
  assert.equal(pluginShown(v, devicesOf(v, 'input')[0].plugin), true);
  assert.equal(pluginShown(v, null), false, 'a device that isn’t Windows’');
  assert.deepEqual(said(v), {
    lines: [': Not on this device yet.'],
    actions: ['add'],
    notes: ['Where Voice Clarity or Windows Studio Effects are on for this microphone (Windows 11), they most likely take the place of audio '
      + 'plugins like Candela’s: turn them off in Windows’ sound settings if the effects don’t come through.'],
  });
  assert.deepEqual(Object.values(PLUGIN_ACTIONS).map((a) => a.label), ['Use on this device', 'Remove from this device', 'Allow unsigned audio plugins', 'Renew']);
  assert.deepEqual(['add', 'remove', 'allow_unsigned', 'renew'].map((a) => serviceAction(/** @type {any} */ (a))), ['add', 'remove', 'allow_unsigned', 'add'], 'Renew is the service’s add');
  // Voice Clarity linked to this microphone: said for it, with what to do.
  const pack = windows({ state: 'not_added', effect_pack: true });
  assert.deepEqual(said(pack).notes, ['Windows’ Voice Clarity is available on this microphone. While it is on, it most likely takes the place '
    + 'of audio plugins like Candela’s: turn Voice Clarity off for this microphone in Windows’ sound settings if the effects don’t come through.']);
});

test('a microphone whose sound arrives clipped: the warning, and how loud it arrives', () => {
  const v = windows({ state: 'running', added: true, processing: true, input_peak_db: -0.04, clipping: true });
  const p = devicesOf(v, 'input')[0].plugin;
  assert.equal(clipping(v, p), true);
  assert.match(clippingText(), /^Your microphone is clipping before Candela: turn its level down in Windows/);
  assert.equal(inputPeak(v, p), 'Arrives peaking at 0.0 dB');
  const fine = windows({ state: 'running', added: true, processing: true, input_peak_db: -14.26, clipping: false });
  const q = devicesOf(fine, 'input')[0].plugin;
  assert.equal(clipping(fine, q), false);
  assert.equal(inputPeak(fine, q), 'Arrives peaking at −14.3 dB');
  // No app records, an older plugin, an output: nothing to say.
  const idle = windows({ state: 'running', added: true, processing: false, input_peak_db: -14 });
  assert.equal(inputPeak(idle, devicesOf(idle, 'input')[0].plugin), '');
  const older = windows({ state: 'running', added: true, processing: true });
  assert.equal(inputPeak(older, devicesOf(older, 'input')[0].plugin), '');
  assert.equal(clipping(older, devicesOf(older, 'input')[0].plugin), false);
  assert.equal(clipping(v, p, 'output'), false);
  assert.equal(clipping(installed, null), false);
  // It isn't one of the plugin's lines: the window shows it on its own.
  assert.ok(pluginLines(v, p).every((l) => !l.text.includes('clipping')));
});

test('the plugin on a microphone: running, what it reports, and the raw sound in the stream slot', () => {
  const running = said(windows({ state: 'running', added: true, slot: 'endpoint', processing: true, latency_ms: 21.33, noise: 'strong' }));
  assert.deepEqual(running.lines, ['ok: Running: apps that record from this device get the effects.', ': Adds 21.3 ms of delay.']);
  assert.deepEqual(running.actions, ['remove']);
  assert.equal(running.notes.length, 1, 'the endpoint slot gets the raw sound too');
  const idle = said(windows({ state: 'running', added: true, slot: 'stream', fallbacks: 3, noise: 'wrong_rate', problem: 'the settings couldn’t be read' }));
  assert.deepEqual(idle.lines, [
    'ok: On this device. The effects start when an app records from it.',
    'warn: The settings couldn’t be read.',
    'warn: 3 blocks of sound went out without the effects, which weren’t ready in time.',
    'warn: Noise removal is skipped: it needs the microphone at 48 kHz (Windows’ sound settings, the microphone’s format).',
  ]);
  assert.deepEqual(idle.notes.slice(1), ['Apps that ask Windows for this microphone’s raw, unprocessed sound get it without the effects.']);
  const one = said(windows({ state: 'running', added: true, fallbacks: 1 }));
  assert.match(one.lines[1], /^warn: 1 block of sound went out/);
  const through = said(windows({ state: 'running', added: true, processing: true, passthrough: true, problem: 'the effects failed' }));
  assert.deepEqual(through.lines, ['warn: The plugin passes the sound through untouched: the effects failed.']);
  // After an update, the older version runs until it is renewed.
  const older = said(windows({ state: 'running', added: true, outdated: true }));
  assert.deepEqual(older.lines.slice(1), ['warn: An older version of Candela’s plugin runs here: “Renew” puts this version’s on every device that has it.']);
  assert.deepEqual(older.actions, ['renew', 'remove']);
  // Nothing from it since Windows started: ready, as while no app records; no fault.
  const fresh = said(windows({ state: 'not_loaded', added: true, cause: 'not_reported', why: 'Nothing from Candela’s plugin since Windows started; it reports once an app records from this microphone' }));
  assert.deepEqual(fresh.lines, ['ok: On this device. The effects start when an app records from it.']);
  assert.deepEqual(fresh.actions, ['remove']);
  // A Bluetooth microphone at another rate: no advice to set 48 kHz, which Windows doesn't offer there.
  const v = windows({ state: 'running', added: true, noise: 'wrong_rate' });
  const p = devicesOf(v, 'input')[0].plugin;
  assert.deepEqual(pluginLines(v, p, 'input', true).map((l) => `${l.kind}: ${l.text}`), [
    'ok: On this device. The effects start when an app records from it.',
    'warn: Noise removal can’t run on this Bluetooth microphone: Windows hands its sound over at a lower rate than the 48 kHz it needs.',
  ]);
  assert.ok(!bluetoothText().includes('Settings'));
});

test('the plugin kept out: why in plain words, and what can be done', () => {
  const gone = said(windows({ state: 'not_loaded', added: true, why: 'Windows took Candela’s plugin off this microphone (a driver or Windows update does that); add it again' }));
  assert.deepEqual(gone.lines, ['warn: Windows took Candela’s plugin off this microphone (a driver or Windows update does that); add it again.']);
  assert.deepEqual(gone.actions, ['add', 'remove']);
  // Windows' protected audio: the button that allows unsigned plugins first, and
  // trying again without it.
  const blocked = said(windows({ state: 'blocked', result: 'blocked', message: 'Windows’ protected audio kept Candela’s unsigned plugin from loading' }));
  assert.deepEqual(blocked.lines, ['warn: Windows’ protected audio kept Candela’s plugin from loading on this device.']);
  assert.deepEqual(blocked.actions, ['allow_unsigned', 'add']);
  assert.match(unsignedText(), /only audio plugins that Microsoft has certified/);
  assert.match(unsignedText(), /unsigned ones like Candela’s load/);
  assert.match(unsignedText(), /copy-protected playback may behave differently/);
  assert.match(unsignedText(), /puts it back as it was when you remove its effects from the last device/);
  // Refused, with the service's reason; a removal that didn't finish says so on
  // the device it is still on.
  const refused = said(windows({ state: 'refused', result: 'equalizer_apo', message: 'Equalizer APO is installed on this microphone; Candela doesn’t add its plugin next to it' }));
  assert.deepEqual(refused.lines, ['warn: Equalizer APO is installed on this microphone; Candela doesn’t add its plugin next to it.']);
  assert.deepEqual(refused.actions, ['add']);
  const half = said(windows({ state: 'running', added: true, result: 'failed', message: 'Something failed on the way' }));
  assert.deepEqual(half.lines, ['ok: On this device. The effects start when an app records from it.', 'warn: Something failed on the way.']);
});

test('an output on Windows: the plugin in plain words, what skips the effects, and the way back to the sound', () => {
  /** What the window says and offers for the speakers with the plugin `output`. @param {Record<string, any>} output */
  const out = (output) => said(windows({ state: 'not_added' }, output), 'output');
  assert.deepEqual(out({ state: 'not_added' }), { lines: [': Not on this device yet.'], actions: ['add'], notes: outputNotes() });
  // What skips the effects, and how to get the sound back without Candela.
  assert.match(outputNotes()[0], /exclusive mode/);
  assert.match(outputNotes()[0], /Dolby or DTS sound sent on as it is to a receiver/);
  assert.match(outputNotes()[1], /Turn “Effects on this device” off first/);
  assert.match(outputNotes()[1], /turn the output’s “Audio enhancements” off in Windows’ sound settings: the sound comes back without Candela/);
  // Running: what apps play gets the effects, at the format it took; no delay,
  // and a microphone's noise words never show.
  const running = out({ state: 'running', added: true, slot: 'endpoint', processing: true, format: 'float32', rate: 48000, channels: 2, noise: 'wrong_rate' });
  assert.deepEqual(running.lines, ['ok: Running: what apps play on this device gets the effects.', ': Takes the sound at 48 kHz, 2 channels.']);
  assert.deepEqual(running.actions, ['remove']);
  assert.deepEqual(out({ state: 'running', added: true, rate: 44100, channels: 1 }).lines.slice(1), [': Takes the sound at 44.1 kHz, 1 channel.']);
  // Its effects off: the plugin passes the sound on, as it should.
  const bypassed = out({ state: 'running', added: true, processing: true, bypassed: true });
  assert.deepEqual(bypassed.lines, ['ok: On this device, with its effects off: the plugin passes the sound on untouched.']);
  // A fault: passed on untouched, said so.
  const faults = out({ state: 'running', added: true, processing: true, fallbacks: 2 });
  assert.deepEqual(faults.lines.slice(1), ['warn: 2 blocks of sound went out without the effects, passed on untouched.']);
  // Offloaded playback, and the stream slot, where each app gets its own.
  const offload = out({ state: 'not_added', offload: true });
  assert.deepEqual(offload.notes.slice(2), ['This output’s driver can hand some apps’ playback to the hardware (offload); that sound skips Candela’s effects.']);
  const stream = out({ state: 'running', added: true, slot: 'stream' });
  assert.equal(stream.notes.length, 3);
  assert.match(stream.notes[2], /two loud apps together can pass the ceiling, and apps that ask for raw sound skip the effects/);
  // Moved by a driver update, or its "Audio enhancements" off: the service's
  // words, and adding again.
  const moved = out({ state: 'not_loaded', added: true, why: 'Something moved Candela’s plugin from its place among this output’s effects (a driver update or another program); add it again' });
  assert.deepEqual(moved.lines, ['warn: Something moved Candela’s plugin from its place among this output’s effects (a driver update or another program); add it again.']);
  assert.deepEqual(moved.actions, ['add', 'remove']);
  // Refused, naming the other program; or set to a coded format.
  const addOn = out({ state: 'refused', result: 'add_on', message: 'Sound Widener’s audio effects are on this output; Candela doesn’t add its plugin next to another program’s' });
  assert.deepEqual(addOn.lines, ['warn: Sound Widener’s audio effects are on this output; Candela doesn’t add its plugin next to another program’s.']);
  assert.deepEqual(addOn.actions, ['add']);
  // The demo's pretended plugin: the same words.
  const demo = {
    ...installed,
    host: { available: true, why: null, busy: false, outputs: true, outputs_why: null, demo: true, status: 'Demo' },
    outputs: [{ ...installed.outputs[0], plugin: pluginOf({ state: 'running', added: true, slot: 'endpoint', processing: true }) }],
  };
  assert.deepEqual(said(demo, 'output'), { lines: ['ok: Running: what apps play on this device gets the effects.'], actions: ['remove'], notes: outputNotes() });
  const idle = { ...demo, outputs: [{ ...demo.outputs[0], plugin: { ...demo.outputs[0].plugin, processing: false, noise: 'wrong_rate' } }] };
  assert.deepEqual(said(idle, 'output').lines, ['ok: On this device. The effects start when an app plays on it.'], 'a microphone’s noise words never show for an output');
});

test('the devices of each kind: named, the ones not connected said so, in the service’s order', () => {
  const mics = devicesOf(installed, 'input');
  assert.deepEqual(mics.map((m) => m.label), ['Line In', 'Microphone (Wave:3)', 'usb (not connected)']);
  assert.deepEqual(mics.map((m) => [m.connected, m.default, m.enabled, m.preset]), [[true, false, false, 'clean_voice'], [true, true, true, 'clean_voice'], [false, false, true, null]]);
  const outs = devicesOf(installed, 'output');
  assert.deepEqual(outs.map((m) => [m.id, m.label, m.default, m.enabled, m.preset]), [['speakers', 'Speakers (Realtek)', true, true, 'night'], ['headset', 'Headset (not connected)', false, false, 'night']]);
  assert.equal(deviceOf(installed, 'output', 'headset')?.name, 'Headset');
  assert.equal(deviceOf(installed, 'input', 'headset'), null, 'each kind has its own devices');
  assert.deepEqual(devicesOf({ microphones: [{ id: 'x' }, null, 'mic'] }, 'input'), [], 'without settings: left out');
  assert.deepEqual(devicesOf({ microphones: installed.microphones }, 'output'), [], 'an older service lists no outputs');
});

test('each row’s chip: whether the effects run, are off, wait for the plugin, are kept out, or can’t run here', () => {
  const chip = (/** @type {any} */ v, /** @type {'input' | 'output'} */ kind, /** @type {string} */ id) => effectsChip(v, kind, deviceOf(v, kind, id));
  assert.equal(chip({ ...installed, installed: false }, 'input', 'wave3'), null, 'no module: no chip');
  assert.equal(effectsChip(installed, 'input', null), null, 'a device the effects don’t know');
  assert.deepEqual(chip(installed, 'input', 'wave3'), { state: 'unavailable', text: 'Not available here', tone: '' }, 'a development build, or Linux');
  assert.deepEqual(chip(windows({ state: 'not_added' }), 'output', 'speakers'), { state: 'no_plugin', text: 'Plugin not installed', tone: 'warn' }, 'outputs take it too');
  assert.deepEqual(chip(windows({ state: 'not_added' }, { state: 'running', added: true }), 'output', 'speakers'), { state: 'on', text: 'On', tone: 'ok' });
  const enhancements = windows({ state: 'not_added' }, { state: 'not_loaded', added: true, switched_off: true });
  assert.deepEqual(chip(enhancements, 'output', 'speakers'), { state: 'enhancements_off', text: 'Enhancements off', tone: 'warn' }, 'Windows runs none of its effects');
  assert.deepEqual(chip(windows({ state: 'not_added' }), 'input', 'wave3'), { state: 'no_plugin', text: 'Plugin not installed', tone: 'warn' });
  assert.deepEqual(chip(windows({ state: 'running', added: true }), 'input', 'wave3'), { state: 'on', text: 'On', tone: 'ok' });
  assert.deepEqual(chip(windows({ state: 'blocked' }), 'input', 'wave3'), { state: 'blocked', text: 'Blocked by Windows', tone: 'warn' });
  assert.deepEqual(chip(windows({ state: 'not_loaded', added: true }), 'input', 'wave3'), { state: 'blocked', text: 'Blocked by Windows', tone: 'warn' }, 'an older service that doesn’t say why');
  const off = withChange(windows({ state: 'running', added: true }), 'input', 'wave3', { enabled: false });
  assert.deepEqual(chip(off, 'input', 'wave3'), { state: 'off', text: 'Off', tone: '' });
  // Nothing since Windows started is so after every start until a program
  // records: On, never Blocked.
  assert.deepEqual(chip(windows({ state: 'not_loaded', added: true, cause: 'not_reported' }), 'input', 'wave3'), { state: 'on', text: 'On', tone: 'ok' });
  // Windows took the plugin off: it isn't on the device.
  assert.deepEqual(chip(windows({ state: 'not_loaded', added: true, cause: 'removed' }), 'input', 'wave3'), { state: 'no_plugin', text: 'Plugin not installed', tone: 'warn' });
  // What runs but isn't heard as set: each said in amber, never green.
  const state = (/** @type {Record<string, any>} */ p, extra = {}) => chip({ ...windows(p), microphones: [{ ...windows(p).microphones[0], ...extra }] }, 'input', 'wave3');
  assert.deepEqual(state({ state: 'running', added: true, processing: true, passthrough: true }), { state: 'passthrough', text: 'Sound untouched', tone: 'warn' });
  assert.deepEqual(state({ state: 'running', added: true, noise_health: { state: 'not_working', problem: 'load_failed' } }), { state: 'noise_failed', text: 'Noise removal not working', tone: 'warn' });
  assert.deepEqual(state({ state: 'running', added: true, noise: 'wrong_rate' })?.state, 'noise_failed');
  assert.deepEqual(state({ state: 'running', added: true, outdated: true }), { state: 'outdated', text: 'Older version', tone: 'warn' });
  // Muted in Windows: first of all, also with the effects off; a mute that isn't known says nothing.
  assert.deepEqual(state({ state: 'running', added: true, outdated: true }, { muted: true }), { state: 'muted', text: 'Muted in Windows', tone: 'warn' });
  assert.deepEqual(state({ state: 'not_added' }, { muted: true, enabled: false })?.state, 'muted');
  assert.deepEqual(state({ state: 'running', added: true }, { muted: null })?.state, 'on');
  // Muted by Hold to talk while its key is up: meant so, no fault; with the key down, as ever.
  assert.deepEqual(state({ state: 'running', added: true }, { muted: true, hold_to_talk: true }), { state: 'held', text: 'Hold to talk', tone: '' });
  assert.deepEqual(state({ state: 'running', added: true }, { muted: false, hold_to_talk: true })?.state, 'on');
  // Worst first: the plugin not on the device before what it would do there.
  assert.deepEqual(state({ state: 'not_loaded', added: true, cause: 'removed', outdated: true, switched_off: true })?.state, 'enhancements_off');
  assert.deepEqual(state({ state: 'running', added: true, passthrough: true, outdated: true })?.state, 'passthrough');
  // With the effects off, what keeps the plugin out doesn't matter yet.
  assert.deepEqual(state({ state: 'blocked' }, { enabled: false })?.state, 'off');
  // A device's mute and Bluetooth, as the service says them.
  const read = devicesOf({ ...installed, microphones: [{ ...installed.microphones[1], muted: true, bluetooth: true }, { ...installed.microphones[0], muted: 'yes' }] }, 'input');
  assert.deepEqual(read.map((d) => [d.muted, d.bluetooth]), [[true, true], [null, false]]);
  const demo = { ...installed, host: { available: true, outputs: true, demo: true }, outputs: [{ ...installed.outputs[0], plugin: { state: 'running', added: true } }] };
  assert.deepEqual(chip(demo, 'output', 'speakers'), { state: 'on', text: 'On', tone: 'ok' }, 'where outputs take the plugin');
});

test('the devices of a kind, in the service’s order (the Audio page puts the default one first)', () => {
  assert.deepEqual(devicesOf(installed, 'input').map((m) => m.id), ['line', 'wave3', 'usb']);
  assert.deepEqual(devicesOf(installed, 'output').map((m) => [m.id, m.label]), [['speakers', 'Speakers (Realtek)'], ['headset', 'Headset (not connected)']]);
  assert.deepEqual(devicesOf(null, 'output'), []);
});

test('each value has its limits and unit; the equaliser’s editor gets a band’s', () => {
  assert.deepEqual(limitOf(installed, 'gate.threshold_db'), { min: -80, max: 0, step: 1, unit: 'dB' });
  assert.deepEqual(limitOf(installed, 'compressor.ratio'), { min: 1, max: 20, step: 0.1, unit: ':1' });
  assert.deepEqual(limitOf(installed, 'gain.db'), { min: 0, max: 1, step: 0, unit: '' }, 'not said: the slider’s own');
  assert.deepEqual(eqLimits(installed), { hz: { min: 20, max: 20000, step: 1 }, gain: { min: -18, max: 18, step: 0.5 }, q: { min: 0.1, max: 10, step: 0.01 } });
  assert.deepEqual(eqLimits({ limits: { 'eq.q': { min: 0.2, max: 5 } } }), { q: { min: 0.2, max: 5, step: 0 } }, 'an older service: the editor’s own for the rest');
  // An output's own: the plugin's clamps for the gain and the bands.
  const outputs = { ...installed, output_limits: { ...installed.limits, 'eq.gain_db': { min: -12, max: 12, step: 0.5, unit: 'dB' }, 'gain.db': { min: -30, max: 12, step: 0.5, unit: 'dB' } } };
  assert.deepEqual(limitOf(outputs, 'gain.db', 'output'), { min: -30, max: 12, step: 0.5, unit: 'dB' });
  assert.deepEqual(limitOf(outputs, 'gain.db'), { min: 0, max: 1, step: 0, unit: '' }, 'a microphone’s are its own');
  assert.deepEqual(eqLimits(outputs, 'output').gain, { min: -12, max: 12, step: 0.5 });
  assert.deepEqual(eqLimits(outputs, 'input').gain, { min: -18, max: 18, step: 0.5 });
  assert.deepEqual(eqLimits(installed, 'output'), eqLimits(installed), 'an older service: a microphone’s for both');
  assert.equal(maxBands(installed), 10);
  assert.equal(maxBands({}), 10);
  assert.equal(maxBands({ max_bands: 6 }), 6);
});

/**
 * Every number of `settings` but those with controls of their own (the low
 * cut's corner, the equaliser's bands), as `stage.value`.
 * @param {any} settings
 */
const numbersOf = (settings) => {
  /** @type {string[]} */
  const out = [];
  for (const [stage, values] of Object.entries(settings)) {
    if (stage === 'eq') continue;
    for (const [k, v] of Object.entries(/** @type {Record<string, unknown>} */ (values))) {
      if (typeof v === 'number' && !(stage === 'low_cut' && k === 'hz')) out.push(`${stage}.${k}`);
    }
  }
  return out.sort();
};

test('the chains run in their order, with the words of the window, and every value has its slider', () => {
  assert.deepEqual(INPUT_STAGES.map((s) => s.title), ['Input gain', 'Low cut', 'Click removal', 'Noise removal', 'Noise gate', 'Equaliser', 'Compressor', 'Limiter']);
  assert.deepEqual(INPUT_STAGES.map((s) => s.key), Object.keys(CLEAN));
  assert.deepEqual(OUTPUT_STAGES.map((s) => s.title), ['Before the equaliser', 'Equaliser', 'Compressor', 'Limiter', 'Output gain']);
  assert.deepEqual(OUTPUT_STAGES.map((s) => s.key), Object.keys(NIGHT));
  assert.equal(stagesOf('output'), OUTPUT_STAGES);
  const older = Object.fromEntries(Object.entries(NIGHT).filter(([k]) => k !== 'pre_gain'));
  assert.deepEqual(stagesOf('output', older).map((st) => st.key), ['eq', 'compressor', 'limiter', 'gain'], 'an older service: no gain before the equaliser');
  assert.equal(stagesOf('input'), INPUT_STAGES);
  assert.match(INPUT_STAGES[3].text, /Light \(RNNoise\): little CPU\. Strong: better, more CPU\./);
  assert.deepEqual(NOISE_MODES.map((m) => m.value), ['off', 'light', 'strong']);
  assert.deepEqual(GATE_MODES.map((m) => m.value), ['voice', 'level']);
  for (const [stages, settings] of /** @type {const} */ ([[INPUT_STAGES, CLEAN], [OUTPUT_STAGES, NIGHT]])) {
    const sliders = stages.flatMap((st) => st.values.map((v) => `${st.key}.${v.key}`)).sort();
    // The automatic level's target is the Volume's, with its Auto (effects.js).
    assert.deepEqual(sliders, numbersOf(settings).filter((k) => k !== 'input_gain.target_db'));
    for (const st of stages) for (const v of st.values) assert.equal(v.limit, `${st.key}.${v.key}`, 'a value’s limits are at its own place');
    assert.equal(new Set(stages.map((s) => s.id)).size, stages.length, 'every row has an id of its own');
  }
  // The Audio page's devices are in the settings search, and the effects with them: the default output's and microphone's.
  const audio = new Map(SETTINGS.filter((s) => s.category === 'audio').map((s) => [s.id, s.link]));
  assert.equal(audio.get('audio-devices'), '#/audio');
  assert.equal(audio.get('output-effects'), '#/audio/devices/output');
  assert.equal(audio.get('input-effects'), '#/audio/devices/input');
  assert.deepEqual(SETTINGS.filter((s) => s.link.startsWith('#/modules')).map((s) => s.id), ['experimental'], 'none of them on the Modules page');
});

test('a change sends only the value changed, at its place; the bands as a whole', () => {
  assert.deepEqual(settingsAt(['gate', 'threshold_db'], -40), { gate: { threshold_db: -40 } });
  assert.deepEqual(settingsAt(['eq', 'bands'], FOUR.slice(0, 1)), { eq: { bands: [FOUR[0]] } });
  assert.deepEqual(settingsAt(['low_cut', 'on'], false), { low_cut: { on: false } });
});

test('a stage is on by its switch; noise removal by its choice; each kind has its presets', () => {
  assert.equal(stageOn(CLEAN, 'gate'), false, 'off in Clean voice');
  assert.equal(stageOn({ ...CLEAN, gate: { ...CLEAN.gate, on: true } }, 'gate'), true);
  assert.equal(stageOn(CLEAN, 'declick'), true);
  assert.equal(stageOn(CLEAN, 'input_gain'), true);
  assert.equal(stageOn(CLEAN, 'noise'), true);
  assert.equal(stageOn({ ...CLEAN, noise: { mode: 'off', reduction_db: 24 } }, 'noise'), false);
  assert.equal(stageOn(NIGHT, 'eq'), false);
  assert.equal(stageOn(null, 'gain'), false);
  assert.deepEqual(presetsOf(installed, 'input').map((p) => p.id), ['off', 'clean_voice', 'broadcast']);
  assert.deepEqual(presetsOf(installed, 'output').map((p) => p.name), ['Flat', 'Bass boost', 'Clear voices', 'Night']);
  assert.deepEqual(presetsOf({ presets: installed.presets }, 'output'), [], 'an older service has none for outputs');
  assert.equal(presetName(installed, 'input', 'broadcast'), 'Broadcast');
  assert.equal(presetName(installed, 'output', 'night'), 'Night');
  assert.equal(presetName(installed, 'output', 'broadcast'), 'Custom', 'a microphone’s preset isn’t an output’s');
  assert.equal(presetName(installed, 'input', null), 'Custom');
});

test('a change shows at once: the switch, the preset chosen, the values changed, on the device of its kind', () => {
  const on = withChange(installed, 'input', 'line', { enabled: true });
  assert.deepEqual(devicesOf(on, 'input').map((m) => m.enabled), [true, true, true]);
  assert.equal(installed.microphones[0].enabled, false, 'the answer itself stays as it came');
  assert.equal(on.outputs, installed.outputs, 'the other kind stays as it came');
  const preset = devicesOf(withChange(installed, 'input', 'wave3', { preset: 'broadcast' }), 'input')[1];
  assert.deepEqual([preset.preset, preset.settings], ['broadcast', CLEAN], 'the preset’s values come with the answer');
  const value = devicesOf(withChange(installed, 'input', 'wave3', { settings: { gate: { threshold_db: -40 } } }), 'input')[1];
  assert.equal(value.preset, null);
  assert.deepEqual(value.settings.gate, { ...CLEAN.gate, threshold_db: -40 });
  assert.deepEqual(value.settings.eq, CLEAN.eq);
  // The bands replace those there, as the service does: one band left is one band.
  const one = [{ type: 'high_cut', on: true, hz: 9000, gain_db: 0, q: 0.71 }];
  const out = devicesOf(withChange(installed, 'output', 'speakers', { settings: { eq: { bands: one } } }), 'output')[0];
  assert.deepEqual(out.settings.eq, { on: false, bands: one });
  assert.equal(out.preset, null);
  assert.deepEqual(devicesOf(withChange(installed, 'output', 'headset', { enabled: true }), 'output').map((o) => o.enabled), [true, true]);
  assert.equal(withChange(null, 'input', 'wave3', { enabled: true }), null);
});

test('each stage of the chain says how it is set on its button: Off, or its main values in a few words', () => {
  const v = { limits: {
    'input_gain.db': { min: -20, max: 30, step: 0.5, unit: 'dB' }, 'declick.strength': { min: 0, max: 100, step: 1, unit: '%' },
    'compressor.threshold_db': { min: -60, max: 0, step: 1, unit: 'dB' }, 'compressor.ratio': { min: 1, max: 20, step: 0.1, unit: ':1' },
    'limiter.ceiling_db': { min: -12, max: 0, step: 0.1, unit: 'dB' },
  } };
  const s = {
    input_gain: { on: true, db: 6 }, low_cut: { on: true, hz: 120 }, declick: { on: true, strength: 50 }, noise: { mode: 'light' },
    gate: { on: false, mode: 'voice' }, eq: { on: true, bands: [{}, {}, {}] }, compressor: { on: true, threshold_db: -18, ratio: 3 },
    limiter: { on: true, ceiling_db: -1 },
  };
  assert.deepEqual(INPUT_STAGES.map((st) => stageSummary(v, 'input', s, st)), ['+6 dB', '120 Hz', '50 %', 'Light', 'Off', '3 bands', '−18 dB, 3:1', '−1 dB']);
  assert.equal(stageSummary(v, 'input', { ...s, eq: { on: true, bands: [{}] } }, INPUT_STAGES[5]), '1 band');
  assert.equal(stageSummary(v, 'input', { ...s, gate: { on: true, mode: 'level' } }, INPUT_STAGES[4]), 'Level');
  assert.equal(stageSummary(v, 'input', { ...s, input_gain: { on: true, db: 0 } }, INPUT_STAGES[0]), '0 dB');
  assert.equal(stageSummary(v, 'input', {}, INPUT_STAGES[0]), 'Off', 'nothing set: off');
});

test('the volume as one control: with Auto on how loud the voice comes out, else the gain set, in their limits; the gain it runs now', () => {
  const v = { ...installed, limits: { ...installed.limits, 'input_gain.db': { min: -24, max: 36, step: 0.5, unit: 'dB' },
    'input_gain.target_db': { min: -36, max: -10, step: 1, unit: 'dB' } }, output_limits: { 'gain.db': { min: -30, max: 12, step: 0.5, unit: 'dB' } } };
  const auto = volumeOf(v, 'input', { ...CLEAN, input_gain: { on: true, db: 0, auto: true, target_db: -18 } }, { input_gain_db: 11.5 });
  assert.deepEqual(auto, { stage: 'input_gain', key: 'target_db', value: -18, on: true, auto: true, now: 11.5, limit: { min: -36, max: -10, step: 1, unit: 'dB' } });
  const hand = volumeOf(v, 'input', { ...CLEAN, input_gain: { on: true, db: 6, auto: false, target_db: -18 } }, { input_gain_db: null });
  assert.deepEqual(hand, { stage: 'input_gain', key: 'db', value: 6, on: true, auto: false, now: null, limit: { min: -24, max: 36, step: 0.5, unit: 'dB' } });
  // An older service: no Auto, the gain by hand within ±24 dB without limits.
  assert.equal(volumeOf(v, 'input', { ...CLEAN, input_gain: { on: true, db: 6 } }).auto, null);
  assert.deepEqual(volumeOf({}, 'input', {}).limit, { min: -24, max: 24, step: 0.5, unit: 'dB' }, 'without limits: ±24 dB');
  assert.deepEqual(volumeOf({}, 'input', { input_gain: { auto: true } }).limit, { min: -36, max: -10, step: 1, unit: 'dB' });
  assert.equal(volumeOf({}, 'input', { input_gain: { auto: true } }).value, -20, 'the service’s first target');
  // An output: its gain; no Auto, no gain now.
  const out = volumeOf(v, 'output', NIGHT, { input_gain_db: 3 });
  assert.deepEqual([out.stage, out.key, out.auto, out.now, out.limit], ['gain', 'db', null, null, { min: -30, max: 12, step: 0.5, unit: 'dB' }]);
  assert.equal(stageSummary(v, 'input', { ...CLEAN, input_gain: { on: true, db: 0, auto: true, target_db: -18 } }, INPUT_STAGES[0]), 'Auto −18 dB');
});

test('Undo puts back only what a change touched and nothing changed since', () => {
  const before = { noise: { mode: 'strong', reduction_db: 24, pause_db: 24 }, gate: { on: false, threshold_db: -50 }, eq: { bands: [1, 2] } };
  const after = { noise: { mode: 'strong', reduction_db: 40, pause_db: 40 }, gate: { on: true, threshold_db: -40 }, eq: { bands: [1, 2, 3] } };
  assert.deepEqual(undoOf(before, after, after), { noise: { reduction_db: 24, pause_db: 24 }, gate: { on: false, threshold_db: -50 }, eq: { bands: [1, 2] } });
  // The gate's threshold and the reduction were changed again since: they stay.
  const now = { ...after, noise: { ...after.noise, reduction_db: 30 }, gate: { on: true, threshold_db: -30 } };
  assert.deepEqual(undoOf(before, after, now), { noise: { pause_db: 24 }, gate: { on: false }, eq: { bands: [1, 2] } });
  assert.equal(undoOf(before, before, before), null, 'nothing changed');
  assert.equal(undoOf({ a: { b: 1 } }, { a: { b: 2 } }, { a: { b: 3 } }), null, 'all changed again since');
});

test('a device whose effects are kept but whose plugin is gone (a new id from Windows) is told apart', () => {
  const v = { host: { available: true, demo: false } };
  const dev = { enabled: true, connected: true, plugin: { state: 'not_added', added: false } };
  assert.equal(needsPluginAgain(v, dev), true);
  assert.equal(needsPluginAgain(v, { ...dev, enabled: false }), false, 'effects off: nothing to miss');
  assert.equal(needsPluginAgain(v, { ...dev, plugin: { state: 'running', added: true } }), false);
  assert.equal(needsPluginAgain({ host: { available: true, demo: true } }, dev), false, 'the demo');
  assert.equal(needsPluginAgain({ host: { available: false } }, dev), false, 'where it can’t run');
});

test('a game profile’s preset on a device and a change that ends it', () => {
  const v = { microphones: [{ id: 'a', name: 'Mic', settings: CLEAN, profile_preset: 'broadcast' }] };
  assert.equal(devicesOf(v, 'input')[0].profile, 'broadcast');
  assert.equal(devicesOf({ microphones: [{ id: 'a', settings: CLEAN }] }, 'input')[0].profile, null, 'an older service');
  assert.equal(withChange(v, 'input', 'a', { enabled: true }).microphones[0].profile_preset, null);
  const strengths = { ...v, noise_strengths: [{ id: 'high', mode: 'strong', reduction_db: 40, pause_db: 40 }] };
  assert.deepEqual(withChange(strengths, 'input', 'a', { noise_strength: 'high' }).microphones[0].settings.noise, { ...CLEAN.noise, mode: 'strong', reduction_db: 40, pause_db: 40 });
});

test('noise removal as one control: the service’s strengths (and any it adds), Custom when none fits; the models without strengths', () => {
  const strengths = [{ id: 'off', name: 'Off', mode: 'off' }, { id: 'low', name: 'Low', mode: 'light', reduction_db: 12 },
    { id: 'medium', name: 'Medium', mode: 'strong', reduction_db: 18 }, { id: 'high', name: 'High', mode: 'strong', reduction_db: 30 },
    { id: 'max', name: 'Maximum', mode: 'strong', reduction_db: 45 }];
  const with_ = (/** @type {string} */ now) => ({ ...installed, noise_strengths: strengths,
    microphones: installed.microphones.map((m) => (m.id === 'wave3' ? { ...m, noise_strength: now } : m)) });
  assert.deepEqual(noiseChoices(with_('high'), 'wave3'), { strengths: true, value: 'high',
    options: [{ value: 'off', label: 'Off' }, { value: 'low', label: 'Low' }, { value: 'medium', label: 'Medium' }, { value: 'high', label: 'High' }, { value: 'max', label: 'Maximum' }] });
  assert.deepEqual(noiseChoices(with_('custom'), 'wave3').options.at(-1), { value: 'custom', label: 'Custom', disabled: true });
  assert.deepEqual(noiseChoices(installed, 'wave3'), { strengths: false, value: 'strong',
    options: [{ value: 'off', label: 'Off' }, { value: 'light', label: 'Light' }, { value: 'strong', label: 'Strong' }] });
});

test('a stage a newer service adds shows in the chain with its switch and the values it has limits for', () => {
  const v = { ...installed, limits: { ...installed.limits, 'auto_gain.target_db': { min: -30, max: -6, step: 1, unit: 'dB' },
    'expander.ratio': { min: 1, max: 4, step: 0.1, unit: ':1' } } };
  const settings = { ...CLEAN, auto_gain: { on: true, target_db: -18, speed: 'slow' }, expander: { on: false, ratio: 2 }, odd: { level: 3 } };
  const stages = stagesOf('input', settings, v);
  assert.deepEqual(stages.map((s) => s.key), ['input_gain', 'auto_gain', 'low_cut', 'declick', 'noise', 'gate', 'eq', 'compressor', 'expander', 'limiter']);
  const auto = stages[1];
  assert.deepEqual([auto.title, auto.id, auto.values], ['Auto volume', 'afx-auto-gain', [{ key: 'target_db', label: 'Target db', limit: 'auto_gain.target_db' }]]);
  assert.equal(stageSummary(v, 'input', settings, auto), '−18 dB');
  assert.equal(stageSummary(v, 'input', settings, stages[8]), 'Off');
  assert.equal(stagesOf('input', CLEAN, v), INPUT_STAGES, 'nothing new: the chain as it is');
  assert.deepEqual(stagesOf('output', { ...NIGHT, loudness: { on: true } }).map((s) => s.key), ['pre_gain', 'eq', 'compressor', 'loudness', 'limiter', 'gain']);
});

test('how loud a microphone arrives, as a number while an app records through the plugin', () => {
  const v = { host: { available: true } };
  assert.equal(inputPeakDb(v, { state: 'running', processing: true, input_peak_db: -9.4 }), -9.4);
  assert.equal(inputPeakDb(v, { state: 'running', processing: false, input_peak_db: -9.4 }), null);
  assert.equal(inputPeakDb(v, { state: 'running', processing: true, input_peak_db: null }), null);
  assert.equal(inputPeakDb(v, { state: 'running', processing: true, input_peak_db: -9.4 }, 'output'), null);
});
