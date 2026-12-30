// The Devices page's two "Found …" notes in the whole website (pages/devices/notices.js):
// hardware whose module is off and hardware whose drivers are still experimental.
// "Dismiss" puts away the devices a note names, in this browser: gone after a
// reload, a device found later brings the note back with that one alone, and the
// Modules page still lists the one put away with its way to turn it on.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, smallTargets, start, unnamedControls, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const LCD = { module: 'corsair_lcd', module_name: 'Corsair LCD', vendor: 'Corsair', name: 'iCUE H150i LCD' };
const FAN = { module: 'lianli_wireless', module_name: 'Lian Li Wireless', vendor: 'Lian Li', name: 'SL-INF Wireless' };
const STRIP = { module: 'corsair_lcd', module_name: 'Corsair LCD', vendor: 'Corsair', name: 'iCUE LINK LCD' };

/** What `GET /api/modules` says: the modules, and what was found on this PC, each in its state. @param {any[]} found */
const modules = (found) => ({
  search: true, decided: true, experimental_drivers: false,
  modules: [
    { id: 'corsair_lcd', name: 'Corsair LCD', vendor: 'Corsair', kind: 'screen', category: 'Screens', installed: false, built_in: true, about: 'Corsair LCD.', adds: [], connected: [], found: 1,
      devices: [{ name: 'iCUE H150i LCD', vendor: 'Corsair', vid: '1b1c', pid: '0c39', tested: true, found: true }] },
    { id: 'lianli_aio', name: 'Lian Li AIO', vendor: 'Lian Li', kind: 'lighting', category: 'Coolers', installed: true, built_in: true, about: 'Lian Li AIO.', adds: [], connected: [], found: 1,
      devices: [{ name: 'Galahad II', vendor: 'Lian Li', vid: '0416', pid: '7391', tested: false, found: true }] },
  ],
  found,
});

/** A keyboard Candela drives, so that the page shows its list and not its first steps. */
const DEVICE = {
  id: 'virtual:keyboard', name: 'Keyboard', linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
  info: { id: 'virtual:keyboard', kind: 'keyboard', name: 'Keyboard', driver: 'virtual', vendor: 'Candela', product: 'virtual.keyboard', location: 'memory', firmware: null, serial: null },
  calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
  capabilities: { output: { type: 'live', max_fps: 60 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
  status: { state: 'running', health: 'connected', error: null, fps_avg: 60 },
  zones: [{ name: 'Keys', led_count: 8, layout: { points: Array.from({ length: 8 }, (_, k) => [(k + 0.5) / 8, 0.5]) } }],
};

/**
 * The service: what the status says was found can change (`state.missing`,
 * `state.experimental`), and a reload of the page reads it again.
 */
function service() {
  const state = { missing: [LCD], experimental: ['Galahad II'] };
  const api = pretend({
    '/api/status': () => ({ this_pc: true, version: '0.2.0', platform: 'windows', modules_missing: state.missing, experimental_found: state.experimental }),
    '/api/settings': { experimental_drivers: false },
    '/api/devices': [DEVICE],
    '/api/layout': { canvas: [100, 100], devices: [{ id: DEVICE.id, led_start: 0 }] },
    'GET /api/modules': () => modules([
      ...state.missing.map((f) => ({ ...f, state: 'not_installed', vid: '1b1c', pid: '0c39', tested: true, count: 1 })),
      { name: 'Galahad II', vendor: 'Lian Li', module: 'lianli_aio', module_name: 'Lian Li AIO', state: 'experimental', vid: '0416', pid: '7391', tested: false, count: 1 },
    ]),
  });
  return { api, state };
}

/** The note that starts with `start`, or none. @param {import('playwright-core').Page} page @param {RegExp} start */
const noteOf = (page, start) => page.locator('cd-devices-page .dv-notes .note').filter({ hasText: start });
const OFF = /^Found \d+ devices? whose module is off/;
const EXP = /^Found \d+ devices? whose drivers are still experimental/;

/** The text of a note, in one line. @param {import('playwright-core').Locator} note */
const said = async (note) => (await note.innerText()).replace(/\s+/g, ' ').trim();

describe('Devices: the "Found …" notes', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** @param {{ width?: number, scheme?: 'light' | 'dark', touch?: boolean }} [o] */
  async function site({ width = 1440, scheme = 'light', touch = false } = {}) {
    const svc = service();
    const p = await h.page({ width, height: 900, scheme, touch, api: svc.api });
    await liveService(p.page);
    await p.page.goto(`${h.url}/#/devices`);
    await shows(p.page, 'devices');
    await noteOf(p.page, EXP).waitFor({ timeout: 8000 });
    return { ...p, ...svc };
  }

  test('each note has Dismiss, last; it puts away the devices it names, and a reload keeps that', async () => {
    const { page, problems, context } = await site();
    const off = noteOf(page, OFF);
    assert.match(await said(off), /^Found 1 device whose module is off: Corsair iCUE H150i LCD \(Corsair LCD\)\. Turn on Corsair LCD Modules Dismiss$/);
    assert.match(await said(noteOf(page, EXP)), /^Found 1 device whose drivers are still experimental: Galahad II\..* Turn on experimental drivers Dismiss$/);
    // The buttons in the order they stand, Dismiss last.
    assert.deepEqual(await off.locator('.btn').allInnerTexts(), ['Turn on Corsair LCD', 'Modules', 'Dismiss']);
    assert.deepEqual(await unnamedControls(page), []);

    await off.getByRole('button', { name: 'Dismiss' }).click();
    await until(page, () => ![...document.querySelectorAll('cd-devices-page .dv-notes .note')].some((n) => /whose module is off/.test(n.textContent ?? '')));
    // The other note stays until it is put away itself.
    assert.equal(await noteOf(page, EXP).count(), 1);
    await noteOf(page, EXP).getByRole('button', { name: 'Dismiss' }).click();
    await until(page, () => ![...document.querySelectorAll('cd-devices-page .dv-notes .note')].some((n) => /^Found/.test(n.textContent?.trim() ?? '')));
    assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('candela.devices.foundHidden') ?? 'null')),
      ['off:corsair_lcd|Corsair|iCUE H150i LCD', 'exp:Galahad II']);

    await page.reload();
    await shows(page, 'devices');
    await page.locator('cd-devices-page .dv-row').first().waitFor();
    await page.evaluate(() => new Promise((ok) => setTimeout(ok, 300)));
    assert.equal(await noteOf(page, OFF).count(), 0, 'gone after a reload');
    assert.equal(await noteOf(page, EXP).count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device found later brings the note back with that one alone, and its own Turn on', async () => {
    const { page, problems, context, state } = await site();
    await noteOf(page, OFF).getByRole('button', { name: 'Dismiss' }).click();
    await noteOf(page, EXP).getByRole('button', { name: 'Dismiss' }).click();
    await until(page, () => ![...document.querySelectorAll('cd-devices-page .dv-notes .note')].some((n) => /^Found/.test(n.textContent?.trim() ?? '')));
    state.missing = [LCD, STRIP, FAN];
    state.experimental = ['Galahad II', 'Q6 HE 8K'];
    await page.reload();
    await shows(page, 'devices');
    await noteOf(page, OFF).waitFor({ timeout: 8000 });
    await noteOf(page, EXP).waitFor({ timeout: 8000 });
    // The LCD put away is not named; the other Corsair LCD is, so its module has a Turn on.
    assert.equal(await said(noteOf(page, OFF)),
      'Found 2 devices whose module is off: Corsair iCUE LINK LCD (Corsair LCD); Lian Li SL-INF Wireless (Lian Li Wireless). Turn on Corsair LCD Turn on Lian Li Wireless Modules Dismiss');
    assert.match(await said(noteOf(page, EXP)), /^Found 1 device whose drivers are still experimental: Q6 HE 8K\./);
    // Put away again, then only the Lian Li one is found anew: one Turn on, for its module.
    await noteOf(page, OFF).getByRole('button', { name: 'Dismiss' }).click();
    await until(page, () => ![...document.querySelectorAll('cd-devices-page .dv-notes .note')].some((n) => /whose module is off/.test(n.textContent ?? '')));
    state.missing = [LCD, STRIP, { ...FAN, name: 'TL Wireless' }];
    await page.reload();
    await shows(page, 'devices');
    await noteOf(page, OFF).waitFor({ timeout: 8000 });
    assert.deepEqual(await noteOf(page, OFF).locator('.btn').allInnerTexts(), ['Turn on Lian Li Wireless', 'Modules', 'Dismiss']);
    assert.match(await said(noteOf(page, OFF)), /^Found 1 device whose module is off: Lian Li TL Wireless \(Lian Li Wireless\)\./);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the Modules page still lists what was put away, off, with Turn on, and the experimental switch', async () => {
    const { page, problems, context } = await site();
    await noteOf(page, OFF).getByRole('button', { name: 'Dismiss' }).click();
    await noteOf(page, EXP).getByRole('button', { name: 'Dismiss' }).click();
    await page.goto(`${h.url}/#/modules`);
    await shows(page, 'modules');
    await page.locator('[data-part="this-pc"] .mb-here').first().waitFor({ timeout: 8000 });
    const cells = await page.locator('[data-part="this-pc"] .mb-here').evaluateAll((l) => l.map((c) => [
      c.querySelector('.mb-name')?.textContent?.trim(), c.querySelector('.mb-state')?.textContent?.trim(), c.querySelector('.mb-act')?.textContent?.trim(),
    ].join(' | ')));
    assert.ok(cells.includes('iCUE H150i LCD | Off | Turn on'), cells.join('\n'));
    assert.ok(cells.includes('Galahad II | Not tested | Set up'), cells.join('\n'));
    assert.equal(await page.getByRole('switch', { name: 'Experimental drivers' }).count(), 1);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('on a phone the notes and their buttons fit, each large enough for a finger', async () => {
    const { page, problems, context } = await site({ width: 390, scheme: 'dark', touch: true });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
    const { count, small } = await smallTargets(page, { within: 'cd-devices-page .dv-notes' });
    assert.ok(count >= 5, `the notes' buttons: ${count}`);
    assert.deepEqual(small, []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
