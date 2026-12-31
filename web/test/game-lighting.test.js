// lib/game-lighting.js: the sources of game lighting in their order, what each
// is in now by `GET /api/chroma`, and moving one in the order.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { appSource, isOn, moved, SOURCES, sourcesInOrder, sourceState } from '../js/lib/game-lighting.js';
import { app, busy, files, nothing, registry, troubled } from './browser/game-lighting-service.js';

const ids = (/** @type {any} */ r) => sourcesInOrder(r).map((s) => s.id);
const states = (/** @type {any} */ r) => Object.fromEntries(SOURCES.map((s) => [s.id, sourceState(r, s.id).state]));

test('the sources come in the service’s order: unknown and repeated ids dropped, missing ones at the end', () => {
  const r = nothing();
  assert.deepEqual(ids(r), ['razer', 'corsair', 'logitech', 'steelseries', 'asus', 'lightfx']);
  r.order = ['lightfx', 'gamesense', 'lightfx', 'razer'];
  assert.deepEqual(ids(r), ['lightfx', 'razer', 'corsair', 'logitech', 'steelseries', 'asus']);
  // A service from before the others.
  assert.deepEqual(ids({ enabled: true, apps: [] }), ['razer']);
  assert.equal(isOn({ enabled: true }, 'razer'), true);
  assert.equal(sourceState({ enabled: true, rest: { listening: true }, files: files('razer', 'installed') }, 'razer').state, 'on');
});

test('what each source is in: off, on, showing a game, or what stands in its way', () => {
  assert.deepEqual(states(nothing()), { razer: 'off', corsair: 'off', logitech: 'off', steelseries: 'off', asus: 'off', lightfx: 'off' });
  assert.deepEqual(states(busy()), { razer: 'on', corsair: 'on', logitech: 'showing', steelseries: 'on', asus: 'on', lightfx: 'on' });
  assert.equal(sourceState(busy(), 'logitech').app, 'Civilization VI');
  assert.deepEqual(states(troubled()), { razer: 'foreign', corsair: 'maker', logitech: 'library', steelseries: 'maker', asus: 'problem', lightfx: 'foreign' });

  const r = busy();
  r.apps = [];
  assert.equal(sourceState(r, 'logitech').state, 'on');
  // Logitech's library is found through the registry: the file alone does nothing, nor an entry for other games.
  r.sources.logitech.registry = registry('missing');
  assert.equal(sourceState(r, 'logitech').state, 'library');
  r.sources.logitech.files = files('logitech', 'installed', 'missing');
  r.sources.logitech.registry = [registry('missing')[0], registry('ours')[1]];
  assert.equal(sourceState(r, 'logitech').state, 'library');
  r.sources.lightfx.files = files('lightfx', 'foreign', 'installed');
  assert.equal(sourceState(r, 'lightfx').state, 'on', 'one width is enough');
  // Razer's REST API works without the library; the receiver of the libraries may not start.
  r.files = files('razer', 'missing');
  assert.equal(sourceState(r, 'razer').state, 'partial');
  Object.assign(r.library, { listening: false, error: 'cannot listen on 127.0.0.1:47235' });
  assert.deepEqual([sourceState(r, 'razer').state, sourceState(r, 'lightfx').state], ['partial', 'problem']);
  // Those that Candela answers itself, not listening for one reason or another.
  const served = (/** @type {'corsair' | 'steelseries'} */ id, /** @type {string | null} */ error, /** @type {string | null} */ reason) => {
    Object.assign(r.sources[id], { listening: false, error, reason });
    return sourceState(r, id).state;
  };
  const corsair = (/** @type {string | null} */ error, /** @type {string | null} */ reason) => served('corsair', error, reason);
  assert.equal(corsair('Another program already answers games in Corsair iCUE\'s place', 'other'), 'problem');
  assert.equal(corsair('Games with Corsair\'s SDK reach Candela only on Windows', 'windows'), 'windows');
  assert.equal(corsair('Corsair iCUE is running: games talk to it, not to Candela', 'icue'), 'maker');
  assert.equal(sourceState(r, 'corsair').program, 'iCUE');
  assert.equal(served('steelseries', 'SteelSeries GG is running: games talk to it, not to Candela', 'maker'), 'maker');
  assert.equal(sourceState(r, 'steelseries').program, 'SteelSeries GG');
  assert.equal(served('steelseries', 'Games with SteelSeries\' GameSense reach Candela only on Windows', 'windows'), 'windows');
  assert.equal(corsair(null, null), 'on', 'just switched on');
});

test('not on Windows, only Razer’s REST API works', () => {
  const r = busy();
  r.apps = [];
  for (const f of [...r.files, ...r.sources.logitech.files, ...r.sources.lightfx.files]) Object.assign(f, { path: null, state: 'missing' });
  r.sources.logitech.registry = registry('missing');
  assert.deepEqual([sourceState(r, 'razer').state, sourceState(r, 'logitech').state, sourceState(r, 'lightfx').state], ['on', 'windows', 'windows']);
});

test('an app’s source: the service’s, Razer from an older service, none for the test pattern', () => {
  assert.equal(appSource(app(1, 'A', 'corsair'))?.name, 'Corsair iCUE');
  assert.equal(appSource({ name: 'B', kind: 'library' })?.id, 'razer');
  assert.equal(appSource(app(2, 'Candela', null)), undefined);
  // The test pattern shows for no source.
  const r = busy();
  r.apps = /** @type {any} */ ([app(2, 'Candela', null, { active: true })]);
  assert.equal(sourceState(r, 'razer').state, 'on');
});

test('moving a source: to its new place, or the same list when nothing changes', () => {
  const order = ['a', 'b', 'c', 'd'];
  assert.deepEqual(moved(order, 0, 2), ['b', 'c', 'a', 'd']);
  assert.deepEqual(moved(order, 3, 0), ['d', 'a', 'b', 'c']);
  for (const [from, to] of [[1, 1], [0, -1], [3, 4], [-1, 0]]) assert.equal(moved(order, from, to), order);
  assert.deepEqual(order, ['a', 'b', 'c', 'd']);
});
