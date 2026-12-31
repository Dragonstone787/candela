// A dashboard in the colours of the lighting: the Colours row under Layout on a
// screen's tab (Layout or Lighting; with Lighting, whose lights and whether they are
// the background), the colours it shows now beside it, and the designer drawing the
// layout in them with a word in its Theme tab. A device the PC doesn't have shows as
// such. The demo's screens take their colours from the demo's own lights.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { startDemo } from './demo-site.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const LAYOUT = {
  name: 'Mine', background: { type: 'solid', color: '#0b0f17' },
  elements: [{ type: 'bar', rect: [0.1, 0.45, 0.8, 0.1], value: 'gpu.load', colors: [{ pos: 0, color: 'good' }] }],
};
/** The colours the service says the screen shows, with the lights behind when asked. */
const LIT = { from: 'virtual:strip', accent: '#ff3030', secondary: '#c01010', amount: 1 };

/** A lighting device of `GET /api/devices`. @param {string} id @param {string} name */
const device = (id, name) => ({
  id, name, linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
  info: { id, kind: 'strip', name, driver: 'virtual', vendor: 'Candela', product: 'virtual.strip', location: 'memory', firmware: null, serial: null },
  calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
  capabilities: { output: { type: 'live', max_fps: 60 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
  status: { state: 'running', health: 'connected', error: null, fps_avg: 60 },
  zones: [{ name: 'All', led_count: 8, layout: { points: Array.from({ length: 8 }, (_, k) => [(k + 0.5) / 8, 0.5]) } }],
});

/** A dashboard window whose settings follow what the website sends; its status the colours once it takes them. */
function service() {
  const lcd = {
    id: 'window:1', name: 'Side panel', source: 'window', enabled: true, device: null, device_off: false, experimental: false,
    info: { name: 'Side panel', vendor: 'Candela', width: 480, height: 480 }, capabilities: { live: { max_fps: 30, default_fps: 10 } },
    status: { state: 'running', lighting: null },
    settings: { mode: 'dashboard', layout: structuredClone(LAYOUT), lighting: null }, modes: ['dashboard'], default_mode: 'dashboard', suits: 'square',
  };
  const api = pretend({
    '/api/lcds': () => [lcd],
    '/api/devices': [device('virtual:strip', 'Desk strip'), device('virtual:lamp', 'Lamp')],
    '/api/lcd/presets': { presets: [] },
    '/api/lcd/themes': { themes: [], yours: [] },
    '/api/signals': { catalog: [], sensors: [], signals: { 'gpu.load': 100 } },
    'PATCH /api/lcds/window%3A1': (/** @type {{ body: any }} */ { body }) => {
      Object.assign(lcd.settings, structuredClone(body));
      lcd.status.lighting = lcd.settings.lighting ? { ...LIT, ...(lcd.settings.lighting.background ? { backdrop: { cols: 2, rows: 2, colors: ['#200000', '#000020', '#200000', '#000020'] } } : {}) } : null;
      return structuredClone(lcd);
    },
  });
  return { api, lcd };
}

/** The lighting settings sent, in order. @param {{ method: string, body: any }[]} calls */
const sent = (calls) => calls.filter((c) => c.method === 'PATCH' && c.body && 'lighting' in c.body).map((c) => c.body.lighting);

describe('a dashboard in the lighting’s colours', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('Colours: Layout or Lighting, whose lights and the background; the colours now; the designer draws in them', async () => {
    const { api, lcd } = service();
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent('window:1')}/screen`);
    await shows(page, 'devices');
    const colours = page.locator('[data-role="colours"]');
    await colours.waitFor({ timeout: 8000 });
    assert.equal(await colours.getByRole('radio', { name: 'Layout' }).isChecked(), true, 'the layout’s own colours as before');
    assert.equal(await page.locator('[data-role="lighting-from"]').count(), 0, 'nothing more to choose');

    // Lighting: sent, and the row offers whose lights. A window has no device of its own: all of them.
    await colours.getByRole('radio', { name: 'Lighting' }).check();
    await until(page, () => document.querySelector('[data-role="lighting-from"]'));
    assert.deepEqual(sent(calls)[0], { from: 'own', background: false });
    const from = page.locator('[data-role="lighting-from"]');
    await until(page, () => document.querySelectorAll('[data-role="lighting-from"] option').length >= 3);
    assert.equal(await from.inputValue(), 'all');
    assert.deepEqual(await from.locator('option').allInnerTexts(), ['All devices', 'Desk strip', 'Lamp']);

    // The colours now, beside the choice, once the status has them.
    await until(page, () => !document.querySelector('[data-role="lit-now"]')?.hidden, undefined, 8000);
    const dots = await page.locator('[data-role="lit-now"] i').evaluateAll((is) => is.map((i) => getComputedStyle(i).backgroundColor));
    assert.deepEqual(dots, ['rgb(255, 48, 48)', 'rgb(192, 16, 16)']);

    // Another device's lights, then the lights behind.
    await from.selectOption('virtual:strip');
    await until(page, () => document.querySelector('[data-role="lighting-from"]'));
    for (let i = 0; i < 80 && sent(calls).length < 2; i++) await page.waitForTimeout(50);
    assert.deepEqual(sent(calls)[1], { from: 'virtual:strip', background: false });
    await page.locator('[data-role="lighting-background"]').check();
    for (let i = 0; i < 80 && sent(calls).length < 3; i++) await page.waitForTimeout(50);
    assert.deepEqual(sent(calls)[2], { from: 'virtual:strip', background: true });

    // The designer: the bar in the lighting's accent (its "good" follows it), the lights behind it blurred.
    await until(page, () => [...document.querySelectorAll('.lcd-designer svg.dz-art rect')].some((r) => r.getAttribute('fill') === '#ff3030'), undefined, 8000);
    await until(page, () => document.querySelector('.lcd-designer svg.dz-art g[filter] rect[fill="#200000"]'), undefined, 8000);
    await page.locator('.lcd-designer').getByRole('radio', { name: 'Theme' }).check();
    await page.locator('.lcd-designer').getByText('takes its accent and secondary colour from the lighting').waitFor();

    // A device this PC doesn't have: said so, and the select keeps it.
    lcd.settings.lighting = { from: 'hid:elsewhere', background: false };
    await page.reload();
    await shows(page, 'devices');
    await page.locator('[data-role="lighting-from"]').waitFor({ timeout: 8000 });
    await until(page, () => document.querySelector('[data-role="lighting-from"]')?.closest('.stack')?.textContent?.includes('isn’t on this PC'));
    assert.equal(await page.locator('[data-role="lighting-from"]').inputValue(), 'hid:elsewhere');

    // Layout again: nothing of it is sent but null.
    await page.locator('[data-role="colours"]').getByRole('radio', { name: 'Layout' }).check();
    for (let i = 0; i < 80 && sent(calls).at(-1) !== null; i++) await page.waitForTimeout(50);
    assert.equal(sent(calls).at(-1), null);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

describe('the demo’s screens in its lights', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof startDemo>>} */
  let d;
  before(async () => { d = await startDemo(); });
  after(async () => { await d?.close(); });

  test('the AIO’s screen takes its colours from the AIO’s lights, and the lights as its background', async () => {
    const { page, problems, context } = await d.page({ width: 1440, height: 1000 });
    await page.goto(`${d.url}#/devices/${encodeURIComponent('virtual:aio')}/screen`);
    const colours = page.locator('[data-role="colours"]');
    await colours.waitFor({ timeout: 15000 });
    const get = (/** @type {string} */ p) => page.evaluate((path) => fetch(path).then((r) => r.ok ? r.text() : `${r.status}`), p);
    // Its rings in the layout's own "good" colour, until the lights colour them.
    assert.ok((await get('/api/lcds/virtual_lcd%3Aaio/preview')).includes('#2ee6a6'));
    await colours.getByRole('radio', { name: 'Lighting' }).check();
    await page.locator('[data-role="lighting-from"]').waitFor();
    assert.equal(await page.locator('[data-role="lighting-from"]').inputValue(), 'own');
    assert.match(await page.locator('[data-role="lighting-from"] option:checked').innerText(), /This device/);
    const screen = JSON.parse(await get('/api/lcds/virtual_lcd%3Aaio'));
    assert.equal(screen.status.lighting.from, 'virtual:aio');
    assert.match(screen.status.lighting.accent, /^#[0-9a-f]{6}$/);
    assert.ok(screen.status.lighting.amount > 0);
    const picture = await get('/api/lcds/virtual_lcd%3Aaio/preview');
    assert.ok(!picture.includes('#2ee6a6'), 'drawn in the lights’ colours');
    await page.locator('[data-role="lighting-background"]').check();
    for (let i = 0; i < 40 && !(await get('/api/lcds/virtual_lcd%3Aaio/preview')).includes('feGaussianBlur'); i++) await page.waitForTimeout(100);
    assert.ok((await get('/api/lcds/virtual_lcd%3Aaio/preview')).includes('feGaussianBlur'), 'the lights behind');
    assert.deepEqual(problems, []);
    await context.close();
  });
});
