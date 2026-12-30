import { test } from 'node:test';
import assert from 'node:assert/strict';
import { asSource, chosenSources, layerSourceOptions, levelOf, sourceKey, sourceRows, sourcesSummary, toggleSource } from '../js/lib/audio-sources.js';

const devices = {
  outputs: [{ id: 'spk', name: 'Speakers', default: true }, { id: 'hp', name: 'Headphones', default: false }],
  inputs: [{ id: 'mic', name: 'Microphone', default: true }],
  apps: [{ exe: 'Spotify.exe', name: 'Spotify', playing: true }],
  levels: { 'output:spk': 0.5, 'app:spotify.exe': 2 },
};

test('sources are read, keyed and named like the service does', () => {
  assert.equal(asSource({ kind: 'speaker' }), null);
  assert.equal(asSource({ kind: 'output', id: '' }), null);
  assert.deepEqual(asSource({ kind: 'default_output', id: 'x' }), { kind: 'default_output' });
  assert.equal(sourceKey({ kind: 'app', exe: 'Spotify.exe' }), 'app:spotify.exe');
  assert.equal(sourceKey({ kind: 'input', id: 'mic' }), 'input:mic');
  assert.deepEqual(chosenSources({}), [{ kind: 'default_output' }], 'older services: the default output');
  assert.equal(sourcesSummary([{ kind: 'default_output' }, { kind: 'input', id: 'mic', name: 'Microphone' }]), 'Default output + Microphone');
});

test('the picker lists defaults, devices, apps and chosen ones that are away', () => {
  const chosen = [{ kind: 'default_output' }, { kind: 'output', id: 'usb', name: 'USB DAC' }, { kind: 'app', exe: 'aces.exe', name: 'War Thunder' }];
  const rows = sourceRows(devices, chosen);
  assert.deepEqual(rows.outputs.map((r) => [r.key, r.checked, r.gone]), [
    ['default_output', true, false], ['output:spk', false, false], ['output:hp', false, false], ['output:usb', true, true]]);
  assert.equal(rows.outputs[0].detail, 'Follows Windows; now Speakers');
  assert.equal(rows.outputs[0].level, 'output:spk', 'the default shows its device’s level');
  assert.equal(rows.outputs[3].detail, 'Not connected; the default output stands in');
  assert.deepEqual(rows.inputs.map((r) => r.key), ['default_input', 'input:mic']);
  assert.deepEqual(rows.apps.map((r) => [r.key, r.checked, r.gone]), [['app:spotify.exe', false, false], ['app:aces.exe', true, true]]);
  assert.equal(levelOf(devices.levels, 'output:spk'), 0.5);
  assert.equal(levelOf(devices.levels, 'app:spotify.exe'), 1, 'clamped');
  assert.equal(levelOf(devices.levels, null), 0);
  // Nothing listed (another system): the defaults still show.
  assert.equal(sourceRows(null, []).outputs.length, 1);
});

test('choosing keeps at least one source and one app', () => {
  const out = /** @type {any} */ ({ kind: 'default_output' });
  assert.equal(toggleSource([out], out, false), null);
  const two = toggleSource([out], { kind: 'input', id: 'mic' }, true);
  assert.deepEqual(two?.map(sourceKey), ['default_output', 'input:mic']);
  const app1 = toggleSource(two ?? [], { kind: 'app', exe: 'a.exe' }, true);
  const app2 = toggleSource(app1 ?? [], { kind: 'app', exe: 'b.exe' }, true);
  assert.deepEqual(app2?.map(sourceKey), ['default_output', 'input:mic', 'app:b.exe']);
});

test('a layer can listen to the global choice or a source of its own', () => {
  const opts = layerSourceOptions(devices, null);
  assert.deepEqual(opts[0], { value: '', label: 'Same as the Audio page', ref: null });
  assert.ok(opts.some((o) => o.value === 'input:mic'));
  const away = layerSourceOptions(devices, { kind: 'input', id: 'gone', name: 'Old mic' });
  assert.ok(away.some((o) => o.value === 'input:gone' && o.label === 'Old mic (not connected)'));
  assert.equal(layerSourceOptions(null, null).length, 3, 'without a list: the global choice and the defaults');
});
