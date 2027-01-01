// Lighting › Effects (pages/lighting-effects.js, a mode of the canvas of
// pages/lighting-canvas.js) in the whole website: the canvas filling the page
// under the header, the layers docked on the left, the inspector over the
// stage's right edge only while something is selected (one layer opens
// selected; ×, Escape and a click on the empty stage close it), and on a
// phone the stage first; the left panel folding behind a button on a narrow
// window; Effects and Arrange one canvas, the switch keeping the stage's view
// and the old addresses working; One colour; an effect in the accent colour,
// its own colours kept, its pictures in the accent; the effect library behind the
// layer's effect and Add layer, over the stage, styles inside their effect,
// picking what is in use changing nothing and a pick one step to undo; undo
// and redo, with Ctrl+Z and Ctrl+Y; the picker of events behind Add reaction;
// the reactions one row per game, a game opening in the inspector with its
// pack and its events, a reaction inside it with Back, the game's switch, and
// the link to a reaction; a reaction that stays on while its event's state
// lasts (a game's, a signal event's), or another signal, and a steady colour;
// quick lighting's notice, with Back and Add to effects (a layer in the
// editor, to undo); and the states: loading, a failure with Try again, no
// layers, no devices.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { raw, reply, skipReason, start, until } from './harness.js';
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

const DEVICES = [
  device('virtual:keyboard', 'Q6 HE 8K', 'keyboard', { zones: [zone('Keys', 108)] }),
  device('virtual:hub', 'Fan hub', 'fan', { zones: [zone('Fan 1', 24), zone('Fan 2', 24)] }),
];
/** Where `n` LEDs sit in a row across `p`, as parts of the canvas (`W` by `H`). @param {any} p @param {number} n */
const row = (p, n, W = 400, H = 200) => Array.from({ length: n }, (_, k) => [(p.x + ((k + 0.5) / n) * p.w) / W, (p.y + p.h / 2) / H]);
const KEYS = { x: 20, y: 100, w: 200, h: 70, rotation: 0 };
const HUB = { x: 260, y: 30, w: 120, h: 60, rotation: 0 };
const LAYOUT = {
  canvas: [400, 200],
  devices: [
    { id: 'virtual:keyboard', name: 'Q6 HE 8K', kind: 'keyboard', led_start: 0, led_count: 108, placement: KEYS },
    { id: 'virtual:hub', name: 'Fan hub', kind: 'fan', led_start: 108, led_count: 48, placement: HUB },
  ],
  leds: [...row(KEYS, 108), ...row(HUB, 48)],
};

/** The catalogue (`GET /api/effects`): speed and direction say how they show. */
const EFFECTS = {
  effects: [
    { kind: 'solid', name: 'Solid colour', description: 'One colour everywhere.', example: { type: 'solid', color: '#ff7800' }, params: [{ key: 'color', kind: 'color', label: 'Colour', help: '' }] },
    {
      kind: 'rainbow_wave', name: 'Rainbow wave', description: 'Colours that move.', example: { type: 'rainbow_wave', speed: 0.2, angle: 0 },
      params: [
        { key: 'speed', kind: 'number', label: 'Speed', help: '', min: -2, max: 2, step: 0.01, default: 0.2, show: 'speed' },
        { key: 'angle', kind: 'number', label: 'Direction', help: '', min: 0, max: 360, step: 1, default: 0, show: 'direction', unit: '°' },
        { key: 'palette', kind: 'palette', label: 'Palette', help: '' },
        { key: 'scale', kind: 'number', label: 'Waves across canvas', help: 'How many times the effect fits across your setup', min: 0.1, max: 4, step: 0.01, default: 1, marks: [[1, 'One wave'], [2, 'Two waves']] },
      ],
    },
    { kind: 'breathing', name: 'Breathing', description: 'Slow fade in and out.', example: { type: 'breathing', color: '#00aaff' }, params: [{ key: 'color', kind: 'color', label: 'Colour', help: '' }] },
    // Kept for layers saved with it; menus don't offer it.
    { kind: 'gradient', name: 'Gradient', description: 'A palette across the canvas.', retired: true, example: { type: 'gradient', palette: 'sunset' }, params: [] },
  ],
  blend_modes: ['normal', 'add', 'multiply', 'screen', 'lighten', 'darken'],
  palettes: ['rainbow', 'ocean', 'sunset'],
  reactions: [
    { kind: 'flash', name: 'Flash', description: 'Everything flashes.', example: { type: 'flash', color: '#ffffff', duration_ms: 450 }, params: [{ key: 'color', kind: 'color', label: 'Colour' }] },
  ],
};

const SCENE = () => ({
  layers: [
    { name: 'Base', enabled: true, effect: { type: 'rainbow_wave', speed: 0.2, angle: 0 }, blend: 'normal', opacity: 1, devices: null },
    { name: 'Glow', enabled: true, effect: { type: 'breathing', color: '#00aaff' }, blend: 'screen', opacity: 0.8, devices: ['virtual:keyboard'] },
  ],
  reactions: [{ enabled: true, event: 'key_press', effect: { type: 'flash', color: '#ffbe00', duration_ms: 450 }, devices: null, scale_by_value: false }],
  devices: {},
});

/**
 * The service's answers, the linked scene kept as the service keeps it; `puts`
 * lists the scenes sent. `scene` may be a function (to fail, or to be slow).
 * @param {{ scene?: any, devices?: any[], layout?: any, more?: Record<string, unknown> }} [opts]
 */
function service({ scene = SCENE(), devices = DEVICES, layout = LAYOUT, more = {} } = {}) {
  /** @type {any[]} */
  const puts = [];
  const state = { scene, fail: false };
  const api = pretend({
    '/api/devices': devices,
    '/api/layout': layout,
    '/api/effects': EFFECTS,
    '/api/signals': { catalog: [{ name: 'gpu.temp', description: 'GPU temperature', unit: '°C', range: [30, 90] }], sensors: [], signals: { 'gpu.temp': 55 } },
    '/api/thresholds': { thresholds: [{ event: 'gpu_hot', signal: 'gpu.temp', above: 80 }], status: [] },
    '/api/scene/clock': { speed: 1, hold_s: 180 },
    '/api/lighting/library': { looks: [], palettes: [] },
    '/api/scene': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (state.fail) return reply(503, { error: 'Candela is starting' });
      if (method === 'PUT') { state.scene = body; puts.push(body); return { ok: true }; }
      return state.scene;
    },
    ...more,
  });
  return { api, puts, state };
}

/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what, timeout = 6000) {
  const t0 = Date.now();
  while (!fn() && Date.now() - t0 < timeout) await new Promise((ok) => setTimeout(ok, 50));
  assert.ok(fn(), what);
}

/** Opens Lighting › Effects and waits for its layers (or `ready`). @param {import('playwright-core').Page} page @param {string} base @param {string} [ready] */
async function open(page, base, ready = '[data-part="layers"] .item') {
  await page.goto(`${base}/#/lighting`);
  await shows(page, 'lighting');
  // (Attached: on a narrow window the layers' panel is folded away.)
  if (ready) await page.waitForSelector(ready, { timeout: 8000, state: 'attached' });
}

/** The columns' boxes and whether anything is wider than the window. @param {import('playwright-core').Page} page */
const measure = (page) => page.evaluate(() => {
  /** @param {string} sel */
  const box = (sel) => {
    const el = document.querySelector(sel);
    if (!el) return null;
    const r = el.getBoundingClientRect();
    if (el.closest('[hidden]')) return null;
    return { left: Math.round(r.left), right: Math.round(r.right), top: Math.round(r.top), bottom: Math.round(r.bottom), width: Math.round(r.width), height: Math.round(r.height), shown: r.width > 0 && r.height > 0 && getComputedStyle(el).display !== 'none' };
  };
  return {
    over: document.documentElement.scrollWidth - innerWidth,
    side: box('.lt-left'), main: box('.lt-main'), insp: box('.lt-right'), stage: box('.lt-stage > .stage'), bar: box('[data-part="toolbar"]'),
    height: innerHeight,
  };
});

describe('Lighting › Effects', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  for (const [width, height] of [[1280, 800], [1920, 1080], [3840, 2160]]) {
    test(`${width} px: the canvas fills the page under the header, the layers docked on the left, the inspector over the stage only while something is selected`, async () => {
      const { api } = service();
      const { page, problems, context } = await h.page({ width, height, scheme: 'dark', api });
      await liveService(page);
      await open(page, h.url);
      let m = await measure(page);
      assert.equal(m.over, 0, 'no page wider than the window');
      assert.ok(m.side && m.main && m.stage, 'the panel and the stage');
      assert.equal(m.insp, null, 'two layers: nothing selected, no inspector');
      assert.ok(m.side.right <= m.main.left, `the panel, then the stage: ${JSON.stringify([m.side, m.main])}`);
      assert.ok(m.side.width >= 230 && m.side.width <= 420, `a panel of 240 to 420 px: ${m.side.width}`);
      assert.ok(m.height - m.stage.bottom <= 2, `the stage reaches the window's bottom: ${m.stage.bottom} of ${m.height}`);
      assert.ok(m.bar.bottom <= m.stage.top + 1 && m.bar.height <= 48, `one line of tools on top: ${JSON.stringify(m.bar)}`);
      const barLine = await page.locator('[data-part="toolbar"]').evaluate((el) => el.scrollWidth <= el.clientWidth);
      assert.ok(barLine, 'the toolbar fits in its line');
      // The header: the title, no tabs and no line under it; saved or not, undo, redo and the looks at its end.
      assert.equal(await page.locator('cd-page-header .shell-title-text').innerText(), 'Lighting');
      assert.equal(await page.locator('cd-page-header cd-tabs').count(), 0);
      assert.equal(await page.locator('cd-page-header .shell-description').count(), 0);
      assert.equal(await page.locator('cd-page-header [data-part="tools"] [data-role="undo"]').count(), 1);
      assert.equal(await page.locator('cd-page-header [data-part="tools"] [data-role="looks"]').count(), 1);
      // Effects | Arrange at the toolbar's start.
      assert.equal(await page.locator('[data-part="toolbar"] cd-segmented[data-part="mode"] input:checked').getAttribute('value'), 'effects');
      // One colour is the side nav's Quick lighting here: no second row of swatches.
      assert.equal(await page.locator('.lt-page [data-part="one-colour"]').count(), 0);
      const headBottom = await page.evaluate(() => document.querySelector('cd-page-header')?.getBoundingClientRect().bottom ?? 0);
      assert.ok(m.main.top - headBottom <= 24, `the canvas starts under the header: ${m.main.top} after ${headBottom}`);
      // A layer selected: the inspector over the stage's right edge, the stage's size as it was.
      await page.locator('[data-part="layers"] .item', { hasText: 'Glow' }).locator('.item-main').click();
      await page.waitForSelector('.lt-right .insp-head', { timeout: 8000 });
      const was = m.stage;
      m = await measure(page);
      assert.ok(m.insp && Math.abs(m.insp.right - m.main.right) <= 1 && m.insp.top >= m.bar.bottom - 1, `the inspector over the stage's right edge: ${JSON.stringify(m.insp)}`);
      assert.ok(m.insp.width >= 300 && m.insp.width <= 380, `the inspector's width: ${m.insp.width}`);
      assert.deepEqual([m.stage.width, m.stage.height], [was.width, was.height], 'the stage keeps its size');
      // Nothing twice: the master brightness is the sidebar's Now block's, a layer's
      // speed the inspector's, the looks the menu's (no column of their own).
      assert.equal(await page.locator('.lt-page input[type="range"][aria-label*="rightness"], .lt-page .fx-looks, [data-part="layers"] [data-role="speed"]').count(), 0);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('the list of layers grows with the window, so a long name fits: 240 px at least, 420 at most', async () => {
    const { api } = service();
    for (const [width, want] of [[1280, 240], [1440, 259], [2560, 420]]) {
      const { page, problems, context } = await h.page({ width, height: 900, scheme: 'light', api });
      await liveService(page);
      await open(page, h.url);
      await page.waitForSelector('.lt-left', { timeout: 8000 });
      const w = await page.locator('.lt-left').evaluate((e) => Math.floor(e.getBoundingClientRect().width));
      assert.equal(w, want, `${width} px`);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('1440 px with a layer picked: Fit keeps every device left of the inspector, and picking another layer doesn’t move the view', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, scheme: 'light', api });
    await liveService(page);
    await open(page, h.url);
    await page.waitForSelector('.lt-stage .dev-box', { state: 'attached', timeout: 8000 });
    /** The devices' boxes, the inspector's left edge and the view. */
    const look = () => page.evaluate(() => {
      const insp = document.querySelector('.lt-right');
      const left = insp && !insp.closest('[hidden]') ? insp.getBoundingClientRect().left : Infinity;
      const boxes = [...document.querySelectorAll('.lt-stage .dev-box')].map((b) => b.getBoundingClientRect()).filter((r) => r.width > 0);
      return { left, right: Math.max(...boxes.map((r) => r.right)), n: boxes.length, view: boxes.map((r) => Math.round(r.left)).join(',') };
    });
    await page.locator('[data-part="layers"] .item', { hasText: 'Glow' }).locator('.item-main').click();
    await page.waitForSelector('.lt-right .insp-head', { timeout: 8000 });
    await page.waitForTimeout(400);
    const a = await look();
    assert.ok(a.n > 0, 'devices on the stage');
    assert.ok(a.right <= a.left + 1, `every device left of the inspector: ${a.right} and ${a.left}`);
    // Another layer: the view stays.
    const other = page.locator('[data-part="layers"] .item').filter({ hasNotText: 'Glow' }).first().locator('.item-main');
    await other.click();
    await page.waitForTimeout(400);
    assert.equal((await look()).view, a.view, 'the view didn’t move');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: the stage, then the inspector, then the layers, nothing past the window', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', api, touch: true });
    await liveService(page);
    await open(page, h.url);
    await page.locator('[data-part="layers"] .item', { hasText: 'Base' }).locator('.item-main').click();
    await page.waitForSelector('.lt-right .insp-head', { timeout: 8000 });
    const m = await measure(page);
    assert.equal(m.over, 0, 'no page wider than the window');
    assert.ok(m.main && m.side && m.insp && m.stage);
    assert.ok(m.stage.bottom <= m.insp.top && m.main.bottom <= m.side.top, `one after the other: ${JSON.stringify([m.stage, m.insp, m.side])}`);
    for (const b of [m.main, m.side, m.insp]) assert.ok(b.width >= 340, `each takes the width: ${b.width}`);
    // No side nav, so no Quick lighting beside the page: One colour is a row of its own.
    assert.equal(await page.getByRole('group', { name: 'One colour for everything' }).count(), 1);
    // Nothing in the page reaches past its right edge.
    const outside = await page.evaluate(() => [...document.querySelectorAll('.lt-page *')].filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.right > innerWidth + 1 && !el.closest('.stage, [data-part="toolbar"]');
    }).map((el) => el.tagName.toLowerCase() + (typeof el.className === 'string' && el.className ? `.${el.className.split(' ')[0]}` : '')).slice(0, 5));
    assert.deepEqual(outside, []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('One colour beside the rail: one click lights everything in it, the other layers hidden, and Undo puts them back', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 1000, height: 900, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    const group = page.getByRole('group', { name: 'One colour for everything' });
    await group.getByRole('button', { name: 'Red' }).click();
    await soon(() => puts.length > 0, 'the scene is saved');
    const sent = puts.at(-1);
    assert.deepEqual(sent.layers[0].effect, { type: 'solid', color: '#ff2020' });
    assert.equal(sent.layers[1].enabled, false, 'the other layer is hidden');
    assert.equal(sent.reactions.length, 1, 'reactions stay');
    await page.locator('cd-toast').getByRole('button', { name: 'Undo' }).click();
    await soon(() => puts.length > 1 && puts.at(-1).layers[0].effect.type === 'rainbow_wave', 'Undo puts the layers back');
    assert.equal(puts.at(-1).layers[1].enabled, true);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('quick lighting: a notice while a quick look covers the profile; Add to effects puts it on top as a layer to undo; Back ends it', async () => {
    /** @type {any} */
    let quick = { name: 'Rainbow wave', effect: { type: 'rainbow_wave', speed: 0.25 } };
    const deletes = [];
    const { api, puts } = service({
      more: {
        '/api/profiles': () => ({ active: 'Default', selected: 'Default', profiles: ['Default'], quick }),
        'GET /api/lighting/quick': () => ({ quick, profile: 'Default' }),
        'PUT /api/lighting/quick': (/** @type {any} */ r) => { quick = r.body; return { quick, profile: 'Default' }; },
        'DELETE /api/lighting/quick': () => { deletes.push(quick); quick = null; return { quick, profile: 'Default' }; },
      },
    });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    const notice = page.locator('cd-banner.fx-quick-notice');
    await notice.waitFor();
    assert.match(await notice.innerText(), /Quick lighting: Rainbow wave covers Default/);
    // The editor shows the profile's own layers, untouched.
    assert.equal(await page.locator('[data-part="layers"] .item').count(), 2);
    assert.equal(puts.length, 0, 'nothing saved');

    // Add to effects: a layer on top in the editor (saved into the profile), and the cover ends.
    await notice.getByRole('button', { name: 'Add to effects' }).click();
    await soon(() => puts.length > 0, 'the scene is saved with the layer');
    const sent = puts.at(-1);
    assert.deepEqual(sent.layers.map((/** @type {any} */ l) => l.name), ['Base', 'Glow', 'Rainbow wave']);
    assert.equal(sent.layers[2].effect.type, 'rainbow_wave');
    assert.equal(sent.layers[2].effect.speed, 0.25);
    await soon(() => deletes.length === 1, 'the cover ends');
    await notice.waitFor({ state: 'detached' });
    assert.equal(await page.locator('cd-page-header [data-part="tools"] [data-role="undo"]').isDisabled(), false);
    // Undo, as for Add layer.
    await page.locator('cd-toast').getByRole('button', { name: 'Undo' }).click();
    await soon(() => puts.at(-1).layers.length === 2, 'Undo takes the layer away');

    // A quick look again (from the Now block): the notice's Back ends it, the profile unchanged.
    const saved = puts.length;
    await page.locator('cd-nav .shell-now-sum').click();
    await page.locator('#shell-now cd-now').getByRole('button', { name: 'Breathing, blue' }).click();
    await notice.waitFor();
    assert.match(await notice.innerText(), /Breathing, blue/);
    await notice.getByRole('button', { name: 'Back to Default' }).click();
    await notice.waitFor({ state: 'detached' });
    assert.equal(deletes.length, 2);
    assert.equal(puts.length, saved, 'the profile’s layers are not saved again');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('One colour in the accent: first in the row, a layer that follows it', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 1000, height: 900, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    const group = page.getByRole('group', { name: 'One colour for everything' });
    assert.equal(await group.getByRole('button').first().getAttribute('aria-label'), 'Accent colour');
    await group.getByRole('button', { name: 'Accent colour' }).click();
    await soon(() => puts.length > 0, 'the scene is saved');
    const { name, effect, accent } = puts.at(-1).layers[0];
    assert.deepEqual({ name, effect, accent }, { name: 'Accent colour', effect: { type: 'solid', color: '#2669ff' }, accent: true });
    await page.locator('cd-toast').getByText('Everything is in the accent colour now; 1 other layer hidden.').waitFor({ timeout: 4000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Accent colour: one switch where an effect’s colours are; they give way to it and come back; the pictures show the accent', async () => {
    const { api, puts } = service({ scene: { ...SCENE(), layers: [
      { name: 'Base', enabled: true, effect: { type: 'rainbow_wave', speed: 0.2, angle: 0, palette: 'sunset' }, blend: 'normal', opacity: 1, devices: null },
      { name: 'Cycle', enabled: true, effect: { type: 'spectrum_cycle' }, blend: 'normal', opacity: 1, devices: null },
    ] }, more: { '/api/effects': { ...EFFECTS, effects: [...EFFECTS.effects,
      { kind: 'spectrum_cycle', name: 'Spectrum cycle', description: 'Through every hue.', example: { type: 'spectrum_cycle' }, params: [] }] } } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, scheme: 'dark', api });
    const live = await liveService(page);
    await open(page, h.url);
    const layers = page.locator('[data-part="layers"]');
    const insp = page.locator('.lt-right');
    /** The mean colour of a canvas: red, green, blue. @param {import('playwright-core').Locator} l */
    const mean = (l) => l.evaluate((/** @type {HTMLCanvasElement} */ c) => {
      const d = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d')).getImageData(0, 0, c.width, c.height).data;
      const sum = [0, 0, 0];
      for (let i = 0; i < d.length; i += 4) for (let k = 0; k < 3; k++) sum[k] += d[i + k];
      return sum.map((v) => Math.round(v / (d.length / 4)));
    });
    const isBlue = (/** @type {number[]} */ [r, g, b]) => b > g && g > r;
    const row = layers.locator('.item', { hasText: 'Base' });
    // An effect with no colours of its own has no such switch.
    await layers.locator('.item', { hasText: 'Cycle' }).locator('.item-main').click();
    await insp.locator('.insp-effect[aria-label="Choose an effect (now Spectrum cycle)"]').waitFor({ timeout: 4000 });
    assert.equal(await insp.getByRole('switch', { name: 'Accent colour' }).count(), 0);

    await row.locator('.item-main').click();
    const sw = insp.getByRole('switch', { name: 'Accent colour' });
    await sw.waitFor({ timeout: 4000 });
    assert.equal(await sw.isChecked(), false);
    assert.equal(await insp.locator('.pal-chip').isVisible(), true);
    assert.equal(isBlue(await mean(row.locator('canvas'))), false, 'sunset');
    // What it does is behind its "?".
    await insp.getByRole('button', { name: 'About Accent colour' }).click();
    assert.match(await page.locator('.tip-body').innerText(), /Its own colours are kept/);
    await page.keyboard.press('Escape');

    await sw.focus();
    await page.keyboard.press('Space');
    await soon(() => puts.at(-1)?.layers[0].accent === true, 'the switch is saved');
    assert.equal(puts.at(-1).layers[0].effect.palette, 'sunset', 'its own colours stay in the effect');
    assert.equal(await insp.locator('.pal-chip').isVisible(), false, 'the palette gives way');
    assert.equal(await insp.locator('.form > .lab', { hasText: 'Speed' }).first().isVisible(), true, 'its other settings stay');
    assert.equal(await page.evaluate(() => document.activeElement?.closest('cd-switch')?.getAttribute('data-role')), 'accent', 'the focus stays on the switch');
    assert.equal(isBlue(await mean(row.locator('canvas'))), true, 'the layer’s picture');
    await until(page, () => {
      const c = /** @type {HTMLCanvasElement} */ (document.querySelector('.lt-right .insp-effect canvas'));
      const px = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d')).getImageData(c.width >> 1, c.height >> 1, 1, 1).data;
      return px[2] > px[1] && px[1] > px[0];
    });

    // The library shows what a pick makes: every picture in the accent.
    await insp.locator('.insp-effect').click();
    const lib = page.locator('.lt-library [data-part="effect-library"]');
    await lib.waitFor({ timeout: 4000 });
    for (const kind of ['rainbow_wave', 'solid', 'breathing']) assert.equal(isBlue(await mean(lib.locator(`.fxp-item[data-kind="${kind}"] .fxp-art canvas`))), true, kind);
    await lib.locator('.fxp-item[data-kind="solid"] .fxp-main').click();
    await soon(() => puts.at(-1)?.layers[0].effect.type === 'solid', 'the effect is saved');
    assert.equal(puts.at(-1).layers[0].accent, true, 'another effect stays in the accent');
    assert.equal(await sw.isChecked(), true);
    assert.equal(await insp.locator('.color-field, input[type="color"]').first().isVisible(), false);

    // The accent changes: the pictures follow, nothing is saved.
    const saved = puts.length;
    const a = await page.evaluate(() => fetch('/api/appearance').then((r) => r.json()));
    live.send({ type: 'appearance', appearance: { ...a, led_accent: '#ff2020' } });
    await until(page, () => {
      const c = /** @type {HTMLCanvasElement} */ (document.querySelector('[data-part="layers"] .item:last-child canvas'));
      const px = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d')).getImageData(c.width >> 1, c.height >> 1, 1, 1).data;
      return px[0] === 255 && px[2] === 32;
    });
    assert.equal(puts.length, saved);

    // The album cover's switch: its colours while a song plays, before the accent's.
    const corner = (/** @type {string} */ hex) => until(page, (want) => {
      const c = /** @type {HTMLCanvasElement} */ (document.querySelector('[data-part="layers"] .item:last-child canvas'));
      const px = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d')).getImageData(c.width >> 1, c.height >> 1, 1, 1).data;
      return `#${[...px.slice(0, 3)].map((v) => v.toString(16).padStart(2, '0')).join('')}` === want;
    }, hex);
    const album = insp.getByRole('switch', { name: 'Album cover' });
    await album.click();
    await soon(() => puts.at(-1)?.layers[0].album === true && puts.at(-1).layers[0].accent === true, 'saved beside the accent');
    live.send({ type: 'status', album: ['#00c853', '#2962ff'] });
    await corner('#00c853');
    live.send({ type: 'status', album: [] });
    await corner('#ff2020');
    await album.click();
    await soon(() => !('album' in puts.at(-1).layers[0]), 'off: gone from the layer');

    // Off: its own colour again, and no trace of the switch in what is saved.
    await sw.click();
    await soon(() => puts.length > saved && !('accent' in puts.at(-1).layers[0]), 'the switch is gone from the layer');
    assert.deepEqual(puts.at(-1).layers[0].effect, { type: 'solid', color: '#ff7800' });
    assert.equal(await insp.locator('.color-field, input[type="color"]').first().isVisible(), true);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('an effect’s setting in two lines: its name with "?" and its value in words, then the control', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    await page.locator('[data-part="layers"] .item', { hasText: 'Base' }).locator('.item-main').click();
    const lab = page.locator('.lt-right .form > .lab', { hasText: 'Waves across canvas' });
    await lab.waitFor({ timeout: 4000 });
    assert.equal(await lab.locator('.lab-word').innerText(), 'One wave');
    // The help is behind "?", not a line under the control; the control's own words are not shown twice.
    const ctl = lab.locator('xpath=following-sibling::div[1]');
    assert.equal(await ctl.locator('p.help').count(), 0);
    assert.equal(await ctl.locator('.fader-words').isVisible(), false);
    await lab.getByRole('button', { name: 'About waves across canvas' }).click();
    assert.match(await page.locator('.popover .tip-body, .tip .tip-body').first().innerText(), /How many times the effect fits/);
    await page.keyboard.press('Escape');
    // The words follow the control.
    await ctl.locator('input[type="range"]').fill('2');
    await page.waitForFunction(() => [...document.querySelectorAll('.lt-right .lab-word')].some((e) => e.textContent === 'Two waves'), null, { timeout: 4000 });
    // Speed: its word beside the name, no Still…Fast scale under the slider.
    const speed = page.locator('.lt-right .form > .lab', { hasText: 'Speed' }).first();
    assert.ok((await speed.locator('.lab-word').innerText()).length > 0);
    assert.equal(await page.locator('.lt-right .pc-scale').first().isVisible(), false);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the layer’s effect opens the effect library over the stage: grouped, searchable, its styles inside it; Escape changes nothing, a pick changes the effect', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await liveService(page);
    await open(page, h.url);
    await page.locator('[data-part="layers"] .item', { hasText: 'Base' }).locator('.item-main').click();
    // One palette picker: the chip, whose list has every palette.
    await page.locator('.lt-right .pal-chip').waitFor({ timeout: 4000 });
    assert.equal(await page.locator('.lt-right .pal-chip').count(), 1);
    assert.equal(await page.locator('.lt-right .pal-tile, .lt-right [role="radiogroup"][aria-label="Palettes"]').count(), 0, 'no row of palette chips beside it');
    await page.locator('.lt-right .pal-chip').click();
    const offered = await page.locator('.pal-list .pal-opt').allInnerTexts();
    for (const name of ['Rainbow', 'Ocean', 'Sunset', 'Custom…']) assert.ok(offered.includes(name), `the list has ${name}: ${offered}`);
    await page.keyboard.press('Escape');
    const change = page.getByRole('button', { name: 'Choose an effect (now Rainbow wave)' });
    await change.click();
    const menu = page.locator('.lt-library [data-part="effect-library"]');
    await menu.waitFor({ timeout: 4000 });
    // Grouped as the gallery is, the one in use marked and focused.
    assert.deepEqual(await menu.locator('.fxp-group-h').evaluateAll((els) => els.map((el) => el.firstChild?.textContent)), ['Colour', 'Motion']);
    assert.equal(await menu.locator('.fxp-main[aria-current="true"]').getAttribute('data-role'), 'pick');
    assert.equal(await menu.locator('.fxp-item.on').getAttribute('data-kind'), 'rainbow_wave');
    assert.equal(await page.evaluate(() => document.activeElement?.closest('.fxp-item')?.getAttribute('data-kind')), 'rainbow_wave');
    assert.equal(await menu.locator('.fxp-item[data-kind="gradient"]').count(), 0, 'a retired effect isn’t offered');
    assert.equal(await menu.locator('.fxp-item[data-kind="breathing"]').count(), 1);
    // Watercolour is a style inside Rainbow wave, not an effect of its own.
    assert.deepEqual(await menu.locator('.fxp-item[data-kind="rainbow_wave"] .fxp-style').evaluateAll((els) => els.map((el) => el.textContent?.replace(', in use', ''))), ['Default', 'Watercolour']);
    assert.equal(await menu.locator('.fxp-item[data-kind="rainbow_wave"] .fxp-style[aria-current="true"]').getAttribute('data-style'), 'default');
    assert.equal(await menu.locator('.fxp-name', { hasText: 'Watercolour wave' }).count(), 0, 'no look-alike entry');
    assert.equal(await menu.locator('select').count(), 0, 'no select menu in it');
    await menu.getByRole('searchbox', { name: 'Search effects' }).fill('solid');
    await until(page, () => document.querySelectorAll('.lt-library .fxp-item').length === 1);
    const before = puts.length;
    await page.keyboard.press('Escape');
    await page.waitForSelector('.lt-right .insp-effect', { timeout: 4000 });
    assert.equal(await menu.count(), 0, 'the library closed');
    assert.equal(await page.evaluate(() => document.activeElement?.classList.contains('insp-effect')), true, 'the focus back on the effect');
    // Speed in words on the settings, beside its name.
    assert.match(await page.locator('.lt-right .lab[data-show="speed"] .lab-word').innerText(), /Calm|Slow|Medium|Fast|Still/);
    await new Promise((ok) => setTimeout(ok, 400));
    assert.equal(puts.length, before, 'Escape changed nothing');
    await change.click();
    await menu.locator('.fxp-item[data-kind="solid"] .fxp-main').click();
    await page.waitForSelector('.lt-right .insp-effect[aria-label="Choose an effect (now Solid colour)"]', { timeout: 4000 });
    await soon(() => puts.some((s) => s.layers[0].effect.type === 'solid'), 'the new effect is saved');
    // A style: one click on it, inside its effect.
    await page.getByRole('button', { name: 'Choose an effect (now Solid colour)' }).click();
    await menu.locator('.fxp-item[data-kind="rainbow_wave"] .fxp-style[data-style="watercolour"]').click();
    await soon(() => { const l = puts.at(-1)?.layers[0]; return l?.effect.type === 'rainbow_wave' && l.effect.palette === 'pastel' && l.effect.flow === 0.5; }, 'the style is saved');
    await page.getByRole('button', { name: 'Choose an effect (now Rainbow wave in Watercolour)' }).waitFor({ timeout: 4000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('changing a watercolour wave: Rainbow wave goes back to its default, what is in use changes nothing, undo puts it back', async () => {
    // The owner's bug: the effect menu marked Rainbow wave on a Watercolour wave,
    // so picking Rainbow wave did nothing; picking Watercolour wave again put its
    // palette back over the one chosen since; a palette went along to the next effect.
    const scene = SCENE();
    scene.layers[0].effect = { type: 'rainbow_wave', speed: 0.08, angle: 90, palette: 'pastel', flow: 0.5, scale: 0.7, softness: 1 };
    scene.layers[0].name = 'Watercolour wave';
    const { api, puts } = service({ scene });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    await page.locator('[data-part="layers"] .item', { hasText: 'Watercolour wave' }).locator('.item-main').click();
    const change = page.locator('.lt-right .insp-effect');
    await change.waitFor({ timeout: 4000 });
    assert.equal(await change.getAttribute('aria-label'), 'Choose an effect (now Rainbow wave in Watercolour)');
    const menu = page.locator('.lt-library [data-part="effect-library"]');
    const wave = menu.locator('.fxp-item[data-kind="rainbow_wave"]');
    /** Waits a moment and checks nothing was saved meanwhile. @param {number} n */
    const nothingSaved = async (n) => { await new Promise((ok) => setTimeout(ok, 500)); assert.equal(puts.length, n, 'nothing saved'); };

    // The style in use is marked, not only the effect.
    await change.click();
    assert.equal(await wave.locator('.fxp-style[aria-current="true"]').getAttribute('data-style'), 'watercolour');
    // Picking the effect in use, or its style in use, changes nothing.
    let n = puts.length;
    await wave.locator('.fxp-main').click();
    await change.waitFor();
    await nothingSaved(n);
    await change.click();
    await wave.locator('.fxp-style[data-style="watercolour"]').click();
    await change.waitFor();
    await nothingSaved(n);

    // Default: back to Rainbow wave as it comes; the direction stays.
    await change.click();
    await wave.locator('.fxp-style[data-style="default"]').click();
    await soon(() => puts.length > n && puts.at(-1).layers[0].effect.palette !== 'pastel', 'back to the default style');
    let e = puts.at(-1).layers[0].effect;
    assert.equal(e.type, 'rainbow_wave');
    assert.equal(e.flow, undefined, 'no watercolour flow');
    assert.equal(e.speed, 0.2, 'the example’s speed');
    assert.equal(e.angle, 90, 'the direction stays');
    assert.equal(puts.at(-1).layers[0].name, 'Rainbow wave', 'the name followed the style');
    await page.getByRole('button', { name: 'Choose an effect (now Rainbow wave)' }).waitFor({ timeout: 4000 });

    // Undo: the watercolour wave again, in one step.
    await page.locator('[data-part="tools"] cd-button[data-role="undo"]').click();
    await soon(() => puts.at(-1).layers[0].effect.palette === 'pastel', 'Undo puts the style back');
    assert.equal(puts.at(-1).layers[0].effect.flow, 0.5);

    // A palette picked since stays when the style in use is picked again.
    await page.locator('[data-part="layers"] .item', { hasText: 'Watercolour wave' }).locator('.item-main').click();
    await page.locator('.lt-right .pal-chip').click();
    await page.locator('.pal-list .pal-opt', { hasText: 'Ocean' }).click();
    await soon(() => puts.at(-1).layers[0].effect.palette === 'ocean', 'the ocean palette is saved');
    n = puts.length;
    await change.click();
    assert.equal(await wave.locator('.fxp-style[aria-current="true"]').getAttribute('data-style'), 'default', 'with a palette of its own it is the default style');
    await wave.locator('.fxp-style[data-style="default"]').click();
    await change.waitFor();
    await nothingSaved(n);
    assert.equal(puts.at(-1).layers[0].effect.palette, 'ocean');

    // Another effect starts as the picker shows it, not with this palette.
    await change.click();
    await menu.locator('.fxp-item[data-kind="breathing"] .fxp-main').click();
    await soon(() => puts.at(-1).layers[0].effect.type === 'breathing', 'Breathing is saved');
    await change.click();
    await wave.locator('.fxp-main').click();
    await soon(() => puts.at(-1).layers[0].effect.type === 'rainbow_wave', 'Rainbow wave is saved');
    e = puts.at(-1).layers[0].effect;
    assert.equal(e.palette, undefined, 'not the ocean of before');
    assert.equal(e.angle, 0, 'Rainbow wave as it comes');

    // The keyboard: the search finds a style, Enter picks it; Escape changes nothing.
    await change.click();
    await menu.getByRole('searchbox', { name: 'Search effects' }).fill('watercol');
    assert.equal(await menu.locator('.fxp-style.match').getAttribute('data-style'), 'watercolour', 'the style found is shown');
    await page.keyboard.press('Enter');
    await soon(() => puts.at(-1).layers[0].effect.palette === 'pastel', 'Enter picks the style found');
    n = puts.length;
    await change.click();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Escape');
    await change.waitFor();
    await nothingSaved(n);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Add layer: the same library, over the stage; a style adds the effect in it, named after it', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await liveService(page);
    await open(page, h.url);
    const add = page.locator('[data-part="layers"] .panel-head').getByRole('button', { name: 'Add layer' });
    await add.click();
    const dlg = page.locator('.lt-library [data-part="effect-library"]');
    await dlg.waitFor({ timeout: 4000 });
    assert.equal(await dlg.locator('.fxp-title').innerText(), 'Add a layer');
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label')), 'Search effects', 'nothing in use: the search first');
    assert.deepEqual(await dlg.locator('.fxp-cat').evaluateAll((els) => els.map((el) => el.firstChild?.textContent)), ['All', 'Colour', 'Motion']);
    assert.deepEqual(await dlg.locator('.fxp-item[data-kind="rainbow_wave"] .fxp-style').allInnerTexts(), ['Default', 'Watercolour']);
    assert.equal(await dlg.locator('.fxp-main[aria-current="true"]').count(), 0);
    // Escape adds nothing.
    const n = puts.length;
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('.lt-library [data-part="effect-library"]'));
    await new Promise((ok) => setTimeout(ok, 400));
    assert.equal(puts.length, n, 'Escape added nothing');
    await add.click();
    await dlg.locator('.fxp-item[data-kind="rainbow_wave"] .fxp-style[data-style="watercolour"]').click();
    await soon(() => puts.some((s) => s.layers.length === 3), 'the layer is added');
    const added = puts.at(-1).layers[2];
    assert.equal(added.name, 'Watercolour wave');
    assert.equal(added.effect.palette, 'pastel');
    assert.equal(added.effect.flow, 0.5);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('undo and redo: the buttons in the page’s header and Ctrl+Z, Ctrl+Y', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    const undo = page.locator('[data-part="tools"] cd-button[data-role="undo"]');
    const redo = page.locator('[data-part="tools"] cd-button[data-role="redo"]');
    assert.equal(await undo.evaluate((el) => /** @type {any} */ (el).disabled), true, 'nothing to undo yet');
    // Hide the Glow layer.
    await page.locator('[data-part="layers"] .item', { hasText: 'Glow' }).locator('input[type="checkbox"]').first().click({ force: true });
    await soon(() => puts.some((s) => s.layers[1].enabled === false), 'hidden and saved');
    await until(page, () => !/** @type {any} */ (document.querySelector('[data-part="tools"] cd-button[data-role="undo"]')).disabled);
    await page.locator('.lt-stage').click({ position: { x: 5, y: 5 } });
    await page.keyboard.press('Control+z');
    await soon(() => puts.at(-1).layers[1].enabled === true, 'Ctrl+Z shows it again');
    await until(page, () => !/** @type {any} */ (document.querySelector('[data-part="tools"] cd-button[data-role="redo"]')).disabled);
    await page.keyboard.press('Control+y');
    await soon(() => puts.at(-1).layers[1].enabled === false, 'Ctrl+Y hides it again');
    await undo.click();
    await soon(() => puts.at(-1).layers[1].enabled === true, 'the Undo button too');
    assert.equal(await redo.evaluate((el) => /** @type {any} */ (el).disabled), false);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Add reaction opens a picker of events in words; reactions and signal events are one list', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await liveService(page);
    await open(page, h.url, '[data-part="reactions"] .item');
    const list = page.locator('[data-part="reactions"] .list');
    // The reaction in words, and the signal event nothing plays yet, in the same list.
    await until(page, () => !!document.querySelector('[data-part="reactions"] .item.orphan'));
    const rows = await list.locator('.item .item-title').allInnerTexts();
    assert.ok(rows.includes('Key press'), `rows: ${rows}`);
    assert.ok(rows.some((r) => /GPU temperature over 80/.test(r)), `rows: ${rows}`);
    assert.match(await list.locator('.item', { hasText: 'Key press' }).locator('.item-sub').innerText(), /Flash, amber/i);
    await page.getByRole('button', { name: 'Add reaction' }).click();
    const picker = page.locator('[data-part="event-picker"]');
    await picker.waitFor({ timeout: 4000 });
    const groups = await picker.locator('.evp-group').allInnerTexts();
    assert.ok(groups.some((g) => /sensors/i.test(g)) && groups.some((g) => /other/i.test(g)), `groups: ${groups}`);
    await picker.getByRole('searchbox').fill('any');
    await picker.locator('.evp-item', { hasText: 'Any event' }).click();
    await soon(() => puts.some((s) => s.reactions.some((r) => r.event === '*')), 'the new reaction is saved');
    assert.equal(await picker.count(), 0, 'the picker closes');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a reaction can last while a signal is on (a game’s state, such as wt.overspeed)', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url, '[data-part="reactions"] .item');
    const row = page.locator('[data-part="reactions"] .item', { hasText: 'Key press' });
    await row.locator('[data-role="main"]').click();
    const lasts = page.locator('.lt-right').getByRole('switch', { name: 'Lasts while a signal is on' });
    assert.equal(await lasts.isChecked(), false);
    await lasts.click();
    // The event's own name to begin with: a game's state is a signal of that name.
    await soon(() => puts.some((s) => s.reactions[0].hold === 'key_press'), 'the reaction holds for a signal');
    const name = page.locator('.lt-right').getByRole('combobox', { name: 'The signal it lasts for' });
    assert.equal(await name.inputValue(), 'key_press');
    await name.fill('wt.overspeed');
    await soon(() => puts.at(-1).reactions[0].hold === 'wt.overspeed', 'another signal');
    await until(page, () => /while wt\.overspeed is on/.test(document.querySelector('[data-part="reactions"] .item[data-kind="reaction"] .item-sub')?.textContent || ''));
    await lasts.click();
    await soon(() => puts.length && !('hold' in puts.at(-1).reactions[0]), 'off again: no hold sent');
    assert.equal(await name.isHidden(), true);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('an event with a state: Stay on while it lasts, or another signal; a steady colour; a signal event’s reading too', async () => {
    const overg = { enabled: true, event: 'wt.overg', effect: { type: 'solid', color: '#ffb000', duration_ms: 1000, fade_ms: 150 }, devices: null, scale_by_value: false, hold: 'wt.overg' };
    const hot = { enabled: true, event: 'gpu_hot', effect: { type: 'flash', color: '#ff0000', duration_ms: 450 }, devices: null, scale_by_value: false };
    const steady = { kind: 'solid', name: 'Steady colour', description: 'The colour stays on, with a short fade in and out.', example: { type: 'solid', color: '#ffbe00', duration_ms: 1000, fade_ms: 150 },
      params: [{ key: 'color', kind: 'color', label: 'Colour' }, { key: 'duration_ms', kind: 'number', label: 'Length', min: 100, max: 10000, show: 'seconds', unit: 's' }, { key: 'fade_ms', kind: 'number', label: 'Fade', min: 0, max: 1000, show: 'seconds', unit: 's' }] };
    const { api, puts } = service({
      scene: { ...SCENE(), reactions: [overg, hot] },
      more: {
        '/api/effects': { ...EFFECTS, reactions: [...EFFECTS.reactions, steady] },
        '/api/games': { games: [{ id: 'wt', name: 'War Thunder', events: [{ name: 'wt.overg', description: 'Your aircraft pulls too many G for its wings', state: 'wt.overg' }, { name: 'wt.kill', description: 'You destroyed an enemy' }] }] },
      },
    });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await liveService(page);
    // Straight to the reaction: the switch shows once the games say the event has a state.
    await page.goto(`${h.url}/#/lighting/reaction/wt.overg`);
    await shows(page, 'lighting');
    const insp = page.locator('.lt-right');
    const stay = insp.getByRole('switch', { name: 'Stay on while it lasts' });
    await stay.waitFor({ timeout: 8000 });
    assert.equal(await stay.isChecked(), true);
    assert.equal(await insp.getByRole('radio', { name: 'Steady colour' }).isChecked(), true);
    // The game's reactions are one row in the list: its line shows in the game's view, Back from the reaction.
    const sub = async () => {
      await insp.getByRole('button', { name: 'Back to War Thunder' }).click();
      const row = insp.locator('.rx-item', { hasText: 'pulls too many G' });
      const text = await row.locator('.item-sub').innerText();
      await row.locator('[data-role="main"]').click();
      await stay.waitFor({ timeout: 4000 });
      return text;
    };
    assert.match(await sub(), /Steady colour, amber · while it lasts/);
    assert.ok(await insp.getByText('Fade', { exact: true }).count(), 'the fade is set here');

    // Off: it plays for its length; on again: it holds for the event's own state.
    await stay.click();
    await soon(() => puts.length > 0 && !('hold' in puts.at(-1).reactions[0]), 'off: no hold sent');
    await stay.click();
    await soon(() => puts.at(-1).reactions[0].hold === 'wt.overg', 'on: held for its state');
    assert.deepEqual(puts.at(-1).reactions[0].effect, overg.effect);

    // Another signal instead.
    await insp.locator('summary', { hasText: 'Another signal' }).click();
    const other = insp.getByRole('combobox', { name: 'Another signal it lasts for' });
    await other.fill('wt.overspeed');
    await soon(() => puts.at(-1).reactions[0].hold === 'wt.overspeed', 'another signal');
    assert.equal(await stay.isChecked(), false);
    assert.match(await sub(), /while wt\.overspeed is on/);

    // A signal event (GPU temperature over 80 °C) has a state too: its reading past its value.
    await page.locator('[data-part="reactions"] .item', { hasText: /GPU temperature over 80/ }).locator('[data-role="main"]').click();
    const stayHot = insp.getByRole('switch', { name: 'Stay on while it lasts' });
    await stayHot.waitFor({ timeout: 4000 });
    assert.equal(await stayHot.isChecked(), false);
    await insp.getByRole('radio', { name: 'Steady colour' }).check();
    await soon(() => puts.at(-1).reactions[1].effect.type === 'solid', 'the steady colour');
    assert.deepEqual(puts.at(-1).reactions[1].effect, { type: 'solid', color: '#ff0000', duration_ms: 1000, fade_ms: 150 }, 'its colour kept');
    await insp.getByRole('switch', { name: 'Stay on while it lasts' }).click();
    await soon(() => puts.at(-1).reactions[1].hold === 'gpu_hot', 'held while the reading is past its value');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('reactions by game: one row per game; a game opens with its pack and events, a reaction inside it with Back', async () => {
    const WT = { id: 'wt', name: 'War Thunder', events: [{ name: 'kill', description: 'You destroyed an enemy' }, { name: 'hit', description: 'You damaged an enemy' }, { name: 'achievement', description: 'You earned an award' }] };
    const scene = SCENE();
    scene.reactions.push(
      { enabled: true, event: 'wt.kill', effect: { type: 'flash', color: '#00ff00', duration_ms: 450 }, devices: null, scale_by_value: false },
      { enabled: true, event: 'wt.hit', effect: { type: 'flash', color: '#ffe18c', duration_ms: 700 }, devices: null, scale_by_value: false },
    );
    const { api, puts } = service({ scene, more: { '/api/games': { games: [WT] } } });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url, '[data-part="reactions"] .rx-group');
    const side = page.locator('[data-part="reactions"]');
    // One row for the game, none for each of its reactions; Key press (other) and the signal event stay rows of their own.
    assert.equal(await side.locator('.item[data-kind="reaction"]', { hasText: 'War Thunder' }).count(), 0);
    const game = side.locator('.rx-group[data-key="game:wt"]');
    assert.match(await game.innerText(), /War Thunder[\s\S]*2 reactions · Your own mix/);
    assert.equal(await game.locator('.rx-strip > i.lit').count(), 2, 'a light per reaction, in its colour');
    assert.equal(await side.locator('.item[data-kind="reaction"]', { hasText: 'Key press' }).count(), 1);
    assert.equal(await side.locator('.item.orphan').count(), 1);
    // The game in the inspector: its pack (none fits: your own mix) and a row per event.
    await game.locator('[data-role="main"]').click();
    const insp = page.locator('.lt-right');
    await insp.locator('[data-part="reaction-group"]').waitFor({ timeout: 4000 });
    assert.equal(await insp.getByRole('heading', { level: 2 }).innerText(), 'War Thunder');
    assert.match(await insp.locator('.rx-pack-said').innerText(), /Your own mix/);
    const titles = await insp.locator('.rx-rows .item-title').allInnerTexts();
    assert.deepEqual(titles, ['You destroyed an enemy', 'You damaged an enemy', 'You earned an award']);
    assert.equal(await insp.locator('.rx-item.is-none').count(), 1, 'an event nothing plays says so');
    assert.equal(await insp.locator('.rx-rows cd-reaction-swatch').count(), 3);
    // Recommended, as the Games page gives it: one step to undo.
    await insp.locator('.rx-packs label', { hasText: 'Recommended' }).click();
    await soon(() => puts.some((s) => s.reactions.find((r) => r.event === 'wt.kill')?.effect.color === '#ffbe00'), 'the pack is saved');
    await until(page, () => /Recommended/.test(document.querySelector('[data-key="game:wt"] .item-sub')?.textContent || ''));
    assert.equal(puts.at(-1).reactions[0].event, 'key_press', 'other reactions stay, in their place');
    await page.keyboard.press('Control+z');
    await soon(() => puts.at(-1).reactions.find((r) => r.event === 'wt.kill')?.effect.color === '#00ff00', 'Ctrl+Z puts the game back');
    // A reaction inside the game: its own settings, with Back to the game.
    await insp.locator('.rx-item[data-kind="reaction"]', { hasText: 'You destroyed an enemy' }).locator('[data-role="main"]').click();
    const back = insp.getByRole('button', { name: 'Back to War Thunder' });
    await back.waitFor({ timeout: 4000 });
    assert.ok(await back.evaluate((el) => el === document.activeElement), 'the focus is on the way back');
    assert.equal(await insp.getByRole('button', { name: 'Delete reaction' }).count(), 1);
    assert.equal(await game.evaluate((el) => el.classList.contains('sel')), true, 'the game stays marked in the list');
    await back.press('Enter');
    await insp.locator('[data-part="reaction-group"]').waitFor({ timeout: 4000 });
    assert.ok(await page.evaluate(() => !!document.activeElement?.closest('li[data-kind="reaction"]')), 'the focus is back on its row');
    // An event without a reaction: its switch adds the look Recommended gives.
    await insp.locator('.rx-item.is-none').getByRole('switch').click({ force: true });
    await soon(() => puts.at(-1).reactions.some((r) => r.event === 'wt.achievement' && r.enabled), 'the award reacts now');
    // The game's switch turns all of it off, and on again as it was.
    await game.getByRole('switch').click({ force: true });
    await soon(() => puts.at(-1).reactions.filter((r) => r.event.startsWith('wt.')).every((r) => r.enabled === false), 'every War Thunder reaction off');
    assert.equal(puts.at(-1).reactions[0].enabled, true, 'Key press stays on');
    await until(page, () => /^Off$/.test(document.querySelector('[data-key="game:wt"] .item-sub')?.textContent || ''));
    await game.getByRole('switch').click({ force: true });
    await soon(() => puts.at(-1).reactions.filter((r) => r.event.startsWith('wt.')).every((r) => r.enabled === true), 'on again as it was');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the left list lines up: the layers’ switches where the reactions’ start, the drag handle in the margin, the follow arrow beside its words', async () => {
    const scene = SCENE();
    scene.reactions.push({ enabled: true, event: 'wt.kill', effect: { type: 'flash', color: '#00ff00', duration_ms: 450 }, devices: null, scale_by_value: false });
    const WT = { id: 'wt', name: 'War Thunder', events: [{ name: 'kill', description: 'You destroyed an enemy' }] };
    const { api } = service({ scene, more: { '/api/games': { games: [WT] } } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, scheme: 'light', api });
    await liveService(page);
    await open(page, h.url, '[data-part="reactions"] .rx-group');
    const left = (/** @type {string} */ sel) => page.locator(sel).first().evaluate((e) => e.getBoundingClientRect().left);
    const layer = await left('[data-part="layers"] .item [data-role="switch"]');
    const reaction = await left('[data-part="reactions"] .rx-group [role="switch"]');
    assert.ok(Math.abs(layer - reaction) <= 1, `the layers’ switches at ${layer}, the reactions’ at ${reaction}`);
    // The handle shows on hover, left of the switch, not over it.
    const row = page.locator('[data-part="layers"] .item').first();
    await row.hover();
    const grip = await row.locator('.grip').evaluate((e) => { const r = e.getBoundingClientRect(); return { right: r.right, shown: getComputedStyle(e).opacity }; });
    assert.equal(grip.shown, '1');
    assert.ok(grip.right <= layer, `the handle ends at ${grip.right}, the switch starts at ${layer}`);
    const middle = (/** @type {string} */ sel) => page.locator(sel).first().evaluate((e) => { const r = e.getBoundingClientRect(); return r.top + r.height / 2; });
    const arrow = await middle('[data-part="follow"] > summary > svg');
    const words = await middle('[data-part="follow"] .fx-follow-count');
    assert.ok(Math.abs(arrow - words) <= 1, `the arrow’s middle at ${arrow}, its words’ at ${words}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a link to a reaction opens it inside its game, with Back, and the game row has the focus', async () => {
    const WT = { id: 'wt', name: 'War Thunder', events: [{ name: 'kill', description: 'You destroyed an enemy' }] };
    const scene = SCENE();
    scene.reactions.push({ enabled: true, event: 'wt.kill', effect: { type: 'ripple', color: '#ffbe00', duration_ms: 1600, width: 0.15, origin: null }, devices: null, scale_by_value: false });
    const { api } = service({ scene, more: { '/api/games': { games: [WT] } } });
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', api });
    await liveService(page);
    await page.goto(`${h.url}/#/lighting/reaction/wt.kill`);
    await shows(page, 'lighting');
    await page.locator('.lt-right').getByRole('button', { name: 'Back to War Thunder' }).waitFor({ timeout: 8000 });
    await until(page, () => location.hash === '#/lighting');
    await until(page, () => document.activeElement?.closest('li')?.dataset.key === 'game:wt');
    assert.equal((await measure(page)).over, 0, 'nothing wider than the phone');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a reaction’s When looks like the kit’s fields, light and dark, phone too: its words at the start, the chevron at the end', async () => {
    const scene = SCENE();
    scene.reactions.push({ enabled: true, event: 'wt.kill', effect: { type: 'ripple', color: '#ffbe00', duration_ms: 1600, width: 0.15, origin: null }, devices: null, scale_by_value: false });
    for (const [width, height, scheme] of /** @type {const} */ ([[1600, 1000, 'light'], [1600, 1000, 'dark'], [390, 844, 'dark']])) {
      const { api } = service({ scene: structuredClone(scene) });
      const { page, problems, context } = await h.page({ width, height, scheme, api, touch: width < 600 });
      await liveService(page);
      await page.goto(`${h.url}/#/lighting/reaction/wt.kill`);
      await shows(page, 'lighting');
      const when = page.locator('.lt-right .when-pick');
      await when.waitFor({ timeout: 8000 });
      const look = await when.evaluate((b) => {
        const cs = getComputedStyle(b);
        const field = /** @type {HTMLElement} */ (document.createElement('select'));
        document.body.append(field);
        const fcs = getComputedStyle(field);
        const box = b.getBoundingClientRect();
        const text = /** @type {HTMLElement} */ (b.firstElementChild).getBoundingClientRect();
        const chev = /** @type {HTMLElement} */ (b.lastElementChild).getBoundingClientRect();
        const out = {
          border: cs.borderTopStyle, borderColor: cs.borderTopColor === fcs.borderTopColor, background: cs.backgroundColor === fcs.backgroundColor,
          textAtStart: text.left - box.left < 16, chevAtEnd: box.right - chev.right < 12, oneLine: Math.abs(chev.top + chev.height / 2 - (text.top + text.height / 2)) < 3,
        };
        field.remove();
        return out;
      });
      assert.deepEqual(look, { border: 'solid', borderColor: true, background: true, textAtStart: true, chevAtEnd: true, oneLine: true }, `${width} ${scheme}`);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('states: loading rows, a failure with Try again (one full stop), no layers, no devices', async () => {
    // Loading, then a failure.
    let release = () => {};
    const slow = new Promise((ok) => { release = () => ok(undefined); });
    const svc = service();
    svc.state.fail = true;
    const { api } = service({
      more: {
        '/api/scene': async (/** @type {any} */ req) => { await slow; return /** @type {any} */ (svc.api['/api/scene'])(req); },
      },
    });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url, '[data-part="layers"] .skel-row');
    assert.ok(await page.locator('.lt-right .skel-block').count() > 0, 'the inspector waits too');
    release();
    const banner = page.locator('.lt-page cd-banner');
    await banner.waitFor({ timeout: 8000 });
    const text = await banner.innerText();
    assert.match(text, /didn’t load/);
    assert.doesNotMatch(text, /\.\./, 'no double full stop');
    svc.state.fail = false;
    await banner.getByRole('button', { name: 'Try again' }).click();
    await page.waitForSelector('[data-part="layers"] .item', { timeout: 8000 });
    await until(page, () => !document.querySelector('.lt-page cd-banner'));
    assert.deepEqual(real(problems).filter((p) => !/503/.test(p)), []);
    await context.close();

    // No layers: the way to the first one, straight into the library.
    const empty = service({ scene: { layers: [], reactions: [], devices: {} } });
    const second = await h.page({ width: 1600, height: 1000, scheme: 'light', api: empty.api });
    await liveService(second.page);
    await open(second.page, h.url, '[data-part="layers"] [data-role="add-first"]');
    assert.match(await second.page.locator('[data-part="layers"] .list-empty').innerText(), /No layers yet/);
    await second.page.locator('[data-part="layers"] [data-role="add-first"]').click();
    await second.page.locator('.lt-library .fxp-item[data-kind="rainbow_wave"] .fxp-main').click();
    await soon(() => empty.puts.some((s) => s.layers.length === 1 && s.layers[0].effect.type === 'rainbow_wave'), 'the library adds the first layer');
    await second.page.waitForSelector('.lt-right .insp-head', { timeout: 4000 });
    assert.deepEqual(real(second.problems), []);
    await second.context.close();

    // No devices: the stage says so, with the way to one.
    const none = service({ devices: [], layout: { canvas: [100, 100], devices: [] } });
    const third = await h.page({ width: 1600, height: 1000, scheme: 'dark', api: none.api });
    await liveService(third.page);
    await open(third.page, h.url, '.fx-stage-empty');
    const msg = third.page.locator('.fx-stage-empty');
    assert.match(await msg.innerText(), /No devices with lighting yet/);
    assert.equal(await msg.locator('cd-button[label="Add a device"]').count(), 1);
    assert.equal(await msg.locator('cd-button[label="Look again"]').count(), 1);
    assert.deepEqual(real(third.problems), []);
    await third.context.close();
  });
  test('right clicks: a layer’s menu is its ⋯’s; a reaction’s and a device’s on the stage; their actions run', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    /** The open context menu: its name and items, lines as "—". */
    const menu = () => page.evaluate(() => {
      const panel = document.querySelector('cd-context-menu [role="menu"]:popover-open');
      return panel ? [panel.getAttribute('aria-label'), ...[...panel.querySelectorAll('.kit-menu-item, .kit-menu-sep')]
        .map((el) => (el.matches('.kit-menu-sep') ? '—' : el.querySelector('.kit-menu-text > span')?.textContent?.trim()))] : null;
    });
    const opened = () => until(page, () => !!document.querySelector('cd-context-menu [role="menu"]:popover-open'));
    const glow = page.locator('[data-part="layers"] li.item', { hasText: 'Glow' });

    // The layer's ⋯ and its right click: the same actions.
    await glow.locator('[data-role="more"]').click();
    const dots = await page.locator('.pop.menu .menu-item .mi-label').allInnerTexts();
    await page.keyboard.press('Escape');
    await glow.locator('.item-main').click({ button: 'right' });
    await opened();
    const ctx = await menu();
    assert.equal(ctx?.[0], 'Menu for Glow');
    assert.deepEqual(ctx?.slice(1).filter((x) => x !== '—'), dots, 'the same actions as the ⋯');
    assert.deepEqual(dots, ['Move up', 'Move down', 'Hide', 'Duplicate', 'Copy', 'Paste above', 'Delete']);
    assert.equal(await page.locator('cd-context-menu .kit-menu-item.danger').innerText(), 'Delete', 'Delete marked, last');
    // Hide, from the menu, with the eye crossed out (the sun stays for brightness): the layer is saved hidden.
    assert.equal(await page.locator('cd-context-menu .kit-menu-item', { hasText: 'Hide' }).locator('use').first().getAttribute('href'), '#i-eye-off');
    await page.locator('cd-context-menu .kit-menu-item', { hasText: 'Hide' }).click();
    await soon(() => puts.at(-1)?.layers?.[1]?.enabled === false, 'Glow saved hidden');

    // A reaction: try it, off, duplicate, delete.
    await page.locator('.rx-item[data-kind="reaction"] .item-main').first().click({ button: 'right' });
    await opened();
    const rx = await menu();
    assert.match(String(rx?.[0]), /^Menu for /);
    assert.deepEqual(rx?.slice(1), ['Try it', 'Turn off', 'Duplicate', '—', 'Delete']);
    await page.locator('cd-context-menu .kit-menu-item', { hasText: 'Duplicate' }).click();
    await soon(() => puts.at(-1)?.reactions?.length === 2, 'the reaction duplicated');

    // A device on the stage: its layers, its page, Identify (the inspector closed first, off the stage).
    await page.keyboard.press('Escape');
    await page.waitForSelector('.lt-right', { state: 'hidden' });
    await page.locator('.lt-stage .dev-label', { hasText: 'Fan hub' }).click({ button: 'right' });
    await opened();
    assert.deepEqual(await menu(), ['Menu for Fan hub', 'Show its layers', 'Open the device', 'Identify']);
    await page.locator('cd-context-menu .kit-menu-item', { hasText: 'Show its layers' }).click();
    await page.getByText('Layers on Fan hub').waitFor({ timeout: 4000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

describe('Lighting › one canvas, two modes', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** Where the first device's box is on the screen, and the stage element. @param {import('playwright-core').Page} page */
  const view = (page) => page.evaluate(() => {
    const box = document.querySelector('.lt-stage .dev-box[data-k="-1"]');
    const r = box?.getBoundingClientRect();
    return { at: r ? [Math.round(r.left), Math.round(r.top), Math.round(r.width)] : null, tag: box?.tagName, hash: location.hash };
  });

  test('Effects and Arrange: the switch keeps the one stage, its zoom and pan; only what clicks do and the panels change; the old addresses work', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    await page.waitForSelector('.lt-stage .dev-box[data-k="-1"]', { state: 'attached' });
    const stage = await page.evaluateHandle(() => document.querySelector('.lt-stage > .stage'));
    // Zoomed in and panned: the view is the user's now.
    await page.locator('[data-part="toolbar"]').getByRole('button', { name: 'Zoom in' }).click();
    await page.mouse.move(900, 500);
    await page.mouse.wheel(40, 60);
    await page.waitForTimeout(200);
    const fx = await view(page);
    assert.equal(fx.tag, 'DIV', 'in Effects the boxes only show');
    await page.locator('cd-segmented[data-part="mode"] label', { hasText: 'Arrange' }).click();
    await until(page, () => location.hash === '#/lighting/layout');
    await page.waitForSelector('.lt-devices .tree-item');
    const ar = await view(page);
    assert.deepEqual(ar.at, fx.at, 'the same view');
    assert.equal(ar.tag, 'BUTTON', 'in Arrange the boxes are buttons to move');
    assert.equal(await stage.evaluate((el) => el.isConnected && el === document.querySelector('.lt-stage > .stage')), true, 'the same stage, not a new one');
    assert.equal(await page.title(), 'Arrange – Lighting – Candela');
    assert.equal(await page.locator('[data-part="layers"]').isVisible(), false, 'the layers give way to the devices');
    // Back: Effects again, as it was.
    await page.goBack();
    await until(page, () => location.hash === '#/lighting');
    await page.waitForSelector('[data-part="layers"] .item');
    assert.deepEqual((await view(page)).at, fx.at);
    assert.equal(await stage.evaluate((el) => el === document.querySelector('.lt-stage > .stage')), true);
    // Older addresses: #/lighting/effects leads to Effects, #/lighting/layout/<device> to Arrange with it picked.
    await page.goto(`${h.url}/#/lighting/effects`);
    await until(page, () => location.hash === '#/lighting');
    await page.goto(`${h.url}/#/lighting/layout/virtual%3Ahub`);
    await page.waitForFunction(() => document.querySelector('.lay-insp .insp-title')?.textContent === 'Fan hub' && !document.querySelector('.lt-right')?.hidden, undefined, { timeout: 8000 });
    assert.equal(await page.locator('cd-segmented[data-part="mode"] input:checked').getAttribute('value'), 'arrange');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the inspector shows while something is selected: one layer opens selected; ×, Escape and a click on the empty stage close it', async () => {
    const one = SCENE();
    one.layers = [one.layers[0]];
    const { api } = service({ scene: one });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, scheme: 'light', api });
    await liveService(page);
    await open(page, h.url);
    const right = page.locator('.lt-right');
    await right.locator('.insp-head').waitFor({ timeout: 8000 });
    assert.equal(await page.locator('[data-part="layers"] .item.sel').count(), 1, 'its only layer, selected');
    // ×
    await right.getByRole('button', { name: 'Close' }).click();
    await right.waitFor({ state: 'hidden' });
    // Escape
    await page.locator('[data-part="layers"] .item', { hasText: 'Base' }).locator('.item-main').click();
    await right.waitFor({ state: 'visible' });
    await page.keyboard.press('Escape');
    await right.waitFor({ state: 'hidden' });
    // A click on the empty stage.
    await page.locator('[data-part="layers"] .item', { hasText: 'Base' }).locator('.item-main').click();
    await right.waitFor({ state: 'visible' });
    await page.locator('.lt-stage').click({ position: { x: 6, y: 6 } });
    await right.waitFor({ state: 'hidden' });
    // Arrange: a device picked shows its placement there, Escape closes it.
    await page.locator('cd-segmented[data-part="mode"] label', { hasText: 'Arrange' }).click();
    await page.locator('.lt-devices .tree-item', { hasText: 'Q6 HE 8K' }).click();
    await right.locator('.lay-insp').waitFor({ state: 'visible' });
    await page.keyboard.press('Escape');
    await right.waitFor({ state: 'hidden' });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the library sets the layer’s effect as one step: one Undo puts the effect before back', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    await page.locator('[data-part="layers"] .item', { hasText: 'Glow' }).locator('.item-main').click();
    await page.getByRole('button', { name: 'Choose an effect (now Breathing)' }).click();
    const lib = page.locator('.lt-library [data-part="effect-library"]');
    await lib.waitFor({ timeout: 4000 });
    // Over the stage, between the panels.
    const [l, st, r] = await page.evaluate(() => ['.lt-library', '.lt-stage', '.lt-right'].map((q) => document.querySelector(q)?.getBoundingClientRect().toJSON()));
    assert.ok(l.left >= st.left && Math.abs(l.right - r.left) <= 1, `between the panels: ${JSON.stringify([l, st, r])}`);
    await lib.locator('.fxp-item[data-kind="solid"] .fxp-main').click();
    await lib.waitFor({ state: 'detached' });
    await soon(() => puts.at(-1)?.layers[1].effect.type === 'solid', 'the new effect is saved');
    await page.getByRole('button', { name: 'Choose an effect (now Solid colour)' }).waitFor({ timeout: 4000 });
    const n = puts.length;
    await page.locator('cd-page-header [data-part="tools"] cd-button[data-role="undo"]').click();
    await soon(() => puts.length > n && puts.at(-1).layers[1].effect.type === 'breathing', 'one Undo: Breathing again');
    assert.equal(puts.at(-1).layers[1].effect.color, '#00aaff', 'as it was');
    assert.equal(await page.locator('cd-page-header [data-part="tools"] cd-button[data-role="undo"]').evaluate((el) => /** @type {any} */ (el).disabled), true, 'nothing more to undo');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a narrow window: the left panel folds behind a button and opens over the stage; Escape folds it again', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1000, height: 800, scheme: 'dark', api });
    await liveService(page);
    await page.goto(`${h.url}/#/lighting`);
    await shows(page, 'lighting');
    const btn = page.locator('[data-part="toolbar"] [data-role="panel"]');
    await btn.waitFor({ state: 'visible', timeout: 8000 });
    const side = page.locator('.lt-left');
    assert.equal(await side.isVisible(), false, 'folded away');
    const stageBefore = await page.locator('.lt-stage').evaluate((el) => el.getBoundingClientRect().width);
    await btn.click();
    await side.waitFor({ state: 'visible' });
    assert.equal(await btn.getAttribute('aria-expanded'), 'true');
    await page.locator('[data-part="layers"] .item').first().waitFor();
    assert.equal(await page.locator('.lt-stage').evaluate((el) => el.getBoundingClientRect().width), stageBefore, 'over the stage, which keeps its size');
    await page.keyboard.press('Escape');
    await side.waitFor({ state: 'hidden' });
    assert.equal(await btn.getAttribute('aria-expanded'), 'false');
    assert.equal(await page.locator('[data-part="toolbar"]').evaluate((el) => el.scrollWidth <= el.clientWidth), true, 'the toolbar in one line');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Save as a look keeps the looks kept meanwhile in another window', async () => {
    let library = { looks: [{ name: 'Day', scene: { layers: [], reactions: [] } }], palettes: [] };
    const { api } = service({ more: { '/api/lighting/library': (/** @type {any} */ { method, body }) => { if (method !== 'PUT') return library; library = body; return { ok: true }; } } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await open(page, h.url);
    // The phone, while this page is open.
    library = { ...library, looks: [...library.looks, { name: 'Evening', scene: { layers: [], reactions: [] } }] };
    await page.locator('[data-role="looks"]').click();
    await page.getByRole('menuitem', { name: 'Save as a look…' }).click();
    const ask = page.locator('cd-dialog dialog[open]').last();
    await ask.locator('input').fill('Night');
    await ask.getByRole('button', { name: 'Save' }).click();
    await soon(() => library.looks.length === 3, 'the look is saved beside the others');
    assert.deepEqual(library.looks.map((l) => l.name), ['Day', 'Evening', 'Night']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Looks and palettes that couldn’t be read: Looks comes when they can, and a palette of the same name kept meanwhile asks first', async () => {
    const sunrise = { name: 'Sunrise', stops: [{ pos: 0, color: '#ff4400' }, { pos: 1, color: '#ffee00' }] };
    let library = { looks: [], palettes: [sunrise] };
    let readable = false;
    let writes = 0;
    const { api } = service({ scene: { ...SCENE(), layers: [
      { name: 'Base', enabled: true, effect: { type: 'rainbow_wave', speed: 0.2, angle: 0, palette: 'sunset' }, blend: 'normal', opacity: 1, devices: null },
    ] }, more: { '/api/lighting/library': (/** @type {any} */ { method, body }) => {
      if (!readable) return reply(503, { error: 'Candela is starting' });
      if (method !== 'PUT') return library;
      writes++;
      library = body;
      return { ok: true };
    } } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await open(page, h.url);
    const looks = page.locator('[data-role="looks"]');
    assert.equal(await looks.count(), 0, 'no looks while they can’t be read');
    const insp = page.locator('.lt-right');
    const keep = async () => {
      await page.locator('[data-part="layers"] .item', { hasText: 'Base' }).locator('.item-main').click();
      await insp.locator('.pal-chip').click();
      await page.getByRole('option', { name: 'Custom…' }).click();
      await insp.getByRole('button', { name: 'Keep as my palette' }).click();
      const ask = page.locator('cd-dialog dialog[open]').last();
      await ask.locator('input').waitFor();
      return ask;
    };
    // The name is asked for while they still can't be read: no "taken" there.
    const ask = await keep();
    readable = true;
    await looks.waitFor({ timeout: 10_000 });
    await ask.locator('input').fill('Sunrise');
    await ask.getByRole('button', { name: 'Keep it' }).click();
    let sure = page.getByRole('dialog', { name: 'Replace your palette Sunrise?' });
    await sure.getByRole('button', { name: 'Cancel' }).click();
    await sure.waitFor({ state: 'detached' });
    assert.equal(writes, 0, 'nothing replaced without a yes');
    assert.deepEqual(library.palettes, [sunrise]);

    // Asked again: Replace keeps the new one in its place.
    readable = false;
    const again = await keep();
    readable = true;
    await again.locator('input').fill('Sunrise');
    await again.getByRole('button', { name: 'Keep it' }).click();
    sure = page.getByRole('dialog', { name: 'Replace your palette Sunrise?' });
    await sure.getByRole('button', { name: 'Replace' }).click();
    await soon(() => writes === 1, 'the palette is kept');
    assert.equal(library.palettes.length, 1);
    assert.notDeepEqual(library.palettes[0].stops, sunrise.stops);
    assert.deepEqual(real(problems).filter((p) => !/503|Candela is starting/.test(p)), []);
    await context.close();
  });

  test('Looks: share one as a file without what is this PC’s, delete it, and add it from the file again', async () => {
    const scene = { layers: [{ name: 'Base', enabled: true, effect: { type: 'rainbow_wave', speed: 0.2 }, devices: null },
      { name: 'Fans', enabled: true, effect: { type: 'solid', color: '#ff0000' }, devices: ['corsair:SERIAL123'] }], reactions: [] };
    let library = { looks: [{ name: 'Evening', scene }], palettes: [{ name: 'Sunrise', stops: [{ pos: 0, color: '#ff4400' }, { pos: 1, color: '#ffee00' }] }] };
    const { api } = service({ more: { '/api/lighting/library': (/** @type {any} */ { method, body }) => { if (method !== 'PUT') return library; library = body; return { ok: true }; } } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await open(page, h.url);
    const menu = async (/** @type {string} */ name) => {
      await page.locator('[data-role="looks"]').click();
      await page.getByRole('menuitem', { name }).click();
    };
    await menu('Looks and palettes…');
    const dialog = page.locator('cd-dialog dialog[open]').first();
    await dialog.getByRole('button', { name: 'Share Evening' }).click();
    const [file] = await Promise.all([page.waitForEvent('download'), page.getByRole('menuitem', { name: 'Save as a .json file' }).click()]);
    assert.equal(file.suggestedFilename(), 'Evening.candela-lighting.json');
    const text = await readFile(/** @type {string} */ (await file.path()), 'utf8');
    assert.equal(text.includes('SERIAL123'), false, 'no device id in it');
    assert.equal(JSON.parse(text).looks[0].scene.layers[1].enabled, false, 'its layer waits for devices');
    await page.getByText('1 layer or reaction was for certain devices').waitFor();

    await dialog.getByRole('button', { name: 'Delete Evening' }).click();
    await soon(() => library.looks.length === 0, 'the look is deleted');
    await dialog.locator('[data-part="looks"]').waitFor({ state: 'detached' });
    assert.equal(await dialog.locator('[data-part="palettes"] .kit-pick').count(), 1);

    // Back in from the file's text: nothing to add before there is some.
    await dialog.getByRole('button', { name: 'Add from a file…' }).click();
    const adding = page.locator('cd-dialog dialog[open]').last();
    const add = adding.locator('[data-role="save"] button');
    assert.equal(await add.isDisabled(), true);
    await adding.locator('textarea').fill('{"format":"candela.component/1"}');
    await adding.getByText('No looks or palettes in it.').waitFor();
    assert.equal(await add.isDisabled(), true);
    await adding.locator('textarea').fill(text);
    await adding.locator('[data-part="found"]').getByText('Evening').waitFor();
    await add.click();
    await soon(() => library.looks.length === 1 && library.palettes.length === 1, 'the look is added, the palette still there');
    await dialog.locator('[data-part="looks"]').getByText('Evening').waitFor();
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Looks: the lighting as a pack, and a pack opened from the looks’ dialog, its look added', async () => {
    let library = /** @type {any} */ ({ looks: [], palettes: [] });
    /** @type {any} */
    let made = null;
    /** @type {string[]} */
    const adds = [];
    const { api, state } = service({ more: {
      '/api/lighting/library': (/** @type {any} */ { method, body }) => { if (method !== 'PUT') return library; library = body; return { ok: true }; },
      '/api/lcd/layouts': { yours: [] },
      'POST /api/packs/export': (/** @type {any} */ { body }) => { made = body; return raw('application/zip', Buffer.from('PK pack'), { 'x-candela-signature': '7F3A-91C2-04BE-11D0' }); },
      'POST /api/packs/read': () => ({ name: 'Night', author: '', candela: '0.2.0', bytes: 7, pictures: 0, screens: [], signature: { is: 'new', author: '', code: '1111-2222-3333-4444' },
        looks: [{ name: 'Night', scene: { layers: [{ name: 'Blue', effect: { type: 'solid', color: '#0044ff' } }], reactions: [] } }] }),
      'POST /api/packs/add': (/** @type {any} */ { query }) => { adds.push(query.toString()); return { screens: [] }; },
    } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await open(page, h.url);
    const menu = async (/** @type {string} */ name) => {
      await page.locator('[data-role="looks"]').click();
      await page.getByRole('menuitem', { name }).click();
    };
    const dialog = page.locator('cd-dialog dialog[open]');
    await menu('Export…');
    await dialog.locator('label.kit-pick', { hasText: 'The lighting now' }).waitFor();
    assert.equal(await dialog.locator('[data-part="pack-screens"]').count(), 0, 'no screens, no part for them');
    await dialog.locator('[data-role="pack-name"] input').fill('Desk');
    const [file] = await Promise.all([page.waitForEvent('download'), dialog.locator('[data-role="pack-export"] button').click()]);
    assert.equal(file.suggestedFilename(), 'Desk.candela-pack');
    assert.deepEqual([made.screens, made.looks.map((/** @type {any} */ l) => [l.name, l.scene.layers.length])], [[], [['Desk', state.scene.layers.length]]], 'under the pack’s name');

    await menu('Add from a file…');
    await dialog.locator('input[type="file"]').setInputFiles({ name: 'night.candela-pack', mimeType: 'application/zip', buffer: Buffer.from('PK pack') });
    await dialog.getByText('The first pack with this signature').waitFor();
    await dialog.locator('[data-role="pack-add"] button').click();
    await soon(() => library.looks.length === 1, 'the look is added');
    assert.deepEqual(adds, [''], 'the service remembers who signed it');
    await dialog.waitFor({ state: 'detached' });
    await page.locator('[data-role="looks"]').click();
    await page.getByRole('menuitem', { name: 'Night' }).waitFor();
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
