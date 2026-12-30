// Keybinds › Hotkeys (#/keyboard) with more than a keyboard and a mouse, on a pretend PC
// (keyboard-service.js): a stick and a Stream Deck chosen and drawn, what is pressed on them
// lit up, hotkeys made from their buttons; and a hotkey that presses another key.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { DECK, STICK, keyboardService } from './keyboard-service.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

describe('hotkeys on other devices', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** @param {Parameters<typeof keyboardService>[0]} [o] @param {Parameters<typeof h.page>[0]} [how] */
  async function site(o, how = {}) {
    const svc = keyboardService(o);
    const base = pretend();
    const api = new Proxy(base, { get: (t, k) => svc.api[/** @type {string} */ (k)] ?? t[/** @type {string} */ (k)] });
    const p = await h.page({ width: 1280, height: 1100, api, ...how });
    await liveService(p.page);
    await p.page.goto(`${h.url}/#/keyboard`);
    await shows(p.page, 'keyboard');
    const sent = () => p.calls.filter((c) => c.path.startsWith('/api/hotkeys') && c.method !== 'GET' && !/\/(check|pause|heard|pressed)$/.test(c.path))
      .map((c) => [c.method, c.path.replace('/api/hotkeys', ''), c.body]);
    const end = async () => {
      assert.deepEqual(real(p.problems), []);
      await p.context.close();
    };
    return { ...p, svc, sent, end };
  }

  /** @typedef {import('playwright-core').Page} Page */
  const key = (/** @type {Page} */ page, /** @type {string} */ id) => page.locator(`cd-keymap [data-key="${id}"]`);
  /** Chooses which device is drawn. @param {Page} page @param {string} name */
  const choose = (page, name) => page.getByRole('radio', { name, exact: true }).click();
  const drawn = (/** @type {Page} */ page, /** @type {string} */ name) => until(page, (want) => document.querySelector('cd-keymap')?.getAttribute('label') === want, name);
  const down = (/** @type {Page} */ page) => page.locator('cd-keymap [data-down]').evaluateAll((keys) => keys.map((k) => /** @type {HTMLElement} */ (k).dataset.key));
  const keyIs = (/** @type {Page} */ page, /** @type {string} */ text) => until(page, (want) => (document.querySelector('dialog[open] .kit-hotkey-key')?.textContent ?? '').replace(/\s+/g, '') === want, text);
  const closed = (/** @type {Page} */ page) => until(page, () => !document.querySelector('dialog[open]'));
  const notes = (/** @type {Page} */ page) => page.evaluate(() => [...document.querySelectorAll('dialog[open] cd-note')].map((n) => /** @type {any} */ (n).text));
  const does = (/** @type {Page} */ page, /** @type {string} */ label) => page.getByRole('dialog').getByRole('combobox', { name: 'What it does' }).selectOption({ label });
  const save = (/** @type {Page} */ page) => page.getByRole('button', { name: 'Save', exact: true });
  /** The field whose key a hotkey presses. */
  const toPress = (/** @type {Page} */ page) => page.getByRole('dialog').getByRole('button', { name: /^Key to press/ });

  test('without another device the page is as it was; with one there is a choice, kept in this browser', async () => {
    const plain = await site();
    await until(plain.page, () => !!document.querySelector('cd-keymap [data-key="KeyG"]'));
    assert.equal(await plain.page.getByRole('radiogroup', { name: 'Device' }).count(), 0);
    assert.ok(!plain.calls.some((c) => c.path.endsWith('/pressed')), 'nothing is listened to for the page');
    await plain.end();

    const { page, end } = await site({ controllers: [STICK, { ...STICK, id: '3344-0194-99999999' }, DECK] });
    await until(page, () => !!document.querySelector('cd-keymap [data-key="KeyG"]'));
    const choices = page.getByRole('radiogroup', { name: 'Device' }).locator('.seg-text');
    assert.deepEqual(await choices.allInnerTexts(), ['Keyboard and mouse', 'VPC Stick MT-50CM2', 'VPC Stick MT-50CM2 (2)', 'Stream Deck +']);
    await choose(page, 'Stream Deck +');
    await drawn(page, 'Stream Deck +');
    assert.equal(await page.locator('cd-mousemap').count(), 0);
    // Eight keys in two rows of four, and a knob under each column.
    const at = (/** @type {string} */ id) => key(page, id).evaluate((k) => { const b = k.getBoundingClientRect(); return [Math.round(b.left), Math.round(b.top)]; });
    const [one, four, five, knob] = await Promise.all(['Button1', 'Button4', 'Button5', 'Dial1'].map(at));
    assert.ok(four[1] === one[1] && four[0] > one[0] && five[0] === one[0] && five[1] > one[1] && knob[1] > five[1], JSON.stringify([one, four, five, knob]));
    assert.deepEqual(await unnamedControls(page), []);
    await page.reload();
    await shows(page, 'keyboard');
    await drawn(page, 'Stream Deck +');
    await end();
  });

  test('a button pressed on the stick lights up, a short tap too, and a click on it makes a hotkey', async () => {
    const { page, svc, sent, end } = await site({ controllers: [STICK] });
    await choose(page, STICK.name);
    await drawn(page, STICK.name);
    svc.hold([`Button5@${STICK.id}`, `Hat1Up@${STICK.id}`, 'Button7@3344-0195']);
    await until(page, () => document.querySelectorAll('cd-keymap [data-down]').length === 2);
    assert.deepEqual((await down(page)).sort(), ['Button5', 'Hat1Up'], 'another device’s isn’t shown here');
    svc.hold([]);
    // What was pressed last shows a moment longer, then nothing does.
    await until(page, () => document.querySelectorAll('cd-keymap [data-down]').length === 0);
    // Pressed and let go before the page could ask again.
    svc.hold([], `Button12@${STICK.id}`);
    await until(page, () => document.querySelector('cd-keymap [data-down]')?.getAttribute('data-key') === 'Button12');
    await until(page, () => document.querySelectorAll('cd-keymap [data-down]').length === 0);

    await key(page, 'Button5').click();
    await keyIs(page, 'Button5');
    await until(page, () => [...document.querySelectorAll('dialog[open] cd-note')].some((n) => /Games go on seeing/.test(/** @type {any} */ (n).text)));
    assert.match(await page.getByRole('dialog').innerText(), /VPC Stick MT-50CM2/, 'whose button it is');
    await does(page, 'Next profile');
    await save(page).click();
    await closed(page);
    assert.deepEqual(sent(), [['POST', '', { key: `Button5@${STICK.id}`, do: { action: 'profile_next' }, replace: false }]]);
    assert.equal(await key(page, 'Button5').getAttribute('aria-label'), 'Button 5: Button 5: Next profile');
    const row = page.locator('cd-list[label="Hotkeys"] cd-item').first();
    assert.deepEqual([await row.getAttribute('heading'), await row.locator('kbd').innerText()], ['Next profile', 'Button 5']);
    assert.match(await row.innerText(), /VPC Stick MT-50CM2/);
    await end();
  });

  test('a stick that is away: its hotkey says so and keeps its name, and the page shows the keyboard', async () => {
    const { page, svc, end } = await site({ hotkeys: [{ key: `Hat1Up@${STICK.id}`, device: STICK.name, do: { action: 'profile_next' } }], controllers: [] });
    await until(page, () => document.querySelectorAll('cd-list[label="Hotkeys"] cd-item').length === 2);
    const row = page.locator('cd-list[label="Hotkeys"] cd-item').first();
    assert.match(await row.innerText(), /Hat 1 ↑/);
    assert.match(await row.innerText(), /The device isn’t plugged in/);
    await row.click();
    await until(page, () => [...document.querySelectorAll('dialog[open] cd-note')].some((n) => /isn’t plugged in now/.test(/** @type {any} */ (n).text)));
    assert.equal(svc.state.hotkeys.length, 1);
    await end();
  });

  test('any button can be pressed for a new hotkey; a knob gets three things to do', async () => {
    const { page, svc, sent, end } = await site({ controllers: [STICK, DECK] });
    await page.getByRole('button', { name: 'New hotkey' }).click();
    await does(page, 'Lighting on or off');
    await page.getByRole('dialog').getByRole('button', { name: /^Key: None/ }).click();
    await until(page, () => /Press the keys/.test(document.querySelector('dialog[open] .kit-hotkey-key')?.textContent ?? ''));
    svc.press(`Shift+Button3@${DECK.id}`);
    await keyIs(page, 'Shift+Button3');
    assert.ok(!(await notes(page)).some((n) => /Games go on/.test(n)), 'nobody else sees a Stream Deck’s keys');
    await save(page).click();
    await closed(page);
    assert.deepEqual(sent().map(([, , body]) => body.key), [`Shift+Button3@${DECK.id}`]);
    await choose(page, DECK.name);
    await drawn(page, DECK.name);
    await key(page, 'Dial2').click();
    await page.getByRole('menuitem', { name: 'Use it for the volume' }).click();
    await until(page, () => document.querySelectorAll('cd-list[label="Hotkeys"] cd-item').length === 5);
    assert.deepEqual(sent().slice(1).map(([, , body]) => [body.key, body.do.action]),
      [[`Dial2Right@${DECK.id}`, 'volume_up'], [`Dial2Left@${DECK.id}`, 'volume_down'], [`Dial2Press@${DECK.id}`, 'volume_mute']]);
    await end();
  });

  test('a hotkey presses another key: any key alone, Escape too, but none of Candela’s own', async () => {
    const { page, sent, end } = await site({ controllers: [STICK], hotkeys: [{ key: 'Ctrl+Alt+L', do: { action: 'profile_next' } }] });
    await choose(page, STICK.name);
    await key(page, 'Button1').click();
    await keyIs(page, 'Button1');
    await does(page, 'Press a key');
    assert.equal(await save(page).isDisabled(), true, 'which key?');
    await toPress(page).click();
    await page.keyboard.press('Control+Alt+KeyL');
    await until(page, () => /one of Candela’s own hotkeys/.test(document.querySelector('dialog[open]')?.textContent ?? ''));
    await page.keyboard.press('Escape');
    await until(page, () => !!document.querySelector('dialog[open]') && document.querySelectorAll('dialog[open] .kit-hotkey-key')[0]?.textContent?.trim() === 'Esc');
    // Shift alone, pressed and let go.
    await toPress(page).click();
    await page.keyboard.press('ShiftLeft');
    await until(page, () => document.querySelectorAll('dialog[open] .kit-hotkey-key')[0]?.textContent?.trim() === 'Shift');
    // The key right of L with Shift: what stands on it shows, and its name is saved.
    await toPress(page).click();
    await page.keyboard.press('Shift+Semicolon');
    await until(page, () => /Shift\s*\+\s*Ö/.test(document.querySelector('dialog[open] .kit-hotkey-key')?.textContent ?? ''));
    await save(page).click();
    await closed(page);
    assert.deepEqual(sent(), [['POST', '', { key: `Button1@${STICK.id}`, do: { action: 'key_press', keys: 'Shift+Oem3' }, replace: false }]]);
    const row = page.locator('cd-list[label="Hotkeys"] cd-item').nth(1);
    assert.equal(await row.getAttribute('heading'), 'Press Shift+Ö');
    // Opened again, it shows the same.
    await row.click();
    await until(page, () => /Shift\s*\+\s*Ö/.test(document.querySelector('dialog[open] .kit-hotkey-key')?.textContent ?? ''));
    await end();
  });

  test('on a phone a stick’s buttons stand in shorter rows, and nothing goes beyond the screen', async () => {
    const { page, end } = await site({ controllers: [STICK] }, { width: 390, height: 844, touch: true });
    await choose(page, STICK.name);
    await drawn(page, STICK.name);
    const fit = await page.evaluate(() => {
      const scroll = /** @type {HTMLElement} */ (document.querySelector('.kit-keymap-scroll'));
      return [scroll.scrollWidth <= scroll.clientWidth, document.documentElement.scrollWidth <= innerWidth];
    });
    assert.deepEqual(fit, [true, true]);
    await end();
  });
});
