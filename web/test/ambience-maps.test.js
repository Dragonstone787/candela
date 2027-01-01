// "Use for screen ambience" of a monitor backlight (lib/ambience-maps.js): each
// layer gets the map of its own monitor.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ambienceLayers, fitAmbience, screenOf } from '../js/lib/ambience-maps.js';

const LS = 'corsair:ls100';
const LEFT = { name: 'Left monitor', map: [{ device: LS, zone: 0, first: 0, edge: 'top', start: 0, end: 1 }] };
const RIGHT = { name: 'Right monitor', map: [{ device: LS, zone: 1, first: 0, edge: 'top', start: 0, end: 1 }] };
const SCREENS = [{ index: 0, id: 'DEL-A' }, { index: 1, id: 'DEL-B' }];
const AMB = { en: 'Screen ambience', example: { type: 'screen_ambience', map: [] } };

test('two monitors, two layers: each keeps its own monitor, however often the button is pressed', () => {
  const layers = ambienceLayers([LEFT, RIGHT], AMB, 'off', SCREENS);
  assert.deepEqual(layers.map((l) => [l.effect.screen, l.effect.screen_id, l.effect.map]), [[0, 'DEL-A', LEFT.map], [1, 'DEL-B', RIGHT.map]]);
  const scene = { layers: [], devices: { [LS]: { layers } } };
  const before = structuredClone(scene);
  assert.equal(fitAmbience(scene, LS, [LEFT, RIGHT], SCREENS), 2);
  assert.equal(fitAmbience(scene, LS, [LEFT, RIGHT], SCREENS), 2);
  assert.deepEqual(scene, before, 'pressed twice: nothing changes');
});

test('a layer follows its pinned screen, the layers below count too, and other devices keep their entries', () => {
  const other = { device: 'nanoleaf:x', zone: 0, first: 0, edge: 'left', start: 0, end: 1 };
  // Pinned to the second monitor, though its index is from before monitors were moved.
  const pinned = { effect: { type: 'screen_ambience', screen: 0, screen_id: 'DEL-B', map: [other] } };
  const below = { effect: { type: 'screen_ambience', screen: 0, map: [] } };
  const elsewhere = { effect: { type: 'screen_ambience', screen: 3, map: [...LEFT.map] } };
  const scene = { layers: [pinned], below: [below], devices: { [LS]: { below: [elsewhere] } } };
  assert.equal(fitAmbience(scene, LS, [LEFT, RIGHT], SCREENS), 2);
  assert.deepEqual(pinned.effect.map, [other, ...RIGHT.map]);
  assert.deepEqual(below.effect.map, LEFT.map);
  assert.deepEqual(elsewhere.effect.map, LEFT.map, 'a screen with no monitor of this backlight keeps what it has');
  assert.equal(screenOf({ screen: 1 }, []), 1);
  // One monitor: every layer gets it.
  const one = { layers: [{ effect: { type: 'screen_ambience', screen: 2, map: [] } }] };
  assert.equal(fitAmbience(one, LS, [LEFT]), 1);
  assert.deepEqual(one.layers[0].effect.map, LEFT.map);
});
