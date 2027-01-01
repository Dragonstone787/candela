// The Monitor page (#/monitor) with two graphics cards of one model, against a
// faked service: each card's title says where it sits (its slot, else its PCI
// address) in a quieter style, in the overview and on its card; a card's menu
// says where it is, renames it and puts it first; a WireView that could be on
// either card waits with "Belongs to" in its card's head, offering the two
// cards only; "as one" makes the cards one panel. With a single card the title
// is the model alone and only the menu says where it sits. Power: what the PC
// draws, from a power supply's output, else the cards' power and the
// processor's added up; as tall as every other panel.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls } from './harness.js';
import { liveService, pretend, real } from './site-service.js';

const skip = await skipReason();

const MENU = '[role="menu"]:popover-open';
const MODEL = 'NVIDIA GeForce RTX 3090';
const SHORT = 'RTX 3090'; // in a panel's or a card's head, beside where the card sits

/** A reading of `GET /api/sensors`. */
function reading(/** @type {string} */ id, /** @type {string} */ label, /** @type {string} */ hardware, /** @type {string} */ kind, /** @type {string} */ unit,
  /** @type {number} */ value, /** @type {{ key: string, name: string, kind: string, source: string, group: string }} */ part) {
  return { id, label, hardware, kind, unit, value, min: value * 0.9, max: value * 1.1, avg: value, part };
}

/**
 * A faked service: a processor, two RTX 3090 (one in PCIEX16_1, one at 02:00.0
 * with no slot named), a WireView Candela can't place between them; or one card.
 * `state` keeps the names, order, "as one" and where the WireView went.
 * `cpuPower`: the processor's power; `psu`: a power supply that reports its
 * output; `noPower`: the cards without a power reading.
 * @param {{ one?: boolean, cpuPower?: number, psu?: number, noPower?: boolean }} [o]
 */
function service({ one = false, cpuPower, psu, noPower = false } = {}) {
  const state = {
    names: /** @type {Record<string, string>} */ ({}), order: /** @type {string[]} */ ([]), as_one: false, wireview: /** @type {string | null} */ (null),
    puts: /** @type {any[]} */ ([]),
  };
  const cards = [
    { key: 'gpu:pci-1-0-0', pci: '01:00.0', slot: 'PCIEX16_1', temp: 61, power: 320 },
    { key: 'gpu:pci-2-0-0', pci: '02:00.0', slot: '', temp: 67, power: 290 },
  ].slice(0, one ? 1 : 2);
  const sensors = () => {
    const keys = cards.map((c) => c.key);
    const order = [...state.order.filter((k) => keys.includes(k)), ...keys.filter((k) => !state.order.includes(k))];
    const cpuPart = { key: 'cpu', name: 'AMD Ryzen 9 7950X', kind: 'processor', source: 'LibreHardwareMonitor', group: 'lhm/0-amd_ryzen_9_7950x' };
    const readings = [
      reading('0/amd_ryzen_9_7950x/temperature/package', 'Package', 'AMD Ryzen 9 7950X', 'temperature', '°C', 64, cpuPart),
      reading('0/amd_ryzen_9_7950x/load/cpu_total', 'CPU Total', 'AMD Ryzen 9 7950X', 'load', '%', 22, cpuPart),
    ];
    if (cpuPower !== undefined) readings.push(reading('0/amd_ryzen_9_7950x/power/package', 'Package', 'AMD Ryzen 9 7950X', 'power', 'W', cpuPower, cpuPart));
    /** @type {any[]} */
    const parts = [{ key: 'cpu', name: cpuPart.name, kind: 'processor', readings: 2, sources: ['LibreHardwareMonitor'],
      groups: [{ key: cpuPart.group, source: 'LibreHardwareMonitor', hardware: cpuPart.name, auto: 'cpu', chosen: null, part: 'cpu', movable: true, targets: [] }],
      figures: readings.map((r) => ({ role: r.kind, id: r.id, history: `sensor:${r.id}` })) }];
    for (const key of order) {
      const c = /** @type {typeof cards[number]} */ (cards.find((x) => x.key === key));
      const at = key.slice(4);
      const name = state.names[key] ?? MODEL;
      const part = { key, name, kind: 'graphics_card', source: 'NVML', group: `nvml/${at}` };
      const own = [
        reading(`nvml/${at}/temp`, 'GPU Core', MODEL, 'temperature', '°C', c.temp, part),
        reading(`nvml/${at}/load`, 'GPU Core', MODEL, 'load', '%', 40, part),
        reading(`nvml/${at}/power`, 'Board power', MODEL, 'power', 'W', c.power, part),
      ].slice(0, noPower ? 2 : 3);
      readings.push(...own);
      const place = c.slot || c.pci;
      const others = cards.filter((x) => x.key !== key).map((x) => x.key);
      /** @type {any} */
      const p = {
        key, name, kind: 'graphics_card', readings: own.length, sources: ['NVML'], pci: c.pci, place, title: cards.length > 1 ? `${name} · ${place}` : name,
        groups: [{ key: part.group, source: 'NVML', hardware: MODEL, auto: key, chosen: null, part: key, movable: true, targets: others }],
        figures: own.map((r) => ({ role: r.kind, id: r.id, history: `sensor:${r.id}` })),
      };
      if (c.slot) p.slot = c.slot;
      if (state.names[key]) p.auto_name = MODEL;
      parts.push(p);
    }
    // The WireView: on the card chosen for it, else on its own and waiting (with two cards).
    const wvGroup = 'wireview/DEMO1';
    const home = state.wireview ?? (cards.length === 1 ? cards[0].key : `src:${wvGroup}`);
    const wv = parts.find((p) => p.key === home);
    const wvPart = { key: home, name: wv?.name ?? 'WireView Pro II', kind: wv ? 'graphics_card' : 'power', source: 'WireView', group: wvGroup };
    const wvReadings = [
      reading('wireview/DEMO1/power', '12V-2x6', 'WireView Pro II', 'power', 'W', 318, wvPart),
      reading('wireview/DEMO1/current', 'Current', 'WireView Pro II', 'current', 'A', 26.5, wvPart),
    ];
    readings.push(...wvReadings);
    const group = { key: wvGroup, source: 'WireView', hardware: 'WireView Pro II', auto: cards.length === 1 ? cards[0].key : `src:${wvGroup}`, chosen: state.wireview,
      part: home, movable: true, targets: cards.map((c) => c.key), pick: cards.length > 1 && !state.wireview };
    if (wv) {
      wv.groups.push(group);
      wv.sources.push('WireView');
      wv.readings += 2;
    } else {
      parts.push({ key: home, name: 'WireView Pro II', kind: 'power', readings: 2, sources: ['WireView'], groups: [group], figures: [], unplaced: true });
    }
    if (psu !== undefined) {
      const psuPart = { key: 'dev:corsair_psu:1', name: 'HX1500i', kind: 'power', source: 'Device', group: 'corsair_psu:1' };
      const own = [
        reading('corsair_psu:1/output_power', 'Output power', 'HX1500i', 'power', 'W', psu, psuPart),
        reading('corsair_psu:1/12v/current', '12V current', 'HX1500i', 'current', 'A', 48.5, psuPart),
      ];
      readings.push(...own);
      parts.push({ key: psuPart.key, name: psuPart.name, kind: 'power', readings: 2, sources: ['Device'],
        groups: [{ key: psuPart.group, source: 'Device', hardware: 'HX1500i', auto: psuPart.key, chosen: null, part: psuPart.key, movable: false, targets: [] }],
        figures: [{ role: 'power', id: own[0].id, history: `sensor:${own[0].id}` }, { role: 'current', id: own[1].id, history: `sensor:${own[1].id}` }] });
    }
    return {
      readings, parts, update_rates: false,
      sources: [{ name: 'LibreHardwareMonitor', ok: true, readings: 2 }, { name: 'NVML', ok: true, readings: 3 * cards.length }, { name: 'WireView Pro II', ok: true, readings: 2 }],
      graphics_cards: { as_one: state.as_one, order },
    };
  };
  const api = {
    '/api/sensors': sensors,
    '/api/history/events': { events: [] },
    'PUT /api/sensors/parts': (/** @type {{ body: any }} */ { body }) => {
      state.puts.push({ parts: body });
      state.wireview = body.part ?? null;
      return { ok: true };
    },
    'PUT /api/sensors/cards': (/** @type {{ body: any }} */ { body }) => {
      state.puts.push({ cards: body });
      if (body.card && 'name' in body) {
        if (body.name) state.names[body.card] = body.name; else delete state.names[body.card];
      }
      if (Array.isArray(body.order)) state.order = body.order;
      if (typeof body.as_one === 'boolean') state.as_one = body.as_one;
      return { ok: true };
    },
    '/api/quick': { sensors: [] },
    '/api/fans': { channels: [] },
    '/api/sensors/calculated': { sensors: [], limits: { sensors: 32 } },
    '/api/alerts': { alerts: [], log: [], limits: { alerts: 32 } },
    '/api/signals': { signals: {} },
    '/api/games': { games: [] },
    '/api/history/readings': { readings: [], max_logged: 512, max_asked: 32 },
    '/api/history': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      const names = String(query.get('readings')).split(',');
      const step = Number(query.get('step') || 60);
      const now = Math.floor(Date.now() / 1000) * 1000;
      const t = Array.from({ length: 10 }, (_, k) => now - (9 - k) * step * 1000);
      const none = t.map(() => null);
      return {
        from: t[0], to: now, step_s: step, source: step < 60 ? 'seconds' : 'minutes', t, latest_ms: now,
        readings: names.map((n) => (step === 1 ? { name: n, label: n, unit: '', v: none } : { name: n, label: n, unit: '', min: none, avg: none, max: none })),
      };
    },
  };
  return { api, state };
}

/** The open menu's items. @param {import('playwright-core').Page} page */
async function menuItems(page) {
  await page.waitForSelector(MENU);
  return page.evaluate((menu) => [...(document.querySelector(menu)?.querySelectorAll('.kit-menu-group, .kit-menu-item') ?? [])].map((el) => ({
    text: el.textContent?.replace(/\s+/g, ' ').trim(), checked: el.getAttribute('aria-checked'),
  })), MENU);
}

/** Opens a part's card menu (its "…" button). @param {import('playwright-core').Page} page @param {string} key */
async function openMenu(page, key) {
  await page.locator(`.mon-hw[data-part="${key}"] cd-menu:not(.mon-pick cd-menu) cd-button`).first().click();
  return menuItems(page);
}

/** The titles of the overview's panels and of the parts' cards. @param {import('playwright-core').Page} page */
function titles(page) {
  return page.evaluate(() => ({
    panels: [...document.querySelectorAll('.mon-panel')].map((c) => {
      const sub = c.getAttribute('hint-sub');
      return `${c.getAttribute('heading')}: ${c.getAttribute('hint')}${sub ? ` · ${sub}` : ''}`;
    }),
    cards: [...document.querySelectorAll('.mon-hw')].map((c) => {
      const sub = c.getAttribute('sub');
      return sub ? `${c.getAttribute('heading')} · ${sub}` : c.getAttribute('heading');
    }),
  }));
}

describe('Monitor with two graphics cards of one model', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('each card says where it sits; the WireView waits with "Belongs to" and offers the two cards only', async () => {
    const svc = service();
    const { page, problems, context } = await h.page({ width: 1440, api: svc.api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-hw[data-part="gpu:pci-2-0-0"]');
    await page.waitForSelector('.mon-panel[data-panel="gpu:pci-2-0-0"]');
    const r = await titles(page);
    assert.deepEqual(r.panels, ['Processor: AMD Ryzen 9 7950X', `Graphics card: ${SHORT} · PCIEX16_1`, `Graphics card: ${SHORT} · 02:00.0`, 'Power: Graphics cards', 'Events: ']);
    assert.deepEqual(r.cards.slice(0, 4), ['AMD Ryzen 9 7950X', `${SHORT} · PCIEX16_1`, `${SHORT} · 02:00.0`, 'WireView Pro II']);
    // The place in the card's head is quieter than the model.
    const style = await page.evaluate(() => {
      const card = document.querySelector('.mon-hw[data-part="gpu:pci-1-0-0"]');
      const sub = card?.shadowRoot?.querySelector('.kit-card-sub') ?? card?.querySelector('.kit-card-sub');
      return sub ? { text: sub.textContent?.trim(), weight: getComputedStyle(sub).fontWeight } : null;
    });
    assert.equal(style?.text, '· PCIEX16_1');
    // A long name gives way; the place stays whole, in the folded card and in its panel.
    const kept = await page.evaluate(() => [
      document.querySelector('.mon-hw[data-part="gpu:pci-2-0-0"] .kit-card-sub'),
      document.querySelector('.mon-panel[data-panel="gpu:pci-2-0-0"] .hint .kit-card-sub'),
    ].map((el) => !!el && el.scrollWidth <= el.clientWidth + 1 && el.getBoundingClientRect().width > 20));
    assert.deepEqual(kept, [true, true]);
    assert.ok(Number(style?.weight) < 600, `a quieter weight: ${style?.weight}`);

    // A card's menu: where it sits, Rename…, First (checked on the first).
    const menu = await openMenu(page, 'gpu:pci-2-0-0');
    assert.deepEqual(menu.slice(0, 3).map((m) => m.text), ['PCI 02:00.0', 'Rename…', 'First']);
    assert.equal(menu[2].checked, 'false');
    await page.keyboard.press('Escape');
    const first = await openMenu(page, 'gpu:pci-1-0-0');
    assert.equal(first[0].text, 'PCIEX16_1 · PCI 01:00.0');
    assert.equal(first[2].checked, 'true');
    await page.keyboard.press('Escape');

    // The WireView's name whole, at 1440 px and on a phone: "Belongs to" becomes its icon (its words
    // stay for a screen reader) and the count goes before the name is cut.
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      const wv = await page.evaluate(() => {
        const main = document.querySelector('.mon-hw[data-part="src:wireview/DEMO1"] .kit-card-toggle > span:not(.hint)');
        const button = document.querySelector('.mon-hw[data-part="src:wireview/DEMO1"] .mon-pick cd-button button');
        return { whole: !!main && main.scrollWidth <= main.clientWidth + 1, name: button?.textContent?.trim() };
      });
      assert.deepEqual(wv, { whole: true, name: 'Belongs to' }, `${width} px`);
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    // No calculated sensor yet: open, the list's own "New calculated sensor" is the only one.
    const adds = () => page.locator('.mon-calc cd-button[label="New calculated sensor"]').count();
    assert.equal(await adds(), 1);
    await page.click('.mon-calc .kit-card-toggle');
    await page.waitForSelector('.mon-calc cd-empty');
    assert.equal(await adds(), 1);
    await page.click('.mon-calc .kit-card-toggle');

    // The WireView: no panel of its own; "Belongs to" in its head offers the two cards, nothing else.
    assert.equal(await page.locator('.mon-panel[data-panel="src:wireview/DEMO1"]').count(), 0);
    await page.locator('.mon-hw[data-part="src:wireview/DEMO1"] .mon-pick cd-button').click();
    const picks = await menuItems(page);
    assert.deepEqual(picks.map((m) => m.text), [
      'Belongs to', 'As Candela decides (WireView Pro II)', 'On its own', `${MODEL} · PCIEX16_1`, `${MODEL} · 02:00.0`,
    ]);
    await page.locator(`${MENU} .kit-menu-item`, { hasText: '02:00.0' }).click();
    await page.waitForFunction(() => !document.querySelector('.mon-hw[data-part="src:wireview/DEMO1"]'), null, { timeout: 8000 });
    assert.deepEqual(svc.state.puts.at(-1), { parts: { group: 'wireview/DEMO1', part: 'gpu:pci-2-0-0' } });
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Rename… names a card (empty: the model again); First puts a card first', async () => {
    const svc = service();
    const { page, problems, context } = await h.page({ width: 1440, api: svc.api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-hw[data-part="gpu:pci-2-0-0"]');
    await openMenu(page, 'gpu:pci-2-0-0');
    await page.locator(`${MENU} .kit-menu-item`, { hasText: 'Rename…' }).click();
    const input = page.locator('cd-dialog input, dialog input').first();
    await input.fill('Bottom card');
    await input.press('Enter');
    await page.waitForFunction(() => document.querySelector('.mon-hw[data-part="gpu:pci-2-0-0"]')?.getAttribute('heading') === 'Bottom card', null, { timeout: 8000 });
    assert.deepEqual(svc.state.puts.at(-1), { cards: { card: 'gpu:pci-2-0-0', name: 'Bottom card' } });

    await openMenu(page, 'gpu:pci-2-0-0');
    await page.locator(`${MENU} .kit-menu-item`, { hasText: 'First' }).click();
    await page.waitForFunction(() => document.querySelectorAll('.mon-panel')[1]?.getAttribute('data-panel') === 'gpu:pci-2-0-0', null, { timeout: 8000 });
    assert.deepEqual(svc.state.puts.at(-1), { cards: { order: ['gpu:pci-2-0-0', 'gpu:pci-1-0-0'] } });
    const r = await titles(page);
    assert.deepEqual(r.panels.slice(1, 3), ['Graphics card: Bottom card · 02:00.0', `Graphics card: ${SHORT} · PCIEX16_1`]);

    // Back to the model's name: an empty name.
    await openMenu(page, 'gpu:pci-2-0-0');
    await page.locator(`${MENU} .kit-menu-item`, { hasText: 'Rename…' }).click();
    assert.equal(await input.inputValue(), 'Bottom card');
    await input.fill('');
    await input.press('Enter');
    await page.waitForFunction((m) => document.querySelector('.mon-hw[data-part="gpu:pci-2-0-0"]')?.getAttribute('heading') === m, SHORT, { timeout: 8000 });
    assert.deepEqual(svc.state.puts.at(-1), { cards: { card: 'gpu:pci-2-0-0', name: null } });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the cards’ sheet: opened from the Panels menu, names, order and “as one” saved at once; Escape goes back', async () => {
    const svc = service();
    const { page, problems, context } = await h.page({ width: 1440, api: svc.api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-hw[data-part="gpu:pci-1-0-0"]');
    const sheet = page.locator('cd-sheet.st-sheet dialog:popover-open');
    /** @param {number} n */
    const puts = async (n) => { for (let i = 0; i < 100 && svc.state.puts.length < n; i++) await page.waitForTimeout(50); assert.equal(svc.state.puts.length, n); return svc.state.puts.at(-1); };
    await page.getByRole('button', { name: 'Panels', exact: true }).click();
    await page.locator(`${MENU} .kit-menu-item`, { hasText: 'Graphics cards…' }).click();
    await sheet.waitFor();
    assert.equal(new URL(page.url()).hash, '#/monitor/cards');
    const second = page.locator('#setting-gpu-card-1');
    assert.match(await page.locator('#setting-gpu-card-0').innerText(), /PCIEX16_1/);
    assert.match(await second.innerText(), /02:00\.0/);
    await second.locator('input').fill('Bottom card');
    await second.locator('input').press('Enter');
    assert.deepEqual(await puts(1), { cards: { card: 'gpu:pci-2-0-0', name: 'Bottom card' } });
    await page.getByRole('button', { name: 'Move Bottom card up' }).click();
    assert.deepEqual(await puts(2), { cards: { order: ['gpu:pci-2-0-0', 'gpu:pci-1-0-0'] } });
    await page.waitForFunction(() => /02:00\.0/.test(document.querySelector('#setting-gpu-card-0')?.textContent ?? ''));
    await page.locator('#setting-graphics-cards').getByRole('radio', { name: 'As one' }).click();
    assert.deepEqual(await puts(3), { cards: { as_one: true } });
    await page.waitForSelector('.mon-panel[data-panel="cards"]');
    // Escape closes it, on the page it was opened from.
    await page.keyboard.press('Escape');
    await sheet.waitFor({ state: 'hidden' });
    await page.waitForFunction(() => location.hash === '#/monitor');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('with one card the Panels menu has no entry for the cards’ names and order', async () => {
    const one = await h.page({ width: 1440, api: service({ one: true, psu: 400 }).api });
    await one.page.goto(`${h.url}/#/monitor`);
    await one.page.waitForSelector('.mon-hw[data-kind="graphics_card"]');
    await one.page.getByRole('button', { name: 'Panels', exact: true }).click();
    assert.ok(!(await menuItems(one.page)).some((i) => /Graphics cards…/.test(i.text ?? '')));
    await one.context.close();
  });

  test('"as one": one panel for the cards, the hottest and the total power beside the title, each card beneath, as tall as every other panel', async () => {
    const svc = service();
    svc.state.as_one = true;
    const { page, problems, context } = await h.page({ width: 1440, api: svc.api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-panel[data-panel="cards"]');
    const r = await page.evaluate(() => {
      const p = document.querySelector('.mon-panel[data-panel="cards"]');
      return {
        panels: [...document.querySelectorAll('.mon-panel')].map((c) => c.getAttribute('data-panel')),
        heading: `${p?.getAttribute('heading')}: ${p?.getAttribute('hint')}`,
        heights: [...document.querySelectorAll('.mon-panel')].map((c) => Math.round(c.getBoundingClientRect().height)),
        graph: Math.round(p?.querySelector('cd-graph')?.getBoundingClientRect().height ?? 0),
        rows: [...(p?.querySelectorAll('.mon-cards li') ?? [])].map((li) => li.querySelector('.mon-cards-n')?.textContent?.replace(/\s+/g, ' ').trim()),
      };
    });
    assert.deepEqual(r.panels, ['cpu', 'cards', 'power', 'events']);
    assert.match(r.heading, /^Graphics cards: 2 cards · [\d.]+ °C · [\d.]+ W$/);
    assert.equal(r.heights[1], r.heights[0], 'the cards\' panel is as tall as the processor\'s');
    assert.equal(r.heights[2], r.heights[0], 'the Power panel is as tall as the processor\'s');
    assert.ok(r.graph >= 86, `the graph keeps its room (${r.graph} px)`);
    assert.deepEqual(r.rows, [`${SHORT} · PCIEX16_1`, `${SHORT} · 02:00.0`]);
    // In a narrow panel the name gives way, the place stays whole.
    await page.setViewportSize({ width: 900, height: 900 });
    const kept = await page.evaluate(() => [...document.querySelectorAll('.mon-cards .kit-card-sub')]
      .map((el) => el.scrollWidth <= el.clientWidth + 1 && el.getBoundingClientRect().width > 20));
    assert.deepEqual(kept, [true, true]);
    // The cards below stay apart.
    assert.equal(await page.locator('.mon-hw[data-kind="graphics_card"]').count(), 2);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('one card: the model alone in its title; its menu says where it sits; the WireView goes to it', async () => {
    const { page, problems, context } = await h.page({ width: 1440, api: service({ one: true }).api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-hw[data-part="gpu:pci-1-0-0"]');
    const r = await titles(page);
    assert.deepEqual(r.panels, ['Processor: AMD Ryzen 9 7950X', `Graphics card: ${MODEL}`, 'Power: Graphics card', 'Events: ']);
    assert.deepEqual(r.cards, ['AMD Ryzen 9 7950X', MODEL]);
    const menu = await openMenu(page, 'gpu:pci-1-0-0');
    assert.equal(menu[0].text, 'PCIEX16_1 · PCI 01:00.0');
    assert.ok(!menu.some((m) => m.text === 'First'), 'nothing to put first');
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.mon-pick').count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });
});

/** The Power panel: its title, its figures and its graph, or null. @param {import('playwright-core').Page} page */
function powerPanel(page) {
  return page.evaluate(() => {
    const p = document.querySelector('.mon-panel[data-panel="power"]');
    if (!p) return null;
    return {
      title: `${p.getAttribute('heading')}: ${p.getAttribute('hint')}`,
      figures: [...p.querySelectorAll('.mon-fig')].map((f) => `${f.querySelector('.mon-fig-k')?.textContent?.trim()} ${f.querySelector('.mon-fig-v')?.textContent?.replace(/\s+/g, ' ').trim()}`),
      graph: !!p.querySelector('cd-graph'),
      help: !!p.querySelector('cd-help'),
      panels: [...document.querySelectorAll('.mon-panel')].map((c) => c.getAttribute('data-panel')),
    };
  });
}

describe('Monitor’s Power panel', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('with the cards only: their power added up, each card once, the waiting WireView not on top', async () => {
    const { page, problems, context } = await h.page({ width: 1440, api: service().api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-panel[data-panel="power"] cd-graph');
    const r = await powerPanel(page);
    assert.deepEqual(r, {
      title: 'Power: Graphics cards', figures: ['Total 610.0W'], graph: true, help: true,
      panels: ['cpu', 'gpu:pci-1-0-0', 'gpu:pci-2-0-0', 'power', 'events'],
    });
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the processor’s power is counted when there is a reading', async () => {
    const { page, problems, context } = await h.page({ width: 1440, api: service({ cpuPower: 95 }).api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-panel[data-panel="power"]');
    const r = await powerPanel(page);
    assert.equal(r?.title, 'Power: Processor + graphics cards');
    assert.deepEqual(r?.figures, ['Total 705.0W', 'Graphics cards 610.0W', 'Processor 95.0W']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a power supply’s output is the total, under its name; it has no panel of its own besides', async () => {
    const { page, problems, context } = await h.page({ width: 1440, api: service({ cpuPower: 95, psu: 742 }).api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-panel[data-panel="power"]');
    const r = await powerPanel(page);
    assert.equal(r?.title, 'Power: HX1500i');
    assert.deepEqual(r?.figures, ['Total 742.0W', 'Graphics cards 610.0W', 'Processor 95.0W']);
    assert.deepEqual(r?.panels, ['cpu', 'gpu:pci-1-0-0', 'gpu:pci-2-0-0', 'power', 'events']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('hides with its ✕ and comes back from Panels', async () => {
    const { page, problems, context } = await h.page({ width: 1440, api: service().api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-panel[data-panel="power"]');
    await page.click('.mon-panel[data-panel="power"] cd-button[label="Hide Power"] button');
    await page.waitForSelector('.mon-panel[data-panel="power"]', { state: 'detached' });
    assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('candela.sensors.hiddenPanels') || '[]')), ['power']);
    await page.click('.mon-head cd-menu cd-button[label="Panels"] button');
    const items = await menuItems(page);
    assert.deepEqual(items.find((i) => i.text === 'Power'), { text: 'Power', checked: 'false' });
    assert.equal(items.at(-1)?.text, 'Graphics cards…', 'the cards’ names and order after the panels');
    await page.locator(`${MENU} .kit-menu-item`, { hasText: 'Power' }).click();
    await page.waitForSelector('.mon-panel[data-panel="power"]');
    // Its menu, as every panel's.
    await page.click('.mon-panel[data-panel="power"]', { button: 'right' });
    const menu = await menuItems(page);
    assert.ok(menu.some((m) => m.text === 'Hide this panel'), JSON.stringify(menu));
    await page.keyboard.press('Escape');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('no panel without a power reading', async () => {
    const { page, problems, context } = await h.page({ width: 1440, api: service({ noPower: true }).api });
    await page.goto(`${h.url}/#/monitor`);
    await page.waitForSelector('.mon-panel[data-panel="gpu:pci-2-0-0"]');
    assert.equal(await powerPanel(page), null);
    assert.deepEqual(problems, []);
    await context.close();
  });
});

describe('The graphics cards’ sheet in the whole website', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(() => h?.close());

  test('Settings’ old address of a card opens it and marks the card; from another PC it only shows', async () => {
    const svc = service();
    const { page, problems, context } = await h.page({ width: 1440, api: pretend({ ...svc.api, '/api/status': { this_pc: false, version: '0.1.19', platform: 'windows' } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/settings/sensors/gpu-card-1`);
    await page.locator('cd-sheet.st-sheet dialog:popover-open').waitFor();
    assert.equal(new URL(page.url()).hash, '#/monitor/cards/gpu-card-1');
    await page.waitForSelector('#setting-gpu-card-1[highlight]');
    await page.waitForFunction(() => {
      const all = /** @type {HTMLInputElement[]} */ ([...document.querySelectorAll('.st-sheet .st-rows :is(input, button:not(.help-btn))')]);
      return all.length >= 8 && all.every((el) => el.disabled);
    });
    assert.equal(svc.state.puts.length, 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
