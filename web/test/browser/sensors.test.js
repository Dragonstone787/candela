// The Monitor page (js/pages/sensors*.js, #/monitor) in a browser, against a faked service:
// the overview's panels for each part with no setup, pins as tiles, panels hidden
// and brought back, one time span for every graph; all readings as a folded card
// for each part, the filter and the kinds' chips, readings of several sources
// with their sources, a graphics card's power from each source with the margin
// marked when too far, a connector's pins folded, update rates only when the
// service sends them, "Belongs to" and back, the lines of the last minute filled
// from the history; Calculated as rows with its editor, the alerts in a sheet
// with their addresses; the layout from a phone to 5120 px and 400 readings.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { packProblems, skipReason, start, unnamedControls, until } from './harness.js';
import { partsAnswer } from './fixtures.js';

const skip = await skipReason();

const PARTS = ['AMD Ryzen 9 7950X', 'NVIDIA GeForce RTX 4090', 'ASUS ROG CROSSHAIR X670E HERO', 'Generic Memory', 'Samsung SSD 990 PRO 2TB'];
const ROWS = 'cd-value-table tbody tr:not(.kit-vt-group)';
const GPU = '.mon-hw[data-part="gpu:pci-1-0-0"]';
const CPU = '.mon-hw[data-part="cpu"]';
const MENU = '[role="menu"]:popover-open';

/** The open context menu (kit/menu.js): its name and items. @param {import('playwright-core').Page} page */
async function contextMenu(page) {
  await page.waitForSelector(`cd-context-menu ${MENU}`);
  return page.evaluate((menu) => {
    const panel = document.querySelector(`cd-context-menu ${menu}`);
    return { name: panel?.getAttribute('aria-label'), items: [...(panel?.querySelectorAll('.kit-menu-item') ?? [])].map((el) => el.textContent?.trim()) };
  }, MENU);
}
/** Chooses an item of the open menu. @param {import('playwright-core').Page} page @param {string} label @param {number} [nth] */
async function choose(page, label, nth = 0) {
  await page.locator(`${MENU} .kit-menu-item`, { hasText: label }).nth(nth).click();
  await page.waitForFunction((menu) => !document.querySelector(menu), MENU);
}

/**
 * A faked service: readings by part that move at every answer, two calculated
 * sensors (one of them a reading), two alerts (one on), the history of two
 * logged readings. `state` changes what the sensors answer.
 * @param {{ size?: number, tooFar?: boolean, rates?: boolean }} [opts]
 */
function service({ size = 87, tooFar = false, rates = false } = {}) {
  let tick = 0;
  const state = { tooFar, rates, own: /** @type {string[]} */ ([]) };
  const calc = { id: 'dt', label: 'Loop delta-T', hardware: 'Calculated', kind: 'temperature', unit: '°C', value: 6.2, min: 5.5, max: 7, avg: 6.3,
    part: { key: 'calculated', name: 'Calculated', kind: 'calculated', source: 'Calculated', group: 'calc' } };
  const api = {
    '/api/sensors': () => {
      const a = partsAnswer(size, tick++, state);
      a.readings.push({ ...calc, id: 'calc/dt' });
      return a;
    },
    'PUT /api/sensors/parts': (/** @type {{ body: any }} */ { body }) => {
      state.own = body.part === 'own' ? [...state.own, body.group] : state.own.filter((g) => g !== body.group);
      return { ok: true, sensor_parts: Object.fromEntries(state.own.map((g) => [g, 'own'])) };
    },
    'POST /api/sensors/reset': {},
    '/api/quick': { sensors: [] },
    '/api/fans': { channels: [] },
    '/api/sensors/calculated': {
      sensors: [
        { id: 'dt', name: 'Loop delta-T', kind: 'difference', inputs: ['aio.coolant_temp', 'board.ambient'], unit: '°C', value: 6.2, signal: 'sensor:calc/dt' },
        { id: 'x', name: 'Broken', kind: 'max', inputs: ['sensor:c'], error: 'A sensor is gone', signal: 'sensor:calc/x' },
      ],
      limits: { sensors: 32 },
    },
    '/api/alerts': {
      alerts: [
        { id: 'a1', name: 'Coolant too warm', enabled: true, when: 'above', signal: 'aio.coolant_temp', limit: 40, for_s: 10, hysteresis: 2, notify: true, power: 'none', state: 'on', since_s: 75, value: 41.2, unit: '°C', text: 'Coolant at 41.2 °C' },
        { id: 'a2', name: 'Pump stops', enabled: false, when: 'stalled', channels: [], notify: true, power: 'none', countdown_s: 60, state: 'off' },
      ],
      log: [{ at_ms: Date.now() - 60000, name: 'Coolant too warm', what: 'started', text: 'Coolant at 41.2 °C' }],
      limits: { alerts: 32 },
    },
    'PUT /api/alerts/a1': {},
    '/api/signals': { signals: { 'aio.coolant_temp': 41.2, 'board.ambient': 35 } },
    '/api/games': { games: [] },
    '/api/history/readings': {
      readings: [
        { name: 'sensor:0/amd_ryzen_9_7950x/temperature/package', label: 'Package', unit: '°C', group: 'AMD Ryzen 9 7950X', default: false, logged: true, available: true, stored: true },
        { name: 'wireview.power', label: 'WireView power', unit: 'W', group: 'NVIDIA GeForce RTX 4090', default: true, logged: true, available: true, stored: true, from: ['0/wireview_pro_ii/power/12v_2x6'] },
      ],
      max_logged: 512, max_asked: 32,
    },
    '/api/history/events': { events: [], total: 0 },
    '/api/history': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      const names = String(query.get('readings')).split(',');
      const step = Number(query.get('step') || 60);
      const now = Math.floor(Date.now() / 1000) * 1000;
      const t = Array.from({ length: 30 }, (_, k) => now - (29 - k) * step * 1000);
      const logged = (/** @type {string} */ n) => n.endsWith('package') || n === 'wireview.power';
      const values = (/** @type {string} */ n) => (logged(n) ? t.map((_, k) => 50 + (k % 5)) : t.map(() => null));
      return {
        from: t[0], to: now, step_s: step, source: step < 60 ? 'seconds' : 'minutes', t, latest_ms: now,
        readings: names.map((n) => (step === 1 ? { name: n, label: n, unit: '', v: values(n) } : { name: n, label: n, unit: '', min: values(n), avg: values(n), max: values(n) })),
      };
    },
  };
  return { api, state };
}

describe('the Monitor page', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  for (const scheme of /** @type {const} */ (['light', 'dark'])) {
    test(`${scheme}: with no setup, a panel for each main part on top and a folded card for each part below; every control named`, async () => {
      const { page, problems, context } = await h.page({ width: 1600, scheme, api: service().api });
      await page.goto(`${h.url}/#/monitor`);
      await page.waitForSelector('.mon-panel[data-panel="memory"]');
      await page.waitForSelector('.mon-hw');
      const r = await page.evaluate(() => ({
        panels: [...document.querySelectorAll('.mon-panel')].map((c) => `${c.getAttribute('heading')}: ${c.getAttribute('hint')}`),
        figures: [...document.querySelectorAll('.mon-panel[data-panel="cpu"] .mon-fig-k')].map((f) => f.textContent?.trim()),
        cards: [...document.querySelectorAll('.mon-hw')].map((c) => `${c.getAttribute('heading')} ${c.hasAttribute('collapsed') ? 'folded' : 'open'}`),
        calc: document.querySelector('.mon-calc')?.getAttribute('heading'),
        foot: document.querySelector('.mon-foot')?.textContent?.replace(/\s+/g, ' ').trim(),
        title: document.title,
      }));
      assert.deepEqual(r.panels, ['Processor: AMD Ryzen 9 7950X', 'Graphics card: NVIDIA GeForce RTX 4090', 'Memory: Generic Memory', 'Power: Processor + graphics card', 'Events: ']);
      assert.deepEqual(r.figures, ['Temperature', 'Load', 'Power']);
      assert.deepEqual(r.cards, PARTS.map((p) => `${p} folded`));
      assert.equal(r.calc, 'Calculated');
      assert.match(String(r.foot), /^94 readings · 5 parts Sources: LibreHardwareMonitor 87, WireView Pro II 6, ASUS Power Detector\+ 7$/);
      assert.equal(r.title, 'Monitor – Candela');
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(problems, []);
      await context.close();
    });
  }

  test('the drives and the network have a panel each, of what all of them do together', async () => {
    const { api } = service();
    const parts = /** @type {() => any} */ (api['/api/sensors']);
    /** @type {any} */
    const more = {
      '/api/sensors': () => {
        const a = parts();
        for (const k of ['Ethernet (ens18)', 'Wi-Fi (wlan0)']) a.parts.push({ key: `net:${k}`, name: k, kind: 'network', sources: ['System'], readings: 2, groups: [], figures: [] });
        return a;
      },
      '/api/quick': (/** @type {{ query: URLSearchParams }} */ { query }) => {
        const have = /** @type {Record<string, [number, string]>} */ ({ 'disk.temp': [47, '°C'], 'disk.read': [812.4, 'MB/s'], 'disk.write': [3.25, 'MB/s'], 'disk.used': [85, '%'], 'net.down': [94.2, 'Mbit/s'], 'net.up': [2.1, 'Mbit/s'] });
        return { sensors: String(query.get('sensors')).split(',').filter((n) => have[n]).map((name) => ({ name, label: name, value: have[name][0], unit: have[name][1] })) };
      },
    };
    const { page, problems, context } = await h.page({ width: 1600, api: { ...api, ...more } });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-panel[data-panel="network"] cd-graph');
    const seen = await page.evaluate(() => ['storage', 'network'].map((k) => {
      const c = document.querySelector(`.mon-panel[data-panel="${k}"]`);
      return [c?.getAttribute('heading'), c?.getAttribute('hint'), ...[...(c?.querySelectorAll('.mon-fig') ?? [])].map((f) => `${f.querySelector('.mon-fig-k')?.textContent?.trim()} ${f.querySelector('.mon-fig-v')?.textContent?.trim()}`)];
    }));
    assert.deepEqual(seen, [
      ['Drives', 'Samsung SSD 990 PRO 2TB', 'Temperature 47.0°C', 'Read 812.4MB/s', 'Write 3.25MB/s'],
      ['Network', '2 adapters', 'Download 94.2Mbit/s', 'Upload 2.10Mbit/s'],
    ]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  describe('the overview', () => {
    /** @type {import('playwright-core').Page} */
    let page;
    /** @type {string[]} */
    let problems;
    before(async () => {
      ({ page, problems } = await h.page({ width: 1600, api: service().api }));
      await page.goto(`${h.url}/#/monitor`);
      await page.waitForSelector('.mon-panel[data-panel="gpu:pci-1-0-0"] cd-graph');
    });

    test('a graphics card read by several sources shows its most direct power with the margin to the next one', async () => {
      const power = await page.evaluate(() => {
        const f = [...document.querySelectorAll('.mon-panel[data-panel="gpu:pci-1-0-0"] .mon-fig')].find((x) => x.querySelector('.mon-fig-k')?.textContent?.trim() === 'Power');
        return { extra: f?.querySelector('.mon-fig-x')?.textContent, tone: f?.getAttribute('data-tone'), title: f?.getAttribute('title') };
      });
      assert.equal(power.extra, '±3');
      assert.equal(power.tone, null);
      assert.match(String(power.title), /^WireView [\d.]+ W · Power Detector\+ [\d.]+ W · Δ 3\.0 W \([\d.]+ %\) · NVML [\d.]+ W \(whole card\)$/);
    });

    test('a pin adds a tile with its value, min and max and a graph; its ✕ takes it away', async () => {
      await page.click(`${CPU} .kit-card-toggle`);
      await page.click(`${CPU} button.kit-vt-pin[aria-label="Pin Package"] >> nth=0`);
      await page.waitForSelector('.mon-pin cd-graph');
      const tile = await page.evaluate(() => {
        const t = document.querySelector('.mon-pin');
        return { heading: t?.getAttribute('heading'), hint: t?.getAttribute('hint'), figs: [...(t?.querySelectorAll('.mon-fig-k') ?? [])].map((x) => x.textContent?.trim()) };
      });
      assert.deepEqual(tile, { heading: 'Package', hint: 'AMD Ryzen 9 7950X · LibreHardwareMonitor', figs: ['Now', 'Min', 'Max'] });
      assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('candela.sensors.pinned') || '[]')), ['0/amd_ryzen_9_7950x/temperature/package']);
      await page.click('.mon-pin cd-button[label="Unpin Package"] button');
      await page.waitForSelector('.mon-pin', { state: 'detached' });
      await page.click(`${CPU} .kit-card-toggle`);
    });

    test('a panel hides with its ✕ and comes back from Panels in the header, also after a reload', async () => {
      await page.click('.mon-panel[data-panel="memory"] cd-button[label="Hide Memory"] button');
      await page.waitForSelector('.mon-panel[data-panel="memory"]', { state: 'detached' });
      await page.reload();
      await page.waitForSelector('.mon-panel[data-panel="cpu"]');
      assert.equal(await page.locator('.mon-panel[data-panel="memory"]').count(), 0);
      await page.click('.mon-head cd-menu cd-button[label="Panels"] button');
      const items = await page.evaluate((menu) => [...document.querySelectorAll(`${menu} .kit-menu-item`)].map((el) => `${el.textContent?.trim()} ${el.getAttribute('aria-checked')}`), MENU);
      assert.deepEqual(items, ['Processor true', 'Graphics card true', 'Memory false', 'Power true', 'Events true']);
      await choose(page, 'Memory');
      await page.waitForSelector('.mon-panel[data-panel="memory"]');
    });

    test('one time span for every graph, kept', async () => {
      await page.click('.mon-head cd-segmented label:has-text("1 h")');
      await until(page, () => [...document.querySelectorAll('.mon-panel cd-graph')].every((g) => g.getAttribute('span') === '3600000'));
      assert.equal(await page.evaluate(() => localStorage.getItem('candela.sensors.pinSpan')), '3600000');
      await page.click('.mon-head cd-segmented label:has-text("10 min")');
      await until(page, () => [...document.querySelectorAll('.mon-panel cd-graph')].every((g) => g.getAttribute('span') === '600000'));
    });

    test('nothing went wrong on the way', () => {
      assert.deepEqual(problems, []);
    });
  });

  describe('all readings', () => {
    /** @type {import('playwright-core').Page} */
    let page;
    /** @type {string[]} */
    let problems;
    /** @type {{ method: string, path: string, body: unknown }[]} */
    let calls;
    before(async () => {
      ({ page, problems, calls } = await h.page({ width: 1600, api: service().api }));
      await page.goto(`${h.url}/#/monitor`);
      await page.waitForSelector('.mon-hw');
    });
    const search = 'cd-field[type="search"] input';

    test('a folded card shows its key figures; opened, its readings by kind; it stays open after a reload', async () => {
      const head = await page.evaluate((gpu) => [...document.querySelectorAll(`${gpu} .mon-hv`)].map((x) => x.textContent?.replace(/[\d.]+/g, '#')), GPU);
      assert.deepEqual(head, ['#°C', '#%']);
      await page.click(`${CPU} .kit-card-toggle`);
      await page.waitForSelector(`${CPU} ${ROWS}`);
      const groups = await page.evaluate((cpu) => [...document.querySelectorAll(`${cpu} .kit-vt-toggle`)].map((b) => b.textContent?.replace(/\s+/g, ' ').trim()), CPU);
      assert.deepEqual(groups, ['Temperatures 4', 'Power 6', 'Clocks 9', 'Load 7', 'Voltages 2']);
      // The eight core clocks are one summary row until opened.
      assert.deepEqual(await page.evaluate((cpu) => [...document.querySelectorAll(`${cpu} .kit-vt-set`)].map((b) => b.textContent?.replace(/\s+/g, ' ').trim()), CPU), ['Core 1–8 8']);
      await page.reload();
      await page.waitForSelector(`${CPU} ${ROWS}`);
      await page.click(`${CPU} .kit-card-toggle`);
      await page.waitForSelector(`${CPU} ${ROWS}`, { state: 'detached' });
    });

    test('the filter and the kinds’ chips open what matches; “Clear the filter” brings all back', async () => {
      await page.click('.mon-kind[data-kind="current"]');
      assert.equal(await page.getAttribute('.mon-kind[data-kind="current"]', 'aria-pressed'), 'true');
      await until(page, (s) => document.querySelectorAll(s).length > 0, `${GPU} ${ROWS}`);
      const shown = await page.evaluate((rows) => [...document.querySelectorAll('.mon-hw')].map((c) => `${c.getAttribute('heading')}: ${c.querySelectorAll(rows).length}`), ROWS);
      // The WireView's three pins and total, Power Detector+'s six pins: only currents.
      assert.deepEqual(shown, ['NVIDIA GeForce RTX 4090: 10']);
      await page.click('.mon-kind[data-kind="current"]');
      await page.focus(search);
      await page.keyboard.type('nothing like this');
      await page.waitForSelector('cd-empty[heading="Nothing matches"]');
      await page.click('cd-empty cd-button[label="Clear the filter"] button');
      await until(page, () => document.querySelectorAll('.mon-hw').length === 5);
      assert.equal(await page.inputValue(search), '');
      assert.equal(await page.locator(`.mon-hw ${ROWS}`).count(), 0, 'all folded again');
    });

    test('a graphics card read by three sources: each reading names its source, its power from each with the differences, its connector’s pins folded', async () => {
      await page.click(`${GPU} .kit-card-toggle`);
      await page.waitForSelector(`${GPU} .mon-power`);
      const r = await page.evaluate((gpu) => ({
        wide: document.querySelector(gpu)?.hasAttribute('data-wide'),
        power: [...document.querySelectorAll(`${gpu} .mon-power-s`)].map((s) => s.textContent?.replace(/\s+/g, ' ').trim().replace(/[\d.]+/g, '#')),
        mark: document.querySelector(`${gpu} .mon-power`)?.hasAttribute('data-too-far'),
        sources: [...new Set([...document.querySelectorAll(`${gpu} .kit-vt-src`)].map((s) => s.textContent?.trim()))],
        sets: [...document.querySelectorAll(`${gpu} .kit-vt-set`)].map((b) => b.textContent?.replace(/\s+/g, ' ').trim()),
      }), GPU);
      assert.equal(r.wide, true, 'an open card of several sources takes the whole width');
      assert.deepEqual(r.power, ['WireView #W cable', 'Power Detector+ #W connector −# W (# %)', 'NVML #W whole card −# W (# %)']);
      assert.equal(r.mark, false);
      assert.deepEqual(r.sources, ['NVML', 'WireView', 'Power Detector+']);
      assert.deepEqual(r.sets, ['Pin 1–6 currentPower Detector+ 6']);
      await page.click(`${GPU} .kit-card-toggle`);
    });

    test('“Belongs to” on a card’s ⋯ moves a source on its own, and back as Candela decides', async () => {
      await page.click(`${GPU} .kit-card-actions cd-button[label="Menu for NVIDIA GeForce RTX 4090"] button`);
      const groups = await page.evaluate((menu) => [...document.querySelectorAll(`${menu} .kit-menu-group`)].map((g) => g.textContent?.trim()), MENU);
      assert.deepEqual(groups, [
        'NVML (NVIDIA GeForce RTX 4090) belongs to', 'WireView (WireView Pro II) belongs to', 'Power Detector+ (ROG Strix RTX 4090) belongs to',
      ]);
      await choose(page, 'On its own', 1);
      await until(page, () => !!document.querySelector('.mon-hw[data-part="src:wireview/0"]'));
      assert.deepEqual(calls.filter((c) => c.path === '/api/sensors/parts').map((c) => c.body), [{ group: 'wireview/0', part: 'own' }]);
      // The card's power has no WireView now: one source fewer, no margin.
      const own = '.mon-hw[data-part="src:wireview/0"]';
      await page.click(`${own} .kit-card-actions cd-button button`);
      const items = await page.evaluate((menu) => [...document.querySelectorAll(`${menu} .kit-menu-item`)].map((el) => `${el.textContent?.trim()} ${el.getAttribute('aria-checked')}`), MENU);
      assert.deepEqual(items.slice(0, 2), ['As Candela decides (NVIDIA GeForce RTX 4090) false', 'On its own true']);
      await choose(page, 'As Candela decides');
      await page.waitForSelector(own, { state: 'detached' });
      assert.deepEqual(calls.filter((c) => c.path === '/api/sensors/parts').map((c) => c.body).at(-1), { group: 'wireview/0', part: null });
    });

    test('a right click on a reading: pin, copy, and its source’s “Belongs to”', async () => {
      if (await page.getAttribute(`${GPU} .kit-card-toggle`, 'aria-expanded') === 'false') await page.click(`${GPU} .kit-card-toggle`);
      await page.waitForSelector(`${GPU} ${ROWS}`);
      await page.locator(`${GPU} tr`, { hasText: 'Connector power' }).first().click({ button: 'right' });
      const menu = await contextMenu(page);
      assert.equal(menu.name, 'Menu for Connector power');
      assert.deepEqual(menu.items.slice(0, 5), ['Pin to the top', 'Copy name', 'Copy value', 'As Candela decides (NVIDIA GeForce RTX 4090)', 'On its own']);
      await page.keyboard.press('Escape');
      await page.click(`${GPU} .kit-card-toggle`);
    });

    test('Reset asks the service and says so', async () => {
      await page.click('cd-button[label="Reset min and max"] button');
      await page.waitForSelector('cd-toast:has-text("Min and max reset")');
      assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/api/sensors/reset'));
    });

    test('nothing went wrong on the way', () => {
      assert.deepEqual(problems, []);
    });
  });

  test('a logged reading’s last minute comes from the history at once; the others draw from eight values on', async () => {
    const { page, problems, context } = await h.page({ width: 1600, api: service().api, stored: { 'sensors.opened': ['part:cpu'] } });
    await page.goto(`${h.url}/#/monitor`);
    const path = (/** @type {string} */ label) => page.evaluate(({ cpu, label }) => {
      const row = [...document.querySelectorAll(`${cpu} tbody tr`)].find((tr) => tr.querySelector('th')?.textContent?.trim().startsWith(label));
      return row?.querySelector('.spark path:not(.area)')?.getAttribute('d') ?? '';
    }, { cpu: CPU, label });
    await until(page, async () => true);
    for (let k = 0; k < 30 && !(await path('Package')); k++) await page.waitForTimeout(100);
    assert.notEqual(await path('Package'), '', 'Package is logged: its line at once');
    assert.equal(await path('CCD1 (Tdie)'), '', 'not logged: no line before eight values');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the cable and the connector too far apart: marked on the card and in the overview', async () => {
    const { page, problems, context } = await h.page({ width: 1600, api: service({ tooFar: true }).api, stored: { 'sensors.opened': ['part:gpu:pci-1-0-0'] } });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector(`${GPU} .mon-power[data-too-far]`);
    const r = await page.evaluate((gpu) => ({
      warn: document.querySelector(`${gpu} .mon-power-warn`)?.textContent,
      tone: document.querySelector(`${gpu} .mon-power-s[data-source="Power Detector+"]`)?.getAttribute('data-tone'),
      fig: [...document.querySelectorAll('.mon-panel[data-panel="gpu:pci-1-0-0"] .mon-fig')].find((f) => f.querySelector('.mon-fig-x'))?.getAttribute('data-tone'),
      extra: document.querySelector('.mon-panel[data-panel="gpu:pci-1-0-0"] .mon-fig-x')?.textContent,
    }), GPU);
    assert.deepEqual(r, { warn: 'Cable and connector differ by more than 5 % and 10 W.', tone: 'warn', fig: 'warn', extra: '±40' });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a device’s update rate shows with its device only when the service sends it (Settings › Expert)', async () => {
    for (const rates of [false, true]) {
      const { page, problems, context } = await h.page({ width: 1600, api: service({ rates }).api, stored: { 'sensors.opened': ['part:gpu:pci-1-0-0'] } });
      await page.goto(`${h.url}/#/monitor`);
      await page.waitForSelector(`${GPU} ${ROWS}`);
      const row = await page.evaluate((gpu) => [...document.querySelectorAll(`${gpu} tbody th[scope="row"]`)].find((th) => th.textContent?.startsWith('Update rate'))?.textContent?.trim() ?? null, GPU);
      assert.equal(row, rates ? 'Update rateCandela' : null);
      assert.deepEqual(problems, []);
      await context.close();
    }
  });

  test('a reading found by search opens its card, its summary row and its row, marked and in view; Ctrl+C copies its value', async () => {
    // What search asks for besides the readings.
    const api = { ...service().api, '/api/devices': [], '/api/lcds': [], '/api/modules': { modules: [] }, '/api/displays/brightness': { monitors: [] } };
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await page.goto(`${h.url}/#/monitor`);
    await page.click('cd-nav [data-part="search"]');
    await page.waitForSelector('dialog.shell-palette[open]');
    await page.keyboard.type('pin 3 current');
    await until(page, () => document.querySelector('[role="option"][aria-selected="true"] .shell-palette-title')?.textContent === 'Pin 3 current');
    await page.keyboard.press('Control+c');
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), '5.1 A');
    await page.keyboard.press('Enter');
    await until(page, () => location.hash === '#/monitor/reading/asus_power%2Fpci-1-0-0%2Fpin3_current');
    const marked = await until(page, () => {
      const tr = document.querySelector('tr.kit-vt-mark');
      const r = tr?.getBoundingClientRect();
      return tr && r && r.top >= 0 && r.bottom <= innerHeight ? { row: tr.querySelector('th')?.textContent?.trim(), card: tr.closest('.mon-hw')?.getAttribute('data-part') } : null;
    }, undefined, 6000);
    assert.deepEqual(marked, { row: 'Pin 3 currentPower Detector+', card: 'gpu:pci-1-0-0' });
    assert.equal(await page.locator(`${GPU}[collapsed]`).count(), 0, 'its card is open');
    await until(page, () => !document.querySelector('tr.kit-vt-mark'), undefined, 4000);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Calculated: its sensors are rows with min, avg, max and a pin; #/monitor/calculated opens it; Edit and New open the editor', async () => {
    const { page, problems, context } = await h.page({ width: 1600, api: service().api });
    await page.goto(`${h.url}/#/monitor/calculated`);
    await page.waitForSelector(`.mon-calc ${ROWS}`);
    const row = await page.evaluate((rows) => [...document.querySelectorAll(`.mon-calc ${rows}`)].map((tr) => [...tr.children].slice(0, 5).map((c) => c.textContent?.trim())), ROWS);
    assert.deepEqual(row, [['Loop delta-T', '6.2°C', '5.5', '6.3', '7.0']]);
    assert.equal(await page.locator('.mon-calc button.kit-vt-pin').count(), 1);
    await page.locator(`.mon-calc ${ROWS}`).first().click({ button: 'right' });
    const menu = await contextMenu(page);
    assert.ok(menu.items.includes('Edit…'), menu.items.join(', '));
    await choose(page, 'Edit…');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-dialog'))?.heading === 'Loop delta-T');
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('cd-dialog'));
    await page.click('.mon-calc cd-button[label="New calculated sensor"] button');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-dialog'))?.heading === 'New calculated sensor');
    await page.keyboard.press('Escape');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Alerts: the header item says what is on and opens them in a sheet at #/monitor/alerts; a switch turns one off', async () => {
    const { page, problems, context, calls } = await h.page({ width: 1600, api: service().api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('cd-mon-alerts-item cd-button[label="1 alert on"]');
    assert.equal(await page.getAttribute('cd-mon-alerts-item .mon-alerts-item', 'data-tone'), 'bad');
    await page.click('cd-mon-alerts-item cd-button button');
    await page.waitForSelector('cd-sheet[open] cd-sensor-alerts');
    assert.equal(new URL(page.url()).hash, '#/monitor/alerts');
    assert.equal(await page.evaluate(() => document.title), 'Alerts – Monitor – Candela');
    await page.locator('cd-sheet[open] cd-switch').first().click();
    await until(page, () => true);
    for (let k = 0; k < 20 && !calls.some((c) => c.method === 'PUT' && c.path === '/api/alerts/a1'); k++) await page.waitForTimeout(100);
    assert.equal(/** @type {any} */ (calls.find((c) => c.method === 'PUT' && c.path === '/api/alerts/a1')?.body)?.enabled, false);
    // Saved: while it is disabled, the focused switch hears no key.
    await until(page, () => !document.querySelector('cd-sheet[open] cd-switch input:disabled'));
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/monitor');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Alerts: a reading the service says in words shows in them, others as a number', async () => {
    const { api } = service();
    const alerts = /** @type {any} */ (api['/api/alerts']);
    api['/api/alerts'] = { ...alerts, alerts: [{ ...alerts.alerts[0], id: 'a3', name: 'Drive too hot', signal: 'disk.temp_load', value: 67.1, unit: '%', value_text: 'Fast SSD, 47 °C of 70 °C' }, alerts.alerts[0]] };
    const { page, problems, context } = await h.page({ width: 1600, api });
    await page.goto(`${h.url}/#/monitor/alerts`);
    await page.waitForSelector('cd-sheet[open] cd-sensor-alerts cd-item');
    const values = await page.locator('cd-sheet[open] cd-sensor-alerts cd-item').evaluateAll((items) => items.map((i) => i.getAttribute('value')));
    assert.deepEqual(values.slice(0, 2), ['Fast SSD, 47 °C of 70 °C', '41.2 °C']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Alerts: a new alert starts with a limit that fits the sensor, until one is typed', async () => {
    const { api } = service();
    /** @type {any} */ (api)['/api/history'] = (/** @type {{ query: URLSearchParams }} */ { query }) => (query?.get('readings') === 'board.ambient'
      ? { from: 0, to: 0, step_s: 600, t: [0, 600], readings: [{ name: 'board.ambient', min: [30, 31], avg: [33, 34], max: [36, 52] }] }
      : { from: 0, to: 0, step_s: 600, t: [], readings: [] });
    const { page, problems, context } = await h.page({ width: 1600, api });
    await page.goto(`${h.url}/#/monitor/alerts`);
    await page.locator('cd-sheet[open] cd-sensor-alerts cd-button[label="New alert"]').click();
    // The Alerts panel may still be closing when the dialog opens.
    const dialog = page.getByRole('dialog', { name: 'New alert' });
    await dialog.waitFor();
    const field = dialog.locator('cd-signal-field input');
    const limit = () => page.evaluate(() => [...document.querySelectorAll('dialog.dlg-m[open] cd-field')].map((f) => /** @type {any} */ (f).value).slice(1, 3));
    // The day's highest (52) and some room, rounded: 60, ended 1.8 below.
    await field.fill('board.ambient');
    await until(page, () => /** @type {any} */ ([...document.querySelectorAll('dialog.dlg-m[open] cd-field')][1])?.value === 60);
    assert.deepEqual(await limit(), [60, 1.8]);
    // With no history, the value now: 41.2 and room, 50.
    await field.fill('aio.coolant_temp');
    await until(page, () => /** @type {any} */ ([...document.querySelectorAll('dialog.dlg-m[open] cd-field')][1])?.value === 50);
    assert.deepEqual(await limit(), [50, 1.5]);
    assert.deepEqual(problems.filter((p) => !/404|not faked: GET \/api\/sounds/.test(p)), []);
    await context.close();
  });

  test('Alerts on Linux: Power says before it matters that this PC refuses a shutdown without a password', async () => {
    const { api } = service();
    const alerts = /** @type {any} */ (api['/api/alerts']);
    api['/api/alerts'] = { ...alerts, alerts: [{ ...alerts.alerts[1], power: 'shutdown' }], power_allowed: { shutdown: 'challenge', suspend: 'yes' } };
    // Linux plays no sounds.
    /** @type {any} */ (api)['/api/sounds'] = { supported: false, built_in: [], own: [] };
    const { page, problems, context } = await h.page({ width: 1600, api });
    await page.goto(`${h.url}/#/monitor/alerts`);
    await page.click('cd-sheet[open] cd-item[heading="Pump stops"] button');
    const note = await page.waitForSelector('cd-dialog cd-note[tone="warn"]');
    assert.match(String(await note.getAttribute('text')), /asks for a password to shut down/);
    // Sleep is allowed here: no note.
    await page.click('cd-dialog cd-segmented label:has-text("Sleep")');
    await until(page, () => !document.querySelector('cd-dialog cd-note[tone="warn"]'));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('layout: one column on a phone, more as the window widens, never wider than the window', async () => {
    /** @type {Record<number, number>} */
    const columns = {};
    for (const width of [390, 1280, 1920, 2560, 5120]) {
      const { page, problems, context } = await h.page({ width, height: 1000, api: service().api });
      await page.goto(`${h.url}/#/monitor`);
      await page.waitForSelector('.mon-hw');
      await page.waitForSelector('.mon-panel');
      const r = await page.evaluate(() => ({
        cards: new Set([...document.querySelectorAll('.mon-hw')].map((c) => Math.round(c.getBoundingClientRect().left))).size,
        panels: new Set([...document.querySelectorAll('.mon-panel:not([data-panel="events"])')].map((c) => Math.round(c.getBoundingClientRect().left))).size,
        // The events: a row of their own, as wide as the overview.
        events: (() => { const e = document.querySelector('.mon-panel[data-panel="events"]'), o = document.querySelector('cd-mon-overview'); return !!e && !!o && Math.abs(e.getBoundingClientRect().width - o.getBoundingClientRect().width) < 1; })(),
        over: document.documentElement.scrollWidth - window.innerWidth,
      }));
      columns[width] = r.cards;
      assert.ok(r.over <= 0, `${width} px: ${r.over} px too wide`);
      if (width === 390) assert.equal(r.panels, 1, 'one panel a row on a phone');
      if (width >= 1920) assert.equal(r.panels, 4, `${width} px: the four panels side by side`);
      assert.ok(r.events, `${width} px: the events in a row of their own`);
      assert.deepEqual(await packProblems(page), [], `${width} px`);
      assert.deepEqual(problems, []);
      await context.close();
    }
    assert.equal(columns[390], 1, 'one column on a phone');
    assert.ok(columns[1280] >= 2 && columns[2560] > columns[1280] && columns[5120] >= columns[2560],
      `more columns as the window widens: ${JSON.stringify(columns)}`);
  });

  test('on a touch screen the pins, the summary rows and the groups are 44 px targets', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844, touch: true, api: service().api, stored: { 'sensors.opened': ['part:cpu'] } });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector(`${CPU} .kit-vt-set`);
    const sizes = await page.evaluate(() => ['.kit-vt-pin', '.kit-vt-set', '.kit-vt-toggle'].map((s) => {
      const r = /** @type {Element} */ (document.querySelector(s)).getBoundingClientRect();
      return `${s} ${Math.round(Math.min(r.height, s === '.kit-vt-pin' ? r.width : 99))}`;
    }));
    assert.deepEqual(sizes, ['.kit-vt-pin 44', '.kit-vt-set 44', '.kit-vt-toggle 44']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('400 readings: folded at first, all of them shown when every card opens', async () => {
    const answer = partsAnswer(400, 0);
    const opened = [...new Set(answer.readings.map((r) => `part:${r.part.key}`))];
    const { page, problems, context } = await h.page({ width: 2560, api: service({ size: 400 }).api, stored: { 'sensors.opened': opened } });
    const t0 = Date.now();
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector(ROWS);
    const ms = Date.now() - t0;
    // 407 readings (the card's connector adds seven); each copy of the CPU folds its eight core clocks into one row, the first card its connector's six pins.
    await until(page, (s) => document.querySelectorAll(s).length === 407 - 5 * 7 - 5, ROWS);
    assert.equal(await page.locator('.mon-hw').count(), 23, 'four copies of the PC (five parts each) and three parts of a fifth');
    assert.ok(ms < 8000, `opened in ${ms} ms`);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
