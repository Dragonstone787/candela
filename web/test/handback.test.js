import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  handBackOf, handBackPlan, handBackText, handToOf, litByKey, litByParts, membersOf, screenCanHandBack, screenHandBacksChanged, sinceText,
} from '../js/lib/devices.js';

// Local times, so the text doesn't depend on the time zone the tests run in.
const at = new Date(2026, 11, 12, 15, 30);
const later = new Date(2026, 11, 12, 18, 5);
// Times as a British browser writes them; a 12-hour clock is tested on its own.
Object.defineProperty(globalThis, 'navigator', { value: { languages: ['en-GB'] }, configurable: true });

test('a hand-back reads from the device, or is null while Candela drives it', () => {
  assert.equal(handBackOf({ handed_back: null }), null);
  assert.equal(handBackOf({}), null, 'older services');
  assert.equal(handBackOf(null), null);
  const hb = handBackOf({
    handed_back: {
      since: at.toISOString(), by: 'capture',
      with: [{ id: 'virtual_lcd:aio', name: 'AIO screen', kind: 'screen' }, { id: 7 }, { id: 'x:1' }],
    },
  });
  assert.deepEqual(hb, {
    since: at.toISOString(), by: 'capture', app: '',
    with: [{ id: 'virtual_lcd:aio', name: 'AIO screen', kind: 'screen' }, { id: 'x:1', name: 'x:1', kind: 'device' }],
  });
  assert.equal(handBackOf({ handed_back: { by: 'someone' } })?.by, 'user');
  // Handed to a program while it runs.
  const app = handBackOf({ handed_back: { since: at.toISOString(), by: 'app', app: 'iCUE', with: [] } });
  assert.deepEqual([app?.by, app?.app], ['app', 'iCUE']);
  assert.equal(handBackOf({ handed_back: { by: 'app' } })?.by, 'user', 'no program named');
});

test('a hand-back to a program says it ends with the program', () => {
  assert.equal(
    handBackText({ since: at.toISOString(), by: 'app', app: 'iCUE', with: [] }, later),
    'Handed to iCUE at 15:30 while it runs. Candela takes it back when iCUE closes.');
});

test('the choice for other programs and the sticks that can be left read from the device', () => {
  assert.deepEqual(handToOf({}), { app: '', parts: [], apps: [], left: [] }, 'older services');
  assert.deepEqual(
    handToOf({ hand_to: { app: 'iCUE', parts: ['s1f', 3] }, hand_to_apps: ['iCUE', 'SignalRGB'], left_to_app: ['s1f'] }),
    { app: 'iCUE', parts: ['s1f'], apps: ['iCUE', 'SignalRGB'], left: ['s1f'] });
  assert.equal(litByKey('s19'), 's19_lit_by');
  const d = {
    options: [
      { key: 's19_lit_by', label: 'DIMM_A1: Lit by', group: 'use', value: 'Candela' },
      { key: 's19_reverse', label: 'DIMM_A1: Reverse', group: 'layout' },
      { key: 'b1s1b_lit_by', label: 'Lit by', group: 'use', value: 'Another program' },
      { key: 'lit_by', label: 'Lit by' },
    ],
  };
  assert.deepEqual(litByParts(d).map((s) => [s.part, s.name]), [['s19', 'DIMM_A1'], ['b1s1b', 'b1s1b']]);
  assert.deepEqual(litByParts(null), []);
});

test('the sentence says since when, for what and with what', () => {
  assert.equal(sinceText(at.toISOString(), later), '15:30');
  assert.equal(sinceText(at.toISOString(), new Date(2026, 11, 14)), '12 Dec, 15:30', 'another day names the day');
  assert.equal(sinceText('not a time', later), '');
  Object.defineProperty(globalThis, 'navigator', { value: { languages: ['en-US'] }, configurable: true });
  assert.equal(sinceText(at.toISOString(), later), '3:30 PM', 'a 12-hour clock: no leading zero');
  Object.defineProperty(globalThis, 'navigator', { value: { languages: ['en-GB'] }, configurable: true });
  const hb = { since: at.toISOString(), by: /** @type {const} */ ('capture'), with: membersOf([{ id: 'virtual_lcd:aio', name: 'AIO screen', kind: 'screen' }]) };
  assert.equal(handBackText(hb, later), 'Handed back at 15:30 for a capture, with AIO screen. Candela opens it again when you take it back.');
  assert.equal(handBackText({ since: '', by: 'user', with: [] }, later), 'Handed back. Candela opens it again when you take it back.');
  assert.equal(
    handBackText({ since: at.toISOString(), by: 'user', with: membersOf([{ id: 'a', name: 'Fans 1' }, { id: 'b', name: 'Fans 2' }]) }, later),
    'Handed back at 15:30, with Fans 1 and Fans 2. Candela opens it again when you take it back.');
});

test('a plan lists what goes along, what the fans do and whether to confirm', () => {
  const plan = {
    id: 'virtual:aio', kind: 'device', name: 'AIO',
    together: [{ id: 'virtual:aio', name: 'AIO', kind: 'device' }, { id: 'virtual:aio', name: 'AIO screen', kind: 'screen' }],
    fans: [
      { text: 'Pump on AIO: stays at 100 % until you take the device back.', can_hand_back: true },
      { text: 'Fans on Wireless: stays at its last speed (40 %) until you take the device back. Nothing else sets its speed.', can_hand_back: false },
      { text: '' },
    ],
    confirm: false,
  };
  assert.deepEqual(handBackPlan(plan), {
    others: [{ id: 'virtual:aio', name: 'AIO screen', kind: 'screen' }],
    fans: [
      { text: 'Pump on AIO: stays at 100 % until you take the device back.', alone: false },
      { text: 'Fans on Wireless: stays at its last speed (40 %) until you take the device back. Nothing else sets its speed.', alone: true },
    ],
    following: [],
    notes: [],
    confirm: false,
  });
  // A 409's answer asks for the confirmation with `needs_confirm`.
  assert.equal(handBackPlan({ ...plan, confirm: undefined, needs_confirm: true }).confirm, true);
  assert.deepEqual(handBackPlan(null), { others: [], fans: [], following: [], notes: [], confirm: false });
});

test('the plan also says what follows its sensors, and what else to know', () => {
  const p = handBackPlan({
    id: 'virtual:aio', kind: 'device', together: [], fans: [],
    following: [
      { device: 'virtual:hub', channel: 'port1', after: 'fallback', duty: 80, text: 'Port 1 on Hub follows AIO\'s coolant: it runs at 80 % (its speed for a lost sensor) until you take AIO back.' },
      { text: '' }, 'nonsense',
    ],
    notes: ['Candela keeps setting the fans of RTX 3090: it can\'t tell which graphics card GPU lighting is on, so the maker\'s app may fight Candela over them.', 7, ''],
  });
  assert.deepEqual(p.following, ['Port 1 on Hub follows AIO\'s coolant: it runs at 80 % (its speed for a lost sensor) until you take AIO back.']);
  assert.equal(p.notes.length, 1);
  assert.match(p.notes[0], /^Candela keeps setting the fans of RTX 3090/);
});

test('a dashboard window has nothing to hand back; screens are offered it', () => {
  assert.equal(screenCanHandBack({ id: 'window:1', source: 'window' }), false);
  assert.equal(screenCanHandBack({ id: 'lianli_hid_lcd:0416:7391:p', source: 'hid' }), true);
  assert.equal(screenCanHandBack({ id: 'x' }), true, 'older services say nothing of the source');
  assert.equal(screenCanHandBack(null), false);
});

test('a screen handed back or taken back elsewhere shows in the live status', () => {
  const lcds = [{ id: 'a', handed_back: null }, { id: 'b', handed_back: { by: 'user' } }];
  assert.equal(screenHandBacksChanged(['b'], lcds), false, 'as loaded');
  assert.equal(screenHandBacksChanged(['a', 'b'], lcds), true, 'a was handed back');
  assert.equal(screenHandBacksChanged([], lcds), true, 'b was taken back');
  assert.equal(screenHandBacksChanged(['c'], lcds), true, 'one not loaded yet');
  assert.equal(screenHandBacksChanged(undefined, lcds), false, 'older services');
  assert.equal(screenHandBacksChanged(['a'], null), false, 'not loaded');
});
