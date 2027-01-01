// Keyboard › Hotkeys (#/keyboard) in the whole website, on a pretend PC with a German
// keyboard (keyboard-service.js): the drawn keyboard with what its keys do, a hotkey made
// from a key, changed, switched off, removed and brought back; what a key costs said
// before it is saved, what it does in a game too; the keys only a keyboard itself tells of (Corsair's G keys, its knob
// and its media keys); choosing which keyboard is drawn; the drawn mouse, a hotkey made from
// one of its buttons and one recorded by pressing it; which mouse is named; the note on the
// screen; another computer, which only looks; and Linux, where the page lists commands instead.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, smallTargets, start, unnamedControls, until } from './harness.js';
import { GAMES, K100, KEYBOARDS, MICE, OTHER_MOUSE, keyboardService } from './keyboard-service.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

describe('hotkeys', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * The page, with a pretend service.
   * @param {Parameters<typeof keyboardService>[0]} [o] @param {Parameters<typeof h.page>[0] & { more?: Record<string, unknown> }} [how]
   */
  async function site(o, { more, ...how } = {}) {
    const svc = keyboardService(o);
    const base = pretend(more);
    const api = new Proxy(base, { get: (t, k) => svc.api[/** @type {string} */ (k)] ?? t[/** @type {string} */ (k)] });
    const p = await h.page({ width: 1280, height: 1100, api, ...how });
    await liveService(p.page);
    await p.page.goto(`${h.url}/#/keyboard`);
    await shows(p.page, 'keyboard');
    /** What was sent to change something, in order. @param {string} [path] */
    const sent = (path = '/api/hotkeys') => p.calls.filter((c) => c.path.startsWith(path) && c.method !== 'GET' && !/\/(check|pause|heard|pressed)$/.test(c.path))
      .map((c) => [c.method, c.path.replace('/api/hotkeys', ''), c.body]);
    const end = async () => {
      assert.deepEqual(real(p.problems), []);
      await p.context.close();
    };
    return { ...p, svc, sent, end };
  }

  /** The drawn keyboard's keys that do something, as they are called. @param {import('playwright-core').Page} page */
  const marked = (page) => page.evaluate(() => [...document.querySelectorAll('cd-keymap [data-tone="marked"]')].map((k) => k.getAttribute('aria-label')));
  /** A key of the drawing. @param {import('playwright-core').Page} page @param {string} id */
  const key = (page, id) => page.locator(`cd-keymap [data-key="${id}"]`);
  /** The list: each hotkey's name, key and what is said under it. @param {import('playwright-core').Page} page */
  const rows = (page) => page.evaluate(() => [...document.querySelectorAll('cd-list[label="Hotkeys"] cd-item')].map((row) => {
    const item = /** @type {any} */ (row);
    return [item.heading, [...row.querySelectorAll('cd-keys kbd')].map((k) => k.textContent).join('+'), item.status || item.description || ''];
  }));
  /** The notes of the open dialog. @param {import('playwright-core').Page} page */
  const notes = (page) => page.evaluate(() => [...document.querySelectorAll('dialog[open] cd-note')].map((n) => /** @type {any} */ (n).text));
  /** Chooses what the hotkey does. @param {import('playwright-core').Page} page @param {string} label */
  const does = (page, label) => page.getByRole('dialog').getByRole('combobox', { name: 'What it does' }).selectOption({ label });
  /** Waits for the open dialog's key to be `text`. @param {import('playwright-core').Page} page @param {string} text */
  const keyIs = (page, text) => until(page, (want) => (document.querySelector('dialog[open] .kit-hotkey-key')?.textContent ?? '').replace(/\s+/g, '') === want, text);
  /** @param {import('playwright-core').Page} page */
  const closed = (page) => until(page, () => !document.querySelector('dialog[open]'));
  /** A button of the drawn mouse. @param {import('playwright-core').Page} page @param {string} id */
  const button = (page, id) => page.locator(`cd-mousemap [data-button="${id}"]`);
  /** The words of the open menu's items. @param {import('playwright-core').Page} page */
  const menuWords = (page) => page.getByRole('menuitem').evaluateAll((items) => items.map((i) => i.querySelector('.kit-menu-text > span')?.textContent));
  /**
   * A real press and release of a mouse button, as the browser gets it from the mouse
   * itself (Playwright's own clicks know no side buttons): over `on`, with Ctrl if asked.
   * @param {import('playwright-core').Page} page @param {import('playwright-core').Locator} on @param {'middle' | 'back' | 'forward'} which @param {{ ctrl?: boolean }} [o]
   */
  async function press(page, on, which, { ctrl = false } = {}) {
    const cdp = await page.context().newCDPSession(page);
    const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await on.boundingBox());
    const at = { x: box.x + box.width / 2, y: box.y + box.height / 2, button: which, clickCount: 1, modifiers: ctrl ? 2 : 0 };
    await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...at, buttons: { middle: 4, back: 8, forward: 16 }[which] });
    await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...at, buttons: 0 });
    await cdp.detach();
  }

  test('the user’s keyboard is drawn with what its keys do, and the list says how each hotkey is doing', async () => {
    const now = Math.floor(Date.now() / 1000);
    const { page, end } = await site({
      taken: ['Ctrl+Alt+K'],
      hotkeys: [
        { key: 'Ctrl+Alt+L', do: { action: 'lighting_toggle' }, last: { at: now, ok: true, text: 'Lighting on' } },
        { key: 'Ctrl+Shift+Oem3', do: { action: 'profile', name: 'Gaming' } },
        { key: 'Ctrl+Alt+K', do: { action: 'cooling', preset: 'quiet' } },
        { key: 'Ctrl+Alt+Q', do: { action: 'profile_next' } },
        { key: 'F13', do: { action: 'gpu_stock' }, on: false },
      ],
    });
    await until(page, () => document.querySelectorAll('cd-keymap [data-tone="marked"]').length === 4);
    assert.deepEqual((await marked(page)).sort(), [
      'K: Ctrl+Alt+K: Cooling: Quiet', 'L: Ctrl+Alt+L: Lighting on or off', 'Q: Ctrl+Alt+Q: Next profile', 'Ö: Ctrl+Shift+Ö: Profile: Gaming',
    ]);
    // The German Z is where the US keyboard has Y, and the keyboard's own shape is drawn.
    assert.equal(await key(page, 'KeyY').getAttribute('aria-label'), 'Z');
    assert.equal(await key(page, 'IntlBackslash').count(), 1);
    assert.equal(await key(page, 'extra:G2').getAttribute('aria-label'), 'G2');
    const list = await rows(page);
    assert.match(list[0][2], /: Lighting on$/);
    assert.deepEqual(list.slice(1).map((r) => r), [
      ['Profile: Gaming', 'Ctrl+Shift+Ö', ''],
      ['Cooling: Quiet', 'Ctrl+Alt+K', 'Another program has this key. Candela tries again every minute'],
      ['Next profile', 'Ctrl+Alt+Q', 'AltGr no longer types @ on your German keyboard'],
      ['Graphics cards to stock', 'F13', 'Off'],
      ['On-screen display on or off', 'Ctrl+Shift+O', ''],
    ]);
    assert.deepEqual(await unnamedControls(page), []);
    await end();
  });

  test('a click on a key makes a hotkey with it, with the first modifiers that cost nothing', async () => {
    const { page, svc, sent, end } = await site();
    await until(page, () => !!document.querySelector('cd-keymap [data-key]'));
    // Ctrl+Alt+Q would take AltGr's @ away.
    await key(page, 'KeyQ').click();
    await keyIs(page, 'Ctrl+Alt+Shift+Q');
    await page.keyboard.press('Escape');
    await closed(page);
    await key(page, 'KeyG').click();
    await keyIs(page, 'Ctrl+Alt+G');
    assert.equal(await page.getByRole('button', { name: 'Save', exact: true }).isDisabled(), true, 'nothing is chosen yet');
    await does(page, 'Switch to a profile');
    await page.getByRole('dialog').getByRole('combobox', { name: 'Profile' }).selectOption({ label: 'Gaming' });
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await closed(page);
    assert.deepEqual(sent(), [['POST', '', { key: 'Ctrl+Alt+G', do: { action: 'profile', name: 'Gaming' }, replace: false }]]);
    assert.deepEqual(await marked(page), ['G: Ctrl+Alt+G: Profile: Gaming']);
    // A second one starts with the next profile, as the first has a key already.
    await page.getByRole('button', { name: 'New hotkey' }).click();
    await does(page, 'Switch to a profile');
    assert.equal(await page.getByRole('dialog').getByRole('combobox', { name: 'Profile' }).evaluate((s) => /** @type {HTMLSelectElement} */ (s).selectedOptions[0].label), 'Default');
    // Closing it now would lose something: it asks.
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: /^Discard/ }).click();
    await closed(page);
    assert.equal(svc.state.hotkeys.length, 1);
    await end();
  });

  test('a number pad’s digit whose key with Num Lock off is another hotkey’s works with Num Lock on only, and says so', async () => {
    const { page, end } = await site({ hotkeys: [{ key: 'Ctrl+End', do: { action: 'lighting_toggle' } }] });
    await page.getByRole('button', { name: 'New hotkey' }).click();
    await does(page, 'Next cooling profile');
    const field = page.locator('dialog[open] .kit-hotkey-key');
    await field.click();
    await page.keyboard.press('Control+Numpad1');
    await keyIs(page, 'Ctrl+Num1');
    await until(page, () => !!document.querySelector('dialog[open] cd-note[data-role="hk-num-lock"]'));
    assert.match(await page.locator('dialog[open] cd-note[data-role="hk-num-lock"]').getAttribute('text') ?? '', /^Only with Num Lock on: with it off, this key is Ctrl\+End, the key for “.+”\.$/);
    await end();
  });

  test('a key is recorded by its place, says what it costs, and takes it over only when saved', async () => {
    const { page, svc, sent, end } = await site({ hotkeys: [{ key: 'Ctrl+Alt+L', do: { action: 'lighting_toggle' } }] });
    await page.getByRole('button', { name: 'New hotkey' }).click();
    await does(page, 'Next cooling profile');
    const field = page.locator('dialog[open] .kit-hotkey-key');
    await field.click();
    assert.equal(await field.getAttribute('aria-pressed'), 'true');
    assert.deepEqual(svc.state.paused, [60], 'Candela’s own hotkeys let go of their keys meanwhile');
    // The key right of T types Z on this keyboard; programs use Ctrl+Shift+Z themselves.
    await page.keyboard.press('Control+Shift+KeyY');
    await keyIs(page, 'Ctrl+Shift+Z');
    await until(page, () => !!document.querySelector('dialog[open] cd-note'));
    assert.deepEqual(await notes(page), ['Many programs use Ctrl+Shift+Z themselves. While the hotkey is on, it no longer reaches them.']);
    assert.deepEqual(svc.state.paused, [60, 0]);
    // What can't be a hotkey is said at once, and the recording goes on.
    const alert = page.locator('dialog[open] cd-hotkey [role="alert"]');
    await field.click();
    await page.keyboard.press('KeyA');
    await until(page, () => !!document.querySelector('dialog[open] cd-hotkey [role="alert"]')?.textContent?.trim());
    assert.equal((await alert.innerText()).trim(), 'A types something, so it needs Ctrl, Alt or Win as well.');
    await page.keyboard.press('F12');
    await until(page, () => /debuggers/.test(document.querySelector('dialog[open] cd-hotkey [role="alert"]')?.textContent ?? ''));
    assert.equal(await field.getAttribute('aria-pressed'), 'true');
    // AltGr's sign, and a key that is for something else already.
    await page.keyboard.press('Control+Alt+KeyE');
    await keyIs(page, 'Ctrl+Alt+E');
    await until(page, () => /€/.test(document.querySelector('dialog[open]')?.textContent ?? ''));
    assert.deepEqual(await notes(page), ['AltGr types € with this key on your German keyboard. While the hotkey is on, it no longer does.']);
    await field.click();
    await page.keyboard.press('Control+Alt+KeyL');
    await keyIs(page, 'Ctrl+Alt+L');
    await until(page, () => /If you save/.test(document.querySelector('dialog[open]')?.textContent ?? ''));
    assert.deepEqual(await notes(page), ['Ctrl+Alt+L is the key for “Lighting on or off” now. If you save, that hotkey is removed.']);
    assert.deepEqual(sent(), []);
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await closed(page);
    assert.deepEqual(sent(), [['POST', '', { key: 'Ctrl+Alt+L', do: { action: 'cooling_cycle' }, replace: true }]]);
    assert.deepEqual((await rows(page)).map((r) => r[0]), ['Next cooling profile', 'On-screen display on or off']);
    await end();
  });

  test('a key that does something in a game says so before it is saved, and a new hotkey starts with one that doesn’t', async () => {
    // Made-up games: the back button does five things in one and the forward button eight; the other has Ctrl+N, a plain J, and Ctrl+Alt+K.
    const on = (/** @type {string} */ name, /** @type {any[]} */ binding) => ({ id: name, name, group: null, changed: false, bindings: [binding] });
    const thunder = {
      ...GAMES.star_citizen, id: 'war_thunder', name: 'War Thunder', groups: [],
      actions: [
        ...['Bail out', 'Flaps', 'Gear', 'Airbrake', 'Zoom'].map((name) => on(name, [{ mouse: 'back' }])),
        ...['Arm', 'Brake', 'Climb', 'Dive', 'Eject', 'Fire', 'Glide', 'Hover'].map((name) => on(name, [{ mouse: 'forward' }])),
      ],
    };
    const elite = { ...GAMES.elite, actions: [...GAMES.elite.actions, on('Chaff', [{ key: 'ControlLeft' }, { key: 'AltLeft' }, { key: 'KeyK' }])] };
    const { page, end } = await site({ games: { elite, war_thunder: thunder } });
    await until(page, () => !!document.querySelector('cd-mousemap [data-button]'));
    // A button of the mouse: the game gets it as well, and that is what it does there.
    await button(page, 'MouseBack').click();
    await keyIs(page, 'Backbutton');
    await until(page, () => document.querySelectorAll('dialog[open] cd-note').length === 2);
    assert.deepEqual(await notes(page), ['The program in front gets the click too.', 'Back button in War Thunder: Bail out, Flaps, Gear and 2 more']);
    // A key with what is held, exactly: Ctrl+N is the game's, Ctrl+Alt+J isn't its plain J.
    const field = page.locator('dialog[open] .kit-hotkey-key');
    await field.click();
    await page.keyboard.press('Control+KeyN');
    await keyIs(page, 'Ctrl+N');
    await until(page, () => /Night vision/.test(document.querySelector('dialog[open]')?.textContent ?? ''));
    assert.deepEqual(await notes(page), ['Many programs use Ctrl+N themselves. While the hotkey is on, it no longer reaches them.', 'Ctrl+N in Elite Dangerous: Night vision']);
    await field.click();
    await page.keyboard.press('Control+Alt+KeyJ');
    await keyIs(page, 'Ctrl+Alt+J');
    await until(page, () => !document.querySelector('dialog[open] cd-note'));
    await page.keyboard.press('Escape');
    if (await page.getByRole('button', { name: /^Discard/ }).count()) await page.getByRole('button', { name: /^Discard/ }).click();
    await closed(page);
    // A click on a drawn key: Ctrl+Alt+K is the game's, so it starts with the next one.
    await key(page, 'KeyK').click();
    await keyIs(page, 'Ctrl+Alt+Shift+K');
    assert.deepEqual(await notes(page), []);
    await page.keyboard.press('Escape');
    await closed(page);
    // The service names six of a game's actions at most and says how many besides: all eight are counted.
    await button(page, 'MouseForward').click();
    await keyIs(page, 'Forwardbutton');
    await until(page, () => document.querySelectorAll('dialog[open] cd-note').length === 2);
    assert.deepEqual(await notes(page), ['The program in front gets the click too.', 'Forward button in War Thunder: Arm, Brake, Climb and 5 more']);
    await page.keyboard.press('Escape');
    await closed(page);
    await end();
  });

  test('a hotkey is switched off, changed, removed and brought back', async () => {
    const { page, svc, sent, end } = await site({ hotkeys: [{ key: 'Ctrl+Alt+L', do: { action: 'lighting_toggle' } }, { key: 'Ctrl+Alt+B', do: { action: 'brightness', value: 0.3 } }] });
    const [first, second] = svc.state.hotkeys.map((x) => x.id);
    await page.getByRole('switch', { name: 'Lighting on or off is on' }).click();
    await until(page, () => /Off/.test(document.querySelector('cd-list[label="Hotkeys"] cd-item')?.textContent ?? ''));
    assert.deepEqual(sent(), [['PATCH', `/${first}`, { on: false }]]);
    // Its row opens the dialog with what it does.
    await page.getByRole('button', { name: /^Brightness 30 %/ }).click();
    const slider = page.getByRole('dialog').getByRole('slider', { name: 'Brightness' });
    assert.equal(await slider.getAttribute('aria-valuenow') ?? await slider.inputValue(), '0.3');
    await slider.focus();
    await page.keyboard.press('ArrowRight');
    await page.getByRole('dialog').getByRole('button', { name: 'Shift' }).click();
    await keyIs(page, 'Ctrl+Alt+Shift+B');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await closed(page);
    assert.deepEqual(sent()[1], ['PATCH', `/${second}`, { key: 'Ctrl+Alt+Shift+B', do: { action: 'brightness', value: 0.35 }, replace: false }]);
    await page.getByRole('button', { name: 'More for Ctrl+Alt+Shift+B' }).click();
    await page.getByRole('menuitem', { name: 'Remove' }).click();
    await until(page, () => /is an ordinary key again/.test(document.body.textContent ?? ''));
    assert.equal(svc.state.hotkeys.length, 1);
    await page.getByRole('button', { name: 'Undo' }).click();
    await until(page, () => /Brightness 35/.test(document.querySelector('cd-list[label="Hotkeys"]')?.textContent ?? ''));
    assert.deepEqual(sent().at(-1), ['POST', '', { key: 'Ctrl+Alt+Shift+B', do: { action: 'brightness', value: 0.35 }, on: true }]);
    await end();
  });

  test('“Press a key” is for a keyboard’s key without modifiers; one made before goes on working and says so', async () => {
    const { page, end } = await site({ hotkeys: [{ key: 'Ctrl+Alt+K', do: { action: 'key_press', keys: 'F5' } }] });
    const bare = '“Press a key” works only on a key without Ctrl, Alt, Shift or Win.';
    const fields = page.locator('dialog[open] .kit-hotkey-key');
    const second = (/** @type {string} */ want) => until(page, (w) => (document.querySelectorAll('dialog[open] .kit-hotkey-key')[1]?.textContent ?? '').replace(/\s+/g, '') === w, want);
    const save = page.getByRole('dialog').getByRole('button', { name: 'Save', exact: true });
    await page.getByRole('button', { name: 'New hotkey' }).click();
    await does(page, 'Press a key');
    await fields.nth(0).click();
    await page.keyboard.press('F5');
    await until(page, () => /F5/.test(document.querySelector('dialog[open] .kit-hotkey-key')?.textContent ?? ''));
    await fields.nth(1).click();
    await page.keyboard.press('Control+Alt+KeyJ');
    await second('Ctrl+Alt+J');
    await until(page, (b) => [...document.querySelectorAll('dialog[open] cd-note')].some((n) => /** @type {any} */ (n).text === b), bare);
    assert.equal(await save.isDisabled(), true);
    await fields.nth(1).click();
    await page.keyboard.press('Pause');
    await second('Pause');
    await until(page, (b) => ![...document.querySelectorAll('dialog[open] cd-note')].some((n) => /** @type {any} */ (n).text === b), bare);
    assert.equal(await save.isDisabled(), false);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: /^Discard/ }).click();
    await closed(page);
    // The one there is.
    await page.getByRole('button', { name: /^Press F5/ }).click();
    await until(page, () => !!document.querySelector('dialog[open] cd-note'));
    assert.deepEqual(await notes(page), ['This hotkey keeps working, but while you hold it the keyboard may type its key too.']);
    assert.equal(await save.isDisabled(), false);
    await end();
  });

  test('hold to talk whose device is gone keeps the microphone muted, and the page turns it on', async () => {
    const { page, calls, end } = await site({ hotkeys: [{ key: 'Button5@3344-0194', do: { action: 'microphone_talk' } }], talkMuted: true });
    const note = page.getByText('The microphone is muted; its key isn’t connected.');
    await note.waitFor();
    await page.getByRole('button', { name: 'Turn the microphone on' }).click();
    await note.waitFor({ state: 'detached' });
    assert.deepEqual(calls.filter((c) => c.path === '/api/quick' && c.method === 'POST').map((c) => c.body), [{ action: 'microphone_toggle' }]);
    await end();
  });

  test('without any there are some to start with, and what one did can stay off the screen', async () => {
    const { page, sent, end } = await site({ display: '' });
    await until(page, () => !!document.querySelector('cd-empty'));
    assert.equal(await page.locator('cd-list[label="Hotkeys"]').count(), 0);
    await page.getByRole('button', { name: 'Mute or unmute the microphone' }).click();
    assert.equal(await page.getByRole('dialog').getByRole('combobox', { name: 'What it does' }).inputValue(), 'microphone_toggle');
    // Only the key is missing: it is recorded at once. Escape ends that first, then the dialog.
    const recording = (/** @type {string} */ on) => until(page, (want) => document.querySelector('dialog[open] .kit-hotkey-key')?.getAttribute('aria-pressed') === want, on);
    await recording('true');
    await page.keyboard.press('Escape');
    await recording('false');
    await page.keyboard.press('Escape');
    await closed(page);
    await page.getByRole('switch', { name: 'Say what a hotkey did' }).click();
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('cd-list[label="On the screen"] [role="switch"]'))?.checked === false);
    assert.deepEqual(sent(), [['PATCH', '', { note: false }]]);
    await end();
  });

  test('a keyboard’s own keys: a G key stands alone, the knob gets the volume at once, media keys are pressed', async () => {
    const { page, svc, sent, end } = await site({ keyboards: [K100, ...KEYBOARDS], hotkeys: [{ key: 'M2', do: { action: 'profile_next' } }] });
    await until(page, () => !!document.querySelector('cd-keymap [data-key="extra:G3"]'));
    assert.equal((await rows(page))[0][2], 'Works while Candela lights the keyboard that has this key. None does now');
    await key(page, 'extra:G3').click();
    await keyIs(page, 'G3');
    await page.waitForTimeout(100);
    assert.deepEqual(await notes(page), [], 'it takes nothing from anyone');
    await does(page, 'Play or pause');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await closed(page);
    // The knob: the volume with one click, one hotkey for each way.
    await key(page, 'extra:Dial').click();
    assert.deepEqual(await page.getByRole('menuitem').evaluateAll((items) => items.map((i) => i.querySelector('.kit-menu-text > span')?.textContent)),
      ['Use it for the volume', 'New hotkey when it’s turned right', 'New hotkey when it’s turned left', 'New hotkey when it’s pressed']);
    await page.getByRole('menuitem', { name: /^Use it for the volume/ }).click();
    await until(page, () => document.querySelectorAll('cd-list[label="Hotkeys"] cd-item').length === 6);
    assert.deepEqual(sent().map((s) => /** @type {any} */ (s[2])).map((b) => [b.key, b.do.action]),
      [['G3', 'media_play_pause'], ['DialRight', 'volume_up'], ['DialLeft', 'volume_down'], ['DialPress', 'volume_mute']]);
    assert.equal(await key(page, 'extra:Dial').getAttribute('aria-label'), 'Knob: Knob right: Volume up\nKnob left: Volume down\nKnob pressed: Mute or unmute this PC');
    // Its menu has them now, and one that sets the volume isn't offered over them.
    await key(page, 'extra:Dial').click();
    assert.deepEqual(await page.getByRole('menuitem').evaluateAll((items) => items.map((i) => i.querySelector('.kit-menu-text > span')?.textContent)),
      ['Volume up', 'Volume down', 'Mute or unmute this PC', 'New hotkey when it’s turned right', 'New hotkey when it’s turned left', 'New hotkey when it’s pressed']);
    await page.keyboard.press('Escape');
    // Whether Windows sees a media key shows when it is pressed: here only the keyboard tells.
    await key(page, 'MediaPlayPause').click();
    await until(page, () => document.querySelector('dialog[open] .kit-hotkey-key')?.getAttribute('aria-pressed') === 'true');
    assert.deepEqual(await notes(page), ['Press Play/Pause on your keyboard now.']);
    svc.press('KeyboardPlay');
    await keyIs(page, 'Play/Pause');
    await page.getByRole('button', { name: 'Cancel' }).click();
    if (await page.getByRole('button', { name: /^Discard/ }).count()) await page.getByRole('button', { name: /^Discard/ }).click();
    await closed(page);
    await end();
  });

  test('a key only the keyboard tells of can be pressed for any hotkey; a turn of the knob can’t be held', async () => {
    const { page, svc, end } = await site({ keyboards: [K100] });
    await page.getByRole('button', { name: 'New hotkey' }).click();
    await does(page, 'Hold to talk');
    const field = page.locator('dialog[open] .kit-hotkey-key');
    await field.click();
    await until(page, () => document.querySelector('dialog[open] .kit-hotkey-key')?.getAttribute('aria-pressed') === 'true');
    svc.press('Ctrl+G2');
    await keyIs(page, 'Ctrl+G2');
    assert.equal(await field.getAttribute('aria-pressed'), 'false', 'that ends the recording');
    await field.click();
    svc.press('DialRight');
    await keyIs(page, 'Knobright');
    await until(page, () => !!document.querySelector('dialog[open] cd-note'));
    assert.deepEqual(await notes(page), ['A turn of the knob can’t be held. Choose another key for this.']);
    assert.equal(await page.getByRole('button', { name: 'Save', exact: true }).isDisabled(), true);
    // One no connected keyboard has.
    await field.click();
    svc.press('M3');
    await keyIs(page, 'M3');
    await until(page, () => /No keyboard with this key/.test(document.querySelector('dialog[open]')?.textContent ?? ''));
    // A press the browser sees as well counts once, as Windows names it.
    await field.click();
    await field.evaluate((f) => f.dispatchEvent(new KeyboardEvent('keydown', { code: 'MediaPlayPause', key: 'MediaPlayPause', bubbles: true, cancelable: true })));
    svc.press('KeyboardPlay');
    await keyIs(page, 'Play/Pause');
    await page.waitForTimeout(500);
    assert.equal(await page.evaluate(() => /** @type {any} */ (document.querySelector('dialog[open] cd-hotkey')).value), 'MediaPlay');
    await end();
  });

  test('which keyboard is drawn: a connected one, or one the user describes', async () => {
    const { page, end } = await site({ keyboards: [K100, ...KEYBOARDS] });
    await until(page, () => !!document.querySelector('cd-keymap [data-key]'));
    const pick = page.getByRole('combobox', { name: 'Keyboard', exact: true });
    assert.deepEqual(await pick.evaluate((s) => [...s.querySelectorAll('optgroup')].map((g) => [g.label, g.querySelectorAll('option').length])), [['Connected', 2], ['Another keyboard', 6]],
      'one that doesn’t tell its size isn’t among them');
    // This one doesn't tell its shape: the user does.
    await page.getByRole('radio', { name: 'European' }).check({ force: true });
    await until(page, () => !!document.querySelector('cd-keymap [data-key="IntlBackslash"]'));
    await page.getByRole('radio', { name: 'American' }).check({ force: true });
    await until(page, () => !document.querySelector('cd-keymap [data-key="IntlBackslash"]'));
    await pick.selectOption({ label: 'Corsair K70 MAX' });
    await until(page, () => !!document.querySelector('cd-keymap [data-key="IntlBackslash"]'));
    assert.equal(await page.getByRole('radio', { name: 'American' }).count(), 0, 'its lights tell');
    await pick.selectOption({ label: '75 %, compact' });
    await until(page, () => !document.querySelector('cd-keymap [data-key="Numpad5"]'));
    await page.getByRole('button', { name: 'Extra keys' }).click();
    await page.getByRole('menuitemcheckbox', { name: 'Knob' }).click();
    await until(page, () => !!document.querySelector('cd-keymap .round'));
    // Windows' own keys are what this knob does.
    await key(page, 'extra:Knob').click();
    assert.equal(await page.getByRole('menuitem').count(), 3);
    await page.getByRole('menuitem', { name: 'New hotkey when it’s turned left' }).click();
    await keyIs(page, 'Ctrl+Alt+Volume−');
    await page.keyboard.press('Escape');
    await closed(page);
    // The choice is kept.
    await page.reload();
    await shows(page, 'keyboard');
    await until(page, () => !!document.querySelector('cd-keymap .round'));
    assert.equal(await key(page, 'Numpad5').count(), 0);
    await end();
  });

  test('the mouse is drawn with what its buttons do; a click on one makes a hotkey with it alone, which the program in front gets too', async () => {
    const { page, sent, end } = await site({ hotkeys: [{ key: 'MouseForward', do: { action: 'microphone_talk' } }] });
    await until(page, () => document.querySelectorAll('cd-mousemap [data-tone="marked"]').length === 1);
    const mouse = page.locator('cd-section.kb-mouse');
    // Its long name is in the tooltip only: the heading stays on one line.
    assert.equal(await mouse.getAttribute('heading'), 'Mouse');
    assert.equal(await page.locator('cd-mousemap').getAttribute('label'), 'ROG Harpe II Ace');
    assert.equal(await mouse.locator('.kit-section-head').innerText().then((t) => t.trim().split('\n').filter(Boolean)[0]), 'Mouse');
    assert.equal(await mouse.getByRole('link', { name: 'Settings of ROG Harpe II Ace' }).getAttribute('href'), '#/devices/hid%3Aharpe-receiver/mouse');
    // The left and right buttons are drawn, and say why they can't be picked.
    assert.deepEqual(await page.locator('cd-mousemap button').evaluateAll((all) => all.map((b) => b.getAttribute('aria-label'))),
      ['Middle button', 'Forward button: Forward button: Hold to talk', 'Back button']);
    assert.equal(await button(page, 'MouseLeft').getAttribute('title'), 'Left button: Every program needs the left and right buttons, so they can’t be hotkeys.');
    await button(page, 'MouseBack').click();
    await keyIs(page, 'Backbutton');
    await until(page, () => !!document.querySelector('dialog[open] cd-note'));
    assert.deepEqual(await notes(page), ['The program in front gets the click too.']);
    await does(page, 'Next profile');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await closed(page);
    assert.deepEqual(sent(), [['POST', '', { key: 'MouseBack', do: { action: 'profile_next' }, replace: false }]]);
    await until(page, () => document.querySelectorAll('cd-mousemap [data-tone="marked"]').length === 2);
    assert.deepEqual((await rows(page)).map((r) => r.slice(0, 2)), [['Hold to talk', 'Forward button'], ['Next profile', 'Back button'], ['On-screen display on or off', 'Ctrl+Shift+O']]);
    // One with a hotkey opens a menu: what it does, and another one with it.
    await button(page, 'MouseForward').click();
    assert.deepEqual(await menuWords(page), ['Hold to talk', 'New hotkey with Forward button']);
    await page.getByRole('menuitem', { name: /^New hotkey with/ }).click();
    await keyIs(page, 'Forwardbutton');
    await until(page, () => /If you save/.test(document.querySelector('dialog[open]')?.textContent ?? ''));
    assert.deepEqual(await notes(page), ['Forward button is the key for “Hold to talk” now. If you save, that hotkey is removed.', 'The program in front gets the click too.']);
    await page.keyboard.press('Escape');
    if (await page.getByRole('button', { name: /^Discard/ }).count()) await page.getByRole('button', { name: /^Discard/ }).click();
    await closed(page);
    await page.getByRole('button', { name: 'More for Back button' }).click();
    await page.getByRole('menuitem', { name: 'Remove' }).click();
    await until(page, () => /Back button is an ordinary button again/.test(document.body.textContent ?? ''));
    assert.deepEqual(await unnamedControls(page), []);
    await end();
  });

  test('a press of the back button with Ctrl held is recorded, and the browser doesn’t go back for it', async () => {
    const { page, sent, end } = await site({ admin: false });
    // Somewhere to go back to.
    await page.goto(`${h.url}/#/keyboard/keys`);
    await page.goto(`${h.url}/#/keyboard`);
    await until(page, () => !!document.querySelector('cd-keyboard-hotkeys cd-mousemap'));
    await page.getByRole('button', { name: 'New hotkey' }).click();
    await does(page, 'Hold to talk');
    // Without administrator rights it says what happens over a window that has them.
    assert.match(await page.locator('dialog[open] cd-select[label="What it does"]').getAttribute('help') ?? '', /without administrator rights: .* the next one mutes it\.$/);
    const field = page.locator('dialog[open] .kit-hotkey-key');
    await field.click();
    assert.equal(await field.getAttribute('aria-pressed'), 'true');
    await press(page, field, 'middle');
    await keyIs(page, 'Middlebutton');
    assert.equal(await field.getAttribute('aria-pressed'), 'false', 'that ends the recording');
    // The left button starts it again.
    await field.click();
    assert.equal(await field.getAttribute('aria-pressed'), 'true');
    await press(page, field, 'back', { ctrl: true });
    await keyIs(page, 'Ctrl+Backbutton');
    await until(page, () => !!document.querySelector('dialog[open] cd-note'));
    assert.deepEqual(await notes(page), ['The program in front gets the click too.']);
    await page.waitForTimeout(300);
    assert.equal(await page.evaluate(() => location.hash), '#/keyboard', 'the page stays');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await closed(page);
    assert.deepEqual(sent(), [['POST', '', { key: 'Ctrl+MouseBack', do: { action: 'microphone_talk' }, replace: false }]]);
    // Not recording, the back button is the browser's again.
    await press(page, page.locator('cd-mousemap'), 'back');
    await until(page, () => location.hash === '#/keyboard/keys');
    await end();
  });

  test('which mouse is named, kept by the mouse itself; a Stream Deck leads to where its keys are set', async () => {
    const { page, end } = await site({ mice: [...MICE, OTHER_MOUSE], decks: [{ id: 'lcd:deck', name: 'Stream Deck MK.2' }] });
    await until(page, () => !!document.querySelector('cd-mousemap [data-button]'));
    const mouse = page.locator('cd-section.kb-mouse');
    const chooser = mouse.getByRole('combobox', { name: 'Mouse' });
    const chosen = () => chooser.evaluate((s) => /** @type {HTMLSelectElement} */ (s).selectedOptions[0]?.textContent?.trim());
    // With a chooser the heading says what it is, and the chooser which one; the settings stand beside it.
    assert.equal(await mouse.getAttribute('heading'), 'Mouse');
    const [chooses, settings] = await mouse.locator('cd-select, cd-button').evaluateAll((all) => all.map((e) => e.getBoundingClientRect()).map((b) => ({ left: b.left, right: b.right, middle: b.top + b.height / 2 })));
    assert.ok(Math.abs(chooses.middle - settings.middle) < 3 && settings.left >= chooses.right, JSON.stringify([chooses, settings]));
    assert.equal(await chosen(), 'ROG Harpe II Ace', 'the connected one');
    assert.equal(await page.locator('cd-mousemap').getAttribute('label'), 'ROG Harpe II Ace');
    await chooser.selectOption({ label: 'Corsair M75' });
    await until(page, () => document.querySelector('cd-mousemap')?.getAttribute('label') === 'Corsair M75');
    assert.equal(await chosen(), 'Corsair M75');
    assert.equal(await mouse.getByRole('link').count(), 0, 'nothing to set on it');
    const deck = page.getByRole('link', { name: /^Stream Deck MK\.2/ });
    assert.equal(await deck.getAttribute('href'), '#/settings/connections/stream-deck');
    assert.match(await deck.innerText(), /Its keys are set in the Stream Deck app/);
    await page.reload();
    await shows(page, 'keyboard');
    await until(page, () => document.querySelector('cd-mousemap')?.getAttribute('label') === 'Corsair M75');
    assert.equal(await chosen(), 'Corsair M75');
    await end();
  });

  test('the drawing is one stop for Tab, and the arrow keys go through it', async () => {
    const { page, end } = await site();
    await until(page, () => !!document.querySelector('cd-keymap [data-key]'));
    assert.equal(await page.locator('cd-keymap button[tabindex="0"]').count(), 1);
    await key(page, 'KeyG').focus();
    const at = () => page.evaluate(() => /** @type {HTMLElement} */ (document.activeElement).dataset.key);
    await key(page, 'KeyG').evaluate((b) => { /** @type {any} */ (b.closest('cd-keymap')).at = 'KeyG'; });
    for (const [press, id] of [['ArrowRight', 'KeyH'], ['ArrowUp', 'KeyY'], ['ArrowUp', 'Digit6'], ['ArrowDown', 'KeyT'], ['End', 'NumpadAdd']]) {
      await page.keyboard.press(press);
      await page.waitForTimeout(30);
      assert.equal(await at(), id, press);
    }
    await end();
  });

  test('another computer looks, and changes nothing', async () => {
    const status = { version: '0.1.0', uptime_s: 10, devices: 0, this_pc: false };
    const { page, sent, end } = await site({ hotkeys: [{ key: 'Ctrl+Alt+L', do: { action: 'lighting_toggle' } }] }, { more: { '/api/status': status } });
    await until(page, () => document.querySelectorAll('cd-keymap [data-tone="marked"]').length === 1);
    assert.match(await page.locator('cd-keyboard-hotkeys cd-note').first().innerText(), /on the PC Candela runs on/);
    // Nothing asks for a click that does nothing here.
    assert.equal(await page.locator('cd-section[heading="Your keyboard"]').getAttribute('help'), 'The marked keys have a hotkey.');
    assert.equal(await page.getByRole('button', { name: 'New hotkey' }).count(), 0);
    assert.equal(await page.locator('cd-list[label="Hotkeys"] [role="switch"]').count(), 0);
    assert.equal(await page.getByRole('switch', { name: 'Say what a hotkey did' }).isDisabled(), true);
    assert.equal(await key(page, 'KeyG').isDisabled(), true);
    assert.equal(await page.locator('cd-section.kb-mouse').getAttribute('help'), 'The marked buttons have a hotkey.');
    assert.equal(await button(page, 'MouseBack').isDisabled(), true);
    assert.deepEqual(sent(), []);
    await end();
  });

  test('where the desktop has the hotkeys, the page lists the commands that do the same', async () => {
    const { page, context, end } = await site({ supported: false });
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await until(page, () => !!document.querySelector('code'));
    assert.equal(await page.locator('cd-keymap').count(), 0);
    const commands = await page.locator('code').allInnerTexts();
    assert.ok(['candela do lighting_toggle', 'candela do brightness 50', 'candela do profile Gaming', 'candela do cooling quiet', 'candela do mixer_mute spotify stream', 'candela do volume_up']
      .every((c) => commands.includes(c)), commands.join('\n'));
    assert.ok(!commands.some((c) => c.includes('microphone_talk')), 'only a key can be held');
    await page.getByRole('button', { name: 'Copy “candela do profile Gaming”' }).click();
    await until(page, () => /Copied/.test(document.body.textContent ?? ''));
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), 'candela do profile Gaming');
    await end();
  });

  test('on a phone the drawing scrolls sideways and nothing else does; its keys and the mouse’s buttons are big enough to hit', async () => {
    const { page, end } = await site({ keyboards: [K100] }, { width: 390, height: 844, touch: true });
    await until(page, () => !!document.querySelector('cd-keymap [data-key]') && !!document.querySelector('cd-mousemap [data-button]'));
    const fit = await page.evaluate(() => {
      const scroll = /** @type {HTMLElement} */ (document.querySelector('.kit-keymap-scroll'));
      const [board, mouse] = ['cd-keymap', 'cd-mousemap'].map((s) => /** @type {HTMLElement} */ (document.querySelector(s)).getBoundingClientRect());
      const drawn = /** @type {HTMLElement} */ (document.querySelector('.kit-mousemap')).getBoundingClientRect().width;
      return { inside: scroll.scrollWidth > scroll.clientWidth, page: document.documentElement.scrollWidth <= innerWidth, below: mouse.top >= board.bottom, mouse: mouse.right <= innerWidth, drawn };
    });
    assert.deepEqual(fit, { inside: true, page: true, below: true, mouse: true, drawn: 234 }, 'the mouse 1.3 times its size, for fingers');
    const { count, small } = await smallTargets(page, { within: 'cd-keyboard-hotkeys', except: 'cd-help' });
    assert.ok(count > 100, `${count} controls`);
    assert.deepEqual(small, []);
    // A tap on a button of the mouse makes a hotkey with it, as a click does.
    await button(page, 'MouseMiddle').tap();
    await keyIs(page, 'Middlebutton');
    await until(page, () => !!document.querySelector('dialog[open] cd-note'));
    assert.deepEqual(await notes(page), ['The program in front gets the click too.']);
    await end();
  });

  test('on a phone with two mice the mouse’s head wraps, and the page stays as wide as the screen', async () => {
    const { page, end } = await site({ mice: [...MICE, OTHER_MOUSE] }, { width: 390, height: 844, touch: true });
    await until(page, () => !!document.querySelector('cd-mousemap [data-button]'));
    const mouse = page.locator('cd-section.kb-mouse');
    assert.equal(await mouse.getAttribute('heading'), 'Mouse');
    const r = await page.evaluate(() => ({
      chosen: /** @type {HTMLSelectElement} */ (document.querySelector('.kb-mouse select')).selectedOptions[0]?.textContent?.trim(),
      wide: document.documentElement.scrollWidth,
      inside: [...document.querySelectorAll('.kb-mouse .kit-section-head *')].every((e) => e.getBoundingClientRect().right <= innerWidth),
    }));
    assert.deepEqual(r, { chosen: 'ROG Harpe II Ace', wide: 390, inside: true });
    await end();
  });

  test('looking from another computer on a phone, the mouse is drawn at its plain size', async () => {
    const status = { version: '0.1.0', uptime_s: 10, devices: 0, this_pc: false };
    const { page, end } = await site({}, { width: 390, height: 844, touch: true, more: { '/api/status': status } });
    await until(page, () => !!document.querySelector('cd-mousemap[disabled] [data-button]'));
    assert.equal(await page.locator('.kit-mousemap').evaluate((m) => m.getBoundingClientRect().width), 180);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 390);
    await end();
  });

  test('the mouse stands beside the keyboard while its keys can be 34 px, below it otherwise; the pair keeps to the left', async () => {
    const Q4 = { id: 'hid:q4', name: 'Keychron Q4', size: '60' };
    /** Where the mouse is, and how big the keys are. @param {import('playwright-core').Page} page */
    const where = (page) => page.evaluate(() => {
      const box = (/** @type {string} */ s) => /** @type {HTMLElement} */ (document.querySelector(s)).getBoundingClientRect();
      const [board, mouse, keys] = ['.kb-keyboard', '.kb-mouse', '.kit-keymap'].map(box);
      const cols = Number(/** @type {HTMLElement} */ (document.querySelector('.kb-boards')).style.getPropertyValue('--kb-cols'));
      return {
        beside: Math.round(mouse.top) === Math.round(board.top) && Math.round(mouse.left - board.right) === 24,
        below: mouse.top >= board.bottom && mouse.left === board.left,
        key: Math.round(keys.width / cols * 10) / 10, mouse: Math.round(mouse.width), page: document.documentElement.scrollWidth <= innerWidth,
      };
    });
    for (const [width, keyboards, want] of /** @type {const} */ ([
      // Keys of about 39 px beside the mouse. At 1100 px they'd have to be 25 px there: the mouse goes below,
      // as wide as a long name needs, and the keys are as small as they get.
      [1440, KEYBOARDS, { beside: true, below: false, key: 39.2, mouse: 180, page: true }],
      [1100, KEYBOARDS, { beside: false, below: true, key: 34, mouse: 352, page: true }],
      // A small keyboard has room beside it even on a narrow window.
      [900, [Q4], { beside: true, below: false, key: 37.5, mouse: 180, page: true }],
      // Full size, and the rest of a very wide window stays empty.
      [2560, KEYBOARDS, { beside: true, below: false, key: 56, mouse: 180, page: true }],
    ])) {
      const { page, end } = await site({ keyboards: [...keyboards] }, { width, height: 1000 });
      await until(page, () => !!document.querySelector('cd-keymap [data-key]') && !!document.querySelector('cd-mousemap [data-button]'));
      assert.deepEqual(await where(page), want, `${width} px`);
      await end();
    }
  });
});
