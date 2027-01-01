// @ts-check
// The rules of a maker's game's names (js/lib/maker-games.js): which names the profile
// changes, switching one off and on again, and Reset.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isMakerId, makerMark, namesOf, nameState, resetName, shownNames, switchName } from '../js/lib/maker-games.js';

const GAME = 'icue_farcry6';
const [spotted, injured, health] = namesOf({
  names: [
    { name: 'FC6_Spotted', event: 'icue_farcry6.fc6_spotted', label: 'Spotted', kind: 'event', heard: 3, animation: { duration_ms: 900, tracks: [{ motion: 'wave', colors: ['#FFAE00'] }] } },
    { name: 'Injured', event: 'icue_farcry6.injured', label: 'Injured', kind: 'state', heard: 0, under: true },
    { name: 'HEALTH', event: 'icue_farcry6.health', label: 'Health', kind: 'value', heard: 12, range: [0, 100] },
    { name: 'broken' },
  ],
});

test('the games of makers are known by their id and marked by their program', () => {
  assert.deepEqual(['icue_farcry6', 'steelseries_minecraft', 'aura_x', 'cs2', 'icue_'].map(isMakerId), [true, true, true, false, false]);
  assert.deepEqual([makerMark({ maker: 'corsair' }), makerMark('steelseries_minecraft'), makerMark({ id: 'aura_x' }), makerMark('cs2')], ['iCUE', 'SteelSeries', 'ASUS Aura', '']);
});

test('the names that can be used are kept, each with its kind; one without a look starts from white', () => {
  assert.equal(namesOf({ names: [{ name: 'x' }, null, 3] }).length, 0);
  assert.deepEqual([spotted.kind, injured.kind, health.kind], ['event', 'state', 'value']);
  assert.equal(injured.animation, undefined);
  assert.deepEqual(health.range, [0, 100]);
});

test('a name switched off stays dark by a rule, and switched on again shows Candela’s look without any', () => {
  const off = switchName({}, spotted, false, GAME, 'e1');
  assert.equal(nameState(off, spotted), 'off');
  assert.deepEqual(off.reactions, [{ enabled: false, event: spotted.event, effect: { type: 'animation', ...spotted.animation }, devices: null, scale_by_value: false }]);
  // The service writes the colour in small letters and adds what it leaves out: still the same look.
  const read = { reactions: [{ ...off.reactions[0], effect: { type: 'animation', duration_ms: 900, pause_ms: 0, tracks: [{ motion: 'wave', colors: ['#ffae00'] }] } }] };
  const on = switchName(read, spotted, true, GAME, 'e1');
  assert.equal(nameState(on, spotted), null);
  assert.deepEqual(on.reactions, []);
});

test('a state is held while it lasts and a surrounding is drawn beneath the game’s lighting; a value gets an effect', () => {
  const off = switchName({}, injured, false, GAME, 'e1');
  assert.equal(off.reactions[0].hold, injured.event);
  assert.equal(off.reactions[0].under, true);
  const value = switchName({}, health, false, GAME, 'e1');
  assert.deepEqual(value.game_effects, [{ id: 'e1', name: 'Health', enabled: false, game: GAME, when: { type: 'value', signal: health.event },
    levels: [{ from: 0, animation: { duration_ms: 1000, tracks: [{ motion: 'still', colors: ['#ffffff'] }] } }] }]);
  assert.deepEqual(value.reactions, []);
});

test('the user’s own rule is switched off and on again as it is, and Reset takes every rule away', () => {
  const mine = { enabled: true, event: spotted.event, effect: { type: 'animation', duration_ms: 500, tracks: [{ motion: 'flash', colors: ['#00ff00'] }] } };
  const other = { enabled: true, event: 'cs2.kill', effect: { type: 'flash', color: '#ffffff' } };
  const scene = { reactions: [other, mine], game_effects: [] };
  assert.equal(nameState(scene, spotted), 'yours');
  const off = switchName(scene, spotted, false, GAME, 'e1');
  assert.deepEqual(off.reactions, [other, { ...mine, enabled: false }]);
  assert.deepEqual(switchName(off, spotted, true, GAME, 'e1').reactions, [other, mine]);
  const held = { enabled: true, event: 'cs2.round_start', hold: spotted.event, effect: {} };
  assert.deepEqual(resetName({ reactions: [other, mine, held] }, spotted).reactions, [other]);
});

test('the filters count all names, those heard and those changed; the search looks at label and name', () => {
  const scene = switchName({}, spotted, false, GAME, 'e1');
  const names = [spotted, injured, health];
  assert.deepEqual(shownNames(names, scene, 'all', '').counts, { all: 3, heard: 2, changed: 1 });
  assert.deepEqual(shownNames(names, scene, 'changed', '').list, [spotted]);
  assert.deepEqual(shownNames(names, scene, 'heard', '').list, [spotted, health]);
  assert.deepEqual(shownNames(names, scene, 'all', 'fc6').list, [spotted]);
  assert.deepEqual(shownNames(names, scene, 'all', 'INJ').list, [injured]);
});

test('two names with one label are told apart by what the game says', () => {
  const got = namesOf({ names: [{ name: 'FC_Death', event: 'icue_farcry6.fc_death', label: 'Death' }, { name: 'FC6_Death', event: 'icue_farcry6.fc6_death', label: 'Death' },
    { name: 'FC6_Spotted', event: 'icue_farcry6.fc6_spotted', label: 'Spotted' }] });
  assert.deepEqual(got.map((n) => n.label), ['Death (FC_Death)', 'Death (FC6_Death)', 'Spotted']);
});
