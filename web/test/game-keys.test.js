// A game's keys as the Keybinds page's Games tab works them out (lib/game-keys.js): which
// keys and which parts of the drawn mouse a binding marks, what picking an action shows,
// the list's filter and its groups, the colours of the groups, the keys that are free, and
// which game shows.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { boardOf } from '../js/lib/board.js';
import {
  GROUP_COLOURS, MOUSE_PLACES, byGroup, folded, freeKeys, gameToShow, groupColours, heldFirst, holds, inOrder, keysOf, marked, marksChanges, mouseButton,
  modOf, modsOf, noFree, onKeys, placesOf, shown, signOf,
} from '../js/lib/game-keys.js';

/** @typedef {import('../js/lib/game-keys.js').Action} Action */

/** An action. @param {string} id @param {string | null} group @param {import('../js/lib/game-keys.js').Binding[]} bindings @returns {Action} */
const action = (id, group, bindings, changed = false) => ({ id, name: id.replaceAll('_', ' '), group, changed, bindings });
const key = (/** @type {string} */ place) => ({ key: place });

const BAIL = action('Bail_out', 'air', [[key('KeyJ')]]);
const ROCKETS = action('Rockets', 'air', [[key('ControlLeft'), key('KeyR')], [{ mouse: 'back' }], [{ other: 'Joystick 1, button 5' }]], true);
const FLAPS = action('Flaps', 'air', [], true);
const RELOAD = action('Reload', 'tank', [[key('KeyR')]]);
const SPRINT = action('Sprint', 'foot', [[key('ShiftLeft')]]);
const BRAKE = action('Both_brakes', 'tank', [[key('KeyW'), key('KeyS')]]);
const ZOOM = action('Zoom', null, [[key('ShiftLeft'), { mouse: 'wheel_up' }]]);
const ALL = [BAIL, ROCKETS, FLAPS, RELOAD, SPRINT, BRAKE, ZOOM];
const GROUPS = [{ id: 'air', name: 'Aircraft' }, { id: 'tank', name: 'Tank' }, { id: 'foot', name: 'On foot' }];

test('a binding marks its keys and mouse buttons besides the modifiers; modifiers alone mark themselves, held with something that isn’t drawn nothing', () => {
  assert.deepEqual(marked([key('KeyJ')]), ['KeyJ']);
  assert.deepEqual(marked([key('ControlLeft'), key('KeyR')]), ['KeyR']);
  // Keys held together without a modifier: both are what it is about.
  assert.deepEqual(marked([key('KeyW'), key('KeyS')]), ['KeyW', 'KeyS']);
  assert.deepEqual(marked([key('ShiftLeft')]), ['ShiftLeft']);
  assert.deepEqual(marked([key('ControlLeft'), key('AltLeft')]), ['ControlLeft', 'AltLeft']);
  // A button of the drawn mouse is a place of its own: held with a modifier, the button is marked.
  assert.deepEqual(marked([key('ShiftLeft'), { mouse: 'wheel_up' }]), ['WheelUp']);
  assert.deepEqual(marked([{ mouse: 'back' }]), ['MouseBack']);
  assert.deepEqual(marked([key('KeyW'), { mouse: 'left' }]), ['KeyW', 'MouseLeft']);
  // What isn't drawn marks nothing, and a modifier held with it doesn't either.
  assert.deepEqual(marked([{ mouse: 'button6' }]), []);
  assert.deepEqual(marked([key('ControlLeft'), { mouse: 'wheel_left' }]), []);
  assert.deepEqual(marked([{ other: 'Joystick 1, button 5' }]), []);
  assert.deepEqual(marked([key('AltLeft'), { other: 'Joystick 1, button 5' }]), []);
  assert.deepEqual(marked([]), []);
});

test('the mouse buttons a binding can name are the parts of the drawn mouse, each once; a name of no button is no place', () => {
  // The parts <cd-mousemap> draws (kit/mousemap.js, MOUSE_PARTS; the browser test of the tab holds the two together).
  assert.deepEqual(Object.values(MOUSE_PLACES).sort(), ['MouseBack', 'MouseForward', 'MouseLeft', 'MouseMiddle', 'MouseRight', 'WheelDown', 'WheelUp']);
  assert.deepEqual(Object.keys(MOUSE_PLACES).map((button) => mouseButton(MOUSE_PLACES[button])), Object.keys(MOUSE_PLACES));
  assert.equal(mouseButton('KeyJ'), '');
  assert.equal(mouseButton(''), '');
  // Words every object has aren't buttons.
  for (const mouse of ['constructor', 'toString', '__proto__', 'hasOwnProperty', 'button6', 'wheel_right', '']) assert.deepEqual(placesOf([{ mouse }]), [], mouse);
  assert.deepEqual(placesOf([/** @type {any} */ ({ mouse: 4 }), /** @type {any} */ ({ key: null }), /** @type {any} */ ({})]), []);
});

test('a binding shows its modifiers first, the rest in the file’s order', () => {
  assert.deepEqual(heldFirst([{ key: 'KeyU' }, { key: 'ShiftLeft' }]), [{ key: 'ShiftLeft' }, { key: 'KeyU' }]);
  assert.deepEqual(heldFirst([{ mouse: 'wheel_up' }, { key: 'AltRight' }, { key: 'KeyB' }, { other: 'Joystick 1, button 2' }]),
    [{ key: 'AltRight' }, { mouse: 'wheel_up' }, { key: 'KeyB' }, { other: 'Joystick 1, button 2' }]);
  const plain = [{ key: 'ControlLeft' }, { key: 'KeyR' }];
  assert.deepEqual(heldFirst(plain), plain);
});

test('picking an action shows all of its keys and mouse buttons, a combination’s modifiers too', () => {
  assert.deepEqual(keysOf(ROCKETS), ['ControlLeft', 'KeyR', 'MouseBack']);
  assert.deepEqual(keysOf(ZOOM), ['ShiftLeft', 'WheelUp']);
  assert.deepEqual(keysOf(action('Two', null, [[key('KeyJ')], [key('ControlLeft'), key('KeyJ')]])), ['KeyJ', 'ControlLeft']);
  assert.deepEqual(keysOf(FLAPS), []);
  // A key picked on the drawing finds the actions that hold it, alone or with others; a part of the mouse too.
  assert.ok(holds(ROCKETS, 'ControlLeft') && holds(ROCKETS, 'KeyR') && !holds(ROCKETS, 'KeyJ'));
  assert.ok(holds(ROCKETS, 'MouseBack') && !holds(ROCKETS, 'MouseForward') && holds(ZOOM, 'WheelUp') && !holds(ZOOM, 'WheelDown'));
});

test('the drawings have the actions on each key and mouse button, once each, in their order', () => {
  const on = onKeys(ALL);
  assert.deepEqual([...on.keys()].sort(), ['KeyJ', 'KeyR', 'KeyS', 'KeyW', 'MouseBack', 'ShiftLeft', 'WheelUp']);
  assert.deepEqual(on.get('MouseBack')?.map((h) => h.action.id), ['Rockets']);
  // Shift with the wheel is about the wheel: Shift itself has only what it does alone.
  assert.deepEqual(on.get('ShiftLeft')?.map((h) => h.action.id), ['Sprint']);
  assert.deepEqual(on.get('WheelUp')?.[0].binding, [key('ShiftLeft'), { mouse: 'wheel_up' }]);
  assert.deepEqual(on.get('KeyR')?.map((h) => h.action.id), ['Rockets', 'Reload']);
  assert.deepEqual(on.get('KeyR')?.[0].binding, [key('ControlLeft'), key('KeyR')]);
  assert.equal(on.get('ControlLeft'), undefined);
  // An action with the same key twice is there once for each binding that has it.
  const twice = action('Twice', null, [[key('KeyJ')], [key('KeyJ'), key('KeyK')]]);
  assert.equal(onKeys([twice]).get('KeyJ')?.length, 2);
});

test('a key’s sign says the modifiers its bindings hold; a modifier held leaves only what works with it', () => {
  assert.deepEqual([modOf('ControlRight'), modOf('ShiftLeft'), modOf('AltLeft'), modOf('MetaLeft'), modOf('KeyR')], ['ctrl', 'shift', 'alt', 'meta', '']);
  assert.deepEqual(modsOf([key('ShiftLeft'), key('ControlRight'), key('KeyR')]), ['ctrl', 'shift']);
  const on = onKeys(ALL);
  assert.deepEqual(signOf(on.get('KeyR') ?? [], 'KeyR'), ['ctrl'], 'Rockets on Ctrl+R, Reload on R');
  assert.deepEqual(signOf(on.get('KeyJ') ?? [], 'KeyJ'), []);
  assert.deepEqual(signOf(on.get('ShiftLeft') ?? [], 'ShiftLeft'), [], 'a modifier has no sign of itself');
  // Ctrl held: Ctrl+R alone.
  const ctrl = onKeys(ALL, ['ctrl']);
  assert.deepEqual([...ctrl.keys()], ['KeyR']);
  assert.deepEqual(ctrl.get('KeyR')?.map((h) => h.action.id), ['Rockets']);
  // Shift held: Sprint on Shift and Zoom on the wheel.
  assert.deepEqual([...onKeys(ALL, ['shift']).keys()].sort(), ['ShiftLeft', 'WheelUp']);
  assert.equal(onKeys(ALL, ['ctrl', 'shift']).size, 0, 'nothing with both');
});

test('the list shows a group, a search in names and in the words of the keys, a key, and those without a key on request', () => {
  const ids = (/** @type {Action[]} */ list) => list.map((a) => a.id);
  assert.deepEqual(ids(shown(ALL, {})), ids(ALL));
  assert.deepEqual(ids(shown(ALL, { group: 'tank' })), ['Reload', 'Both_brakes']);
  assert.deepEqual(ids(shown(ALL, { query: 'BAIL' })), ['Bail_out']);
  // Every word counts, in any order, and accents don't.
  assert.deepEqual(ids(shown(ALL, { query: 'brakes both' })), ['Both_brakes']);
  assert.deepEqual(ids(shown([action('Défense', null, [])], { query: 'defense' })), ['Défense']);
  const words = (/** @type {Action} */ a) => a.bindings.flatMap((b) => b.map((p) => ('key' in p ? p.key.replace(/^Key|Left$/g, '') : '')));
  assert.deepEqual(ids(shown(ALL, { query: 'control', words })), ['Rockets']);
  assert.deepEqual(ids(shown(ALL, { place: 'KeyR' })), ['Rockets', 'Reload']);
  assert.deepEqual(ids(shown(ALL, { place: 'ControlLeft' })), ['Rockets']);
  assert.deepEqual(ids(shown(ALL, { unbound: false })), ids(ALL.filter((a) => a !== FLAPS)));
  assert.deepEqual(ids(shown(ALL, { group: 'air', query: 'r', place: 'KeyR' })), ['Rockets']);
  assert.equal(folded('  Bail\tOUT  '), 'bail out');
});

test('the list goes by the groups’ order, those of no group or an unknown one last', () => {
  const odd = action('Odd', 'nowhere', [[key('KeyO')]]);
  const parts = byGroup(GROUPS, [...ALL, odd]);
  assert.deepEqual(parts.map((p) => p.group?.id ?? null), ['air', 'tank', 'foot', null]);
  assert.deepEqual(parts.at(-1)?.actions.map((a) => a.id), ['Zoom', 'Odd']);
  // A group with nothing to show is left out.
  assert.deepEqual(byGroup(GROUPS, [BAIL]).map((p) => p.group?.id), ['air']);
});

test('groups get calm colours of the theme’s own set, only between two and four of them, never the accent’s', () => {
  assert.ok(!GROUP_COLOURS.includes(1) && GROUP_COLOURS.length === 4);
  assert.deepEqual([...groupColours(GROUPS, ALL)], [['air', GROUP_COLOURS[0]], ['tank', GROUP_COLOURS[1]], ['foot', GROUP_COLOURS[2]]]);
  // One group alone needs no colour; a group whose actions mark nothing on the drawings gets none.
  assert.equal(groupColours(GROUPS, [BAIL, ROCKETS]).size, 0);
  assert.deepEqual([...groupColours(GROUPS, [BAIL, action('Look', 'tank', [[{ mouse: 'button6' }], [{ other: 'Joystick 1, hat up' }]])]).keys()], []);
  // A group that is only on the mouse has its colour there.
  assert.deepEqual([...groupColours(GROUPS, [BAIL, action('Look', 'tank', [[{ mouse: 'right' }]])])], [['air', GROUP_COLOURS[0]], ['tank', GROUP_COLOURS[1]]]);
  const many = ['a', 'b', 'c', 'd', 'e'].map((id) => ({ id, name: id }));
  assert.equal(groupColours(many, many.map((g) => action(`x${g.id}`, g.id, [[key('KeyX')]]))).size, 0);
});

test('the free keys are those of the drawn keyboard nothing holds, in rows, without Windows’ keys or those without a place', () => {
  const board = boardOf({ size: '60', iso: false, extras: [{ name: 'Knob', side: 'top_right' }] }, {});
  const free = freeKeys(board.keys, ALL, ['KeyQ']).map((k) => k.id);
  for (const used of ['KeyJ', 'KeyR', 'ControlLeft', 'ShiftLeft', 'KeyW', 'KeyS', 'KeyQ']) assert.ok(!free.includes(used), used);
  for (const never of ['MetaLeft', 'MetaRight', 'Fn', 'extra:Knob']) assert.ok(!free.includes(never), never);
  assert.ok(free.includes('KeyE') && free.includes('Space') && free.includes('ControlRight'));
  // Row by row, from the left: Escape's row before the letters'.
  assert.equal(free[0], 'Escape');
  assert.ok(free.indexOf('KeyE') < free.indexOf('KeyA') && free.indexOf('KeyA') < free.indexOf('KeyZ'));
});

test('the game that shows: the one named, else the first read, else the first on this PC', () => {
  const games = /** @type {import('../js/lib/game-keys.js').Game[]} */ ([
    { id: 'sc', name: 'Star Citizen', state: 'no_file' }, { id: 'wt', name: 'War Thunder', state: 'read' },
    { id: 'mc', name: 'Minecraft', state: 'not_here' }, { id: 'ed', name: 'Elite Dangerous', state: 'read' },
  ]);
  assert.deepEqual(inOrder(games).map((g) => g.id), ['wt', 'ed', 'sc', 'mc']);
  assert.equal(gameToShow(games), 'wt');
  assert.equal(gameToShow(games, 'mc'), 'mc');
  assert.equal(gameToShow(games, 'gone'), 'wt');
  assert.equal(gameToShow(games.filter((g) => g.state !== 'read')), 'sc');
  assert.equal(gameToShow([{ id: 'mc', name: 'Minecraft', state: 'not_here' }]), '');
  assert.equal(gameToShow([]), '');
});

test('what the player changed is marked only where some actions are changed and some not', () => {
  assert.ok(marksChanges(ALL));
  assert.ok(!marksChanges([ROCKETS, FLAPS]));
  assert.ok(!marksChanges([BAIL, RELOAD]));
});

test('free keys only where the file has all of the game’s keys, and every key name in it is known', () => {
  assert.equal(noFree({ complete: true, unknown: 0 }), '');
  assert.equal(noFree({ complete: true }), '', 'no unknown names said: none');
  assert.equal(noFree({ complete: false, unknown: 0 }), 'changes');
  assert.equal(noFree({ complete: false, unknown: 2 }), 'changes', 'the changes only say it first');
  assert.equal(noFree({ complete: false, holds: 'changes' }), 'changes');
  assert.equal(noFree({ complete: false, holds: 'all', unknown: 2 }), 'part', 'a file that holds all the keys, not read whole');
  assert.equal(noFree({ complete: true, holds: 'all' }), '');
  assert.equal(noFree({ complete: true, unknown: 1 }), 'unknown', 'a name Candela doesn’t know may be a key that looks free');
});
