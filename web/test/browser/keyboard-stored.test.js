// Keyboard › Keys (#/keyboard/keys) in the whole website, on a pretend keyboard that keeps
// its keys itself: drawn on each of its layers; two keys changing places, a key or a turn
// of the knob given something else to do, and all of it undone or put back; what has
// consequences asked first; keys that aren't as Candela left them; what the keyboard
// refuses; two keyboards; another computer, which only looks; and none that keeps its keys.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, smallTargets, start, unnamedControls, until } from './harness.js';
import { KEYS, keyboardService } from './keyboard-service.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** What the numbers do, as the service says it. @type {Record<string, any>} */
const NUMBERS = {
  0: { is: 'nothing' }, 1: { is: 'below' }, 6: { is: 'key', code: 'KeyC' }, 28: { is: 'key', code: 'KeyY' }, 29: { is: 'key', code: 'KeyZ' }, 41: { is: 'key', code: 'Escape' },
  57: { is: 'key', code: 'CapsLock' }, 62: { is: 'key', code: 'F5' }, 104: { is: 'key', code: 'F13' }, 105: { is: 'key', code: 'F14' }, 106: { is: 'key', code: 'F15' }, 107: { is: 'key', code: 'F16' }, 108: { is: 'key', code: 'F17' }, 168: { is: 'key', code: 'AudioVolumeMute' },
  169: { is: 'key', code: 'AudioVolumeUp' }, 170: { is: 'key', code: 'AudioVolumeDown' }, 224: { is: 'key', code: 'ControlLeft' }, 226: { is: 'key', code: 'AltLeft' },
  21025: { is: 'layer', how: 'held', layer: 1 }, 21027: { is: 'layer', how: 'held', layer: 3 }, 28699: { is: 'named', name: 'rollover_toggle' },
  30464: { is: 'macro', n: 0 }, 30752: { is: 'named', name: 'light_toggle' },
};
const OFFERED = [
  { group: 'typing', numbers: [6, 28, 29] }, { group: 'editing', numbers: [41] }, { group: 'modifiers', numbers: [224, 226] }, { group: 'f_keys', numbers: [62, 104, 105, 106, 107, 108] },
  { group: 'media', numbers: [168, 169, 170] }, { group: 'lights', numbers: [30752] }, { group: 'own', numbers: [28699] }, { group: 'none', numbers: [0, 1] },
];
/** How the keyboard comes: Esc, F5 and the knob; Y, Z and a key with a macro; Caps Lock, Fn and Alt. On each: the Mac's keys, those with Fn, Windows' keys, those with Fn. */
const FACTORY = {
  map: {
    '0.0': [41, 1, 41, 1], '0.1': [30752, 62, 62, 30752], '0.3': [168, 0, 168, 0],
    '1.0': [28, 1, 28, 1], '1.1': [29, 1, 29, 1], '1.2': [6, 1, 30464, 1],
    '2.0': [57, 1, 57, 1], '2.1': [21025, 1, 21027, 1], '2.2': [226, 1, 226, 1],
  },
  turns: [[[170, 169], [170, 169], [170, 169], [1, 1]]],
};
const place = (/** @type {string} */ cell, /** @type {number} */ x, /** @type {number} */ y, w = 1) => ({ cell, x, y, w, h: 1 });
const BOARD = {
  width: 5, height: 3, knobs: [place('0.3', 4, 0)],
  keys: [place('0.0', 0, 0), place('0.1', 1, 0), place('1.0', 0, 1), place('1.1', 1, 1), place('1.2', 2, 1), place('2.0', 0, 2, 2), place('2.1', 2, 2), place('2.2', 3, 2)],
};
const FIRST_AT = Date.UTC(2026, 11, 20, 12) / 1000;
/** Modifiers in a number, as the keyboard has them. @type {Record<string, number>} */
const BITS = { Ctrl: 0x100, Shift: 0x200, Alt: 0x400, Win: 0x800 };
const copyOf = (/** @type {any} */ x) => JSON.parse(JSON.stringify(x));

/**
 * The service with one or more such keyboards. `now`: what the first one's keys do; `last`: how
 * Candela left them, before something else changed them; `refuse`: the cells it doesn't take
 * a change for.
 * @param {{ now?: any, last?: any, refuse?: string[], keyboards?: any[] }} [o]
 */
function keepsKeys({ now = copyOf(FACTORY), last = null, refuse = [], keyboards = [{ id: 'hid:q6', name: 'Keychron Q6 HE 8K' }] } = {}) {
  const state = { first: copyOf(FACTORY), now, last: last ?? copyOf(now), copy: !!last, broken: false };
  const numbers = copyOf(NUMBERS);
  const at = (/** @type {any} */ from, /** @type {any} */ s) => ('cell' in s ? from.map[s.cell][s.layer] : from.turns[s.knob][s.layer][s.turn === 'left' ? 0 : 1]);
  const put = (/** @type {any} */ s, /** @type {number} */ n) => {
    if ('cell' in s) state.now.map[s.cell][s.layer] = n;
    else state.now.turns[s.knob][s.layer][s.turn === 'left' ? 0 : 1] = n;
  };
  const spots = [
    ...Object.keys(FACTORY.map).flatMap((cell) => [0, 1, 2, 3].map((layer) => ({ layer, cell }))),
    ...[0, 1, 2, 3].flatMap((layer) => ['left', 'right'].map((turn) => ({ layer, knob: 0, turn }))),
  ];
  const differ = (/** @type {any} */ from) => spots.filter((s) => at(from, s) !== at(state.now, s));
  /** @param {any} [result] */
  const view = (result) => (state.broken ? reply(502, { error: 'the keyboard is asleep' }) : {
    name: 'Keychron Q6 HE 8K', board: BOARD, layers: ['mac', 'mac_fn', 'windows', 'windows_fn'].map((role) => ({ role })), in_use: 2,
    ...copyOf(state.now), numbers, offered: OFFERED, copy: state.copy ? { at: FIRST_AT } : null,
    changed: state.copy ? differ(state.first).map((s) => ({ at: s, first: at(state.first, s) })) : [], elsewhere: state.copy ? differ(state.last).length : 0,
    ...(result ? { result } : {}),
  });
  const change = (/** @type {any} */ { body: { changes, sure } }) => {
    if (changes.some((/** @type {any} */ c) => at(state.now, c.at) !== c.was)) return reply(409, { error: 'the key does something else by now' });
    const warnings = changes.flatMap((/** @type {any} */ c) => [
      ...(c.to === 28699 ? [{ why: 'rollover' }] : []),
      ...(c.was === 21027 ? [{ why: 'no_way', layer: 3 }] : []),
    ]);
    if (warnings.length && !sure) return reply(409, { error: 'this has consequences', warnings });
    state.copy = true;
    let written = 0;
    for (const c of changes) {
      if (refuse.includes(c.at.cell)) return view({ written, error: { code: 'not_taken', text: 'the keyboard did not take it' } });
      const to = c.to + (c.with ?? []).reduce((/** @type {number} */ n, /** @type {string} */ m) => n + BITS[m], 0);
      if (c.with) numbers[to] = { ...numbers[c.to], with: c.with };
      put(c.at, to);
      written++;
    }
    state.last = copyOf(state.now);
    return view({ written, error: null });
  };
  /** @type {Record<string, unknown>} */
  const api = { '/api/keyboards': { keys: KEYS, keyboards: keyboards.map((k) => ({ keeps_keys: true, ...k })) } };
  for (const { id } of keyboards) {
    const path = `/api/keyboards/${encodeURIComponent(id)}/keys`;
    Object.assign(api, {
      [`GET ${path}`]: () => view(),
      [`PATCH ${path}`]: change,
      [`POST ${path}/restore`]: (/** @type {any} */ { body }) => {
        state.now = copyOf(state[/** @type {'first' | 'last'} */ (body.to)]);
        state.last = copyOf(state.now);
        return view({ written: 1, error: null });
      },
      [`POST ${path}/keep`]: () => { state.last = copyOf(state.now); return view(); },
    });
  }
  return { api, state };
}
/** @param {(map: any, turns: any) => void} change */
const keysWith = (change) => { const now = copyOf(FACTORY); change(now.map, now.turns); return now; };

describe('keys a keyboard keeps itself', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * `hotkeys`: a service that has Candela's hotkeys too.
   * @param {{ api: Record<string, unknown> }} svc @param {Parameters<typeof h.page>[0] & { more?: Record<string, unknown>, hotkeys?: { api: Record<string, unknown> } }} [how]
   */
  async function site(svc, { more, hotkeys, ...how } = {}) {
    const rest = pretend({ ...svc.api, ...more });
    const api = hotkeys ? new Proxy(rest, { get: (t, k) => svc.api[/** @type {string} */ (k)] ?? hotkeys.api[/** @type {string} */ (k)] ?? t[/** @type {string} */ (k)] }) : rest;
    const p = await h.page({ width: 1280, height: 1000, api, ...how });
    const live = await liveService(p.page);
    await p.page.goto(`${h.url}/#/keyboard/keys`);
    await shows(p.page, 'keyboard');
    /** What was sent to change something, in order. */
    const sent = () => p.calls.filter((c) => /\/api\/keyboards\//.test(c.path) && c.method !== 'GET').map((c) => [c.method, c.path.split('/keys')[1], c.body]);
    /** @param {RegExp} [expected]  What the browser's console says of answers the test is about. */
    const end = async (expected) => {
      assert.deepEqual(real(p.problems).filter((x) => !expected?.test(x)), []);
      await p.context.close();
    };
    return { ...p, live, sent, end };
  }

  /** The drawn keys: what each is called and does, and how it is marked. @param {import('playwright-core').Page} page */
  const drawn = (page) => page.evaluate(() => Object.fromEntries([...document.querySelectorAll('cd-keymap [data-key]')]
    .map((k) => [k.getAttribute('data-key'), `${(k.getAttribute('aria-label') ?? '').replace(/\n/g, ' | ')}${k.getAttribute('data-tone') === 'plain' ? '' : ` (${k.getAttribute('data-tone')})`}`])));
  const key = (/** @type {import('playwright-core').Page} */ page, /** @type {string} */ cell) => page.locator(`cd-keymap [data-key="${cell}"]`);
  /** Waits for a key to say `text`. @param {import('playwright-core').Page} page @param {string} cell @param {string} text */
  const keyIs = (page, cell, text) => until(page, ([c, want]) => (document.querySelector(`cd-keymap [data-key="${c}"]`)?.getAttribute('aria-label') ?? '').replace(/\n/g, ' | ') === want, [cell, text]);
  /** The list of what is changed. @param {import('playwright-core').Page} page */
  const rows = (page) => page.evaluate(() => [...document.querySelectorAll('cd-list[label="Changed keys"] cd-item')].map((r) => [/** @type {any} */ (r).heading, /** @type {any} */ (r).description]));
  const closed = (/** @type {import('playwright-core').Page} */ page) => until(page, () => !document.querySelector('dialog[open]'));
  const does = (/** @type {import('playwright-core').Page} */ page) => page.getByRole('dialog').getByRole('combobox', { name: 'What it does' });

  test('the keyboard is drawn on the layer in use, and on each of the others', async () => {
    const { page, sent, end } = await site(keepsKeys());
    await keyIs(page, '1.0', 'Z');
    // Named by what is printed on it with the German layout; the macro and the Fn key by what they do.
    assert.deepEqual(await drawn(page), {
      '0.0': 'Esc', '0.1': 'F5', '1.0': 'Z', '1.1': 'Y', '1.2': 'Macro 1', '2.0': 'Caps Lock', '2.1': 'Fn: Windows with Fn, while held', '2.2': 'Alt (left)',
      '0.3': 'Knob: Turned left: Volume − | Turned right: Volume + | Pressed: Mute',
    });
    const layer = (/** @type {string} */ name) => page.getByRole('radio', { name, exact: true }).check({ force: true });
    assert.deepEqual(await page.getByRole('radio').evaluateAll((all) => all.map((r) => r.closest('label')?.textContent?.trim())), ['Windows', 'Windows with Fn', 'Mac', 'Mac with Fn']);
    await layer('Windows with Fn');
    await keyIs(page, '0.1', 'F5: Lighting on or off');
    const fn = await drawn(page);
    assert.deepEqual([fn['1.0'], fn['0.3']], ['Z: As on “Windows”: Z (faint)', 'Knob: Turned left: As on “Windows”: Volume − | Turned right: As on “Windows”: Volume + | Pressed: Nothing (faint)']);
    assert.equal(await page.getByText('The keyboard is set to “Windows” now.').count(), 0);
    await layer('Mac');
    await page.getByText('The keyboard is set to “Windows” now. What you change here counts once its switch is at the other system.').waitFor();
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(sent(), []);
    await end();
  });

  test('Y and Z change places with one click, Undo takes it back, and what is changed is listed', async () => {
    const { page, sent, end } = await site(keepsKeys());
    await page.getByRole('button', { name: 'Swap Y and Z' }).click();
    await keyIs(page, '1.0', 'Z: Y (before: Z)');
    assert.deepEqual(sent(), [['PATCH', '', { changes: [{ at: { layer: 2, cell: '1.0' }, was: 28, to: 29 }, { at: { layer: 2, cell: '1.1' }, was: 29, to: 28 }], sure: false }]]);
    assert.deepEqual(await rows(page), [['Z is now Y', 'On “Windows”, before: Z'], ['Y is now Z', 'On “Windows”, before: Y']]);
    assert.equal((await drawn(page))['1.1'], 'Y: Z (before: Y) (changed)');
    assert.equal(await key(page, '1.1').locator('.kit-keymap-mark').count(), 0, 'a changed key without a hotkey has no icon');
    assert.match(await page.locator('cd-section[heading="Changed keys"]').getAttribute('help') ?? '', /a copy of how the keys were on Dec 20, 2026/);
    await page.getByRole('button', { name: 'Undo' }).click();
    await keyIs(page, '1.0', 'Z');
    assert.deepEqual(sent()[1], ['PATCH', '', { changes: [{ at: { layer: 2, cell: '1.0' }, was: 29, to: 28 }, { at: { layer: 2, cell: '1.1' }, was: 28, to: 29 }], sure: false }]);
    // Nothing is changed any more: the starters again.
    await page.getByRole('button', { name: 'Caps Lock becomes Ctrl' }).click();
    await keyIs(page, '2.0', 'Caps Lock: Ctrl (left) (before: Caps Lock)');
    assert.deepEqual(sent()[2], ['PATCH', '', { changes: [{ at: { layer: 2, cell: '2.0' }, was: 57, to: 224 }], sure: false }]);
    await end();
  });

  test('a key gets something else to do, also with modifiers; so does each way the knob turns', async () => {
    const { page, sent, end } = await site(keepsKeys());
    await key(page, '0.3').click();
    // The knob's three ways, each with what it does now; only a key can change places.
    assert.deepEqual(await page.locator('.kit-menu-group').allTextContents(), ['Turned left: Volume −', 'Turned right: Volume +', 'Pressed: Mute']);
    assert.deepEqual(await page.getByRole('menuitem').allTextContents().then((all) => all.map((x) => x.trim())), ['Change…', 'Change…', 'Change…']);
    await page.getByRole('menuitem').nth(1).click();
    const dialog = page.getByRole('dialog', { name: 'Knob turned right, on “Windows”' });
    await dialog.waitFor();
    const save = page.getByRole('dialog').getByRole('button', { name: 'Store it', exact: true });
    assert.equal(await save.isDisabled(), true, 'nothing is changed yet');
    await does(page).selectOption({ label: 'Lighting on or off' });
    assert.equal(await dialog.getByRole('checkbox').count(), 0, 'modifiers only go with a key');
    await does(page).selectOption({ label: 'F13' });
    await dialog.getByText('No program uses F13 to F24 by itself').waitFor();
    await save.click();
    await closed(page);
    assert.deepEqual(sent(), [['PATCH', '', { changes: [{ at: { layer: 2, knob: 0, turn: 'right' }, was: 169, to: 104 }], sure: false }]]);
    // Something that types gets Ctrl and Shift with it.
    await key(page, '1.2').click();
    assert.deepEqual(await page.getByRole('menuitem').allTextContents().then((all) => all.map((x) => x.trim())), ['Change…', 'Swap with another key…']);
    await page.getByRole('menuitem', { name: 'Change…' }).click();
    // Candela offers no macros; the one it has now stays in the list.
    assert.equal(await does(page).evaluate((s) => /** @type {HTMLSelectElement} */ (s).selectedOptions[0].label), 'Macro 1');
    await does(page).selectOption({ label: 'C' });
    await page.getByRole('dialog').getByRole('checkbox', { name: 'Shift' }).click();
    await page.getByRole('dialog').getByRole('checkbox', { name: 'Ctrl' }).click();
    await save.click();
    await closed(page);
    assert.deepEqual(sent()[1], ['PATCH', '', { changes: [{ at: { layer: 2, cell: '1.2' }, was: 30464, to: 6, with: ['Ctrl', 'Shift'] }], sure: false }]);
    await keyIs(page, '1.2', 'Macro 1: Ctrl+Shift+C (before: Macro 1)');
    assert.deepEqual((await rows(page)).map((r) => r[0]).sort(), ['Knob turned right is now F13', 'Macro 1 is now Ctrl+Shift+C']);
    // Opened again, it is the plain key with its modifiers; closing it with a change asks.
    await key(page, '1.2').click();
    await page.getByRole('menuitem', { name: 'Change…' }).click();
    assert.equal(await does(page).evaluate((s) => /** @type {HTMLSelectElement} */ (s).selectedOptions[0].label), 'C');
    assert.deepEqual(await page.getByRole('dialog').getByRole('checkbox').evaluateAll((all) => all.map((c) => /** @type {HTMLInputElement} */ (c).checked)), [true, false, true, false], 'Ctrl, Alt, Shift, Win');
    await page.getByRole('dialog').getByRole('checkbox', { name: 'Shift' }).click();
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: /^Discard/ }).click();
    await closed(page);
    assert.equal(sent().length, 2);
    // Its menu puts it back.
    await key(page, '1.2').click();
    await page.getByRole('menuitem', { name: 'Put back: Macro 1' }).click();
    await keyIs(page, '1.2', 'Macro 1');
    await end();
  });

  test('a key becomes a hotkey: the keyboard gets a spare key for it, and the menu then changes it', async () => {
    const kept = keepsKeys({ refuse: ['1.1'] });
    // F13 has a hotkey, but no key here sends it; F14 is on the layer for Macs.
    kept.state.now.map['1.2'][0] = 105;
    const hot = keyboardService({ hotkeys: [{ key: 'F13', do: { action: 'profile_next' } }] });
    const { page, calls, sent, end } = await site(kept, { hotkeys: hot });
    const make = async (/** @type {string} */ cell, /** @type {string} */ heading) => {
      await key(page, cell).click();
      await page.getByRole('menuitem', { name: 'Use as a hotkey…' }).click();
      await page.getByRole('dialog', { name: heading }).waitFor();
      await does(page).selectOption({ label: 'Lighting on or off' });
      await page.getByRole('dialog').getByRole('button', { name: 'Save', exact: true }).click();
    };
    const made = () => calls.filter((c) => c.path.startsWith('/api/hotkeys') && !c.path.endsWith('/check') && c.method === 'POST').map((c) => c.body);
    await make('1.0', 'Z, on “Windows”');
    await closed(page);
    await keyIs(page, '1.0', 'Z: F15: Lighting on or off (before: Z)');
    assert.equal(await key(page, '1.0').locator('.kit-keymap-mark').count(), 1, 'its hotkey’s icon');
    assert.deepEqual(sent(), [['PATCH', '', { changes: [{ at: { layer: 2, cell: '1.0' }, was: 28, to: 106 }], sure: false }]]);
    assert.deepEqual(made(), [{ key: 'F15', do: { action: 'lighting_toggle' }, replace: false }]);
    // The same key again: its hotkey, which now does something else; the keyboard stays as it is.
    await key(page, '1.0').click();
    await page.getByRole('menuitem', { name: 'Change the hotkey…' }).click();
    await page.getByRole('dialog', { name: 'Change the hotkey' }).waitFor();
    await does(page).selectOption({ label: 'Next profile' });
    await page.getByRole('dialog').getByRole('button', { name: 'Save', exact: true }).click();
    await closed(page);
    await keyIs(page, '1.0', 'Z: F15: Next profile (before: Z)');
    assert.equal(sent().length, 1);
    // A key the keyboard doesn't take: said in the dialog, and there is no hotkey.
    await make('1.1', 'Y, on “Windows”');
    await page.getByRole('dialog').getByText('The keyboard didn’t store it').waitFor();
    assert.equal(made().length, 1);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: /^Discard/ }).click();
    await closed(page);
    // One that would leave a layer without a way to it: asked first, and "Cancel" makes none.
    await make('2.1', 'Fn, on “Windows”');
    await page.getByRole('dialog', { name: 'Store this in the keyboard?' }).getByRole('button', { name: 'Cancel' }).click();
    await until(page, () => document.querySelectorAll('dialog[open]').length === 1);
    assert.equal(made().length, 1);
    await end(/status of 409/);
  });

  test('a hotkey on a key the keyboard keeps, removed, says that the key does nothing now and puts it back', async () => {
    const now = keysWith((map) => { map['1.0'][2] = 106; });
    const kept = keepsKeys({ now, last: copyOf(now) });
    const hot = keyboardService({ hotkeys: [{ key: 'F15', do: { action: 'lighting_toggle' } }] });
    const { page, sent, end } = await site(kept, { hotkeys: hot });
    await page.goto(`${h.url}/#/keyboard`);
    await page.getByRole('button', { name: 'More for F15' }).click();
    await page.getByRole('menuitem', { name: 'Remove' }).click();
    await page.getByText('The hotkey on F15 is removed.').waitFor();
    assert.equal(await page.getByText('F15 is an ordinary key again.').count(), 0);
    await page.getByText('Z on Keychron Q6 HE 8K does nothing now.').waitFor();
    await page.getByRole('button', { name: 'Put back' }).click();
    await page.getByText('Z does what it did before.').waitFor();
    assert.deepEqual(sent(), [['PATCH', '', { changes: [{ at: { layer: 2, cell: '1.0' }, was: 106, to: 28 }], sure: false }]]);
    assert.equal(kept.state.now.map['1.0'][2], 28);
    await end();
  });

  test('two keys change places by clicking both; Escape, and a key that does the same, change nothing', async () => {
    const { page, sent, end } = await site(keepsKeys());
    const swap = async () => {
      await key(page, '0.0').click();
      await page.getByRole('menuitem', { name: 'Swap with another key…' }).click();
      await page.getByText('Now click the key that changes places with Esc.').waitFor();
    };
    await swap();
    assert.equal(await key(page, '0.0').getAttribute('aria-pressed'), 'true');
    await page.keyboard.press('Escape');
    await until(page, () => !/Now click the key/.test(document.body.textContent ?? ''));
    await swap();
    await key(page, '2.0').click();
    await keyIs(page, '0.0', 'Esc: Caps Lock (before: Esc)');
    assert.deepEqual(sent(), [['PATCH', '', { changes: [{ at: { layer: 2, cell: '0.0' }, was: 41, to: 57 }, { at: { layer: 2, cell: '2.0' }, was: 57, to: 41 }], sure: false }]]);
    // On the Fn layer both do what the layer below does.
    await page.getByRole('radio', { name: 'Windows with Fn', exact: true }).check({ force: true });
    await key(page, '1.0').click();
    await page.getByRole('menuitem', { name: 'Swap with another key…' }).click();
    await key(page, '1.1').click();
    await page.getByText('Both keys do the same.').waitFor();
    assert.equal(sent().length, 1);
    await end();
  });

  test('what has consequences is asked first, in the dialog and on the page', async () => {
    const { page, sent, end } = await site(keepsKeys());
    await key(page, '0.0').click();
    await page.getByRole('menuitem', { name: 'Change…' }).click();
    await does(page).selectOption({ label: 'All keys at once (NKRO) on or off' });
    await page.getByRole('dialog').getByRole('button', { name: 'Store it', exact: true }).click();
    await page.getByRole('dialog').getByText('Pressed by accident, this changes how the keyboard sends its keys.').waitFor();
    // Another choice is a new question.
    await does(page).selectOption({ label: 'F5' });
    assert.equal(await page.getByRole('dialog').getByRole('button', { name: 'Store it anyway' }).count(), 0);
    await does(page).selectOption({ label: 'All keys at once (NKRO) on or off' });
    await page.getByRole('dialog').getByRole('button', { name: 'Store it', exact: true }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Store it anyway' }).click();
    await closed(page);
    assert.deepEqual(sent().map((s) => /** @type {any} */ (s[2]).sure), [false, false, true]);
    // Fn gone from its layer: nothing would lead to the layer with Fn.
    const swapFn = async () => {
      await key(page, '2.1').click();
      await page.getByRole('menuitem', { name: 'Swap with another key…' }).click();
      await key(page, '2.2').click();
      await page.getByRole('dialog', { name: 'Store this in the keyboard?' }).waitFor();
    };
    await swapFn();
    assert.match(await page.getByRole('dialog').innerText(), /After this, no key leads to “Windows with Fn”/);
    await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
    await closed(page);
    assert.equal(sent().length, 4);
    await swapFn();
    await page.getByRole('dialog').getByRole('button', { name: 'Store it anyway' }).click();
    await keyIs(page, '2.2', 'Alt (left): Windows with Fn, while held (before: Alt (left))');
    assert.deepEqual(sent().map((s) => /** @type {any} */ (s[2]).sure), [false, false, true, false, false, true]);
    await end(/status of 409/);
  });

  test('one key is put back from the list, all of them after asking', async () => {
    const svc = keepsKeys({ now: keysWith((map) => { map['1.0'][2] = 29; map['1.1'][2] = 28; map['0.1'][3] = 0; }) });
    svc.state.copy = true;
    const { page, sent, end } = await site(svc);
    await keyIs(page, '1.0', 'Z: Y (before: Z)');
    assert.deepEqual((await rows(page)).map((r) => r.join(' / ')).sort(), ['F5 is now Nothing / On “Windows with Fn”, before: Lighting on or off', 'Y is now Z / On “Windows”, before: Y', 'Z is now Y / On “Windows”, before: Z']);
    await page.getByRole('button', { name: 'Put F5 back' }).click();
    await until(page, () => document.querySelectorAll('cd-list[label="Changed keys"] cd-item').length === 2);
    assert.deepEqual(sent(), [['PATCH', '', { changes: [{ at: { layer: 3, cell: '0.1' }, was: 0, to: 30752 }], sure: false }]]);
    await page.getByRole('button', { name: 'Put all back…' }).click();
    assert.match(await page.getByRole('dialog').innerText(), /All keys on all layers do again what they did on Dec 20, 2026/);
    await page.getByRole('dialog').getByRole('button', { name: 'Put all back' }).click();
    await page.getByText('Every key does what it always did').waitFor();
    assert.deepEqual(sent()[1], ['POST', '/restore', { to: 'first' }]);
    assert.deepEqual(svc.state.now, FACTORY);
    await end();
  });

  test('keys that aren’t as Candela left them: set up again, or kept', async () => {
    const swapped = keysWith((map) => { map['1.0'][2] = 29; map['1.1'][2] = 28; });
    for (const [button, call, z] of /** @type {const} */ ([['Set them up again', ['POST', '/restore', { to: 'last' }], 'Z: Y (before: Z)'], ['Keep it this way', ['POST', '/keep', {}], 'Z']])) {
      const { page, sent, end } = await site(keepsKeys({ last: swapped }));
      const note = page.getByText('2 keys don’t do what Candela left them to do');
      await note.waitFor();
      await page.getByRole('button', { name: button }).click();
      await note.waitFor({ state: 'detached' });
      await keyIs(page, '1.0', z);
      assert.deepEqual(sent(), [call]);
      await end();
    }
  });

  test('what goes wrong is said: a key changed meanwhile, one it doesn’t take, a keyboard that doesn’t answer', async () => {
    const svc = keepsKeys({ refuse: ['1.1'] });
    const { page, end } = await site(svc);
    await keyIs(page, '1.0', 'Z');
    // Another program changed it since.
    svc.state.now.map['1.0'][2] = 6;
    await page.getByRole('button', { name: 'Swap Y and Z' }).click();
    await page.getByText('the key does something else by now').waitFor();
    svc.state.now.map['1.0'][2] = 28;
    // The first of the two is stored, the second isn't: both show as they are.
    await page.getByRole('button', { name: 'Swap Y and Z' }).click();
    await page.getByText('The keyboard didn’t store it: it still does what it did before.').waitFor();
    await keyIs(page, '1.0', 'Z: Y (before: Z)');
    assert.equal((await drawn(page))['1.1'], 'Y');
    svc.state.broken = true;
    await page.getByRole('button', { name: 'Read again' }).click();
    await page.getByText('Couldn’t read the keyboard’s keys.').waitFor();
    assert.match(await page.locator('cd-note[tone="bad"]').innerText(), /the keyboard is asleep/);
    svc.state.broken = false;
    await page.getByRole('button', { name: 'Try again' }).click();
    await keyIs(page, '1.0', 'Z: Y (before: Z)');
    await end(/status of (409|502)/);
  });

  test('with two keyboards, the one chosen shows and is remembered', async () => {
    const { page, calls, end } = await site(keepsKeys({ keyboards: [{ id: 'hid:q6', name: 'Keychron Q6 HE 8K' }, { id: 'hid:k2', name: 'Keychron K2 HE' }, { id: 'hid:other', name: 'Another keyboard', keeps_keys: false }] }));
    const pick = page.getByRole('combobox', { name: 'Keyboard' });
    await pick.waitFor();
    assert.deepEqual(await pick.locator('option').allTextContents().then((all) => all.map((x) => x.trim())), ['Keychron Q6 HE 8K', 'Keychron K2 HE']);
    await pick.selectOption({ label: 'Keychron K2 HE' });
    await until(page, () => /** @type {any} */ (document.querySelector('cd-keymap'))?.label === 'Keychron K2 HE');
    assert.equal(calls.filter((c) => c.path === '/api/keyboards/hid%3Ak2/keys').length, 1);
    await page.reload();
    await shows(page, 'keyboard');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-keymap'))?.label === 'Keychron K2 HE');
    await end();
  });

  test('an unplugged keyboard says so and can’t be changed; back again, it is read anew by itself', async () => {
    const svc = keepsKeys({ keyboards: [{ id: 'hid:q6', name: 'Keychron Q6 HE 8K' }, { id: 'hid:k2', name: 'Keychron K2 HE' }] });
    const all = /** @type {{ keyboards: any[] }} */ (svc.api['/api/keyboards']).keyboards;
    const { page, live, calls, end } = await site(svc);
    await keyIs(page, '1.0', 'Z');
    /** The service lists one of them as plugged in or not, and tells the page's live channel. */
    const plug = (/** @type {number} */ i, /** @type {boolean} */ connected) => {
      all[i].connected = connected;
      live.send({ type: 'status', devices: all.map((k) => ({ id: k.id, status: { health: k.connected === false ? 'reconnecting' : 'connected' } })) });
    };
    const reads = () => calls.filter((c) => c.path.endsWith('/keys')).map((c) => c.path.split('/')[3]);
    const away = page.getByText('Keychron Q6 HE 8K isn’t connected now');
    plug(0, true);
    plug(0, false);
    await away.waitFor();
    // What it did last stays on the page, but nothing can be changed.
    assert.equal(await key(page, '1.0').isDisabled(), true);
    assert.equal(await page.getByRole('button', { name: 'Swap Y and Z' }).isDisabled(), true);
    assert.deepEqual(reads(), ['hid%3Aq6']);
    svc.state.now.map['1.0'][2] = 29;
    plug(0, true);
    await away.waitFor({ state: 'detached' });
    await keyIs(page, '1.0', 'Y');
    assert.deepEqual(reads(), ['hid%3Aq6', 'hid%3Aq6']);
    // The other one can be chosen meanwhile. Opened with the chosen one gone, the page shows the one that is there.
    plug(0, false);
    await away.waitFor();
    await page.getByRole('combobox', { name: 'Keyboard' }).selectOption({ label: 'Keychron K2 HE' });
    await away.waitFor({ state: 'detached' });
    await until(page, () => /** @type {any} */ (document.querySelector('cd-keymap'))?.label === 'Keychron K2 HE');
    [all[0].connected, all[1].connected] = [true, false];
    await page.reload();
    await shows(page, 'keyboard');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-keymap'))?.label === 'Keychron Q6 HE 8K');
    // None is there: nothing is asked of them.
    all[0].connected = false;
    const before = reads().length;
    await page.reload();
    await page.getByText('Keychron K2 HE isn’t connected now').waitFor();
    assert.equal(reads().length, before);
    await end();
  });

  test('another computer looks and changes nothing; the arrow keys move over the drawing', async () => {
    const status = /** @type {Record<string, unknown>} */ (pretend()['/api/status']);
    const svc = keepsKeys({ now: keysWith((map) => { map['1.0'][2] = 29; }), last: keysWith((map) => { map['1.0'][2] = 28; }) });
    const { page, sent, end } = await site(svc, { more: { '/api/status': { ...status, this_pc: false } } });
    await page.getByText('Keys can be changed on the PC Candela runs on.').waitFor();
    assert.equal(await page.locator('cd-section[help*="Click a key"]').count(), 0);
    await keyIs(page, '1.0', 'Z: Y (before: Z)');
    assert.equal(await key(page, '1.0').isDisabled(), true);
    const buttons = await page.locator('cd-keyboard-stored').getByRole('button').evaluateAll((all) => all.filter((b) => !b.closest('cd-keymap, cd-help')).map((b) => b.textContent?.trim()));
    assert.deepEqual(buttons, ['Read again']);
    assert.deepEqual(sent(), []);
    await end();

    const here = await site(keepsKeys());
    await key(here.page, '0.0').focus();
    for (const press of ['ArrowDown', 'ArrowRight', 'Enter']) await here.page.keyboard.press(press);
    await here.page.getByRole('menuitem', { name: 'Swap with another key…' }).waitFor();
    assert.equal(await here.page.locator('.kit-menu-group').innerText(), 'Y');
    await here.page.keyboard.press('Escape');
    assert.equal(await here.page.evaluate(() => document.activeElement?.getAttribute('data-key')), '1.1');
    await here.end();
  });

  test('without such a keyboard it says which do, and where to go', async () => {
    const { page, end } = await site({ api: { '/api/keyboards': { keys: KEYS, keyboards: [{ id: 'hid:other', name: 'Another keyboard' }] } } });
    await page.getByText('No keyboard here that keeps its keys itself').waitFor();
    // All that such a keyboard needs first; without experimental drivers none shows.
    await page.getByText('Connect one with its cable, turn on its module and the experimental drivers.').waitFor();
    assert.equal(await page.getByRole('link', { name: 'Open Modules' }).getAttribute('href'), '#/modules');
    await page.getByRole('link', { name: 'Move keys in Windows instead' }).click();
    await until(page, () => location.hash === '#/keyboard/layouts');
    await end();
  });

  test('on a phone the keys stay big enough to hit, and the page doesn’t scroll sideways', async () => {
    const { page, end } = await site(keepsKeys({ now: keysWith((map) => { map['1.0'][2] = 29; }), last: keysWith((map) => { map['1.0'][2] = 29; }) }), { width: 390, height: 844, touch: true });
    await keyIs(page, '1.0', 'Z: Y (before: Z)');
    const { count, small } = await smallTargets(page, { within: 'cd-keyboard-stored' });
    assert.ok(count > 12, `${count} controls`);
    assert.deepEqual(small, []);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await end();
  });
});
