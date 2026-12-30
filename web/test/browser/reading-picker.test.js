// @ts-check
// Choosing a reading by clicking its device (kit/reading-picker.js), alone and in the
// signal fields' popover (editors/signal-browser.js), on a made-up PC
// (fixtures/readings-pc.js).
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';
import { PC, PC_GAMES } from '../fixtures/readings-pc.js';

const skip = await skipReason();

describe('the reading chooser', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** The website with a chooser in a box, and what it sent in `window.sent`. @param {Record<string, unknown>} props @param {{ width?: number, height?: number }} [size] */
  async function picker(props, { width = 1440, height = 900 } = {}) {
    const made = await h.page({ width, height, api: pretend({ '/api/devices': [], '/api/lcds': [], '/api/signals': PC, '/api/games': PC_GAMES }) });
    await liveService(made.page);
    await made.page.goto(`${h.url}/#/devices`);
    await shows(made.page, 'devices');
    await made.page.evaluate(async ({ props, PC, PC_GAMES }) => {
      await import(/** @type {any} */ ('/js/kit/reading-picker.js'));
      const box = document.createElement('div');
      box.popover = 'manual';
      Object.assign(box.style, { width: 'min(720px, calc(100vw - 16px))', height: '500px', padding: '12px', boxSizing: 'border-box' });
      const el = /** @type {any} */ (document.createElement('cd-reading-picker'));
      Object.assign(el, { signals: PC, games: PC_GAMES }, props);
      /** @type {any} */ (window).sent = [];
      for (const n of ['pick', 'change']) el.addEventListener(n, (/** @type {any} */ e) => /** @type {any} */ (window).sent.push([n, e.detail?.value ?? e.detail]));
      box.append(el);
      document.body.append(box);
      box.showPopover();
      await el.updateComplete;
    }, { props, PC, PC_GAMES });
    const el = made.page.locator('cd-reading-picker');
    return { ...made, el, sent: () => made.page.evaluate(() => /** @type {any} */ (window).sent) };
  }
  const names = (/** @type {import('playwright-core').Locator} */ rows) => rows.locator('.kit-rp-name').allTextContents();

  test('a click on a device shows its main readings, the rest in closed groups; Back returns to it', async () => {
    const { page, el, sent, problems, context } = await picker({});
    const tiles = el.locator('.kit-rp-tile');
    assert.equal(await tiles.count(), 19);
    const boxes = await tiles.evaluateAll((l) => l.map((x) => { const r = x.getBoundingClientRect(); return `${Math.round(r.width)}x${Math.round(r.height)}`; }));
    assert.equal(new Set(boxes).size, 1, `equal tiles: ${boxes}`);
    await tiles.filter({ hasText: 'WireView' }).click();
    assert.deepEqual(await names(el.locator('.kit-rp-row')), ['Power', 'Voltage', 'Total current', 'Highest pin current', 'Onboard temperature (in)', 'Onboard temperature (out)']);
    assert.equal(await el.locator('.kit-rp-row', { hasText: 'Voltage' }).locator('.kit-rp-num').textContent(), '12.080 V');
    assert.deepEqual(await el.locator('.kit-rp-group summary span:not(.kit-rp-count)').allTextContents(), ['More readings', 'Single pins and cores']);
    await el.locator('[data-group="detail"] summary').click();
    await el.locator('.kit-rp-row', { hasText: '12V pin 4 current' }).waitFor();
    await el.getByRole('button', { name: 'All devices' }).click();
    assert.equal(await page.evaluate(() => /** @type {HTMLElement} */ (document.activeElement)?.dataset.key), 'src:wireview/DEMO0WV2');
    await tiles.filter({ hasText: 'WireView' }).click();
    await el.locator('.kit-rp-row').first().click();
    assert.deepEqual(await sent(), [['pick', 'wireview.power']]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('live values change in place', async () => {
    const { page, el, context } = await picker({ device: 'cpu' });
    const row = el.locator('.kit-rp-row', { hasText: 'Load' });
    assert.equal(await row.locator('.kit-rp-num').textContent(), '18.0 %');
    await row.evaluate((n) => { /** @type {any} */ (n).same = true; });
    await page.evaluate((PC) => { /** @type {any} */ (document.querySelector('cd-reading-picker')).signals = { ...PC, signals: { ...PC.signals, 'cpu.load': 77 } }; }, PC);
    await until(page, () => [...document.querySelectorAll('.kit-rp-num')].some((n) => n.textContent === '77.0 %'));
    assert.equal(await row.evaluate((n) => /** @type {any} */ (n).same), true, 'the same row');
    await context.close();
  });

  test('ticking several, up to the limit; the search’s own events stay inside', async () => {
    const { el, sent, context } = await picker({ multiple: true, limit: 2, value: ['cpu.temp'], device: 'cpu' }, { width: 420, height: 860 });
    const box = (/** @type {string} */ name) => el.getByRole('checkbox', { name });
    assert.equal(await box('Temperature').getAttribute('aria-checked'), 'true');
    await box('Load').click();
    assert.equal(await box('Clock').isDisabled(), true, 'full');
    assert.equal(await el.locator('.kit-rp-foot').textContent(), '2 of 2 chosen');
    await box('Temperature').click();
    await el.getByRole('searchbox').fill('gpu temp');
    await el.getByRole('searchbox').press('Tab');
    assert.deepEqual(await sent(), [['change', ['cpu.temp', 'cpu.load']], ['change', ['cpu.load']]]);
    // A phone: one column, nothing wider than it.
    await el.getByRole('searchbox').fill('');
    await el.getByRole('button', { name: 'All devices' }).click();
    assert.equal(new Set(await el.locator('.kit-rp-tile').evaluateAll((l) => l.map((x) => Math.round(x.getBoundingClientRect().left)))).size, 1);
    assert.equal(await el.locator('.kit-rp-body').evaluate((n) => n.scrollWidth <= n.clientWidth), true);
    await context.close();
  });

  test('only temperatures; the keyboard alone', async () => {
    const { page, el, sent, context } = await picker({ only: 'temperature' });
    assert.equal(await el.locator('.kit-rp-tile', { hasText: 'War Thunder' }).count(), 0);
    await el.getByRole('searchbox').focus();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Enter');
    await el.locator('.kit-rp-device').waitFor();
    assert.deepEqual(await names(el.locator('.kit-rp-row')), ['Temperature', 'Memory temperature']);
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    assert.deepEqual(await sent(), [['pick', 'gpu.vram_temp']]);
    await context.close();
  });

  test('a signal field: opens at the reading in use, finds everything, still takes any name', async () => {
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api: pretend({ '/api/devices': [], '/api/lcds': [], '/api/signals': PC, '/api/games': PC_GAMES }) });
    await liveService(page);
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'devices');
    await page.evaluate(async ({ PC, PC_GAMES }) => {
      const { signalField } = await import(/** @type {any} */ ('/js/editors/signal-browser.js'));
      const { signalOptions } = await import(/** @type {any} */ ('/js/lib/signals.js'));
      const input = document.createElement('input');
      input.id = 'sig';
      input.value = 'sensor:nvml/pci-1-0-0/temp';
      const el = signalField(input, () => signalOptions(PC, PC_GAMES)).el;
      Object.assign(el.style, { position: 'fixed', top: '80px', left: '600px', zIndex: '5' });
      document.body.append(el);
    }, { PC, PC_GAMES });
    const browse = page.getByRole('button', { name: 'Browse readings' });
    const pop = page.getByRole('dialog', { name: 'Choose a reading' });
    await browse.click();
    // The sensor in use stands for the card's temperature, under its own name.
    const used = pop.locator('.kit-rp-row[aria-current="true"]');
    assert.equal(await used.getAttribute('data-value'), 'sensor:nvml/pci-1-0-0/temp');
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('type')), 'search');
    await page.keyboard.type('pin 3 current');
    assert.equal(await pop.locator('.kit-rp-row').count(), 2);
    await page.keyboard.press('Enter');
    await pop.waitFor({ state: 'detached' });
    const name = await page.locator('#sig').inputValue();
    assert.match(name, /pin3_current$/);
    // What was used last is on top of the devices.
    await page.locator('#sig').fill('my.own_name');
    await browse.click();
    assert.equal(await pop.locator('.kit-rp-recent .kit-rp-row').first().getAttribute('data-value'), name);
    await page.keyboard.type('my.own');
    assert.match(String(await pop.locator('.kit-rp-empty').textContent()), /Nothing matches “my\.own”.*used as it is/);
    await page.keyboard.press('Escape');
    if (await pop.count()) await page.keyboard.press('Escape');
    await pop.waitFor({ state: 'detached' });
    assert.equal(await page.locator('#sig').inputValue(), 'my.own_name');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('in a dialog the chooser and the suggestions are above it; Escape closes only them', async () => {
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api: pretend({ '/api/devices': [], '/api/lcds': [], '/api/signals': PC, '/api/games': PC_GAMES }) });
    await liveService(page);
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'devices');
    await page.evaluate(async ({ PC, PC_GAMES }) => {
      const { signalField } = await import(/** @type {any} */ ('/js/editors/signal-browser.js'));
      const { signalOptions } = await import(/** @type {any} */ ('/js/lib/signals.js'));
      const { openDialog } = await import(/** @type {any} */ ('/js/kit/dialog.js'));
      const input = document.createElement('input');
      input.id = 'sig';
      openDialog({ heading: 'A sensor', body: signalField(input, () => signalOptions(PC, PC_GAMES)).el });
    }, { PC, PC_GAMES });
    const dialog = page.getByRole('dialog', { name: 'A sensor' });
    const pop = page.getByRole('dialog', { name: 'Choose a reading' });
    const browse = page.getByRole('button', { name: 'Browse readings' });
    await browse.click();
    // Real clicks: they fail on what the dialog covers or makes unusable.
    await pop.locator('.kit-rp-tile', { hasText: 'WireView' }).click();
    await pop.locator('.kit-rp-row').first().click();
    await pop.waitFor({ state: 'detached' });
    assert.equal(await page.locator('#sig').inputValue(), 'wireview.power');
    await browse.click();
    await pop.waitFor();
    await page.keyboard.press('Escape');
    await pop.waitFor({ state: 'detached' });
    assert.equal(await dialog.isVisible(), true, 'the dialog stays');
    await page.locator('#sig').fill('cpu.temp');
    await page.locator('.pop.combo .opt').first().click();
    assert.equal(await page.locator('#sig').inputValue(), 'cpu.temp');
    assert.equal(await page.locator('.pop.combo').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
