import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bareKey, clicked, deviceOf, hotkeyParts, hotkeyText, hotkeyWords, isMouse, isTurn, keyWord, mayComeTwice, pressed, sameHotkey, toggled } from '../js/lib/hotkey.js';

/** What a browser says of a key held with AltGr that types a character: neither Ctrl nor Alt, only AltGraph. */
const altGr = (/** @type {object} */ e) => ({ ctrlKey: false, altKey: false, getModifierState: (/** @type {string} */ k) => k === 'AltGraph', ...e });

test('a key press goes to the service by its place, not by what the keyboard’s language types there', () => {
  assert.deepEqual(pressed({ code: 'KeyO', key: 'O', ctrlKey: true, shiftKey: true }),
    { held: ['Ctrl', 'Shift'], key: { code: 'KeyO', ctrl: true, alt: false, shift: true, win: false } });
  // On a German keyboard the key right of T types Z: which hotkey that is, the service says.
  assert.deepEqual(pressed({ code: 'KeyY', key: 'z', altKey: true }).key, { code: 'KeyY', ctrl: false, alt: true, shift: false, win: false });
  // On a French one the 1 types & without Shift.
  assert.deepEqual(pressed({ code: 'Digit1', key: '&', ctrlKey: true }).key, { code: 'Digit1', ctrl: true, alt: false, shift: false, win: false });
  assert.deepEqual(pressed({ code: 'IntlBackslash', key: '<', metaKey: true }), { held: ['Win'], key: { code: 'IntlBackslash', ctrl: false, alt: false, shift: false, win: true } });
  assert.deepEqual(pressed({ code: 'F13', key: 'F13' }), { held: [], key: { code: 'F13', ctrl: false, alt: false, shift: false, win: false } });
});

test('AltGr is Ctrl+Alt, whatever the browser says of the two', () => {
  assert.deepEqual(pressed(altGr({ code: 'KeyQ', key: '@' })), { held: ['Ctrl', 'Alt'], key: { code: 'KeyQ', ctrl: true, alt: true, shift: false, win: false } });
  assert.deepEqual(pressed(altGr({ code: 'KeyQ', key: '@', shiftKey: true })).held, ['Ctrl', 'Alt', 'Shift']);
  assert.deepEqual(pressed(altGr({ code: 'AltRight', key: 'AltGraph' })), { held: ['Ctrl', 'Alt'], key: null }, 'held alone, it is no key yet');
});

test('while only modifiers are down there is no key yet', () => {
  assert.deepEqual(pressed({ code: 'ShiftLeft', key: 'Shift', ctrlKey: true, shiftKey: true }), { held: ['Ctrl', 'Shift'], key: null });
  assert.deepEqual(pressed({ code: 'MetaLeft', key: 'Meta', metaKey: true }), { held: ['Win'], key: null });
  assert.deepEqual(pressed({ code: 'ControlRight', key: 'Control' }), { held: [], key: null });
  assert.deepEqual(pressed({ code: '', key: 'Alt', altKey: true }), { held: ['Alt'], key: null }, 'without a place too');
});

test('a key without a place goes by its name, as a macro program sends it', () => {
  assert.deepEqual(pressed({ code: '', key: 'F13' }), { held: [], key: { key: 'F13' } });
  assert.deepEqual(pressed({ code: '', key: 'F14', ctrlKey: true, altKey: true }).key, { key: 'Ctrl+Alt+F14' });
  assert.deepEqual(pressed({ code: 'Unidentified', key: ' ', ctrlKey: true }).key, { key: 'Ctrl+Space' });
  assert.deepEqual(pressed({ code: '', key: 'Unidentified' }), { held: [], key: null });
});

test('a key is split into its parts, the modifiers first in the service’s order', () => {
  assert.deepEqual(hotkeyParts('Ctrl+Shift+O'), ['Ctrl', 'Shift', 'O']);
  assert.deepEqual(hotkeyParts('shift+control+o'), ['Ctrl', 'Shift', 'O']);
  assert.deepEqual(hotkeyParts('Windows+Alt+F13'), ['Alt', 'Win', 'F13']);
  assert.deepEqual(hotkeyParts('Ctrl+Shift+'), ['Ctrl', 'Shift'], 'only modifiers yet');
  assert.deepEqual(hotkeyParts(''), []);
  assert.deepEqual(hotkeyParts('ScrollLock'), ['ScrollLock']);
});

test('a key shows what stands on it', () => {
  assert.deepEqual(hotkeyWords('Ctrl+Alt+Oem3', 'Ö'), ['Ctrl', 'Alt', 'Ö']);
  assert.equal(hotkeyText('Ctrl+Alt+Oem3', 'Ö'), 'Ctrl+Alt+Ö');
  assert.equal(hotkeyText('Ctrl+PageUp', null), 'Ctrl+PgUp');
  assert.equal(hotkeyText('Shift+Numpad7'), 'Shift+Num 7');
  assert.equal(hotkeyText('Ctrl+Alt+Left'), 'Ctrl+Alt+←');
  assert.equal(hotkeyText('Ctrl+Alt+G'), 'Ctrl+Alt+G');
  assert.equal(hotkeyText('Ctrl+Alt', 'Ö'), 'Ctrl+Alt', 'a sign belongs to the key, not to a modifier');
  assert.equal(keyWord('F13'), 'F13');
  assert.equal(keyWord('MediaPlay'), 'Play/Pause');
});

test('three buttons of the mouse are keys with words of their own; left and right never are', () => {
  assert.equal(hotkeyText('MouseMiddle'), 'Middle button');
  assert.equal(hotkeyText('Ctrl+MouseBack'), 'Ctrl+Back button');
  assert.equal(hotkeyText('Alt+Shift+MouseForward'), 'Alt+Shift+Forward button');
  // The other names the service reads for them.
  assert.deepEqual(['Mouse3', 'Mouse4', 'Mouse5'].map(keyWord), ['Middle button', 'Back button', 'Forward button']);
  for (const key of ['MouseMiddle', 'Ctrl+MouseBack', 'Win+MouseForward', 'Mouse4', 'mouseback']) assert.ok(isMouse(key), key);
  for (const key of ['MouseLeft', 'MouseRight', 'Mouse1', 'Mouse2', 'Ctrl+M', 'BrowserBack', 'F13']) assert.ok(!isMouse(key), key);
});

test('a click of the wheel or a side button is the key, with the modifiers held, in the service’s order', () => {
  assert.deepEqual(clicked({ button: 1 }), { key: 'MouseMiddle' });
  assert.deepEqual(clicked({ button: 3, ctrlKey: true }), { key: 'Ctrl+MouseBack' });
  assert.deepEqual(clicked({ button: 4, metaKey: true, shiftKey: true, altKey: true, ctrlKey: true }), { key: 'Ctrl+Alt+Shift+Win+MouseForward' });
  // The left and right buttons start and end the recording; they are never a hotkey.
  assert.equal(clicked({ button: 0, ctrlKey: true }), null);
  assert.equal(clicked({ button: 2 }), null);
});

test('the keys only a keyboard itself tells of have words too, its media keys those of Windows’ own', () => {
  assert.equal(hotkeyText('Ctrl+G1'), 'Ctrl+G1');
  assert.deepEqual(['DialLeft', 'DialPress', 'DialRight'].map(keyWord), ['Knob left', 'Knob pressed', 'Knob right']);
  for (const [own, windows] of [['Mute', 'VolumeMute'], ['VolumeDown', 'VolumeDown'], ['VolumeUp', 'VolumeUp'], ['Previous', 'MediaPrevious'],
    ['Play', 'MediaPlay'], ['Next', 'MediaNext'], ['Stop', 'MediaStop']]) {
    assert.equal(keyWord(`Keyboard${own}`), keyWord(windows), own);
    assert.notEqual(keyWord(windows), windows, own);
    assert.ok(mayComeTwice(`Ctrl+Keyboard${own}`) && !mayComeTwice(windows), own);
  }
  assert.ok(!mayComeTwice('G1'));
  assert.ok(isTurn('DialLeft') && isTurn('Shift+DialRight'), 'a turn can’t be held');
  assert.ok(!isTurn('DialPress') && !isTurn('Left') && !isTurn(''));
});

test('a numbered button is a key with its device, and is called by its number', () => {
  assert.deepEqual(hotkeyParts('Ctrl+Button5@3344-0194-1a2b3c4d'), ['Ctrl', 'Button5@3344-0194-1a2b3c4d']);
  assert.equal(hotkeyText('Ctrl+Button5@3344-0194'), 'Ctrl+Button 5');
  assert.equal(hotkeyText('Hat2Up@3344-0194'), 'Hat 2 ↑');
  assert.deepEqual(['Dial1Left', 'Dial1Press', 'Dial1Right'].map((k) => keyWord(`${k}@0fd9-0084`)), ['Knob 1 left', 'Knob 1 pressed', 'Knob 1 right']);
  assert.equal(deviceOf('Shift+Button5@3344-0194'), '3344-0194');
  assert.deepEqual(['F13', 'Ctrl+G1', 'MouseBack', ''].map(deviceOf), ['', '', '', '']);
  assert.ok(isTurn('Dial3Right@0fd9-0084') && !isTurn('Dial3Press@0fd9-0084') && !isTurn('Hat1Left@3344-0194'));
  assert.ok(!isMouse('Button5@3344-0194') && !mayComeTwice('Button5@3344-0194'));
  assert.ok(!sameHotkey('Button5@3344-0194', 'Button5@3344-0195'));
  assert.equal(toggled('Button5@3344-0194', 'Shift'), 'Shift+Button5@3344-0194');
});

test('the key without its modifiers', () => {
  assert.equal(bareKey('Ctrl+Shift+O'), 'O');
  assert.equal(bareKey('F13'), 'F13');
  assert.equal(bareKey('Ctrl+Alt'), '');
  assert.equal(bareKey(''), '');
});

test('a modifier is put on and taken off a key, in the service’s order', () => {
  assert.equal(toggled('Alt+L', 'Ctrl'), 'Ctrl+Alt+L');
  assert.equal(toggled('Ctrl+Alt+L', 'Alt'), 'Ctrl+L');
  assert.equal(toggled('F13', 'Win'), 'Win+F13');
  assert.equal(toggled('Ctrl+Alt+Oem3', 'Shift'), 'Ctrl+Alt+Shift+Oem3');
});

test('the same key, however it is written', () => {
  assert.ok(sameHotkey('Ctrl+Shift+O', 'shift+ctrl+o'));
  assert.ok(sameHotkey('Control+Alt+Up', 'Alt+Ctrl+Up'));
  assert.ok(sameHotkey('Super+L', 'Win+l'));
  assert.ok(sameHotkey('', ''));
  assert.ok(!sameHotkey('Ctrl+O', 'Ctrl+Shift+O'));
  assert.ok(!sameHotkey('Ctrl+O', ''));
  assert.ok(!sameHotkey('Ctrl+Numpad1', 'Ctrl+1'));
});
