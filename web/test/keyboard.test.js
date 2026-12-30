// Keyboard layouts (js/lib/keyboard.js): the shape of the drawn keyboard, what stands on
// its keys, moving between them, the swaps, names, and which ready-made layouts are
// offered for a keyboard.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  MAX_NAME, altgrLetters, freeName, keyName, keyboardRows, languageName, likelyPrinted, likelyShape, nextKey, onKey, readyMade, swapped,
} from '../js/lib/keyboard.js';

/** A key as the service describes one: what it types alone, with Shift, with AltGr, with both. @param {(string | null)[]} typed */
const key = (...typed) => {
  const [plain, shift, altgr, shift_altgr] = typed.map((text) => (text === null || text === undefined ? null : { text }));
  return { code: 'KeyA', changed: false, plain: plain ?? null, shift: shift ?? null, altgr: altgr ?? null, shift_altgr: shift_altgr ?? null };
};

test('each shape’s rows are 15 keys wide, with every key once', () => {
  for (const shape of ['iso', 'ansi']) {
    for (const ro of [false, true]) {
      const rows = keyboardRows(shape, { ro });
      assert.deepEqual(rows.map((r) => r.reduce((w, k) => w + k.w, 0)), [60, 60, 60, 60], `${shape} ${ro}`);
      const codes = rows.flat().map((k) => k.code).filter(Boolean);
      assert.equal(new Set(codes).size, codes.length);
      // The key beside the left Shift is on European keyboards only.
      assert.equal(codes.includes('IntlBackslash'), shape === 'iso');
      assert.equal(codes.length, 47 + (shape === 'iso' ? 1 : 0) + (ro ? 1 : 0));
      assert.ok(codes.includes('Backslash'));
    }
  }
  assert.equal(likelyShape('00000409'), 'ansi');
  assert.equal(likelyShape('00020409'), 'ansi');
  assert.equal(likelyShape('00000407'), 'iso');
  assert.equal(likelyShape(null), 'iso');
});

test('what stands on a key: a letter once, else both signs; AltGr’s beside them', () => {
  assert.deepEqual(onKey(key('q', 'Q', '@')), { letter: true, plain: '', shift: 'Q', altgr: '@', shiftAltgr: '' });
  assert.deepEqual(onKey(key('7', '/', '{')), { letter: false, plain: '7', shift: '/', altgr: '{', shiftAltgr: '' });
  assert.deepEqual(onKey(key('ß', '?', '\\', 'ẞ')), { letter: false, plain: 'ß', shift: '?', altgr: '\\', shiftAltgr: 'ẞ' });
  // The other case of AltGr's letter says nothing new.
  assert.deepEqual(onKey(key('a', 'A', 'ą', 'Ą')), { letter: true, plain: '', shift: 'A', altgr: 'ą', shiftAltgr: '' });
  // A letter without case, and signs nobody sees.
  assert.deepEqual(onKey(key('あ', 'あ')), { letter: false, plain: '', shift: 'あ', altgr: '', shiftAltgr: '' });
  assert.equal(onKey(key(' ', ' ')).shift, '␣');
  assert.equal(onKey(key('\u0301', '\u0301')).shift, '◌\u0301');
  assert.deepEqual(onKey(null), { letter: false, plain: '', shift: '', altgr: '', shiftAltgr: '' });
  assert.equal(keyName(key('7', '/', '{')), '7 / {');
  assert.equal(keyName(key('z', 'Z')), 'Z');
  assert.equal(keyName(undefined), '');
});

test('the arrow keys move to the key beside, above and below, and stop at the edge', () => {
  const rows = keyboardRows('iso');
  assert.equal(nextKey(rows, 'KeyQ', 'right'), 'KeyW');
  assert.equal(nextKey(rows, 'KeyQ', 'left'), 'KeyQ');
  assert.equal(nextKey(rows, 'BracketRight', 'right'), 'BracketRight');
  assert.equal(nextKey(rows, 'KeyG', 'up'), 'KeyT');
  assert.equal(nextKey(rows, 'KeyG', 'down'), 'KeyV');
  assert.equal(nextKey(rows, 'Digit5', 'up'), 'Digit5');
  assert.equal(nextKey(rows, 'KeyX', 'down'), 'KeyX');
  assert.equal(nextKey(rows, 'KeyJ', 'first'), 'KeyA');
  assert.equal(nextKey(rows, 'KeyJ', 'last'), 'Backslash');
  assert.equal(nextKey(rows, 'Nowhere', 'right'), 'Nowhere');
});

test('the same two keys again take the last change back', () => {
  assert.deepEqual(swapped([], 'KeyY', 'KeyZ'), [['KeyY', 'KeyZ']]);
  assert.deepEqual(swapped([['KeyY', 'KeyZ']], 'KeyZ', 'KeyY'), []);
  // Not one further back: what came between may have moved them.
  assert.deepEqual(swapped([['KeyY', 'KeyZ'], ['KeyA', 'KeyY']], 'KeyY', 'KeyZ'), [['KeyY', 'KeyZ'], ['KeyA', 'KeyY'], ['KeyY', 'KeyZ']]);
});

test('a name no other layout has, never too long', () => {
  assert.equal(freeName('US', ['German']), 'US');
  assert.equal(freeName('US with German letters', ['us with german letters', 'US with German letters 2']), 'US with German letters 3');
  const long = '🎹'.repeat(MAX_NAME + 5);
  assert.equal([...freeName(long, [])].length, MAX_NAME);
  const next = freeName(long, [freeName(long, [])]);
  assert.ok([...next].length <= MAX_NAME && next.endsWith(' 2'), next);
});

test('a language is named in the language on show', () => {
  assert.equal(languageName('de-DE', 'en'), 'German (Germany)');
  assert.equal(languageName('de-DE', 'de'), 'Deutsch (Deutschland)');
  assert.equal(languageName('not a tag', 'en'), 'not a tag');
});

/** Windows with the layouts named, the user's own first. @param {string[]} mine @param {string[]} [others] */
const windows = (mine, others = ['00000409', '00020409', '00000407', '00060409', '00010409', '0000040c']) => ({
  windows: [...new Set([...mine, ...others])].map((id) => ({ id, name: id, mine: mine.includes(id), usable: id !== '00000411' })),
  languages: mine.map((id) => ({ tag: id, layouts: [id] })),
});

test('the keyboard on the desk is most likely the first that isn’t an English one', () => {
  assert.equal(likelyPrinted(windows(['00000407', '00000409'])), '00000407');
  assert.equal(likelyPrinted(windows(['00000409', '0000040c'])), '0000040c');
  assert.equal(likelyPrinted(windows(['00000409'])), '00000409');
  // Not one Candela can't draw.
  assert.equal(likelyPrinted(windows(['00000411', '00000409'])), '00000409');
  assert.equal(likelyPrinted({ windows: [], languages: [] }), '');
});

test('the ready-made layouts for a German keyboard', () => {
  const made = readyMade(windows(['00000407', '00000409']), '00000407');
  assert.deepEqual(made, [
    { kind: 'us', base: '00000409', letters: '00000407', accents_at_once: false },
    { kind: 'accents', base: '00020409', letters: '00000407', accents_at_once: true },
    { kind: 'atOnce', base: '00000407', letters: null, accents_at_once: true },
    { kind: 'colemak', base: '00000407', letters: '00060409', accents_at_once: false },
    { kind: 'dvorak', base: '00000407', letters: '00010409', accents_at_once: false },
  ]);
  // Another layout in the list joins them, one Windows lacks or Candela can't change doesn't.
  assert.deepEqual(readyMade(windows(['00000407', '0000040c']), '00000407').filter((r) => r.kind === 'own').map((r) => r.base), ['0000040c']);
  assert.deepEqual(readyMade(windows(['00000407', '00000411'], ['00000409']), '00000407').map((r) => r.kind), ['us', 'atOnce']);
});

test('on an American keyboard: German signs with its letters, and US with accents', () => {
  const made = readyMade(windows(['00000409']), '00000409');
  assert.deepEqual(made.map((r) => [r.kind, r.base, r.letters]), [
    // The same layout again: its drawing has no change, so the page leaves it out.
    ['us', '00000409', null],
    ['accents', '00020409', '00000409'],
    ['atOnce', '00000409', null],
    ['german', '00000407', '00000409'],
    ['colemak', '00000409', '00060409'],
    ['dvorak', '00000409', '00010409'],
  ]);
  assert.equal(readyMade(windows(['00000409', '00000407']), '00000409').filter((r) => r.base === '00000407').length, 1, 'German once');
});

test('AltGr’s letters: those the user’s keyboard has, else the first few', () => {
  const keys = [key('q', 'Q', 'ä', 'Ä'), key('e', 'E', 'é'), key('y', 'Y', 'ü'), key('m', 'M', 'µ'), key('5', '%', '€'), key('s', 'S', 'ß'), key('n', 'N', 'ñ')];
  const german = [key('ü', 'Ü'), key('ä', 'Ä'), key('ß', '?'), key('q', 'Q')];
  assert.deepEqual(altgrLetters(keys, german), ['ä', 'ß', 'ü']);
  assert.deepEqual(altgrLetters(keys, []), ['ä', 'é', 'ß', 'ü']);
  assert.deepEqual(altgrLetters([], german), []);
});
