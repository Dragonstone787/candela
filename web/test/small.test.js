import { test } from 'node:test';
import assert from 'node:assert/strict';
import { versionStep } from '../js/lib/version.js';
import { profileWithPart } from '../js/lib/scenes.js';
import { absentFollowers, followerKey, followersOf } from '../js/lib/fans.js';
import { sameLeds } from '../js/lib/frames.js';
import { batteryText, countControl, healthOf, outputCurveBody, outputCurveOf, vidPidOf } from '../js/lib/devices.js';

test('a new service version reloads the page, or asks when work is unsaved', () => {
  assert.equal(versionStep('0.1.16', '0.1.16', { unsaved: false }), 'none');
  assert.equal(versionStep('0.1.16', '0.1.17', { unsaved: false }), 'reload');
  assert.equal(versionStep('0.1.16', '0.1.17', { unsaved: true }), 'ask');
  assert.equal(versionStep('0.1.16', '0.1.17', { unsaved: true, stayed: '0.1.17' }), 'none', 'asked once per version');
  assert.equal(versionStep('0.1.16', '0.1.17', { unsaved: false, stayed: '0.1.17' }), 'reload', 'once the work is saved');
  assert.equal(versionStep('0.1.16', '0.1.18', { unsaved: true, stayed: '0.1.17' }), 'ask');
  assert.equal(versionStep(null, '0.1.17', { unsaved: false }), 'none');
  assert.equal(versionStep('0.1.16', undefined, { unsaved: false }), 'none');
});

test('an editor’s part goes into a profile that no longer runs, the rest stays', () => {
  const spec = { layers: [{ name: 'old' }], reactions: [{ event: 'x' }], devices: { a: { layers: [1] }, b: { layers: [2] } }, groups: { memory: { layers: [3] } } };
  const linked = profileWithPart(spec, {}, { layers: [{ name: 'new' }], reactions: [], devices: { evil: {} } });
  assert.deepEqual(linked, { layers: [{ name: 'new' }], reactions: [], devices: spec.devices, groups: spec.groups });
  const dev = profileWithPart(spec, { device: 'a' }, { layers: [9], over_linked: true });
  assert.deepEqual(dev.devices, { a: { layers: [9], over_linked: true }, b: { layers: [2] } });
  assert.deepEqual(dev.layers, spec.layers);
  assert.deepEqual(profileWithPart(spec, { device: 'b' }, null).devices, { a: { layers: [1] } });
  assert.deepEqual(profileWithPart(spec, { group: 'memory' }, null).groups, {});
  assert.deepEqual(spec.devices.b, { layers: [2] }, 'the spec itself is left alone');
  assert.deepEqual(profileWithPart(null, {}, { layers: [] }), { layers: [], devices: {}, groups: {} });
});

test('a shared curve keeps its followers on devices that are away', () => {
  const keys = [followerKey({ device: 'hub:1', channel: 'port1' }), followerKey({ device: 'gone:2', channel: 'fans' }), followerKey({ device: 'hub:1', channel: 'port1' })];
  assert.deepEqual(followersOf(keys), [{ device: 'hub:1', channel: 'port1' }, { device: 'gone:2', channel: 'fans' }]);
  assert.deepEqual(absentFollowers(keys, [{ device: 'hub:1', channel: 'port1' }]), [{ device: 'gone:2', channel: 'fans' }]);
  assert.deepEqual(followersOf([followerKey({ device: 'a/b:c', channel: 'x/y' })]), [{ device: 'a/b:c', channel: 'x/y' }]);
});

test('previews skip frames that bring no new colours', () => {
  const f = (...rgb) => Uint8Array.from([1, 0, 0, 0, 0, ...rgb]);
  const a = f(1, 2, 3, 4, 5, 6);
  assert.ok(sameLeds(a, a));
  assert.ok(sameLeds(a, f(1, 2, 3, 4, 5, 6)));
  assert.ok(!sameLeds(a, f(1, 2, 3, 4, 5, 7)));
  assert.ok(sameLeds(a, f(1, 2, 3, 9, 9, 9), 0, 1), 'only the LEDs asked about count');
  assert.ok(!sameLeds(a, f(1, 2, 3), 0, 2), 'a shorter frame differs');
  assert.ok(!sameLeds(a, null));
  assert.ok(sameLeds(null, null));
  const g = Uint8Array.from([1, 9, 9, 9, 9, 1, 2, 3, 4, 5, 6]);
  assert.ok(sameLeds(a, g), 'the header (layout generation) is not a colour');
});

test('device facts come from fields', () => {
  assert.deepEqual(vidPidOf('lianli_aio:0416:7391:3'), ['0416', '7391']);
  assert.deepEqual(vidPidOf('hid_1B1C_0C10'), ['1b1c', '0c10']);
  assert.equal(vidPidOf('virtual:hub'), null);
  assert.equal(batteryText({ battery: { percent: 75.6, charging: true } }), 'Battery 76 %, charging');
  assert.equal(batteryText({ battery: { percent: 40 } }), 'Battery 40 %');
  assert.equal(batteryText({ battery: { percent: null, charging: true } }), 'Battery charging', 'charging at a level that can’t be told');
  assert.equal(batteryText({ capabilities: { notes: ['Wireless', 'Battery 12 %'] } }), null, 'notes are not read');
  assert.equal(batteryText({ battery: null }), null);
  assert.equal(batteryText({}), null);
});

test('a device’s health says what its connection needs said', () => {
  assert.equal(healthOf({ health: 'connected', state: 'running' }), null);
  assert.equal(healthOf({ health: 'off' }), null);
  assert.equal(healthOf({ state: 'error' }), null, 'older services: the state says it');
  assert.equal(healthOf(undefined), null);
  const soon = healthOf({ health: 'reconnecting', retry_in_s: 3.2 });
  assert.equal(soon.kind, 'warn');
  assert.equal(soon.short, 'Reconnecting in 4 s');
  assert.equal(soon.detail, 'Reconnecting… next try in 4 s.');
  assert.equal(healthOf({ health: 'reconnecting', retry_in_s: 0 }).short, 'Reconnecting now');
  const unplugged = healthOf({ health: 'reconnecting', retry_in_s: null });
  assert.equal(unplugged.detail, 'Reconnecting… waiting for it to be plugged in again.');
  const hung = healthOf({ health: 'not_answering', retry_in_s: 118 });
  assert.equal(hung.label, 'Not answering');
  assert.equal(hung.kind, 'bad');
  assert.match(hung.detail, /closed it.*in 2 min/);
  assert.match(hung.hint, /Unplug its USB cable/);
  assert.match(healthOf({ health: 'not_answering', retry_in_s: 29.2 }).detail, /in 29 s/);
  assert.match(healthOf({ health: 'not_answering', retry_in_s: 0 }).detail, /looks again now/);
  const failed = healthOf({ health: 'failed' });
  assert.equal(failed.kind, 'bad');
  assert.equal(failed.detail, 'Stopped after repeated failures.');
  assert.equal(failed.hint, 'Reconnect it to try again.');
  assert.equal(soon.hint, undefined, 'only a device given up needs a rescan');
});

test('an output curve reads and writes as the service has it', () => {
  assert.deepEqual(outputCurveOf(undefined), { kind: 'srgb', gamma: 2.2, dither: false });
  assert.deepEqual(outputCurveOf({ gamma: 'linear', dither: true }), { kind: 'linear', gamma: 2.2, dither: true });
  assert.deepEqual(outputCurveOf({ gamma: 1.8 }), { kind: 'custom', gamma: 1.8, dither: false });
  assert.deepEqual(outputCurveOf({ gamma: 9 }), { kind: 'custom', gamma: 3, dither: false });
  assert.deepEqual(outputCurveBody({ kind: 'srgb', gamma: 2.2, dither: false }), { gamma: 'srgb', dither: false });
  assert.deepEqual(outputCurveBody({ kind: 'linear', gamma: 2.2, dither: true }), { gamma: 'linear', dither: true });
  assert.deepEqual(outputCurveBody({ kind: 'custom', gamma: 2.456, dither: false }), { gamma: 2.46, dither: false });
});

test('a whole-number setup value is set by buttons, a stepper or a slider by its range', () => {
  assert.equal(countControl({ type: 'number', min: 0, max: 4 }), 'count', 'fans on a port');
  assert.equal(countControl({ type: 'number', min: 1, max: 7, step: 1 }), 'count');
  assert.equal(countControl({ type: 'number', min: 0, max: 16 }), 'stepper');
  assert.equal(countControl({ type: 'number', min: 1, max: 300 }), 'slider', 'LEDs on a strip');
  assert.equal(countControl({ type: 'number', min: 0, max: 4, step: 0.5 }), 'slider', 'not whole numbers');
  assert.equal(countControl({ type: 'number', min: 0, max: 1.5 }), 'slider');
  assert.equal(countControl({ type: 'number', min: 3, max: 3 }), 'slider');
  assert.equal(countControl({ type: 'bool' }), '');
  assert.equal(countControl(null), '');
});
