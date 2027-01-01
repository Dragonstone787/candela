// The Devices page (pages/devices.js and pages/devices/*.js) in the whole
// website: the list beside the device from 900 px and one after the other
// below, at 390, 1280, 1920 and 3840 px with no page wider than the window and
// no empty column; a device that is turned off; an address of a device that
// isn't there; the device's tabs (WAI-ARIA tabs that are links, over the
// device and not in the page header: what it does, then how it is set up; the
// arrow keys; an address for each, and the tab open last on each device when
// its address names none; one line that scrolls on a phone and sticks under
// its top bar); the grid of tiles; and a device's layer stack around the
// linked lighting (add above and below, reorder, hide, remove), kept by the
// service across a reload; a device that only takes still colours, which has
// nothing that blinks it; and a COMMANDER CORE's cooler: the ring check and the
// pick of its LCD cap.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, unnamedControls, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** A zone of `n` LEDs in a row. @param {string} name @param {number} n */
const zone = (name, n) => ({ name, led_count: n, layout: { points: Array.from({ length: n }, (_, k) => [(k + 0.5) / n, 0.5]) } });

/** A lighting device of `GET /api/devices`. @param {string} id @param {string} name @param {string} kind @param {any} [more] */
const device = (id, name, kind, more = {}) => ({
  id, name, linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
  info: { id, kind, name, driver: 'virtual', vendor: 'Candela', product: `virtual.${kind}`, location: 'memory', firmware: null, serial: null },
  calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
  capabilities: { output: { type: 'live', max_fps: 60 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
  status: { state: 'running', health: 'connected', error: null, fps_avg: 60 },
  zones: [zone('All', 24)], ...more,
});

const KEYBOARD = 'virtual:keyboard';
const DEVICES = [
  device(KEYBOARD, 'Q6 HE 8K', 'keyboard', { zones: [zone('Keys', 108)] }),
  device('virtual:hub', 'Fan hub', 'fan', { zones: [zone('Fan 1', 24), zone('Fan 2', 24)] }),
  device('virtual:strip', 'Desk strip', 'strip', { enabled: false, in_engine: false }),
];
/** More kinds: a cooler with a pump and fans, and a power supply with no lights. */
const KINDS = [
  ...DEVICES,
  device('virtual:aio', 'Galahad II', 'cooler', {
    zones: [zone('Fans', 24), zone('Pump head', 12)],
    fan_channels: [{ id: 'pump', kind: 'pump', name: 'Pump' }, { id: 'fans', kind: 'fan', name: 'Fans' }],
  }),
  device('virtual:psu', 'Power supply', 'power_supply', { zones: [] }),
];

/** The effects the gallery offers (`GET /api/effects`). */
const EFFECTS = {
  effects: [
    { kind: 'solid', name: 'Solid colour', description: 'One colour everywhere.', example: { type: 'solid', color: '#ff7800' }, params: [{ key: 'color', kind: 'color', label: 'Colour', help: '' }] },
    { kind: 'rainbow_wave', name: 'Rainbow wave', description: 'Colours that move.', example: { type: 'rainbow_wave' }, params: [] },
  ],
  blend_modes: ['normal', 'add', 'multiply', 'screen', 'lighten', 'darken'],
  palettes: [], reactions: [],
};

/**
 * The service's answers, with the devices' own scenes kept as the service
 * keeps them (`GET`, `PUT` and `DELETE /api/devices/{id}/scene`); `puts` lists
 * the scenes sent.
 * @param {any[]} [devices]
 */
function service(devices = DEVICES) {
  /** @type {Record<string, any>} */
  const scenes = {};
  /** @type {any[]} */
  const puts = [];
  /** @type {Record<string, unknown>} */
  const more = {
    '/api/devices': () => devices.map((d) => ({ ...d, linked: !scenes[d.id] })),
    '/api/layout': { canvas: [100, 100], devices: devices.map((d, k) => ({ id: d.id, led_start: k * 200 })) },
    '/api/effects': EFFECTS,
    '/api/signals': { catalog: [], sensors: [], signals: { 'cpu.temp': 55 } },
    '/api/scene': { layers: [{ name: 'Aurora', enabled: true, effect: { type: 'rainbow_wave' } }], reactions: [], devices: {} },
  };
  for (const d of devices) {
    more[`PATCH /api/devices/${encodeURIComponent(d.id)}`] = (/** @type {{ body: any }} */ { body }) => ({ ...d, ...body });
    more[`/api/devices/${encodeURIComponent(d.id)}/scene`] = (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PUT') { scenes[d.id] = body; puts.push(body); }
      if (method === 'DELETE') delete scenes[d.id];
      if (method === 'PATCH') lights(scenes, d.id, body.off);
      return { linked: !scenes[d.id], scene: scenes[d.id] || null };
    };
  }
  return { api: pretend(more), puts, scenes };
}

/**
 * Lights off or back on, as the service does (`PATCH .../scene`): a mark, the effects
 * kept; on with nothing of its own left, linked again.
 * @param {Record<string, any>} scenes @param {string} id @param {boolean} off
 */
function lights(scenes, id, off) {
  if (off) { scenes[id] = { ...(scenes[id] || { layers: [], over_linked: true }), off: true }; return; }
  if (!scenes[id]) return;
  const on = { ...scenes[id] };
  delete on.off;
  if (on.layers?.length || on.below?.length) scenes[id] = on;
  else delete scenes[id];
}

/** The device's tabs. */
const TABS = 'cd-devices-page cd-device-detail [data-part="tabs"] [role="tab"]';

/**
 * The open device's tabs: name, address, chosen, in the Tab order, starting a group.
 * @param {import('playwright-core').Page} page
 */
const tabsOn = (page) => page.locator(TABS).evaluateAll((all) => all.map((a) => ({
  name: a.textContent?.replace(/\s+/g, ' ').trim(), href: a.getAttribute('href'), selected: a.getAttribute('aria-selected') === 'true',
  tabindex: a.getAttribute('tabindex'), sep: a.hasAttribute('data-sep'),
})));

/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what, timeout = 6000) {
  const t0 = Date.now();
  while (!fn() && Date.now() - t0 < timeout) await new Promise((ok) => setTimeout(ok, 50));
  assert.ok(fn(), what);
}

/**
 * Opens an address of the Devices page and waits until the page is on show
 * (and, with `ready`, until that is there too).
 * @param {import('playwright-core').Page} page @param {string} base @param {string} hash @param {string} [ready]
 */
async function open(page, base, hash, ready) {
  await page.goto(`${base}/${hash}`);
  await shows(page, 'devices');
  if (ready) await page.waitForSelector(ready, { timeout: 8000 });
}

/** The list, the device and the page: their boxes and whether they show. @param {import('playwright-core').Page} page */
const measure = (page) => page.evaluate(() => {
  /** @param {string} sel */
  const box = (sel) => {
    const el = document.querySelector(sel);
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { left: Math.round(r.left), right: Math.round(r.right), width: Math.round(r.width), shown: r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== 'hidden' };
  };
  return {
    over: document.documentElement.scrollWidth - innerWidth,
    frame: box('cd-devices-page .dv-split'),
    list: box('cd-devices-page .dv-list'),
    detail: box('cd-devices-page .dv-detail'),
    rows: document.querySelectorAll('cd-devices-page .dv-row').length,
    // Anything in the device's page past its right edge.
    outside: [...document.querySelectorAll('cd-devices-page .dv-detail *')].filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.right > innerWidth + 1;
    }).map((el) => el.tagName.toLowerCase() + (el.className && typeof el.className === 'string' ? `.${el.className.split(' ')[0]}` : '')).slice(0, 5),
  };
});

describe('Devices', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  for (const width of [1280, 1920, 3840]) {
    test(`${width} px: the list beside the device, which fills the rest, nothing past the window`, async () => {
      const { api } = service();
      const { page, problems, context } = await h.page({ width, height: width > 2000 ? 2160 : 1000, scheme: 'dark', api });
      await liveService(page);
      // The list alone opens the first device beside it.
      await open(page, h.url, '#/devices', TABS);
      // The first in the list: the fan hub (the fans' group comes first), on its first tab.
      await until(page, () => location.hash === '#/devices/virtual%3Ahub/lighting');
      await page.waitForSelector('cd-devices-page [data-part="lighting-main"]', { timeout: 8000 });
      const m = await measure(page);
      assert.equal(m.over, 0, 'no page wider than the window');
      assert.ok(m.list?.shown && m.detail?.shown, 'the list and the device both show');
      assert.equal(m.rows, 3);
      assert.ok(m.list && m.detail && m.frame && m.list.right <= m.detail.left, 'the list on the left');
      assert.ok(m.list && m.list.width >= 280 && m.list.width <= 360, `the list keeps its width: ${m.list?.width}`);
      // It takes the rest up to its largest width (devices.css, --dv-detail-max), so its lines don't stretch.
      assert.ok(m.detail && m.frame && (m.frame.right - m.detail.right <= 2 || m.detail.width === 1280), `the device takes the rest, up to 1280 px: ${m.detail?.width}`);
      assert.deepEqual(m.outside, []);
      // The one in the list is the one on show.
      assert.equal(await page.locator('cd-devices-page cd-list cd-item.dv-row:first-child[data-device="virtual:hub"] a[aria-current="page"]').count(), 1);
      // Each row its drawing, in the colours it shows.
      assert.equal(await page.locator('cd-devices-page cd-item.dv-row[thumb] .kit-item-graphic cd-device-art').count(), 3);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('390 px: the list, then the device on its own with a way back', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', api, touch: true });
    await liveService(page);
    await open(page, h.url, '#/devices', 'cd-devices-page .dv-row');
    let m = await measure(page);
    assert.equal(m.over, 0);
    assert.ok(m.list?.shown, 'the list shows');
    assert.ok(!m.detail?.shown, 'no device beside it');
    assert.ok(m.list && m.list.width >= 350, `the list takes the width: ${m.list?.width}`);
    await page.locator('cd-devices-page .dv-row[data-device="virtual:hub"] a.kit-item-main').click();
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/lighting');
    await page.waitForSelector(TABS, { timeout: 8000 });
    m = await measure(page);
    assert.equal(m.over, 0);
    assert.ok(m.detail?.shown && !m.list?.shown, 'the device alone');
    assert.ok(m.detail && m.detail.width >= 350, `the device takes the width: ${m.detail?.width}`);
    assert.deepEqual(m.outside, []);
    // Devices in the crumbs leads back to the list.
    assert.equal(await page.locator('cd-page-header a[href="#/devices"]').count() > 0, true);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Copy diagnostics copies the text the service masked, never the device’s serial number or address', async () => {
    const lamp = device('virtual:strip', 'Desk lamp', 'strip', { info: { ...device('virtual:strip', 'x', 'strip').info, serial: '7F3A9C21B04E', location: '192.168.1.47' } });
    /** @type {string[]} */
    const asked = [];
    const { api } = service([lamp]);
    const masked = (/** @type {{ body: any }} */ { body }) => {
      asked.push(body.text);
      return { text: String(body.text).replaceAll('7F3A9C21B04E', '[serial 1]').replaceAll('192.168.1.47', '[address 1]') };
    };
    const { page, context } = await h.page({ width: 1600, height: 1000, api: { ...api, 'POST /api/report/mask': masked } });
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(lamp.id)}/about`, 'cd-devices-page cd-device-about');
    await page.getByRole('button', { name: 'Copy diagnostics' }).click();
    await page.locator('cd-toast', { hasText: 'Diagnostics copied' }).waitFor();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    assert.ok(asked.length === 1 && asked[0].includes('7F3A9C21B04E'), 'the service gets the text to mask');
    for (const hidden of ['7F3A9C21B04E', '192.168.1.47']) assert.ok(!copied.includes(hidden), `${hidden}: ${copied}`);
    assert.match(copied, /\[serial 1\]/);
    await context.close();
  });

  test('Reconnect in the device’s menu and the list’s, for a running device too; a running fan controller asks first; not for one that stopped answering', async () => {
    const silent = device('virtual:strip', 'Desk strip', 'strip', { status: { state: 'error', health: 'not_answering', error: 'no answer', fps_avg: 0 } });
    const { api } = service([...KINDS.filter((d) => d.id !== 'virtual:strip'), silent]);
    const asked = (/** @type {string} */ id) => calls.filter((c) => c.method === 'POST' && c.path === `/api/devices/${encodeURIComponent(id)}/reconnect`).length;
    const { page, context, calls } = await h.page({ width: 1600, height: 1000, api: { ...api, 'POST /api/devices/virtual%3Akeyboard/reconnect': {}, 'POST /api/devices/virtual%3Aaio/reconnect': {} } });
    await liveService(page);
    const menu = async () => {
      await page.locator('cd-page-header [data-role="more"]').click();
      await page.getByRole('menuitem').first().waitFor();
      return (await page.getByRole('menuitem').allInnerTexts()).map((t) => t.trim().split('\n')[0]);
    };
    // A keyboard that runs: at once.
    await open(page, h.url, '#/devices/virtual%3Akeyboard/about', 'cd-devices-page cd-device-about');
    assert.ok((await menu()).includes('Reconnect'));
    await page.getByRole('menuitem', { name: 'Reconnect' }).click();
    await page.locator('cd-toast', { hasText: 'Q6 HE 8K reconnected' }).waitFor();
    assert.equal(asked(KEYBOARD), 1);
    // A cooler whose fans run: asked first; Cancel keeps it as it is.
    await open(page, h.url, '#/devices/virtual%3Aaio/about', 'cd-devices-page cd-device-about');
    await menu();
    await page.getByRole('menuitem', { name: 'Reconnect' }).click();
    const dialog = page.locator('dialog[open]');
    await dialog.waitFor();
    assert.match(await dialog.innerText(), /Reconnect Galahad II\?[\s\S]*fans follow the device’s own control/);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    assert.equal(asked('virtual:aio'), 0);
    await menu();
    await page.getByRole('menuitem', { name: 'Reconnect' }).click();
    await dialog.getByRole('button', { name: 'Reconnect' }).click();
    await page.locator('cd-toast', { hasText: 'Galahad II reconnected' }).waitFor();
    assert.equal(asked('virtual:aio'), 1);
    // The list's right click has it too, except for one that stopped answering.
    const row = (/** @type {string} */ id) => page.locator(`cd-devices-page cd-item.dv-row[data-device="${id}"]`);
    await row(KEYBOARD).click({ button: 'right' });
    await page.getByRole('menuitem', { name: 'Reconnect' }).waitFor();
    await page.keyboard.press('Escape');
    await row('virtual:strip').click({ button: 'right' });
    await page.getByRole('menuitem').first().waitFor();
    assert.ok(!(await page.getByRole('menuitem').allInnerTexts()).some((t) => t.includes('Reconnect')), 'it needs a reset, not more commands');
    await context.close();
  });

  test('a device that is turned off says so, with a way to turn it on', async () => {
    const { api } = service();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Astrip', 'cd-devices-page [data-part="turned-off"]');
    const text = await page.locator('cd-devices-page [data-part="turned-off"]').innerText();
    assert.match(text, /off/i);
    // Why it isn't running comes first, over the tabs every one of which it concerns.
    assert.deepEqual(await page.evaluate(() => [...(document.querySelector('cd-device-detail')?.children || [])].map((c) => c.getAttribute('data-part') || c.className).slice(0, 2)), ['hero', 'tabs']);
    assert.match(await page.locator('cd-device-detail [data-part="hero"] [data-part="off"]').innerText(), /^Turned off/);
    const power = page.locator('cd-page-header cd-switch.dv-power');
    assert.equal(await power.count(), 1, 'the header has its power switch');
    assert.equal(await power.evaluate((el) => /** @type {any} */ (el).checked), false);
    await page.locator('cd-devices-page [data-role="turn-on"]').click();
    await soon(() => calls.some((c) => c.method === 'PATCH' && c.path === '/api/devices/virtual%3Astrip' && c.body?.enabled === true), 'Turn on asks the service');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a Hue bridge whose area changed has Read it again in its note', async () => {
    const HUE = 'hue:001788fffe23bfc2';
    const bridge = device(HUE, 'Hue Bridge', 'light', {
      source: 'network',
      info: { id: HUE, kind: 'light', name: 'Hue Bridge', driver: 'hue', vendor: 'Philips', location: 'network', firmware: null, serial: null },
      status: { state: 'error', health: 'failed', error: '"Hue Bridge": the entertainment area "TV area" changed in the Hue app: read it again', fps_avg: 0 },
    });
    const { api } = service([...DEVICES, bridge]);
    api[`POST /api/netlights/${encodeURIComponent(HUE)}/read`] = { light: { id: HUE, name: 'Hue Bridge' }, notes: [] };
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(HUE)}`, 'cd-device-detail [data-part="read-again"]');
    assert.equal(await page.locator('cd-device-detail [data-part="hero"] cd-note [data-part="read-again"]').count(), 1);
    await page.locator('cd-device-detail [data-part="read-again"]').click();
    await soon(() => calls.some((c) => c.method === 'POST' && c.path === `/api/netlights/${encodeURIComponent(HUE)}/read`), 'Read it again asks the service');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a Corsair hub with USB power saving on: a line with Turn off, then what applies it', async () => {
    const NODE = 'corsair_lighting_node:1b1c:0c0b:N1';
    const usb = { on: true };
    const node = device(NODE, 'Lighting Node Pro', 'controller', {
      info: { id: NODE, kind: 'controller', name: 'Lighting Node Pro', driver: 'corsair_lighting_node', vendor: 'Corsair', location: 'usb', firmware: null, serial: 'N1' },
    });
    const { api } = service([...DEVICES, node]);
    const devices = /** @type {(r: any) => any[]} */ (api['/api/devices']);
    api['/api/devices'] = (/** @type {any} */ r) => devices(r).map((d) => ({ ...d, usb_power_saving: d.id === NODE ? { ...usb } : null }));
    api[`/api/devices/${encodeURIComponent(NODE)}/usb-power-saving`] = () => { usb.on = false; return { on: false, restart_needed: true }; };
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(NODE)}`, 'cd-device-detail [data-part="usb-power"]');
    const row = page.locator('cd-device-detail [data-part="usb-power"]');
    assert.match((await row.innerText()).replace(/\s+/g, ' '), /USB power saving: On/);
    assert.equal(await row.locator('cd-help').count(), 1, 'why, behind the "?"');
    await row.getByRole('button', { name: 'Turn off' }).click();
    await soon(() => calls.some((c) => c.method === 'POST' && c.path === `/api/devices/${encodeURIComponent(NODE)}/usb-power-saving` && c.body?.off === true), 'Turn off asks the service');
    await page.waitForFunction(() => /replug/.test(document.querySelector('cd-device-detail [data-part="usb-power"]')?.textContent || ''), undefined, { timeout: 6000 });
    assert.equal(await page.getByRole('button', { name: 'Turn off' }).count(), 0);
    // Other devices have no such line.
    await open(page, h.url, '#/devices/virtual%3Ahub', TABS);
    assert.equal(await page.locator('cd-device-detail [data-part="usb-power"]').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a Corsair hub that stopped answering: Reset asks the service', async () => {
    const NODE = 'corsair_lighting_node:1b1c:0c0b:N1';
    const node = device(NODE, 'Lighting Node Pro', 'led_strip', {
      info: { id: NODE, kind: 'led_strip', name: 'Lighting Node Pro', driver: 'corsair_lighting_node', vendor: 'Corsair', location: 'usb', firmware: null, serial: 'N1' },
    });
    const { api } = service([...DEVICES, node]);
    const devices = /** @type {(r: any) => any[]} */ (api['/api/devices']);
    const hung = { state: 'error', health: 'not_answering', error: 'It stopped answering.', retry_in_s: 20 };
    api['/api/devices'] = (/** @type {any} */ r) => devices(r).map((d) => (d.id === NODE ? { ...d, status: { ...d.status, ...hung }, usb_reset: { automatic: false, running: false } } : d));
    api[`/api/devices/${encodeURIComponent(NODE)}/usb-reset`] = () => ({ reset: true });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await open(page, h.url, `#/devices/${encodeURIComponent(NODE)}`, 'cd-device-detail [data-part="usb-reset"]');
    await page.locator('cd-device-detail [data-part="usb-reset"]').click();
    await soon(() => calls.some((c) => c.method === 'POST' && c.path === `/api/devices/${encodeURIComponent(NODE)}/usb-reset`), 'Reset asks the service');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('an address of a device that isn’t there: what happened and two ways on', async () => {
    const { api } = service();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Agone', 'cd-devices-page .dv-missing');
    assert.equal((await page.locator('cd-page-header h1').innerText()).trim(), 'Device not found');
    const missing = page.locator('cd-devices-page .dv-missing');
    assert.equal(await missing.getByRole('button', { name: 'Look again' }).count(), 1);
    assert.equal(await missing.getByRole('link', { name: 'All devices' }).count(), 1);
    // The list stays beside it, nothing picked.
    assert.equal(await page.locator('cd-devices-page .dv-row a[aria-current="page"]').count(), 0);
    await missing.getByRole('button', { name: 'Look again' }).click();
    await soon(() => calls.some((c) => c.method === 'POST' && c.path === '/api/devices/rescan'), 'Look again rescans');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the device’s tabs: first in its column, not in the page header; what it does, then how it is set up; each a link to its address', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Akeyboard', TABS);
    // The address names the tab on show, so it can be copied and opened again.
    await until(page, () => location.hash === '#/devices/virtual%3Akeyboard/lighting');
    const tabs = await tabsOn(page);
    assert.deepEqual(tabs.map((t) => t.name), ['Lighting', 'Key test', 'LED layout', 'Settings', 'About'], 'short names, no counts beside them');
    assert.deepEqual(tabs.map((t) => t.href), [
      '#/devices/virtual%3Akeyboard/lighting', '#/devices/virtual%3Akeyboard/keytest', '#/devices/virtual%3Akeyboard/layout', '#/devices/virtual%3Akeyboard/settings',
      '#/devices/virtual%3Akeyboard/about',
    ]);
    assert.deepEqual(tabs.map((t) => t.sep), [false, false, true, false, false], 'a thin line before how it is set up');
    assert.deepEqual(tabs.map((t) => [t.selected, t.tabindex]), [[true, '0'], [false, '-1'], [false, '-1'], [false, '-1'], [false, '-1']], 'the chosen one alone in the Tab order');
    // A tab list named after the device, which controls the tab under it.
    const list = page.locator('cd-device-detail [data-part="tabs"] [role="tablist"]');
    assert.equal(await list.getAttribute('aria-label'), 'Q6 HE 8K');
    const panel = await page.evaluate(() => {
      const p = document.getElementById('dv-tab-body');
      return { role: p?.getAttribute('role'), by: document.getElementById(p?.getAttribute('aria-labelledby') || '')?.textContent?.trim() };
    });
    assert.deepEqual(panel, { role: 'tabpanel', by: 'Lighting' });
    assert.equal(await page.locator('cd-page-header cd-tabs').count(), 0, 'none in the page header');
    // First in the device's column, level with the list's head; the device's facts are under its name in the header.
    const order = await page.evaluate(() => [...(document.querySelector('cd-device-detail')?.children || [])].map((c) => c.getAttribute('data-part') || c.className));
    assert.deepEqual(order.slice(0, 2), ['tabs', 'dv-tab-body'], `${order}`);
    assert.equal(await page.locator('cd-device-detail cd-device-art').count(), 0, 'no drawing over them (the list shows it)');
    assert.match(await page.locator('cd-page-header [data-part="device-info"] [data-part="facts"]').innerText(), /Keyboard[\s\S]*108 LEDs/);
    const at = await page.evaluate(() => {
      const r = (/** @type {string} */ s) => /** @type {Element} */ (document.querySelector(s)).getBoundingClientRect();
      const line = r('cd-device-detail [role="tablist"]');
      const chosen = /** @type {Element} */ (document.querySelector('cd-device-detail [role="tab"][aria-selected="true"]'));
      const other = /** @type {Element} */ (document.querySelector('cd-device-detail [role="tab"][aria-selected="false"]'));
      const mark = (/** @type {Element} */ el) => { const cs = getComputedStyle(el, '::after'); return cs.content !== 'none' && cs.height !== 'auto' ? cs.height : ''; };
      return {
        head: Math.round(r('cd-device-list .dv-list-head').top), tabs: Math.round(line.top),
        width: Math.round(line.width), column: Math.round(r('cd-device-detail').width),
        chosen: { mark: mark(chosen), weight: getComputedStyle(chosen).fontWeight }, other: { mark: mark(other), weight: getComputedStyle(other).fontWeight },
      };
    });
    assert.ok(Math.abs(at.head - at.tabs) <= 8, `level with the list's head: ${at.head} and ${at.tabs}`);
    assert.equal(at.width, at.column, 'their rule runs the width of the device');
    assert.deepEqual(at.chosen, { mark: '2px', weight: '600' }, 'the chosen one underlined, in bold');
    assert.deepEqual(at.other, { mark: '', weight: '500' });
    // A tab picked opens it in the page.
    await page.locator(TABS, { hasText: 'About' }).click();
    await until(page, () => location.hash === '#/devices/virtual%3Akeyboard/about');
    await page.waitForSelector('cd-devices-page cd-device-about', { timeout: 8000 });
    assert.equal((await tabsOn(page)).find((t) => t.selected)?.name, 'About');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a tab the device lacks goes to its first; earlier addresses still work', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    // A keyboard has no fans: its address goes to the first tab.
    await open(page, h.url, '#/devices/virtual%3Akeyboard/fans', TABS);
    await until(page, () => location.hash === '#/devices/virtual%3Akeyboard/lighting');
    await page.waitForSelector('cd-devices-page [data-part="lighting-main"]', { timeout: 8000 });
    // Earlier addresses still work, and say the tab's name now.
    await page.goto(`${h.url}/#/devices/virtual%3Akeyboard/options`);
    await page.waitForSelector('cd-devices-page cd-device-settings', { timeout: 8000 });
    await until(page, () => location.hash === '#/devices/virtual%3Akeyboard/settings');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('each kind of device has only the tabs with something in them', async () => {
    const { api } = service(KINDS);
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    /** @type {Record<string, string[]>} */
    const got = {};
    for (const id of [KEYBOARD, 'virtual:hub', 'virtual:aio', 'virtual:psu']) {
      await page.goto(`${h.url}/#/devices/${encodeURIComponent(id)}/about`);
      await shows(page, 'devices');
      await page.waitForSelector('cd-devices-page cd-device-about', { timeout: 8000 });
      await until(page, (x) => location.hash === `#/devices/${encodeURIComponent(x)}/about`, id);
      got[id] = (await tabsOn(page)).map((t) => `${t.sep ? '| ' : ''}${t.name}`);
    }
    assert.deepEqual(got, {
      [KEYBOARD]: ['Lighting', 'Key test', '| LED layout', 'Settings', 'About'],
      'virtual:hub': ['Lighting', '| LED layout', 'Settings', 'About'],
      'virtual:aio': ['Lighting', 'Fans', '| LED layout', 'Settings', 'About'],
      // No lights: no Lighting and no LED layout, and no line before the rest.
      'virtual:psu': ['Settings', 'About'],
    });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('every device the same: the header’s actions, and each tab’s cards in a fixed order, none twice', async () => {
    const { api } = service(KINDS);
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    /** @type {Record<string, Record<string, string[]>>} */
    const got = {};
    for (const id of [KEYBOARD, 'virtual:aio', 'virtual:psu']) {
      got[id] = {};
      await open(page, h.url, `#/devices/${encodeURIComponent(id)}/about`, 'cd-devices-page cd-device-about');
      got[id].header = await page.locator('cd-page-header .dv-head-actions [data-role]').evaluateAll((all) => all.map((e) => /** @type {HTMLElement} */ (e).dataset.role || ''));
      for (const tab of (await tabsOn(page)).map((t) => String(t.href).split('/').pop() || '')) {
        if (tab === 'fans') continue;
        await page.goto(`${h.url}/#/devices/${encodeURIComponent(id)}/${tab}`);
        await page.waitForSelector(`cd-device-detail .dv-tab-body[data-tab="${tab}"]`, { timeout: 8000 });
        // The cards that come later (the setup, the stack) are there once the last one is.
        await page.waitForTimeout(600);
        // Cards, and the Settings tab's groups (rows under a heading, no cards).
        got[id][tab] = await page.locator('cd-device-detail .dv-tab-body cd-card > .kit-card-head .kit-card-title, cd-device-detail .dv-tab-body .dv-group-head h3').evaluateAll((all) => all.map((e) => e.textContent?.trim() || ''));
        assert.equal(await page.locator('cd-device-detail .dv-tab-body h2:not(cd-card h2)').count(), 0, `${id} ${tab}: no heading of the tab's own`);
      }
      // The open device's row has no Identify: the header has it.
      assert.equal(await page.locator(`cd-device-list [data-device="${id}"] [data-role="identify"]`).count(), 0, id);
    }
    // These test devices have no product, firmware or sleep options, so no Facts card
    // and no sleep row: a card or group with nothing in it isn't shown. Where the
    // device sits in the layout is one line under the zones, not a card.
    assert.deepEqual(got, {
      [KEYBOARD]: {
        header: ['brightness', 'enable', 'more'],
        lighting: ['Mode', 'Layers'],
        keytest: ['Keys'],
        layout: ['Drawing', 'Zones'],
        settings: ['Light', 'Colours sent'],
        about: ['What Candela does with it', 'Driver', 'For a bug report'],
      },
      'virtual:aio': {
        header: ['brightness', 'enable', 'more'],
        lighting: ['Mode', 'Layers'],
        layout: ['Drawing', 'Zones'],
        settings: ['Light', 'Colours sent'],
        about: ['What Candela does with it', 'Driver', 'For a bug report'],
      },
      'virtual:psu': {
        header: ['enable', 'more'],
        settings: [],
        about: ['What Candela does with it', 'Driver', 'For a bug report'],
      },
    });
    // One way to each: the layout from LED layout, diagnostics from About; Identify, Hand back, Reconnect and Rename in ⋯.
    await open(page, h.url, '#/devices/virtual%3Akeyboard/layout', 'cd-devices-page [data-part="on-layout"]');
    assert.equal(await page.locator('cd-devices-page a', { hasText: 'Arrange' }).count(), 1);
    assert.equal(await page.locator('cd-devices-page cd-card[data-part="on-layout"], cd-devices-page .minimap').count(), 0, 'no map card');
    await page.locator('cd-page-header [data-role="more"]').click();
    await page.getByRole('menuitem').first().waitFor();
    assert.deepEqual((await page.getByRole('menuitem').allInnerTexts()).map((t) => t.trim().split('\n')[0]), ['Identify', 'Hand back', 'Reconnect', 'Rename']);
    // Running as usual, the header says no state (the list's dot does).
    assert.equal(await page.locator('cd-page-header .dv-state-badge').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('LED layout on a touch screen: the hint says tap, and a tap keeps its mark until the next', async () => {
    const HUB = 'virtual:hub';
    const hub = device(HUB, 'Fan hub', 'fan', { zones: [zone('Fan 1', 24), zone('Fan 2', 24)] });
    const { api } = service([hub, ...DEVICES.filter((x) => x.id !== HUB)]);
    /** @type {Record<string, unknown>} */ (api)[`/api/devices/${encodeURIComponent(HUB)}/highlight`] = () => ({ ok: true });
    const { page, problems, context } = await h.page({ width: 390, height: 844, api, touch: true });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(HUB)}/layout`, 'cd-devices-page .zl-row[data-zone="1"]');
    const pointText = page.locator('cd-devices-page [data-role="point"]');
    const marking = () => page.locator('cd-devices-page .lay-plate .plate').evaluate((e) => e.classList.contains('marking'));
    assert.equal(await pointText.innerText(), 'Tap an LED or a zone to find it');
    // A zone tapped: marked, and still after the finger is gone.
    await page.locator('cd-devices-page .zl-row[data-zone="1"]').tap();
    await until(page, () => !!document.querySelector('cd-devices-page .lay-plate .plate.marking'));
    await page.waitForTimeout(300);
    assert.equal(await pointText.innerText(), 'Fan 2 · LEDs 25–48');
    assert.equal(await marking(), true);
    // An LED tapped on the drawing: its zone, kept.
    const led = await page.evaluate(() => {
      const path = /** @type {SVGPathElement} */ ([...document.querySelectorAll('cd-devices-page .lay-plate path.chain:not(.gap)')][0]);
      path.scrollIntoView({ block: 'center' });
      const p = path.getPointAtLength(0).matrixTransform(/** @type {DOMMatrix} */ (path.getScreenCTM()));
      return [p.x, p.y];
    });
    await page.touchscreen.tap(led[0], led[1]);
    await until(page, () => /^LED 1 · Fan 1$/.test(document.querySelector('cd-devices-page [data-role="point"]')?.textContent || ''));
    await page.waitForTimeout(300);
    assert.equal(await pointText.innerText(), 'LED 1 · Fan 1');
    assert.equal(await page.locator('cd-devices-page .zl-row.hot').getAttribute('data-zone'), '0');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('LED layout: the drawing beside the zones and setup from 760 px, one column below; zones and drawing point at each other; counts are buttons', async () => {
    const HUB = 'virtual:hub';
    const opts = [
      { key: 'fans_1', label: 'Fans on port 1', type: 'number', min: 0, max: 4, value: 1, default: 3, group: 'layout' },
      { key: 'leds_2', label: 'LEDs on port 2', type: 'number', min: 0, max: 12, value: 6, default: 6, group: 'layout' },
      { key: 'strip_3', label: 'Strip on port 3', type: 'number', min: 0, max: 300, value: 60, default: 60, group: 'layout' },
    ];
    const hub = device(HUB, 'Fan hub', 'fan', { zones: [zone('Fan 1', 24), zone('Fan 2', 24)], options: opts });
    const { api } = service([hub, ...DEVICES.filter((x) => x.id !== HUB)]);
    const at = `/api/devices/${encodeURIComponent(HUB)}`;
    /** @type {Record<string, unknown>} */ (api)[`${at}/highlight`] = () => ({ ok: true });
    /** @type {Record<string, unknown>} */ (api)[`PATCH ${at}`] = (/** @type {{ body: any }} */ { body }) => {
      for (const [k, v] of Object.entries(body.options || {})) { const o = opts.find((x) => x.key === k); if (o) o.value = Number(v); }
      return { ...hub, options: opts };
    };
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(HUB)}/layout`, 'cd-devices-page [data-part="setup"] [data-role="count"]');
    const boxes = () => page.evaluate(() => {
      /** @param {string} sel */
      const b = (sel) => { const r = /** @type {Element} */ (document.querySelector(sel)).getBoundingClientRect(); return { left: Math.round(r.left), right: Math.round(r.right), top: Math.round(r.top), bottom: Math.round(r.bottom) }; };
      return { draw: b('cd-devices-page .bench-draw'), side: b('cd-devices-page .bench-side'), over: document.documentElement.scrollWidth - innerWidth };
    });
    // Wide: the drawing on the left, the zones then the setup on the right, then the layout line.
    let m = await boxes();
    assert.ok(m.side.left >= m.draw.right, `side by side: ${JSON.stringify(m)}`);
    assert.deepEqual(await page.locator('cd-devices-page .bench-side > *').evaluateAll((all) => all.map((e) => e.getAttribute('data-part') || e.firstElementChild?.getAttribute('data-part') || e.className)),
      ['zones', 'setup', 'on-layout'], 'zones, setup, where it sits');

    // A zone pointed at, by mouse or keyboard, marks its LEDs and says which.
    const pointText = page.locator('cd-devices-page [data-role="point"]');
    const plate = page.locator('cd-devices-page .lay-plate .plate');
    assert.equal(await pointText.innerText(), 'Point at an LED or a zone to find it');
    await page.locator('cd-devices-page .zl-row[data-zone="1"]').hover();
    await until(page, () => !!document.querySelector('cd-devices-page .lay-plate .plate.marking'));
    assert.equal(await pointText.innerText(), 'Fan 2 · LEDs 25–48');
    assert.ok(await page.locator('cd-devices-page .lay-plate .plate .num-label.away').count() > 0, 'the other zone’s numbers step back');
    await page.mouse.move(5, 5);
    await until(page, () => !document.querySelector('cd-devices-page .lay-plate .plate.marking'));
    await page.locator('cd-devices-page .zl-row[data-zone="0"]').focus();
    await until(page, () => !!document.querySelector('cd-devices-page .lay-plate .plate.marking'));
    assert.equal(await pointText.innerText(), 'Fan 1 · LEDs 1–24');
    assert.equal(await page.locator('cd-devices-page .zl-row.hot').getAttribute('data-zone'), '0');
    await page.locator('cd-devices-page .zl-row[data-zone="0"]').blur();
    // An LED pointed at on the drawing marks its zone's row and names it.
    const led = await page.evaluate(() => {
      const path = /** @type {SVGPathElement} */ ([...document.querySelectorAll('cd-devices-page .lay-plate path.chain:not(.gap)')][1]);
      const p = path.getPointAtLength(0).matrixTransform(/** @type {DOMMatrix} */ (path.getScreenCTM()));
      return [p.x, p.y];
    });
    await page.mouse.move(led[0] - 3, led[1] - 3);
    await page.mouse.move(led[0], led[1]);
    await until(page, () => /^LED 25 · Fan 2$/.test(document.querySelector('cd-devices-page [data-role="point"]')?.textContent || ''));
    assert.equal(await page.locator('cd-devices-page .zl-row.hot').getAttribute('data-zone'), '1');
    assert.equal(await plate.evaluate((e) => e.classList.contains('marking')), true);
    await page.mouse.move(5, 5);
    await until(page, () => !document.querySelector('cd-devices-page .zl-row.hot'));

    // A few to pick from: one button each, saving the number picked. A dozen: a stepper. Hundreds: a slider.
    const fans = page.getByRole('radiogroup', { name: 'Fans on port 1' });
    assert.deepEqual(await fans.getByRole('radio').evaluateAll((all) => all.map((e) => /** @type {HTMLInputElement} */ (e).value)), ['0', '1', '2', '3', '4']);
    assert.equal(await fans.getByRole('radio', { name: '1' }).isChecked(), true);
    await fans.locator('label', { hasText: '3' }).click();
    await soon(() => calls.some((c) => c.method === 'PATCH' && c.path === at && c.body?.options?.fans_1 === 3), 'the count is saved as a number');
    assert.equal(await page.locator('cd-devices-page .opt-line', { hasText: 'LEDs on port 2' }).locator('cd-number[data-role="count"]').count(), 1);
    assert.equal(await page.locator('cd-devices-page .opt-line', { hasText: 'Strip on port 3' }).locator('[data-role="count"]').count(), 0);

    // Narrow: one column, the drawing first.
    await page.setViewportSize({ width: 390, height: 844 });
    await until(page, () => {
      const d = document.querySelector('cd-devices-page .bench-draw')?.getBoundingClientRect();
      const s2 = document.querySelector('cd-devices-page .bench-side')?.getBoundingClientRect();
      return !!d && !!s2 && s2.top >= d.bottom - 1;
    });
    m = await boxes();
    assert.ok(m.side.top >= m.draw.bottom - 1 && Math.abs(m.side.left - m.draw.left) <= 1, `one column, drawing first: ${JSON.stringify(m)}`);
    assert.equal(m.over, 0, 'nothing wider than the phone');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a look for the PC’s sleep, picked in German, is confirmed in German', async () => {
    const kb = device('virtual:sleepy', 'Tastatur', 'keyboard', {
      sleep: { supported: true, look: { look: 'keep' }, choices: { off_and_dim: true, effects: [{ id: 'cycle', label: 'Colour cycle' }] } },
    });
    const { api } = service([kb]);
    const at = `/api/devices/${encodeURIComponent(kb.id)}/sleep`;
    /** @type {any[]} */
    const sent = [];
    /** @type {Record<string, unknown>} */ (api)[`PUT ${at}`] = (/** @type {{ body: any }} */ { body }) => { sent.push(body); return { sleep: { ...kb.sleep, look: body } }; };
    const appearance = /** @type {() => Promise<any>} */ (api['GET /api/appearance']);
    /** @type {Record<string, unknown>} */ (api)['GET /api/appearance'] = async () => ({ ...(await appearance()), language: 'de' });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(kb.id)}/settings`, 'cd-device-settings select');
    const sel = page.locator('cd-device-settings select', { has: page.locator('option[value="effect:cycle"]') });
    assert.equal(await sel.locator('option[value="effect:cycle"]').innerText(), 'Farbwechsel');
    await sel.selectOption('effect:cycle');
    await page.locator('cd-toast', { hasText: 'Farbwechsel' }).waitFor({ timeout: 4000 });
    assert.deepEqual(sent, [{ look: 'effect', effect: 'cycle' }]);
    assert.equal(await page.locator('cd-toast', { hasText: 'Colour cycle' }).count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Settings: rows under quiet headings; colour balance says its state and opens in place, for the mouse and the keyboard', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Akeyboard/settings', 'cd-devices-page [data-role="balance"] .dv-balance-btn');
    assert.equal(await page.locator('cd-device-settings cd-card').count(), 0, 'no cards');
    assert.deepEqual(await page.locator('cd-device-settings .dv-group-head h3').allInnerTexts(), ['Light', 'Colours sent']);
    // The settings' column has a name of its own: its rules don't reach the list's rows.
    assert.notEqual(await page.locator('cd-device-list .dv-rows').first().evaluate((e) => getComputedStyle(e).maxInlineSize), '760px', 'the list’s rows are not the settings’ column');
    const width = await page.locator('cd-device-settings .dv-set-rows').evaluate((e) => e.getBoundingClientRect().width);
    assert.ok(width <= 760.5, `one column, 760 px at most: ${width}`);
    const btn = page.locator('cd-device-settings .dv-balance-btn');
    const panel = page.locator('cd-device-settings .dv-balance');
    assert.equal(await btn.getAttribute('aria-expanded'), 'false');
    assert.equal(await btn.getAttribute('aria-controls'), await panel.getAttribute('id'));
    assert.match(await btn.innerText(), /Not changed/);
    assert.equal(await panel.isVisible(), false);
    // The button opens it: three sliders, Show white and Reset in place.
    await btn.click();
    await until(page, () => document.querySelector('cd-device-settings .dv-balance-btn')?.getAttribute('aria-expanded') === 'true');
    assert.equal(await panel.isVisible(), true);
    assert.equal(await panel.locator('cd-slider').count(), 3);
    assert.equal(await panel.getByRole('button', { name: 'Show white' }).count(), 1);
    // A click inside it leaves it open; the keyboard closes it from the button.
    await panel.locator('cd-slider').first().click();
    assert.equal(await btn.getAttribute('aria-expanded'), 'true');
    await btn.focus();
    await page.keyboard.press('Enter');
    await until(page, () => document.querySelector('cd-device-settings .dv-balance-btn')?.getAttribute('aria-expanded') === 'false');
    assert.equal(await panel.isVisible(), false);
    await page.keyboard.press(' ');
    await until(page, () => document.querySelector('cd-device-settings .dv-balance-btn')?.getAttribute('aria-expanded') === 'true');
    // The whole row opens and closes it too.
    await page.locator('cd-device-settings [data-role="balance"]').getByText('Colour balance', { exact: true }).click();
    await until(page, () => document.querySelector('cd-device-settings .dv-balance-btn')?.getAttribute('aria-expanded') === 'false');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the arrow keys, Home and End go through the tabs, each opening in place, so Back still leaves the device', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    await open(page, h.url, '#/devices', TABS);
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/lighting');
    await page.goto(`${h.url}/#/devices/virtual%3Akeyboard/lighting`);
    await page.waitForSelector('cd-devices-page [data-part="lighting-main"]', { timeout: 8000 });
    const steps = await page.evaluate(() => history.length);
    /** The tab with the focus, the chosen one, and the address. */
    const now = () => page.evaluate(() => ({
      focus: document.activeElement?.getAttribute('role') === 'tab' ? document.activeElement.textContent?.trim() : document.activeElement?.tagName,
      chosen: document.querySelector('cd-device-detail [role="tab"][aria-selected="true"]')?.textContent?.trim(),
      hash: location.hash,
    }));
    await page.locator(TABS, { hasText: 'Lighting' }).focus();
    /** @param {string} key @param {string} name @param {string} tab */
    const press = async (key, name, tab) => {
      await page.keyboard.press(key);
      await until(page, (x) => location.hash === `#/devices/virtual%3Akeyboard/${x}`, tab);
      await until(page, (x) => document.querySelector('cd-device-detail [role="tab"][aria-selected="true"]')?.textContent?.trim() === x, name);
      assert.deepEqual(await now(), { focus: name, chosen: name, hash: `#/devices/virtual%3Akeyboard/${tab}` }, key);
    };
    await press('ArrowRight', 'Key test', 'keytest');
    await press('ArrowRight', 'LED layout', 'layout');
    await press('End', 'About', 'about');
    await press('ArrowRight', 'Lighting', 'lighting');
    await press('ArrowLeft', 'About', 'about');
    await press('Home', 'Lighting', 'lighting');
    await press('ArrowRight', 'Key test', 'keytest');
    await press('ArrowRight', 'LED layout', 'layout');
    await page.waitForSelector('cd-devices-page .dv-tab-body[data-tab="layout"]', { timeout: 8000 });
    assert.equal(await page.evaluate(() => history.length), steps, 'no address left behind for each tab gone through');
    // The focus leaves the tabs for the tab with Tab.
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('cd-device-detail [role="tab"]')].map((t) => t.getAttribute('tabindex'))), ['-1', '-1', '0', '-1', '-1']);
    // Back: the device before, not each tab.
    await page.goBack();
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/lighting');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('an address opens its tab; a device opened without one opens on the tab open on it last, from the list, with [ and ] and from #/devices', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Akeyboard/settings', 'cd-devices-page cd-device-settings');
    assert.equal((await tabsOn(page)).find((t) => t.selected)?.name, 'Settings');
    // Another device from the list: its own first tab, then About on it.
    await page.locator('cd-devices-page .dv-row[data-device="virtual:hub"] a.kit-item-main').click();
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/lighting');
    await page.locator(TABS, { hasText: 'About' }).click();
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/about');
    // Back to the keyboard from the list: Settings, as it was left.
    await page.locator('cd-devices-page .dv-row[data-device="virtual:keyboard"] a.kit-item-main').click();
    await until(page, () => location.hash === '#/devices/virtual%3Akeyboard/settings');
    await page.waitForSelector('cd-devices-page cd-device-settings', { timeout: 8000 });
    // [ goes to the one before it in the list: the hub, on About.
    await page.locator('cd-page-header h1').click();
    await page.keyboard.press('[');
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/about');
    await page.waitForSelector('cd-devices-page cd-device-about', { timeout: 8000 });
    // On a German keyboard the same two keys say Ü and +; [ there is AltGr+8, which does nothing here.
    /** @param {{ key: string, code: string, ctrlKey?: boolean, altKey?: boolean }} k */
    const press = (k) => page.evaluate((x) => document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { ...x, bubbles: true, cancelable: true })), k);
    await press({ key: '+', code: 'BracketRight' });
    await until(page, () => location.hash === '#/devices/virtual%3Akeyboard/settings');
    await press({ key: '[', code: 'Digit8', ctrlKey: true, altKey: true });
    await page.waitForTimeout(200);
    assert.equal(await page.evaluate(() => location.hash), '#/devices/virtual%3Akeyboard/settings');
    await press({ key: 'ü', code: 'BracketLeft' });
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/about');
    await page.waitForSelector('cd-devices-page cd-device-about', { timeout: 8000 });
    // The rows' tooltip names them.
    assert.equal(await page.locator('cd-devices-page .dv-row[data-device="virtual:hub"]').getAttribute('title'), '[ and ] open the device before and after');
    // #/devices opens the device seen last on its tab, also after a reload.
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'devices');
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/about');
    assert.deepEqual(JSON.parse(await page.evaluate(() => localStorage.getItem('candela.devices.tabs') || '{}')), { 'virtual:keyboard': 'settings', 'virtual:hub': 'about' });
    // Another tab while the page is scrolled down a long one: it starts under the tabs, not halfway down.
    await page.setViewportSize({ width: 1600, height: 520 });
    await page.goto(`${h.url}/#/devices/virtual%3Akeyboard/lighting`);
    await page.waitForSelector('cd-devices-page .dv-stack [data-role="add-above"]', { timeout: 8000 });
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
    await until(page, () => scrollY > 100);
    await page.locator(TABS, { hasText: 'Settings' }).click();
    await page.waitForSelector('cd-devices-page cd-device-settings', { timeout: 8000 });
    const gap = await page.evaluate(() => Math.round(/** @type {Element} */ (document.querySelector('.dv-tab-body')).getBoundingClientRect().top
      - /** @type {Element} */ (document.querySelector('.dv-tabs-bar')).getBoundingClientRect().bottom));
    assert.ok(gap >= 0 && gap <= 24, `the tab starts right under the tabs: ${gap}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: the tabs keep one line that scrolls between a ‹ and a ›, the chosen one in view; they stick under the top bar', async () => {
    const { api } = service(KINDS);
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'dark', api, touch: true });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Aaio/about', 'cd-devices-page cd-device-about');
    const line = () => page.evaluate(() => {
      const box = /** @type {HTMLElement} */ (document.querySelector('cd-device-detail [role="tablist"]'));
      const b = box.getBoundingClientRect();
      const all = [...box.querySelectorAll('[role="tab"]')];
      return {
        scrolls: box.scrollWidth > box.clientWidth, more: box.dataset.more || '', left: Math.round(b.left),
        steps: [...document.querySelectorAll('cd-device-detail .kit-tabs-step')]
          .map((s) => (/** @type {HTMLElement} */ (s).hidden ? 'hidden' : s.hasAttribute('data-off') ? 'off' : 'on')),
        rows: new Set(all.map((e) => Math.round(e.getBoundingClientRect().top))).size,
        whole: all.filter((e) => { const r = e.getBoundingClientRect(); return r.left >= b.left - 0.5 && r.right <= b.right + 0.5; }).map((e) => e.textContent?.trim()),
        low: all.filter((e) => e.getBoundingClientRect().height < 44).length,
        wider: document.documentElement.scrollWidth > innerWidth,
      };
    });
    let l = await line();
    assert.equal(l.scrolls, true, 'five tabs don’t fit a phone');
    assert.equal(l.rows, 1, 'one line, never wrapped');
    assert.ok(l.whole.includes('About'), `the chosen one in view: ${l.whole}`);
    assert.match(l.more, /left/, 'tabs hidden on the left');
    assert.deepEqual(l.steps, ['on', 'off'], 'a ‹ where tabs are hidden, the › dimmed at the end');
    const left = l.left;
    assert.equal(l.low, 0, '44 px targets on a touch screen');
    assert.equal(l.wider, false);
    // The first tab: the line from its start, the › on, and the tabs where they were.
    await page.locator(TABS).first().click();
    await until(page, () => location.hash === '#/devices/virtual%3Aaio/lighting');
    await page.waitForSelector('cd-devices-page .dv-stack [data-role="add-above"]', { timeout: 8000 });
    l = await line();
    assert.ok(l.whole.includes('Lighting'));
    assert.equal(l.more, 'right');
    assert.deepEqual(l.steps, ['off', 'on']);
    assert.equal(l.left, left, 'the line doesn’t move when it scrolls');
    // The › scrolls it for a mouse.
    await page.click('cd-device-detail .kit-tabs-step[data-step="right"]');
    await until(page, () => /** @type {HTMLElement} */ (document.querySelector('cd-device-detail [role="tablist"]')).dataset.more?.includes('left'));
    assert.equal(await page.evaluate(() => location.hash), '#/devices/virtual%3Aaio/lighting', 'it only scrolls');
    // Scrolled down the tab: the tabs stay, under the top bar.
    await page.evaluate(() => window.scrollTo(0, 600));
    await until(page, () => scrollY > 400);
    const stuck = await page.evaluate(() => {
      const bar = /** @type {Element} */ (document.querySelector('.dv-tabs-bar')).getBoundingClientRect();
      const top = /** @type {Element} */ (document.querySelector('cd-top-bar')).getBoundingClientRect();
      const hit = document.elementFromPoint(bar.left + 30, bar.bottom - 12);
      return { bar: Math.round(bar.top), top: Math.round(top.bottom), shown: !!hit?.closest('.dv-tabs-bar') };
    });
    assert.ok(Math.abs(stuck.bar - stuck.top) <= 1, `under the top bar: ${stuck.bar} and ${stuck.top}`);
    assert.equal(stuck.shown, true, 'nothing covers them');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the ‹ and › come when the tabs don’t fit and go when they fit again, without them', async () => {
    const { api } = service(KINDS);
    const { page, problems, context } = await h.page({ width: 340, height: 800, api });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Akeyboard/about', 'cd-devices-page cd-device-about');
    const state = () => page.evaluate(() => {
      const box = /** @type {HTMLElement} */ (document.querySelector('cd-device-detail [role="tablist"]'));
      const b = box.getBoundingClientRect();
      const all = [...box.querySelectorAll('[role="tab"]')];
      return {
        need: box.scrollWidth, room: Math.round(/** @type {Element} */ (box.parentElement).getBoundingClientRect().width),
        steps: [...document.querySelectorAll('cd-device-detail .kit-tabs-step')].filter((e) => !(/** @type {HTMLElement} */ (e).hidden)).length,
        more: box.dataset.more || '',
        whole: all.filter((e) => { const r = e.getBoundingClientRect(); return r.left >= b.left - 0.5 && r.right <= b.right + 0.5; }).map((e) => e.textContent?.trim()),
      };
    });
    let s = await state();
    assert.equal(s.steps, 2, `they don’t fit: ${JSON.stringify(s)}`);
    assert.ok(s.whole.includes('About'), 'the chosen one in view');
    // A window as wide as the tabs need, but not with the ‹ and › beside them.
    const wide = 340 + (s.need - s.room) + 20;
    await page.setViewportSize({ width: wide, height: 800 });
    await until(page, () => document.querySelector('cd-device-detail .kit-tabs-step')?.hasAttribute('hidden'));
    s = await state();
    assert.equal(s.steps, 0, `they fit: ${JSON.stringify(s)}`);
    assert.equal(s.more, '');
    assert.deepEqual(s.whole, ['Lighting', 'Key test', 'LED layout', 'Settings', 'About']);
    await page.setViewportSize({ width: 340, height: 800 });
    await until(page, () => !document.querySelector('cd-device-detail .kit-tabs-step')?.hasAttribute('hidden'));
    s = await state();
    assert.equal(s.steps, 2);
    assert.ok(s.whole.includes('About'), `the chosen one back in view: ${s.whole}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device held still for a game says so in the list and on its page, two memory sticks too', async () => {
    const stick = (/** @type {number} */ n) => device(`virtual:ram${n}`, `Stick ${n}`, 'memory', { held: true });
    const { api } = service([...DEVICES, device('virtual:gpu', 'TUF RX 7900 XTX', 'gpu', { held: true }), stick(1), stick(2)]);
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/virtual:gpu`);
    await shows(page, 'devices');
    const words = 'Held still: a game runs';
    const gpu = page.locator('.dv-row[data-device="virtual:gpu"]');
    await gpu.waitFor();
    assert.match(await gpu.innerText(), new RegExp(words));
    assert.doesNotMatch(await page.locator('.dv-row[data-device="virtual:hub"]').innerText(), new RegExp(words));
    // The two sticks are one entry or two; each that is there says it.
    const said = await page.locator('.dv-row').evaluateAll((l, w) => l.filter((e) => e.textContent?.includes(w)).length, words);
    assert.ok(said >= 2, `the card and the memory (${said})`);
    // The badge of the open device.
    await until(page, (w) => [...document.querySelectorAll('cd-devices-page *')].some((e) => !e.closest('.dv-row') && !e.children.length && e.textContent?.trim() === w), words);
    if (process.env.SHOT_DIR) await page.screenshot({ path: `${process.env.SHOT_DIR}/held-1280.png` });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the grid of tiles, kept for the next visit', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await open(page, h.url, '#/devices', 'cd-devices-page .dv-rows');
    const view = page.locator('cd-devices-page [data-role="view"]');
    await view.getByRole('radio').nth(1).click();
    await page.waitForSelector('cd-devices-page .dv-tiles .dv-tile', { timeout: 8000 });
    await until(page, () => location.hash === '#/devices');
    let m = await measure(page);
    assert.equal(await page.locator('cd-devices-page .dv-tile').count(), 3);
    assert.ok(!m.detail?.shown, 'the grid takes the page');
    assert.equal(m.over, 0);
    await page.reload();
    await shows(page, 'devices');
    await page.waitForSelector('cd-devices-page .dv-tiles .dv-tile', { timeout: 8000 });
    // A tile opens its device alone: no list beside it, and a way back to the grid.
    await page.locator('cd-devices-page .dv-tile[data-device="virtual:hub"] a').first().click();
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/lighting');
    await page.waitForSelector(TABS, { timeout: 8000 });
    assert.equal(await page.locator('cd-devices-page cd-device-list').count(), 0, 'no list beside the grid’s device');
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
    await page.locator('cd-devices-page .dv-solo-back cd-button').click();
    await until(page, () => location.hash === '#/devices');
    await page.waitForSelector('cd-devices-page .dv-tiles .dv-tile', { timeout: 8000 });
    // Back to the list.
    await view.getByRole('radio').nth(0).click();
    await page.waitForSelector('cd-devices-page .dv-rows', { timeout: 8000 });
    // The list opens the device seen last beside it.
    await until(page, () => location.hash === '#/devices/virtual%3Ahub/lighting');
    await page.waitForSelector(TABS, { timeout: 8000 });
    m = await measure(page);
    assert.ok(m.list?.shown && m.detail?.shown);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a right click on a row or a tile shows the device’s menu: open, identify, hand back, turn off or on, reconnect, rename', async () => {
    const { api } = service();
    const { page, problems, calls, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Akeyboard', 'cd-devices-page cd-item.dv-row[data-actions]');
    const menu = () => page.evaluate(() => {
      const panel = document.querySelector('cd-context-menu [role="menu"]:popover-open');
      return panel ? [panel.getAttribute('aria-label'), ...[...panel.querySelectorAll('.kit-menu-item, .kit-menu-sep')]
        .map((el) => (el.matches('.kit-menu-sep') ? '—' : `${el.textContent?.trim()}${el.getAttribute('aria-disabled') === 'true' ? ' (off)' : ''}`))] : null;
    });
    await page.click('cd-devices-page cd-item.dv-row[data-device="virtual:hub"]', { button: 'right' });
    await until(page, () => !!document.querySelector('cd-context-menu [role="menu"]:popover-open'));
    assert.deepEqual(await menu(), ['Menu for Fan hub', 'Open', 'Open in a new window', 'Identify', 'Hand back', 'Turn off', 'Reconnect', '—', 'Rename…']);
    // Rename opens the device, its name a field in the header.
    await page.locator('cd-context-menu .kit-menu-item', { hasText: 'Rename' }).click();
    await until(page, () => location.hash.startsWith('#/devices/virtual%3Ahub'));
    await page.waitForSelector('cd-devices-page .dv-rename cd-input', { timeout: 8000 });
    await page.keyboard.press('Escape');
    // A device turned off: Turn on, which the service is asked.
    await page.click('cd-devices-page cd-item.dv-row[data-device="virtual:strip"]', { button: 'right' });
    await until(page, () => document.querySelector('cd-context-menu [role="menu"]:popover-open')?.getAttribute('aria-label') === 'Menu for Desk strip');
    assert.deepEqual(await menu(), ['Menu for Desk strip', 'Open', 'Open in a new window', 'Identify (off)', 'Turn on', '—', 'Rename…']);
    await page.locator('cd-context-menu .kit-menu-item', { hasText: 'Turn on' }).click();
    await until(page, () => !document.querySelector('cd-context-menu [role="menu"]:popover-open'));
    await soon(() => calls.some((c) => c.method === 'PATCH' && c.path === '/api/devices/virtual%3Astrip' && /** @type {any} */ (c.body)?.enabled === true), 'turned on');
    // The grid's tiles have the same menu.
    await page.goto(`${h.url}/#/devices`);
    await page.locator('cd-devices-page [data-role="view"]').getByRole('radio').nth(1).click();
    await page.waitForSelector('cd-devices-page .dv-tile[data-device="virtual:keyboard"][data-actions]', { timeout: 8000 });
    await page.click('cd-devices-page .dv-tile[data-device="virtual:keyboard"] .dv-row-fact', { button: 'right' });
    await until(page, () => !!document.querySelector('cd-context-menu [role="menu"]:popover-open'));
    assert.deepEqual(await menu(), ['Menu for Q6 HE 8K', 'Open', 'Open in a new window', 'Identify', 'Hand back', 'Turn off', 'Reconnect', '—', 'Rename…']);
    await page.keyboard.press('Escape');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the first run: no device yet, four steps to the first one; Rescan finds it and the page turns into the list', async () => {
    /** @type {any[]} */
    const found = [];
    const { api } = service(found);
    api['/api/layout'] = { canvas: [100, 100], devices: [] };
    api['POST /api/devices/rescan'] = () => { found.push(DEVICES[0]); return { devices: 1 }; };
    for (const width of [1280, 390]) {
      found.length = 0;
      const { page, problems, context, calls } = await h.page({ width, height: 900, api });
      await liveService(page);
      await open(page, h.url, '#/devices', '[data-part="first-run"]');
      const first = page.locator('[data-part="first-run"]');
      assert.equal(await first.getByText('No devices yet', { exact: true }).count(), 1);
      const steps = await first.locator('cd-steps li').evaluateAll((all) => all.map((li) => /** @type {HTMLElement} */ (li).innerText.replace(/\s+/g, ' ').trim()));
      assert.equal(steps.length, 4, JSON.stringify(steps));
      assert.match(steps[0], /Close other lighting programs/);
      assert.match(steps[1], /module/i);
      assert.match(steps[2], /Scan|Look/i);
      assert.match(steps[3], /layout/i);
      assert.deepEqual(await first.getByRole('link').evaluateAll((all) => all.map((el) => el.getAttribute('href'))), ['#/modules', '#/settings/pc/demo']);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, `${width} px: no page wider than the window`);
      assert.deepEqual(await unnamedControls(page), []);
      await first.getByRole('button', { name: 'Rescan' }).click();
      await page.waitForSelector('cd-devices-page .dv-row[data-device="virtual:keyboard"]', { timeout: 8000 });
      assert.equal(await first.count(), 0, 'the steps go');
      assert.equal(calls.filter((c) => c.method === 'POST' && c.path === '/api/devices/rescan').length, 1);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('hardware that couldn’t be opened: named with the reason above the list, and in the first run; Try again searches', async () => {
    const { api } = service();
    let missing = [{ name: 'Keychron Q6 HE 8K', why: 'no reply to Keychron raw HID requests (A0) within 100 ms', busy: false }, { name: 'Keychron V1', why: 'another program is using this keyboard', busy: true }];
    api['/api/devices/unopened'] = () => missing;
    api['POST /api/devices/rescan'] = () => { missing = []; return { notes: [], devices: 2, lcds: 0 }; };
    for (const width of [1440, 390]) {
      const all = missing;
      const { page, problems, context, calls } = await h.page({ width, height: 900, api });
      await liveService(page);
      await open(page, h.url, '#/devices', 'cd-unopened-devices section');
      const rows = await page.locator('cd-unopened-devices cd-item').evaluateAll((items) => items.map((i) => [/** @type {any} */ (i).heading, /** @type {any} */ (i).description]));
      assert.deepEqual(rows, [['Keychron Q6 HE 8K', 'no reply to Keychron raw HID requests (A0) within 100 ms'], ['Keychron V1', 'Another program is using it. Candela tries again every 15 seconds.']]);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, `${width} px: no page wider than the window`);
      assert.deepEqual(await unnamedControls(page), []);
      await page.locator('cd-unopened-devices').getByRole('button', { name: 'Try again' }).click();
      await until(page, () => !document.querySelector('cd-unopened-devices section'));
      assert.equal(calls.filter((c) => c.method === 'POST' && c.path === '/api/devices/rescan').length, 1);
      assert.deepEqual(real(problems), []);
      await context.close();
      missing = all;
    }
    const none = service([]);
    none.api['/api/layout'] = { canvas: [100, 100], devices: [] };
    none.api['/api/devices/unopened'] = missing;
    const { page, context } = await h.page({ width: 1280, height: 900, api: none.api });
    await liveService(page);
    await open(page, h.url, '#/devices', '[data-part="first-run"] cd-unopened-devices section');
    await context.close();
  });

  test('hardware whose module is off: Dismiss puts the note away for good; another device brings it back, for that one', async () => {
    const { api } = service();
    const deck = { module: 'elgato_stream_deck', module_name: 'Elgato Stream Decks', vendor: 'Elgato', name: 'Stream Deck MK.2' };
    const cooler = { module: 'corsair_lcd', module_name: 'Corsair LCD', vendor: 'Corsair', name: 'iCUE H150i LCD' };
    const status = /** @type {any} */ (api['/api/status']);
    let missing = [deck];
    api['/api/status'] = () => ({ ...status, modules_missing: missing });
    for (const width of [1440, 390]) {
      missing = [deck];
      const { page, problems, context, calls } = await h.page({ width, height: 900, api });
      await liveService(page);
      const box = page.locator('cd-devices-page .note', { hasText: 'module is off' });
      await open(page, h.url, '#/devices', 'cd-devices-page .dv-row');
      await box.waitFor();
      assert.match(await box.innerText(), /Found 1 device whose module is off:\s+Elgato Stream Deck MK\.2 \(Elgato Stream Decks\)\./);
      assert.deepEqual((await box.locator('.btn').allInnerTexts()).map((x) => x.trim()), ['Turn on Elgato Stream Decks', 'Modules', 'Dismiss']);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, `${width} px: no page wider than the window`);
      // The notes stay while the page under them changes: opened at this address it had to load first, then the grid.
      const view = page.locator('cd-devices-page [data-role="view"]').getByRole('radio');
      await view.nth(1).click();
      await page.waitForSelector('cd-devices-page .dv-tiles .dv-tile', { timeout: 8000 });
      assert.equal(await box.count(), 1);
      await view.nth(0).click();
      await page.waitForSelector('cd-devices-page .dv-rows', { timeout: 8000 });
      await box.getByRole('button', { name: 'Dismiss' }).focus();
      await page.keyboard.press('Enter');
      await box.waitFor({ state: 'detached' });
      assert.equal(await page.evaluate(() => !!document.activeElement?.closest('cd-devices-page') && document.activeElement !== document.body), true, 'the focus goes on to what follows the note');
      // Still away after a reload; the module itself stays off.
      await page.reload();
      await shows(page, 'devices');
      await page.waitForSelector('cd-devices-page .dv-row', { timeout: 8000 });
      await until(page, () => !!document.querySelector('.dv-notes > div[data-key]'));
      assert.equal(await box.count(), 0);
      assert.deepEqual(calls.filter((c) => c.method !== 'GET' && c.path.startsWith('/api/modules')), []);
      // Another device whose module is off: the note is back, without the one dismissed.
      missing = [deck, cooler];
      await page.reload();
      await box.waitFor();
      assert.match(await box.innerText(), /Found 1 device whose module is off:\s+Corsair iCUE H150i LCD \(Corsair LCD\)\./);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('the first run with another lighting program open: that comes first', async () => {
    const { api } = service([]);
    api['/api/layout'] = { canvas: [100, 100], devices: [] };
    api['/api/status'] = { .../** @type {any} */ (api['/api/status']), conflicts: [{ app: 'SignalRGB', processes: ['SignalRgb.exe'], holds: 'lighting', reason: '' }] };
    const { page, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    await open(page, h.url, '#/devices', '[data-part="first-run"]');
    const now = page.locator('[data-part="first-run"] cd-steps li[aria-current="step"]');
    await until(page, () => /other lighting programs/i.test(document.querySelector('[data-part="first-run"] cd-steps li[aria-current="step"]')?.textContent || ''));
    assert.match(await now.innerText(), /They hold your devices/);
    await context.close();
  });

  test('another lighting program’s note on a phone: its buttons under its name, nothing wider than the window', async () => {
    const { api } = service([]);
    api['/api/status'] = {
      .../** @type {any} */ (api['/api/status']), platform: 'windows',
      conflicts: [{ app: 'Logitech G HUB', devices: 'Logitech G mice, keyboards, headsets and speakers', processes: ['lghub_agent', 'lghub_system_tray', 'lghub_updater'] }],
    };
    for (const lang of ['en-US', 'de-DE', 'fr-FR']) {
      const { page, context } = await h.page({ width: 390, height: 844, api, language: lang });
      await liveService(page);
      await open(page, h.url, '#/devices', 'ul.conflicts .conflict-actions');
      assert.equal(await page.locator('ul.conflicts .conflict-actions button').count(), 2);
      const m = await page.evaluate(() => {
        const box = (/** @type {string} */ q) => /** @type {Element} */ (document.querySelector(q)).getBoundingClientRect();
        const name = box('ul.conflicts li > span'), all = box('ul.conflicts li'), does = box('ul.conflicts .conflict-actions');
        return { wide: document.documentElement.scrollWidth - document.documentElement.clientWidth, under: does.top >= name.bottom, inside: does.right <= all.right + 1 };
      });
      assert.deepEqual(m, { wide: 0, under: true, inside: true }, lang);
      await context.close();
    }
  });

  test('a COMMANDER CORE’s cooler: the ring check lights the ring and each fan port, and its LCD cap is picked', async () => {
    const CORE = 'corsair_commander_core:1b1c:0c32:C0RE';
    const CAP = 'corsair_lcd:1b1c:0c33:CAP1';
    const caps = [{ id: CAP, name: 'iCUE ELITE LCD', serial: 'CAP1' }, { id: 'corsair_lcd:1b1c:0c33:CAP2', name: 'iCUE ELITE LCD', serial: 'CAP2' }];
    const core = device(CORE, 'iCUE H150i ELITE LCD', 'cooler', {
      zones: [zone('Pump · H150i ELITE LCD pump head', 24), ...[1, 2, 3].map((p) => zone(`Fan ${p} · ML120 RGB ELITE`, 8))],
      options: [{
        key: 'pump_ring', label: 'Pump head ring', help: 'How many LEDs the ring has.', type: 'choice',
        options: ['24 LEDs', '29 LEDs', 'Not lit'], value: '24 LEDs', default: '24 LEDs', group: 'layout',
      }],
      screen_pairing: { screen: null, how: null, pick: null, choices: caps },
    });
    const { api } = service([core, ...DEVICES]);
    const at = `/api/devices/${encodeURIComponent(CORE)}`;
    /** @type {Record<string, unknown>} */ (api)[`${at}/highlight`] = () => ({ ok: true });
    /** @type {Record<string, unknown>} */ (api)[`${at}/screen`] = (/** @type {{ body: any }} */ { body }) => ({
      ...core, screen_pairing: { screen: body.screen, how: 'picked', pick: body.screen, choices: caps },
    });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1100, api });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(CORE)}/layout`, 'cd-devices-page [data-part="cooler"]');
    const card = page.locator('cd-devices-page [data-part="cooler"]');
    assert.match(await card.innerText(), /didn’t report the pump head’s ring/);
    assert.match(await card.innerText(), /can’t tell which LCD cap/);

    // The check: the ring red, each fan port its own colour, the rest dark; nothing else is sent.
    await card.locator('[data-role="ring-check"]').click();
    await soon(() => calls.some((c) => c.method === 'POST' && c.path === `${at}/highlight`), 'the check lights the cooler');
    const lit = calls.find((c) => c.method === 'POST' && c.path === `${at}/highlight`);
    assert.deepEqual(lit?.body, {
      ranges: [
        { start: 0, count: 24, color: '#ff0000' },
        { start: 24, count: 8, color: '#00ff00' },
        { start: 32, count: 8, color: '#0000ff' },
        { start: 40, count: 8, color: '#ffffff' },
      ],
      fill: '#000000',
      ms: 10000,
    });
    await page.waitForFunction(() => /ring lights red/.test(document.querySelector('cd-devices-page [data-part="cooler"] [role="status"]')?.textContent || ''), null, { timeout: 4000 });
    assert.ok(!calls.some((c) => c.method !== 'GET' && c.path.startsWith(at) && !c.path.endsWith('/highlight')), 'the check changes no setting');

    // The cap: picked, remembered by the service, said so.
    await card.locator('select[data-role="screen-pick"]').selectOption(CAP);
    await soon(() => calls.some((c) => c.method === 'PUT' && c.path === `${at}/screen`), 'the pick is sent');
    assert.deepEqual(calls.find((c) => c.method === 'PUT' && c.path === `${at}/screen`)?.body, { screen: CAP });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device that only takes still colours says so on its Lighting tab; nothing offers to blink it', async () => {
    const lamp = device('virtual:lamp', 'Shelf lamp', 'led_strip', { capabilities: { output: { type: 'still', min_interval_ms: 2000 }, notes: [] }, status: { state: 'running', fps: 0 } });
    const { api } = service([...DEVICES, lamp]);
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Alamp/lighting', 'cd-devices-page [data-part="lighting-main"]');
    // Lit as any device: its brightness, its mode and its layers.
    assert.deepEqual((await tabsOn(page)).map((t) => t.name), ['Lighting', 'LED layout', 'Settings', 'About']);
    assert.equal(await page.locator('cd-page-header [data-role="brightness"]').count(), 1);
    const line = page.locator('cd-devices-page [data-part="still-only"]');
    assert.match(await line.innerText(), /^Still colours only/);
    await line.getByRole('button', { name: 'Still colours only' }).click();
    assert.match(await page.locator('.tip-body').innerText(), /main colour instead, or the accent colour/);
    await page.keyboard.press('Escape');
    await page.locator('cd-page-header [data-role="more"]').click();
    await page.getByRole('menuitem').first().waitFor();
    assert.deepEqual((await page.getByRole('menuitem').allInnerTexts()).map((t) => t.trim().split('\n')[0]), ['Hand back', 'Reconnect', 'Rename']);
    await page.keyboard.press('Escape');
    // LED layout: the drawing and the zones, no walk through the LEDs. Settings: no white to show.
    await open(page, h.url, '#/devices/virtual%3Alamp/layout', 'cd-devices-page [data-part="zones"] .zl-row');
    assert.equal(await page.locator('cd-devices-page .walk').count(), 0);
    await open(page, h.url, '#/devices/virtual%3Alamp/settings', 'cd-devices-page .dv-balance-btn');
    assert.equal(await page.locator('cd-devices-page .dv-balance-tools cd-button').count(), 1);
    // Its curve counts; smoothing dim colours, which still colours never get, isn't offered.
    assert.equal(await page.locator('cd-device-settings [data-role="output-curve"]').count(), 1);
    assert.equal(await page.locator('cd-device-settings [data-role="dither"]').count(), 0);
    await open(page, h.url, '#/devices/virtual%3Akeyboard/settings', 'cd-device-settings [data-role="dither"]');
    // Another device has them all, and no such line.
    await open(page, h.url, '#/devices/virtual%3Akeyboard/lighting', 'cd-devices-page [data-part="lighting-main"]');
    await until(page, () => document.title.startsWith('Q6'));
    assert.equal(await line.count(), 0);
    await open(page, h.url, '#/devices/virtual%3Akeyboard/layout', 'cd-devices-page .walk');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('what a device that only takes still colours shows is chosen on its Lighting tab, with the effect of its own it plays', async () => {
    const still = { shows: 'effect', effects: ['Breathing', 'Rainbow wave'], plays: 'Rainbow wave' };
    const lit = { capabilities: { output: { type: 'still', min_interval_ms: 2000 }, notes: [] }, status: { state: 'running', fps: 0 } };
    const lamp = device('virtual:lamp', 'Shelf lamp', 'led_strip', { ...lit, still });
    const plain = device('virtual:plain', 'Desk lamp', 'led_strip', { ...lit, still: { shows: 'colour', effects: [], plays: null } });
    const { api } = service([...DEVICES, lamp, plain]);
    const answers = /** @type {Record<string, unknown>} */ (api);
    /** @type {string[]} */
    const sent = [];
    let refuse = false;
    answers['PATCH /api/devices/virtual%3Alamp'] = (/** @type {{ body: any }} */ { body }) => {
      sent.push(body.still_shows);
      return refuse ? reply(500, { error: 'no' }) : { ...lamp, still: { ...still, shows: body.still_shows, plays: null } };
    };
    const { page, context } = await h.page({ width: 1600, height: 1000, api });
    const live = await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Alamp/lighting', 'cd-devices-page [data-part="still-only"]');
    const row = page.locator('cd-devices-page [data-part="still-only"]');
    const names = () => row.getByRole('radio').evaluateAll((all) => all.map((r) => r.closest('label')?.textContent));
    assert.deepEqual(await names(), ['Closest effectRainbow wave', 'Main colour', 'Accent colour']);
    assert.ok(await row.getByRole('radio', { name: 'Closest effect' }).isChecked());
    assert.ok(!(await row.innerText()).includes('Still colours only'));
    await row.getByRole('button', { name: 'Shows' }).click();
    assert.match(await page.locator('.tip-body').innerText(), /plays the closest of its own, or shows one colour/);
    await page.keyboard.press('Escape');
    // Another profile: the service says which it plays now.
    live.send({ type: 'status', devices: [{ id: 'virtual:lamp', status: lamp.status, plays: 'Breathing' }] });
    await until(page, () => document.querySelector('[data-role="plays"]')?.textContent === 'Breathing');
    // Chosen: sent, and nothing of its own plays any more.
    await row.getByRole('radio', { name: 'Accent colour' }).check();
    await soon(() => sent.length === 1, 'it is sent');
    assert.deepEqual(sent, ['accent']);
    await until(page, () => document.querySelector('[data-role="plays"]')?.textContent === '');
    // Refused: back to what it shows.
    refuse = true;
    await row.getByRole('radio', { name: 'Main colour' }).click();
    await until(page, () => /** @type {HTMLInputElement} */ (document.querySelector('[data-part="still-only"] input[value="accent"]')).checked);
    assert.deepEqual(sent, ['accent', 'colour']);
    // One without effects of its own: the words, and the two colours.
    await open(page, h.url, '#/devices/virtual%3Aplain/lighting', 'cd-devices-page [data-part="still-only"]');
    await until(page, () => document.title.startsWith('Desk'));
    assert.match(await row.innerText(), /^Still colours only/);
    assert.deepEqual(await names(), ['Main colour', 'Accent colour']);
    await context.close();
  });

  test('a headset’s switch nobody has read or set is unknown, not off, until it is set', async () => {
    const ID = 'steelseries:1038:12b3:S';
    const limiter = { key: 'limiter', label: 'Volume limiter', help: '', type: 'bool', value: null, default: true, group: 'audio' };
    const headset = device(ID, 'Arctis 1 Wireless', 'headset', { zones: [], options: [limiter] });
    const { api } = service([headset, ...DEVICES]);
    const at = `/api/devices/${encodeURIComponent(ID)}`;
    /** @type {Record<string, unknown>} */ (api)[`${at}/refresh`] = () => headset;
    /** @type {Record<string, unknown>} */ (api)[at] = (/** @type {{ body: any }} */ { body }) => ({ ...headset, options: [{ ...limiter, value: body.options.limiter }] });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1100, api });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(ID)}/headset`, 'cd-devices-page .set-row input.switch');
    const row = page.locator('cd-devices-page .set-row', { hasText: 'Volume limiter' });
    const mixed = () => row.locator('input.switch').evaluate((el) => /** @type {HTMLInputElement} */ (el).indeterminate);
    assert.ok(await mixed());
    assert.ok(await row.getByText('Unknown').isVisible());
    await row.locator('input.switch').click();
    await soon(() => calls.some((c) => c.method === 'PATCH' && c.path === at), 'it is set');
    assert.deepEqual(calls.find((c) => c.method === 'PATCH' && c.path === at)?.body, { options: { limiter: true } });
    await row.getByText('Unknown').waitFor({ state: 'hidden' });
    assert.ok(!(await mixed()));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a USB headset shows its standard controls, and opens its microphone on the Audio page where that sets its level and mute', async () => {
    const ID = 'usb_audio:1209:0002:sn-HS0001';
    const flag = (/** @type {string} */ key, /** @type {string} */ label, /** @type {boolean} */ value) => ({ key, label, help: 'About it.', type: 'bool', value, default: value, group: 'audio' });
    const level = (/** @type {string} */ key, /** @type {string} */ label) => ({ key, label, help: 'About it.', type: 'number', min: -30, max: 0, step: 1, unit: 'dB', value: -12, default: -12, group: 'audio' });
    const options = [flag('uac_sidetone', 'Sidetone', false), level('uac_sidetone_level', 'Sidetone level'), flag('uac_mic_agc', 'Automatic gain', true)];
    const headset = device(ID, 'Test Headset', 'headset', { zones: [], options });
    headset.info = { ...headset.info, driver: 'usb_audio', vendor: 'USB headset', product: null, location: 'usb:1209:0002:3-1' };
    // On Linux it has the microphone's level too, and no row for the Audio page.
    const LINUX = 'usb_audio:1209:0002:sn-HS0002';
    const other = device(LINUX, 'Second Headset', 'headset', { zones: [], options: [...options, level('uac_mic_level', 'Microphone level')] });
    const { api } = service([headset, other, ...DEVICES]);
    for (const d of [headset, other]) /** @type {Record<string, unknown>} */ (api)[`/api/devices/${encodeURIComponent(d.id)}/refresh`] = () => d;
    const linked = (/** @type {string} */ id, /** @type {string} */ name) => ({ id, name, kind: 'headset', battery: null, by: 'usb_id' });
    /** @type {Record<string, unknown>} */ (api)['/api/audio/devices'] = {
      outputs: [], inputs: [
        { id: 'in-1', name: 'Headset Microphone (Test Headset)', default: false, linked: linked(ID, 'Test Headset') },
        { id: 'in-2', name: 'Headset Microphone (Second Headset)', default: false, linked: linked(LINUX, 'Second Headset') },
      ],
    };
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1100, api });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(ID)}/headset`, 'cd-devices-page [data-role="headset-mic"]');
    const titles = () => page.locator('cd-devices-page .set-row .set-title').evaluateAll((all) => all.map((el) => el.firstChild?.textContent?.trim()));
    assert.deepEqual(await titles(), ['Sidetone', 'Sidetone level', 'Automatic gain', 'Microphone level and mute']);
    const go = page.locator('cd-devices-page [data-role="headset-mic"] a');
    assert.equal(await go.getAttribute('href'), '#/audio/devices/in-1');
    // A switch goes to the service as any setting does.
    await page.locator('cd-devices-page .set-row', { hasText: 'Automatic gain' }).locator('input.switch').click();
    await soon(() => calls.some((c) => c.method === 'PATCH' && c.path === `/api/devices/${encodeURIComponent(ID)}`), 'it is set');
    assert.deepEqual(calls.find((c) => c.method === 'PATCH')?.body, { options: { uac_mic_agc: false } });
    await open(page, h.url, `#/devices/${encodeURIComponent(LINUX)}/headset`, 'cd-devices-page .set-row');
    await until(page, () => document.querySelectorAll('cd-devices-page .set-row').length === 4);
    assert.equal(await page.locator('cd-devices-page [data-role="headset-mic"]').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a mouse setting the running profile holds is marked with the mouse’s own value, until it is changed here', async () => {
    const ID = 'asus_rog_mouse:M';
    const dpi = (/** @type {number} */ n, /** @type {number} */ value) => ({ key: `dpi_${n}`, label: `DPI stage ${n}`, help: '', type: 'number', min: 100, max: 42000, step: 50, unit: 'DPI', value, default: 800, group: 'mouse', on_device: true, for_now: true });
    const mouse = device(ID, 'ROG Harpe II', 'mouse', { zones: [], options: [dpi(1, 1600), dpi(2, 800)], own_options: { dpi_1: 400 } });
    const { api } = service([mouse, ...DEVICES]);
    const at = `/api/devices/${encodeURIComponent(ID)}`;
    /** @type {Record<string, unknown>} */ (api)[`${at}/refresh`] = () => mouse;
    /** @type {Record<string, unknown>} */ (api)[`PATCH ${at}`] = (/** @type {{ body: any }} */ { body }) => Object.assign(mouse, { options: [dpi(1, body.options.dpi_1), dpi(2, 800)], own_options: {} });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1100, api });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(ID)}/mouse`, 'cd-devices-page .set-row');
    const mark = page.locator('cd-devices-page .set-row', { hasText: 'DPI stage 1' }).locator('[data-role="for-now"]');
    await mark.waitFor();
    assert.equal(await mark.innerText(), 'From the profile');
    assert.match(String(await mark.getAttribute('title')), /400 DPI/);
    assert.equal(await page.locator('cd-devices-page [data-role="for-now"]').count(), 1, 'the other stage is the mouse’s own');
    const field = page.locator('cd-devices-page .set-row', { hasText: 'DPI stage 1' }).locator('input:not([type="range"])').first();
    await field.fill('1200');
    await field.press('Enter');
    await soon(() => calls.some((c) => c.method === 'PATCH' && c.path === at && c.body?.options?.dpi_1 === 1200), 'it is set');
    await mark.waitFor({ state: 'detached', timeout: 5000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Lights off on a device’s page is a mark its effects stay under; This device only or Linked brings them back', async () => {
    const { api, scenes } = service();
    const coolant = { name: 'Coolant', enabled: true, effect: { type: 'solid', color: '#00ffff' }, blend: 'normal', opacity: 1, zones: null };
    scenes[KEYBOARD] = { layers: [coolant], over_linked: false };
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1100, api });
    await liveService(page);
    const mode = (/** @type {string} */ v) => page.locator(`cd-devices-page [data-role="mode"] label:has(input[value="${v}"])`);
    const chosen = () => page.locator('cd-devices-page [data-role="mode"] input:checked').getAttribute('value');
    const sent = () => calls.filter((c) => c.path.endsWith('/scene') && c.method !== 'GET').map((c) => `${c.method} ${JSON.stringify(c.body ?? null)}`);
    await open(page, h.url, '#/devices/virtual%3Akeyboard/lighting', 'cd-devices-page [data-role="mode"]');
    await soon(() => calls.some((c) => c.method === 'GET' && c.path.endsWith('/scene')), 'its effects are read');
    await mode('off').click();
    await soon(() => sent().length === 1, 'off is sent');
    assert.deepEqual(sent(), ['PATCH {"off":true}']);
    assert.deepEqual(scenes[KEYBOARD].layers, [coolant], 'its layers stay');
    assert.equal(await chosen(), 'off');
    await mode('own').click();
    await soon(() => sent().length === 2, 'This device only is sent');
    assert.deepEqual(scenes[KEYBOARD], { layers: [coolant], over_linked: false }, 'its layers back, the mark gone');

    // A linked device: off, and Linked again.
    await open(page, h.url, '#/devices/virtual%3Ahub/lighting', 'cd-devices-page [data-role="mode"]');
    await page.waitForFunction(() => document.querySelector('cd-devices-page [data-role="mode"] input:checked')?.getAttribute('value') === 'linked', undefined, { timeout: 5000 });
    await mode('off').click();
    await soon(() => sent().length === 3, 'off is sent');
    assert.deepEqual(scenes['virtual:hub'], { layers: [], over_linked: true, off: true });
    await mode('linked').click();
    await soon(() => sent().length === 4, 'Linked is sent');
    assert.deepEqual(sent().slice(2), ['PATCH {"off":true}', 'PATCH {"off":false}']);
    assert.equal(scenes['virtual:hub'], undefined, 'linked as before');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the memory sticks: Lights off keeps their shared layers; Linked, then This device only, gives them back', async () => {
    const sticks = [device('virtual:ram1', 'DOMINATOR 1', 'memory', { zones: [zone('All', 12)] }), device('virtual:ram2', 'DOMINATOR 2', 'memory', { zones: [zone('All', 12)] })];
    const { api } = service(sticks);
    const sparks = { name: 'My sparks', enabled: true, effect: { type: 'rainbow_wave' }, blend: 'normal', opacity: 1, devices: null };
    /** @type {Record<string, any>} */
    const groups = { memory: { layers: [sparks], over_linked: false } };
    /** @type {Record<string, unknown>} */ (api)['/api/groups'] = () => [{ id: 'memory', name: 'Memory', kind: 'memory', linked: !groups.memory, members: sticks.map((d) => ({ id: d.id, name: d.name, own: false })) }];
    /** @type {Record<string, unknown>} */ (api)['/api/groups/memory/scene'] = (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PUT') groups.memory = body;
      if (method === 'DELETE') delete groups.memory;
      if (method === 'PATCH') lights(groups, 'memory', body.off);
      return { linked: !groups.memory, scene: groups.memory || null };
    };
    const { page, problems, context } = await h.page({ width: 1600, height: 1100, api });
    await liveService(page);
    const mode = (/** @type {string} */ v) => page.locator(`cd-devices-page [data-role="mode"] label:has(input[value="${v}"])`);
    const is = (/** @type {string} */ v) => page.waitForFunction((want) => document.querySelector('cd-devices-page [data-role="mode"] input:checked')?.getAttribute('value') === want, v, { timeout: 5000 });
    await open(page, h.url, '#/devices/group:memory/lighting', 'cd-devices-page [data-role="mode"]');
    await is('own');
    await mode('off').click();
    await soon(() => !!groups.memory?.off, 'off is a mark');
    assert.deepEqual(groups.memory.layers, [sparks], 'the shared layers stay');
    await mode('own').click();
    await soon(() => !groups.memory?.off, 'on again');
    assert.deepEqual(groups.memory, { layers: [sparks], over_linked: false });
    await mode('linked').click();
    await soon(() => !groups.memory, 'linked');
    await mode('own').click();
    await soon(() => !!groups.memory, 'This device only');
    assert.deepEqual(groups.memory.layers, [sparks], 'what was there, not a copy of the linked lighting');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('screen ambience for a monitor backlight with layers of its own: Add layer puts the new one on top, nothing is deleted', async () => {
    const LS = 'virtual:ls100';
    const ls = device(LS, 'LS100 Smart Lighting Kit', 'led_strip', { setup: true });
    const { api, puts, scenes } = service([ls, ...DEVICES]);
    const mine = (/** @type {string} */ name) => ({ name, enabled: true, effect: { type: 'solid', color: '#ff7800' }, blend: 'normal', opacity: 1, zones: null });
    scenes[LS] = { layers: [mine('My desk gradient'), mine('My sparks')], over_linked: false };
    const at = `/api/devices/${encodeURIComponent(LS)}`;
    Object.assign(api, {
      [`${at}/setup`]: { kind: 'monitor_backlight', value: { channels: [{ mode: 'top', monitor: { diagonal_in: 27, aspect: [16, 9] }, direction: 'clockwise', strips: [450] }] }, limits: {} },
      [`${at}/edge_map`]: { map: [{ device: LS, led: 0, edge: 'top', at: 0.5 }], unmapped: 'off' },
      '/api/effects': { ...EFFECTS, effects: [...EFFECTS.effects, { kind: 'screen_ambience', name: 'Screen ambience', description: '', example: { type: 'screen_ambience', map: [] }, params: [] }] },
    });
    const { page, problems, context } = await h.page({ width: 1600, height: 1100, api });
    await liveService(page);
    await open(page, h.url, `#/devices/${encodeURIComponent(LS)}/layout`, 'cd-devices-page [data-part="backlight"]');
    await page.getByRole('button', { name: 'Use for screen ambience' }).click();
    const ask = page.getByRole('dialog');
    await ask.waitFor();
    assert.match(await ask.innerText(), /gets a layer on top of its own layers/);
    await ask.getByRole('button', { name: 'Add layer' }).click();
    await soon(() => puts.length === 1, 'the layers are sent');
    assert.deepEqual(scenes[LS].layers.map((/** @type {any} */ l) => l.name), ['My desk gradient', 'My sparks', 'Screen ambience']);
    assert.equal(scenes[LS].over_linked, false);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the layer stack: add above and below, reorder, hide, remove, kept across a reload', async () => {
    const { api, puts, scenes } = service();
    const { page, problems, context } = await h.page({ width: 1920, height: 1200, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url, '#/devices/virtual%3Akeyboard', 'cd-devices-page .dv-stack [data-role="add-above"]');
    const rows = () => page.locator('cd-devices-page .dv-stack .list li').evaluateAll((all) => all.map((li) => `${li.querySelector('.item-title')?.textContent}${li.classList.contains('below') ? ' (below)' : ''}${li.classList.contains('disabled') ? ' (hidden)' : ''}`));
    /** Waits for the next save. @param {number} n */
    const saved = (n) => soon(() => puts.length >= n, `saved ${n} times: ${puts.length}`);
    assert.deepEqual(await rows(), ['Linked lighting'], 'linked: the linked lighting alone');

    await page.locator('cd-devices-page [data-role="add-above"]').click();
    await page.locator('.fxp-item[data-kind="rainbow_wave"] .fxp-main').click();
    await saved(1);
    await page.locator('cd-devices-page [data-role="add-below"]').click();
    await page.locator('.fxp-item[data-kind="solid"] .fxp-main').click();
    await saved(2);
    assert.deepEqual(await rows(), ['Rainbow wave', 'Linked lighting', 'Solid colour (below)'], 'top first');
    let s = scenes[KEYBOARD];
    assert.equal(s.over_linked, true);
    assert.deepEqual(s.layers.map((/** @type {any} */ l) => l.effect.type), ['rainbow_wave']);
    assert.deepEqual(s.below.map((/** @type {any} */ l) => l.effect.type), ['solid']);

    // Alt+Up on the linked lighting: Rainbow wave goes below it.
    await page.locator('cd-devices-page .dv-stack .list li.linked-row .item-main').focus();
    await page.keyboard.press('Alt+ArrowUp');
    await saved(3);
    assert.deepEqual(await rows(), ['Linked lighting', 'Rainbow wave (below)', 'Solid colour (below)']);
    s = scenes[KEYBOARD];
    assert.deepEqual(s.layers, []);
    assert.deepEqual(s.below.map((/** @type {any} */ l) => l.effect.type), ['solid', 'rainbow_wave'], 'bottom first');

    // Hide the solid colour.
    await page.locator('cd-devices-page .dv-stack .list li', { hasText: 'Solid colour' }).locator('[data-role="switch"]').click();
    await saved(4);
    assert.equal(scenes[KEYBOARD].below[0].enabled, false);
    assert.deepEqual(await rows(), ['Linked lighting', 'Rainbow wave (below)', 'Solid colour (below) (hidden)']);

    // Remove the rainbow wave.
    await page.locator('cd-devices-page .dv-stack .list li', { hasText: 'Rainbow wave' }).locator('[data-role="more"]').click();
    await page.getByRole('menuitem', { name: 'Delete' }).click();
    await saved(5);
    assert.deepEqual(scenes[KEYBOARD].below.map((/** @type {any} */ l) => l.effect.type), ['solid']);

    // The linked lighting can't be deleted: its menu only moves it.
    await page.locator('cd-devices-page .dv-stack .list li.linked-row [data-role="more"]').click();
    const items = await page.getByRole('menuitem').evaluateAll((all) => all.map((el) => el.textContent?.trim()));
    assert.deepEqual(items.map((t) => (t || '').replace(/\s+/g, ' ')).map((t) => t.split(' ').slice(0, 2).join(' ')), ['Move up', 'Move down']);
    await page.keyboard.press('Escape');

    await page.reload();
    await shows(page, 'devices');
    await page.waitForSelector('cd-devices-page .dv-stack .list li', { timeout: 8000 });
    await until(page, () => document.querySelectorAll('cd-devices-page .dv-stack .list li').length === 2);
    assert.deepEqual(await rows(), ['Linked lighting', 'Solid colour (below) (hidden)'], 'the service kept it');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device opens with what it shows and no more: its layers built once, no long list, its readings not read every second', async () => {
    // One of Candela's own drivers, as on a real PC.
    const own = device('hid:keys', 'Q6 HE 8K', 'keyboard', { source: 'hid', info: { id: 'hid:keys', kind: 'keyboard', name: 'Q6 HE 8K', driver: 'keychron', vendor: 'Keychron' }, zones: [zone('Keys', 108)] });
    const { api } = service([own]);
    // The device's own scene answers late: messages come before it.
    const scene = api['/api/devices/hid%3Akeys/scene'];
    api['/api/devices/hid%3Akeys/scene'] = async (/** @type {any} */ q) => { await new Promise((ok) => setTimeout(ok, 700)); return /** @type {any} */ (scene)(q); };
    api['/api/supported'] = [{ type: 'lighting', driver: 'keychron', name: 'Q6 HE 8K', vendor: 'Keychron', vid: null, pid: null, experimental: true }];
    const { page, problems, calls, context } = await h.page({ width: 1600, height: 1000, api });
    const live = await liveService(page);
    await page.addInitScript(() => {
      const w = /** @type {any} */ (window);
      w.stacks = 0;
      new MutationObserver((all) => {
        for (const m of all) for (const n of m.addedNodes) if (n instanceof Element && n.matches('.dv-stack')) w.stacks++;
      }).observe(document, { subtree: true, childList: true });
    });
    const asked = (/** @type {string} */ path) => calls.filter((c) => c.path === path).length;
    await open(page, h.url, '#/devices/hid%3Akeys/lighting', 'cd-devices-page [data-part="lighting-main"]');
    for (let i = 0; i < 3; i++) {
      live.send({ type: 'status', fps: 60 - i, devices: [{ id: 'hid:keys', status: { state: 'running', health: 'connected', error: null, fps_avg: 60 - i } }] });
      await page.waitForTimeout(100);
    }
    await page.waitForSelector('cd-devices-page .dv-stack .list li', { timeout: 8000 });
    const before = asked('/api/signals');
    await page.waitForTimeout(3300);
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).stacks), 1, 'the layers are built once');
    assert.ok(asked('/api/signals') - before <= 1, `nothing here shows a reading: asked ${asked('/api/signals') - before} times in 3 s`);
    assert.equal(asked('/api/modules'), 0, 'a device of its own says a module is on');
    assert.equal(asked('/api/supported'), 0, 'only About shows what is experimental');
    // About reads the drivers' list, once.
    await page.locator(TABS, { hasText: 'About' }).click();
    await page.locator('cd-device-about cd-badge', { hasText: 'Experimental' }).waitFor({ timeout: 8000 });
    assert.equal(asked('/api/supported'), 1);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
