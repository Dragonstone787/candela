// @ts-check
// Game effects, reactions, animations and areas for another PC (js/lib/portable.js):
// devices become kinds, picked lights keys or a box, sensors stay here; and what a pack
// brings for a game goes into a profile.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { gameSet, portableArea, portableEffect, portableReaction, withGameSet } from '../js/lib/portable.js';
import { inArea } from '../js/lib/areas.js';
import { drawAnimation, placeLights } from '../js/lib/animation.js';

/** A keyboard with three named keys and one light without a name, and a fan of four lights in a row. */
const keyboard = {
  id: 'kb:1', kind: 'keyboard', name: 'Keyboard', keys: true, w: 100, h: 40, body: null, lights: [],
  cells: [
    { x: 0.1, y: 0.5, device: 'kb:1', kind: 'keyboard', led: 0, key: 'KeyW', few: false },
    { x: 0.2, y: 0.5, device: 'kb:1', kind: 'keyboard', led: 1, key: 'KeyA', few: false },
    { x: 0.3, y: 0.5, device: 'kb:1', kind: 'keyboard', led: 2, key: 'KeyS', few: false },
    { x: 0.9, y: 0.1, device: 'kb:1', kind: 'keyboard', led: 3, key: null, few: false },
  ],
};
const fan = {
  id: 'fan:1', kind: 'fan', name: 'Fan', keys: false, w: 120, h: 120, body: null, lights: [],
  cells: [0, 1, 2, 3].map((i) => ({ x: i / 3, y: 0.5, device: 'fan:1', kind: 'fan', led: i, key: null, few: true })),
};
const pieces = /** @type {any[]} */ ([keyboard, fan]);

test('a device becomes its kind; picked keys their names; other picked lights their kind in a box that holds just them', () => {
  assert.deepEqual(portableArea([{ devices: ['fan:1'] }], pieces), [{ kinds: ['fan'] }]);
  assert.deepEqual(portableArea([{ devices: ['kb:1'], leds: [[0, 1]] }, { keys: ['KeyD'] }], pieces), [{ keys: ['KeyW', 'KeyA', 'KeyD'] }]);
  const [part] = portableArea([{ devices: ['fan:1'], leds: [[1, 2]] }], pieces);
  assert.deepEqual(part.kinds, ['fan']);
  const placed = placeLights(fan.cells, 'device', undefined).map(([, c]) => c);
  const inside = fan.cells.map((c, i) => inArea({ ...c, x: placed[i].x, y: placed[i].y }, [part]));
  assert.deepEqual(inside, [false, true, true, false]);
  // The drawing lights just those.
  const lit = drawAnimation({ duration_ms: 1000, tracks: [{ motion: 'still', colors: ['#ffffff'], area: [part] }] }, fan.cells, 0).map((px) => px[3] > 0);
  assert.deepEqual(lit, [false, true, true, false]);
});

test('a device that isn’t here is left out; with nothing left the area lights nothing rather than everything', () => {
  assert.deepEqual(portableArea([{ devices: ['gone:9'] }, { kinds: ['mouse'] }], pieces), [{ kinds: ['mouse'] }]);
  assert.deepEqual(portableArea([{ devices: ['gone:9'] }], pieces), [{ kinds: [] }]);
});

test('an effect keeps only the rules on the game’s own values; its animations lose the device ids', () => {
  const e = {
    id: 'a1', name: 'Health', game: 'cs2', when: { type: 'value', signal: 'cs2.health' },
    levels: [{ from: 0, animation: { duration_ms: 1000, tracks: [{ motion: 'still', colors: ['#ff0000'], area: [{ devices: ['kb:1'], leds: [[2, 2]] }] }] } }],
    only: { match: 'all', rules: [{ signal: 'cs2.armor', above: 0.5 }, { signal: 'cpu.temperature', above: 80 }] },
  };
  const out = portableEffect(e, pieces);
  assert.deepEqual(out.levels[0].animation.tracks[0].area, [{ keys: ['KeyS'] }]);
  assert.deepEqual(out.only.rules, [{ signal: 'cs2.armor', above: 0.5 }]);
  assert.equal(portableEffect({ ...e, only: { match: 'all', rules: [{ signal: 'cpu.temperature', above: 80 }] } }, pieces).only, undefined);
});

test('a reaction on some devices: an animation lights their kinds, another look is switched off; held for a sensor no longer', () => {
  const anim = { type: 'animation', duration_ms: 500, tracks: [{ motion: 'flash', colors: ['#ffffff'] }] };
  assert.deepEqual(portableReaction({ id: 'x', event: 'cs2.kill', effect: anim, devices: ['fan:1'], hold: 'gpu.hot' }, pieces, 'cs2'),
    { event: 'cs2.kill', effect: { ...anim, tracks: [{ ...anim.tracks[0], area: [{ kinds: ['fan'] }] }] }, devices: null });
  assert.equal(portableReaction({ event: 'cs2.kill', effect: { type: 'flash', color: '#fff' }, devices: ['fan:1'] }, pieces, 'cs2').enabled, false);
  assert.equal(portableReaction({ event: 'cs2.low', effect: anim, hold: 'cs2.low' }, pieces, 'cs2').hold, 'cs2.low');
});

test('a game’s set is its effects and its reactions; one effect alone has no reactions', () => {
  const scene = {
    reactions: [{ event: 'cs2.kill', effect: { type: 'flash', color: '#fff' } }, { event: 'wt.kill', effect: { type: 'flash', color: '#fff' } }],
    game_effects: [{ id: 'a', game: 'cs2', levels: [] }, { id: 'b', game: 'cs2', levels: [] }, { id: 'c', game: 'wt', levels: [] }],
  };
  const all = gameSet(scene, { id: 'cs2', name: 'Counter-Strike 2' }, pieces);
  assert.deepEqual([all.name, all.game, all.effects.map((e) => e.id), all.reactions.map((r) => r.event)], ['Counter-Strike 2', 'cs2', ['a', 'b'], ['cs2.kill']]);
  const one = gameSet(scene, { id: 'cs2', name: 'Counter-Strike 2' }, pieces, 'b');
  assert.deepEqual([one.effects.map((e) => e.id), one.reactions], [['b'], []]);
});

test('a set goes into a profile: its reactions replace those to the same events, its effects get free ids', () => {
  const scene = {
    reactions: [{ event: 'cs2.kill', effect: { type: 'flash', color: '#000' } }, { event: 'cs2.died', effect: { type: 'flash', color: '#f00' } }],
    game_effects: [{ id: 'a', game: 'cs2', levels: [] }],
  };
  const set = { game: 'cs2', reactions: [{ event: 'cs2.kill', effect: { type: 'flash', color: '#fff' }, devices: null }], effects: [{ id: 'a', game: 'x', levels: [] }, { id: 'n', levels: [] }] };
  const next = withGameSet(scene, set, pieces, () => 'zz');
  assert.deepEqual(next.reactions.map((r) => [r.event, r.effect.color]), [['cs2.died', '#f00'], ['cs2.kill', '#fff']]);
  assert.deepEqual(next.game_effects.map((e) => [e.id, e.game]), [['a', 'cs2'], ['zz', 'cs2'], ['n', 'cs2']]);
});
