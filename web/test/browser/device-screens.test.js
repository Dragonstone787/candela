// Screens in Devices, in the whole website: there is no Screens page, and its
// old addresses lead to Devices (`#/screens` to the list, a screen's own address
// built into a device to that device's Screen tab, named after the device); the
// on-screen display is a page of its own, right after Performance in the
// navigation (`#/osd`, its old addresses leading there); a screen built into a
// device is listed once, as that device; and what the Screens page offered is in
// Devices' Add a device: a dashboard window, and the screens Candela drives with
// what keeps them closed here and a rescan. A screen's preview is live while the
// window shows and rests while it is hidden.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { raw, skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** A zone of `n` LEDs in a row. @param {string} name @param {number} n */
const zone = (name, n) => ({ name, led_count: n, layout: { points: Array.from({ length: n }, (_, k) => [(k + 0.5) / n, 0.5]) } });

/** A lighting device of `GET /api/devices`. @param {string} id @param {string} name @param {string} kind */
const device = (id, name, kind) => ({
  id, name, linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
  info: { id, kind, name, driver: 'virtual', vendor: 'Candela', product: `virtual.${kind}`, location: 'memory', firmware: null, serial: null },
  calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
  capabilities: { output: { type: 'live', max_fps: 60 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
  status: { state: 'running', health: 'connected', error: null, fps_avg: 60 },
  zones: [zone('All', 24)],
});

/**
 * A screen of `GET /api/lcds`. `device`: the device the service paired it with.
 * @param {string} id @param {string} name @param {string} source @param {any} [device]
 */
const screen = (id, name, source, device = null) => ({
  id, name, source, enabled: true, device, device_off: false, experimental: false,
  info: { name, vendor: 'Candela', width: 480, height: 480 }, capabilities: {}, status: { state: 'running' },
  settings: { mode: 'clock' }, modes: ['clock'], default_mode: 'clock',
});

const AIO = device('virtual:aio', 'Galahad II', 'cooler');
const CORE = device('corsair_commander_core:1b1c:0c32:C0RE', 'iCUE H150i ELITE LCD', 'cooler');
const STRIP = device('virtual:strip', 'Desk strip', 'strip');
/** Built into the AIO: the same hardware's other driver (the ids end alike). */
const AIO_SCREEN = screen('virtual_lcd:aio', 'Virtual AIO screen', 'virtual');
/** Built into the COMMANDER CORE's cooler: no id in common, the service's pairing says so. */
const CAP = screen('corsair_lcd:1b1c:0c33:CAP1', 'iCUE ELITE LCD', 'hid', { id: CORE.id, name: CORE.name, enabled: true });
/** A screen of its own. */
const WINDOW = screen('window:1', 'Side panel', 'window');

/**
 * The pretend service with these devices and screens (`lcds`: an array, or a
 * function that answers it), the running scene and each device's own.
 * @param {any[]} devices @param {unknown} lcds @param {Record<string, unknown>} [more]
 */
function service(devices, lcds, more = {}) {
  /** @type {Record<string, unknown>} */
  const own = {};
  for (const d of devices) own[`/api/devices/${encodeURIComponent(d.id)}/scene`] = { linked: true, scene: null };
  return pretend({
    '/api/devices': devices,
    '/api/layout': { canvas: [100, 100], devices: devices.map((d, k) => ({ id: d.id, led_start: k * 24 })) },
    '/api/lcds': lcds,
    '/api/signals': { catalog: [], sensors: [], signals: {} },
    '/api/scene': { layers: [{ name: 'Aurora', enabled: true, effect: { type: 'rainbow_wave' } }], reactions: [], devices: {} },
    ...own,
    ...more,
  });
}

/** The order and text of the list's entries, by group. @param {import('playwright-core').Page} page */
const listed = (page) => page.evaluate(() => [...document.querySelectorAll('cd-device-list .dv-group-sec')].map((s) => ({
  group: [...s.classList].filter((c) => c !== 'dv-group-sec').join(' '),
  rows: [...s.querySelectorAll('.dv-row')].map((r) => r.querySelector('.kit-item-heading')?.textContent?.trim()),
})));

describe('screens in Devices', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('no Screens page: the on-screen display has its own, under System after Monitor; the old addresses lead on', async () => {
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api: pretend() });
    await page.goto(`${h.url}/#/screens`);
    await shows(page, 'devices');
    assert.equal(await page.evaluate(() => location.hash), '#/devices');
    const nav = page.getByRole('navigation', { name: 'Pages' });
    const labels = await nav.locator('a[data-part="nav-item"] .shell-nav-label').allInnerTexts();
    assert.ok(!labels.includes('Screens'), `no Screens in ${labels.join(', ')}`);
    assert.equal(labels.indexOf('On-screen display'), labels.indexOf('Monitor') + 1, 'the on-screen display comes right after Monitor');
    assert.deepEqual(await nav.getByRole('list', { name: 'System' }).locator('.shell-nav-label').allInnerTexts(), ['Performance', 'Monitor', 'On-screen display']);
    assert.equal(await nav.getByRole('link', { name: 'On-screen display' }).getAttribute('href'), '#/osd');
    assert.equal(await page.locator('cd-nav a[data-page="screens"]').count(), 0);
    // Nothing found yet: a dashboard window can still be added, from the first steps.
    assert.equal(await page.locator('[data-part="first-run"]').getByRole('button', { name: 'Add a dashboard window' }).count(), 1);

    for (const old of ['#/screens/osd', '#/performance/osd']) {
      await page.evaluate((to) => { location.hash = to; }, old);
      await shows(page, 'osd');
      assert.equal(await page.evaluate(() => location.hash), '#/osd', old);
      assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('cd-nav [aria-current="page"]')].map((a) => a.getAttribute('data-page'))), ['osd'], old);
      assert.equal((await page.locator('cd-page-header [data-part="page-title"]').innerText()).trim(), 'On-screen display');
      assert.equal(await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('link').count(), 0, 'not under Screens');
    }
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a screen built into a device is listed once, as that device; its own address opens the device’s Screen tab, named after it', async () => {
    const api = service([AIO, CORE, STRIP], [AIO_SCREEN, CAP, WINDOW]);
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(STRIP.id)}`);
    await shows(page, 'devices');
    await page.waitForSelector('cd-device-list .dv-row');
    const groups = await listed(page);
    const rows = groups.flatMap((g) => g.rows);
    assert.deepEqual(rows.filter((r) => r === 'Galahad II' || r === 'iCUE H150i ELITE LCD').length, 2, 'each cooler once');
    assert.ok(!rows.includes('Virtual AIO screen') && !rows.includes('iCUE ELITE LCD'), `the built-in screens aren't entries of their own: ${rows.join(', ')}`);
    assert.deepEqual(groups.find((g) => g.group === 'screens')?.rows, ['Side panel'], 'only the screen of its own is under Screens');
    assert.equal(rows.length, 4);
    assert.match(await page.locator('cd-device-list .dv-count').innerText(), /^4 devices/);

    // The screen's own address (as `#/screens/<id>` was): its device's Screen tab.
    await page.evaluate((id) => { location.hash = `#/screens/${encodeURIComponent(id)}`; }, AIO_SCREEN.id);
    await until(page, (want) => location.hash === want, `#/devices/${encodeURIComponent(AIO.id)}/screen`);
    const card = page.locator(`cd-device-detail .lcd-card[data-lcd="${AIO_SCREEN.id}"]`);
    await card.waitFor({ timeout: 8000 });
    assert.equal((await page.locator('cd-page-header [data-part="page-title"] .shell-title-text').innerText()).trim(), 'Galahad II');
    assert.equal(await page.locator('cd-device-detail [role="tab"][aria-selected="true"]').innerText(), 'Screen');
    assert.equal(await card.getByRole('switch', { name: 'Use Galahad II screen' }).count(), 1);
    assert.ok(!(await page.locator('cd-device-detail').innerText()).includes('Virtual AIO screen'), 'the screen goes by its device’s name');
    assert.equal(await page.locator('cd-device-list .dv-row a[aria-current="page"]').getAttribute('href'), `#/devices/${encodeURIComponent(AIO.id)}`);

    // Paired by the service only (no id in common): the same.
    await page.evaluate((id) => { location.hash = `#/devices/${encodeURIComponent(id)}`; }, CAP.id);
    await until(page, (want) => location.hash === want, `#/devices/${encodeURIComponent(CORE.id)}/screen`);
    await page.locator(`cd-device-detail .lcd-card[data-lcd="${CAP.id}"]`).waitFor({ timeout: 8000 });
    assert.equal((await page.locator('cd-page-header [data-part="page-title"] .shell-title-text').innerText()).trim(), 'iCUE H150i ELITE LCD');

    // A screen of its own stays at its address, under its own name.
    await page.evaluate((id) => { location.hash = `#/screens/${encodeURIComponent(id)}`; }, WINDOW.id);
    await until(page, (want) => location.hash === want, `#/devices/${encodeURIComponent(WINDOW.id)}/screen`);
    await page.locator(`cd-device-detail .lcd-card[data-lcd="${WINDOW.id}"]`).waitFor({ timeout: 8000 });
    assert.equal((await page.locator('cd-page-header [data-part="page-title"] .shell-title-text').innerText()).trim(), 'Side panel');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a right click on a screen’s card shows its menu: turn it off or on, copy its name; Turn off sends it', async () => {
    const api = service([STRIP], [WINDOW], { [`PATCH /api/lcds/${encodeURIComponent(WINDOW.id)}`]: { ...WINDOW, enabled: false } });
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(WINDOW.id)}/screen`);
    await shows(page, 'devices');
    const card = `cd-device-detail .lcd-card[data-lcd="${WINDOW.id}"]`;
    await page.waitForSelector(card, { timeout: 8000 });
    await page.click(`${card} .dev-status`, { button: 'right' });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    const menu = await page.evaluate(() => {
      const panel = document.querySelector('cd-context-menu [role="menu"]:popover-open');
      return [panel?.getAttribute('aria-label'), ...[...(panel?.querySelectorAll('.kit-menu-item') ?? [])].map((el) => el.textContent?.trim())];
    });
    assert.deepEqual(menu, ['Menu for Side panel', 'Turn off', 'Copy name']);
    await page.click('cd-context-menu .kit-menu-item:has-text("Turn off")');
    await until(page, () => [...document.querySelectorAll('cd-toast')].some((t) => t.textContent?.includes('Side panel turned off')));
    assert.deepEqual(calls.filter((c) => c.method === 'PATCH').map((c) => c.body), [{ enabled: false }]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the motherboard’s panel: which try, then stopped with why and Try again, which starts over; then nothing of it', async () => {
    const tries = (/** @type {any} */ more) => ({ count: 3, limit: 10, stopped: false, reason: 'no_answer', ...more });
    const panel = (/** @type {any} */ status) => ({
      ...screen('asus_rog_lcd:0b05:1c83:SER1', 'ROG Crosshair X870E Extreme LCD', 'hid'),
      status: { state: 'running', live_stopped: false, gave_up: false, error: null, tries: null, ...status },
    });
    let now = panel({ live_stopped: true, error: 'It doesn\'t answer (timed out)', tries: tries({}) });
    const url = `/api/lcds/${encodeURIComponent(now.id)}`;
    const api = service([STRIP], () => [now], {
      [url]: () => now,
      [`POST ${url}/reconnect`]: () => { now = panel({ live_stopped: true, error: 'It doesn\'t answer (timed out)', tries: tries({ count: 1 }) }); return { notes: [], lcd: now }; },
    });
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(now.id)}/screen`);
    await shows(page, 'devices');
    const card = page.locator(`cd-device-detail .lcd-card[data-lcd="${now.id}"]`);
    await card.waitFor({ timeout: 8000 });
    const status = card.locator('.dev-status');
    const why = card.locator('.dev-error');
    const row = page.locator('cd-device-list .dv-group-sec.attention .dv-row');
    // Trying: which try, in amber, and nothing asked of the user in the list.
    await status.getByText('Try 3 of 10').waitFor();
    assert.match(await why.innerText(), /^It doesn’t answer\s+Try again$/);
    assert.equal(await status.locator('.badge.warn').count(), 1);
    assert.equal(await row.count(), 0);

    // The tenth failed: stopped, in amber, and where Armoury Crate can be closed.
    now = panel({ state: 'error', gave_up: true, error: 'Armoury Crate is running (timed out)', tries: tries({ count: 10, stopped: true, reason: 'armoury_crate' }) });
    await status.getByText('Stopped', { exact: true }).waitFor();
    assert.equal(await status.locator('.badge.warn').count(), 1);
    assert.match(await why.innerText(), /^Armoury Crate is running/);
    assert.equal(await why.getByRole('link', { name: 'Other lighting programs' }).getAttribute('href'), '#/settings/pc/programs');
    await row.waitFor();

    // Try again: the count starts over.
    await why.getByRole('button', { name: 'Try again' }).click();
    await status.getByText('Try 1 of 10').waitFor();
    assert.equal(calls.filter((c) => c.method === 'POST' && c.path === `${url}/reconnect`).length, 1);
    await row.waitFor({ state: 'detached' });

    // It runs.
    now = panel({});
    await why.waitFor({ state: 'hidden' });
    assert.equal(await status.getByText(/Try|Stopped/).count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a flash slot whose write stopped half-way: the built-in wallpaper in its place, and a note to store or erase it', async () => {
    const panel = (/** @type {number[]} */ unsure) => ({
      ...screen('asus_rog_lcd:0b05:1c83:SER2', 'ROG Crosshair X870E Extreme LCD', 'hid'),
      capabilities: { flash_images: { slots: 4, width: 320, height: 240 } },
      settings: { mode: 'flash_image', flash_slot: 1 }, modes: ['wallpaper', 'flash_image'], mode_now: 'flash_image',
      status: { state: 'running', error: null, unsure_slots: unsure },
    });
    let now = panel([1]);
    const url = `/api/lcds/${encodeURIComponent(now.id)}`;
    const api = service([STRIP], () => [now], { [url]: () => now });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(now.id)}/screen`);
    await shows(page, 'devices');
    const card = page.locator(`cd-device-detail .lcd-card[data-lcd="${now.id}"]`);
    await card.waitFor({ timeout: 8000 });
    // The flash memory is a part of its own beside the screen's card.
    const notes = page.locator('[data-role="unsure-slots"]');
    await notes.getByText(/^Slot 2: the last write stopped half-way/).waitFor();
    await card.getByText('Built-in wallpaper 1', { exact: true }).waitFor();
    assert.equal(await card.getByText('Your wallpaper, slot 2').count(), 0);
    // Stored again: the slot, and no note.
    now = panel([]);
    await notes.getByText(/^Slot 2/).waitFor({ state: 'detached' });
    await card.getByText('Your wallpaper, slot 2').waitFor();
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Add a device: a dashboard window, and the screens Candela drives with what keeps them closed and a rescan', async () => {
    /** @type {any[]} */
    const lcds = [];
    const api = service([AIO], () => lcds, {
      '/api/supported': [
        { type: 'lighting', driver: 'virtual', vendor: 'Candela', name: 'Virtual strip', vid: '0000', pid: '0001', experimental: false },
        { type: 'lcd', vendor: 'Lian Li', name: 'Galahad II LCD', vid: '0416', pid: '7395', experimental: true, usb_bulk: false, serial: false },
        { type: 'lcd', vendor: 'ASUS', name: 'ROG Crosshair X870E Extreme LCD', vid: '0b05', pid: '1b2c', experimental: false, usb_bulk: true, serial: false },
      ],
      '/api/settings': { effective: { hid: true, experimental_drivers: false } },
      'GET /api/lcd/windows': { windows: [], limits: { max_windows: 8, min_side: 64, max_side: 7680, max_pixels: 2560 * 1600, max_name: 60 } },
      'POST /api/lcd/windows': (/** @type {{ body: any }} */ { body }) => {
        const w = { ...screen('window:1', body.name, 'window'), info: { name: body.name, vendor: 'Candela', width: body.width, height: body.height } };
        lcds.push(w);
        return w;
      },
      'POST /api/devices/rescan': { notes: ['Galahad II LCD: its driver is experimental; turn on experimental drivers to open it.'], devices: 1, lcds: 0 },
    });
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(AIO.id)}`);
    await shows(page, 'devices');
    const add = page.locator('cd-device-list cd-menu').filter({ has: page.locator('[data-role="add"]') });
    const menuItem = async (/** @type {RegExp} */ name) => {
      await add.locator('[data-role="add"]').click();
      await page.getByRole('menuitem', { name }).click();
    };

    // A dashboard window: added, then open, a screen of its own under Screens.
    await menuItem(/^A dashboard window/);
    const dlg = page.getByRole('dialog', { name: 'Add a dashboard window' });
    await dlg.waitFor();
    await dlg.getByRole('button', { name: 'Add window' }).click();
    await until(page, (want) => location.hash === want, `#/devices/${encodeURIComponent('window:1')}/screen`);
    assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/api/lcd/windows'), 'the window is added');
    await page.locator('cd-device-detail .lcd-card[data-lcd="window:1"]').waitFor({ timeout: 8000 });
    await until(page, () => [...document.querySelectorAll('cd-device-list .dv-group-sec.screens .kit-item-heading')].map((e) => e.textContent).join() === 'Dashboard window');

    // A screen: the ones Candela drives, what keeps them closed here, and Rescan.
    await menuItem(/^A screen/);
    const sup = page.getByRole('dialog', { name: 'Supported screens' });
    await sup.waitFor();
    const table = sup.getByRole('table', { name: 'Supported screens (2)' });
    await table.waitFor();
    assert.deepEqual(await table.locator('tbody tr td:first-child').allInnerTexts(), ['ROG Crosshair X870E Extreme LCD', 'Galahad II LCD']);
    assert.match(await table.locator('tbody tr', { hasText: 'Galahad II LCD' }).innerText(), /Experimental/);
    await sup.getByRole('link', { name: 'Change it in Modules' }).waitFor();
    assert.equal(await sup.getByRole('link', { name: 'Change it in Modules' }).getAttribute('href'), '#/modules/experimental');
    await sup.getByRole('button', { name: 'Rescan' }).click();
    await sup.getByText('Rescan found 0 screens.').waitFor();
    assert.match(await sup.innerText(), /its driver is experimental/);
    assert.equal(calls.filter((c) => c.method === 'POST' && c.path === '/api/devices/rescan').length, 1);
    await sup.locator('button.btn', { hasText: 'Close' }).click();
    await sup.waitFor({ state: 'hidden' });

    // The list's Rescan looks for screens too, and says what it found.
    const lcdsAsked = calls.filter((c) => c.path === '/api/lcds').length;
    await page.locator('cd-device-list [data-role="rescan"]').click();
    await page.locator('cd-toast', { hasText: 'Rescan found 1 device and 0 screens.' }).waitFor();
    assert.match(await page.locator('cd-toast', { hasText: 'Rescan found' }).innerText(), /its driver is experimental/);
    await until(page, () => true);
    assert.ok(calls.filter((c) => c.path === '/api/lcds').length > lcdsAsked, 'the screens are read again');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the preview is fetched at the screen’s rate, not at all while the window is hidden, and once when it shows again', async () => {
    const live = { ...WINDOW, capabilities: { live: true }, settings: { mode: 'clock', fps: 10 }, status: { state: 'running', preview: true, fps: 10 } };
    const PNG = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='), (c) => c.charCodeAt(0));
    const api = service([STRIP], [live], {
      '/api/lcds/window%3A1': live, '/api/lcds/window%3A1/preview': () => raw('image/png', PNG),
    });
    const { page, problems, calls, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.addInitScript(() => {
      const w = /** @type {any} */ (window);
      let hidden = false;
      Object.defineProperty(document, 'hidden', { get: () => hidden });
      w.hide = (/** @type {boolean} */ v) => { hidden = v; document.dispatchEvent(new Event('visibilitychange')); };
      w.timers = 0;
      const own = window.setTimeout;
      // (The kit's and the page's timers alike: nothing may wake a hidden window ten times a second.)
      w.setTimeout = (/** @type {any[]} */ ...a) => { w.timers++; return Reflect.apply(own, window, a); };
    });
    const asked = () => calls.filter((c) => c.path === '/api/lcds/window%3A1/preview').length;
    await page.goto(`${h.url}/#/devices/window%3A1/screen`);
    await shows(page, 'devices');
    await page.locator('.lcd-card[data-lcd="window:1"]').waitFor({ timeout: 8000 });
    for (let i = 0; i < 100 && asked() < 3; i++) await page.waitForTimeout(50);
    assert.ok(asked() >= 3, 'live while it is on show');
    // Hidden: neither fetched nor waited for.
    await page.evaluate(() => /** @type {any} */ (window).hide(true));
    await page.waitForTimeout(300);
    const [was, timers] = [asked(), await page.evaluate(() => /** @type {any} */ (window).timers)];
    await page.waitForTimeout(1500);
    assert.equal(asked(), was, 'not fetched while hidden');
    assert.ok(await page.evaluate(() => /** @type {any} */ (window).timers) - timers <= 3, 'no timer of the preview runs while hidden');
    // Shown, hidden and shown at once: one preview again, not two side by side.
    await page.evaluate(() => { const w = /** @type {any} */ (window); w.hide(false); w.hide(true); w.hide(false); w.hide(true); w.hide(false); });
    const from = asked();
    await page.waitForTimeout(1500);
    const n = asked() - from;
    assert.ok(n >= 5 && n <= 17, `about ten a second again: ${n} in 1.5 s`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a manufacturer’s picture of its product shows what its screen shows, while the device is on', async () => {
    const PNG = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='), (c) => c.charCodeAt(0));
    const PHOTO = '/api/makers/example/files/hub.png?v=1';
    const id = 'maker_example:1209:0001:EX1';
    const hub = { ...device(id, 'Hub Pro', 'controller'), page: { picture: PHOTO, sections: [{ title: 'Loop', items: [{ show: 'text', text: 'Fill it' }] }] } };
    const own = screen(`${id}:front`, 'Hub Pro Screen', 'maker', { id, name: 'Hub Pro', enabled: true });
    const drawing = {
      exact: true, gen: 1, size_mm: [160, 90], picture: PHOTO, paths: [], zones: [{ name: 'All', rect_mm: [8, 8, 144, 2] }],
      leds: Array.from({ length: 24 }, (_, k) => ({ x: 8 + k * 6, y: 9, w: 3, h: 3, shape: 'dot', zone: 0, copies: [] })), screen: { lcd: own.id, rect_mm: [16, 20, 128, 50] },
    };
    const at = `/api/devices/${encodeURIComponent(id)}`;
    const devices = [hub, STRIP];
    const api = service(devices, [own], {
      [`${at}/drawing`]: drawing, [`${at}/page`]: { readings: {} }, '/api/makers/example/files/hub.png': () => raw('image/png', PNG), [`/api/lcds/${encodeURIComponent(own.id)}/preview`]: () => raw('image/png', PNG),
    });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(id)}`);
    const shown = page.locator('cd-device-overview .kit-art-picture');
    await shown.waitFor({ timeout: 8000 });
    assert.match(await shown.getAttribute('href') ?? '', /^blob:/);
    const box = await shown.evaluate((el) => ['x', 'y', 'width', 'height'].map((k) => Number(el.getAttribute(k))));
    assert.deepEqual(box, [16, 20, 128, 50]);
    // Another device's page takes it away, with its picture freed.
    await page.evaluate((to) => { location.hash = to; }, `#/devices/${encodeURIComponent(STRIP.id)}`);
    await until(page, () => !document.querySelector('cd-device-overview .kit-art-picture'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
