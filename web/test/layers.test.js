// Copying and pasting layers between the linked layers, devices, device groups
// and profiles: the clipboard text, and the layers made fit for where they go.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { flashesTooFast, layerClipText, layerFlashesTooFast, oneGaugeStep, otherMonitor, layersFor, parseLayerClip } from '../js/lib/layers.js';

const wave = { name: 'Wave', enabled: true, effect: { type: 'rainbow_wave', speed: 0.2 }, blend: 'add', opacity: 0.5, devices: ['kbd', 'ram1'], zones: null };
const ownLayer = { name: 'Row', enabled: false, effect: { type: 'solid', color: '#ff0000' }, blend: 'normal', opacity: 1, zones: [1], leds: [[0, 9]] };

test('copied layers go to the clipboard as text and come back with where they were copied', () => {
  const text = layerClipText([wave], { device: 'kbd' });
  const v = JSON.parse(text);
  assert.equal(v.kind, 'candela-layers');
  assert.equal(v.format, 1);
  assert.deepEqual(parseLayerClip(text), { layers: [wave], from: { device: 'kbd' } });
  assert.deepEqual(parseLayerClip(layerClipText([wave], {})).from, {});
  assert.deepEqual(parseLayerClip(layerClipText([wave], { group: 'memory' })).from, { group: 'memory' });
});

test('a layer or a list of them, as a profile file has them, pastes too (from no known place)', () => {
  assert.deepEqual(parseLayerClip(JSON.stringify(wave)), { layers: [wave], from: null });
  assert.deepEqual(parseLayerClip(JSON.stringify([wave, ownLayer])), { layers: [wave, ownLayer], from: null });
});

test('text that holds no layers pastes nothing', () => {
  for (const text of [
    '', 'hello', '42', 'null', '[]', '{}', '{"effect": "solid"}', '{"effect": {"type": ""}}', '[{"effect": {"type": "solid"}}, 3]',
    JSON.stringify({ kind: 'candela-layers', format: 2, from: {}, layers: [wave] }),
    JSON.stringify({ kind: 'candela-layers', format: 1, from: {}, layers: [] }),
    JSON.stringify({ kind: 'candela-profile', format: 1, name: 'x', scene: {} }),
  ]) assert.equal(parseLayerClip(text), null, text);
  assert.equal(parseLayerClip(null), null);
  assert.equal(parseLayerClip(undefined), null);
  assert.equal(parseLayerClip(`[${'{"effect":{"type":"solid"}},'.repeat(40000)}1]`), null, 'too long');
});

test('a layer pasted in the same place of another profile keeps where it shows', () => {
  assert.deepEqual(layersFor([wave], {}, {}), [wave]);
  assert.deepEqual(layersFor([ownLayer], { device: 'kbd' }, { device: 'kbd' }), [ownLayer]);
  const stick = { ...wave, devices: ['ram2'] };
  assert.deepEqual(layersFor([stick], { group: 'memory' }, { group: 'memory' }), [stick]);
});

test('room layers become device layers as devices.js makes them, and back', () => {
  // Linked → a device: every zone and LED of it, as asDeviceLayers does.
  const [dev] = layersFor([wave], {}, { device: 'kbd' });
  assert.deepEqual(dev, { name: 'Wave', enabled: true, effect: wave.effect, blend: 'add', opacity: 0.5, zones: null });
  assert.ok(!('devices' in dev));
  // A device → linked: across every device.
  const [room] = layersFor([ownLayer], { device: 'kbd' }, {});
  assert.deepEqual(room, { name: 'Row', enabled: false, effect: ownLayer.effect, blend: 'normal', opacity: 1, devices: null });
  // A device → another device: its zones and LEDs mean nothing there.
  assert.deepEqual(layersFor([ownLayer], { device: 'kbd' }, { device: 'mouse' })[0].zones, null);
  assert.ok(!('leds' in layersFor([ownLayer], { device: 'kbd' }, { device: 'mouse' })[0]));
  // Linked or a device → a group: every member.
  assert.equal(layersFor([wave], {}, { group: 'memory' })[0].devices, null);
  assert.equal(layersFor([ownLayer], { device: 'kbd' }, { group: 'memory' })[0].devices, null);
  assert.ok(!('zones' in layersFor([ownLayer], { device: 'kbd' }, { group: 'memory' })[0]));
  // From no known place (a profile file): as from anywhere else.
  assert.equal(layersFor([wave], null, {})[0].devices, null);
});

test('pasted layers are new objects of their own', () => {
  const withId = { ...wave, id: 'layer-7' };
  const [copy] = layersFor([withId], {}, {});
  assert.ok(!('id' in copy), 'a pasted layer never shares an id with the original');
  assert.notEqual(copy, withId);
  assert.notEqual(copy.effect, withId.effect);
  copy.effect.speed = 1;
  assert.equal(withId.effect.speed, 0.2, 'changing the copy leaves the original alone');
  const [a, b] = layersFor([wave, wave], {}, {});
  assert.notEqual(a, b, 'pasting the same layer twice gives two layers');
});

test('a layer in the accent colour stays in it, wherever it is pasted', () => {
  const layer = { ...wave, accent: true };
  assert.deepEqual(parseLayerClip(layerClipText([layer], {})), { layers: [layer], from: {} });
  for (const to of [{}, { device: 'kbd' }, { group: 'memory' }]) assert.equal(layersFor([layer], null, to)[0].accent, true);
  assert.ok(!('accent' in layersFor([wave], null, { device: 'kbd' })[0]));
});

test('a reaction that can flash everything more than 3 times a second is told apart', () => {
  const r = (/** @type {any} */ effect, /** @type {string} */ hold) => ({ effect, ...(hold ? { hold } : {}) });
  assert.equal(flashesTooFast(r({ type: 'strobe', hz: 3 })), false);
  assert.equal(flashesTooFast(r({ type: 'strobe', hz: 4 })), true);
  // Pulses: three at the default pace are three flashes in all; more of them, or held, go on.
  assert.equal(flashesTooFast(r({ type: 'pulse', count: 3, period_ms: 300 })), false);
  assert.equal(flashesTooFast(r({ type: 'pulse', count: 10, period_ms: 100 })), true);
  assert.equal(flashesTooFast(r({ type: 'pulse', count: 2, period_ms: 200 }, 'wt.overspeed')), true);
  assert.equal(flashesTooFast(r({ type: 'pulse', count: 10, period_ms: 400 })), false);
  // A flash repeats only while held.
  assert.equal(flashesTooFast(r({ type: 'flash', duration_ms: 150 })), false);
  assert.equal(flashesTooFast(r({ type: 'flash', duration_ms: 150 }, 'wt.overg')), true);
  assert.equal(flashesTooFast(r({ type: 'flash', duration_ms: 450 }, 'wt.overg')), false);
  for (const type of ['ripple', 'sweep', 'solid']) assert.equal(flashesTooFast(r({ type, duration_ms: 100 }, 'x')), false, type);
});

test('an audio pulse on the beat warns only with its flash limit switched off', () => {
  assert.equal(layerFlashesTooFast({ type: 'audio', mode: 'pulse', flash_limit: false }), true);
  assert.equal(layerFlashesTooFast({ type: 'audio', mode: 'pulse', pulse: 'beat', flash_limit: true }), false);
  assert.equal(layerFlashesTooFast({ type: 'audio', mode: 'pulse' }), false);
  assert.equal(layerFlashesTooFast({ type: 'audio', mode: 'pulse', pulse: 'level', flash_limit: false }), false);
  assert.equal(layerFlashesTooFast({ type: 'audio', mode: 'level', flash_limit: false }), false);
});

test('a gauge across a flat strip has one step on it, along it many', () => {
  const layout = {
    devices: [{ id: 'strip' }, { id: 'fan' }],
    leds: [[0, 0, 0, -1, 0.1, 0.5], [0, 0, 0, -1, 0.5, 0.5], [0, 0, 0, -1, 0.9, 0.5], [0, 0, 1, -1, 0.5, 0.1], [0, 0, 1, -1, 0.9, 0.5]],
  };
  assert.equal(oneGaugeStep(layout, 'strip', 'bottom_to_top'), true);
  assert.equal(oneGaugeStep(layout, 'strip', 'top_to_bottom'), true);
  assert.equal(oneGaugeStep(layout, 'strip', 'left_to_right'), false);
  assert.equal(oneGaugeStep(layout, 'strip', 'along'), false);
  assert.equal(oneGaugeStep(layout, 'fan', 'bottom_to_top'), false);
  assert.equal(oneGaugeStep(layout, 'gone', 'bottom_to_top'), false);
  assert.equal(oneGaugeStep(null, 'strip', 'bottom_to_top'), false);
});

test('a screen layer on another monitor than the one captured is told only one is', () => {
  const screens = [{ index: 0, id: 'left' }, { index: 1, id: 'right' }];
  const capture = { state: 'ok', screen: 0, screen_id: 'left' };
  assert.equal(otherMonitor({ type: 'screen_ambience', screen: 0, screen_id: 'left' }, capture, screens), false);
  assert.equal(otherMonitor({ type: 'screen_ambience', screen: 1, screen_id: 'right' }, capture, screens), true);
  // By its place when it has no id, or its monitor isn't connected.
  assert.equal(otherMonitor({ type: 'screen_ambience', screen: 1 }, capture, screens), true);
  assert.equal(otherMonitor({ type: 'screen_ambience', screen: 0, screen_id: 'gone' }, capture, screens), false);
  // Nothing captured: nothing to say.
  assert.equal(otherMonitor({ type: 'screen_ambience', screen: 1 }, { state: 'idle' }, screens), false);
});
