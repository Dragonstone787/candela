// The Cooling page (docs/develop/website.md, "The pages") in the whole website: its tabs
// and addresses (#/cooling, #/cooling/<device>/<channel>, #/cooling/curves,
// #/cooling/safety), the profile strip, the board of fans and pumps (a row per
// channel with its mode, changed in place, and what it runs on), a row opening
// in place one at a time, unsaved curve edits asked about before another opens,
// the shared curves with the fans that follow them, Safety in a dialog that
// saves each value, and a device's Fans tab with only that device's rows.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, unnamedControls, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const POINTS = [[40, 35], [60, 45], [75, 70], [85, 100]];

/** A channel of `GET /api/fans`. @param {string} device @param {string} channel @param {string} name @param {Record<string, unknown>} [config] */
const channel = (device, channel, name, config = {}) => ({
  device, channel, name, device_name: device === 'virtual:hub' ? 'UNI HUB SL-INF' : 'Galahad II LCD',
  kind: channel === 'pump' ? 'pump' : 'fan', rpm: channel === 'pump' ? 2480 : 820, duty: 40, state: 'ok', has_rpm: true, fans: 3, temp: 45,
  limits: { min_duty: 10, max_duty: 100, can_stop: false, can_hand_back: true },
  config: { mode: 'curve', curve: null, sensor: 'gpu.temp', sensors: ['gpu.temp'], combine: 'max', points: POINTS, smooth: true, response_s: 2, hysteresis: 2, preset: 'balanced', ...config },
});

/** The safety settings, as the service keeps them. */
const SAFETY = { enabled: true, cpu_critical: 95, gpu_critical: 90, coolant_critical: 60, hysteresis: 5, game_cpu_temp: 80, active: false, reason: null };

/** A pretend PC: a fan hub with three ports (two on a shared curve), an AIO's pump and fans; `safetyPuts` lists what Safety sent. */
function cooling({ port1 = {} } = {}) {
  /** @type {any[]} */
  const safetyPuts = [];
  /** How often the fans were read, what Port 1 and the hub's zone were sent, and the GPU's temperature from now on. */
  const counted = {
    n: 0,
    reads: () => counted.n,
    /** @type {any[]} */ puts: [],
    /** @type {any[]} */ resizes: [],
    gpu: (/** @type {number} */ v) => { fans.sensors[0].value = v; for (const c of fans.channels.slice(0, 3)) c.temp = v; },
  };
  const zones = [{ name: 'All', led_count: 20, resizable: [1, 60] }];
  const fans = {
    channels: [
      channel('virtual:hub', 'port1', 'Port 1', port1),
      channel('virtual:hub', 'port2', 'Port 2', { curve: 'c1' }),
      channel('virtual:hub', 'port3', 'Port 3', { curve: 'c1' }),
      channel('virtual:aio', 'pump', 'Pump', { mode: 'preset', preset: 'balanced', sensor: 'aio.coolant_temp', sensors: ['aio.coolant_temp'] }),
      { ...channel('virtual:aio', 'fans', 'Fans', { mode: 'hardware' }), duty: null },
    ],
    curves: [{ id: 'c1', name: 'Case intake', points: [[30, 30], [50, 45], [70, 80], [85, 100]], sensors: ['gpu.temp'], combine: 'max', smooth: true, response_s: 2, hysteresis: 2,
      channels: [{ device: 'virtual:hub', channel: 'port2' }, { device: 'virtual:hub', channel: 'port3' }] }],
    presets: ['quiet', 'balanced', 'performance'].flatMap((id) => ['fan', 'pump'].map((kind) => ({ id, kind, name: id[0].toUpperCase() + id.slice(1), points: POINTS, sensor: 'cpu.temp', description: '' }))),
    safety: SAFETY,
    sensors: [{ id: 'gpu.temp', name: 'GPU', unit: '°C', value: 45 }, { id: 'aio.coolant_temp', name: 'AIO coolant', unit: '°C', value: 31 }],
  };
  const device = (/** @type {string} */ id, /** @type {string} */ name) => ({ id, name, linked: true, enabled: true, in_engine: true, info: { id, kind: 'fan', name, driver: 'virtual' }, zones: id === 'virtual:hub' ? zones : [{ name: 'All', led_count: 20 }] });
  const api = pretend({
    '/api/fans': () => { counted.n++; return fans; },
    '/api/fans/virtual%3Ahub/port1': (/** @type {{ body: any }} */ { body }) => {
      counted.puts.push(body);
      Object.assign(fans.channels[0].config, body);
      return {};
    },
    '/api/devices/virtual%3Ahub/zones/0': (/** @type {{ body: any }} */ { body }) => {
      counted.resizes.push(body);
      zones[0].led_count = body.led_count;
      return { zones };
    },
    '/api/fans/safety': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PUT') { safetyPuts.push(body); Object.assign(SAFETY, body); }
      return SAFETY;
    },
    '/api/history': { from: 0, to: 0, step_s: 2, t: [], readings: [] },
    '/api/devices': [device('virtual:hub', 'UNI HUB SL-INF'), device('virtual:aio', 'Galahad II LCD')],
    '/api/layout': { canvas: [100, 100], devices: [{ id: 'virtual:hub', led_start: 0 }, { id: 'virtual:aio', led_start: 20 }] },
  });
  return { api, safetyPuts, counted, fans: /** @type {{ channels: any[], curves: any[] }} */ (fans) };
}

/** The open row, the settings shown, the panels open, and how much wider than the window the page is. @param {import('playwright-core').Page} page */
const opened = (page) => page.evaluate(() => ({
  hash: location.hash,
  open: [...document.querySelectorAll('cd-cooling-fans cd-channel-row[open]')].map((r) => r.getAttribute('heading')),
  panels: document.querySelectorAll('cd-cooling-fans .cool-panel').length,
  settings: document.querySelector('cd-cooling-fans .cool-slot [aria-label$=" settings"]')?.getAttribute('aria-label') || '',
  over: document.documentElement.scrollWidth - innerWidth,
}));

/** Each row: its name, the mode shown in it, and what it runs on, as read. @param {import('playwright-core').Page} page */
const rows = (page) => page.locator('cd-cooling-fans cd-channel-row').evaluateAll((rs) => rs.map((r) => ({
  name: r.getAttribute('heading'),
  mode: /** @type {any} */ (r.querySelector('cd-select[data-role="mode"]'))?.value ?? r.querySelector('.cool-mode-text')?.textContent?.trim(),
  runs: /** @type {HTMLElement} */ (r.querySelector('.kit-ch-follows'))?.innerText.replace(/\s+/g, ' ').trim(),
})));

/** A row's name button, which opens and closes it. @param {import('playwright-core').Page} page @param {string} name */
const rowButton = (page, name) => page.locator(`cd-channel-row[heading="${name}"] button.kit-ch-name`);

/** Waits for the settings of `name` to show. @param {import('playwright-core').Page} page @param {string} name */
const settingsOf = (page, name) => page.waitForFunction((n) => document.querySelector('cd-cooling-fans .cool-slot [aria-label$=" settings"]')?.getAttribute('aria-label') === `${n} settings`, name);

describe('Cooling', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('settings from a file: named until they are kept, with one press', async () => {
    const { api, fans } = cooling();
    const safety = { ...SAFETY, unkept: true };
    Object.assign(fans, { safety });
    fans.channels[0].unkept = true;
    fans.channels[3].unkept = true;
    let fail = true;
    api['/api/fans/imported/keep'] = (/** @type {{ method: string }} */ { method }) => {
      if (method !== 'POST' || fail) return reply(500, { error: 'the disk is full' });
      for (const c of fans.channels) c.unkept = false;
      safety.unkept = false;
      return { ok: true, channels: 2, safety: true };
    };
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    const line = page.locator('[data-role="fans-unkept"]');
    await line.waitFor();
    assert.match(await line.innerText(), /^From a file, not kept yet: Port 1, Pump, and Safety/);
    assert.match(await line.locator('cd-help').evaluate((x) => /** @type {any} */ (x).text), /at least as fast as Balanced/);
    assert.equal((await opened(page)).over, 0);
    const keep = line.getByRole('button', { name: 'Keep' });
    await keep.click();
    await until(page, () => /disk is full/.test(document.querySelector('cd-toast')?.textContent || ''));
    assert.equal(await line.count(), 1, 'still there');
    fail = false;
    await keep.click();
    await line.waitFor({ state: 'detached' });
    assert.deepEqual(real(problems).filter((p) => !/500/.test(p)), []);
    await context.close();
  });

  test('wide: two tabs, the profile strip, and a row per channel with its mode and what it runs on', async () => {
    const { api } = cooling();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    await page.waitForSelector('cd-cooling-fans cd-channel-row');
    const tabs = await page.locator('cd-tabs a').evaluateAll((as) => as.map((a) => [a.textContent?.trim(), a.getAttribute('href')]));
    assert.deepEqual(tabs, [['Fans and pumps', '#/cooling'], ['Curves', '#/cooling/curves']]);
    const o = await opened(page);
    assert.equal(o.hash, '#/cooling', 'nothing opens by itself');
    assert.deepEqual(o.open, []);
    assert.equal(o.panels, 0);
    assert.equal(o.over, 0, 'no page wider than the window');
    // The strip: the cooling profile, the temperatures, Safety as one button.
    assert.equal(await page.locator('.cool-strip [data-role="cooling-profile"] cd-segmented').count(), 1);
    // Custom says only what runs, no sentence.
    assert.match(await page.locator('[data-role="profile-now"]').innerText(), /^3 on curves, 1 on a preset,? and 1 handed back$/);
    assert.match(await page.locator('.cool-temps').innerText(), /GPU\s*45(\.0)?\s*°C/);
    assert.match(await page.locator('[data-role="safety"]').innerText(), /Safety on/);
    // Grouped by device, each name a link to its page.
    const groups = await page.locator('cd-cooling-fans .cool-group-head a').evaluateAll((as) => as.map((a) => a.getAttribute('href')));
    assert.deepEqual(groups, ['#/devices/virtual%3Ahub/fans', '#/devices/virtual%3Aaio/fans']);
    const shown = await rows(page);
    assert.deepEqual(shown.map((r) => [r.name, r.mode]), [['Port 1', 'curve'], ['Port 2', 'curve'], ['Port 3', 'curve'], ['Pump', 'preset'], ['Fans', 'hardware']]);
    assert.match(shown[0].runs, /^Own curve GPU 45\.0 °C$/);
    assert.match(shown[1].runs, /^Case intake GPU 45\.0 °C$/);
    assert.match(shown[3].runs, /^Balanced preset AIO coolant 45\.0 °C$/);
    assert.equal(await page.locator('cd-channel-row[heading="Port 2"] a.cool-curve-link').getAttribute('href'), '#/cooling/curves/c1');
    // The rows' short texts fit.
    const cut = await page.locator('cd-channel-row .kit-ch-desc, cd-channel-row .kit-ch-heading').evaluateAll((els) => els.filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent));
    assert.deepEqual(cut, []);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a preset whose own curve follows the coolant shows the CPU it runs on, and offers no coolant', async () => {
    const { api, fans } = cooling();
    Object.assign(fans.channels[3], { preset_sensors: ['cpu.temp'], temp: 61 });
    Object.assign(/** @type {any} */ (fans).sensors[1], { presets: false });
    /** @type {any} */ (fans).sensors.push({ id: 'cpu.temp', name: 'CPU', unit: '°C', value: 61, presets: true });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    await page.waitForSelector('cd-cooling-fans cd-channel-row');
    assert.match((await rows(page))[3].runs, /^Balanced preset CPU 61\.0 °C$/);
    await rowButton(page, 'Pump').click();
    await settingsOf(page, 'Pump');
    const sel = page.locator('cd-cooling-fans .cool-panel select[aria-label="Sensor"]');
    assert.equal(await sel.inputValue(), 'cpu.temp');
    const offered = await page.locator('cd-cooling-fans .cool-panel select').evaluateAll((ss) => ss.flatMap((s) => [...s.querySelectorAll('option')].map((o) => o.value)));
    assert.ok(!offered.includes('aio.coolant_temp'), offered.join());
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a row opens in place, one at a time, and closes again; its address works', async () => {
    const { api } = cooling();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    await rowButton(page, 'Port 1').click();
    await page.waitForFunction(() => location.hash === '#/cooling/virtual%3Ahub/port1');
    await settingsOf(page, 'Port 1');
    let o = await opened(page);
    assert.deepEqual(o.open, ['Port 1']);
    assert.equal(o.panels, 1);
    assert.equal(await rowButton(page, 'Port 1').getAttribute('aria-expanded'), 'true');
    // One graph of speed and temperature, and the curve with its live point.
    assert.equal(await page.locator('cd-cooling-fans .cool-panel cd-graph').count(), 1);
    assert.ok(((await page.locator('cd-cooling-fans .cool-slot .curve svg.curve-svg').boundingBox())?.height ?? 0) >= 200, 'the curve drawn large');
    assert.equal(await page.locator('cd-cooling-fans .cool-panel .fan-mode-head').count(), 0, 'the mode is the row’s');
    // Another row: that one opens, this one closes.
    await rowButton(page, 'Port 2').click();
    await page.waitForFunction(() => location.hash === '#/cooling/virtual%3Ahub/port2');
    await settingsOf(page, 'Port 2');
    o = await opened(page);
    assert.deepEqual(o.open, ['Port 2']);
    assert.equal(o.panels, 1);
    // The same row again closes it.
    await rowButton(page, 'Port 2').click();
    await page.waitForFunction(() => location.hash === '#/cooling');
    await page.waitForFunction(() => !document.querySelector('cd-cooling-fans .cool-panel'));
    assert.equal(await rowButton(page, 'Port 2').getAttribute('aria-expanded'), 'false');
    // By keyboard, and by its address.
    await rowButton(page, 'Pump').focus();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => location.hash === '#/cooling/virtual%3Aaio/pump');
    await settingsOf(page, 'Pump');
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port3`);
    await settingsOf(page, 'Port 3');
    assert.deepEqual((await opened(page)).open, ['Port 3']);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a channel left alone offers the presets, and explains itself behind its "?"', async () => {
    const { api, counted } = cooling({ port1: { mode: 'unmanaged' } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await shows(page, 'cooling');
    await settingsOf(page, 'Port 1');
    const panel = page.locator('cd-cooling-fans .cool-panel');
    assert.doesNotMatch(await panel.innerText(), /Candela doesn’t touch this channel/);
    assert.match(await panel.locator('.fan-idle-ask').innerText(), /^Start from a preset/);
    await panel.getByRole('button', { name: 'About the modes' }).click();
    assert.match(await page.locator('.tip .tip-body').innerText(), /Candela doesn’t touch this channel/);
    await page.keyboard.press('Escape');
    const quick = page.locator('cd-cooling-fans .cool-panel [data-role="quick-quiet"]');
    assert.equal(await quick.count(), 1);
    await quick.click();
    await assertSoon(() => counted.puts.some((b) => b.mode === 'preset' && b.preset === 'quiet'), 'the preset went to the service');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('without a temperature a preset asks first: it would run at the speed for a lost sensor', async () => {
    const { api, counted } = cooling({ port1: { mode: 'unmanaged', sensor: 'cpu.temp', sensors: ['cpu.temp'], fallback_duty: 100 } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    const mode = page.locator('cd-channel-row[heading="Port 1"] cd-select[data-role="mode"] select');
    const dialog = page.locator('dialog[open]');
    await mode.selectOption('preset');
    assert.match(await dialog.innerText(), /Candela gets no temperature for Port 1, so with a preset it runs at 100 %\./);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-channel-row[heading="Port 1"] cd-select[data-role="mode"]'))?.value === 'unmanaged');
    assert.deepEqual(counted.puts, [], 'nothing was sent');
    // The profile for every fan says it too, then asks about the ones it takes over.
    await page.locator('[data-role="cooling-profile"] input[value="quiet"]').click();
    assert.match(await dialog.innerText(), /no temperature for Port 1/);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'detached' });
    assert.deepEqual(counted.puts, [], 'nothing was sent');
    await mode.selectOption('preset');
    await dialog.getByRole('button', { name: 'Use the preset' }).click();
    await assertSoon(() => counted.puts.some((b) => b.mode === 'preset'), 'the preset went to the service');
    // A fan whose sensor has a value is changed without a word.
    await page.locator('cd-channel-row[heading="Port 2"] cd-select[data-role="mode"] select').selectOption('preset');
    await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
    assert.equal(await dialog.count(), 0);
    assert.deepEqual(real(problems).filter((p) => !/port2/.test(p)), []);
    await context.close();
  });

  test('Custom after a profile asks the service to bring back what each fan ran before', async () => {
    const { api, fans } = cooling();
    for (const c of fans.channels) Object.assign(c.config, { mode: 'preset', preset: 'quiet' });
    /** @type {any[]} */
    const asked = [];
    api['/api/quick'] = (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'POST') asked.push(body);
      return { done: 'Cooling: Custom' };
    };
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    await until(page, () => /** @type {any} */ (document.querySelector('[data-role="cooling-profile"] cd-segmented'))?.value === 'quiet');
    await page.locator('[data-role="cooling-profile"] input[value="custom"]').click();
    await until(page, () => /own settings/.test(document.querySelector('cd-toast')?.textContent || ''));
    assert.deepEqual(asked, [{ action: 'cooling', preset: 'custom' }]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a mode changes in place, from the row, without opening it', async () => {
    const { api, counted } = cooling();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    await page.locator('cd-channel-row[heading="Port 1"] cd-select[data-role="mode"] select').selectOption('fixed');
    await assertSoon(() => counted.puts.some((b) => b.mode === 'fixed'), 'the new mode went to the service');
    assert.equal(counted.puts[0].mode, 'fixed');
    const o = await opened(page);
    assert.equal(o.hash, '#/cooling');
    assert.deepEqual(o.open, []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a right click on a row shows its menu: open, its modes, the curve it follows, its device; a mode chosen there is sent', async () => {
    const { api, counted } = cooling();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    await page.waitForSelector('cd-cooling-fans cd-channel-row');
    const menu = () => page.evaluate(() => {
      const panel = document.querySelector('cd-context-menu [role="menu"]:popover-open');
      return panel ? { name: panel.getAttribute('aria-label'), items: [...panel.querySelectorAll('.kit-menu-item')].map((el) => `${el.textContent?.trim()}${el.getAttribute('aria-checked') === 'true' ? ' ✓' : ''}`) } : null;
    });
    await page.click('cd-channel-row[heading="Port 2"] .kit-ch-heading', { button: 'right' });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    assert.deepEqual(await menu(), { name: 'Menu for Port 2', items: ['Open', 'Leave alone', 'Preset', 'Fixed', 'Curve ✓', 'Hardware', 'Open the curve “Case intake”', 'Open the device'] });
    await page.keyboard.press('Escape');
    await page.click('cd-channel-row[heading="Port 1"] .kit-ch-heading', { button: 'right' });
    await page.waitForFunction(() => document.querySelector('cd-context-menu [role="menu"]:popover-open')?.getAttribute('aria-label') === 'Menu for Port 1');
    assert.ok(!(await menu())?.items.some((i) => i.startsWith('Open the curve')), 'its own curve: no shared curve to open');
    await page.click('cd-context-menu .kit-menu-item:has-text("Fixed")');
    await assertSoon(() => counted.puts.some((b) => b.mode === 'fixed'), 'the mode went to the service');
    assert.deepEqual((await opened(page)).open, [], 'the row stays closed');
    // Open, from the menu.
    await page.click('cd-channel-row[heading="Pump"] .kit-ch-heading', { button: 'right' });
    await page.click('cd-context-menu [role="menu"]:popover-open .kit-menu-item:has-text("Open")');
    await page.waitForFunction(() => location.hash === '#/cooling/virtual%3Aaio/pump');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a right click on a curve: Open, and Delete…, asked first', async () => {
    const { api } = cooling();
    /** @type {string[]} */
    const deleted = [];
    api['DELETE /api/fans/curves/c1'] = () => { deleted.push('c1'); return {}; };
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/curves`);
    await shows(page, 'cooling');
    await page.waitForFunction(() => location.hash === '#/cooling/curves/c1');
    await page.click('cd-item[data-role="curve-c1"]', { button: 'right' });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    const items = await page.locator('cd-context-menu [role="menu"]:popover-open :is(.kit-menu-item, .kit-menu-sep)').evaluateAll((els) => els.map((el) => (el.matches('.kit-menu-sep') ? '—' : `${el.textContent?.trim()}${el.matches('.danger') ? ' (danger)' : ''}`)));
    assert.deepEqual(items, ['Open', '—', 'Delete… (danger)']);
    assert.equal(await page.getAttribute('cd-context-menu [role="menu"]:popover-open', 'aria-label'), 'Menu for Case intake');
    await page.click('cd-context-menu .kit-menu-item:has-text("Delete")');
    const dialog = page.locator('dialog[open]');
    await dialog.waitFor();
    assert.match(await dialog.textContent() || '', /Case intake/);
    await dialog.getByRole('button', { name: 'Delete' }).click();
    await assertSoon(() => deleted.length === 1, 'deleted once asked');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('an unsaved curve is asked about before another channel opens', async () => {
    const { api } = cooling();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await shows(page, 'cooling');
    const dot = page.locator('cd-cooling-fans .cool-slot svg [tabindex="0"]').first();
    await dot.focus();
    await page.keyboard.press('ArrowUp');
    await rowButton(page, 'Port 3').click();
    const dialog = page.locator('dialog[open]');
    await dialog.waitFor();
    assert.match(await dialog.textContent() || '', /curve of Port 1/);
    await dialog.getByRole('button', { name: 'Stay' }).click();
    await page.waitForFunction(() => !document.querySelector('dialog[open]'));
    let o = await opened(page);
    assert.equal(o.hash, '#/cooling/virtual%3Ahub/port1', 'Stay keeps the channel and its edit');
    assert.equal(o.settings, 'Port 1 settings');
    await rowButton(page, 'Port 3').click();
    await dialog.waitFor();
    await dialog.getByRole('button', { name: 'Leave' }).click();
    await settingsOf(page, 'Port 3');
    o = await opened(page);
    assert.equal(o.hash, '#/cooling/virtual%3Ahub/port3');
    assert.equal(await page.locator('dialog[open]').count(), 0, 'asked once');
    assert.deepEqual(await page.evaluate(async () => (await import('/js/core.js')).unsavedWork(null)), [], 'the edit went with the channel');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('another sensor for a fan’s own curve draws its chart again, with its name and unit', async () => {
    const { api, fans } = cooling();
    /** @type {any} */ (fans).sensors.push({ id: 'gpu.power', name: 'GPU power', unit: 'W', value: 30 });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await shows(page, 'cooling');
    const title = page.locator('cd-cooling-fans .curve-panel svg .c-title');
    await until(page, () => /GPU, °C/.test(document.querySelector('cd-cooling-fans .curve-panel svg .c-title')?.textContent || ''));
    await page.locator('cd-cooling-fans .curve-top select').first().selectOption('gpu.power');
    await until(page, () => document.querySelector('cd-cooling-fans .curve-panel svg .c-title')?.textContent === 'GPU power, W');
    assert.equal(await title.count(), 1, 'one chart');
    assert.equal(await page.locator('cd-cooling-fans .curve-bottom .unit').nth(1).textContent(), 'W', 'the hysteresis in watts');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a curve on watts spans the reading’s usual range, or the day’s highest, not what it draws now', async () => {
    const { api, fans } = cooling();
    /** @type {any} */ (fans).sensors.push({ id: 'gpu.power', name: 'GPU power', unit: 'W', value: 30, range: [0, 600] },
      { id: 'sensor:calc/pump', name: 'Pump power', unit: 'W', value: 3 });
    /** @type {any} */ (api)['/api/history'] = (/** @type {{ query: URLSearchParams }} */ { query }) => (query?.get('readings') === 'sensor:calc/pump'
      ? { from: 0, to: 0, step_s: 600, t: [0, 600], readings: [{ name: 'sensor:calc/pump', min: [2, 2], avg: [3, 3], max: [4, 180] }] }
      : { from: 0, to: 0, step_s: 2, t: [], readings: [] });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await shows(page, 'cooling');
    const last = () => page.evaluate(() => [...document.querySelectorAll('cd-cooling-fans .curve-panel svg .c-axis:not(.c-title)')]
      .map((t) => t.textContent || '').filter((t) => !t.endsWith('%')).at(-1));
    const pick = page.locator('cd-cooling-fans .curve-top select').first();
    await pick.waitFor();
    await pick.selectOption('gpu.power');
    await until(page, () => document.querySelector('cd-cooling-fans .curve-panel svg .c-title')?.textContent === 'GPU power, W');
    assert.equal(await last(), '600', 'a graphics card draws up to 600 W');
    await pick.selectOption('sensor:calc/pump');
    await until(page, () => [...document.querySelectorAll('cd-cooling-fans .curve-panel svg .c-axis')].some((t) => t.textContent === '200'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the ten minutes of a curve on the hottest of two sensors come from the history of both', async () => {
    const { api } = cooling({ port1: { sensors: ['gpu.temp', 'aio.coolant_temp'], combine: 'max' } });
    /** @type {any} */ (api)['/api/history'] = () => {
      const now = Date.now();
      const t = [now - 6000, now - 4000, now - 2000];
      return { from: t[0], to: now, step_s: 2, t, latest_ms: now, readings: [
        { name: 'gpu.temp', v: [40, null, 50] }, { name: 'aio.coolant_temp', v: [45, 31, 30] }] };
    };
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await shows(page, 'cooling');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-graph.cool-trend'))?.series?.[1]?.data?.count >= 3);
    const past = await page.evaluate(() => { const d = /** @type {any} */ (document.querySelector('cd-graph.cool-trend')).series[1].data; return [0, 1, 2].map((k) => d.at(k)); });
    assert.deepEqual(past, [45, 31, 50], 'the hottest of both at each step');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a controller that isn’t there: Reconnect, and Forget, asked first with its fans named', async () => {
    const { api, fans } = cooling();
    /** @type {any} */ (fans).missing = [{ device: 'test:gone', device_name: 'Old hub', error: null,
      channels: [{ channel: 'port1', label: 'Front', managed: true }, { channel: 'port2', label: null, managed: false }] }];
    /** @type {string[]} */
    const deleted = [];
    /** @type {any} */ (api)['/api/fans/test%3Agone'] = (/** @type {{ method: string }} */ { method }) => {
      deleted.push(method);
      /** @type {any} */ (fans).missing = [];
      return { ok: true };
    };
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    const group = page.locator('cd-cooling-fans section[data-role="absent"]');
    await group.waitFor();
    assert.match(await group.innerText(), /Old hub[\s\S]*Not found[\s\S]*Front[\s\S]*port2/);
    await group.locator('cd-button[data-role="absent-forget"]').click();
    const dialog = page.locator('dialog[open]');
    await dialog.waitFor();
    assert.match(await dialog.innerText(), /Forget Old hub\?[\s\S]*Front and port2/);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'detached' });
    assert.deepEqual(deleted, [], 'nothing without a yes');
    await group.locator('cd-button[data-role="absent-forget"]').click();
    await dialog.getByRole('button', { name: 'Forget' }).click();
    await group.waitFor({ state: 'detached' });
    assert.deepEqual(deleted, ['DELETE']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a speed typed for one point stays with it when the next point is pressed', async () => {
    const { api } = cooling();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await shows(page, 'cooling');
    const dots = page.locator('cd-cooling-fans .cool-slot svg .c-pt[data-i]');
    await dots.first().waitFor();
    const centre = async (/** @type {number} */ i) => { const b = /** @type {any} */ (await dots.nth(i).boundingBox()); return [b.x + b.width / 2, b.y + b.height / 2]; };
    await page.mouse.click(...await centre(0));
    await page.getByLabel('Speed of the selected point').fill('20');
    const [x, y] = await centre(3);
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.up();
    assert.deepEqual(await dots.evaluateAll((ds) => ds.map((d) => Number(d.getAttribute('aria-valuenow')))), [20, 45, 70, 100]);
    assert.equal(await page.getByLabel('Speed of the selected point').inputValue(), '100', 'the field shows the point pressed');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('on a wide window an open row’s graph and curve stop where a device’s settings do', async () => {
    const { api } = cooling();
    const { page, problems, context } = await h.page({ width: 5120, height: 1440, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await shows(page, 'cooling');
    await page.locator('cd-cooling-fans .cool-slot svg.curve-svg').waitFor();
    const widths = await page.locator('cd-cooling-fans .cool-panel > *, cd-cooling-fans .cool-slot svg.curve-svg').evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().width)));
    assert.ok(widths.length >= 3 && widths.every((w) => w > 400 && w <= 1280), widths.join(' '));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: the strip and the board fit, and a row opens below its head', async () => {
    const { api } = cooling();
    const { page, problems, context } = await h.page({ width: 390, height: 844, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    await page.waitForSelector('cd-channel-row');
    let o = await opened(page);
    assert.equal(o.hash, '#/cooling', 'nothing opens by itself');
    assert.equal(o.over, 0);
    assert.equal(await page.locator('[data-role="cooling-profile"]').isVisible(), true);
    await rowButton(page, 'Pump').click();
    await settingsOf(page, 'Pump');
    o = await opened(page);
    assert.equal(o.hash, '#/cooling/virtual%3Aaio/pump');
    assert.equal(o.over, 0);
    // A preset: its curve, read-only, with the live point.
    assert.equal(await page.locator('cd-cooling-fans .cool-slot .curve.read-only').count(), 1);
    await page.waitForTimeout(600);
    const top = await page.locator('cd-channel-row[heading="Pump"]').evaluate((r) => r.getBoundingClientRect().top - (document.querySelector('cd-top-bar')?.getBoundingClientRect().bottom ?? 0));
    assert.ok(top >= 0, `the open row's head is below the top bar (${top})`);
    await rowButton(page, 'Pump').click();
    await page.waitForFunction(() => location.hash === '#/cooling');
    assert.equal((await opened(page)).over, 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('360 px in German: every profile choice shows whole, a row shows its speed and duty, a point’s buttons stay by its numbers', async () => {
    const { api } = cooling();
    const { page, problems, context } = await h.page({ width: 360, height: 780, api, language: 'de-DE' });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    await page.waitForSelector('cd-channel-row');
    assert.equal((await opened(page)).over, 0);
    const cut = await page.evaluate(() => {
      const seg = /** @type {HTMLElement} */ (document.querySelector('[data-role="cooling-profile"] cd-segmented .seg'));
      const box = seg.getBoundingClientRect();
      return [...seg.querySelectorAll('label')].filter((l) => {
        const r = l.getBoundingClientRect();
        const text = /** @type {HTMLElement} */ (l.querySelector('.seg-text'));
        return r.left < box.left - 1 || r.right > box.right + 1 || text.scrollWidth > text.clientWidth + 1;
      }).length;
    });
    assert.equal(cut, 0, 'no choice off to the side or cut');
    const row = await page.locator('cd-channel-row[heading="Port 1"] .kit-ch-rpm').innerText();
    assert.match(row.replace(/\s+/g, ' '), /820 rpm · .*40 %/);
    await rowButton(page, 'Port 1').click();
    await settingsOf(page, 'Port 1');
    const tops = await page.evaluate(() => {
      const f = document.querySelector('cd-cooling-fans .cool-slot .curve-fields');
      const speed = f?.querySelector('.curve-field-group:last-child input')?.getBoundingClientRect();
      const del = f?.querySelector('.curve-field-group:last-child button:last-child')?.getBoundingClientRect();
      return speed && del ? Math.abs(speed.top - del.top) : -1;
    });
    assert.ok(tops >= 0 && tops < 8, `the delete button on the line of the speed (${tops})`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Curves: the shared curves, which fans follow each, the first open', async () => {
    const { api } = cooling();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/curves`);
    await shows(page, 'cooling');
    await page.waitForFunction(() => location.hash === '#/cooling/curves/c1');
    const item = page.locator('cd-item[data-role="curve-c1"]');
    assert.match(await item.textContent() || '', /Used by Port 2 and Port 3/);
    assert.equal(await item.getAttribute('selected'), '');
    assert.equal(await page.locator('[data-role="new-curve"]').count(), 1);
    await page.waitForSelector('cd-cooling-curves .shared-curve');
    // The open curve names its fans, each a way to its row.
    const users = await page.locator('[data-role="curve-users"] a').evaluateAll((as) => as.map((a) => [a.textContent?.trim(), a.getAttribute('href')]));
    assert.deepEqual(users, [['Port 2', '#/cooling/virtual%3Ahub/port2'], ['Port 3', '#/cooling/virtual%3Ahub/port3']]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a channel on several curves: each with what it asks for, the leading one first in the eye; one added and one dropped', async () => {
    const { api, counted, fans } = cooling({ port1: { curve: 'c1', curves: [] } });
    const curve2 = { id: 'c2', name: 'Coolant loop', points: POINTS, sensors: ['aio.coolant_temp'], combine: 'max', smooth: true, response_s: 2, hysteresis: 2, channels: [] };
    fans.curves.push(curve2);
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await settingsOf(page, 'Port 1');
    const add = page.locator('.cool-slot select[data-role="curve-add"]');
    assert.deepEqual(await add.locator('option').allInnerTexts(), ['+ Another curve', 'Coolant loop (AIO coolant)'], 'not the one it follows');
    fans.channels[0].curves = [{ curve: 'c1', duty: 41, temp: 45, lost: false }, { curve: 'c2', duty: 62, temp: 48.5, lost: false }];
    fans.channels[0].temp = 48.5;
    await add.selectOption('c2');
    const chip = page.locator('.cool-slot [data-curve="c2"]');
    await chip.waitFor();
    assert.deepEqual(counted.puts, [{ mode: 'curve', curves: ['c2'] }]);
    await page.waitForFunction(() => document.querySelector('.cool-slot [data-curve="c2"] b')?.textContent === '62 %');
    assert.equal(await page.locator('.cool-slot [data-role="curve-now"]').innerText(), '41 %');
    assert.equal(await chip.locator('b').getAttribute('title'), 'Asks for 62 % now, the most');
    // Its row names both, the reading is the leading one's.
    const row = (await rows(page))[0];
    assert.match(row.runs, /^Case intake \+ Coolant loop AIO coolant 48\.5 °C$/);
    assert.equal(await page.locator('cd-channel-row[heading="Port 1"] .cool-lead').innerText(), 'Coolant loop');
    // The second one taken as the first: it isn't followed twice.
    await page.locator('.cool-slot select[data-role="curve-choice"]').selectOption('c2');
    await page.waitForFunction(() => !document.querySelector('.cool-slot [data-curve]'));
    assert.deepEqual(counted.puts[1], { mode: 'curve', curve: 'c2', curves: null });
    await page.locator('.cool-slot select[data-role="curve-add"]').selectOption('c1');
    await page.locator('.cool-slot [data-curve="c1"] button').click();
    await page.waitForFunction(() => !document.querySelector('.cool-slot [data-curve]'));
    assert.deepEqual(counted.puts.slice(2), [{ mode: 'curve', curves: ['c1'] }, { mode: 'curve', curves: null }]);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a curve on two sensors that lost one says it follows the other, not the speed for a lost sensor', async () => {
    const { api, fans } = cooling({ port1: { sensors: ['gpu.temp', 'cpu.temp'], fallback_duty: 100 } });
    /** @type {any[]} */ (fans).sensors = [...(/** @type {any} */ (fans).sensors), { id: 'cpu.temp', name: 'CPU', unit: '°C', value: null }];
    fans.channels[0].state = 'degraded';
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await settingsOf(page, 'Port 1');
    const hint = page.locator('.cool-slot .sensor-hint');
    await hint.waitFor();
    assert.equal(await hint.innerText(), 'No value from CPU right now: the curve follows its other sensors meanwhile.');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a channel: what the running profile sets is a line in the open row and a choice in Advanced', async () => {
    const { api } = cooling();
    const fans = /** @type {any} */ (api['/api/fans'])();
    fans.channels[0].profile = { name: 'Gaming', lost: false, set: { mode: 'fixed', duty: 60 }, config: { ...fans.channels[0].config, mode: 'fixed', duty: 60 } };
    /** @type {any[]} */
    const profilePuts = [];
    api['/api/profiles/Gaming/settings'] = (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PUT') profilePuts.push(body);
      return { active: true, fans: { 'virtual:hub': { port1: { mode: 'fixed', duty: 60 } } }, gpu: {}, gpu_status: {} };
    };
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await shows(page, 'cooling');
    await page.waitForSelector('cd-cooling-fans .cool-slot .fan-detail');
    const text = await page.locator('cd-cooling-page').evaluate((el) => /** @type {HTMLElement} */ (el).innerText);
    assert.doesNotMatch(text, /Own settings/, 'one word per level');
    assert.match(text, /Custom/, 'the cooling profile says Custom when the channels differ');
    assert.match(await page.locator('cd-channel-row[heading="Port 1"] .cool-by').textContent() || '', /Set by profile “Gaming”/);
    // The line in the open row, and the choice behind Advanced.
    assert.match(await page.locator('cd-cooling-fans .fan-by-profile').textContent() || '', /Profile “Gaming” sets this channel while it runs: Fixed 60 %/);
    assert.equal(await page.locator('cd-cooling-fans .fan-adv').evaluate((d) => /** @type {HTMLDetailsElement} */ (d).open), false);
    await page.locator('[data-role="profile-show"]').click();
    assert.equal(await page.locator('cd-cooling-fans .fan-adv').evaluate((d) => /** @type {HTMLDetailsElement} */ (d).open), true, 'the button opens Advanced');
    const choice = page.locator('cd-cooling-fans .fan-adv [data-role="profile-choice"]');
    assert.equal(await choice.evaluate((el) => el === document.activeElement), true, 'at the choice');
    assert.equal(await choice.inputValue(), 'fixed');
    assert.equal(await choice.locator('option').first().textContent(), 'Same as the mode above');
    // Same as the mode above: the profile stops setting the channel (as "Own settings" did).
    await choice.selectOption('');
    await assertSoon(() => profilePuts.length > 0, 'the profile was changed');
    assert.deepEqual(profilePuts[0], { fans: {} });
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a pump its driver always leaves at full speed: When Candela stops is 100 % with no control; a fan without the mark has the choice', async () => {
    const { api, counted } = cooling();
    const fans = /** @type {any} */ (api['/api/fans'])();
    // A made-up cooler's pump with the mark, and a saved choice the service ignores for it.
    const pump = fans.channels[3];
    pump.limits = { ...pump.limits, left_at_full: true };
    Object.assign(pump.config, { on_exit: 'keep', exit_duty: 40 });
    /** @type {any[]} */
    const pumpPuts = [];
    api['/api/fans/virtual%3Aaio/pump'] = (/** @type {{ body: any }} */ { body }) => { pumpPuts.push(body); return {}; };
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    /** The open row's "When Candela stops": its value, its controls, and the "?". */
    const stopRow = async () => {
      const adv = page.locator('cd-cooling-fans .cool-slot .fan-adv');
      if (!(await adv.evaluate((d) => /** @type {HTMLDetailsElement} */ (d).open))) await adv.locator('summary').click();
      const row = adv.locator('.opt-line').filter({ has: page.locator('.lab', { hasText: /^When Candela stops$/ }) });
      return {
        rows: await row.count(),
        fixed: await row.locator('[data-role="exit-fixed"]').count() ? await row.locator('[data-role="exit-fixed"]').innerText() : null,
        unit: await row.locator('.unit').count() ? await row.locator('.unit').innerText() : null,
        controls: await row.locator('input, select, [role="radiogroup"]').count(),
        help: await row.locator('.info-tip').count(),
        line: await adv.locator('.fan-adv-line').innerText(),
      };
    };
    await page.goto(`${h.url}/#/cooling/virtual%3Aaio/pump`);
    await shows(page, 'cooling');
    await settingsOf(page, 'Pump');
    const marked = await stopRow();
    assert.deepEqual({ ...marked, line: undefined }, { rows: 1, fixed: '100', unit: '%', controls: 0, help: 1, line: undefined }, 'the value only, and a "?"');
    assert.match(marked.line, /when Candela stops: 100 %/, 'the summary says it as for other channels');
    await page.locator('cd-cooling-fans .cool-slot .fan-adv .opt-line').filter({ has: page.locator('[data-role="exit-fixed"]') }).locator('.info-tip').click();
    await until(page, () => /always leaves this channel at full speed when Candela stops/.test(document.querySelector('.tip-body')?.textContent || ''));
    await page.keyboard.press('Escape');
    // Port 1, a fan without the mark: the choice as before.
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await settingsOf(page, 'Port 1');
    const plain = await stopRow();
    assert.deepEqual({ rows: plain.rows, fixed: plain.fixed, help: plain.help }, { rows: 1, fixed: null, help: 0 });
    assert.equal(plain.controls, 5, 'Hand back, Keep speed, Set speed in a group, and the speed');
    assert.match(plain.line, /when Candela stops: hand back/);
    assert.deepEqual(pumpPuts, [], 'nothing was sent for the pump');
    assert.equal(counted.puts.length, 0);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Curves with none yet: an empty state across the page, with New curve', async () => {
    const { api } = cooling();
    const fans = /** @type {any} */ (api['/api/fans'])();
    fans.curves = [];
    for (const c of fans.channels) if (c.config.curve) c.config.curve = null;
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/curves`);
    await shows(page, 'cooling');
    const empty = page.locator('cd-cooling-curves > cd-empty');
    await empty.waitFor();
    const [box, page2] = await Promise.all([empty.boundingBox(), page.locator('cd-cooling-curves').boundingBox()]);
    assert.ok(box && page2 && box.width >= page2.width - 1, 'as wide as the page');
    await empty.locator('[data-role="new-curve"] a, [data-role="new-curve"] button').first().click();
    await page.waitForFunction(() => location.hash === '#/cooling/curves/new');
    await page.waitForSelector('cd-cooling-curves .shared-curve');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Safety: a dialog from the strip and from its old address, saving each value', async () => {
    const { api, safetyPuts } = cooling();
    const { page, problems, context } = await h.page({ width: 1280, height: 800, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/safety`);
    await shows(page, 'cooling');
    const dialog = page.locator('dialog[open]');
    await dialog.waitFor();
    assert.match(await dialog.innerText(), /Fan safety/);
    for (const role of ['enabled', 'cpu_critical', 'gpu_critical', 'coolant_critical', 'hysteresis', 'game_cpu_temp']) {
      assert.equal(await dialog.locator(`[data-role="safety-${role}"]`).count(), 1, role);
    }
    assert.equal(await page.locator('cd-cooling-fans cd-channel-row').count() > 0, true, 'the board behind it');
    const cpu = dialog.locator('[data-role="safety-cpu_critical"] input');
    await cpu.fill('92');
    await cpu.press('Enter');
    await assertSoon(() => safetyPuts.some((b) => b.cpu_critical === 92), 'the new limit went to the service');
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
    // Closed, the address is the page's.
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.querySelector('dialog[open]'));
    await page.waitForFunction(() => location.hash === '#/cooling');
    // The strip's button opens it again.
    await page.locator('[data-role="safety"]').click();
    await dialog.waitFor();
    assert.equal(await dialog.locator('[data-role="safety-enabled"]').count(), 1);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device’s Fans tab: the same rows, only its channels, no strip, no second page title', async () => {
    const { api } = cooling();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/virtual%3Ahub/fans`);
    await shows(page, 'devices');
    await page.waitForSelector('cd-cooling-fans cd-channel-row');
    const shown = await rows(page);
    assert.deepEqual(shown.map((r) => [r.name, r.mode]), [['Port 1', 'curve'], ['Port 2', 'curve'], ['Port 3', 'curve']]);
    assert.equal(await page.locator('h1').count(), 1);
    assert.equal(await page.locator('[data-role="cooling-profile"], .cool-strip').count(), 0);
    assert.equal(await page.locator('cd-cooling-fans .cool-group-head').count(), 0, 'no device heading on the device’s own page');
    // A row opens its channel here; the address stays the device's.
    await rowButton(page, 'Port 3').click();
    await settingsOf(page, 'Port 3');
    assert.equal(await page.evaluate(() => location.hash), '#/devices/virtual%3Ahub/fans');
    assert.deepEqual((await opened(page)).open, ['Port 3']);
    assert.equal((await opened(page)).over, 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the Cooling page reads the fans again every 2 s, and shows the new temperature', async () => {
    const { api, counted } = cooling();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling`);
    await shows(page, 'cooling');
    await page.waitForSelector('cd-cooling-fans cd-channel-row', { timeout: 8000 });
    const reads = counted.reads();
    counted.gpu(71);
    await page.waitForTimeout(5000);
    const n = counted.reads() - reads;
    assert.ok(n >= 2 && n <= 4, `GET /api/fans in 5 s: ${n}`);
    assert.match(await page.locator('cd-cooling-fans').evaluate((el) => /** @type {HTMLElement} */ (el).innerText), /71(\.0)?\s*°C/, 'the temperature the channel follows is the new one');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device’s Fans tab reads the fans every 2 s, not on every update of the page', async () => {
    const { api, counted } = cooling();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/virtual%3Ahub/fans`);
    await shows(page, 'devices');
    await page.waitForSelector('cd-cooling-fans cd-channel-row', { timeout: 8000 });
    const reads = counted.reads();
    await page.waitForTimeout(5000);
    const n = counted.reads() - reads;
    assert.ok(n >= 2 && n <= 4, `GET /api/fans in 5 s: ${n}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a fixed speed still waiting is sent before another mode, never after it', async () => {
    const { api, counted } = cooling({ port1: { mode: 'fixed', duty: 40 } });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/virtual%3Ahub/port1`);
    await shows(page, 'cooling');
    const range = page.locator('cd-cooling-fans .fan-detail input[type="range"]');
    await range.waitFor();
    await range.evaluate((el) => {
      /** @type {HTMLInputElement} */ (el).value = '41';
      el.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await page.locator('cd-channel-row[heading="Port 1"] cd-select[data-role="mode"] select').selectOption('preset');
    await assertSoon(() => counted.puts.some((b) => b.mode === 'preset'), 'the new mode went to the service');
    // Longer than the slider waits before it sends.
    await page.waitForTimeout(900);
    assert.deepEqual(counted.puts.map((b) => b.mode), ['fixed', 'preset']);
    assert.equal(counted.puts[0].duty, 41);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Safety: a value the service refuses goes back to the saved one', async () => {
    const { api } = cooling();
    api['PUT /api/fans/safety'] = () => reply(500, { error: 'no' });
    const { page, context } = await h.page({ width: 1280, height: 800, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/safety`);
    await shows(page, 'cooling');
    const gpu = page.locator('[data-role="safety-gpu_critical"] input');
    const saved = await gpu.inputValue();
    await gpu.fill('77');
    await gpu.press('Enter');
    await page.waitForFunction(() => document.querySelector('#setting-safety-gpu_critical')?.getAttribute('state') === 'failed');
    assert.equal(await gpu.inputValue(), saved);
    await context.close();
  });

  test('LED layout: a count being typed is neither sent nor lost while the page updates', async () => {
    const { api, counted } = cooling();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    const live = await liveService(page);
    await page.goto(`${h.url}/#/devices/virtual%3Ahub/layout`);
    await shows(page, 'devices');
    const count = page.locator('.zone-list .zl-count input');
    await count.waitFor();
    await count.fill('');
    await count.pressSequentially('4');
    // The page updates meanwhile, as on every status message.
    for (let i = 0; i < 4; i++) {
      await page.waitForTimeout(400);
      live.send({ type: 'status', status: { ...(/** @type {any} */ (api['/api/status']) ?? {}), fps: 30 + i } });
      await page.evaluate(() => document.querySelector('cd-devices-page, .page-devices > *')?.dispatchEvent(new Event('sums', { bubbles: true })));
    }
    assert.deepEqual(counted.resizes, [], 'nothing sent before Enter');
    assert.equal(await count.inputValue(), '4');
    await count.pressSequentially('0');
    await count.press('Enter');
    await assertSoon(() => counted.resizes.length > 0, 'the count went to the service');
    assert.deepEqual(counted.resizes, [{ led_count: 40 }]);
    await page.waitForFunction(() => /** @type {HTMLInputElement | null} */ (document.querySelector('.zone-list .zl-count input'))?.value === '40');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

/** Waits up to 4 s for `check` to hold. @param {() => boolean} check @param {string} what */
async function assertSoon(check, what) {
  const end = Date.now() + 4000;
  while (!check()) {
    if (Date.now() > end) assert.fail(what);
    await new Promise((ok) => setTimeout(ok, 50));
  }
}
