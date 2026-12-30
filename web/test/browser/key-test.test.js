// A keyboard's Key test on its own page under Devices (pages/devices/key-test.js,
// lib/key-test.js), in the whole website with the Keyboard page's pretend service
// (keyboard-service.js): the tab is there for a keyboard on this PC only; the keyboard is
// drawn as the Keyboard page draws it; keys light up while down and stay marked with
// Remember; Start over; the count, the key pressed last, the most at once; a key without
// a place is listed; Tab doesn't leave while it runs, Esc held ends it, a click elsewhere
// too; AltGr and Print Screen as Windows sends them; a key only the keyboard tells of;
// Candela's hotkeys rest while it runs.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, smallTargets, start, unnamedControls, until } from './harness.js';
import { K100, KEYBOARDS, keyboardService } from './keyboard-service.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** A keyboard of `GET /api/devices`, with the id of one of `GET /api/keyboards`. @param {string} id @param {string} name @param {string} [kind] */
const device = (id, name, kind = 'keyboard') => ({
  id, name, linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
  info: { id, kind, name, driver: 'corsair', vendor: 'Corsair', product: name, location: 'usb', firmware: null, serial: null },
  calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
  capabilities: { output: { type: 'live', max_fps: 60 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
  status: { state: 'running', health: 'connected', error: null, fps_avg: 60 },
  zones: [{ name: 'Keys', led_count: 8, layout: { points: Array.from({ length: 8 }, (_, k) => [(k + 0.5) / 8, 0.5]) } }],
});

const K70 = device('hid:k70', 'K70 MAX');
const OTHER = device('hid:other', 'Another keyboard');
const MOUSE = device('hid:mouse', 'Mouse', 'mouse');
const K100_DEVICE = device('hid:k100', 'K100 RGB');

const BOARD = 'cd-key-test .kt-board';
/** A key of the drawing. @param {import('playwright-core').Page} page @param {string} id */
const key = (page, id) => page.locator(`cd-key-test cd-keymap [data-key="${id}"]`);
/** The keys that look `tone`. @param {import('playwright-core').Page} page @param {'down' | 'was'} tone */
const toned = (page, tone) => page.evaluate((x) => [...document.querySelectorAll(`cd-key-test cd-keymap [data-tone="${x}"]`)].map((k) => k.getAttribute('data-key')).sort(), tone);
/** The values beside it: label and value. @param {import('playwright-core').Page} page */
const values = (page) => page.locator('cd-key-test .kt-values [data-part="status-chip"]').evaluateAll((l) => l.map((c) => c.textContent?.replace(/\s+/g, ' ').trim()));
/** Whether it runs. @param {import('playwright-core').Page} page */
const running = (page) => page.locator(BOARD).evaluate((el) => el.hasAttribute('data-running'));

/**
 * Sends a key event to the drawing as Windows' Chromium sends it, with a time of our own.
 * @param {import('playwright-core').Page} page @param {'keydown' | 'keyup'} type @param {{ code: string, key: string, repeat?: boolean }} k @param {number} [at]
 */
const send = (page, type, k, at) => page.locator(BOARD).evaluate((el, [t, kk, when]) => {
  const e = new KeyboardEvent(String(t), { ...(/** @type {any} */ (kk)), bubbles: true, cancelable: true });
  if (typeof when === 'number') Object.defineProperty(e, 'timeStamp', { value: when });
  el.dispatchEvent(e);
}, /** @type {const} */ ([type, k, at]));

describe('Devices: a keyboard’s key test', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * The website with a keyboard, on a device's page.
   * @param {{ devices?: any[], keyboards?: any[], here?: boolean, hash?: string, width?: number, scheme?: 'light' | 'dark', stored?: Record<string, unknown>, touch?: boolean }} [o]
   */
  async function site({ devices = [K70, OTHER, MOUSE], keyboards = KEYBOARDS, here = true, hash = '#/devices/hid%3Ak70/keytest', width = 1440, scheme = 'light', stored, touch } = {}) {
    const svc = keyboardService({ keyboards });
    const base = pretend({
      '/api/status': { this_pc: here, version: '0.2.0', platform: 'windows' },
      '/api/devices': devices,
      '/api/layout': { canvas: [100, 100], devices: devices.map((d, i) => ({ id: d.id, led_start: i * 10 })) },
    });
    const api = new Proxy(base, { get: (t, k) => svc.api[/** @type {string} */ (k)] ?? t[/** @type {string} */ (k)] });
    const p = await h.page({ width, height: 1000, scheme, api, stored, touch });
    await liveService(p.page);
    await p.page.goto(`${h.url}/${hash}`);
    await shows(p.page, 'devices');
    const end = async () => {
      assert.deepEqual(real(p.problems), []);
      await p.context.close();
    };
    return { ...p, svc, end };
  }

  test('the tab: a keyboard’s, on this PC, after what it does; not for another device, nor on another computer', async () => {
    const { page, end } = await site({ hash: '#/devices/hid%3Ak70/about' });
    const tabs = () => page.locator('cd-device-detail [data-part="tabs"] [role="tab"]').allInnerTexts();
    await page.locator('cd-device-about').waitFor({ timeout: 8000 });
    assert.deepEqual(await tabs(), ['Lighting', 'Key test', 'LED layout', 'Settings', 'About']);
    assert.equal(await page.getByRole('tab', { name: 'Key test' }).getAttribute('href'), '#/devices/hid%3Ak70/keytest');
    await page.goto(`${h.url}/#/devices/hid%3Amouse/about`);
    await page.locator('cd-device-about').waitFor({ timeout: 8000 });
    await until(page, () => location.hash === '#/devices/hid%3Amouse/about');
    assert.ok(!(await tabs()).includes('Key test'));
    await end();
    // Another computer: the keys pressed there would be its own, so the tab isn't there, and its address opens the first.
    const other = await site({ here: false });
    await until(other.page, () => location.hash === '#/devices/hid%3Ak70/lighting');
    assert.ok(!(await other.page.locator('cd-device-detail [data-part="tabs"] [role="tab"]').allInnerTexts()).includes('Key test'));
    assert.equal(await other.page.locator('cd-key-test').count(), 0);
    await other.end();
  });

  test('the keyboard drawn as the Keyboard page draws it; keys light up while down; Remember keeps them; the values; Start over', async () => {
    const { page, svc, end } = await site();
    await page.locator(BOARD).waitFor({ timeout: 8000 });
    // The K70 as its lights tell it: full size, European, its G keys at the left.
    assert.equal(await key(page, 'IntlBackslash').count(), 1);
    assert.equal(await key(page, 'extra:G1').count(), 1);
    assert.equal(await key(page, 'KeyY').innerText(), 'Z');
    assert.deepEqual(await values(page), ['Pressed 0 of 104', 'Last –', 'At once 0']);
    assert.equal(await page.getByRole('button', { name: 'Start over' }).count(), 0, 'nothing to clear');
    assert.deepEqual(await unnamedControls(page), []);

    await page.getByRole('button', { name: 'Start', exact: true }).click();
    await until(page, (sel) => document.activeElement === document.querySelector(sel), BOARD);
    assert.equal(await running(page), true);
    assert.equal(await page.getByRole('button', { name: 'Stop' }).count(), 1);
    assert.match(await page.locator('cd-key-test .kt > cd-toolbar').innerText(), /Hold Esc to stop/);
    // Candela's own hotkeys rest meanwhile.
    for (let i = 0; i < 50 && !svc.state.paused.length; i++) await page.waitForTimeout(20);
    assert.deepEqual(svc.state.paused, [60]);

    await page.keyboard.down('KeyY');
    await page.keyboard.down('ShiftLeft');
    assert.deepEqual(await toned(page, 'down'), ['KeyY', 'ShiftLeft']);
    // A held key repeats: one press.
    await page.keyboard.down('KeyY');
    await page.keyboard.up('KeyY');
    await page.keyboard.up('ShiftLeft');
    assert.deepEqual(await toned(page, 'down'), []);
    assert.deepEqual(await toned(page, 'was'), ['KeyY', 'ShiftLeft']);
    // Down and pressed before differ by more than colour: filled, and outlined with a tick.
    await page.keyboard.down('KeyA');
    const looks = await page.evaluate(() => Object.fromEntries(['KeyA', 'KeyY', 'KeyB'].map((id) => {
      const el = /** @type {HTMLElement} */ (document.querySelector(`cd-key-test [data-key="${id}"]`));
      const cs = getComputedStyle(el);
      return [id, { fill: cs.backgroundColor, border: cs.borderTopWidth, tick: !!el.querySelector('.kit-keymap-mark') }];
    })));
    assert.notEqual(looks.KeyA.fill, looks.KeyY.fill, 'down is filled');
    assert.equal(looks.KeyY.fill, looks.KeyB.fill, 'pressed before is not');
    assert.deepEqual([looks.KeyY.border, looks.KeyY.tick, looks.KeyA.tick, looks.KeyB.border, looks.KeyB.tick], ['2px', true, false, '1px', false]);
    await page.keyboard.up('KeyA');
    assert.deepEqual(await values(page), ['Pressed 3 of 104', 'Last A · KeyA', 'At once 2']);
    // The key pressed last is said politely once the keys rest, not every key.
    await until(page, () => document.querySelector('cd-key-test [data-part="said"]')?.textContent === 'A · KeyA; 3 of 104 pressed');
    assert.equal(await page.locator('cd-key-test [data-part="said"]').getAttribute('aria-live'), 'polite');

    // A click elsewhere ends it.
    await page.mouse.click(700, 960);
    await until(page, (sel) => !document.querySelector(sel)?.hasAttribute('data-running'), BOARD);
    for (let i = 0; i < 50 && svc.state.paused.length < 2; i++) await page.waitForTimeout(20);
    assert.deepEqual(svc.state.paused, [60, 0], 'the hotkeys work again');
    // Remember off: only what is down shows; on again, what was pressed comes back.
    await page.getByRole('switch', { name: 'Remember' }).click();
    assert.deepEqual(await toned(page, 'was'), []);
    assert.equal(await page.evaluate(() => localStorage.getItem('candela.devices.keyTestRemember')), 'false');
    await page.locator(BOARD).click();
    assert.equal(await running(page), true, 'a click on the drawing starts it');
    await page.keyboard.down('KeyQ');
    assert.deepEqual(await toned(page, 'down'), ['KeyQ']);
    await page.keyboard.up('KeyQ');
    assert.deepEqual(await toned(page, 'was'), []);
    assert.deepEqual(await values(page), ['Pressed 4 of 104', 'Last Q · KeyQ', 'At once 2']);
    await page.getByRole('button', { name: 'Stop' }).click();
    assert.equal(await running(page), false);
    await page.getByRole('switch', { name: 'Remember' }).click();
    assert.deepEqual(await toned(page, 'was'), ['KeyA', 'KeyQ', 'KeyY', 'ShiftLeft']);
    // Start over clears the marks and the values, and goes itself.
    await page.getByRole('button', { name: 'Start over' }).click();
    assert.deepEqual(await toned(page, 'was'), []);
    assert.deepEqual(await values(page), ['Pressed 0 of 104', 'Last –', 'At once 0']);
    assert.equal(await page.getByRole('button', { name: 'Start over' }).count(), 0);
    await end();
  });

  test('while it runs the keys are the test’s: Tab doesn’t leave, F5 and Alt do nothing; Esc held for a second ends it, a short one is a key', async () => {
    const { page, end } = await site();
    await page.locator(BOARD).waitFor({ timeout: 8000 });
    // Tab onto the drawing starts nothing: it isn't on the way, and the key isn't taken.
    await page.getByRole('button', { name: 'Start', exact: true }).focus();
    await page.keyboard.press('Tab');
    assert.equal(await running(page), false);
    await page.getByRole('button', { name: 'Start', exact: true }).focus();
    await page.keyboard.press('Enter');
    await until(page, (sel) => document.activeElement === document.querySelector(sel), BOARD);
    // Enter's letting go, which came from Start, is no key.
    assert.deepEqual(await toned(page, 'was'), []);
    const url = page.url();
    for (const k of ['Tab', 'Shift+Tab', 'F5', 'Alt', 'Space', 'BracketRight']) await page.keyboard.press(k);
    assert.equal(await page.evaluate((sel) => document.activeElement === document.querySelector(sel), BOARD), true, 'the focus stays');
    assert.equal(page.url(), url, 'nothing moved on: ] opens no other device');
    assert.equal(await page.evaluate(() => scrollY), 0, 'Space scrolled nothing');
    assert.deepEqual(await toned(page, 'was'), ['AltLeft', 'BracketRight', 'F5', 'ShiftLeft', 'Space', 'Tab']);
    // A short Esc is a key like any other.
    await page.keyboard.press('Escape');
    assert.equal(await running(page), true);
    assert.ok((await toned(page, 'was')).includes('Escape'));
    // Held for a second: it ends, and the focus goes to Start.
    await page.keyboard.down('Escape');
    await page.waitForTimeout(400);
    await page.keyboard.down('Escape');
    assert.equal(await running(page), true);
    await until(page, (sel) => !document.querySelector(sel)?.hasAttribute('data-running'), BOARD);
    await page.keyboard.up('Escape');
    assert.equal(await page.evaluate(() => document.activeElement?.closest('.kt-start') !== null), true);
    // The window going to the background ends it too.
    await page.getByRole('button', { name: 'Start', exact: true }).click();
    assert.equal(await running(page), true);
    await page.keyboard.down('KeyW');
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    assert.equal(await running(page), false);
    assert.deepEqual(await toned(page, 'down'), [], 'what was down is let go');
    await end();
  });

  test('AltGr as Windows sends it marks the right Alt alone; Print Screen, let go only, is pressed; F13 has no place and is listed', async () => {
    const { page, end } = await site();
    await page.locator(BOARD).waitFor({ timeout: 8000 });
    await page.getByRole('button', { name: 'Start', exact: true }).click();
    // AltGr: a made-up left Ctrl, and at once the right Alt; both let go.
    await send(page, 'keydown', { code: 'ControlLeft', key: 'Control' }, 5000);
    await send(page, 'keydown', { code: 'AltRight', key: 'AltGraph' }, 5000);
    assert.deepEqual(await toned(page, 'down'), ['AltRight']);
    await send(page, 'keydown', { code: 'ControlLeft', key: 'Control', repeat: true }, 5400);
    await send(page, 'keydown', { code: 'AltRight', key: 'AltGraph', repeat: true }, 5400);
    await send(page, 'keyup', { code: 'ControlLeft', key: 'Control' }, 5600);
    await send(page, 'keyup', { code: 'AltRight', key: 'AltGraph' }, 5600);
    assert.deepEqual(await toned(page, 'was'), ['AltRight']);
    assert.deepEqual(await values(page), ['Pressed 1 of 104', 'Last Alt · AltRight', 'At once 1']);
    // Print Screen: only its letting go comes.
    await send(page, 'keyup', { code: 'PrintScreen', key: 'PrintScreen' });
    assert.deepEqual(await toned(page, 'down'), ['PrintScreen'], 'shown down for a moment');
    await until(page, () => !document.querySelector('cd-key-test [data-tone="down"]'));
    assert.deepEqual(await toned(page, 'was'), ['AltRight', 'PrintScreen']);
    // F13 and a key the browser has no place for: listed under the drawing, not counted.
    await send(page, 'keydown', { code: 'F13', key: 'F13' });
    await send(page, 'keyup', { code: 'F13', key: 'F13' });
    await send(page, 'keydown', { code: '', key: 'LaunchMail' });
    const loose = page.locator('cd-key-test [data-part="loose"]');
    await loose.waitFor();
    assert.match(await loose.innerText(), /^Not on the drawing\s+F13\s+LaunchMail$/);
    assert.deepEqual(await page.locator('cd-key-test').evaluate((el) => /** @type {any} */ (el).loose), [
      { id: 'F13', code: 'F13', name: 'F13' }, { id: 'key:LaunchMail', code: '', name: 'LaunchMail' },
    ]);
    assert.deepEqual((await values(page))[0], 'Pressed 2 of 104');
    await end();
  });

  test('a key only the keyboard tells of comes from the service while it runs, and shows pressed', async () => {
    const { page, svc, calls, end } = await site({ devices: [K100_DEVICE], keyboards: [K100], hash: '#/devices/hid%3Ak100/keytest' });
    await page.locator(BOARD).waitFor({ timeout: 8000 });
    // Its shape the K100's lights don't tell: the user says it, as on the Keyboard page.
    assert.equal(await page.getByRole('radiogroup', { name: 'Shape' }).count(), 1);
    assert.equal(await page.locator('cd-key-test cd-select').count(), 0, 'its size it tells');
    const heard = () => calls.filter((c) => c.path === '/api/hotkeys/heard').length;
    assert.equal(heard(), 0, 'nothing is asked before it runs');
    await page.getByRole('button', { name: 'Start', exact: true }).click();
    for (let i = 0; i < 50 && !heard(); i++) await page.waitForTimeout(20);
    assert.equal(heard(), 1);
    svc.press('G1');
    await until(page, () => !!document.querySelector('cd-key-test [data-key="extra:G1"][data-tone]'));
    for (let i = 0; i < 50 && heard() < 2; i++) await page.waitForTimeout(20);
    svc.press('DialRight');
    await until(page, () => document.querySelector('cd-key-test [data-key="extra:Dial"]')?.getAttribute('data-tone') === 'down');
    await until(page, () => document.querySelector('cd-key-test [data-key="extra:Dial"]')?.getAttribute('data-tone') === 'was');
    assert.deepEqual(await toned(page, 'was'), ['extra:Dial', 'extra:G1']);
    assert.equal((await values(page))[1], 'Last Knob right');
    await page.getByRole('button', { name: 'Stop' }).click();
    for (let i = 0; i < 50 && svc.state.paused.at(-1) !== 0; i++) await page.waitForTimeout(20);
    assert.deepEqual(svc.state.paused.at(-1), 0);
    await end();
  });

  test('another keyboard opened in the same page starts afresh, and ends a test that runs', async () => {
    const { page, end } = await site();
    await page.locator(BOARD).waitFor({ timeout: 8000 });
    await page.getByRole('button', { name: 'Start', exact: true }).click();
    await page.keyboard.press('KeyQ');
    await send(page, 'keydown', { code: 'F13', key: 'F13' });
    assert.deepEqual(await toned(page, 'was'), ['KeyQ']);
    await page.evaluate(() => { location.hash = '#/devices/hid%3Aother/keytest'; });
    await until(page, () => document.querySelector('cd-key-test cd-select') !== null);
    assert.deepEqual(await toned(page, 'was'), []);
    assert.equal(await page.locator('cd-key-test [data-part="loose"]').count(), 0);
    assert.deepEqual((await values(page)).slice(1), ['Last –', 'At once 0']);
    assert.equal(await running(page), false);
    await end();
  });

  test('a keyboard that doesn’t tell its size: the user picks it with the Keyboard page’s controls and choices', async () => {
    const { page, end } = await site({ hash: '#/devices/hid%3Aother/keytest', stored: { 'keyboard.shape': 'ansi' } });
    await page.locator(BOARD).waitFor({ timeout: 8000 });
    const size = page.locator('cd-key-test cd-select select');
    // Only sizes: no other keyboard to pick here.
    assert.deepEqual(await size.locator('option').allInnerTexts(), ['Full size', '96 %, number pad close by', 'Without a number pad', '75 %, compact', '65 %, no F keys', '60 %, no arrow keys']);
    assert.equal(await key(page, 'IntlBackslash').count(), 0, 'American, as kept');
    await size.selectOption({ label: 'Without a number pad' });
    await until(page, () => !document.querySelector('cd-key-test [data-key="Numpad5"]'));
    assert.equal(await page.evaluate(() => localStorage.getItem('candela.keyboard.board')), '"size:80"');
    assert.deepEqual((await values(page))[0], 'Pressed 0 of 87');
    await end();
  });

  test('every control has a name and, on a touch screen, a target large enough; running too', async () => {
    const { page, end } = await site({ hash: '#/devices/hid%3Aother/keytest', touch: true, width: 900 });
    await page.locator(BOARD).waitFor({ timeout: 8000 });
    await page.locator(BOARD).click();
    await send(page, 'keydown', { code: 'F13', key: 'F13' });
    await page.locator('cd-key-test [data-part="loose"]').waitFor();
    assert.equal(await running(page), true);
    assert.deepEqual(await unnamedControls(page), []);
    assert.equal(await page.getByRole('application', { name: 'Key test of Another keyboard' }).count(), 1);
    // Looking at the targets moves the focus nowhere, but scrolls: the test may end, what is looked at stays.
    const { count, small } = await smallTargets(page, { within: 'cd-key-test' });
    assert.ok(count >= 5, `controls: ${count}`);
    assert.deepEqual(small, []);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
    await end();
  });
});
