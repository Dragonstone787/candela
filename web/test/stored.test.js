// The keys a keyboard keeps itself: what they do in words, and the drawn layers
// (lib/stored.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  baseLayer, cellOf, choices, doing, drawnLayer, forOtherSystem, keyName, layerName, layerOrder, numberAt, plainNumber, sameSpot, spotName, spotsOf, swapped, undone,
} from '../js/lib/stored.js';

/** What the service says with a German layout on. */
const KEYS = { KeyY: { key: 'Z' }, KeyZ: { key: 'Y' }, Escape: undefined, AudioVolumeUp: { key: 'VolumeUp' }, AudioVolumeDown: { key: 'VolumeDown' }, AudioVolumeMute: { key: 'VolumeMute' }, F5: { key: 'F5' } };
const NUMBERS = {
  0: { is: 'nothing' }, 1: { is: 'below' }, 28: { is: 'key', code: 'KeyY' }, 29: { is: 'key', code: 'KeyZ' }, 41: { is: 'key', code: 'Escape' }, 57: { is: 'key', code: 'CapsLock' },
  62: { is: 'key', code: 'F5' }, 168: { is: 'key', code: 'AudioVolumeMute' }, 169: { is: 'key', code: 'AudioVolumeUp' }, 170: { is: 'key', code: 'AudioVolumeDown' },
  224: { is: 'key', code: 'ControlLeft' }, 228: { is: 'key', code: 'ControlRight' }, 262: { is: 'key', code: 'KeyC', with: ['Ctrl'] },
  21025: { is: 'layer', how: 'held', layer: 1 }, 21027: { is: 'layer', how: 'held', layer: 3 }, 30752: { is: 'named', name: 'light_toggle' },
};
/** A tiny keyboard: Y, Z, F5, an Fn key and a knob. */
const view = (more = {}) => ({
  name: 'Tiny',
  board: {
    width: 5, height: 1, knobs: [{ cell: '0.4', x: 4, y: 0, w: 1, h: 1 }],
    keys: [{ cell: '0.0', x: 0, y: 0, w: 1, h: 1 }, { cell: '0.1', x: 1, y: 0, w: 1, h: 1 }, { cell: '0.2', x: 2, y: 0, w: 1, h: 1 }, { cell: '0.3', x: 3, y: 0, w: 1, h: 1 }],
  },
  layers: [{ role: 'mac' }, { role: 'mac_fn' }, { role: 'windows' }, { role: 'windows_fn' }],
  in_use: 2,
  map: { '0.0': [28, 1, 28, 1], '0.1': [29, 1, 29, 30752], '0.2': [30752, 62, 62, 1], '0.3': [21025, 1, 21027, 1], '0.4': [168, 0, 168, 1] },
  turns: [[[170, 169], [170, 169], [170, 169], [1, 1]]],
  numbers: NUMBERS, offered: [{ group: 'typing', numbers: [28, 29] }, { group: 'none', numbers: [0, 1] }], copy: null, changed: [], elsewhere: 0, ...more,
});
/** @param {string} cell @param {number} layer */
const key = (cell, layer = 2) => ({ layer, cell });
/** @param {any} does @param {any} [more] */
const says = (does, more) => doing(view({ numbers: { ...NUMBERS, 5: does }, ...more }), 5, key('0.0'), KEYS);

test('a key says what it types with the layout in use', () => {
  assert.deepEqual(doing(view(), 28, key('0.0'), KEYS), { text: 'Z', label: 'Z' });
  assert.deepEqual(says({ is: 'key', code: 'KeyY', with: ['Shift', 'Ctrl'] }), { text: 'Ctrl+Shift+Z', label: 'Ctrl+Shift+Z' });
  assert.deepEqual(says({ is: 'key', code: 'ControlLeft' }), { text: 'Ctrl (left)', label: 'Ctrl' });
  assert.deepEqual(says({ is: 'key', code: 'AudioVolumeUp' }), { text: 'Volume +', label: 'Volume +', icon: 'volume' });
  assert.deepEqual(says({ is: 'key', code: 'IntlYen' }), { text: '¥', label: '¥' });
  assert.deepEqual(says({ is: 'key', code: 'CapsLock' }), { text: 'Caps Lock', label: 'Caps' });
});

test('everything else says it in words', () => {
  assert.equal(says({ is: 'tap_with', code: 'KeyY', with: ['Ctrl'] }).text, 'Z; held: Ctrl');
  assert.equal(says({ is: 'tap_layer', code: 'KeyY', layer: 3 }).text, 'Z; held: Windows with Fn');
  assert.equal(says({ is: 'next_with', with: ['Shift'] }).text, 'Shift for the next key');
  assert.deepEqual(says({ is: 'layer', how: 'held', layer: 3 }), { text: 'Windows with Fn, while held', label: 'Fn' });
  assert.equal(says({ is: 'layer', how: 'held', layer: 1, with: ['Alt'] }).text, 'Mac with Fn and Alt, while held');
  assert.deepEqual(says({ is: 'layer', how: 'toggle', layer: 0 }), { text: 'Mac, on and off', label: 'L0' });
  assert.deepEqual(says({ is: 'macro', n: 0 }), { text: 'Macro 1', label: 'M1' });
  assert.deepEqual(says({ is: 'unknown' }), { text: 'Something Candela doesn’t know (0005)', label: '?' });
  for (const [name, text, face] of [
    ['mail', 'Mail', '✉'], ['mouse_7', 'Mouse button 7', 'Mouse button 7'], ['bluetooth_2', 'Bluetooth 2', 'BT2'], ['profile_1', 'Profile 1', 'P1'],
    ['bracket_ctrl_left', '(; held: Ctrl', '(; held: Ctrl'], ['enter_shift', 'Enter; held: Shift', 'Enter; held: Shift'], ['screen_darker', 'Screen darker', '☀\ufe0e−'],
  ]) {
    const got = says({ is: 'named', name });
    assert.deepEqual([got.text, got.label], [text, face], name);
  }
  assert.equal(says({ is: 'named', name: 'light_toggle' }).icon, 'lighting');
});

test('a key that does what the layer below does is faint and says which', () => {
  assert.deepEqual(doing(view(), 1, key('0.0', 3), KEYS), { text: 'As on “Windows”: Z', label: 'Z', faint: true });
  assert.deepEqual(doing(view(), 1, key('0.2', 1), KEYS), { text: 'As on “Mac”: Lighting on or off', label: 'Lighting on or off', icon: 'lighting', faint: true });
  assert.deepEqual(doing(view(), 1, { layer: 3, knob: 0, turn: 'right' }, KEYS), { text: 'As on “Windows”: Volume +', label: 'Volume +', icon: 'volume', faint: true });
  assert.equal(doing(view(), 1, key('0.0'), KEYS).text, 'As on the layer below, and there is none');
  assert.deepEqual(doing(view(), 0, key('0.0'), KEYS), { text: 'Nothing', label: '', faint: true });
});

test('the layers are named by what they are for, the one in use first', () => {
  assert.deepEqual(layerOrder(view()), [2, 3, 0, 1]);
  assert.deepEqual(layerOrder(view({ in_use: 0 })), [0, 1, 2, 3]);
  assert.deepEqual(layerOrder(view({ in_use: null })), [2, 3, 0, 1], 'without its word, Windows');
  assert.deepEqual([forOtherSystem(view(), 0), forOtherSystem(view(), 3), forOtherSystem(view({ in_use: null }), 0)], [true, false, false]);
  const one = view({ layers: ['base', 'fn', 'empty', 'empty'].map((role) => ({ role })), in_use: 0 });
  assert.deepEqual([0, 1, 2].map((l) => layerName(one, l)), ['Without Fn', 'With Fn', 'Layer 2']);
  const many = view({ layers: ['mac', 'windows', 'fn', 'fn', 'fn'].map((role) => ({ role })), in_use: 1 });
  assert.deepEqual([layerOrder(many), layerName(many, 3)], [[1, 0, 2, 3, 4], 'With Fn 2']);
  const unknown = view({ layers: [{ role: null }, { role: null }], in_use: null });
  assert.deepEqual([baseLayer(unknown), layerOrder(unknown), layerName(unknown, 1)], [0, [0, 1], 'Layer 1']);
});

test('a key is called what is printed on it, whatever it does now', () => {
  const changed = view({ map: { ...view().map, '0.0': [28, 1, 29, 1] }, changed: [{ at: key('0.0'), first: 28 }] });
  assert.deepEqual([keyName(changed, '0.0', KEYS), keyName(changed, '0.2', KEYS), keyName(changed, '0.4', KEYS)], ['Z', 'F5', 'Knob']);
  assert.equal(keyName(view({ in_use: 0 }), '0.2', KEYS), 'F5', 'the F keys are printed as such on the Mac too');
  assert.deepEqual(spotsOf(view(), '0.4', 2).map((at) => spotName(view(), at, KEYS)), ['Knob turned left', 'Knob turned right', 'Knob pressed']);
  assert.equal(spotName(view(), key('0.1'), KEYS), 'Y');
  assert.equal(keyName(view(), '0.3', KEYS), 'Fn', 'not what it does with the layers');
});

test('the drawing shows a layer, the knob with what turning it does', () => {
  const { w, h, keys } = drawnLayer(view(), 3, KEYS);
  assert.deepEqual([w, h, keys.length], [5, 1, 5]);
  assert.deepEqual(keys[0], { id: '0.0', code: '', name: 'Z', x: 0, y: 0, w: 1, h: 1, label: 'Z', faint: true });
  assert.deepEqual([keys[1].icon, keys[1].faint], ['lighting', undefined]);
  assert.deepEqual([keys[4].round, keys[4].icon, keys[4].name], [true, 'volume', 'Knob']);
  assert.deepEqual(spotsOf(view(), '0.4', 2), [{ layer: 2, knob: 0, turn: 'left' }, { layer: 2, knob: 0, turn: 'right' }, key('0.4')]);
  // A knob whose turning the keyboard doesn't tell, and one that can't be pressed.
  assert.deepEqual(spotsOf(view({ turns: [] }), '0.4', 2), [key('0.4')]);
  const dial = view({ board: { ...view().board, knobs: [{ x: 4, y: 0, w: 1, h: 1 }] } });
  assert.deepEqual(spotsOf(dial, 'knob:0', 2).map((s) => s.turn), ['left', 'right']);
});

test('changes are what the service asks for', () => {
  const swap = swapped(view(), 2, '0.0', '0.1');
  assert.deepEqual(swap, [{ at: key('0.0'), was: 28, to: 29 }, { at: key('0.1'), was: 29, to: 28 }]);
  assert.deepEqual(swapped(view(), 3, '0.0', '0.3'), [], 'both do the same there');
  const after = view({ map: { ...view().map, '0.0': [28, 1, 29, 1], '0.1': [29, 1, 28, 30752] } });
  assert.deepEqual(undone(view(), after, swap.map((c) => c.at)), [{ at: key('0.0'), was: 29, to: 28 }, { at: key('0.1'), was: 28, to: 29 }]);
  assert.deepEqual([plainNumber(view(), 'KeyC'), plainNumber(view(), 'KeyZ'), cellOf(view(), 2, 'KeyZ'), cellOf(view(), 3, 'KeyZ')], [null, 29, '0.1', '']);
  assert.equal(numberAt(view(), { layer: 0, knob: 0, turn: 'left' }), 170);
  assert.ok(sameSpot(key('0.0'), key('0.0')) && !sameSpot(key('0.0'), key('0.0', 1)) && !sameSpot(key('0.0'), { layer: 2, knob: 0, turn: 'left' }));
});

test('the list to choose from is in groups, in words', () => {
  assert.deepEqual(choices(view(), key('0.0'), KEYS), [
    { value: '28', group: 'Letters, digits and signs', label: 'Z' }, { value: '29', group: 'Letters, digits and signs', label: 'Y' },
    { value: '0', group: 'Nothing', label: 'Nothing' }, { value: '1', group: 'Nothing', label: 'Same as on the layer below' },
  ]);
});
