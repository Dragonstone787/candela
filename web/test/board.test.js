// The drawn keyboard: what is where at each size (lib/board.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SIZES, boardOf, keyLines, nextOn, onPlace } from '../js/lib/board.js';

/** What the service says with a German layout on. */
const KEYS = {
  KeyY: { key: 'Z' }, KeyZ: { key: 'Y' }, KeyQ: { key: 'Q' }, Semicolon: { key: 'Oem3', sign: 'Ö' }, PageUp: { key: 'PageUp' }, Numpad7: { key: 'Numpad7' },
  NumpadAdd: { key: 'NumpadPlus' }, F13: { key: 'F13' }, AudioVolumeUp: { key: 'VolumeUp' }, Digit1: { key: '1' },
};
const kind = (/** @type {string} */ size, more = {}) => ({ size, iso: false, ...more });
const at = (/** @type {any} */ board, /** @type {string} */ id) => board.keys.find((/** @type {any} */ k) => k.id === id);

test('no two keys of a size share a place, and none is there twice', () => {
  for (const size of SIZES) {
    for (const iso of [false, true]) {
      const { keys, w, h } = boardOf(kind(size, { iso }), KEYS);
      assert.equal(new Set(keys.map((k) => k.id)).size, keys.length, `${size}: each once`);
      for (const [i, a] of keys.entries()) {
        assert.ok(a.x >= 0 && a.y >= 0 && a.x + a.w <= w && a.y + a.h <= h, `${size}: ${a.id} is inside`);
        for (const b of keys.slice(i + 1)) {
          const apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
          assert.ok(apart, `${size}${iso ? ' ISO' : ''}: ${a.id} and ${b.id}`);
        }
      }
    }
  }
});

test('each size has the keys it is known for', () => {
  const count = Object.fromEntries(SIZES.map((s) => [s, boardOf(kind(s), KEYS).keys.length]));
  assert.deepEqual(count, { 100: 104, 96: 100, 80: 87, 75: 84, 65: 68, 60: 61 });
  assert.equal(boardOf(kind('100', { iso: true }), KEYS).keys.length, 105, 'Europe has one more');
  const [full, compact] = [boardOf(kind('100'), KEYS), boardOf(kind('96'), KEYS)];
  assert.deepEqual([full.w, full.h], [22.5, 6.25]);
  assert.deepEqual([compact.w, compact.h], [19, 6]);
});

test('the European shape has a high Enter, with the key left of it on the row below', () => {
  const b = boardOf(kind('80', { iso: true }), KEYS);
  const enter = at(b, 'Enter');
  assert.deepEqual([enter.h, enter.step], [2, 0.25]);
  assert.ok(at(b, 'IntlBackslash'));
  assert.equal(at(b, 'Backslash').y, enter.y + 1);
  assert.equal(at(b, 'Backslash').x + 1, enter.x);
});

test('what stands on a key follows the layout in use', () => {
  const b = boardOf(kind('100'), KEYS);
  assert.deepEqual([at(b, 'KeyY').label, at(b, 'KeyZ').label, at(b, 'Semicolon').label], ['Z', 'Y', 'Ö']);
  assert.deepEqual([at(b, 'PageUp').label, at(b, 'Numpad7').label, at(b, 'NumpadAdd').label], ['PgUp', '7', '+']);
  assert.equal(at(b, 'Numpad7').name, 'Num 7', 'its name says which 7');
  assert.deepEqual([at(b, 'ShiftLeft').label, at(b, 'ShiftLeft').name], ['⇧', 'Shift']);
  assert.deepEqual(onPlace('AudioVolumeUp', KEYS), { label: 'Volume +', name: 'Volume +', icon: 'volume' });
});

test('an Fn key stands where the keyboard has it', () => {
  assert.ok(at(boardOf(kind('100'), KEYS), 'MetaRight'));
  const b = boardOf(kind('100', { has_fn: true }), KEYS);
  assert.ok(at(b, 'Fn') && !at(b, 'MetaRight'));
});

test('macro keys stand beside the others, and a knob over the number pad', () => {
  const extras = [
    ...[1, 2, 3, 4, 5].map((n) => ({ name: `G${n}`, side: 'left' })), { name: 'Profile', side: 'top_left' },
    { name: 'F13', code: 'F13', side: 'top_right' }, { name: 'Knob', side: 'top_right' },
  ];
  const b = boardOf(kind('100', { extras }), KEYS);
  assert.deepEqual([at(b, 'extra:G1').x, at(b, 'Escape').x], [0, 1.25], 'the whole drawing moves over for them');
  assert.equal(at(b, 'extra:G1').y, at(b, 'Digit1').y);
  assert.equal(at(b, 'extra:Profile').y, 0);
  assert.equal(at(b, 'F13').x, at(b, 'NumLock').x);
  assert.equal(at(b, 'F13').y, at(b, 'Escape').y);
  assert.deepEqual([at(b, 'extra:Knob').round, at(b, 'extra:Knob').label, at(b, 'extra:Knob').name], [true, '', 'Knob']);
  // Eighteen of them: three columns, down to the last row.
  const many = boardOf(kind('100', { extras: Array.from({ length: 18 }, (_, i) => ({ name: `G${i + 1}`, side: 'left' })) }), KEYS);
  assert.deepEqual([at(many, 'extra:G7').x, at(many, 'extra:G7').y, at(many, 'extra:G18').x], [1, 0, 2]);
});

test('a key the keyboard itself tells of has a sign or a short name, and the name hotkeys have for it', () => {
  const extras = [
    { name: 'G1', side: 'left', key: 'G1' }, { name: 'Profile', side: 'top_right', key: 'Profile' }, { name: 'WinLock', side: 'top_right', key: 'WinLock' },
    { name: 'MacroRecord', side: 'top_right', key: 'MacroRecord' }, { name: 'Dial', side: 'top_right', key: 'DialPress', turns: ['DialLeft', 'DialRight'] },
    { name: 'KeyboardVolumeUp', code: 'AudioVolumeUp', side: 'top_right', key: 'KeyboardVolumeUp' },
  ];
  const b = boardOf(/** @type {any} */ (kind('100', { extras })), KEYS);
  const drawn = (/** @type {string} */ id) => {
    const { label, name, icon, own, turns, round, code } = at(b, id);
    return { label, name, icon, own, turns, round, code };
  };
  const plain = { icon: undefined, turns: undefined, round: undefined, code: '' };
  assert.deepEqual(drawn('extra:G1'), { ...plain, label: 'G1', name: 'G1', own: 'G1' });
  assert.deepEqual([at(b, 'extra:Profile').icon, at(b, 'extra:Profile').name], ['profiles', 'Profile key']);
  assert.deepEqual([at(b, 'extra:WinLock').icon, at(b, 'extra:WinLock').name], ['lock', 'Win lock']);
  assert.deepEqual(drawn('extra:MacroRecord'), { ...plain, label: 'MR', name: 'Macro recording', own: 'MacroRecord' });
  assert.deepEqual(drawn('extra:Dial'), { ...plain, label: '', name: 'Knob', own: 'DialPress', turns: ['DialLeft', 'DialRight'], round: true });
  // Windows may see a media key as well: it is at its place, and called as Windows' own.
  assert.deepEqual(drawn('AudioVolumeUp'), { ...plain, label: 'Volume +', name: 'Volume +', icon: 'volume', own: 'KeyboardVolumeUp', code: 'AudioVolumeUp' });
  // An ordinary key and one that only has a light aren't among them.
  assert.equal(at(b, 'KeyQ').own, undefined);
  assert.equal(at(boardOf(/** @type {any} */ (kind('100', { extras: [{ name: 'G1', side: 'left' }] })), KEYS), 'extra:G1').own, undefined);
});

test('the arrow keys go to the next key as the eye does', () => {
  const { keys } = boardOf(kind('100'), KEYS);
  const go = (/** @type {string} */ from, /** @type {any} */ way) => nextOn(keys, from, way);
  assert.equal(go('KeyQ', 'right'), 'KeyW');
  assert.equal(go('KeyQ', 'down'), 'KeyA');
  assert.equal(go('KeyA', 'up'), 'KeyQ');
  assert.equal(go('Enter', 'right'), 'Numpad4');
  assert.equal(go('Backspace', 'right'), 'Insert');
  assert.equal(go('F1', 'down'), 'Digit2');
  assert.equal(go('Escape', 'left'), 'Escape');
  assert.equal(go('KeyG', 'first'), 'CapsLock');
  assert.equal(go('Digit5', 'last'), 'NumpadSubtract');
  assert.equal(go('nowhere', 'left'), 'nowhere');
});

test('a word on a key: two lines broken at spaces, a word too long cut, a stub of three letters left out', () => {
  // Each letter 5 wide, "…" too.
  const fit = (/** @type {string} */ text, /** @type {number} */ width, lines = 2) => keyLines(text, width, (x) => x.length * 5, lines);
  assert.deepEqual(fit('Landing gear', 40), ['Landing', 'gear']);
  assert.deepEqual(fit('Yaw left', 40), ['Yaw left']);
  assert.deepEqual(fit('Power to engines now', 40), ['Power to', 'engines…'], 'what is left over ends the last line');
  assert.deepEqual(fit('Supercruise', 40), ['Supercr…'], 'a word too long for its line is cut, and nothing comes after it');
  assert.deepEqual(fit('Throttle up', 20), [], '"Thr…" says nothing');
  assert.deepEqual(fit('Landing gear up', 40, 1), ['Landing…'], 'one line where the key has room for one');
  assert.deepEqual(fit('Yaw left', 23, 1), [], '"Yaw…" is a stub too');
  assert.deepEqual(fit('Galaxy map', 40, 0), []);
  assert.deepEqual(fit('Jump', 40), ['Jump']);
});
