// A keyboard's key test without the page (lib/key-test.js): keys down and pressed by
// their place, a held key's repeats as one press, AltGr's made-up left Ctrl, Print
// Screen that comes only as it is let go, keys without a place, the keys only the
// keyboard tells of, the count, the most at once, a lost keyboard and starting over.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { boardOf } from '../js/lib/board.js';
import { ALTGR_MS, KeyTest, arrives } from '../js/lib/key-test.js';

/** A German keyboard's keys, enough for the names. */
const KEYS = { KeyY: { key: 'Z' }, KeyZ: { key: 'Y' }, F13: { key: 'F13' }, AudioVolumeUp: { key: 'VolumeUp' }, PrintScreen: { key: 'PrintScreen' } };
const full = () => new KeyTest(boardOf({ size: '100', iso: true }, KEYS), KEYS);

test('keys go down and up by their place; a repeat is no new press; the most at once', () => {
  const kt = full();
  assert.deepEqual(kt.count, { pressed: 0, of: 105 });
  assert.equal(kt.any, false);
  assert.equal(kt.keyDown({ code: 'KeyY', key: 'z', timeStamp: 10 }), true);
  assert.deepEqual([...kt.down], ['KeyY']);
  // What the layout makes of it doesn't matter: the place, named as the drawing names it.
  assert.deepEqual(kt.last, { id: 'KeyY', name: 'Z', code: 'KeyY' });
  assert.equal(kt.keyDown({ code: 'KeyY', key: 'z', repeat: true, timeStamp: 500 }), false, 'a repeat');
  kt.keyDown({ code: 'ShiftLeft', key: 'Shift', timeStamp: 600 });
  kt.keyDown({ code: 'KeyA', key: 'A', timeStamp: 700 });
  assert.equal(kt.most, 3);
  assert.equal(kt.keyUp({ code: 'KeyY', key: 'z' }), '');
  assert.equal(kt.keyUp({ code: 'KeyA', key: 'a' }), '');
  assert.deepEqual([...kt.down], ['ShiftLeft']);
  assert.deepEqual([...kt.pressed].sort(), ['KeyA', 'KeyY', 'ShiftLeft']);
  assert.deepEqual(kt.count, { pressed: 3, of: 105 });
  assert.equal(kt.most, 3, 'stays the most');
  // A key held as the test began comes as a repeat first: one press.
  assert.equal(kt.keyDown({ code: 'KeyB', key: 'b', repeat: true, timeStamp: 800 }), true);
  assert.equal(kt.keyDown({ code: 'KeyB', key: 'b', repeat: true, timeStamp: 830 }), false);
});

test('AltGr on Windows: the left Ctrl made up just before the right Alt is taken back, its letting go too', () => {
  const kt = full();
  kt.keyDown({ code: 'KeyQ', key: 'q', timeStamp: 100 });
  kt.keyUp({ code: 'KeyQ', key: 'q' });
  // As Windows sends AltGr: ControlLeft, then at once AltRight (key "AltGraph").
  kt.keyDown({ code: 'ControlLeft', key: 'Control', timeStamp: 1000 });
  kt.keyDown({ code: 'AltRight', key: 'AltGraph', timeStamp: 1000 });
  assert.deepEqual([...kt.down], ['AltRight']);
  assert.ok(!kt.pressed.has('ControlLeft'), 'the left Ctrl is not marked');
  assert.equal(kt.most, 1);
  assert.equal(kt.last?.id, 'AltRight');
  // Held: both repeat.
  kt.keyDown({ code: 'ControlLeft', key: 'Control', repeat: true, timeStamp: 1500 });
  kt.keyDown({ code: 'AltRight', key: 'AltGraph', repeat: true, timeStamp: 1500 });
  assert.deepEqual([...kt.down], ['AltRight']);
  // Let go: the made-up Ctrl's letting go is no key that was never down.
  assert.equal(kt.keyUp({ code: 'ControlLeft', key: 'Control' }), '');
  assert.equal(kt.keyUp({ code: 'AltRight', key: 'AltGraph' }), '');
  assert.ok(!kt.pressed.has('ControlLeft'));
  assert.deepEqual([...kt.pressed].sort(), ['AltRight', 'KeyQ']);
  // A left Ctrl pressed by itself, then the right Alt a while later: both are keys.
  kt.keyDown({ code: 'ControlLeft', key: 'Control', timeStamp: 3000 });
  kt.keyDown({ code: 'AltRight', key: 'Alt', timeStamp: 3000 + ALTGR_MS + 50 });
  assert.deepEqual([...kt.down].sort(), ['AltRight', 'ControlLeft']);
  assert.equal(kt.keyUp({ code: 'ControlLeft', key: 'Control' }), '');
  assert.ok(kt.pressed.has('ControlLeft'));
  // A left Ctrl pressed before already stays pressed when AltGr's comes.
  kt.keyUp({ code: 'AltRight', key: 'Alt' });
  kt.keyDown({ code: 'ControlLeft', key: 'Control', timeStamp: 5000 });
  kt.keyDown({ code: 'AltRight', key: 'AltGraph', timeStamp: 5001 });
  assert.ok(kt.pressed.has('ControlLeft'));
  assert.deepEqual([...kt.down], ['AltRight']);
});

test('Print Screen comes only as it is let go: a key let go that was never down was pressed', () => {
  const kt = full();
  assert.equal(kt.keyUp({ code: 'PrintScreen', key: 'PrintScreen' }), 'PrintScreen');
  assert.ok(kt.pressed.has('PrintScreen'));
  assert.deepEqual([...kt.down], []);
  assert.deepEqual(kt.last, { id: 'PrintScreen', name: 'PrtSc', code: 'PrintScreen' });
});

test('a key without a place on the drawing is listed, by its place and name, once', () => {
  const kt = new KeyTest(boardOf({ size: '80', iso: false }, KEYS), KEYS);
  kt.keyDown({ code: 'F13', key: 'F13' });
  kt.keyUp({ code: 'F13', key: 'F13' });
  kt.keyDown({ code: 'Numpad5', key: '5' });
  kt.keyDown({ code: 'AudioVolumeUp', key: 'AudioVolumeUp' });
  kt.keyDown({ code: '', key: 'LaunchMail' });
  kt.keyDown({ code: 'F13', key: 'F13' });
  assert.deepEqual(kt.loose, [
    { id: 'F13', code: 'F13', name: 'F13' },
    { id: 'Numpad5', code: 'Numpad5', name: 'Numpad5' },
    { id: 'AudioVolumeUp', code: 'AudioVolumeUp', name: 'Volume +' },
    { id: 'key:LaunchMail', code: '', name: 'LaunchMail' },
  ]);
  // Not among the drawing's keys.
  assert.deepEqual(kt.count, { pressed: 0, of: 87 });
  assert.equal(kt.any, true);
});

test('a key only the keyboard tells of: the drawing’s key that has it, its knob’s turns; else listed', () => {
  const kind = { size: '100', iso: false, extras: [
    { name: 'G1', side: /** @type {const} */ ('left'), key: 'G1' },
    { name: 'Dial', side: /** @type {const} */ ('top_right'), key: 'DialPress', turns: /** @type {[string, string]} */ (['DialLeft', 'DialRight']) },
  ] };
  const kt = new KeyTest(boardOf(kind, KEYS), KEYS);
  assert.equal(kt.hasOwn, true);
  assert.equal(full().hasOwn, false);
  assert.equal(kt.heard('G1'), 'extra:G1');
  assert.equal(kt.heard('Ctrl+DialLeft'), 'extra:Dial');
  assert.deepEqual(kt.last, { id: 'extra:Dial', name: 'Knob left', code: '' });
  assert.equal(kt.heard('DialPress'), 'extra:Dial');
  assert.equal(kt.last?.name, 'Knob');
  assert.deepEqual([...kt.pressed].sort(), ['extra:Dial', 'extra:G1']);
  assert.deepEqual([...kt.down], [], 'never down: there is no letting go');
  assert.equal(kt.heard('Profile'), 'own:Profile');
  assert.deepEqual(kt.loose, [{ id: 'own:Profile', code: '', name: 'Profile key', own: 'Profile' }]);
});

test('a lost keyboard lets go of what was down; Start over clears what was pressed', () => {
  const kt = full();
  kt.keyDown({ code: 'KeyW', key: 'w' });
  kt.keyDown({ code: 'MetaLeft', key: 'Meta' });
  kt.keyDown({ code: 'F13', key: 'F13' });
  kt.release();
  assert.deepEqual([...kt.down], []);
  assert.deepEqual([...kt.pressed].sort(), ['F13', 'KeyW', 'MetaLeft'], 'the Windows key is marked');
  kt.clear();
  assert.deepEqual([kt.pressed.size, kt.loose.length, kt.last, kt.most, kt.any], [0, 0, null, 0, false]);
  // After a lost keyboard, the key's letting go never comes; pressed again, it is down.
  kt.keyDown({ code: 'KeyW', key: 'w' });
  assert.deepEqual([...kt.down], ['KeyW']);
});

test('the count is of the keys that can arrive: not Fn, nor a key without a place that the keyboard does not tell of', () => {
  const board = boardOf({ size: '100', iso: true, has_fn: true, extras: [
    { name: 'G1', side: 'left' }, { name: 'G2', key: 'G2', side: 'left' }, { name: 'F13', code: 'F13', side: 'top_right' },
    { name: 'Dial', key: 'DialPress', turns: ['DialLeft', 'DialRight'], side: 'top_left' }, { name: 'Knob', side: 'top_right' },
  ] }, KEYS);
  const never = board.keys.filter((k) => !arrives(k)).map((k) => k.id).sort();
  assert.deepEqual(never, ['Fn', 'extra:G1', 'extra:Knob']);
  const kt = new KeyTest(board, KEYS);
  // 105 places, Fn among them, and five more: 110 drawn, 107 that can arrive.
  assert.equal(board.keys.length, 110);
  assert.deepEqual(kt.count, { pressed: 0, of: 107 });
  kt.heard('G2');
  kt.keyDown({ code: 'F13', key: 'F13' });
  // A keyboard that does tell of its Fn is not counted for it, and loses nothing.
  kt.keyDown({ code: 'Fn', key: 'Fn' });
  assert.deepEqual(kt.count, { pressed: 2, of: 107 });
  assert.ok(kt.pressed.has('Fn'));
});
