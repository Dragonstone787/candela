// Lighting › Arrange (pages/lighting-layout.js, a mode of the canvas of
// pages/lighting-canvas.js) in the whole website, against a pretend service
// that keeps placements, links and PCIe slots as the real one does: the
// devices on the left, the stage reaching the window's bottom and Placement
// over its right edge while a device is picked; part labels never over another part;
// a graphics card dragged near a PCIe slot snapping into it, following its board
// and coming out when dragged away; memory snapping onto the memory slots and
// locking to the board the same way, and a card in a slot drawn in front; and the shape of a board Candela doesn't
// know, set in the layout and on the device's LED layout tab.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const BOARD = 'virtual:plain';
const GPU = 'virtual:gpu';
const HUB = 'virtual:hub';
const RAM = 'virtual:ram';
/** One memory stick as drawn: lying down, turned upright onto a slot. */
const RAM_MM = [133.35, 7.5];
const ramDrawing = {
  size_mm: RAM_MM, exact: true, screen: null, slots: [],
  product: { id: 'virtual.memory', name: 'Memory stick', vendor: null, variant: null },
  paths: [{ role: 'body', lod: 1, d: 'M0 0h133.35v7.5h-133.35Z' }],
  leds: Array.from({ length: 8 }, (_, k) => ({ x: 10 + k * 15, y: 1, w: 4, h: 3, zone: 0 })),
  zones: [{ name: 'Stick', start: 0, count: 8, rect_mm: [0, 0, 133.35, 7.5] }],
};
const enc = encodeURIComponent;

/** A board drawing as the service dresses an unknown ATX board: upright, its slots named. */
const boardDrawing = (form = 'atx') => {
  const size = form === 'mini_itx' ? [170, 170] : [244, 305];
  const slots = form === 'mini_itx'
    ? [{ kind: 'cpu', name: 'CPU', rect_mm: [50, 22, 52, 58] }, { kind: 'gpu', name: 'PCIEX16_1', rect_mm: [14, 150, 89, 6.5] }]
    : [
      { kind: 'cpu', name: 'CPU', rect_mm: [82, 50, 52, 58] },
      ...[0, 1, 2, 3].map((i) => ({ kind: 'memory', name: ['DIMM_A1', 'DIMM_A2', 'DIMM_B1', 'DIMM_B2'][i], rect_mm: [160 + i * 9.5, 14, 5.5, 134] })),
      { kind: 'gpu', name: 'PCIEX16_1', rect_mm: [42, 170, 89, 6.5] },
      { kind: 'gpu', name: 'PCIEX16_2', rect_mm: [42, 231, 89, 6.5] },
    ];
  return {
    size_mm: size, exact: false, leds: [], zones: [], screen: null, slots,
    product: { id: 'generic.motherboard', name: 'Generic motherboard', vendor: null, variant: form },
    paths: [{ role: 'body', lod: 1, d: `M0 0h${size[0]}v${size[1]}h-${size[0]}Z` }],
  };
};
/** What is on that board's headers, as its drawing says. */
const HEADERS = [
  { name: 'JARGB1 · QL120 RGB · 1–2', header: 'JARGB1', label: 'QL120 RGB', zone: 0, zones: 2 },
  { name: 'JARGB2', header: 'JARGB2', label: 'JARGB2', zone: 2, zones: 1 },
];
/** The board with it hanging below. */
const withHeaders = (dr) => ({
  ...dr, full_mm: [256, 470], headers: HEADERS,
  zones: [
    { name: 'JARGB1 · 1 · QL120 RGB', start: 0, count: 34, rect_mm: [0, 320, 125, 125] },
    { name: 'JARGB1 · 2 · QL120 RGB', start: 34, count: 34, rect_mm: [131, 320, 125, 125] },
    { name: 'JARGB2', start: 68, count: 30, rect_mm: [0, 455, 244, 8] },
    { name: 'JARGB3', start: 98, count: 0, rect_mm: [0, 473, 244, 8] },
  ],
});
const GPU_MM = [357.6, 76];
const gpuDrawing = {
  size_mm: GPU_MM, exact: true, screen: null, slots: [],
  product: { id: 'asus.rog_astral_rtx5090', name: 'ROG Astral', vendor: 'ASUS', variant: null },
  paths: [{ role: 'body', lod: 1, d: 'M0 0h357.6v76h-357.6Z' }],
  leds: Array.from({ length: 24 }, (_, k) => ({ x: 20 + k * 13, y: 6, w: 4, h: 4, zone: 0 })),
  zones: [{ name: 'Light bar', start: 0, count: 24, rect_mm: [0, 0, 357.6, 12] }],
};

/** A device of `GET /api/devices`. */
const device = (id, name, kind, zones, more = {}) => ({
  id, name, linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
  info: { id, kind, name, driver: 'virtual', vendor: 'Candela', product: `virtual.${kind}`, location: 'memory', firmware: null, serial: null },
  calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
  capabilities: { output: { type: 'live', max_fps: 60 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
  status: { state: 'running', health: 'connected', error: null, fps_avg: 60 }, setup: null, zones, ...more,
});

const SHAPE = { form: 'atx', screen: 'none', io_rgb: false, chipset_rgb: false, dimms: 4 };
const words = (s) => `${{ eatx: 'E-ATX', atx: 'ATX', micro_atx: 'Micro-ATX', mini_itx: 'Mini-ITX' }[s.form]}, ${s.dimms} memory slots`;

/**
 * The service: devices with their placements, links, slots and board shape kept
 * as the service keeps them; a card in a slot follows its board.
 */
function service({ ram = false, headers = false } = {}) {
  const fan = (n) => ({ name: `Port ${n} · Fan 1`, led_count: 24 });
  /** @type {Record<string, any>} */
  const state = {
    [HUB]: { name: 'UNI HUB', kind: 'fan', zones: [fan(1), fan(2), fan(3)], placement: { x: 4, y: 4, w: 22.5, h: 22.5, rotation: 0, mirror: false },
      // Three rows stacked tightly, as a hub split into rows.
      parts: [0, 1, 2].map((k) => ({ zone: k, start: 0, count: null, name: '', group: `Port ${k + 1}`, x: 4, y: 4 + k * 7.5, w: 22.5, h: 7.5, rotation: 0, mirror: false })) },
    [BOARD]: { name: 'B650 board', kind: 'motherboard', zones: [{ name: 'ARGB header 1', led_count: 0 }], placement: { x: 40, y: 10, w: 15.25, h: 19.0625, rotation: 0, mirror: false }, parts: [], link: null, board: null, form: 'atx' },
    [GPU]: { name: 'ROG Astral', kind: 'gpu', zones: [{ name: 'Light bar', led_count: 24 }], placement: { x: 40, y: 50, w: 22.35, h: 4.75, rotation: 0, mirror: false }, parts: [], link: null, mount: null },
  };
  if (ram) state[RAM] = { name: 'DDR5 stick', kind: 'memory', zones: [{ name: 'Stick', led_count: 8 }], placement: { x: 70, y: 20, w: 8.33, h: 0.47, rotation: 0, mirror: false }, parts: [], link: null };
  if (headers) {
    // Fans on the first header, a strip on the second, nothing on the third.
    state[BOARD].zones = [{ name: 'JARGB1 · 1 · QL120 RGB', led_count: 34 }, { name: 'JARGB1 · 2 · QL120 RGB', led_count: 34 }, { name: 'JARGB2', led_count: 30 }, { name: 'JARGB3', led_count: 0 }];
    state[BOARD].parts = HEADERS.map((g, k) => ({ zone: g.zone, zones: g.zones, start: 0, count: null, name: '', header: g.name, label: g.label, x: 5, y: 45 + 12 * k, w: 16, h: 8 - 7 * k, rotation: 0, mirror: false }));
  }
  /** Where the card goes in `slot` of the board as it lies now (no rotation here). */
  const inSlot = (slot) => {
    const b = state[BOARD].placement;
    const dr = boardDrawing(state[BOARD].form);
    const s = dr.slots.find((x) => x.name === slot);
    if (!s) return null;
    const k = (b.w / dr.size_mm[0] + b.h / dr.size_mm[1]) / 2;
    return { x: b.x, y: b.y + (s.rect_mm[1] - 4) * (b.h / dr.size_mm[1]), w: GPU_MM[0] * k, h: GPU_MM[1] * k, rotation: 0, mirror: false };
  };
  const follow = () => {
    const g = state[GPU];
    if (g.mount) g.placement = inSlot(g.mount.slot) || inSlot('PCIEX16_1');
  };
  const boardView = () => {
    const shape = { ...SHAPE, ...(state[BOARD].board || {}) };
    return { shape, words: words(shape), custom: !!state[BOARD].board };
  };
  const view = (id) => {
    const s = state[id];
    return device(id, s.name, s.kind, s.zones, { placement: s.placement, parts: s.parts, link: s.link ?? null, mount: s.mount ?? null, linked: s.linked !== false, board: id === BOARD ? boardView() : null });
  };
  /** @type {any[]} */
  const patches = [];
  /** @type {any[]} */
  const seats = [];
  /** @type {Record<string, unknown>} */
  const more = {
    '/api/devices': () => Object.keys(state).map(view),
    '/api/layout': () => {
      let at = 0;
      /** @type {number[][]} `[x, y, device, part, lx, ly]` as the service sends them. */
      const leds = [];
      const devices = Object.entries(state).map(([id, s], di) => {
        const n = s.zones.reduce((t, z) => t + z.led_count, 0);
        s.zones.forEach((z, zi) => {
          const part = s.parts.findIndex((pt) => zi >= pt.zone && zi < pt.zone + (pt.zones ?? 1));
          const r = part >= 0 ? s.parts[part] : s.placement;
          for (let j = 0; j < z.led_count; j++) {
            const lx = (j + 0.5) / z.led_count;
            leds.push([r.x + lx * r.w, r.y + r.h / 2, di, part, lx, 0.5]);
          }
        });
        const out = { id, name: s.name, kind: s.kind, placement: s.placement, parts: s.parts, link: s.link ?? null, mount: s.mount ?? null, led_start: at, led_count: n, zones: s.zones };
        at += n;
        return out;
      });
      return { canvas: [100, 100], leds, devices };
    },
    '/api/scene': { layers: [], reactions: [], devices: {} },
    [`/api/devices/${enc(BOARD)}/drawing`]: () => (headers ? withHeaders(boardDrawing()) : boardDrawing(state[BOARD].form)),
    [`/api/devices/${enc(GPU)}/drawing`]: gpuDrawing,
    [`/api/devices/${enc(RAM)}/drawing`]: ramDrawing,
    [`POST /api/devices/${enc(GPU)}/gpu_in_slot`]: (/** @type {{ body: any }} */ { body }) => {
      seats.push(body);
      const g = state[GPU];
      state[BOARD].link ||= 'slot-1';
      g.link = state[BOARD].link;
      g.mount = { board: body.board || BOARD, slot: body.slot || 'PCIEX16_1' };
      follow();
      return view(GPU);
    },
  };
  for (const id of Object.keys(state)) {
    more[`/api/devices/${enc(id)}/setup`] = null;
    more[`PATCH /api/devices/${enc(id)}`] = (/** @type {{ body: any }} */ { body }) => {
      patches.push({ id, body });
      const s = state[id];
      if (body.placement) s.placement = body.placement;
      if (body.parts) s.parts = body.parts;
      if ('link' in body) s.link = body.link || null;
      if ('mount' in body) { s.mount = null; s.link = null; }
      if ('board' in body) {
        s.board = body.board ? { ...SHAPE, ...body.board, dimms: body.board.form === 'mini_itx' ? 2 : body.board.dimms ?? 4 } : null;
        s.form = s.board?.form || 'atx';
      }
      // A card in a slot stays in it.
      follow();
      return view(id);
    };
  }
  return { api: pretend(more), state, patches, seats };
}

/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what, timeout = 6000) {
  const t0 = Date.now();
  while (!fn() && Date.now() - t0 < timeout) await new Promise((ok) => setTimeout(ok, 50));
  assert.ok(fn(), what);
}

/** Opens Lighting › Arrange and waits for the device boxes (the hub has none: its rows are on their own). @param {import('playwright-core').Page} page @param {string} base */
async function openLayout(page, base, count = 2) {
  await page.goto(`${base}/#/lighting/layout`);
  await shows(page, 'lighting');
  await page.waitForSelector('.lt-stage .dev-box[data-k="-1"]', { timeout: 8000, state: 'attached' });
  await until(page, (n) => document.querySelectorAll('.lt-stage .dev-box[data-k="-1"]').length === n, count);
  await page.waitForTimeout(300);
}

/** The screen box of a device's (or part's) box, by the device's place in the list. @param {import('playwright-core').Page} page @param {number} i @param {number} [k] */
const boxOf = (page, i, k = -1) => page.locator(`.lt-stage .dev-box[data-i="${i}"][data-k="${k}"]`).evaluate((el) => el.getBoundingClientRect().toJSON());

/** Drags from one point to another in steps. @param {import('playwright-core').Page} page */
async function drag(page, from, to, steps = 12) {
  await page.mouse.move(from[0], from[1]);
  await page.mouse.down();
  for (let s = 1; s <= steps; s++) await page.mouse.move(from[0] + ((to[0] - from[0]) * s) / steps, from[1] + ((to[1] - from[1]) * s) / steps);
}

describe('Lighting › Layout', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('wide windows: the devices on the left, the stage to the window’s bottom, Placement over its right edge while a device is picked; the hints in a tip', async () => {
    for (const [width, height] of [[1920, 1080], [1280, 900]]) {
      const { api } = service();
      const { page, problems, context } = await h.page({ width, height, scheme: 'dark', api });
      await liveService(page);
      await openLayout(page, h.url);
      const measure = () => page.evaluate(() => {
        const box = (sel) => { const el = document.querySelector(sel); return el && !el.closest('[hidden]') ? el.getBoundingClientRect().toJSON() : null; };
        return { list: box('.lt-left'), stage: box('.lt-stage'), place: box('.lt-right'), over: document.documentElement.scrollWidth - innerWidth,
          hintText: !!document.querySelector('p.stage-hint'), toolTip: !!document.querySelector('[data-part="toolbar"] .info-tip[aria-label="How to move devices"], [data-part="toolbar"] .info-tip') };
      });
      let m = await measure();
      assert.equal(m.over, 0, `${width}: nothing past the window`);
      assert.ok(height - m.stage.bottom <= 2, `${width}: the stage reaches the window's bottom: ${m.stage.bottom} of ${height}`);
      assert.ok(m.list.right <= m.stage.left, `${width}: the list, then the stage`);
      assert.ok(m.list.width >= 230 && m.list.width <= 420, `${width}: the list's width, 240 to 420 px: ${m.list.width}`);
      assert.equal(m.place, null, `${width}: nothing picked, no Placement`);
      assert.equal(m.hintText, false, 'no paragraph of hints under the stage');
      assert.ok(m.toolTip, 'the hints in a tip on the toolbar');
      // Undo and redo in the page's header.
      assert.equal(await page.locator('cd-page-header [data-part="tools"] [data-role="undo"]').count(), 1);
      // The parts paragraph is a tip on Parts once a device is picked; Placement over the stage's right edge.
      await page.locator('.lt-devices .tree-item', { hasText: 'ROG Astral' }).click();
      await page.waitForSelector('.lay-insp .parts > summary .info-tip', { timeout: 4000 });
      assert.equal(await page.locator('.lay-insp .parts-body').getByText('LED order never changes').count(), 0);
      m = await measure();
      assert.ok(m.place && Math.abs(m.place.right - m.stage.right) <= 1 && m.place.left > m.stage.left, `${width}: Placement over the stage's right edge: ${JSON.stringify(m.place)}`);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('a device picked stays in view beside Placement, and stays where it was dropped', async () => {
    for (const [width, height] of [[1280, 800], [1440, 900], [1920, 1080], [5120, 1440]]) {
      const { api } = service();
      const { page, problems, context } = await h.page({ width, height, api });
      await liveService(page);
      await openLayout(page, h.url);
      const card = page.locator('.lt-stage .dev-box[data-k="-1"][aria-label*="ROG Astral"]');
      const was = await card.evaluate((el) => el.getBoundingClientRect().toJSON());
      await page.mouse.click(was.x + was.width / 2, was.y + was.height / 2);
      await page.waitForSelector('.lt-right:not([hidden])');
      await page.waitForTimeout(200);
      const picked = await card.evaluate((el) => el.getBoundingClientRect().toJSON());
      const panel = await page.locator('.lt-right').evaluate((el) => el.getBoundingClientRect().toJSON());
      assert.deepEqual([picked.x, picked.y, picked.width], [was.x, was.y, was.width], `${width}: the view holds still`);
      assert.ok(picked.right <= panel.left, `${width}: the card beside Placement: ${picked.right} ${panel.left}`);
      const from = [picked.x + picked.width / 2, picked.y + picked.height / 2];
      await drag(page, from, [from[0] - 60, from[1] + 40]);
      const dropped = await card.evaluate((el) => el.getBoundingClientRect().toJSON());
      await page.mouse.up();
      await page.waitForTimeout(400);
      const after = await card.evaluate((el) => el.getBoundingClientRect().toJSON());
      assert.ok(Math.abs(after.x - dropped.x) < 2 && Math.abs(after.y - dropped.y) < 2, `${width}: where it was dropped: ${JSON.stringify([dropped.x, dropped.y])} ${JSON.stringify([after.x, after.y])}`);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('a place typed for one device moves it, not the device pressed next', async () => {
    const { api, state } = service();
    const { page, problems, context } = await h.page({ width: 1920, height: 1080, api });
    await liveService(page);
    await openLayout(page, h.url);
    const board = { ...state[BOARD].placement };
    await page.locator('.lt-devices .tree-item', { hasText: 'ROG Astral' }).click();
    await page.getByLabel('X in millimetres').fill('120');
    const b = /** @type {{ x: number, y: number, width: number, height: number }} */ (await page.locator('.lt-stage .dev-box[data-k="-1"][aria-label*="B650 board"]').boundingBox());
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.down();
    await page.mouse.up();
    await soon(() => state[GPU].placement.x !== 40, 'the card was moved');
    await page.waitForTimeout(300);
    assert.deepEqual(state[BOARD].placement, board, 'the board stays where it was');
    assert.ok(Math.abs(Number(await page.getByLabel('X in millimetres').inputValue()) - 120) > 1, 'the fields show the board now');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Placement reads a comma for decimals, steps with Up and Down, and puts back what is no number', async () => {
    const { api, state } = service();
    const { page, problems, context } = await h.page({ width: 1920, height: 1080, api });
    await liveService(page);
    await openLayout(page, h.url);
    await page.locator('.lt-devices .tree-item', { hasText: 'ROG Astral' }).click();
    const turn = page.getByLabel('Rotation in degrees');
    await turn.fill('12,5');
    await turn.press('Enter');
    await soon(() => state[GPU].placement.rotation === 12.5, 'the card was turned by 12.5°');
    await turn.fill('20');
    await turn.press('ArrowUp');
    assert.equal(await turn.inputValue(), '21');
    await soon(() => state[GPU].placement.rotation === 21, 'one step on');
    await turn.fill('left');
    await turn.press('Tab');
    assert.equal(await turn.inputValue(), '21');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('part labels never sit on another part: the hub’s rows', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await liveService(page);
    await openLayout(page, h.url);
    const clashes = await page.evaluate(() => {
      const r = (el) => el.getBoundingClientRect();
      const hit = (a, b) => !(a.right <= b.left + 0.5 || a.left >= b.right - 0.5 || a.bottom <= b.top + 0.5 || a.top >= b.bottom - 0.5);
      const parts = [...document.querySelectorAll('.lt-stage .dev-box.part')];
      return [...document.querySelectorAll('.lt-stage .dev-label')].filter((l) => !l.hidden).flatMap((l) => parts
        .filter((p) => !(p.dataset.i === l.dataset.i && p.dataset.k === l.dataset.k) && hit(r(l), r(p)))
        .map((p) => `${l.textContent} on part ${p.dataset.i}:${p.dataset.k}`));
    });
    assert.deepEqual(clashes, []);
    const shown = await page.locator('.lt-stage .dev-label.part-label:not([hidden])').count();
    assert.ok(shown >= 2, `the rows are named beside them: ${shown}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a hub isn’t on the layout itself: each row is, listed by its port, and moves alone', async () => {
    const { api, state, patches } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await openLayout(page, h.url);
    // No box for the hub (device 0), a box for each of its rows.
    assert.equal(await page.locator('.lt-stage .dev-box[data-i="0"][data-k="-1"]').count(), 0, 'no hub box');
    assert.equal(await page.locator('.lt-stage .dev-box.part[data-i="0"]').count(), 3);
    assert.equal(await page.locator('.lt-stage .dev-label[data-i="0"][data-k="-1"]').count(), 0, 'no hub label');
    // The list: the rows at the top level, by port, with the hub's name; no hub item, no sub-items.
    const items = await page.evaluate(() => [...document.querySelectorAll('.lt-devices .tree > li')].map((li) => ({ sub: li.classList.contains('sub'), text: li.textContent, k: li.querySelector('button')?.dataset.k })));
    const rows = items.filter((x) => /^Port \d/.test(x.text));
    assert.deepEqual(rows.map((x) => [x.text, x.sub, x.k]), [['Port 1UNI HUB', false, '0'], ['Port 2UNI HUB', false, '1'], ['Port 3UNI HUB', false, '2']]);
    assert.equal(items.filter((x) => x.text === 'UNI HUB').length, 0, 'the hub isn’t an item');
    // Picking a row: its own inspector, no Split / Rejoin of rows, no way to the hub.
    await page.locator('.lt-devices .tree-item', { hasText: 'Port 2' }).click();
    await page.waitForFunction(() => document.querySelector('.lay-insp .insp-title')?.textContent === 'Port 2', undefined, { timeout: 4000 });
    for (const name of ['Split into rows', 'Rejoin the rows', 'Rejoin', 'Select UNI HUB']) {
      assert.equal(await page.locator('.lay-insp').getByRole('button', { name, exact: true }).count(), 0, `no ${name}`);
    }
    assert.equal(await page.locator('.lay-insp').getByRole('button', { name: 'Identify', exact: true }).count(), 1);
    // Only the row picked is marked: the other rows aren't its kin.
    assert.equal(await page.locator('.lt-stage .dev-box.kin').count(), 0);
    // Dragging port 2's row moves it alone.
    const before = state[HUB].parts.map((p) => ({ ...p }));
    const placementBefore = { ...state[HUB].placement };
    const r2 = await boxOf(page, 0, 1);
    await drag(page, [r2.left + r2.width / 2, r2.top + r2.height / 2], [r2.left + r2.width / 2 + 160, r2.top + r2.height / 2 + 120]);
    await page.mouse.up();
    await soon(() => patches.some((p) => p.id === HUB && p.body.parts), 'the rows are saved');
    const sent = patches.find((p) => p.id === HUB && p.body.parts).body;
    assert.equal(sent.placement, undefined, 'the hub itself isn’t moved');
    assert.deepEqual(state[HUB].placement, placementBefore);
    assert.ok(sent.parts[1].x > before[1].x + 5 && sent.parts[1].y > before[1].y + 5, `port 2 moved: ${JSON.stringify(sent.parts[1])}`);
    for (const k of [0, 2]) assert.deepEqual([sent.parts[k].x, sent.parts[k].y], [before[k].x, before[k].y], `row ${k + 1} stayed`);
    assert.ok(sent.parts.every((p) => !p.link), 'no row linked with another');
    // On the device's LED layout tab, one line says it is on the layout and opens it.
    await page.goto(`${h.url}/#/devices/${enc(HUB)}/layout`);
    await shows(page, 'devices');
    await page.waitForSelector('cd-devices-page [data-part="on-layout"] .dv-where', { timeout: 8000 });
    await until(page, () => /^Placed under Lighting › Arrange/.test(document.querySelector('cd-devices-page [data-part="on-layout"] .dv-where')?.textContent || ''));
    assert.equal(await page.locator('cd-devices-page [data-part="on-layout"] [data-role="open-layout"]').count(), 1);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a graphics card snaps into a PCIe slot, follows the board, and comes out when dragged away', async () => {
    const { api, state, patches, seats } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await openLayout(page, h.url);
    const [BI, GI] = [1, 2];
    let board = await boxOf(page, BI);
    let card = await boxOf(page, GI);
    // The card's top left corner to the board's rear edge, just above slot 1.
    const corner = [board.left, board.top + ((170 - 4) / 305) * board.height];
    await drag(page, [card.left + card.width / 2, card.top + card.height / 2], [corner[0] + card.width / 2 + 4, corner[1] + card.height / 2 + 4]);
    // While dragging: an outline of where it would go in each free slot, the near one marked.
    assert.equal(await page.locator('.slot-hint').count(), 2);
    assert.equal(await page.locator('.slot-hint.near').getAttribute('data-slot'), 'PCIEX16_1');
    await page.mouse.up();
    await soon(() => seats.length === 1, 'the card goes into a slot');
    assert.deepEqual(seats[0], { board: BOARD, slot: 'PCIEX16_1' });
    assert.equal(await page.locator('.slot-hint').count(), 0, 'the outlines go');
    await page.waitForFunction(() => /PCIEX16_1/.test(document.querySelector('.card-box .card-state')?.textContent || ''), undefined, { timeout: 4000 });
    assert.equal(await page.locator('.card-box button[data-slot="PCIEX16_1"]').getAttribute('aria-pressed'), 'true');
    // Once the layout is loaded again (the stage may fit itself anew).
    await page.waitForTimeout(700);
    board = await boxOf(page, BI);
    card = await boxOf(page, GI);
    const slotTop = board.top + ((170 - 4) / 305) * board.height;
    assert.ok(Math.abs(card.left - board.left) < 2 && Math.abs(card.top - slotTop) < 2, `along the slot: ${card.left},${card.top} vs ${board.left},${slotTop}`);

    // The board moves: the card goes with it.
    board = await boxOf(page, BI);
    await drag(page, [board.left + board.width * 0.8, board.top + 20], [board.left + board.width * 0.8 + 80, board.top + 60]);
    await page.mouse.up();
    await soon(() => patches.some((p) => p.id === BOARD && p.body.placement), 'the board is saved');
    await page.waitForTimeout(600);
    const board2 = await boxOf(page, BI);
    const card2 = await boxOf(page, GI);
    // (The stage may fit itself anew: where the card is on the board, in the board's size, counts.)
    const on = (c, b) => [(c.left - b.left) / b.width, (c.top - b.top) / b.height];
    const [a, b] = [on(card, board), on(card2, board2)];
    assert.ok(Math.abs(a[0] - b[0]) < 0.02 && Math.abs(a[1] - b[1]) < 0.02, `the card moved with the board: ${a} → ${b}`);
    assert.ok(patches.filter((p) => p.id === BOARD && p.body.placement).length === 1, 'the board was moved');
    assert.equal(state[GPU].mount.slot, 'PCIEX16_1');

    // Dragged away from every slot: out of it, where it was dropped, on its own.
    await page.locator('.lt-devices .tree-item', { hasText: 'ROG Astral' }).click();
    await drag(page, [card2.left + card2.width / 2, card2.top + card2.height / 2], [card2.left + card2.width / 2 - 250, card2.top + card2.height / 2 + 250]);
    assert.equal(await page.locator('.slot-hint.near').count(), 0, 'no slot near');
    await page.mouse.up();
    await soon(() => patches.some((p) => p.id === GPU && 'mount' in p.body), 'the card is taken out');
    const out = patches.find((p) => p.id === GPU && 'mount' in p.body).body;
    assert.equal(out.mount, null);
    assert.equal(out.link, '');
    assert.ok(out.placement, 'where it was dropped');
    await page.waitForFunction(() => /Not in a slot/.test(document.querySelector('.card-box .card-state')?.textContent || ''), undefined, { timeout: 4000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('memory dropped near the slots snaps in and locks to the board; a card in a slot comes to the front', async () => {
    const { api, state, patches, seats } = service({ ram: true });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await openLayout(page, h.url, 3);
    const [BI, GI, RI] = [1, 2, 3];
    const order = () => page.evaluate(() => [...document.querySelectorAll('.lt-stage .dev-box[data-k="-1"]')].map((el) => Number(el.dataset.i)));
    assert.equal((await order())[0], BI, 'the board at the back');
    await page.locator('.lt-devices .tree-item', { hasText: 'DDR5 stick' }).click();
    let board = await boxOf(page, BI);
    let stick = await boxOf(page, RI);
    // Slot A2's centre: x 169.5 + 2.75 mm, y 14 + 67 mm of the 244 × 305 mm board.
    const a2 = [board.left + ((169.5 + 2.75) / 244) * board.width, board.top + ((14 + 67) / 305) * board.height];
    await drag(page, [stick.left + stick.width / 2, stick.top + stick.height / 2], [a2[0], a2[1] + 6]);
    assert.equal(await page.locator('.slot-hint').count(), 4, 'an outline on each free memory slot');
    // (Slots are ~4 px apart here: the one marked near is where it goes.)
    const nearSlot = await page.locator('.slot-hint.near').getAttribute('data-slot');
    assert.match(String(nearSlot), /^DIMM_(A2|B1|A1)$/);
    await page.mouse.up();
    await soon(() => !!state[RAM].link && state[RAM].link === state[BOARD].link, 'the stick is locked to the board');
    assert.equal(await page.locator('.slot-hint').count(), 0, 'the outlines go');
    const saved = patches.filter((p) => p.id === RAM).at(-1).body;
    assert.ok(saved.placement && saved.link, 'placed and locked in one save');
    assert.equal(saved.placement.rotation, 90, 'upright on the slot');
    await page.waitForFunction((slot) => document.querySelector('.slot-box .mem-state')?.textContent === `On ${slot} of B650 board: locked, moves with the board.`, String(nearSlot).replace('DIMM_', ''), { timeout: 4000 });

    // The board moves: the stick goes with it.
    await page.waitForTimeout(500);
    board = await boxOf(page, BI);
    stick = await boxOf(page, RI);
    await page.locator('.lt-devices .tree-item', { hasText: 'B650 board' }).click();
    await drag(page, [board.left + board.width * 0.3, board.top + board.height * 0.9], [board.left + board.width * 0.3 + 60, board.top + board.height * 0.9 + 40]);
    await page.mouse.up();
    await soon(() => patches.some((p) => p.id === RAM && p.body.placement && !('link' in p.body)), 'the stick is saved where the board took it');
    await page.waitForTimeout(500);
    const on = (c, b) => [(c.left - b.left) / b.width, (c.top - b.top) / b.height];
    const [x, y] = [on(stick, board), on(await boxOf(page, RI), await boxOf(page, BI))];
    assert.ok(Math.abs(x[0] - y[0]) < 0.02 && Math.abs(x[1] - y[1]) < 0.02, `the stick moved with the board: ${x} → ${y}`);

    // Dragged off the slots: let go, on its own, without the board.
    await page.locator('.lt-devices .tree-item', { hasText: 'DDR5 stick' }).click();
    stick = await boxOf(page, RI);
    const boardBefore = { ...state[BOARD].placement };
    await drag(page, [stick.left + stick.width / 2, stick.top + stick.height / 2], [stick.left + stick.width / 2 + 300, stick.top + stick.height / 2 + 200]);
    assert.equal(await page.locator('.slot-hint.near').count(), 0, 'no slot near');
    await page.mouse.up();
    await soon(() => state[RAM].link === null, 'the stick is let go');
    assert.deepEqual(state[BOARD].placement, boardBefore, 'the board stayed');
    await page.waitForFunction(() => /Not on the slots/.test(document.querySelector('.slot-box .mem-state')?.textContent || ''), undefined, { timeout: 4000 });
    // Undo puts it back on the slot, locked again.
    await page.keyboard.press('Control+z');
    await soon(() => !!state[RAM].link && state[RAM].link === state[BOARD].link, 'undo locks it again');

    // A card locked into a slot is drawn and stacked in front of the stick.
    assert.ok((await order()).indexOf(GI) < (await order()).indexOf(RI), 'the card behind the stick while loose');
    await page.locator('.lt-devices .tree-item', { hasText: 'ROG Astral' }).click();
    await page.locator('.card-box button[data-slot="PCIEX16_1"]').click();
    await soon(() => seats.length === 1, 'the card goes into the slot');
    await until(page, (gi) => { const all = [...document.querySelectorAll('.lt-stage .dev-box[data-k="-1"]')]; return Number(all[all.length - 1].dataset.i) === gi; }, GI);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('what is on a board’s headers: an item each, the board moving without them; one put back and taken out again', async () => {
    const { api, state, patches } = service({ headers: true });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await openLayout(page, h.url);
    const items = () => page.evaluate(() => [...document.querySelectorAll('.lt-devices .tree > li')].map((li) => [li.classList.contains('sub'), li.querySelector('.tree-name > span')?.textContent ?? li.querySelector('.tree-name')?.textContent, li.querySelector('.tree-of')?.textContent ?? null]).slice(3));
    // Named after what is on the header, else the header; the one without LEDs isn't there.
    assert.deepEqual(await items(), [[false, 'B650 board', null], [false, 'QL120 RGB', 'B650 board'], [false, 'JARGB2', 'B650 board'], [false, 'ROG Astral', null]]);
    assert.equal(await page.locator('.lt-stage .dev-box[data-i="1"]').count(), 3);
    assert.equal(await page.locator('.lt-stage .dev-box[data-i="1"][data-k="0"]').getAttribute('aria-label').then((s) => s?.startsWith('QL120 RGB, B650 board: ')), true);
    // The board's box is the board.
    const b = await boxOf(page, 1);
    assert.ok(Math.abs(b.width / b.height - 244 / 305) < 0.01, `${b.width} × ${b.height}`);

    // The board moves alone.
    const parts = structuredClone(state[BOARD].parts);
    await drag(page, [b.left + 30, b.bottom - 30], [b.left - 30, b.bottom + 30]);
    assert.equal(await page.locator('.lt-stage .dev-box.kin').count(), 0, 'its headers aren’t its kin');
    await page.mouse.up();
    await soon(() => patches.some((p) => p.id === BOARD && p.body.placement), 'the board is saved');
    assert.equal(patches.find((p) => p.id === BOARD).body.parts, undefined, 'without what is on its headers');
    // So does the item.
    const f = await boxOf(page, 1, 0);
    const at = { ...state[BOARD].placement };
    await drag(page, [f.left + 20, f.top + 20], [f.left + 20, f.top + 60]);
    await page.mouse.up();
    await soon(() => patches.some((p) => p.id === BOARD && p.body.parts), 'the item is saved');
    assert.ok(state[BOARD].parts[0].y > parts[0].y + 2 && state[BOARD].parts[1].y === parts[1].y);
    assert.deepEqual(state[BOARD].placement, at);

    // Back with the board, and out again: every fan of the row at once.
    await page.locator('.lay-insp').getByRole('button', { name: 'Rejoin', exact: true }).first().click();
    await soon(() => state[BOARD].parts.length === 1, 'it is back with the board');
    await page.locator('.lay-insp').getByRole('button', { name: 'Place separately' }).first().click();
    await soon(() => state[BOARD].parts.length === 2, 'it has its own place');
    assert.deepEqual([state[BOARD].parts[1].zone, state[BOARD].parts[1].zones, state[BOARD].parts[1].header], [0, 2, HEADERS[0].name]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device that isn’t linked isn’t on the canvas: a row in the list leads to it, and it is back in its place once linked', async () => {
    const { api, state, patches } = service({ headers: true });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await openLayout(page, h.url);
    /** The service says which devices follow now. @param {Record<string, boolean>} on */
    const linked = async (on) => {
      for (const [id, v] of Object.entries(on)) state[id].linked = v;
      await page.evaluate(async () => { await (await import(/** @type {any} */ ('/js/core.js'))).loadDevices(true); });
    };
    const boxes = () => page.evaluate(() => [...new Set([...document.querySelectorAll('.lt-stage .dev-box')].map((e) => /** @type {HTMLElement} */ (e).dataset.i))].sort());
    const away = page.locator('.lt-devices [data-part="away"]');
    assert.equal(await away.isVisible(), false, 'nothing is away');

    // Moved, selected, then given an effect of its own: the box, the label and the selection go.
    await page.locator('.lt-devices .tree-item', { hasText: 'ROG Astral' }).click();
    await page.waitForFunction(() => document.querySelector('.lay-insp .insp-title')?.textContent === 'ROG Astral');
    await page.keyboard.press('Shift+ArrowRight');
    await soon(() => patches.some((p) => p.id === GPU && p.body.placement), 'the card is saved');
    const at = { ...state[GPU].placement };
    const n = patches.length;
    await linked({ [GPU]: false });
    await until(page, () => !document.querySelector('.lt-stage .dev-box[data-i="2"], .lt-stage .dev-label[data-i="2"]'));
    assert.deepEqual(await boxes(), ['0', '1']);
    assert.equal(await page.locator('.lt-right').isVisible(), false, 'nothing is selected');
    assert.equal(await away.locator('summary').innerText(), 'Not on the canvas · 1');
    assert.equal(await away.locator('a').isVisible(), false, 'folded');
    await away.locator('summary').click();
    assert.equal(await away.locator('a').getAttribute('href'), `#/devices/${enc(GPU)}/lighting`);
    assert.equal(patches.length, n, 'nothing is saved for it');
    // Undo takes it back where it was, unseen and unselected.
    await page.locator('[data-role="undo"]').click();
    await soon(() => state[GPU].placement.x < at.x, 'undone');
    assert.equal(await page.locator('.lt-right').isVisible(), false);
    assert.deepEqual(await boxes(), ['0', '1']);

    // The board goes with what is on its headers; a linked card in its slot keeps the board alone.
    await linked({ [GPU]: true, [BOARD]: false });
    await until(page, () => !document.querySelector('.lt-stage .dev-box[data-i="1"]') && !!document.querySelector('.lt-stage .dev-box[data-i="2"]'));
    assert.equal(await away.locator('a').innerText(), 'B650 board');
    state[GPU].mount = { board: BOARD, slot: 'PCIEX16_1' };
    await page.evaluate(async () => { await (await import(/** @type {any} */ ('/js/core.js'))).loadLayout(true); });
    await until(page, () => document.querySelectorAll('.lt-stage .dev-box[data-i="1"]').length === 1);
    assert.equal(await page.locator('.lt-stage .dev-box[data-i="1"]').getAttribute('data-k'), '-1');
    assert.equal(await away.isVisible(), false);

    // None is linked: it says so, in Effects too.
    await linked({ [GPU]: false, [HUB]: false });
    await until(page, () => !document.querySelector('.lt-stage .dev-box'));
    assert.match(await page.locator('.lt-devices').innerText(), /No device is linked[\s\S]*Not on the canvas · 3/);
    await page.goto(`${h.url}/#/lighting`);
    await page.locator('.fx-stage-empty', { hasText: 'No device is linked' }).waitFor({ timeout: 4000 });
    await linked({ [GPU]: true, [HUB]: true, [BOARD]: true });
    await until(page, () => new Set([...document.querySelectorAll('.lt-stage .dev-box')].map((e) => /** @type {HTMLElement} */ (e).dataset.i)).size === 3);
    assert.equal(await page.locator('.fx-stage-empty').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the shape of a board Candela doesn’t know: in the layout and on its LED layout tab', async () => {
    const { api, state, patches } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await liveService(page);
    await openLayout(page, h.url);
    // A card has no shape to pick.
    await page.locator('.lt-devices .tree-item', { hasText: 'ROG Astral' }).click();
    assert.equal(await page.locator('.lay-insp .board-shape').count(), 0);
    await page.locator('.lt-devices .tree-item', { hasText: 'B650 board' }).click();
    const ed = page.locator('.lay-insp .board-shape');
    await ed.waitFor({ timeout: 4000 });
    assert.match(await ed.locator('.board-words').innerText(), /^ATX, 4 memory slots/);
    await ed.locator('select[aria-label="Form factor"]').selectOption('mini_itx');
    await soon(() => patches.some((p) => p.id === BOARD && p.body.board?.form === 'mini_itx'), 'the shape is saved');
    const sent = patches.find((p) => p.id === BOARD && p.body.board).body.board;
    assert.deepEqual(sent, { form: 'mini_itx', screen: 'none', io_rgb: false, chipset_rgb: false, dimms: 2 }, 'Mini-ITX boards have two memory slots');
    await page.waitForFunction(() => /^Mini-ITX/.test(document.querySelector('.lay-insp .board-words')?.textContent || ''), undefined, { timeout: 4000 });
    // Its four-slot choice is off for Mini-ITX.
    assert.equal(await page.locator('.lay-insp .board-dimms input[value="4"]').isDisabled(), true);

    // The device's LED layout tab: the same setting.
    await page.goto(`${h.url}/#/devices/${enc(BOARD)}/layout`);
    await shows(page, 'devices');
    const tab = page.locator('cd-devices-page .board-shape');
    await tab.waitFor({ timeout: 8000 });
    assert.match(await tab.locator('.board-words').innerText(), /^Mini-ITX/);
    await tab.locator('select[aria-label="Screen"]').selectOption('io_cover');
    await soon(() => state[BOARD].board?.screen === 'io_cover', 'the screen is saved');
    await tab.getByRole('switch', { name: 'Lit chipset' }).click();
    await soon(() => state[BOARD].board?.chipset_rgb === true, 'the lit chipset is saved');
    assert.equal(state[BOARD].board.form, 'mini_itx', 'the rest kept');
    // Back to a plain board.
    await tab.getByRole('button', { name: 'Plain ATX' }).click();
    await soon(() => state[BOARD].board === null, 'back to the default');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
